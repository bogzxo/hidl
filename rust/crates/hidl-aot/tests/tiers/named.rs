//! Compiled code goes from object to object by names on its own, and calls small
//! methods it finds there. The host changes everything on such a way between two
//! calls: each scenario first runs a script so that the ways are known, then
//! changes the world, and runs it again on every tier.
use super::behaviours::Scene;
use super::*;
use hidl_runtime::{Handle, Object, vm::Limits};

const NAMED: &str = r#"
class Input() { public:
    var axes: map<text, f32> = { left: 0.25, right: 0.75 };
    func axis(action: text): f32 => this.axes[action] ?? (0.5 as f32);
}
open class Body() { public:
    var velocity: vec3 = vec3(1.0, 2.0, 3.0);
    var speed: f32 = 4.0;
    var floor: bool = true;
    func on_floor(): bool => this.floor;
    open func root(): f32 => sqrt(this.speed);
    open func faster(by: f32): f32 { this.speed += by; this.speed }
}
class Truck: Body() { public:
    var load: f32 = 3.0;
    override func root(): f32 => this.load;
    override func faster(by: f32): f32 { this.load += by; base.faster(by * 0.5) }
}
class Me() { public: var body = Body(); var position: vec3 = vec3(0.0, 0.0, 0.0); var n: int = 0; }
class Garage() { public: var truck = Truck(); var body = Body(); }

func make_me() => Me();
func make_input() => Input();
func make_nodes() => Garage();

behaviour Walker(a: int = 1, b: int = 2, c: int = 3) {
    var hits: int = 0;
    var target: dynamic = null;
    func moves(): vec3 {
        let v: vec3 = me.body.velocity;
        me.position = me.position + v * 0.5;
        this.hits += 1;
        let at: vec3 = me.position;
        at
    }
    func stays(): int { me.position = me.position; me.n = me.n; let n: int = me.n; n }
    func asks(): f32 {
        let x: f32 = input.axis("left");
        let y: f32 = input.axis("nowhere");
        if (me.body.on_floor()) { return x + y * 10.0; }
        x
    }
    func rooted(): f32 { let x: f32 = me.body.root(); this.hits += 1; x }
    func drives(): f32 { let x: f32 = me.body.faster(0.5); me.body.faster(0.25); x }
    func garage() { me.body = nodes.truck; }
    func parked() { me.body = nodes.body; }
    func lost(): bool => this.target == null;
    func instead() => this.target ?? 5;
    func hit() { this.hits += 1; }
    func pinged(): int { this.target ?? this.hit(); this.hits }
    // What is found once has to be there on each way that leads on from it.
    func rounds(): f32 {
        var total: f32 = 0.0;
        for (i in 0..4) {
            if (i % 2 == 1) { me.position = me.position + vec3(1.0, 0.0, 0.0); }
            let at: vec3 = me.position;
            total += at.x;
            let n: int = me.n;
            if (n > 1000) return total;
            total += input.axis("left") + input.axis("right");
        }
        let at: vec3 = me.position;
        total + at.x
    }
    func ping() => 1;
    func pong() => 2;
}
"#;
const WAYS: [&str; 9] =
    ["moves", "stays", "asks", "rooted", "drives", "lost", "instead", "pinged", "rounds"];

fn tiers() -> Tiers {
    let t = Tiers::new(NAMED);
    let mir = t.program.mir();
    for name in WAYS {
        let (id, _) = mir.functions.iter().find(|(_, f)| f.name == name).unwrap();
        assert_eq!(t.jit.unsupported(id), None, "{name}");
    }
    t
}
/// What a scenario says on the interpreter, which all other machines agree with.
fn same(t: &Tiers, scenario: impl Fn(&mut Scene) -> Vec<String>) -> Vec<String> {
    let constructor = t.program.gameplay().behaviours[0].constructor;
    let run = |vm: Vm| scenario(&mut Scene::new(vm, constructor));
    let expected = run(t.vm());
    let mut vm = t.vm();
    assert!(t.jit.install(&mut vm));
    assert_eq!(run(vm), expected, "T1");
    let mut vm = t.image_vm();
    assert!(t.image.install(&mut vm));
    assert_eq!(run(vm), expected, "T2-S");
    for t in &t.development {
        let mut vms = t.vms(Limits::default()).map(|vm| Scene::new(vm, constructor));
        let [vm, jit, image, counting] = vms.each_mut().map(&scenario);
        assert_eq!(jit, vm, "T1 {:?}", t.profile);
        assert_eq!(image, vm, "T2-S {:?}", t.profile);
        assert_eq!(counting, vm, "T1 counting {:?}", t.profile);
        t.same_counts(vms.each_ref().map(|scene| &scene.vm), "a scenario");
    }
    expected
}
fn all(scene: &mut Scene) -> Vec<String> {
    WAYS.map(|name| scene.call(name, &[])).into()
}
fn field(vm: &Vm, h: Handle<Object>, name: &str) -> Value {
    vm.heap().object(h).unwrap().get(name).unwrap().clone()
}
fn object(vm: &Vm, h: Handle<Object>, name: &str) -> Handle<Object> {
    match field(vm, h, name) {
        Value::Object(h) => h,
        v => panic!("{name} is {v:?}"),
    }
}
/// What the behaviour sees by this name, as `me` or `input`.
fn shown(scene: &Scene, name: &str) -> Handle<Object> {
    object(&scene.vm, object(&scene.vm, scene.walker, "$hidl.world"), name)
}
/// In place of the instance `me` one without a class, as a host makes them.
fn plain_me(scene: &mut Scene) -> Handle<Object> {
    let body = field(&scene.vm, shown(scene, "me"), "body");
    let world = object(&scene.vm, scene.walker, "$hidl.world");
    let heap = scene.vm.heap_mut();
    let me = heap.alloc_object().unwrap();
    for (name, value) in [("n", Value::Int(3)), ("body", body), ("position", Value::Vec3([5.0; 3]))] {
        heap.set_field(me, name, value).unwrap();
    }
    heap.set_field(world, "me", Value::Object(me)).unwrap();
    me
}

#[test]
fn a_host_changes_what_is_on_the_way() {
    type Change = fn(&mut Scene);
    fn axes(scene: &Scene) -> Handle<hidl_runtime::Map> {
        let Value::Map(h) = field(&scene.vm, shown(scene, "input"), "axes") else {
            panic!("a map")
        };
        h
    }
    let changes: [Change; 15] = [
        |_| (),
        |s| {
            plain_me(s);
        },
        // The slots move to make room.
        |s| {
            let me = plain_me(s);
            for name in ["a", "b", "c", "d", "e", "f", "g", "h"] {
                s.vm.heap_mut().set_field(me, name, Value::Int(1)).unwrap();
            }
        },
        // Those behind it move down.
        |s| {
            let me = plain_me(s);
            s.call("moves", &[]);
            s.vm.heap_mut().remove_field(me, "n").unwrap();
            s.vm.heap_mut().set_field(me, "n", Value::Int(9)).unwrap();
        },
        // Values of other types.
        |s| {
            let me = shown(s, "me");
            s.vm.heap_mut().set_field(me, "position", Value::Int(3)).unwrap();
        },
        |s| {
            let me = plain_me(s);
            s.vm.heap_mut().set_field(me, "n", Value::F32(3.0)).unwrap();
        },
        |s| {
            let me = plain_me(s);
            s.vm.heap_mut().set_field(me, "body", Value::Null).unwrap();
        },
        // Another body, whose class has other methods, and back.
        |s| {
            s.call("garage", &[]);
        },
        |s| {
            s.call("garage", &[]);
            all(s);
            s.call("parked", &[]);
        },
        // A method of the instance is not that of its class any more.
        |s| {
            let body = object(&s.vm, shown(s, "me"), "body");
            let other = field(&s.vm, body, "faster");
            s.vm.heap_mut().set_field(body, "root", other).unwrap();
        },
        // The map gets more entries, loses one, and is another one.
        |s| {
            let h = axes(s);
            for name in ["a", "b", "c", "d", "e", "f", "nowhere"] {
                s.vm.heap_mut().map_insert(h, name, Value::F32(7.0)).unwrap();
            }
        },
        |s| {
            let h = axes(s);
            s.vm.heap_mut().map_remove(h, "left").unwrap();
        },
        |s| {
            let h = axes(s);
            s.vm.heap_mut().map_insert(h, "left", Value::F32(-2.0)).unwrap();
        },
        |s| {
            let input = shown(s, "input");
            let heap = s.vm.heap_mut();
            let h = heap.alloc_map().unwrap();
            heap.map_insert(h, "right", Value::F32(1.0)).unwrap();
            heap.map_insert(h, "left", Value::Text("left".into())).unwrap();
            heap.set_field(input, "axes", Value::Map(h)).unwrap();
        },
        // What the map was is gone, and its place may be another one's.
        |s| {
            let input = shown(s, "input");
            let heap = s.vm.heap_mut();
            let h = heap.alloc_map().unwrap();
            heap.map_insert(h, "left", Value::F32(8.0)).unwrap();
            heap.set_field(input, "axes", Value::Map(h)).unwrap();
            s.vm.finish_tick().unwrap();
        },
    ];
    let t = tiers();
    for change in changes {
        let seen = same(&t, |scene| {
            let mut out = all(scene);
            out.extend(all(scene));
            change(scene);
            out.extend(all(scene));
            out.extend(all(scene));
            out
        });
        assert_eq!(seen.len(), 4 * WAYS.len());
    }
}

/// A host copies only what a script changed, so it has to be told of each change
/// and of nothing else.
#[test]
fn a_host_hears_of_every_write() {
    let seen = same(&tiers(), |scene| {
        let me = plain_me(scene);
        all(scene);
        let mut out = Vec::new();
        for name in ["stays", "moves", "stays", "moves", "moves"] {
            let before = scene.vm.heap_mut().watch(me).unwrap();
            scene.vm.heap_mut().take_touched(|_| ());
            scene.call(name, &[]);
            let heap = scene.vm.heap_mut();
            let changed = heap.written(me) != Some(before);
            let watched = heap.is_watched(me);
            let mut told = 0;
            heap.take_touched(|_| told += 1);
            out.push(format!("{name} {changed} {watched} {told}"));
            // Nobody watches it now.
            let before = scene.vm.heap_mut().written(me);
            scene.call(name, &[]);
            out.push(format!("{}", scene.vm.heap_mut().written(me) != before));
        }
        out
    });
    assert_eq!(seen[..4], ["stays false true 0", "false", "moves true false 1", "true"]);
}

#[test]
fn a_snapshot_keeps_what_names_led_to() {
    same(&tiers(), |scene| {
        plain_me(scene);
        all(scene);
        let snapshot = scene.vm.heap().snapshot();
        let bytes = snapshot.to_bytes();
        let mut out = all(scene);
        out.extend(all(scene));
        assert_eq!(snapshot.to_bytes(), bytes, "written through a shared page");
        scene.vm.heap_mut().restore(&snapshot).unwrap();
        let again = all(scene);
        out.extend(all(scene));
        assert_eq!(snapshot.to_bytes(), bytes, "written after the restore");
        let said = |s: &String| s.split(" | ").next().unwrap().to_owned();
        let first: Vec<_> = out[..WAYS.len()].iter().map(said).collect();
        assert_eq!(again.iter().map(said).collect::<Vec<_>>(), first);
        out.extend(again);
        out
    });
}

/// Compiled code doesn't get to the slots of an instance with a method of its
/// own. A look whether one of its fields is null must notice that.
#[test]
fn a_field_out_of_reach_is_no_answer() {
    let seen = same(&tiers(), |scene| {
        let looks = ["lost", "instead", "pinged"];
        let mut out: Vec<_> = looks.map(|name| scene.call(name, &[])).into();
        let other = field(&scene.vm, scene.walker, "pong");
        let walker = scene.walker;
        scene.vm.heap_mut().set_field(walker, "ping", other).unwrap();
        out.extend(looks.map(|name| scene.call(name, &[])));
        out
    });
    for (seen, expected) in seen[3..].iter().zip(["Bool(true)", "Int(5)", "Int(2)"]) {
        assert!(seen.starts_with(expected), "{seen}");
    }
}

/// The host has a `sqrt` of its own. A function that has no math in it calls a
/// method that has.
#[test]
fn a_method_uses_the_math_of_its_host() {
    let t = tiers();
    let own = |t: &Tiers| {
        same(t, |scene| {
            let body = object(&scene.vm, shown(scene, "me"), "body");
            scene.vm.heap_mut().set_field(body, "speed", Value::F32(-2.0)).unwrap();
            vec![scene.call("rooted", &[]), scene.call("rooted", &[])]
        })
    };
    // It gives a text there.
    assert!(own(&t)[1].contains("line"), "{}", own(&t)[1]);
}

/// Compiled code leaves in the middle of each way.
#[test]
fn a_budget_ends_a_way_by_names_at_the_same_step() {
    for t in &tiers().development {
        for name in WAYS {
            super::behaviours::sweep(t, name, &[]);
        }
    }
}
