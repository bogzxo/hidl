//! Behaviours read their world through values without a type. They run natively
//! all the same, and do what the interpreter does.
use super::*;
use hidl_compiler::{gameplay::Lifecycle, mir::FnId};
use hidl_runtime::vm::Limits;
use hidl_runtime::{Handle, Object, Root};

const SOURCE: &str = include_str!("../fixtures/behaviours.hor");

fn number(v: &Value) -> f32 {
    match v {
        Value::F32(x) => *x,
        Value::F64(x) => *x as f32,
        Value::Int(x) => *x as f32,
        v => panic!("{v:?} is no number"),
    }
}

pub(super) struct Scene {
    pub(super) vm: Vm,
    pub(super) walker: Handle<Object>,
    seen: Vec<Handle<Object>>,
    /// Like a host that keeps them from tick to tick.
    _held: Vec<Root<Object>>,
}

impl Scene {
    pub(super) fn new(mut vm: Vm, constructor: FnId) -> Self {
        // The mathematics a host adds, which scripts call by a bare name.
        const NAMES: &[(&str, &str)] = &[("a", "f64"), ("b", "f64"), ("c", "f64")];
        macro_rules! math {
            ($($name:literal $count:literal $f:expr;)*) => {$(
                vm.bindings_mut()
                    .install_stateless_effect($name, &NAMES[..$count], "f64", |_, _, args| {
                        let f: fn(&[Value]) -> f32 = $f;
                        Ok(Value::F32(f(args)))
                    })
                    .unwrap();
            )*};
        }
        math! {
            "length" 1 |x| x[0].lanes().unwrap().iter().map(|x| x * x).sum::<f32>().sqrt();
            "clamp" 3 |x| number(&x[0]).clamp(number(&x[1]), number(&x[2]));
            "move_toward" 3 |x| {
                let [from, to, by] = [0, 1, 2].map(|i| number(&x[i]));
                from + (to - from).clamp(-by, by)
            };
        }
        // It does not always do what a script expects.
        vm.bindings_mut()
            .install_stateless_effect("sqrt", &NAMES[..1], "dynamic", |_, _, x| {
                Ok(match number(&x[0]) {
                    -1.0 => return Err(hidl_runtime::bindings::Error::Denied),
                    -2.0 => Value::Text("two".into()),
                    x => Value::F32(x.sqrt()),
                })
            })
            .unwrap();
        vm.bindings_mut()
            .install_effect("destroy", &[("me", "dynamic")], "dynamic", |heap, args| {
                let Value::Object(me) = args[0] else {
                    return Ok(Value::Null);
                };
                heap.set_field(me, "number", Value::Int(77))?;
                Ok(Value::Null)
            })
            .unwrap();
        let has_scene = vm.program().lookup(PATH, "make_scene").is_some();
        let mut make = |name: &str| {
            let id = vm.program().lookup(PATH, name).unwrap();
            let Ok(Value::Object(h)) = vm.call(id, &[]) else {
                panic!("{name}: {:?}", vm.fault());
            };
            h
        };
        // Only some of the scripts ask for what is in the scene.
        let names = ["make_me", "make_input", "make_nodes", "make_scene"];
        let made = names.iter().take(if has_scene { 4 } else { 3 });
        let seen: Vec<_> = made.map(|name| make(name)).collect();
        // An image does not say what a behaviour is, so call its constructor:
        // three parameters left to their defaults, and the world.
        let world = vm.heap_mut().alloc_object().unwrap();
        for (name, &h) in ["me", "input", "nodes", "scene"].iter().zip(&seen) {
            vm.heap_mut()
                .set_field(world, name, Value::Object(h))
                .unwrap();
        }
        let mut args = vec![Value::Null; 3];
        args.extend(vec![Value::Bool(false); 3]);
        args.push(Value::Object(world));
        let Ok(Value::Object(walker)) = vm.call(constructor, &args) else {
            panic!("{:?}", vm.fault());
        };
        let held = seen.iter().chain([&walker]).map(|&h| vm.heap_mut().root(h).unwrap()).collect();
        Self { vm, walker, seen, _held: held }
    }
    pub(super) fn call(&mut self, name: &str, args: &[Value]) -> String {
        match name {
            "ready" => self.hook(Lifecycle::Ready, args),
            "fixed_tick" => self.hook(Lifecycle::FixedTick, args),
            name => self.method(name, args),
        }
    }
    fn hook(&mut self, hook: Lifecycle, args: &[Value]) -> String {
        let result = self.vm.call_lifecycle(self.walker, hook, args);
        self.describe(result.map_err(|e| format!("{e:?}")))
    }
    fn method(&mut self, name: &str, args: &[Value]) -> String {
        let fields = self.vm.heap().object(self.walker).unwrap();
        let Some(&Value::Closure(method)) = fields.get(name) else {
            panic!("no method {name}");
        };
        let result = self.vm.call_closure(method, args);
        self.describe(result.map_err(|e| format!("{e:?}")))
    }
    /// The result or the fault, and everything the behaviour can change.
    fn describe(&mut self, result: Result<Value, String>) -> String {
        let fault = self.vm.fault().map(|f| {
            let span = f.site.span;
            format!(
                "{:?} at {}..{} line {}",
                f.reason, span.start, span.end, f.line
            )
        });
        let result = match (fault, result) {
            (Some(fault), _) => fault,
            (None, Ok(v)) => self.deep(&v, 3),
            (None, Err(e)) => e,
        };
        let world: Vec<String> = [self.walker]
            .iter()
            .chain(&self.seen)
            .map(|&h| self.deep(&Value::Object(h), 3))
            .collect();
        let steps = (self.vm.program().profile() != Profile::Release).then(|| {
            let frames = self.vm.frames().iter();
            (self.vm.steps(), frames.map(|f| f.pc).collect::<Vec<_>>())
        });
        self.vm.abandon();
        let _ = self.vm.finish_tick();
        format!("{result} | {} | {steps:?}", world.join(" | "))
    }
    fn deep(&self, v: &Value, depth: usize) -> String {
        match v {
            Value::Closure(_) => "function".into(),
            Value::Object(_) if depth == 0 => "object".into(),
            Value::Object(h) => {
                let fields = self.vm.heap().object(*h).unwrap();
                let fields = fields
                    .iter()
                    .filter(|(_, v)| !matches!(v, Value::Closure(_)));
                let fields = fields.filter(|(k, _)| !k.as_str().starts_with('$'));
                let fields: Vec<_> = fields
                    .map(|(k, v)| format!("{}: {}", k.as_str(), self.deep(v, depth - 1)))
                    .collect();
                format!("{{{}}}", fields.join(", "))
            }
            Value::Map(h) => {
                let entries = self.vm.heap().map(*h).unwrap().iter();
                let entries = entries.map(|(k, v)| format!("{k}: {}", self.deep(v, 1)));
                format!("<{}>", entries.collect::<Vec<_>>().join(", "))
            }
            v => show(&self.vm, v),
        }
    }
}

/// The same calls on the interpreter, the JIT and an image.
pub(super) fn check(t: &Tiers, calls: &[(&str, Vec<Value>)]) -> Vec<String> {
    for t in &t.development {
        let (_, vms) = run(&t.program, t.vms(Default::default()), calls);
        t.same_counts(vms.each_ref(), "the calls of a behaviour");
    }
    let mut jit = t.vm();
    assert!(t.jit.install(&mut jit));
    let mut image = t.image_vm();
    assert!(t.image.install(&mut image));
    run(&t.program, [t.vm(), jit, image], calls).0
}
/// One call with every budget until it is enough. Returns how much that is.
pub(super) fn sweep(t: &exits::Development, name: &str, args: &[Value]) -> u64 {
    let constructor = t.program.gameplay().behaviours[0].constructor;
    let limits = Limits::default();
    let mut scenes = t.vms(limits).map(|vm| {
        let mut scene = Scene::new(vm, constructor);
        scene.call("ready", &[]);
        scene
    });
    let before = scenes.each_ref().map(|scene| scene.vm.heap().snapshot());
    for budget in 0.. {
        let [vm, jit, image, counting] = [0, 1, 2, 3].map(|i| {
            let scene = &mut scenes[i];
            scene.vm.heap_mut().restore(&before[i]).unwrap();
            scene.vm.set_steps(limits.steps - budget);
            scene.call(name, args)
        });
        assert_eq!(jit, vm, "T1 {name} with {budget} steps");
        assert_eq!(image, vm, "T2-S {name} with {budget} steps");
        assert_eq!(counting, vm, "T1 counting {name} with {budget} steps");
        t.same_counts(scenes.each_ref().map(|scene| &scene.vm), name);
        if !vm.starts_with("Steps(") {
            return budget;
        }
    }
    unreachable!()
}
/// What the first machine says, which all others have to agree with.
fn run<const N: usize>(
    program: &Program,
    vms: [Vm; N],
    calls: &[(&str, Vec<Value>)],
) -> (Vec<String>, [Vm; N]) {
    let walker = &program.gameplay().behaviours[0];
    let mut seen = Vec::new();
    let vms = vms.map(|vm| {
        let mut scene = Scene::new(vm, walker.constructor);
        let mut out = vec![scene.call("ready", &[])];
        for (name, args) in calls {
            out.push(scene.call(name, args));
        }
        seen.push(out);
        scene.vm
    });
    for (i, expected) in seen[0].iter().enumerate() {
        let what = i.checked_sub(1).map_or("ready", |i| calls[i].0);
        for (other, tier) in seen[1..].iter().zip(["T1", "T2-S", "T1 counting"]) {
            assert_eq!(&other[i], expected, "{tier} {what}");
        }
    }
    (seen.swap_remove(0), vms)
}

fn tiers() -> Tiers {
    Tiers::new(SOURCE)
}

#[test]
fn every_function_of_a_behaviour_is_native() {
    let t = tiers();
    let mir = t.program.mir();
    let walker = &t.program.gameplay().behaviours[0];
    let interpreted: Vec<String> = mir
        .functions
        .iter()
        .filter(|(_, f)| f.parent == Some(walker.constructor))
        .filter_map(|(id, f)| Some(format!("{}: {}", f.name, t.jit.unsupported(id)?)))
        .collect();
    assert!(interpreted.is_empty(), "{interpreted:?}");
}

#[test]
fn ticks_agree() {
    let ticks = vec![("fixed_tick", vec![Value::F32(1.0 / 60.0)]); 40];
    let seen = check(&tiers(), &ticks);
    assert!(
        seen.last().unwrap().contains("count: Int(40)"),
        "{}",
        seen[40]
    );
}

#[test]
fn what_is_added_to_is_read_before_the_call() {
    let seen = check(&tiers(), &[("raised", vec![])]);
    assert!(seen.last().unwrap().starts_with("Int(11) "), "{seen:?}");
}

#[test]
fn values_without_a_type_go_everywhere() {
    let mut calls = Vec::new();
    for which in 0..9 {
        calls.push(("pick", vec![Value::Int(which)]));
    }
    for times in 0..7 {
        calls.push(("swap", vec![Value::Int(times)]));
    }
    for value in [
        Value::Null,
        Value::Int(5),
        Value::F32(f32::NAN),
        Value::Vec3([1.0, 2.0, 3.0]),
        Value::Text("text".into()),
    ] {
        calls.push(("pass", vec![value.clone(), Value::Int(20)]));
        calls.push(("remember", vec![value]));
    }
    calls.push(("fall", vec![]));
    calls.push(("deep", vec![Value::Int(30)]));
    calls.push(("grown", vec![]));
    check(&tiers(), &calls);
}

/// An entity that isn't there is `null` for whoever asks for it, and what is read from it says which one is missing.
#[test]
fn an_entity_that_is_not_there_is_null() {
    let seen = check(&tiers(), &[("nobody", vec![]), ("nobody_at_all", vec![])]);
    let said = |of: [bool; 5]| format!("{:?} |", of.map(|one| format!("Bool({one})")));
    assert!(seen[1].starts_with(&said([true, false, true, true, true])), "{}", seen[1]);
    assert!(seen[2].contains("Nobody") && seen[2].contains("line"), "{}", seen[2]);
}

#[test]
fn faults_name_the_same_place() {
    let calls = ["missing", "not_there", "wrong", "not_a_function"].map(|name| (name, vec![]));
    let seen = check(&tiers(), &calls);
    for (seen, reason) in seen[1..]
        .iter()
        .zip(["no member 'nowhere'", "", "Boundary", "Only functions can be called, found"])
    {
        assert!(seen.contains(reason) && seen.contains("line"), "{seen}");
    }
    check(&tiers(), &[("deep", vec![Value::Int(100_000)])]);
}

#[test]
fn a_budget_ends_a_behaviour_at_the_same_step() {
    for t in &tiers().development {
        for (name, args) in [
            ("ready", vec![]),
            ("fixed_tick", vec![Value::F32(1.0 / 60.0)]),
            ("pick", vec![Value::Int(8)]),
            ("pass", vec![Value::Int(5), Value::Int(3)]),
            ("swap", vec![Value::Int(4)]),
            ("fall", vec![]),
            ("remember", vec![Value::Vec3([1.0, 2.0, 3.0])]),
            ("deep", vec![Value::Int(5)]),
            ("grown", vec![]),
            ("missing", vec![]),
            ("not_there", vec![]),
            ("nobody", vec![]),
            ("wrong", vec![]),
            ("not_a_function", vec![]),
        ] {
            sweep(t, name, &args);
        }
    }
}
