//! `cargo run -p hidl-conformance` lists the cases of the specification, `-- --raw` what each of them did.
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let is_raw = args == ["--raw"];
    if !is_raw && !args.is_empty() {
        eprintln!("usage: hidl-conformance [--raw]");
        return ExitCode::FAILURE;
    }
    let report = hidl_conformance::suite();
    if is_raw {
        println!("case\tprofile\tsteps\toutcome\ttrace\tlogs");
        for run in report.executions {
            println!(
                "{}\t{:?}\t{}\t{:?}\t{:?}\t{:?}",
                run.id, run.profile, run.steps, run.outcome, run.trace, run.logs
            );
        }
        return ExitCode::SUCCESS;
    }
    for row in &report.rows {
        println!("{}\t{}\t{}\t{}", row.chapter, row.section, row.id, row.goal);
    }
    println!(
        "{} cases, {} of them run, {} runs",
        report.rows.len(),
        report.plans.len(),
        report.executions.len()
    );
    ExitCode::SUCCESS
}
