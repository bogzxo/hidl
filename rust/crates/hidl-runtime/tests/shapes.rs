#![cfg(feature = "vm")]
use hidl_compiler::{Module, Profile, mir::Global, try_compile};
use hidl_runtime::{Trap, Value, Vm, vm::Status};

fn load(source: &str, p: Profile) -> Vm {
    let program = try_compile(
        &[Module {
            path: "main.hor",
            source,
        }],
        p,
    )
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    vm.initialize().unwrap();
    vm
}

#[test]
fn layered_records_merge_supplied_keys_before_defaults() {
    let src = r#"
    struct Settings {anchor:int=1, pivot:int=this.anchor, name:text?, tags:list<int> = [1], ...}
    let a=Settings{anchor:3,name:"A",owner:true,tags:[2,3]};
    let b=Settings{name:null};
    let c=Settings{anchor:9};
    let d=layer(a,b,c);
    let e=layer(d, Settings{anchor:8,tags:[5]});
    "#;
    let mut vm = load(src, Profile::Debug);
    let [a, d, e] = [0, 3, 4].map(|i| match vm.global(Global(i)).unwrap() {
        Value::Object(h) => *h,
        _ => panic!(),
    });
    let snapshot = vm.heap().snapshot();
    vm.heap_mut().restore(&snapshot).unwrap();
    let [a, d, e] = [a, d, e].map(|h| vm.heap().object(h).unwrap());
    assert_eq!(d.supplied(), 4);
    assert_eq!(d.get("pivot"), Some(&Value::Int(9)));
    assert_eq!(d.get("name"), Some(&Value::Null));
    assert_eq!(d.get("tags"), a.get("tags"));
    assert_eq!(e.get("owner"), Some(&Value::Bool(true)));
    assert_eq!(e.get("pivot"), Some(&Value::Int(8)));
    let Some(Value::List(tags)) = e.get("tags") else {
        panic!()
    };
    assert_eq!(vm.heap().list(*tags).unwrap(), [Value::Int(5)]);
    assert_eq!(a.get("name"), Some(&Value::Text("A".into())));
    assert!(
        try_compile(
            &[Module {
                path: "incompatible.hor",
                source: "struct A{x:int} struct B{x:int} let c=layer(A{x:1},B{x:2});"
            }],
            Profile::Debug
        )
        .is_err()
    );
}

#[test]
fn defaults_observe_explicit_values_without_aliases_or_reordering() {
    let src = r#"
    struct Panel {pivot:int=this.anchor,anchor:int=4,label:text?,tags:list<int> = [1],bold:bool=false,...}
    let p=Panel {extra:true,anchor:7,bold};
    let q:Panel={};
    let r=Panel{};
    let s=Panel{anchor:3,pivot:5};
    "#;
    for profile in [Profile::Debug, Profile::Dev, Profile::Release] {
        let mut vm = load(src, profile);
        let handles = [0, 1, 2, 3].map(|i| match vm.global(Global(i)).unwrap() {
            Value::Object(h) => *h,
            _ => panic!(),
        });
        let [p, q, r, s] = handles.map(|h| vm.heap().object(h).unwrap());
        assert_eq!(p.shape(), Some("main.hor::Panel"));
        assert_eq!(
            p.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["extra", "anchor", "bold", "pivot", "label", "tags"]
        );
        assert_eq!(p.get("pivot"), Some(&Value::Int(7)));
        assert_eq!(s.get("pivot"), Some(&Value::Int(5)));
        assert_eq!(p.get("bold"), Some(&Value::Bool(true)));
        assert_eq!(q.get("pivot"), Some(&Value::Int(4)));
        assert_eq!(q.get("label"), Some(&Value::Null));
        assert_ne!(q.get("tags"), r.get("tags"));
        assert_eq!(
            vm.heap_mut()
                .set_field(handles[0], "anchor", Value::Int(10)),
            Err(Trap::ReadOnlyRecord)
        );
        let snapshot = vm.heap().snapshot();
        vm.heap_mut().restore(&snapshot).unwrap();
        assert_eq!(vm.heap().snapshot().to_bytes(), snapshot.to_bytes());
        assert_eq!(
            vm.heap().object(handles[0]).unwrap().shape(),
            Some("main.hor::Panel")
        );
    }
}

#[test]
fn equality_uses_record_identity_and_values() {
    let vm = load(
        "struct P{x:int=1,y:int=2} struct Q{x:int=1,y:int=2} let a=P{x:1}==P{y:2};let b=P{}!=Q{};let c=P{}!=P{y:4};",
        Profile::Debug,
    );
    for i in 0..3 {
        assert_eq!(vm.global(Global(i)).unwrap(), &Value::Bool(true));
    }
}

#[test]
fn explicit_null_suppresses_default() {
    let vm = load(
        "struct P{x:int,y:int=this.x+1,tag:text?=\"hi\"} let p=P{x:1,tag:null};",
        Profile::Debug,
    );
    let Value::Object(p) = vm.global(Global(0)).unwrap() else {
        panic!()
    };
    assert_eq!(vm.heap().object(*p).unwrap().get("tag"), Some(&Value::Null));
    assert_eq!(vm.heap().object(*p).unwrap().get("y"), Some(&Value::Int(2)));
}

#[test]
fn imports_keep_the_declaration_scope() {
    let modules = [
        Module {
            path: "lib.hor",
            source: "private let base=3;struct Panel{pivot:int=this.anchor+base,anchor:int=2}",
        },
        Module {
            path: "main.hor",
            source: "import { Panel } from \"lib.hor\"; let base=99;func build()=>Panel{anchor:7};",
        },
    ];
    let program = try_compile(&modules, Profile::Debug).unwrap();
    let build = program.lookup("main.hor", "build").unwrap();
    let mut vm = Vm::load(program).unwrap();
    vm.initialize().unwrap();
    let Value::Object(h) = vm.call(build, &[]).unwrap() else {
        panic!()
    };
    let obj = vm.heap().object(h).unwrap();
    assert_eq!(obj.shape(), Some("lib.hor::Panel"));
    assert_eq!(obj.get("pivot"), Some(&Value::Int(10)));
}

#[test]
fn dynamic_inputs_are_checked_before_publication() {
    for p in [Profile::Debug, Profile::Dev, Profile::Release] {
        for bad in [Value::Int(6), Value::Bool(true)] {
            let mut vm = load(
                "struct P{@range(1,5) x:int} func build(n:dynamic):dynamic=>P{x:n};",
                p,
            );
            let id = vm.program().lookup("main.hor", "build").unwrap();
            for n in [1, 5] {
                assert!(matches!(
                    vm.call(id, &[Value::Int(n)]),
                    Ok(Value::Object(_))
                ));
            }
            let result = vm.call(id, &[bad]);
            match p {
                Profile::Debug => assert!(matches!(result, Err(Trap::Fault))),
                Profile::Dev => assert_eq!(vm.status(), Status::PendingTick),
                Profile::Release => {
                    assert_eq!(result.unwrap(), Value::Null);
                    assert_eq!(vm.logs().len(), 1);
                }
            }
        }
    }
}
#[test]
fn nested_records_collections_and_table_defaults() {
    let src = r#"
    struct Move {
        phase:Phase={start:2},
        cancel:int=this.phase.start,
        steps:list<Phase>=[{start:3}],
        actions:map<text,Phase>={jab:{start:4}},
        next:Move?,
    }
    struct Phase {start:int, end:int=this.start+1}
    let rows:list<Phase> = table { | start | | 1 | | 5 | };
    let first=Move{};
    let again=Move{next:first};
    let frame=rows[1].end;
    let copy=first.cancel;
    let step=first.steps[0].end;
    let jab=first.actions.jab.end;
    let nested=again.next?.phase.end;
    "#;
    let vm = load(src, Profile::Debug);
    for (i, expected) in [6, 2, 4, 5, 3].into_iter().enumerate() {
        assert_eq!(
            vm.global(Global(3 + i as u32)).unwrap(),
            &Value::Int(expected)
        );
    }
    let [a, b] = [1, 2].map(|g| {
        let Value::Object(h) = vm.global(Global(g)).unwrap() else {
            panic!()
        };
        vm.heap().object(*h).unwrap()
    });
    for key in ["phase", "steps", "actions"] {
        assert_ne!(a.get(key), b.get(key));
    }
}

#[test]
fn nominal_alias_guards_survive_calls_and_collection() {
    let src = r#"
    struct A {name:text="a"}
    struct B {name:text="a"}
    let xs:list<A> = table{|name| |"x"|};
    let by_name:map<text,A>={one:A{}};
    let good=A{};
    let wrong=B{};
    func put(xs:dynamic,x:dynamic) {xs[0]=x;}
    func replace(m:dynamic,x:dynamic){m["one"]=x;}
    func append(x:dynamic){xs.push(x);}
    func take(x:A):A=>x;
    "#;
    for p in [Profile::Debug, Profile::Dev, Profile::Release] {
        for (name, index) in [
            ("put", Some(0)),
            ("replace", Some(1)),
            ("append", None),
            ("take", None),
        ] {
            let mut vm = load(src, p);
            let id = vm.program().lookup("main.hor", name).unwrap();
            vm.heap_mut().set_gc_interval(1.try_into().unwrap());
            vm.finish_tick().unwrap();
            let mut args = index
                .map(|i| vm.global(Global(i)).unwrap().clone())
                .into_iter()
                .collect::<Vec<_>>();
            args.push(vm.global(Global(2)).unwrap().clone());
            vm.call(id, &args).unwrap();
            assert_eq!(vm.status(), Status::Ready);
            *args.last_mut().unwrap() = vm.global(Global(3)).unwrap().clone();
            let before = vm.heap().snapshot().to_bytes();
            let result = vm.call(id, &args);
            match p {
                Profile::Debug => assert!(matches!(result, Err(Trap::Fault))),
                Profile::Dev => assert_eq!(vm.status(), Status::PendingTick),
                Profile::Release => assert_eq!(vm.logs().len(), 1),
            }
            assert_eq!(vm.heap().snapshot().to_bytes(), before);
        }
    }
}

#[test]
fn dynamic_materialization_keeps_order_and_checks_nested_inputs() {
    let src = r#"
 struct Phase{end:int=this.start+1,@range(0,10) start:int=2,tag:text?,...}
 struct Item{phase:Phase,title:text}
 func adapt(raw:dynamic):Item=>raw;
 let source=new {title:"jab",phase:new {bonus:true,start:4}};
 let a=adapt(source);
 let b=adapt(new {phase:new {},title:"kick"});
 let c=adapt(a);
 let end=a.phase.end;
 let other=b.phase.end;
 let missing=b.phase.tag;
 "#;
    let vm = load(src, Profile::Debug);
    assert_eq!(vm.global(Global(4)).unwrap(), &Value::Int(5));
    assert_eq!(vm.global(Global(5)).unwrap(), &Value::Int(3));
    assert_eq!(vm.global(Global(6)).unwrap(), &Value::Null);
    assert_eq!(vm.global(Global(3)), vm.global(Global(1)));
    let Value::Object(obj) = vm.global(Global(1)).unwrap() else {
        panic!()
    };
    let item = vm.heap().object(*obj).unwrap();
    assert_eq!(
        item.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["title", "phase"]
    );
    let Some(Value::Object(phase)) = item.get("phase") else {
        panic!()
    };
    assert_eq!(
        vm.heap()
            .object(*phase)
            .unwrap()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>(),
        ["bonus", "start", "end", "tag"]
    );
    let text = hidl_compiler::mir::print(vm.program().mir()).unwrap();
    assert_eq!(
        hidl_compiler::mir::parse(&text).unwrap(),
        *vm.program().mir()
    );
}

#[test]
fn invalid_dynamic_candidates_never_publish_a_record() {
    let src = r#"struct P{@range(1,4) x:int,n:text?} func adapt(raw:dynamic):P=>raw;
 let unknown=new {x:2,other:0};let wrong=new {x:true};let missing=new {};let high=new {x:5};let bad_note=new {x:2,n:42};"#;
    for index in 0..5 {
        let mut vm = load(src, Profile::Debug);
        let id = vm.program().lookup("main.hor", "adapt").unwrap();
        let input = vm.global(Global(index)).unwrap().clone();
        assert!(
            matches!(vm.call(id, &[input]), Err(Trap::Fault)),
            "case {index}"
        );
    }
}

#[test]
fn shallow_copies_recheck_but_do_not_recompute_stored_fields() {
    let vm = load(
        r#"struct Panel{pivot:int=this.anchor,anchor:int=1,tags:list<int>=[1],...}
   let base=Panel{extra:true,anchor:5};
   let changed=base with {anchor:9};
   let spread=Panel{anchor:4,extra:true} with {anchor:6};
   let a=changed.pivot; let b=base.anchor; let c=changed.anchor; let d=spread.pivot;"#,
        Profile::Debug,
    );
    for (i, v) in [5, 5, 9, 4].into_iter().enumerate() {
        assert_eq!(vm.global(Global(3 + i as u32)).unwrap(), &Value::Int(v));
    }
    let [a, b] = [0, 1].map(|i| {
        let Value::Object(h) = vm.global(Global(i)).unwrap() else {
            panic!()
        };
        vm.heap().object(*h).unwrap()
    });
    assert_eq!(a.get("tags"), b.get("tags"));
    assert_eq!(
        b.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["extra", "anchor", "pivot", "tags"]
    );
}

#[test]
fn move_catalog_checks_one_fresh_default_per_instance_in_declaration_scope() {
    let source = r#"
      var count=0;
      func next():int {count+=1; count}
      struct Move {
        phases:map<text,Phase>,
        @range(0,100) priority:int=10,
        cancellable:bool=false,
        input:text?,
        ...
      }
      /// One phase of a move
      struct Phase {
        animation:text,
        cancel:int=this.commit,
        commit:int=next(),
        notes:list<text>=[],
      }
      let moves:map<text,Move>={jab:{phases:{active:{animation:"punch"},end:{animation:"idle"}},owner:"team"},
        kick:{phases:{active:{animation:"kick",commit:20}},cancellable}};
      let a=moves["jab"]?.phases.active.cancel;
      let b=moves["jab"]?.phases.end.cancel;
      let c=moves["kick"]?.phases.active.cancel;
      let d=moves["jab"]?.priority;
      let e=moves["kick"]?.cancellable;
      let f=moves["jab"]?.input;
    "#;
    for p in [Profile::Debug, Profile::Dev, Profile::Release] {
        let vm = load(source, p);
        assert_eq!(vm.global(Global(0)).unwrap(), &Value::Int(2));
        for (i, expected) in [
            Value::Int(1),
            Value::Int(2),
            Value::Int(20),
            Value::Int(10),
            Value::Bool(true),
            Value::Null,
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(vm.global(Global(2 + i as u32)).unwrap(), expected);
        }
    }
}

#[test]
fn typed_replacement_and_checked_conversion_keep_identity_across_modules() {
    let modules = [
        Module {
            path: "a.hor",
            source: "struct P{x:int=1} func make():P=>P{};",
        },
        Module {
            path: "b.hor",
            source: r#"import { make } from "a.hor"; struct P{x:int=1} var p:P={}; func replace(x:dynamic){p=x;} let foreign=make();"#,
        },
    ];
    let mut vm = Vm::load(try_compile(&modules, Profile::Debug).unwrap()).unwrap();
    vm.initialize().unwrap();
    let original = vm.global(Global(0)).unwrap().clone();
    let foreign = vm.global(Global(1)).unwrap().clone();
    let id = vm.program().lookup("b.hor", "replace").unwrap();
    assert!(matches!(vm.call(id, &[foreign]), Err(Trap::Fault)));
    assert_eq!(vm.global(Global(0)).unwrap(), &original);
}
