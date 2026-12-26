//! What the scripts of a game do in every tick, one thing at a time: read and
//! write what the host shows of an entity, ask the host, call each other, keep
//! maps, make texts and objects. Each stands beside the same in Rust, where an
//! entity is a struct and a call is a call.
use super::games::{Score, game, next, plain};
use super::*;
use hidl_runtime::{Handle, Object, Root};
use hidl_compiler::gameplay::schema;
use std::collections::HashMap;

/// Entities as the host shows them, and behaviours that live on them.
struct Crowd {
    vm: Vm,
    instances: Vec<Handle<Object>>,
    views: Vec<Handle<Object>>,
    _kept: Vec<Root<Object>>,
}

const DT: f32 = 0.015_625;
/// Where entity `i` starts.
fn place(i: usize) -> [f32; 3] {
    [(i % 32) as f32, 0.0, (i / 32) as f32]
}

impl Crowd {
    /// `behaviours` of the program take turns.
    fn new(program: &Arc<Program>, tier: Option<&JitModule>, count: usize) -> Self {
        let mut vm = machine(program.clone());
        vm.bindings_mut().install_math().expect("math");
        vm.bindings_mut()
            .install_stateless_effect(
                "ground_height",
                &[("x", "f32"), ("z", "f32")],
                "f32",
                |_, _, at| match at {
                    [Value::F32(x), Value::F32(z)] => Ok(Value::F32(ground_height(*x, *z))),
                    _ => Err(hidl_runtime::bindings::Error::Denied),
                },
            )
            .expect("ground_height");
        if let Some(jit) = tier {
            assert!(jit.install(&mut vm));
        }
        let mut kept = Vec::new();
        let shown = |vm: &mut Vm, kept: &mut Vec<Root<Object>>, fields: &[(&str, Value)]| {
            let heap = vm.heap_mut();
            let object = heap.alloc_object().expect("an object");
            for (name, value) in fields {
                heap.set_field(object, name, value.clone()).expect("a field");
            }
            kept.push(heap.root(object).expect("a root"));
            object
        };
        let make = |vm: &mut Vm, name: &str| {
            let id = vm.program().lookup("bench.hor", name).expect(name);
            vm.call(id, &[]).expect(name)
        };
        let input = make(&mut vm, "make_input");
        let hero = shown(&mut vm, &mut kept, &[("id", Value::Int(-1)), ("position", Value::Vec3([16.0, 0.0, 16.0]))]);
        let scene = shown(&mut vm, &mut kept, &[("Hero", Value::Object(hero))]);
        let kinds: Vec<_> = program.gameplay().behaviours.iter().map(|b| b.constructor).collect();
        let (mut instances, mut views) = (Vec::new(), Vec::new());
        for i in 0..count {
            let body = make(&mut vm, "make_body");
            let me = shown(
                &mut vm,
                &mut kept,
                &[
                    ("id", Value::Int(i as i64)),
                    ("name", Value::Null),
                    ("enabled", Value::Bool(true)),
                    ("position", Value::Vec3(place(i))),
                    ("body", body),
                ],
            );
            let world = [
                ("me", Value::Object(me)),
                ("input", input.clone()),
                ("scene", Value::Object(scene)),
            ];
            let made = vm.spawn_behaviour(kinds[i % kinds.len()], &[], &world);
            let made = made.unwrap_or_else(|e| panic!("spawn: {e:?} {:?}", vm.fault()));
            kept.push(vm.heap_mut().root(made).expect("a root"));
            instances.push(made);
            views.push(me);
        }
        vm.finish_tick().expect("the first tick");
        Self { vm, instances, views, _kept: kept }
    }

    /// Everybody where they started, `ticks` ticks, and a digest of where they are.
    fn run(&mut self, ticks: usize) -> u64 {
        for (i, &me) in self.views.iter().enumerate() {
            let heap = self.vm.heap_mut();
            heap.set_field(me, "position", Value::Vec3(place(i))).unwrap();
        }
        timed(|| {
            for _ in 0..ticks {
                let args = [Value::F32(DT)];
                let mut done = 0;
                while done < self.instances.len() {
                    let (count, last) = self.vm.call_lifecycle_each(
                        &self.instances[done..],
                        Lifecycle::FixedTick,
                        &args,
                        &mut |_| None,
                    );
                    if last.is_err() {
                        panic!("{last:?} {:?}", self.vm.fault());
                    }
                    done += count;
                }
                self.vm.finish_tick().expect("tick");
            }
        });
        let mut d = Digest::default();
        for &me in &self.views {
            let Some(Value::Vec3(at)) = self.vm.heap().object(me).unwrap().get("position") else {
                panic!("position")
            };
            at.iter().for_each(|&x| d.write_f32(x));
        }
        d.finish()
    }
}

/// What the host answers. Cheap, so that asking is what is measured.
fn ground_height(x: f32, z: f32) -> f32 {
    x * 0.01 + z * 0.02
}

/// The objects a host gives to scripts, as in Horizon's prelude.
const PRELUDE: &str = r#"
    class InputFrame { public:
        var axes: map<text, f32> = { move_x: 0.5, move_y: -0.25 };
        func axis(action: text): f32 => this.axes[action] ?? (0.0 as f32);
    }
    class BodyView { public:
        var velocity: dynamic = vec3(1.0, 0.0, 0.5);
        var _floor: bool = true;
        func on_floor(): bool => this._floor;
    }
    func make_input() => InputFrame();
    func make_body() => BodyView();
"#;

/// Measures a crowd whose twin moves `(at, velocity)` of one entity by a tick.
fn crowd(
    name: &'static str,
    cfg: &BenchConfig,
    script: &str,
    twin: fn(usize, &mut Entity),
) -> PairedComparison {
    let source = format!("{PRELUDE}{script}");
    let resolution = hidl_compiler::resolve_with_effects(
        &[Module { path: "bench.hor", source: &source }],
        // Names of the 3D world tell the compiler which types its fields have.
        &[&schema::host_names(true)[..], &["ground_height"]].concat(),
    );
    assert!(resolution.errors.is_empty(), "{name}: {:?}", resolution.errors);
    let program = compile_gameplay(&resolution, cfg.profile, &WorldSchema::default());
    let program = Arc::new(program.unwrap_or_else(|e| panic!("{name}: {e:?}")));
    let jit = compiled(&program);
    let (count, ticks) = (cfg.crowd, cfg.crowd_ticks);
    let mut t0 = Crowd::new(&program, None, count);
    let mut t1 = Crowd::new(&program, Some(&jit), count);
    let rust = || {
        let new = |i| {
            // As far apart as entities are that come and go.
            Box::new(Entity { at: place(i), velocity: [1.0, 0.0, 0.5], floor: true, health: 100, steps: 0, heat: 0.0 })
        };
        let mut all: Vec<Box<Entity>> = (0..count).map(new).collect();
        timed(|| {
            for _ in 0..black_box(ticks) {
                for (i, entity) in all.iter_mut().enumerate() {
                    twin(i, entity);
                }
            }
        });
        let mut d = Digest::default();
        all.iter().flat_map(|e| e.at).for_each(|x| d.write_f32(x));
        d.finish()
    };
    // Its own fields go on from sample to sample, so scripts must not let them show.
    measure_paired("f", name, cfg.samples, || t0.run(ticks), Some(|| t1.run(ticks)), rust, rust)
}
struct Entity {
    at: [f32; 3],
    velocity: [f32; 3],
    floor: bool,
    health: i64,
    steps: i64,
    heat: f32,
}
const HERO: [f32; 3] = [16.0, 0.0, 16.0];
fn hunt(e: &mut Entity, speed: f32) {
    let way = [0, 1, 2].map(|k| HERO[k] - e.at[k]);
    let far = way[0] * way[0] + way[2] * way[2];
    if far > 2.0 {
        let by = speed * DT / far.sqrt();
        e.at = [0, 1, 2].map(|k| e.at[k] + way[k] * by);
    } else {
        e.health -= 1;
    }
}

/// Suite (f): `views`, fields of components: read, calculate, write.
pub fn bench_views(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        behaviour Glide {
            expects { body: CharacterBody3D }
            on fixed_tick(dt) {
                me.position = me.position + me.body.velocity * dt;
            }
        }
    "#;
    crowd("views", cfg, SRC, |_, e| {
        e.at = [0, 1, 2].map(|k| e.at[k] + e.velocity[k] * DT);
    })
}

/// Suite (f): `asks`, small questions to objects and functions of the engine.
pub fn bench_asks(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        behaviour Walk {
            expects { body: CharacterBody3D }
            on fixed_tick(dt) {
                let x = input.axis("move_x");
                let z = input.axis("move_y");
                if (me.body.on_floor()) {
                    let at: vec3 = me.position + vec3(x, 0.0, z) * dt;
                    let y: f32 = ground_height(at.x, at.z);
                    me.position = vec3(at.x, y, at.z);
                }
            }
        }
    "#;
    crowd("asks", cfg, SRC, |_, e| {
        // The two axes are found by their names in the script, in Rust by a number.
        let axes = black_box([0.5f32, -0.25]);
        if e.floor {
            let (x, z) = (e.at[0] + axes[0] * DT, e.at[2] + axes[1] * DT);
            e.at = [x, black_box(ground_height as fn(f32, f32) -> f32)(x, z), z];
        }
    })
}

/// Suite (f): `crowd_1k`, 1,000 entities with four kinds of small scripts.
pub fn bench_crowd(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        behaviour Hunter(speed: f32 = 3.0) {
            var health: int = 100;
            on fixed_tick(dt) {
                let way = scene.Hero.position - me.position;
                let far = way.x * way.x + way.z * way.z;
                if (far > 2.0) { me.position = me.position + way * (this.speed * dt / sqrt(far)); }
                else { this.health -= 1; }
            }
        }
        behaviour Glide(speed: f32 = 2.0) {
            expects { body: CharacterBody3D }
            on fixed_tick(dt) {
                if (me.body.on_floor()) { me.position = me.position + me.body.velocity * (this.speed * dt); }
            }
        }
        behaviour Timer(every: int = 30) {
            var steps: int = 0;
            var fired: int = 0;
            on fixed_tick(dt) {
                this.steps += 1;
                if (this.steps >= this.every) { this.steps = 0; this.fired += 1; }
            }
        }
        behaviour Heat(cool: f32 = 0.9) {
            var heat: f32 = 0.0;
            func warmer(by: f32): f32 => this.heat * this.cool + by;
            on fixed_tick(dt) {
                this.heat = this.warmer(dt);
                if (this.heat > 100.0) { me.enabled = false; }
            }
        }
    "#;
    crowd("crowd_1k", cfg, SRC, |i, e| match i % 4 {
        0 => hunt(e, 3.0),
        1 => {
            if e.floor {
                e.at = [0, 1, 2].map(|k| e.at[k] + e.velocity[k] * (2.0 * DT));
            }
        }
        2 => {
            e.steps += 1;
            if e.steps >= 30 {
                e.steps = 0;
                e.health += 1;
            }
        }
        _ => {
            e.heat = e.heat * 0.9 + DT;
            if e.heat > 100.0 {
                e.floor = false;
            }
        }
    })
}

/// Suite (f): `calls`, scripts that call functions of other objects, where a
/// base class decides which.
pub fn bench_calls(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        open class Foe(start: int) { public:
            var health: int = start;
            open func hit(by: int): int { this.health -= by; this.health }
            func heal(by: int) { if (this.health < 50) { this.health += by; } }
        }
        class Armoured(start: int) : Foe(start) { public:
            override func hit(by: int): int { this.health -= by / 2; this.health }
        }
        func strike(foe: Foe, by: int): int {
            let left = foe.hit(by);
            foe.heal(60);
            left
        }
        func run(ticks: int): int {
            let foes: list<Foe> = [];
            for (i in 0..32) {
                if (i % 2 == 0) { foes.push(Foe(100 + i)); } else { foes.push(Armoured(100 + i)); }
            }
            var sum: int = 0;
            for (tick in 0..ticks * 4) {
                for (foe in foes) { sum += strike(foe, tick % 7 + 1); }
            }
            sum
        }
    "#;
    trait Hit {
        fn hit(&mut self, by: i64) -> i64;
        fn heal(&mut self, by: i64);
    }
    struct Foe(i64);
    struct Armoured(i64);
    impl Hit for Foe {
        fn hit(&mut self, by: i64) -> i64 {
            self.0 -= by;
            self.0
        }
        fn heal(&mut self, by: i64) {
            if self.0 < 50 {
                self.0 += by;
            }
        }
    }
    impl Hit for Armoured {
        fn hit(&mut self, by: i64) -> i64 {
            self.0 -= by / 2;
            self.0
        }
        fn heal(&mut self, by: i64) {
            if self.0 < 50 {
                self.0 += by;
            }
        }
    }
    fn twin(ticks: i64) -> Score {
        let new = |i: i64| -> Box<dyn Hit> {
            if i % 2 == 0 { Box::new(Foe(100 + i)) } else { Box::new(Armoured(100 + i)) }
        };
        let mut foes: Vec<_> = black_box((0..32).map(new).collect());
        let mut sum = 0;
        for tick in 0..ticks * 4 {
            for foe in &mut foes {
                sum += foe.hit(tick % 7 + 1);
                foe.heal(60);
            }
        }
        Score::Int(sum)
    }
    game("calls", cfg, SRC, twin, twin)
}

/// Suite (f): `maps`, counting by name.
pub fn bench_maps(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func run(ticks: int): int {
            let names: list<text> = ["wood", "stone", "iron", "gold", "arrows", "bread", "rope", "torch"];
            let bag: map<text, int> = {};
            for (name in names) { bag[name] = 0; }
            var sum: int = 0;
            for (tick in 0..ticks * 16) {
                let name = names[tick % 8];
                bag[name] = (bag[name] ?? 0) + tick % 5;
                if ((bag["gold"] ?? 0) > 100) { bag["gold"] = 0; sum += 1; }
            }
            for (name in names) { sum = sum * 3 + (bag[name] ?? 0); }
            sum
        }
    "#;
    fn twin(ticks: i64) -> Score {
        let names = ["wood", "stone", "iron", "gold", "arrows", "bread", "rope", "torch"].map(String::from);
        let mut bag: HashMap<String, i64> = names.iter().map(|name| (name.clone(), 0)).collect();
        let mut sum = 0;
        for tick in 0..ticks * 16 {
            *bag.entry(names[tick as usize % 8].clone()).or_default() += tick % 5;
            let gold = bag.get_mut("gold").expect("gold");
            if *gold > 100 {
                *gold = 0;
                sum += 1;
            }
        }
        Score::Int(names.iter().fold(sum, |sum, name| sum * 3 + bag[name]))
    }
    game("maps", cfg, SRC, twin, twin)
}

/// Suite (f): `texts`, a line on the screen made anew in every tick.
pub fn bench_texts(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func status(tick: int, ticks: int): text => $"Score {tick / 3} of {ticks}, lives {tick % 4}";
        func run(ticks: int): int {
            var shown: text = "";
            var changes: int = 0;
            for (tick in 0..ticks * 4) {
                let line: text = status(tick, ticks);
                if (line != shown) { shown = line; changes += 1; }
                if (tick % 2 == 0 && shown == "Score 1 of 0, lives 0") { changes += 100; }
            }
            changes
        }
    "#;
    fn twin(ticks: i64) -> Score {
        let (mut shown, mut changes) = (String::new(), 0);
        for tick in 0..ticks * 4 {
            let line = format!("Score {} of {ticks}, lives {}", tick / 3, tick % 4);
            if line != shown {
                shown = line;
                changes += 1;
            }
            if tick % 2 == 0 && shown == "Score 1 of 0, lives 0" {
                changes += 100;
            }
        }
        Score::Int(changes)
    }
    game("texts", cfg, SRC, twin, twin)
}

/// Suite (f): `makes`, objects and lists that are gone again soon.
pub fn bench_makes(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        class Bolt(from: vec3, way: vec3, power: int) { public:
            var at: vec3 = from;
            var speed: vec3 = way;
            var damage: int = power;
        }
        func next(seed: int): int => (seed * 1103515245 + 12345) % 2147483648;
        func volley(seed: int): list<Bolt> {
            let bolts: list<Bolt> = [];
            for (i in 0..4) { bolts.push(Bolt(vec3(i as f32, 0.0, 0.0), vec3(1.0, 0.5, 0.0), seed / 65536 % 10 + i)); }
            bolts
        }
        func run(ticks: int): int {
            var seed: int = 5;
            var sum: int = 0;
            for (tick in 0..ticks * 4) {
                seed = next(seed);
                for (bolt in volley(seed)) { if (bolt.at.x + bolt.speed.y > 1.0) { sum += bolt.damage; } }
            }
            sum
        }
    "#;
    struct Bolt {
        at: [f32; 3],
        speed: [f32; 3],
        damage: i64,
    }
    #[inline(never)]
    fn volley(seed: i64) -> Vec<Box<Bolt>> {
        let mut bolts = Vec::new();
        for i in 0..4 {
            let damage = seed / 65536 % 10 + i;
            bolts.push(Box::new(Bolt { at: [i as f32, 0.0, 0.0], speed: [1.0, 0.5, 0.0], damage }));
        }
        bolts
    }
    fn twin(ticks: i64) -> Score {
        let (mut seed, mut sum) = (5, 0);
        for _ in 0..ticks * 4 {
            seed = next(seed);
            for bolt in volley(seed) {
                if bolt.at[0] + bolt.speed[1] > 1.0 {
                    sum += bolt.damage;
                }
            }
        }
        Score::Int(sum)
    }
    game("makes", cfg, SRC, twin, twin)
}

/// Suite (f): `swarm`, vectors of three lanes with the functions of the engine.
pub fn bench_swarm(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func run(ticks: int): f32 {
            let dt: f32 = 0.015625;
            var at: vec3 = vec3(1.0, 2.0, 3.0);
            var speed: vec3 = vec3(0.0, 0.0, 0.0);
            let goal: vec3 = vec3(4.0, 0.0, -2.0);
            for (tick in 0..ticks * 16) {
                let way: vec3 = goal - at;
                let far: f32 = sqrt(way.x * way.x + way.y * way.y + way.z * way.z);
                speed = speed * 0.98 + way * (4.0 * dt / max(far, 0.5));
                at = at + speed * dt;
                if (far < 0.25) { at = vec3(clamp(at.x, 0.0, 1.0), at.y, 3.0); }
            }
            at.x + at.y * 10.0 + at.z * 100.0
        }
    "#;
    fn twin(ticks: i64, c: impl Fn(f32) -> f32) -> Score {
        let (mut at, mut speed, goal) = ([1.0f32, 2.0, 3.0], [0.0f32; 3], [4.0f32, 0.0, -2.0]);
        for _ in 0..ticks * 16 {
            let way = [0, 1, 2].map(|k| c(goal[k] - at[k]));
            let far = c((way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt());
            let by = 4.0 * DT / far.max(0.5);
            speed = [0, 1, 2].map(|k| c(speed[k] * 0.98 + way[k] * by));
            at = [0, 1, 2].map(|k| c(at[k] + speed[k] * DT));
            if far < 0.25 {
                at = [at[0].clamp(0.0, 1.0), at[1], 3.0];
            }
        }
        Score::Float(at[0] + at[1] * 10.0 + at[2] * 100.0)
    }
    game("swarm", cfg, SRC, |n| twin(n, plain), |n| twin(n, canonical_f32))
}
