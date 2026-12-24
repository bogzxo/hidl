use hidl_bench::{BenchConfig, SUITES, bench_cold_launch_aot_vs_source, bench_compile};

fn main() {
    let mut cfg = BenchConfig::default();
    let mut filter: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--samples"
            && let Some(val) = args.next()
            && let Ok(n) = val.parse::<usize>()
        {
            cfg.samples = n.max(1);
        } else if arg == "--dev" {
            cfg.profile = hidl_compiler::Profile::Dev;
        } else if arg == "--debug" {
            cfg.profile = hidl_compiler::Profile::Debug;
        } else if arg == "--count" {
            hidl_bench::count_lines();
        } else if arg == "--compiled" {
            hidl_bench::only_compiled();
        } else if arg == "--why" {
            hidl_bench::say_why();
        } else if arg == "--smoke" {
            cfg = BenchConfig::smoke();
        } else if !arg.starts_with('-') {
            filter = Some(arg);
        }
    }

    if filter.as_deref().is_none_or(|f| f == "compile") {
        for t in bench_compile(&cfg, 250) {
            println!(
                "compile {:<6} {:>6} lines  dev {:>9.2} ms  release {:>9.2} ms  jit dev {:>9.2} ms  jit release {:>9.2} ms",
                t.name,
                t.lines,
                t.dev.median_ns / 1e6,
                t.release.median_ns / 1e6,
                t.jit_dev.median_ns / 1e6,
                t.jit.median_ns / 1e6,
            );
        }
        if filter.is_some() {
            return;
        }
        println!();
    }

    println!(
        "{:<5} {:<18} {:>11} {:>11} {:>11} {:>11} {:>11} {:>8} {:>8} {:>8} {:>18}",
        "Suite",
        "Benchmark",
        "T0 med(us)",
        "T1 med(us)",
        "T2S med(us)",
        "R1 med(us)",
        "R2 med(us)",
        "T0/R2",
        "T1/R2",
        "T2S/R2",
        "Digest"
    );
    for (name, run) in SUITES {
        if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
            continue;
        }
        let r = run(&cfg);
        let t1_str = match &r.jit_t1 {
            Some(s) => format!("{:.2}", s.median_ns / 1e3),
            None => "-".to_owned(),
        };
        let t2s_str = match &r.aot_t2s {
            Some(s) => format!("{:.2}", s.median_ns / 1e3),
            None => "-".to_owned(),
        };
        let t1_ratio = match r.ratio_t1_r2 {
            Some(ratio) => format!("{ratio:.2}x"),
            None => "-".to_owned(),
        };
        let t2s_ratio = match r.ratio_t2s_r2 {
            Some(ratio) => format!("{ratio:.2}x"),
            None => "-".to_owned(),
        };
        println!(
            "{:<5} {:<18} {:>11.2} {:>11} {:>11} {:>11.2} {:>11.2} {:>7.2}x {:>8} {:>8} {:#018x}",
            r.suite,
            r.name,
            r.vm_t0.median_ns / 1e3,
            t1_str,
            t2s_str,
            r.rust_r1.median_ns / 1e3,
            r.rust_r2.median_ns / 1e3,
            r.ratio_t0_r2,
            t1_ratio,
            t2s_ratio,
            r.digest,
        );
    }

    if filter.is_none() {
        let cold = bench_cold_launch_aot_vs_source(&cfg);
        println!(
            "\nCold launch (mandel_f64): source+VM={:.2} us vs NativeAOT(.hni {} B)={:.2} us -> {:.2}x faster (digest={:#018x})",
            cold.source_compile_and_run.median_ns / 1e3,
            cold.image_bytes_len,
            cold.aot_load_and_run.median_ns / 1e3,
            cold.speedup,
            cold.digest,
        );
    }
}
