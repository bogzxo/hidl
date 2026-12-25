//! One hook of many instances in one go does what one call for each of them
//! does, on every machine, whatever happens to the instances in between.
use super::exits::{Development, deep};
use super::*;
use hidl_compiler::gameplay::Lifecycle;
use hidl_runtime::vm::Limits;
use hidl_runtime::{Handle, Object, Root, Trap, vm::TimerDelay};
use std::time::Duration;

const HOOKS: &str = r#"
var log: int = 0;
class Body() { public: var x: f32 = 0.0; var hits: int = 0; func push(by: f32): f32 { this.x += by; this.x } }
class Shot(at: f32) { public: var x: f32 = at; var next: Shot = null; }
func make_body() => Body();

behaviour Mover(speed: f32 = 120.0, turn: vec2 = vec2(1.0, 0.5), loud: bool = false) {
    var at: vec2 = vec2(0.0, 0.0);
    var way: f32 = 1.0;
    on fixed_tick(dt) {
        this.at = this.at + turn * (this.way * speed * dt);
        if (this.at.x > 8.0) { this.way = -1.0; }
        if (loud) { log += 1; }
    }
}
// What it reads is not typed, and what it makes fills the heap.
behaviour Maker(name: text = "maker", each: int = 3) {
    var shots: Shot = null;
    var made: int = 0;
    on fixed_tick(dt) {
        for (i in 0..each) {
            let shot = Shot(me.push(dt));
            shot.next = this.shots;
            this.shots = shot;
            this.made += 1;
        }
        if (name == "maker") { log += each; }
        if (this.made > 40) { this.shots = null; this.made = 0; }
    }
}
behaviour Thinker(every: int = 3) {
    var turns: int = 0;
    var bag: list<int> = [];
    on fixed_tick(dt) {
        this.turns += 1;
        if (this.turns % every == 0) { await 2fr; this.turns += 100; }
        this.bag.push(this.turns + log);
    }
}
behaviour Breaker(at: int = 4) {
    var turns: int = 0;
    on fixed_tick(dt) {
        this.turns += 1;
        let l: list<int> = [1, 2, 3];
        if (this.turns % at == 0) { log += l[this.turns]; }
        log += l[this.turns % 3];
    }
}
behaviour Quiet(size: int = 1) { var x: int = size; on ready { this.x += 1; } }
"#;

struct Scene {
    vm: Vm,
    instances: Vec<Handle<Object>>,
    roots: Vec<Option<Root<Object>>>,
    waiting: Vec<Handle<hidl_runtime::Coroutine>>,
    /// In one go, and not one call for each.
    each: bool,
    seen: Vec<String>,
}
impl Scene {
    /// None if the budget does not even last for the beginning.
    fn new(program: &Program, mut vm: Vm, each: bool) -> Option<Self> {
        let make = vm.program().lookup(PATH, "make_body").unwrap();
        let Ok(body @ Value::Object(_)) = vm.call(make, &[]) else {
            return None;
        };
        let mut scene = Self {
            vm,
            instances: Vec::new(),
            roots: Vec::new(),
            waiting: Vec::new(),
            each,
            seen: Vec::new(),
        };
        for round in 0..4 {
            let made = [
                ("Mover", vec![Value::F32(90.0 + round as f32)]),
                (
                    "Mover",
                    vec![Value::Null, Value::Vec2([2.0, 0.25]), Value::Bool(true)],
                ),
                ("Quiet", vec![]),
                ("Maker", vec![Value::Null, Value::Int(round)]),
                ("Thinker", vec![Value::Int(2 + round)]),
                ("Mover", vec![]),
                ("Breaker", vec![Value::Int(3 + round)]),
                ("Maker", vec![Value::Text("other".into())]),
            ];
            for (name, args) in made {
                scene.spawn(program, name, &args, &body)?;
            }
        }
        Some(scene)
    }
    /// An image does not say what a behaviour is, so this calls its constructor.
    fn spawn(&mut self, program: &Program, name: &str, args: &[Value], me: &Value) -> Option<()> {
        let mut behaviours = program.gameplay().behaviours.iter();
        let behaviour = behaviours.find(|b| b.name == name).unwrap();
        let count = behaviour.parameters.len();
        let mut all = args.to_vec();
        all.resize(count, Value::Null);
        for i in 0..count {
            all.push(Value::Bool(args.get(i).is_some_and(|v| *v != Value::Null)));
        }
        let world = self.vm.heap_mut().alloc_object().unwrap();
        let heap = self.vm.heap_mut();
        heap.set_field(world, "me", me.clone()).unwrap();
        all.push(Value::Object(world));
        let Ok(Value::Object(h)) = self.vm.call(behaviour.constructor, &all) else {
            return None;
        };
        self.roots.push(Some(self.vm.heap_mut().root(h).unwrap()));
        self.instances.push(h);
        Some(())
    }
    fn tick(&mut self) {
        self.tick_with(&[Value::F32(1.0 / 60.0)]);
    }
    fn tick_with(&mut self, args: &[Value]) {
        let hook = Lifecycle::FixedTick;
        let mut next = 0;
        while next < self.instances.len() {
            let result;
            if self.each {
                let left = &self.instances[next..];
                let mut asked = Vec::new();
                let mut owner = |i| {
                    asked.push(i);
                    Some(i as u64)
                };
                let (count, last) = self.vm.call_lifecycle_each(left, hook, args, &mut owner);
                assert_eq!(asked, (0..count).collect::<Vec<_>>());
                assert!(count == left.len() || last.is_err() || self.vm.fault().is_some());
                next += count;
                result = last;
            } else {
                result = self.vm.call_lifecycle(self.instances[next], hook, args);
                next += 1;
            }
            let ended = result.is_err() || self.vm.fault().is_some();
            if ended || next == self.instances.len() {
                self.note(next, result);
            }
        }
        let _ = self.vm.finish_tick();
        self.go_on();
        self.look();
    }
    /// Those that waited long enough.
    fn go_on(&mut self) {
        self.vm.advance_timers(1, Duration::ZERO).unwrap();
        for h in std::mem::take(&mut self.waiting) {
            match self.vm.timer_delay(h) {
                Ok(Some(TimerDelay::Frames(0)) | None) => {
                    let result = self.vm.resume(h, Value::Null);
                    self.note(usize::MAX, result);
                }
                Ok(Some(_)) => self.waiting.push(h),
                // Gone with a step back in time.
                Err(e) => self.seen.push(format!("{e:?}")),
            }
        }
    }
    fn note(&mut self, index: usize, result: Result<Value, Trap>) {
        let result = match result {
            Err(Trap::Suspended(h)) => {
                self.waiting.push(h);
                format!("waits {:?}", self.vm.timer_delay(h).unwrap())
            }
            result => format!("{result:?}"),
        };
        let steps = self.vm.program().profile() != Profile::Release;
        let steps = steps.then(|| self.vm.steps());
        let fault = self.vm.fault().map(|f| (&f.reason, f.line, format!("{:?}", f.trace)));
        let line = format!("{index} {result} {fault:?} {steps:?}");
        self.seen.push(line);
        self.vm.abandon();
    }
    fn look(&mut self) {
        let show = |&h: &_| deep(&self.vm, &Value::Object(h), 2);
        let all: Vec<_> = self.instances.iter().map(show).collect();
        self.seen.push(all.join("\n"));
    }
    /// Every kind of thing that happens to instances between two ticks.
    fn play(&mut self) {
        self.look();
        (0..3).for_each(|_| self.tick());
        let before = self.vm.heap().snapshot();
        (0..3).for_each(|_| self.tick());
        // Someone else than a script changes what a hook captured.
        self.capture(0, 0, Value::F32(-30.0));
        self.tick();
        // Instances that are gone stay in the list, and their slots are used again.
        for i in [1, 7, 12] {
            self.roots[i] = None;
        }
        (0..4).for_each(|_| self.tick());
        // A number that the compiler did not count on.
        self.tick_with(&[Value::Int(1)]);
        self.tick_with(&[]);
        self.tick();
        // Fields of an instance get more, so that it is of no class any more.
        let heap = self.vm.heap_mut();
        heap.set_field(self.instances[5], "more", Value::Int(1)).unwrap();
        self.tick();
        self.waiting.clear();
        self.vm.heap_mut().restore(&before).unwrap();
        (0..5).for_each(|_| self.tick());
    }
    fn capture(&mut self, instance: usize, plain: usize, v: Value) {
        let hook = self.vm.hook(self.instances[instance], Lifecycle::FixedTick);
        let closure = hook.unwrap().unwrap();
        let heap = self.vm.heap_mut();
        let cells = heap.closure(closure).unwrap().captures.clone();
        let mut cells = cells.iter().filter(|&&c| !heap.cell(c).unwrap().is_reference());
        let cell = *cells.nth(plain).unwrap();
        heap.set_cell(cell, v).unwrap();
    }
    /// How many of the instances have a compiled call noted.
    fn noted(&mut self) -> usize {
        let rows = self.vm.take_hook_rows();
        let hooks = &rows.rows[Lifecycle::FixedTick as usize];
        let count = hooks.iter().filter(|row| row.key != 0).count();
        self.vm.give_hook_rows(rows);
        count
    }
}

/// Plays on every machine in both ways, and gives how many instances each of
/// them had noted in the end.
fn same(t: &Development, limits: Limits, play: impl Fn(&mut Scene)) -> Option<Vec<usize>> {
    let mut expected: Option<Vec<String>> = None;
    let mut noted = Vec::new();
    for each in [false, true] {
        let machines = ["VM", "T1", "T2-S", "T1 counting"];
        let mut vms = Vec::new();
        for (vm, tier) in t.vms(limits).into_iter().zip(machines) {
            let mut scene = Scene::new(&t.program, vm, each)?;
            play(&mut scene);
            noted.push(scene.noted());
            let expected = expected.get_or_insert_with(|| scene.seen.clone());
            for (i, (a, b)) in scene.seen.iter().zip(&*expected).enumerate() {
                assert_eq!(a, b, "{:?} {tier} each {each} {limits:?} at {i}", t.profile);
            }
            assert_eq!(scene.seen.len(), expected.len());
            vms.push(scene.vm);
        }
        t.same_counts([0, 1, 2, 3].map(|i| &vms[i]), "hooks");
    }
    Some(noted)
}

#[test]
fn all_at_once_is_one_after_the_other() {
    for profile in [Profile::Dev, Profile::Debug, Profile::Release] {
        let t = Development::new(in_profile(HOOKS, profile));
        let noted = same(&t, Limits::default(), Scene::play).unwrap();
        // Four have no such hook. Calls one by one and calls that count note nothing.
        assert_eq!(noted[..5], [0; 5], "{profile:?}");
        assert_eq!(noted[7], 0);
        assert!(noted[5] >= 20 && noted[6] == noted[5], "{noted:?}");
    }
}

#[test]
fn a_budget_ends_at_the_same_step_of_the_same_instance() {
    let t = Development::new(in_profile(HOOKS, Profile::Dev));
    let mut ended = 0;
    for steps in (200..6000).step_by(37) {
        let limits = Limits {
            steps,
            ..Limits::default()
        };
        let play = |scene: &mut Scene| (0..3).for_each(|_| scene.tick());
        ended += usize::from(same(&t, limits, play).is_some());
    }
    assert!(ended > 20, "{ended}");
}
