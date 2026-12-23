//! Tests for the harness itself. No VM result is synthesized as a passing case.
use hidl_compiler::Site;
use hidl_conformance::{
    suite,
    vm::{Action, Detail, Disposition, Outcome, Profile, Scalar},
};
use hidl_syntax::Span;
use std::process::Command;

#[test]
fn available_stages_and_verified_inputs() {
    let report = suite();
    assert_eq!(report.rows.len(), 84);
    assert_eq!(report.pending(), 16);
    for (stage, count) in [
        ("lex", 3),
        ("parse", 11),
        ("suspend", 1),
        ("package", 1),
        ("build", 1),
        ("resolve", 14),
        ("comptime", 2),
        ("check", 6),
        ("mir", 2),
        ("vm", 43),
    ] {
        assert_eq!(
            report.rows.iter().filter(|r| r.reached == stage).count(),
            count
        );
    }
    assert_eq!(report.plans.len(), 43);
    assert_eq!(report.executions.len(), 129);
    assert_eq!(
        report.plans.iter().filter(|p| p.actions.is_empty()).count(),
        9
    );
    for plan in report.plans {
        let row = report.rows.iter().find(|r| r.id == plan.id).unwrap();
        assert_eq!(row.reached, "vm");
        assert!(row.pending.is_none());
        assert_eq!(
            row.goal.starts_with("trap "),
            plan.actions.is_empty() || plan.id == "cast"
        );
        let runs = report
            .executions
            .iter()
            .filter(|run| run.id == plan.id)
            .collect::<Vec<_>>();
        assert_eq!(runs.len(), 3);
        for (profile, run) in hidl_conformance::vm::PROFILES.into_iter().zip(runs) {
            assert_eq!(run.profile, profile);
            assert!(run.steps > 0);
            plan.check(profile, &run.outcome).unwrap();
        }
        if plan.id == "loop_edges" {
            assert!(
                matches!(&plan.actions[..],[Action::Call(a,x),Action::Call(b,y)] if a==b&&x==&[9]&&y==&[0])
            );
        }
        if plan.id == "file_call" {
            let paths: Vec<_> = plan
                .module
                .initializers
                .iter()
                .map(|&f| {
                    plan.module.files[plan.module.functions[f].source]
                        .path
                        .as_str()
                })
                .collect();
            assert_eq!(paths, ["library.hor", "file_call.hor"]);
        }
    }
}

#[test]
fn oracle_rejects_numeric_and_profile_mismatches() {
    let report = suite();
    let get = |id| report.plans.iter().find(|p| p.id == id).unwrap();
    let wrong_sign = Outcome::Values(vec![
        Scalar::Int(1),
        Scalar::F64(1.0_f64.to_bits()),
        Scalar::F32(0.25_f32.to_bits()),
        Scalar::F32(0.5_f32.to_bits()),
        Scalar::F64(1.25_f64.to_bits()),
        Scalar::F64(0),
    ]);
    assert!(
        get("q6_forms")
            .check(Profile::Release, &wrong_sign)
            .is_err()
    );
    let fault = |code: &str, detail, disposition| Outcome::Fault {
        code: code.to_owned(),
        site: Site {
            file: 0,
            span: Span { start: 35, end: 40 },
        },
        detail,
        disposition,
    };
    let div = get("div_zero");
    let paused = Disposition::PausedAtInstructionWithLiveState;
    assert!(
        div.check(Profile::Dev, &fault("V001", Detail::Operands(8, 0), paused))
            .is_err()
    );
    assert!(
        div.check(
            Profile::Debug,
            &fault(
                "V002",
                Detail::Operands(8, 0),
                Disposition::PausedAtInstructionWithLiveState
            )
        )
        .is_err()
    );
    assert!(
        div.check(
            Profile::Release,
            &fault(
                "V001",
                Detail::Operands(7, 0),
                Disposition::HostUnwoundToNull { logged_line: 1 }
            )
        )
        .is_err()
    );
}

#[test]
fn strict_cli_rejects_pending_execution() {
    let result = Command::new(env!("CARGO_BIN_EXE_hidl-conformance"))
        .arg("--require-all")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let report = String::from_utf8(result.stdout).unwrap();
    assert!(report.contains("68 complete, 16 pending, 43 VM inputs, 129 profile runs"));
    assert!(report.contains("check T001 12..13\tmir\t6.6\t6.6\tpending"));
}
