use std::{env, process::ExitCode};
fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let strict = match args.as_slice() {
        [] => true,
        [mode] if mode == "--require-all" => true,
        [mode] if mode == "--available" || mode == "--raw" => false,
        _ => {
            eprintln!("usage: hidl-conformance [--available|--require-all|--raw]");
            return ExitCode::FAILURE;
        }
    };
    let report = hidl_conformance::suite();
    if args.first().is_some_and(|s| s == "--raw") {
        println!("case\tprofile\tsteps\toutcome\ttrace\tlogs");
        for run in report.executions {
            println!(
                "{}\t{:?}\t{}\t{:?}\t{:?}\t{:?}",
                run.id, run.profile, run.steps, run.outcome, run.trace, run.logs
            );
        }
        return ExitCode::SUCCESS;
    }
    println!("section\tcase\tcontext\tgoal\treached\tneeds\towner\tstatus");
    for row in &report.rows {
        let status = row.pending.as_ref().map_or_else(
            || "complete".to_string(),
            |reason| format!("pending: {reason}"),
        );
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.section, row.id, row.context, row.goal, row.reached, row.needs, row.owner, status
        );
    }
    let pending = report.pending();
    println!(
        "{} cases, {} complete, {pending} pending, {} VM inputs, {} profile runs",
        report.rows.len(),
        report.rows.len() - pending,
        report.plans.len(),
        report.executions.len()
    );
    if strict && pending != 0 {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}
