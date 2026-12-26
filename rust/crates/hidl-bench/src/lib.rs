//! Phase 0 Truth & Measurement Harness for the HIDL AOT & Performance Plan.
//!
//! Runs paired-sample benchmarks with median + 95%-CI statistics and bit-exact
//! digest verification across:
//! - **T0**: HIDL bytecode VM (`hidl-runtime`)
//! - **T1**: HIDL Cranelift JIT (`hidl-native`, where eligible)
//! - **T2-S**: the same code loaded from a `.hni` image (`hidl-aot`)
//! - **R1**: Rust native twin
//! - **R2**: Rust semantics-matched twin (wrapping `i64`, explicit zero-divisor
//!   checks, canonical positive quiet NaN at stores)

use hidl_aot::{LoadedAotImage, compile_aot_image};
use hidl_compiler::{
    Module, Profile, Program,
    bytecode::{compile_gameplay, compile_report},
    compile,
    gameplay::{Lifecycle, WorldSchema},
    mir::FnId,
    resolve,
    types::TypingMode,
};
use hidl_native::JitModule;
use hidl_runtime::{
    BufferData, PortableValue, Trap, Value, Vm, buffer::BufferElem, pool::WorkerPool, vm::Limits,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::BTreeMap,
    hint::black_box,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

mod daily;
pub use daily::{
    bench_asks, bench_calls, bench_crowd, bench_makes, bench_maps, bench_swarm, bench_texts, bench_views,
};
mod games;
pub use games::{bench_battle, bench_bodies, bench_enemies, bench_particles, bench_party, bench_paths, bench_patrol, bench_tiles, bench_watch};

/// Canonical positive quiet NaN bit patterns matching HIDL VM & Cranelift (H1).
pub const CANONICAL_NAN_F32_BITS: u32 = 0x7fc0_0000;
pub const CANONICAL_NAN_F64_BITS: u64 = 0x7ff8_0000_0000_0000;

/// Canonicalize `f32` NaN to the positive quiet NaN bit pattern.
#[inline]
pub fn canonical_f32(v: f32) -> f32 {
    if v.is_nan() {
        f32::from_bits(CANONICAL_NAN_F32_BITS)
    } else {
        v
    }
}

/// Canonicalize `f64` NaN to the positive quiet NaN bit pattern.
#[inline]
pub fn canonical_f64(v: f64) -> f64 {
    if v.is_nan() {
        f64::from_bits(CANONICAL_NAN_F64_BITS)
    } else {
        v
    }
}

/// Semantics-matched `i64` division with explicit zero-divisor check and `MIN / -1` wrap.
#[inline]
pub fn checked_div_i64(a: i64, b: i64) -> Result<i64, Trap> {
    if b == 0 {
        return Err(Trap::Fault);
    }
    Ok(a.wrapping_div(b))
}

/// Semantics-matched `i64` remainder with explicit zero-divisor check and `MIN % -1 == 0`.
#[inline]
pub fn checked_rem_i64(a: i64, b: i64) -> Result<i64, Trap> {
    if b == 0 {
        return Err(Trap::Fault);
    }
    if a == i64::MIN && b == -1 {
        Ok(0)
    } else {
        Ok(a % b)
    }
}

/// Incremental FNV-1a 64-bit digest for deterministic cross-tier output checks.
#[derive(Clone, Copy, Debug)]
pub struct Digest(u64);

impl Default for Digest {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Digest {
    #[inline]
    pub fn write_u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    #[inline]
    pub fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }

    #[inline]
    pub fn write_f32(&mut self, v: f32) {
        self.write_u64(u64::from(canonical_f32(v).to_bits()));
    }

    #[inline]
    pub fn write_f64(&mut self, v: f64) {
        self.write_u64(canonical_f64(v).to_bits());
    }

    #[inline]
    pub fn finish(self) -> u64 {
        self.0
    }
}

/// Summary statistics for a series of timed samples in nanoseconds.
#[derive(Clone, Debug)]
pub struct SampleStats {
    pub samples_ns: Vec<f64>,
    pub median_ns: f64,
    pub ci95_low_ns: f64,
    pub ci95_high_ns: f64,
}

impl SampleStats {
    /// Compute median and a 95% confidence interval for the median / mean.
    ///
    /// Uses the normal-approximation t-interval around the median when `n < 2`,
    /// and a Student-t 95% CI around the median (with MAD-scaled standard error)
    /// bounded by `[min, max]` for `n >= 2`.
    pub fn from_samples(mut samples_ns: Vec<f64>) -> Self {
        assert!(!samples_ns.is_empty(), "need at least one timing sample");
        samples_ns.sort_by(|a, b| a.total_cmp(b));
        let n = samples_ns.len();
        let median_ns = if n % 2 == 1 {
            samples_ns[n / 2]
        } else {
            0.5 * (samples_ns[n / 2 - 1] + samples_ns[n / 2])
        };
        if n == 1 {
            return Self {
                samples_ns,
                median_ns,
                ci95_low_ns: median_ns,
                ci95_high_ns: median_ns,
            };
        }
        let mean = samples_ns.iter().sum::<f64>() / n as f64;
        let var = samples_ns
            .iter()
            .map(|&x| (x - mean) * (x - mean))
            .sum::<f64>()
            / (n - 1) as f64;
        let se = (var / n as f64).sqrt();
        // Two-sided 95% Student-t critical values for small df.
        let t_crit = match n - 1 {
            1 => 12.706,
            2 => 4.303,
            3 => 3.182,
            4 => 2.776,
            5 => 2.571,
            6 => 2.447,
            7 => 2.365,
            8 => 2.306,
            9 => 2.262,
            10..=15 => 2.160,
            16..=30 => 2.045,
            _ => 1.960,
        };
        let half = t_crit * se;
        let ci95_low_ns = (median_ns - half).max(samples_ns[0]);
        let ci95_high_ns = (median_ns + half).min(samples_ns[n - 1]);
        Self {
            samples_ns,
            median_ns,
            ci95_low_ns,
            ci95_high_ns,
        }
    }
}

/// Paired-sample benchmark report comparing HIDL tiers against Rust twins.
#[derive(Clone, Debug)]
pub struct PairedComparison {
    pub suite: &'static str,
    pub name: &'static str,
    pub digest: u64,
    pub vm_t0: SampleStats,
    pub jit_t1: Option<SampleStats>,
    pub aot_t2s: Option<SampleStats>,
    pub rust_r1: SampleStats,
    pub rust_r2: SampleStats,
    pub ratio_t0_r2: f64,
    pub ratio_t1_r2: Option<f64>,
    pub ratio_t2s_r2: Option<f64>,
}

/// Cold-launch latency comparison: NativeAOT (`LoadedAotImage::from_bytes` + run)
/// vs source compilation (`compile` from `.hor` + `Vm::load` + run).
#[derive(Clone, Debug)]
pub struct ColdLaunchComparison {
    pub digest: u64,
    pub source_compile_and_run: SampleStats,
    pub aot_load_and_run: SampleStats,
    pub speedup: f64,
    pub image_bytes_len: usize,
}

/// Configuration controlling problem sizes and sample counts.
#[derive(Clone, Copy, Debug)]
pub struct BenchConfig {
    /// What the VM and compiled code run. Release, or how a game is developed.
    pub profile: Profile,
    /// Number of paired samples (default 9 for benchmark runs, >= 1 for tests).
    pub samples: usize,
    pub int_hash_n: i64,
    pub mandel_size: i64,
    pub vec2_n: i64,
    pub class_fields_n: i64,
    pub shape_alloc_n: i64,
    pub enum_switch_n: i64,
    pub mover_entities: usize,
    pub mover_ticks: usize,
    pub saxpy_len: usize,
    pub par_map_len: usize,
    pub timer_count: usize,
    /// Ticks of each of the five games.
    pub game_ticks: i64,
    /// Entities with a script each, and their ticks.
    pub crowd: usize,
    pub crowd_ticks: usize,
}

impl Default for BenchConfig {
    fn default() -> Self {
        Self {
            profile: Profile::Release,
            samples: 9,
            int_hash_n: 200_000,
            mandel_size: 32,
            vec2_n: 100_000,
            class_fields_n: 50_000,
            shape_alloc_n: 50_000,
            enum_switch_n: 50_000,
            mover_entities: 10_000,
            mover_ticks: 10,
            saxpy_len: 32_768,
            par_map_len: 4_096,
            timer_count: 1_000,
            game_ticks: 300,
            crowd: 1_000,
            crowd_ticks: 10,
        }
    }
}

impl BenchConfig {
    /// Lightweight configuration for fast CI/unit-test verification.
    pub fn smoke() -> Self {
        Self {
            profile: Profile::Release,
            samples: 3,
            int_hash_n: 2_000,
            mandel_size: 16,
            vec2_n: 2_000,
            class_fields_n: 500,
            shape_alloc_n: 500,
            enum_switch_n: 500,
            mover_entities: 64,
            mover_ticks: 3,
            saxpy_len: 512,
            par_map_len: 512,
            timer_count: 64,
            game_ticks: 100,
            crowd: 32,
            crowd_ticks: 3,
        }
    }
}

fn bench_limits() -> Limits {
    Limits {
        steps: u64::MAX,
        heap_bytes: 256 << 20,
        ..Limits::default()
    }
}

fn compile_source(src: &str) -> Program {
    compile_in(src, Profile::Release)
}
fn compile_in(src: &str, profile: Profile) -> Program {
    let program = compile(
        &[Module {
            path: "bench.hor",
            source: src,
        }],
        profile,
    );
    assert!(
        program.error().is_none(),
        "HIDL benchmark compile error: {:?}",
        program.error()
    );
    program
}

static COUNTING: AtomicBool = AtomicBool::new(false);
/// Have the interpreter and the JIT count what runs, as while a game shows its
/// heat view. Images do not. Release has no compiled code for it.
pub fn count_lines() {
    COUNTING.store(true, Ordering::Relaxed);
}
static ONLY_COMPILED: AtomicBool = AtomicBool::new(false);
/// Measure what the JIT makes and nothing else, for a profiler. The other
/// machines run once, to compare what comes out.
pub fn only_compiled() {
    ONLY_COMPILED.store(true, Ordering::Relaxed);
}
fn compiled(program: &Rc<Program>) -> JitModule {
    let made = match COUNTING.load(Ordering::Relaxed) {
        true => JitModule::compile_counting(program.clone()),
        false => JitModule::compile(program.clone()),
    };
    let made = made.expect("jit compile");
    if WHY.load(Ordering::Relaxed) {
        for (id, f) in program.mir().functions.iter() {
            if let Some(why) = made.unsupported(id) {
                println!("  {} is interpreted, {why}", f.name);
            }
        }
        // What compiled code asks the interpreter's rules for, one by one.
        let plan = hidl_native::plan::ModulePlan::new(program);
        for (id, f) in program.mir().functions.iter() {
            let Some(plan) = plan.functions.get(&id) else { continue };
            for block in f.blocks.values() {
                for &inst in &block.insts {
                    if plan.dynamic.contains(&inst) {
                        println!("  {} {inst:?}: {:?}{:?}", f.name, f.insts[inst].op, f.insts[inst].args);
                    }
                }
            }
        }
    }
    made
}
static WHY: AtomicBool = AtomicBool::new(false);
/// Name each function the JIT leaves to the interpreter, and why.
pub fn say_why() {
    WHY.store(true, Ordering::Relaxed);
}
fn machine(program: Rc<Program>) -> Vm {
    let mut vm = Vm::from_shared(program, bench_limits()).expect("vm");
    if COUNTING.load(Ordering::Relaxed) {
        vm.enable_counters();
    }
    vm
}

/// One machine per tier for a script whose `run` compiles natively.
struct Machines {
    entry: FnId,
    t0: Vm,
    t1: Vm,
    t2s: Vm,
}

impl Machines {
    fn new(src: &str, profile: Profile) -> Self {
        Self::of(compile_in(src, profile))
    }
    /// For a source under `typing: checked`.
    fn checked(src: &str, profile: Profile) -> Self {
        let sources = [Module {
            path: "bench.hor",
            source: src,
        }];
        let output = compile_report(&sources, profile, TypingMode::Checked);
        let program = output.program;
        Self::of(program.unwrap_or_else(|| panic!("compile errors: {:?}", output.diagnostics)))
    }
    fn of(program: Program) -> Self {
        let program = Rc::new(program);
        let entry = program.lookup("bench.hor", "run").expect("run");
        let jit = compiled(&program);
        assert_eq!(jit.unsupported(entry), None);
        let report = compile_aot_image(&program).expect("aot compile");
        let image = LoadedAotImage::from_bytes(&report.image_bytes).expect("aot load");
        let t0 = machine(program.clone());
        let mut t1 = machine(program);
        let mut t2s = Vm::from_shared_arc(image.program().clone(), bench_limits()).expect("vm");
        assert!(jit.install(&mut t1) && image.install(&mut t2s));
        Self { entry, t0, t1, t2s }
    }
}

/// Call `entry` with a count and digest the number it returns.
fn run_count(vm: &mut Vm, entry: FnId, n: i64) -> u64 {
    let mut d = Digest::default();
    match vm.call(entry, &[Value::Int(n)]).expect("run") {
        Value::Int(out) => d.write_i64(out),
        Value::F32(out) => d.write_f32(out),
        other => panic!("expected a number, got {other:?} {:?}", vm.fault()),
    }
    vm.finish_tick().expect("tick");
    d.finish()
}

thread_local! {
    /// What [`timed`] measured, for the sample that is being taken.
    static WORK: std::cell::Cell<Option<std::time::Duration>> = const { std::cell::Cell::new(None) };
}

/// The part of a sample that counts. Without it all of the sample does. For
/// benchmarks that have to set up their world and check it each time.
fn timed<T>(work: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let out = black_box(work());
    WORK.set(Some(began.elapsed()));
    out
}

/// Take one sample and give the digest of what it computed.
fn sample(run: &mut impl FnMut() -> u64, ns: &mut Vec<f64>) -> u64 {
    WORK.set(None);
    let began = Instant::now();
    let digest = black_box(run());
    let all = began.elapsed();
    ns.push(WORK.take().unwrap_or(all).as_nanos() as f64);
    digest
}

fn measure_paired<F0, F1, FR1, FR2>(
    suite: &'static str,
    name: &'static str,
    samples: usize,
    run_t0: F0,
    run_t1: Option<F1>,
    run_r1: FR1,
    run_r2: FR2,
) -> PairedComparison
where
    F0: FnMut() -> u64,
    F1: FnMut() -> u64,
    FR1: FnMut() -> u64,
    FR2: FnMut() -> u64,
{
    measure_paired_with_aot::<F0, F1, fn() -> u64, FR1, FR2>(
        suite, name, samples, run_t0, run_t1, None, run_r1, run_r2,
    )
}

#[allow(clippy::too_many_arguments)]
fn measure_paired_with_aot<F0, F1, F2, FR1, FR2>(
    suite: &'static str,
    name: &'static str,
    samples: usize,
    mut run_t0: F0,
    mut run_t1: Option<F1>,
    mut run_t2s: Option<F2>,
    mut run_r1: FR1,
    mut run_r2: FR2,
) -> PairedComparison
where
    F0: FnMut() -> u64,
    F1: FnMut() -> u64,
    F2: FnMut() -> u64,
    FR1: FnMut() -> u64,
    FR2: FnMut() -> u64,
{
    let n = samples.max(1);
    let mut t0_ns = Vec::with_capacity(n);
    let mut t1_ns = run_t1.as_ref().map(|_| Vec::with_capacity(n));
    let mut t2s_ns = run_t2s.as_ref().map(|_| Vec::with_capacity(n));
    let mut r1_ns = Vec::with_capacity(n);
    let mut r2_ns = Vec::with_capacity(n);
    let mut expected_digest = None;

    // Warmup iteration before collecting paired samples.
    let d_r2_warm = black_box(run_r2());
    let d_r1_warm = black_box(run_r1());
    let d_t0_warm = black_box(run_t0());
    assert_eq!(
        d_t0_warm, d_r2_warm,
        "{name}: T0 digest ({d_t0_warm:#x}) != R2 digest ({d_r2_warm:#x})"
    );
    assert_eq!(
        d_r1_warm, d_r2_warm,
        "{name}: R1 digest ({d_r1_warm:#x}) != R2 digest ({d_r2_warm:#x})"
    );
    if let Some(ref mut f1) = run_t1 {
        let d_t1_warm = black_box(f1());
        assert_eq!(
            d_t1_warm, d_r2_warm,
            "{name}: T1 JIT digest ({d_t1_warm:#x}) != R2 digest ({d_r2_warm:#x})"
        );
    }
    if let Some(ref mut f2) = run_t2s {
        let d_t2_warm = black_box(f2());
        assert_eq!(
            d_t2_warm, d_r2_warm,
            "{name}: T2-S AOT digest ({d_t2_warm:#x}) != R2 digest ({d_r2_warm:#x})"
        );
    }

    if ONLY_COMPILED.load(Ordering::Relaxed)
        && let (Some(f1), Some(v1)) = (&mut run_t1, &mut t1_ns)
    {
        for _ in 0..n {
            sample(f1, v1);
        }
        t0_ns.push(0.0);
        t2s_ns = None;
        r1_ns.push(0.0);
        sample(&mut run_r2, &mut r2_ns);
    }
    let n = if r2_ns.is_empty() { n } else { 0 };
    for _ in 0..n {
        let d0 = sample(&mut run_t0, &mut t0_ns);

        if let (Some(f1), Some(v1)) = (&mut run_t1, &mut t1_ns) {
            let d1 = sample(f1, v1);
            assert_eq!(
                d1, d0,
                "{name}: T1 JIT digest ({d1:#x}) != T0 digest ({d0:#x})"
            );
        }

        if let (Some(f2), Some(v2)) = (&mut run_t2s, &mut t2s_ns) {
            let d2 = sample(f2, v2);
            assert_eq!(
                d2, d0,
                "{name}: T2-S AOT digest ({d2:#x}) != T0 digest ({d0:#x})"
            );
        }

        let dr1 = sample(&mut run_r1, &mut r1_ns);
        let dr2 = sample(&mut run_r2, &mut r2_ns);

        assert_eq!(d0, dr2, "{name}: T0 digest ({d0:#x}) != R2 ({dr2:#x})");
        assert_eq!(dr1, dr2, "{name}: R1 digest ({dr1:#x}) != R2 ({dr2:#x})");
        if let Some(prev) = expected_digest {
            assert_eq!(d0, prev, "{name}: nondeterministic digest across samples");
        } else {
            expected_digest = Some(d0);
        }
    }

    let vm_t0 = SampleStats::from_samples(t0_ns);
    let jit_t1 = t1_ns.map(SampleStats::from_samples);
    let aot_t2s = t2s_ns.map(SampleStats::from_samples);
    let rust_r1 = SampleStats::from_samples(r1_ns);
    let rust_r2 = SampleStats::from_samples(r2_ns);
    let denom = rust_r2.median_ns.max(1.0);
    let ratio_t0_r2 = vm_t0.median_ns / denom;
    let ratio_t1_r2 = jit_t1.as_ref().map(|s| s.median_ns / denom);
    let ratio_t2s_r2 = aot_t2s.as_ref().map(|s| s.median_ns / denom);

    PairedComparison {
        suite,
        name,
        digest: expected_digest.unwrap_or(0),
        vm_t0,
        jit_t1,
        aot_t2s,
        rust_r1,
        rust_r2,
        ratio_t0_r2,
        ratio_t1_r2,
        ratio_t2s_r2,
    }
}

/// Suite (a): `int_hash` — scalar integer hashing loop (all tiers).
pub fn bench_int_hash(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func run(n: int): int {
            var h: int = 1469598103934665603;
            for (i in 0..n) {
                h = h * 1099511628211 + i * 3 % 7 + 1;
            }
            h
        }
    "#;
    let program = Rc::new(compile_in(SRC, cfg.profile));
    let entry = program.lookup("bench.hor", "run").expect("run");
    let jit = compiled(&program);
    assert!(
        jit.unsupported(entry).is_none(),
        "int_hash must be JIT-eligible, got: {:?}",
        jit.unsupported(entry)
    );
    let aot_report = compile_aot_image(&program).expect("aot compile");
    let aot_image = LoadedAotImage::from_bytes(&aot_report.image_bytes).expect("aot load");
    let mut vm_t0 = machine(program.clone());
    let mut vm_t1 = machine(program);
    let mut vm_t2s =
        Vm::from_shared_arc(aot_image.program().clone(), bench_limits()).expect("vm aot");
    let n = cfg.int_hash_n;

    measure_paired_with_aot(
        "a",
        "int_hash",
        cfg.samples,
        || {
            let Value::Int(out) = vm_t0.call(entry, &[Value::Int(n)]).expect("t0") else {
                panic!("expected int");
            };
            vm_t0.finish_tick().expect("tick");
            let mut d = Digest::default();
            d.write_i64(out);
            d.finish()
        },
        Some(|| {
            let Value::Int(out) = jit.call(&mut vm_t1, entry, &[Value::Int(n)]).expect("t1") else {
                panic!("expected int");
            };
            let mut d = Digest::default();
            d.write_i64(out);
            d.finish()
        }),
        Some(|| {
            let Value::Int(out) = aot_image
                .call_entry(&mut vm_t2s, "run", &[Value::Int(n)])
                .expect("t2s")
            else {
                panic!("expected int");
            };
            let mut d = Digest::default();
            d.write_i64(out);
            d.finish()
        }),
        || {
            let mut h: i64 = 1_469_598_103_934_665_603;
            for i in 0..black_box(n) {
                h = h
                    .wrapping_mul(1_099_511_628_211)
                    .wrapping_add((i.wrapping_mul(3)) % 7)
                    .wrapping_add(1);
            }
            let mut d = Digest::default();
            d.write_i64(h);
            d.finish()
        },
        || {
            let mut h: i64 = 1_469_598_103_934_665_603;
            for i in 0..black_box(n) {
                let rem = checked_rem_i64(i.wrapping_mul(3), 7).expect("rem");
                h = h
                    .wrapping_mul(1_099_511_628_211)
                    .wrapping_add(rem)
                    .wrapping_add(1);
            }
            let mut d = Digest::default();
            d.write_i64(h);
            d.finish()
        },
    )
}

/// Suite (a): `mandel_f64` — scalar f64 Mandelbrot iteration counts (all tiers).
pub fn bench_mandel_f64(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func mandel_point(cx: f64, cy: f64, max_iter: int): int {
            var x: f64 = 0.0;
            var y: f64 = 0.0;
            var i: int = 0;
            while (i < max_iter) {
                let xx: f64 = x * x;
                let yy: f64 = y * y;
                if (xx + yy > 4.0) { return i; }
                let nx: f64 = xx - yy + cx;
                y = 2.0 * x * y + cy;
                x = nx;
                i = i + 1;
            }
            return i;
        }
        func run(size: int): int {
            var total: int = 0;
            var cy: f64 = -1.5;
            var py: int = 0;
            while (py < size) {
                var cx: f64 = -2.0;
                var px: int = 0;
                while (px < size) {
                    total = total + mandel_point(cx, cy, 32);
                    cx = cx + 0.09375;
                    px = px + 1;
                }
                cy = cy + 0.09375;
                py = py + 1;
            }
            return total;
        }
    "#;
    let program = Rc::new(compile_in(SRC, cfg.profile));
    let entry = program.lookup("bench.hor", "run").expect("run");
    let jit = compiled(&program);
    assert!(
        jit.unsupported(entry).is_none(),
        "mandel_f64 must be JIT-eligible, got: {:?}",
        jit.unsupported(entry)
    );
    let aot_report = compile_aot_image(&program).expect("aot compile");
    let aot_image = LoadedAotImage::from_bytes(&aot_report.image_bytes).expect("aot load");
    let mut vm_t0 = machine(program.clone());
    let mut vm_t1 = machine(program);
    let mut vm_t2s =
        Vm::from_shared_arc(aot_image.program().clone(), bench_limits()).expect("vm aot");
    let size = cfg.mandel_size;

    measure_paired_with_aot(
        "a",
        "mandel_f64",
        cfg.samples,
        || {
            let Value::Int(out) = vm_t0.call(entry, &[Value::Int(size)]).expect("t0") else {
                panic!("expected int");
            };
            vm_t0.finish_tick().expect("tick");
            let mut d = Digest::default();
            d.write_i64(out);
            d.finish()
        },
        Some(|| {
            let Value::Int(out) = jit
                .call(&mut vm_t1, entry, &[Value::Int(size)])
                .expect("t1")
            else {
                panic!("expected int");
            };
            let mut d = Digest::default();
            d.write_i64(out);
            d.finish()
        }),
        Some(|| {
            let Value::Int(out) = aot_image
                .call_entry(&mut vm_t2s, "run", &[Value::Int(size)])
                .expect("t2s")
            else {
                panic!("expected int");
            };
            let mut d = Digest::default();
            d.write_i64(out);
            d.finish()
        }),
        || {
            let mut total: i64 = 0;
            let mut cy: f64 = -1.5;
            for _ in 0..black_box(size) {
                let mut cx: f64 = -2.0;
                for _ in 0..black_box(size) {
                    let mut x = 0.0f64;
                    let mut y = 0.0f64;
                    let mut i = 0i64;
                    while i < 32 {
                        let xx = x * x;
                        let yy = y * y;
                        if xx + yy > 4.0 {
                            break;
                        }
                        let nx = xx - yy + cx;
                        y = 2.0 * x * y + cy;
                        x = nx;
                        i += 1;
                    }
                    total += i;
                    cx += 0.09375;
                }
                cy += 0.09375;
            }
            let mut d = Digest::default();
            d.write_i64(total);
            d.finish()
        },
        || {
            let mut total: i64 = 0;
            let mut cy: f64 = -1.5;
            for _ in 0..black_box(size) {
                let mut cx: f64 = -2.0;
                for _ in 0..black_box(size) {
                    let mut x = 0.0f64;
                    let mut y = 0.0f64;
                    let mut i = 0i64;
                    while i < 32 {
                        let xx = canonical_f64(x * x);
                        let yy = canonical_f64(y * y);
                        if canonical_f64(xx + yy) > 4.0 {
                            break;
                        }
                        let nx = canonical_f64(canonical_f64(xx - yy) + cx);
                        y = canonical_f64(canonical_f64(canonical_f64(2.0 * x) * y) + cy);
                        x = nx;
                        i = i.wrapping_add(1);
                    }
                    total = total.wrapping_add(i);
                    cx = canonical_f64(cx + 0.09375);
                }
                cy = canonical_f64(cy + 0.09375);
            }
            let mut d = Digest::default();
            d.write_i64(total);
            d.finish()
        },
    )
}

/// Suite (a): `vec2_integrate` — 2D vector Euler integration (all tiers).
pub fn bench_vec2_integrate(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func run(n: int): dynamic {
            var p = vec2(0.0, 0.0);
            let v = vec2(1.25, -0.5);
            let dt: f32 = 0.015625;
            for (i in 0..n) {
                p = p + v * dt;
            }
            p.x + p.y
        }
    "#;
    let mut m = Machines::new(SRC, cfg.profile);
    let n = cfg.vec2_n;

    measure_paired_with_aot(
        "a",
        "vec2_integrate",
        cfg.samples,
        || run_count(&mut m.t0, m.entry, n),
        Some(|| run_count(&mut m.t1, m.entry, n)),
        Some(|| run_count(&mut m.t2s, m.entry, n)),
        || {
            let mut px = 0.0f32;
            let mut py = 0.0f32;
            let vx = 1.25f32;
            let vy = -0.5f32;
            let dt = 0.015625f32;
            for _ in 0..black_box(n) {
                px += vx * dt;
                py += vy * dt;
            }
            let mut d = Digest::default();
            d.write_f32(px + py);
            d.finish()
        },
        || {
            let mut px = 0.0f32;
            let mut py = 0.0f32;
            let vx = 1.25f32;
            let vy = -0.5f32;
            let dt = 0.015625f32;
            for _ in 0..black_box(n) {
                px = canonical_f32(px + canonical_f32(vx * dt));
                py = canonical_f32(py + canonical_f32(vy * dt));
            }
            let mut d = Digest::default();
            d.write_f32(canonical_f32(px + py));
            d.finish()
        },
    )
}

/// Suite (b): `class_fields` — class field mutation + method call loop (all tiers).
pub fn bench_class_fields(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        class Body(x0: int = 0, y0: int = 0) { public:
            var x: int = x0;
            var y: int = y0;
            func step(dx: int, dy: int): int {
                this.x = this.x + dx;
                this.y = this.y + dy;
                this.x + this.y
            }
        }
        func run(n: int): int {
            let b = Body(1, 2);
            var acc: int = 0;
            for (i in 0..n) {
                acc = acc + b.step(1, 2);
            }
            acc
        }
    "#;
    let mut m = Machines::new(SRC, cfg.profile);
    let n = cfg.class_fields_n;

    struct Body {
        x: i64,
        y: i64,
    }
    impl Body {
        #[inline(never)]
        fn step(&mut self, dx: i64, dy: i64) -> i64 {
            self.x = self.x.wrapping_add(dx);
            self.y = self.y.wrapping_add(dy);
            self.x.wrapping_add(self.y)
        }
    }

    measure_paired_with_aot(
        "b",
        "class_fields",
        cfg.samples,
        || run_count(&mut m.t0, m.entry, n),
        Some(|| run_count(&mut m.t1, m.entry, n)),
        Some(|| run_count(&mut m.t2s, m.entry, n)),
        || {
            let mut b = Body { x: 1, y: 2 };
            let mut acc = 0i64;
            for _ in 0..black_box(n) {
                acc = acc.wrapping_add(b.step(1, 2));
            }
            let mut d = Digest::default();
            d.write_i64(acc);
            d.finish()
        },
        || {
            let mut b = Body { x: 1, y: 2 };
            let mut acc = 0i64;
            for _ in 0..black_box(n) {
                acc = acc.wrapping_add(b.step(1, 2));
            }
            let mut d = Digest::default();
            d.write_i64(acc);
            d.finish()
        },
    )
}

/// Suite (b): `shape_alloc` — small sealed shape record construct & consume (all tiers).
pub fn bench_shape_alloc(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        struct Point { x: int = 0, y: int = 0 }
        func run(n: int): int {
            var acc: int = 0;
            for (i in 0..n) {
                let p = Point { x: i, y: i + 1 };
                acc = acc + p.x + p.y;
            }
            acc
        }
    "#;
    let mut m = Machines::new(SRC, cfg.profile);
    let n = cfg.shape_alloc_n;

    #[derive(Clone, Copy)]
    struct Point {
        x: i64,
        y: i64,
    }

    measure_paired_with_aot(
        "b",
        "shape_alloc",
        cfg.samples,
        || run_count(&mut m.t0, m.entry, n),
        Some(|| run_count(&mut m.t1, m.entry, n)),
        Some(|| run_count(&mut m.t2s, m.entry, n)),
        || {
            let mut acc = 0i64;
            for i in 0..black_box(n) {
                let p = black_box(Point {
                    x: i,
                    y: i.wrapping_add(1),
                });
                acc = acc.wrapping_add(p.x).wrapping_add(p.y);
            }
            let mut d = Digest::default();
            d.write_i64(acc);
            d.finish()
        },
        || {
            let mut acc = 0i64;
            for i in 0..black_box(n) {
                let p = black_box(Point {
                    x: i,
                    y: i.wrapping_add(1),
                });
                acc = acc.wrapping_add(p.x).wrapping_add(p.y);
            }
            let mut d = Digest::default();
            d.write_i64(acc);
            d.finish()
        },
    )
}

/// Suite (b): `enum_switch` — tagged union construction and `match` dispatch (all tiers).
pub fn bench_enum_switch(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        union Action { hit(damage: int), heal(amount: int), idle }
        func eval_action(a: Action): int {
            match a {
                hit(d) => d * 2,
                heal(h) => h + 1,
                Action.idle => 0,
                _ => 0
            }
        }
        func run(n: int): int {
            var acc: int = 0;
            for (i in 0..n) {
                let m = i % 3;
                if (m == 0) {
                    acc = acc + eval_action(Action.hit(i));
                } else if (m == 1) {
                    acc = acc + eval_action(Action.heal(i));
                } else {
                    acc = acc + eval_action(Action.idle);
                }
            }
            acc
        }
    "#;
    let mut m = Machines::new(SRC, cfg.profile);
    let n = cfg.enum_switch_n;

    enum Action {
        Hit(i64),
        Heal(i64),
        Idle,
    }
    #[inline(never)]
    fn eval_action(a: Action) -> i64 {
        match a {
            Action::Hit(d) => d.wrapping_mul(2),
            Action::Heal(h) => h.wrapping_add(1),
            Action::Idle => 0,
        }
    }

    measure_paired_with_aot(
        "b",
        "enum_switch",
        cfg.samples,
        || run_count(&mut m.t0, m.entry, n),
        Some(|| run_count(&mut m.t1, m.entry, n)),
        Some(|| run_count(&mut m.t2s, m.entry, n)),
        || {
            let mut acc = 0i64;
            for i in 0..black_box(n) {
                let a = match i % 3 {
                    0 => Action::Hit(i),
                    1 => Action::Heal(i),
                    _ => Action::Idle,
                };
                acc = acc.wrapping_add(eval_action(a));
            }
            let mut d = Digest::default();
            d.write_i64(acc);
            d.finish()
        },
        || {
            let mut acc = 0i64;
            for i in 0..black_box(n) {
                let m = checked_rem_i64(i, 3).expect("rem");
                let a = match m {
                    0 => Action::Hit(i),
                    1 => Action::Heal(i),
                    _ => Action::Idle,
                };
                acc = acc.wrapping_add(eval_action(a));
            }
            let mut d = Digest::default();
            d.write_i64(acc);
            d.finish()
        },
    )
}

/// Suite (c): `mover_10k` — behaviour `fixed_tick` loop over `N` entities (T0, T1, R1, R2).
pub fn bench_mover_10k(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        behaviour Mover(speed: f32 = 120.0) {
            var px: f32 = 0.0;
            var py: f32 = 0.0;
            var hx: f32 = 1.0;
            var hy: f32 = 0.5;
            on fixed_tick(dt) {
                this.px = this.px + this.hx * speed * dt;
                this.py = this.py + this.hy * speed * dt;
                if (this.px > 800.0) {
                    this.hx = -1.0;
                }
            }
        }
    "#;
    let res = resolve(&[Module {
        path: "mover.hor",
        source: SRC,
    }]);
    assert!(res.errors.is_empty(), "resolve errors: {:?}", res.errors);
    let program =
        compile_gameplay(&res, cfg.profile, &WorldSchema::default()).expect("compile_gameplay");
    let program = Rc::new(program);
    let ctor = program.gameplay().behaviours[0].constructor;
    let count = cfg.mover_entities;
    let ticks = cfg.mover_ticks;
    let dt: f32 = 0.015625;
    let init_speeds: Vec<f32> = (0..count).map(|i| 64.0f32 + (i % 64) as f32).collect();

    let jit = compiled(&program);
    let world = |compiled: bool| {
        let mut vm = machine(program.clone());
        assert!(!compiled || jit.install(&mut vm));
        let mut instances = Vec::with_capacity(count);
        for &speed in &init_speeds {
            let inst = vm
                .spawn_behaviour(ctor, &[Value::F32(speed)], &[])
                .expect("spawn");
            std::mem::forget(vm.heap_mut().root(inst).expect("root"));
            instances.push(inst);
        }
        vm.finish_tick().expect("init tick");
        move || {
            // Reset instance fields via direct positional slots before each sample.
            for &inst in &instances {
                for (name, v) in [("px", 0.0), ("py", 0.0), ("hx", 1.0), ("hy", 0.5)] {
                    let slot = vm.heap().resolve_slot(inst, name).expect("a field");
                    vm.heap_mut().set_slot(inst, slot, Value::F32(v)).unwrap();
                }
            }
            timed(|| {
                for _ in 0..ticks {
                    let args = [Value::F32(dt)];
                    let hook = Lifecycle::FixedTick;
                    let (count, last) =
                        vm.call_lifecycle_each(&instances, hook, &args, &mut |_| None);
                    last.expect("fixed_tick");
                    assert_eq!(count, instances.len());
                    vm.finish_tick().expect("tick");
                }
            });
            let mut d = Digest::default();
            for &inst in &instances {
                let f = vm.heap().object(inst).unwrap();
                let Value::F32(px) = f.get("px").unwrap() else {
                    panic!("px");
                };
                let Value::F32(py) = f.get("py").unwrap() else {
                    panic!("py");
                };
                let Value::F32(hx) = f.get("hx").unwrap() else {
                    panic!("hx");
                };
                d.write_f32(*px);
                d.write_f32(*py);
                d.write_f32(*hx);
            }
            d.finish()
        }
    };

    measure_paired(
        "c",
        "mover_10k",
        cfg.samples,
        world(false),
        Some(world(true)),
        || {
            let mut px = vec![0.0f32; count];
            let mut py = vec![0.0f32; count];
            let mut hx = vec![1.0f32; count];
            let hy = vec![0.5f32; count];
            timed(|| {
                for _ in 0..ticks {
                    for i in 0..count {
                        let s = init_speeds[i];
                        px[i] += hx[i] * s * dt;
                        py[i] += hy[i] * s * dt;
                        if px[i] > 800.0 {
                            hx[i] = -1.0;
                        }
                    }
                }
            });
            let mut d = Digest::default();
            for i in 0..count {
                d.write_f32(px[i]);
                d.write_f32(py[i]);
                d.write_f32(hx[i]);
            }
            d.finish()
        },
        || {
            let mut px = vec![0.0f32; count];
            let mut py = vec![0.0f32; count];
            let mut hx = vec![1.0f32; count];
            let hy = vec![0.5f32; count];
            timed(|| {
                for _ in 0..ticks {
                    for i in 0..count {
                        let s = init_speeds[i];
                        let dx = canonical_f32(canonical_f32(hx[i] * s) * dt);
                        let dy = canonical_f32(canonical_f32(hy[i] * s) * dt);
                        px[i] = canonical_f32(px[i] + dx);
                        py[i] = canonical_f32(py[i] + dy);
                        if px[i] > 800.0 {
                            hx[i] = -1.0;
                        }
                    }
                }
            });
            let mut d = Digest::default();
            for i in 0..count {
                d.write_f32(px[i]);
                d.write_f32(py[i]);
                d.write_f32(hx[i]);
            }
            d.finish()
        },
    )
}

/// Suite (c): `mover_10k_list` — the arithmetic of `mover_10k` as one script
/// function over a typed `list<Mover>` (all tiers). `mover_10k` measures a host
/// call per entity, so the two are different workloads and not comparable.
pub fn bench_mover_10k_list(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        class Mover(top: f32) { public:
            var speed: f32 = top;
            var px: f32 = 0.0;
            var py: f32 = 0.0;
            var hx: f32 = 1.0;
            var hy: f32 = 0.5;
        }
        func spawn(n: int): list<Mover> {
            let movers: list<Mover> = [];
            for (i in 0..n) { movers.push(Mover(64.0 + (i % 64) as f32)); }
            movers
        }
        func run(movers: list<Mover>, ticks: int, dt: f32): f32 {
            for (m in movers) { m.px = 0.0; m.py = 0.0; m.hx = 1.0; m.hy = 0.5; }
            for (t in 0..ticks) {
                for (m in movers) {
                    m.px = m.px + m.hx * m.speed * dt;
                    m.py = m.py + m.hy * m.speed * dt;
                    if (m.px > 800.0) { m.hx = -1.0; }
                }
            }
            var sum: f32 = 0.0;
            for (m in movers) { sum = sum * 0.5 + m.px + m.py + m.hx; }
            sum
        }
    "#;
    #[derive(Clone)]
    struct Mover {
        speed: f32,
        px: f32,
        py: f32,
        hx: f32,
        hy: f32,
    }
    let mut m = Machines::checked(SRC, cfg.profile);
    let (count, ticks) = (cfg.mover_entities, cfg.mover_ticks);
    let dt: f32 = 0.015625;
    let spawn = m.t0.program().lookup("bench.hor", "spawn").expect("spawn");
    let mut roots = Vec::new();
    let [l0, l1, l2] = [&mut m.t0, &mut m.t1, &mut m.t2s].map(|vm| {
        let list = vm.call(spawn, &[Value::Int(count as i64)]).expect("spawn");
        let Value::List(h) = list else {
            panic!("a list")
        };
        roots.push(vm.heap_mut().root(h).expect("root"));
        vm.finish_tick().expect("tick");
        list
    });
    let entry = m.entry;
    let run = |vm: &mut Vm, list: &Value| {
        let args = [list.clone(), Value::Int(ticks as i64), Value::F32(dt)];
        let Value::F32(sum) = vm.call(entry, &args).expect("run") else {
            panic!("a sum")
        };
        vm.finish_tick().expect("tick");
        let mut d = Digest::default();
        d.write_f32(sum);
        d.finish()
    };
    // Generic, so that the compiler inlines what a store does to a NaN.
    fn twin(
        (count, ticks, dt): (usize, usize, f32),
        canonical: impl Fn(f32) -> f32,
    ) -> impl FnMut() -> u64 {
        let speeds = (0..count).map(|i| 64.0 + (i % 64) as f32);
        let mut movers: Vec<Mover> = speeds
            .map(|speed| Mover {
                speed,
                px: 0.0,
                py: 0.0,
                hx: 1.0,
                hy: 0.5,
            })
            .collect();
        move || {
            for m in &mut movers {
                (m.px, m.py, m.hx, m.hy) = (0.0, 0.0, 1.0, 0.5);
            }
            for _ in 0..black_box(ticks) {
                for m in &mut movers {
                    m.px = canonical(m.px + m.hx * m.speed * dt);
                    m.py = canonical(m.py + m.hy * m.speed * dt);
                    if m.px > 800.0 {
                        m.hx = -1.0;
                    }
                }
            }
            let sum = |sum: f32, m: &Mover| sum * 0.5 + m.px + m.py + m.hx;
            let mut d = Digest::default();
            d.write_f32(movers.iter().fold(0.0, sum));
            d.finish()
        }
    }
    let size = (count, ticks, dt);
    let out = measure_paired_with_aot(
        "c",
        "mover_10k_list",
        cfg.samples,
        || run(&mut m.t0, &l0),
        Some(|| run(&mut m.t1, &l1)),
        Some(|| run(&mut m.t2s, &l2)),
        twin(size, |x| x),
        twin(size, canonical_f32),
    );
    drop(roots);
    out
}

/// Suite (d): `saxpy_buffer` — typed `Buffer<f32>` SAXPY kernel (all tiers).
pub fn bench_saxpy_buffer(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func run(x: Buffer<f32>, y: Buffer<f32>, n: int, a: f32): f32 {
            var sum: f32 = 0.0;
            for (i in 0..n) {
                let v = a * x[i] + y[i];
                y[i] = v;
                sum = sum + v;
            }
            sum
        }
    "#;
    let mut m = Machines::new(SRC, cfg.profile);
    let len = cfg.saxpy_len;
    let a: f32 = 2.5;

    let mut x_data = BufferData::new(BufferElem::F32, len).expect("x buf");
    for i in 0..len {
        x_data.set(i, &Value::F32((i % 16) as f32 * 0.25)).unwrap();
    }
    let inputs = [&mut m.t0, &mut m.t1, &mut m.t2s].map(|vm| {
        let x = vm.heap_mut().alloc_buffer_data(x_data.clone());
        Value::Buffer(x.expect("alloc x"))
    });
    let entry = m.entry;
    let run = |vm: &mut Vm, x: &Value| {
        let mut y = BufferData::new(BufferElem::F32, len).expect("y buf");
        for lane in y.as_bytes_mut().chunks_exact_mut(4) {
            lane.copy_from_slice(&1.0f32.to_le_bytes());
        }
        let y = Value::Buffer(vm.heap_mut().alloc_buffer_data(y).expect("alloc y"));
        let args = [x.clone(), y.clone(), Value::Int(len as i64), Value::F32(a)];
        let Value::F32(sum) = vm.call(entry, &args).expect("run") else {
            panic!("expected f32");
        };
        let _ = vm.heap_mut().release(&y);
        vm.finish_tick().expect("tick");
        let mut d = Digest::default();
        d.write_f32(sum);
        d.finish()
    };

    let x_vec: Vec<f32> = (0..len).map(|i| (i % 16) as f32 * 0.25).collect();

    measure_paired_with_aot(
        "d",
        "saxpy_buffer",
        cfg.samples,
        || run(&mut m.t0, &inputs[0]),
        Some(|| run(&mut m.t1, &inputs[1])),
        Some(|| run(&mut m.t2s, &inputs[2])),
        || {
            let mut y = vec![1.0f32; len];
            let mut sum = 0.0f32;
            for i in 0..len {
                let v = a * x_vec[i] + y[i];
                y[i] = v;
                sum += v;
            }
            let mut d = Digest::default();
            d.write_f32(sum);
            d.finish()
        },
        || {
            let mut y = vec![1.0f32; len];
            let mut sum = 0.0f32;
            for i in 0..len {
                let v = canonical_f32(canonical_f32(a * x_vec[i]) + y[i]);
                y[i] = v;
                sum = canonical_f32(sum + v);
            }
            let mut d = Digest::default();
            d.write_f32(sum);
            d.finish()
        },
    )
}

/// Suite (d): `par_map_sum` — deterministic parallel chunked map + sum (T0, R1, R2).
pub fn bench_par_map_sum(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func kernel(x: int): int {
            x * 3 % 7 + x
        }
    "#;
    let program = Arc::new(compile_source(SRC));
    let entry = program.lookup("bench.hor", "kernel").expect("kernel");
    let len = cfg.par_map_len;
    let inputs: Vec<PortableValue> = (0..len as i64).map(PortableValue::Int).collect();
    let pool = WorkerPool::new(4);

    measure_paired::<_, fn() -> u64, _, _>(
        "d",
        "par_map_sum",
        cfg.samples,
        || {
            let out = pool
                .run_par_map(program.clone(), entry, inputs.clone(), 0, 0, bench_limits(), &mut String::new())
                .expect("par_map");
            let mut sum = 0i64;
            for pv in out {
                let PortableValue::Int(v) = pv else {
                    panic!("expected int");
                };
                sum = sum.wrapping_add(v);
            }
            let mut d = Digest::default();
            d.write_i64(sum);
            d.finish()
        },
        None,
        || {
            let mut sum = 0i64;
            for x in 0..black_box(len as i64) {
                sum = sum.wrapping_add((x.wrapping_mul(3) % 7).wrapping_add(x));
            }
            let mut d = Digest::default();
            d.write_i64(sum);
            d.finish()
        },
        || {
            let mut sum = 0i64;
            for x in 0..black_box(len as i64) {
                let r = checked_rem_i64(x.wrapping_mul(3), 7).expect("rem");
                sum = sum.wrapping_add(r.wrapping_add(x));
            }
            let mut d = Digest::default();
            d.write_i64(sum);
            d.finish()
        },
    )
}

/// Suite (e): `await_timer_1k` — staggered frame timer suspend/advance/resume (T0, R1, R2).
pub fn bench_await_timer_1k(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func waiter(delay: int): int {
            await (delay * 1fr);
            1
        }
    "#;
    let program = Arc::new(compile_source(SRC));
    let entry = program.lookup("bench.hor", "waiter").expect("waiter");
    let count = cfg.timer_count;

    measure_paired::<_, fn() -> u64, _, _>(
        "e",
        "await_timer_1k",
        cfg.samples,
        || {
            let mut vm = Vm::from_shared_arc(program.clone(), bench_limits()).expect("vm");
            for i in 0..count {
                let delay = (i % 10) as i64 + 1;
                match vm.call(entry, &[Value::Int(delay)]) {
                    Err(Trap::Suspended(_)) => {}
                    other => panic!("expected suspension, got {other:?}"),
                }
            }
            let mut resumed = 0i64;
            for _ in 0..10 {
                vm.advance_timers(1, Duration::ZERO).expect("advance");
                let ready: Vec<_> = vm.ready_timers().collect();
                for h in ready {
                    let Value::Int(v) = vm.resume(h, Value::Null).expect("resume") else {
                        panic!("expected int");
                    };
                    resumed = resumed.wrapping_add(v);
                }
            }
            let mut d = Digest::default();
            d.write_i64(resumed);
            d.finish()
        },
        None,
        || {
            let mut wheel: BTreeMap<(u64, usize), i64> = BTreeMap::new();
            for i in 0..count {
                let delay = (i % 10) as u64 + 1;
                wheel.insert((delay, i), 1);
            }
            let mut resumed = 0i64;
            for tick in 1..=10u64 {
                let due: Vec<(u64, usize)> = wheel
                    .range(..=(tick, usize::MAX))
                    .map(|(&k, _)| k)
                    .collect();
                for k in due {
                    if let Some(v) = wheel.remove(&k) {
                        resumed = resumed.wrapping_add(v);
                    }
                }
            }
            let mut d = Digest::default();
            d.write_i64(resumed);
            d.finish()
        },
        || {
            let mut wheel: BTreeMap<(u64, usize), i64> = BTreeMap::new();
            for i in 0..count {
                let delay = (i % 10) as u64 + 1;
                wheel.insert((delay, i), 1);
            }
            let mut resumed = 0i64;
            for tick in 1..=10u64 {
                let due: Vec<(u64, usize)> = wheel
                    .range(..=(tick, usize::MAX))
                    .map(|(&k, _)| k)
                    .collect();
                for k in due {
                    if let Some(v) = wheel.remove(&k) {
                        resumed = resumed.wrapping_add(v);
                    }
                }
            }
            let mut d = Digest::default();
            d.write_i64(resumed);
            d.finish()
        },
    )
}

/// Measure cold launch+run latency WITH NativeAOT (`LoadedAotImage::from_bytes`
/// + `call_entry`) vs WITHOUT NativeAOT (`compile` from `.hor` source + `Vm::load` + `vm.call`).
pub fn bench_cold_launch_aot_vs_source(cfg: &BenchConfig) -> ColdLaunchComparison {
    const SRC: &str = r#"
        func mandel_point(cx: f64, cy: f64, max_iter: int): int {
            var x: f64 = 0.0;
            var y: f64 = 0.0;
            var i: int = 0;
            while (i < max_iter) {
                let xx: f64 = x * x;
                let yy: f64 = y * y;
                if (xx + yy > 4.0) { return i; }
                let nx: f64 = xx - yy + cx;
                y = 2.0 * x * y + cy;
                x = nx;
                i = i + 1;
            }
            return i;
        }
        func run(size: int): int {
            var total: int = 0;
            var cy: f64 = -1.5;
            var py: int = 0;
            while (py < size) {
                var cx: f64 = -2.0;
                var px: int = 0;
                while (px < size) {
                    total = total + mandel_point(cx, cy, 32);
                    cx = cx + 0.09375;
                    px = px + 1;
                }
                cy = cy + 0.09375;
                py = py + 1;
            }
            return total;
        }
    "#;
    let prebuilt = compile_source(SRC);
    let report = compile_aot_image(&prebuilt).expect("aot build");
    let image_bytes = report.image_bytes;
    let size = cfg.mandel_size;
    let n = cfg.samples.max(1);

    let mut src_ns = Vec::with_capacity(n);
    let mut aot_ns = Vec::with_capacity(n);
    let mut digest = 0u64;

    for _ in 0..n {
        let t0 = Instant::now();
        let prog = compile_source(SRC);
        let entry = prog.lookup("bench.hor", "run").expect("run");
        let mut vm = Vm::with_limits(prog, bench_limits()).expect("vm");
        let Value::Int(out_src) = vm.call(entry, &[Value::Int(size)]).expect("src run") else {
            panic!("expected int");
        };
        src_ns.push(t0.elapsed().as_nanos() as f64);

        let t1 = Instant::now();
        let loaded = LoadedAotImage::from_bytes(&image_bytes).expect("aot load");
        let mut vm_aot =
            Vm::from_shared_arc(loaded.program().clone(), bench_limits()).expect("vm aot");
        let Value::Int(out_aot) = loaded
            .call_entry(&mut vm_aot, "run", &[Value::Int(size)])
            .expect("aot run")
        else {
            panic!("expected int");
        };
        aot_ns.push(t1.elapsed().as_nanos() as f64);

        assert_eq!(out_src, out_aot, "cold launch AOT vs source mismatch");
        let mut d = Digest::default();
        d.write_i64(out_aot);
        digest = d.finish();
    }

    let source_compile_and_run = SampleStats::from_samples(src_ns);
    let aot_load_and_run = SampleStats::from_samples(aot_ns);
    let speedup = source_compile_and_run.median_ns / aot_load_and_run.median_ns.max(1.0);
    ColdLaunchComparison {
        digest,
        source_compile_and_run,
        aot_load_and_run,
        speedup,
        image_bytes_len: image_bytes.len(),
    }
}

/// How long a script takes from its text to the program the VM runs, and on to machine code.
#[derive(Clone, Debug)]
pub struct CompileTime {
    pub name: &'static str,
    pub lines: usize,
    /// From the text to verified bytecode, for a game being worked on.
    pub dev: SampleStats,
    pub release: SampleStats,
    /// The machine code on top of `dev`, with everything a debugger needs.
    pub jit_dev: SampleStats,
    /// The machine code on top of `release`.
    pub jit: SampleStats,
}

/// `things` small gameplay classes, each with its own state, a step and a helper it calls, and a
/// `run` that uses all of them.
pub fn gameplay_source(things: usize) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut run = String::from("func run(ticks: int): int {\n    var total: int = 0;\n");
    for n in 0..things {
        let _ = write!(
            out,
            "// Thing {n} walks until it is tired, rests, and walks on.\n\
             class Walker{n} {{\n\
             \x20   var x: f64 = {n}.0;\n\
             \x20   var speed: f64 = 1.5;\n\
             \x20   var tired: int = 0;\n\
             \x20   func step(dt: f64): f64 {{\n\
             \x20       if (this.tired > 20) {{\n\
             \x20           this.tired = 0;\n\
             \x20           return this.x;\n\
             \x20       }}\n\
             \x20       this.x = this.x + ease_{n}(this.speed * dt);\n\
             \x20       this.tired = this.tired + 1;\n\
             \x20       return this.x;\n\
             \x20   }}\n\
             }}\n\
             func ease_{n}(t: f64): f64 {{\n\
             \x20   let left: f64 = 1.0 - t;\n\
             \x20   if (t < 0.5) {{ return 2.0 * t * t; }}\n\
             \x20   return 1.0 - 2.0 * left * left;\n\
             }}\n\n"
        );
        let _ = write!(
            run,
            "    let w{n} = Walker{n}();\n    if (w{n}.step(0.016) > 0.0) {{ total = total + ticks; }}\n"
        );
    }
    run.push_str("    return total;\n}\n");
    out + &run
}

/// Times the way from the text of a script to a program, for a small and a large script.
pub fn bench_compile(cfg: &BenchConfig, large: usize) -> Vec<CompileTime> {
    [("small", 2), ("large", large)]
        .into_iter()
        .map(|(name, things)| {
            let source = gameplay_source(things);
            let modules = [Module {
                path: "bench.hor",
                source: &source,
            }];
            let program = Rc::new(compile_source(&source));
            let develop = Rc::new(compile_in(&source, Profile::Dev));
            let timed = |work: &mut dyn FnMut()| {
                let samples = (0..cfg.samples.max(1))
                    .map(|_| {
                        let began = Instant::now();
                        work();
                        began.elapsed().as_nanos() as f64
                    })
                    .collect();
                SampleStats::from_samples(samples)
            };
            CompileTime {
                name,
                lines: source.lines().count(),
                dev: timed(&mut || {
                    let made = compile(&modules, Profile::Dev);
                    assert!(black_box(made).error().is_none());
                }),
                release: timed(&mut || {
                    let made = compile(&modules, Profile::Release);
                    assert!(black_box(made).error().is_none());
                }),
                jit_dev: timed(&mut || {
                    black_box(JitModule::compile(develop.clone()).expect("jit"));
                }),
                jit: timed(&mut || {
                    black_box(JitModule::compile(program.clone()).expect("jit"));
                }),
            }
        })
        .collect()
}

/// Run all Phase 0 suites (a)–(e) with the given configuration.
pub fn run_all(cfg: &BenchConfig) -> Vec<PairedComparison> {
    SUITES.iter().map(|(_, run)| run(cfg)).collect()
}

/// A benchmark, run on its own.
pub type Suite = fn(&BenchConfig) -> PairedComparison;
/// Every benchmark by name.
pub const SUITES: &[(&str, Suite)] = &[
    ("int_hash", bench_int_hash),
    ("mandel_f64", bench_mandel_f64),
    ("vec2_integrate", bench_vec2_integrate),
    ("class_fields", bench_class_fields),
    ("shape_alloc", bench_shape_alloc),
    ("enum_switch", bench_enum_switch),
    ("mover_10k", bench_mover_10k),
    ("mover_10k_list", bench_mover_10k_list),
    ("saxpy_buffer", bench_saxpy_buffer),
    ("par_map_sum", bench_par_map_sum),
    ("await_timer_1k", bench_await_timer_1k),
    ("game_particles", bench_particles),
    ("game_bodies", bench_bodies),
    ("game_party", bench_party),
    ("game_paths", bench_paths),
    ("game_enemies", bench_enemies),
    ("game_tiles", bench_tiles),
    ("game_battle", bench_battle),
    ("game_watch", bench_watch),
    ("game_patrol", bench_patrol),
    ("views", bench_views),
    ("asks", bench_asks),
    ("crowd_1k", bench_crowd),
    ("calls", bench_calls),
    ("maps", bench_maps),
    ("texts", bench_texts),
    ("makes", bench_makes),
    ("swarm", bench_swarm),
];
