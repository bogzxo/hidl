//! Tests for the harness itself. No VM result is synthesized as a passing case.
use hidl_compiler::Site;
use hidl_conformance::{
    suite,
    vm::{Action, Detail, Disposition, Outcome, Profile, Scalar},
};
use hidl_syntax::Span;

#[test]
fn every_case_ends_where_it_says() {
    let report = suite();
    assert_eq!(report.executions.len(), 3 * report.plans.len());
    for (plan, runs) in report.plans.iter().zip(report.executions.chunks(3)) {
        for (profile, run) in hidl_conformance::vm::PROFILES.into_iter().zip(runs) {
            assert_eq!((&run.id, run.profile), (&plan.id, profile));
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
