//! Compiled code hands its frames to the interpreter instead of reporting a
//! fault. Whatever makes it do so and wherever it is, everything
//! that can be seen afterwards is what the interpreter alone leaves behind.
use super::*;
use hidl_compiler::mir::FnId;
use hidl_runtime::vm::{Limits, Reason};

pub(super) struct Development {
    pub(super) profile: Profile,
    pub(super) program: Rc<Program>,
    pub(super) jit: JitModule,
    counting: JitModule,
    /// None of a program for a debugger.
    image: Option<LoadedAotImage>,
    /// Whether the host has the math functions of the prelude.
    pub(super) math: bool,
}

impl Development {
    pub(super) fn new(program: Program) -> Self {
        let program = Rc::new(program);
        let image = compile_aot_image(&program);
        assert_eq!(image.is_err(), program.symbols().is_some());
        Self {
            profile: program.profile(),
            jit: JitModule::compile(program.clone()).unwrap(),
            counting: JitModule::compile_counting(program.clone()).unwrap(),
            image: image
                .ok()
                .map(|i| LoadedAotImage::from_bytes(&i.image_bytes).unwrap()),
            math: false,
            program,
        }
    }
    /// The interpreter, and machines running compiled code and an image, or
    /// compiled code again where there is none. The last one runs compiled code
    /// that counts, and the interpreter counts as well.
    pub(super) fn vms(&self, limits: Limits) -> [Vm; 4] {
        let make = || Vm::from_shared(self.program.clone(), limits).unwrap();
        let shared = self.image.as_ref().map(|image| image.program().clone());
        let third = shared.map_or_else(make, |p| Vm::from_shared_arc(p, limits).unwrap());
        let mut vms = [make(), make(), third, make()];
        for vm in &mut vms {
            prepare(vm, self.math);
        }
        assert!(self.jit.install(&mut vms[1]));
        assert!(match &self.image {
            Some(image) => image.install(&mut vms[2]),
            None => self.jit.install(&mut vms[2]),
        });
        vms[0].enable_counters();
        vms[3].enable_counters();
        assert!(self.counting.install(&mut vms[3]));
        vms
    }

    /// Those of them whose program can change while it runs. An image is built for good.
    pub(super) fn that_change(&self) -> impl Iterator<Item = Vm> {
        let is_image = self.image.is_some();
        self.vms(Limits::default()).into_iter().enumerate().filter(move |&(at, _)| at != 2 || !is_image).map(|(_, vm)| vm)
    }

    /// The interpreter and compiled code counted the same.
    pub(super) fn same_counts(&self, vms: [&Vm; 4], what: &str) {
        for (id, f) in self.program.mir().functions.iter() {
            let what = format!("{:?} {} in {what}", self.profile, f.name);
            let [vm, native] = [vms[0], vms[3]].map(|vm| (vm.pc_hits(id), vm.pc_allocations(id)));
            assert!(vm.0.is_some());
            assert_eq!(native.0, vm.0, "executions of {what}");
            assert_eq!(native.1, vm.1, "allocations of {what}");
        }
        assert_eq!(
            vms[3].line_execution_counts(),
            vms[0].line_execution_counts()
        );
    }

    /// The same calls on the interpreter, the JIT and an image.
    pub(super) fn check(&self, calls: &[(&str, Vec<Arg>)]) {
        let mut vms = self.vms(Limits::default());
        for (name, args) in calls {
            self.same(&mut vms, name, args, "");
        }
    }
    /// One call with every budget from `first` on until it is enough, `by`
    /// steps at a time. Compiled code leaves at another place each time.
    pub(super) fn sweep(&self, name: &str, args: &[Arg], first: u64, by: usize) {
        for steps in (first..).step_by(by) {
            let limits = Limits {
                steps,
                ..Limits::default()
            };
            let mut vms = self.vms(limits);
            if vms.iter_mut().any(|vm| vm.initialize().is_err()) {
                continue;
            }
            if !self.same(&mut vms, name, args, &format!("with {steps} steps")) {
                return;
            }
        }
    }
    /// Returns whether the budget ran out.
    fn same(&self, vms: &mut [Vm; 4], name: &str, args: &[Arg], how: &str) -> bool {
        let seen = vms.each_mut().map(|vm| Seen::of(vm, name, args));
        self.compare(vms, &seen, &format!("{name}{args:?} {how}"))
    }
    /// The same was seen on all of them. Returns whether the budget ran out.
    pub(super) fn compare(&self, vms: &[Vm; 4], seen: &[Seen; 4], how: &str) -> bool {
        let [expected, jit, image, counting] = seen;
        for (tier, other) in [("T1", jit), ("T2-S", image), ("T1 counting", counting)] {
            let what = format!("{:?} {tier} {how}", self.profile);
            assert_eq!(other.outcome, expected.outcome, "{what}");
            if self.profile != Profile::Release || tier == "T1 counting" {
                assert_eq!(other.steps, expected.steps, "steps of {what}");
            }
            assert_eq!(other.fault, expected.fault, "{what}");
            assert_eq!(other.frames.len(), expected.frames.len(), "{what}");
            for (a, b) in other.frames.iter().zip(&expected.frames) {
                assert_eq!((a.0, a.1.len()), (b.0, b.1.len()), "{what}");
                let symbols = self.program.symbols();
                let locals = symbols.map(|s| s.locals(a.0.0, a.0.1));
                for local in locals.iter().flat_map(|locals| locals.values()) {
                    let register = local.reg as usize;
                    let (a, b) = (&a.1[register], &b.1[register]);
                    assert_eq!(a, b, "{what} {}", local.name);
                }
                for (register, (a, b)) in a.1.iter().zip(&b.1).enumerate() {
                    // Nothing reads the register any more.
                    let unused = a == "Null";
                    assert!(unused || a == b, "{what} r{register} {a} is not {b}");
                }
            }
        }
        self.same_counts(vms.each_ref(), how);
        matches!(&expected.fault, Some(f) if matches!(f.reason, Reason::Steps(_)))
    }
}

/// What a call left behind.
pub(super) struct Seen {
    pub(super) outcome: Outcome,
    steps: u64,
    /// With the frames of every caller.
    fault: Option<Fault>,
    /// The paused frames and what is in their registers.
    frames: Vec<((FnId, u32), Vec<String>)>,
}
impl Seen {
    fn of(vm: &mut Vm, name: &str, args: &[Arg]) -> Self {
        let outcome = call(vm, name, args);
        let seen = Self::after(vm, outcome);
        vm.abandon();
        let _ = vm.finish_tick();
        seen
    }
    /// What there is to see once a run stopped.
    pub(super) fn after(vm: &Vm, outcome: Outcome) -> Self {
        let frames = (0..vm.frames().len()).map(|i| {
            let registers = vm.registers(i).unwrap().iter();
            (
                (vm.frames()[i].function, vm.frames()[i].pc),
                registers.map(|v| deep(vm, v, 3)).collect(),
            )
        });
        Self {
            outcome,
            frames: frames.collect(),
            steps: vm.steps(),
            fault: vm.fault().cloned(),
        }
    }
}
/// A value without its handles, which depend on what else was allocated.
pub(super) fn deep(vm: &Vm, v: &Value, depth: usize) -> String {
    match v {
        Value::Null => "Null".into(),
        Value::Object(_) if depth == 0 => "object".into(),
        Value::Object(h) => {
            let Ok(fields) = vm.heap().object(*h) else {
                return "gone".into();
            };
            let fields = fields.iter();
            let fields = fields.map(|(k, v)| format!("{}: {}", k.as_str(), deep(vm, v, depth - 1)));
            format!("{{{}}}", fields.collect::<Vec<_>>().join(", "))
        }
        Value::List(h) => {
            let items = vm.heap().list(*h).unwrap().iter();
            let items: Vec<_> = items.map(|v| deep(vm, v, depth.max(1) - 1)).collect();
            format!("[{}]", items.join(", "))
        }
        v if v.is_reference() && !matches!(v, Value::Buffer(_) | Value::Closure(_)) => {
            "reference".into()
        }
        v => show(vm, v),
    }
}

/// Everything that leaves compiled code at a place of its own, and a `try`
/// above and below it.
pub(super) const LEAVES: &str = r#"
var log: int = 0;
class Shot(at: f32) { public:
    var x: f32 = at;
    var hits: int = 0;
    var next: Shot = null;
    func move(by: f32): f32 { this.x += by; this.hits += 1; this.x }
    func far(): f32 => this.next.x;
}
func note(n: int): int { log += n; log }
func divide(a: int, b: int): int { note(1); let q = a / b; note(1); q }
func caught(n: int): int {
    var sum: int = 0;
    for (i in 0..n) {
        let one: int = try divide(12, i % 3) else 100;
        sum += one;
        sum += note(i);
    }
    sum
}
func reach(all: list<Shot>, i: int): f32 {
    var sum: f32 = 0.0;
    for (s in all) { sum += s.move(0.5); }
    sum + all[i].x
}
func shots(n: int): list<Shot> {
    let all: list<Shot> = [];
    for (i in 0..n) { all.push(Shot(i as f32)); }
    all
}
func walk(n: int, i: int): f32 => reach(shots(n), i);
func follow(n: int): f32 { let all = shots(n); all[0].next = all[n - 1]; all[0].far() + all[1].far() }
func down(n: int, at: int): int {
    if (n == 0) { return 10 / at; }
    let below = down(n - 1, at);
    note(below) + n
}
func nested(n: int): int {
    var sum: int = 0;
    for (i in 0..n) {
        for (j in 0..i) {
            if ((i + j) % 3 == 0) { continue; }
            sum += i * j - sum / 3;
        }
    }
    sum
}
func lanes(n: int, f: f32): f32 {
    let x: Buffer<f32> = Buffer<f32>(n);
    let y: Buffer<f32> = Buffer<f32>(n);
    for (i in 0..n) { x[i] = (i % 16) as f32 * f; y[i] = 1.0; }
    for (i in 0..n) { y[i] = 2.5 * x[i] + y[i]; }
    var sum: f32 = 0.0;
    for (i in 0..n) { sum = sum + y[i]; }
    sum
}
func many(a: int, b: f32, c: f64, d: bool, v: vec3, q: quat): f32 {
    var p = v;
    var sum = b;
    for (i in 0..a) {
        p = q * p;
        sum += p.x + (c as f32) * (if (d) { 1.0 } else { 2.0 });
        if (i == 5) { sum += (a / (a - 7)) as f32; }
    }
    sum + p.y
}
func emptied(n: int): int {
    let l: list<int> = [1, 2, 3];
    var sum: int = 0;
    for (i in 0..n) { sum = sum * 10 + l.pop(); }
    sum
}
"#;

/// The profiles that have a budget come first.
fn leaves() -> [Development; 3] {
    let profiles = [Profile::Dev, Profile::Debug, Profile::Release];
    profiles.map(|p| Development::new(lists::checked(LEAVES, p)))
}
fn many(a: i64) -> Vec<Arg> {
    let turn = Value::Quat([0.0, 0.6, 0.0, 0.8].into());
    let at = Value::Vec3([1.0, f32::NAN, 3.0]);
    let rest = [
        Value::F32(0.5),
        Value::F64(0.25),
        Value::Bool(true),
        at,
        turn,
    ];
    let mut args = vec![int(a)];
    args.extend(rest.map(V));
    args
}

#[test]
fn faults_leave_the_same_frames() {
    for t in leaves() {
        t.check(&[
            ("divide", vec![int(1), int(0)]),
            ("caught", vec![int(10)]),
            ("walk", vec![int(5), int(4)]),
            ("walk", vec![int(5), int(5)]),
            ("walk", vec![int(5), int(-1)]),
            ("follow", vec![int(3)]),
            ("down", vec![int(20), int(3)]),
            ("down", vec![int(20), int(0)]),
            ("many", many(7)),
            ("many", many(9)),
            ("emptied", vec![int(3)]),
            ("emptied", vec![int(5)]),
            ("lanes", vec![int(40), f32(0.25)]),
            ("caught", vec![int(3)]),
        ]);
    }
}

in_each_profile! { every_exit_goes_on_like_the_interpreter: Dev Debug; }
fn every_exit_goes_on_like_the_interpreter(profile: Profile) {
    let t = &Development::new(lists::checked(LEAVES, profile));
    for (name, args) in [
        // Bounded, so it leaves the budget to whoever calls it.
        ("divide", vec![int(7), int(2)]),
        ("caught", vec![int(5)]),
        ("walk", vec![int(3), int(2)]),
        ("follow", vec![int(3)]),
        ("down", vec![int(5), int(3)]),
        ("nested", vec![int(6)]),
        ("lanes", vec![int(21), f32(0.25)]),
        ("many", many(6)),
        ("emptied", vec![int(5)]),
    ] {
        // `try` itself is interpreted, what it calls is not.
        let id = t.program.lookup(PATH, name).unwrap();
        assert_eq!(t.jit.unsupported(id).is_some(), name == "caught", "{name}");
        t.sweep(name, &args, 1, 1);
    }
}

#[test]
fn endless_code_stops_at_the_same_step() {
    let source = "
        func forever(): int { var n: int = 0; while (true) { n += 1; } n }
        func deeper(n: int): int => deeper(n + 1) + 1;
    ";
    for profile in [Profile::Dev, Profile::Debug] {
        let t = Development::new(lists::checked(source, profile));
        for steps in [1000, 1001, 1002, 1003] {
            let mut vms = t.vms(Limits {
                steps,
                ..Limits::default()
            });
            assert!(t.same(&mut vms, "forever", &[], ""));
        }
        for depth in [10, 500, 65_536] {
            let mut vms = t.vms(Limits {
                depth,
                ..Limits::default()
            });
            t.same(&mut vms, "deeper", &[int(0)], "");
        }
    }
}

/// A loop in which nothing can raise a flag looks at the budget now and then only, and it ends at the same instruction.
#[test]
fn a_budget_ends_between_two_looks_at_the_same_step() {
    for t in &leaves()[..2] {
        for (name, args) in [("nested", vec![int(90)]), ("lanes", vec![int(900), f32(0.25)])] {
            for steps in (900..1200).step_by(7).chain(2040..2070).chain([5000, 5001, 9999]) {
                let limits = Limits { steps, ..Limits::default() };
                let mut vms = t.vms(limits);
                assert!(t.same(&mut vms, name, &args, &format!("with {steps} steps")));
            }
        }
    }
}

/// What a call raises is seen after the first turn of the next loop, also if that one looks now and then only.
#[test]
fn a_flag_raised_before_a_loop_stops_its_first_turn() {
    let source = "
        func count(n: int): int { var sum = 0; for (i in 0..n) { sum += i; } sum }
        func go(n: int): int {
            var sum = 0;
            for (i in 0..n) {
                destroy(i);
                for (j in 0..200) { sum += j; }
                for (j in 0..3) { sum += count(j); }
            }
            sum
        }";
    for profile in [Profile::Dev, Profile::Debug] {
        let t = Development::new(lists::checked(source, profile));
        for at in [0, 1, 7] {
            let mut vms = t.vms(Limits::default());
            for vm in &mut vms {
                let flag = vm.cancellation();
                vm.bindings_mut()
                    .install_effect("destroy", &[("x", "dynamic")], "dynamic", move |_, args| {
                        if args[0] == Value::Int(at) {
                            flag.cancel();
                        }
                        Ok(Value::Null)
                    })
                    .unwrap();
            }
            let seen = vms.each_mut().map(|vm| Seen::of(vm, "go", &[int(10)]));
            for (tier, one) in ["interpreted", "T1", "T2-S", "T1 counting"].into_iter().zip(&seen) {
                let fault = one.fault.as_ref().unwrap_or_else(|| panic!("{tier} went on after turn {at}"));
                assert!(matches!(fault.reason, Reason::Cancelled), "{tier} {fault:?}");
                // The interpreter looks after the call already, and compiled code at the end of the turn that follows. That
                // one counts fewer steps for the same turn, so there can be more or fewer of them.
                let apart = one.steps.abs_diff(seen[0].steps);
                assert!(apart < 8, "{tier} ran {} steps and not {}, cancelled in turn {at}", one.steps, seen[0].steps);
            }
        }
    }
}
