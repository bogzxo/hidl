//! What a script asks the objects of its host takes short ways in compiled code.
//! They end where the interpreter does, also when something is not as usual.
use super::behaviours::{check, sweep};
use super::*;

const SOURCE: &str = include_str!("../fixtures/routes.hor");
type Calls = Vec<(&'static str, Vec<Value>)>;

fn text(x: &str) -> Value {
    Value::Text(x.into())
}
fn usual() -> Calls {
    let mut calls: Calls = vec![("ask", vec![])];
    // The host gives the first, and nothing keeps it from giving the others.
    for dt in [Value::F32(0.5), Value::F64(0.25), Value::Int(1)] {
        calls.push(("fixed_tick", vec![dt]));
    }
    for name in ["left", "right", "gone", "word", "left"] {
        calls.push(("named", vec![text(name)]));
        calls.push(("found", vec![text(name)]));
        calls.push(("anything", vec![text(name)]));
        calls.push(("nothing", vec![text(name)]));
        calls.push(("looks", vec![text(name)]));
        calls.push(("taken", vec![text(name)]));
    }
    calls.extend([
        ("taken_later", vec![text("left")]),
        ("checked", vec![Value::F32(1.5), Value::Int(0)]),
        ("checked", vec![Value::F32(1.5), Value::Int(2)]),
        ("checked", vec![Value::Int(7), Value::Int(2)]),
        ("counts", vec![]),
        ("changes", vec![]),
        ("counts", vec![]),
        ("writes", vec![Value::Int(3)]),
        ("writes", vec![Value::Int(3)]),
        ("deep", vec![]),
        ("host", vec![Value::F32(7.0)]),
        ("host_fails", vec![Value::F32(1.0)]),
        ("host_lies", vec![Value::Int(3)]),
        ("host_changes", vec![]),
        ("ask", vec![]),
    ]);
    calls
}
/// Each of them leaves the world as it is not meant to be, so each has its own.
fn unusual() -> Vec<Calls> {
    let zero = || vec![Value::Int(0)];
    let calls = [
        ("fixed_tick", vec![text("later")]),
        ("fixed_tick", vec![Value::Null]),
        ("untyped", vec![]),
        ("no_function", vec![]),
        ("failing", vec![]),
        ("too_many", vec![]),
        ("no_text", vec![]),
        ("checked", vec![text("left"), Value::Int(0)]),
        ("checked", vec![text("left"), Value::Int(1)]),
        ("taken", vec![Value::Int(5)]),
        ("taken_later", vec![Value::Int(5)]),
        ("taken_map", vec![Value::Null]),
        ("wrong_value", vec![]),
        ("wrong_read", vec![]),
        ("not_there", vec![]),
        ("through_null", vec![]),
        ("write_through_null", vec![]),
        ("host_fails", vec![Value::F32(-1.0)]),
        ("host_lies", vec![Value::Int(9)]),
        ("order", zero()),
        ("order", vec![Value::Int(1)]),
        ("order_back", zero()),
        ("order_call", zero()),
    ];
    calls
        .map(|call| vec![call.clone(), ("ask", vec![]), call])
        .into()
}

#[test]
fn short_ways_end_where_the_long_ones_do() {
    let t = Tiers::new(SOURCE);
    let mir = t.program.mir();
    let walker = &t.program.gameplay().behaviours[0];
    let interpreted: Vec<_> = mir
        .functions
        .iter()
        .filter(|(_, f)| f.parent == Some(walker.constructor))
        .filter_map(|(id, f)| Some(format!("{}: {}", f.name, t.jit.unsupported(id)?)))
        .collect();
    assert_eq!(interpreted, ["careful: `TryEnter` needs the interpreter"]);
    let seen = check(&t, &usual());
    let one = |x: f32| format!("f32 {:08x} ", x.to_bits());
    assert!(seen[1].starts_with(&one(107.75)), "{}", seen[1]);
    check(&t, &[("swapped", vec![]), ("ask", vec![])]);
}

#[test]
fn what_is_not_as_usual_fails_alike() {
    let t = Tiers::new(SOURCE);
    for calls in unusual() {
        let seen = check(&t, &calls);
        assert!(seen[1].contains("line"), "{}: {}", calls[0].0, seen[1]);
    }
}

/// Compiled code leaves in the middle of each way and of what it calls.
in_each_profile! { a_budget_ends_every_way_at_the_same_step: Dev Debug; }
fn a_budget_ends_every_way_at_the_same_step(profile: Profile) {
    let t = &exits::Development::new(in_profile(SOURCE, profile));
    let unusual = unusual().into_iter().map(|mut calls| calls.remove(0));
    let mut steps = 0;
    for (name, args) in usual().into_iter().chain(unusual) {
        steps += sweep(t, name, &args);
    }
    assert!(steps > 500, "{steps}");
}
