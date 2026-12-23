//! VM throughput. Run with `cargo bench -p hidl-runtime --bench vm`.
//! No dependencies: each workload runs a fixed number of times and the
//! best wall time is reported, with the steps the VM counted for it.
use hidl_compiler::{Module, Profile, compile};
use hidl_runtime::{Value, Vm, vm::Limits};
use std::{hint::black_box, time::Instant};

const WORKLOADS: &[(&str, &str, i64)] = &[
    (
        "int_loop",
        "func run(n: int): int { var total = 0; for (i in 0..n) { total += i * 3 % 7; } total }",
        2_000_000,
    ),
    (
        "while_loop",
        "func run(n: int): int { var i = 0; var acc = 0; while (i < n) { acc = acc + i % 255; i += 1; } acc }",
        2_000_000,
    ),
    (
        "float_loop",
        "func run(n: int): int { var x = 0.0; for (i in 0..n) { x = x * 0.5 + 1.25; } if (x > 2.0) return 1; 0 }",
        1_000_000,
    ),
    (
        "fib_calls",
        "func fib(n: int): int { if (n < 2) return n; fib(n - 1) + fib(n - 2) } func run(n: int): int => fib(n);",
        25,
    ),
    (
        "closure_calls",
        "func run(n: int): int { var total = 0; let add = (x) => x + 1; for (i in 0..n) { total += add(i); } total }",
        500_000,
    ),
    (
        "list_push_index",
        "func run(n: int): int { let xs: list<int> = []; for (i in 0..n) { xs.push(i); } var s = 0; for (i in 0..n) { s += xs[i]; } s }",
        300_000,
    ),
    (
        "dynamic_fields",
        "func run(n: int): int { let o: dynamic = {x: 1, y: 2, z: 3}; var s = 0; for (i in 0..n) { s += o.x + o.z; } s }",
        500_000,
    ),
    (
        "shape_fields",
        "struct P { x: int, y: int } func run(n: int): int { let p = P { x: 2, y: 5 }; var s = 0; for (i in 0..n) { s += p.x * p.y; } s }",
        500_000,
    ),
    (
        "text_index",
        "func run(n: int): int { let s = \"abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz\"; var hits = 0; for (i in 0..n) { if (s[i % 60] == \"z\") hits += 1; } hits }",
        300_000,
    ),
];

fn calibrate() {
    // The same work as `int_loop` with every value forced through memory,
    // to separate machine speed from interpreter cost.
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let start = Instant::now();
        let mut total = 0i64;
        for i in 0..black_box(2_000_000i64) {
            total = black_box(total.wrapping_add(black_box(i).wrapping_mul(3) % 7));
        }
        black_box(total);
        best = best.min(start.elapsed().as_secs_f64());
    }
    println!("{:<18} {:<8} {:>9.3} ms", "native_int_loop", "Rust", best * 1e3);
}

fn main() {
    let filter = std::env::args().nth(1).filter(|a| !a.starts_with('-'));
    if filter.is_none() {
        calibrate();
    }
    for &(name, src, n) in WORKLOADS {
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        for profile in [Profile::Release, Profile::Debug] {
            let program = compile(
                &[Module {
                    path: "bench.hor",
                    source: src,
                }],
                profile,
            );
            if let Some(e) = program.error() {
                println!("{name:<18} {profile:?}: compile error {e:?}");
                continue;
            }
            let limits = Limits {
                steps: u64::MAX,
                ..Limits::default()
            };
            let mut vm = Vm::with_limits(program, limits).unwrap();
            let run = vm.program().lookup("bench.hor", "run").unwrap();
            if std::env::var_os("HIDL_DUMP").is_some() && profile == Profile::Release {
                for (i, code) in vm.program().bytecode()[run.0 as usize].code.iter().enumerate() {
                    println!("  {i:>3}: {code:?}");
                }
            }
            let mut best = f64::INFINITY;
            let mut steps = 0;
            let mut result = Value::Null;
            for _ in 0..5 {
                let start = Instant::now();
                result = black_box(vm.call(run, &[Value::Int(n)]).unwrap());
                best = best.min(start.elapsed().as_secs_f64());
                steps = vm.steps();
                if let Some(f) = vm.fault() {
                    println!("{name}: fault {f:?}");
                    break;
                }
                vm.finish_tick().unwrap();
            }
            println!(
                "{name:<18} {:<8} {:>9.3} ms {:>10} steps {:>7.1} Msteps/s  -> {result:?}",
                format!("{profile:?}"),
                best * 1e3,
                steps,
                steps as f64 / best / 1e6,
            );
        }
    }
}
