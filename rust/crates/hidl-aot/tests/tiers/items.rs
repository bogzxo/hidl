//! `list[n]` and `list.length` where the compiler has no type for the list.
//! Compiled code reads what is there without the interpreter, and leaves it to
//! the interpreter to say what is wrong with the rest.
use super::behaviours::{check, sweep};
use super::*;

const SOURCE: &str = include_str!("../fixtures/items.hor");

/// Every kind of item, before the first one and past the last one as well.
fn calls() -> Vec<(&'static str, Vec<Value>)> {
    let int = |i| vec![Value::Int(i)];
    let mut calls = vec![("sum", vec![]), ("places", vec![])];
    for i in [-1, 0, 1, 2, 3, 4, 5, 6, 7, i64::MAX, i64::MIN] {
        for name in [
            "any", "whole", "real", "vector", "missing", "paired", "number", "letter", "of_map",
            "of_host", "through_null", "careful",
        ] {
            calls.push((name, int(i)));
        }
        calls.push(("inner", vec![Value::Int(4), Value::Int(i)]));
        calls.push(("inner", vec![Value::Int(i), Value::Int(0)]));
        for d in [0, 1] {
            calls.push(("order", vec![Value::Int(i), Value::Int(d)]));
            calls.push(("order_back", vec![Value::Int(i), Value::Int(d)]));
        }
    }
    calls.extend([
        ("count_null", vec![]),
        ("grows", int(5)),
        ("shrinks", vec![]),
        ("sum", vec![]),
    ]);
    calls
}

#[test]
fn items_of_lists_without_a_type_are_the_same() {
    let t = Tiers::new(SOURCE);
    // A fault may end what a behaviour does, so each call has its own as well.
    let mut faults = 0;
    for call in calls() {
        let seen = check(&t, &[call.clone(), call]);
        faults += usize::from(seen[1].contains("line"));
    }
    assert!(faults > 50, "{faults}");
    check(&t, &calls());
}

#[test]
fn a_budget_ends_them_at_the_same_step() {
    let t = Tiers::new(SOURCE);
    for t in &t.development {
        let mut steps = 0;
        for (name, args) in calls() {
            // What is far outside is no other way than what is just outside.
            if !matches!(args.first(), Some(Value::Int(i64::MAX | i64::MIN))) {
                steps += sweep(t, name, &args);
            }
        }
        assert!(steps > 500, "{steps}");
    }
}
