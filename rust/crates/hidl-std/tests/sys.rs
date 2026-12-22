use hidl_compiler::{Module, Profile, compile_resolved, mir, resolve_with_effects};
use hidl_runtime::{
    Heap, Trap, Value, Vm,
    bindings::{Error, Kind},
};
use hidl_std::{Capabilities, sys::*};
use std::{cell::RefCell, rc::Rc};

type Row = (u64, Op, Option<Request>, Outcome);
#[derive(Clone, Default)]
struct Journal {
    rows: Rc<RefCell<Vec<Row>>>,
    previous: Vec<Row>,
}
impl Recorder for Journal {
    fn replay(&mut self, seq: u64, request: &Request) -> Option<Outcome> {
        let (_, _, recorded, reply) = self.previous.get(seq as usize)?;
        (recorded.as_ref() == Some(request)).then(|| reply.clone())
    }
    fn finish(&mut self, seq: u64, op: Op, request: Option<&Request>, reply: &Outcome) {
        self.rows
            .borrow_mut()
            .push((seq, op, request.cloned(), reply.clone()));
    }
}

fn vm(source: &str) -> Vm {
    let m = Module {
        path: "system.hor",
        source,
    };
    let resolved = resolve_with_effects(&[m], NAMES);
    let p = compile_resolved(&resolved, Profile::Debug).unwrap();
    assert_eq!(&mir::parse(&mir::print(p.mir()).unwrap()).unwrap(), p.mir());
    Vm::load(p).unwrap()
}
fn call(vm: &mut Vm, name: &str) -> Result<Value, Trap> {
    let f = vm.program().lookup("system.hor", name).unwrap();
    vm.call(f, &[])
}
const SCRIPT: &str = r#"
    func main() {
        sys.fs.write("state/a","hello");
        let message=sys.fs.read(sys.path.resolve("state/a"));
        let tool=sys.env.get("TOOL");
        let result=sys.process.run(tool,[message,"two words"]);
        let answer=sys.net.send("echo", message);
        sys.log.write(answer);
        let ticket=sys.task.schedule("wake", 9);
        return sys.time.now() + result + ticket;
    }
"#;
#[test]
fn record_every_module_and_play_back_without_calling_providers() {
    let log = Journal::default();
    let mut system = System::new(log.clone());
    let file = Rc::new(RefCell::new(String::new()));
    for &op in Op::ALL {
        let file = file.clone();
        system
            .grant(op, move |r| match r {
                Request::Read(path) if path == "state/a" => Ok(Reply::Text(file.borrow().clone())),
                Request::Write { path, text } if path == "state/a" => {
                    *file.borrow_mut() = text.clone();
                    Ok(Reply::Done)
                }
                Request::Resolve(path) => Ok(Reply::Text(path.clone())),
                Request::Get(key) if key == "TOOL" => Ok(Reply::Text("report".into())),
                Request::Run { tool, args }
                    if tool == "report" && args == &["hello", "two words"] =>
                {
                    Ok(Reply::Integer(4))
                }
                Request::Send { endpoint, text } if endpoint == "echo" => {
                    Ok(Reply::Text(text.to_uppercase()))
                }
                Request::Log(s) if s == "HELLO" => Ok(Reply::Done),
                Request::Schedule { name, delay_ms } if name == "wake" && *delay_ms == 9 => {
                    Ok(Reply::Integer(7))
                }
                Request::Now => Ok(Reply::Integer(31)),
                _ => Err(Failure::Denied),
            })
            .unwrap();
    }
    let mut live = vm(SCRIPT);
    hidl_std::install(&mut live, Capabilities::with_sys(system)).unwrap();
    assert_eq!(
        call(&mut live, "main"),
        Ok(Value::Int(42)),
        "{:?}",
        live.fault()
    );
    let actual = log.rows.borrow().clone();
    use Op::*;
    assert_eq!(
        actual.iter().map(|r| r.1).collect::<Vec<_>>(),
        [Write, Resolve, Read, Get, Run, Send, Log, Schedule, Now]
    );
    assert!(
        actual
            .iter()
            .enumerate()
            .all(|(n, r)| r.0 == n as u64 && r.2.is_some() && r.3.is_ok())
    );
    let replay = Journal {
        previous: actual.clone(),
        ..Default::default()
    };
    let mut system = System::new(replay.clone());
    for &op in Op::ALL {
        system
            .grant(op, |_| panic!("live provider reached during replay"))
            .unwrap();
    }
    let mut frozen = vm(SCRIPT);
    system.install(&mut frozen).unwrap();
    assert_eq!(call(&mut frozen, "main"), Ok(Value::Int(42)));
    assert_eq!(&*replay.rows.borrow(), &actual);
}

#[test]
fn no_ambient_access_no_replay_escalation_and_no_engine_route() {
    let mut machine = vm(SCRIPT);
    hidl_std::install(&mut machine, Default::default()).unwrap();
    for &name in NAMES {
        assert!(machine.bindings.lookup(name).is_none());
    }
    assert_eq!(call(&mut machine, "main"), Err(Trap::Fault));
    let log = Journal {
        previous: vec![(
            0,
            Op::Read,
            Some(Request::Read("file".into())),
            Ok(Reply::Text("secret".into())),
        )],
        ..Default::default()
    };
    let mut machine = vm(SCRIPT);
    System::new(log.clone()).install(&mut machine).unwrap();
    let mut heap = Heap::with_limit(1 << 20).unwrap();
    for &op in Op::ALL {
        let export = machine.bindings.lookup(op.name()).unwrap();
        assert_eq!(export.kind(), Kind::Effect);
        let args = vec![Value::Text("file".into()); export.params().len()];
        assert_eq!(
            machine
                .bindings
                .invoke_mut(&mut heap, Kind::Engine, op.name(), &args),
            Err(Error::Denied)
        );
        assert_eq!(
            machine
                .bindings
                .invoke_mut(&mut heap, Kind::Effect, op.name(), &args),
            Err(Error::Denied)
        );
    }
    assert_eq!(log.rows.borrow().len(), Op::ALL.len());
    assert!(
        log.rows
            .borrow()
            .iter()
            .all(|r| r.3 == Err(Failure::Denied))
    );
}

#[test]
fn bad_requests_bad_results_and_panics_are_observable() {
    let mut machine = vm(SCRIPT);
    let log = Journal::default();
    let mut system = System::new(log.clone());
    for &op in Op::ALL {
        system
            .grant(op, move |_| match op {
                Op::Now => Ok(Reply::Done),
                Op::Get => Err(Failure::Unavailable),
                Op::Resolve => Ok(Reply::Text("../escape".into())),
                _ => panic!("provider failed"),
            })
            .unwrap();
    }
    assert_eq!(
        system.grant(Op::Now, |_| Ok(Reply::Integer(2))),
        Err(Error::Duplicate)
    );
    system.install(&mut machine).unwrap();
    let mut heap = Heap::with_limit(1 << 20).unwrap();
    let text = |s: &str| Value::Text(s.into());
    let mut check = |op: Op, args: &[Value], expected| {
        assert!(
            machine
                .bindings
                .invoke_mut(&mut heap, Kind::Effect, op.name(), args)
                .is_err()
        );
        assert_eq!(log.rows.borrow().last().unwrap().3, Err(expected));
    };
    for s in [
        "", "/root", "C:/file", "x/../y", "a\\b", "x//y", "./file", "bad.",
    ] {
        check(Op::Read, &[text(s)], Failure::Invalid);
    }
    check(
        Op::Schedule,
        &[text("wake"), Value::Int(-1)],
        Failure::Invalid,
    );
    check(
        Op::Send,
        &[text("https://invalid"), text("msg")],
        Failure::Invalid,
    );
    check(Op::Run, &[text("x"), Value::Null], Failure::Invalid);
    check(Op::Resolve, &[text("ok")], Failure::BadReply);
    check(Op::Now, &[], Failure::BadReply);
    check(Op::Get, &[text("KEY")], Failure::Unavailable);
    check(Op::Log, &[text("ok")], Failure::Panicked);
    assert_eq!(log.rows.borrow().len(), 15);
}

#[test]
fn shadowing_unknown_names_and_duplicate_install() {
    let mut machine =
        vm("func f(sys:dynamic)=>sys.time.now();func main()=>f(new {time:new {now:()=>7}});");
    let log = Journal::default();
    System::new(log.clone()).install(&mut machine).unwrap();
    assert_eq!(call(&mut machine, "main"), Ok(Value::Int(7)));
    assert!(log.rows.borrow().is_empty());
    let m = Module {
        path: "unknown.hor",
        source: "func main()=>sys.fs.remove(1);",
    };
    assert!(!resolve_with_effects(&[m], NAMES).errors.is_empty());
    assert!(
        !resolve_with_effects(&[m], &["sys.sys.fs.remove"])
            .errors
            .is_empty()
    );
    let mut duplicate = vm(SCRIPT);
    duplicate
        .bindings
        .install_effect(Op::Log.name(), &[], "unit", |_, _| Ok(Value::Null))
        .unwrap();
    assert_eq!(
        hidl_std::install(&mut duplicate, Capabilities::with_sys(System::new(log))),
        Err(Error::Duplicate)
    );
    assert!(duplicate.bindings.lookup(Op::Read.name()).is_none());
    hidl_std::install(&mut duplicate, Default::default()).unwrap();
}
