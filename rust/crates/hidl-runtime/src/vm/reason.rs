//! Faults as sentences for people.
use super::{Reason, TrapKind, Type};

/// What to write where a number does not fit. Only one written out in the source
/// changes its type by itself.
fn conversion(expected: Type, actual: Type) -> String {
    match (number(expected), number(actual)) {
        (Some(name), Some(_)) => format!(". Write `as {name}` behind the value to convert it"),
        _ => String::new(),
    }
}
/// How a script writes a type of numbers.
fn number(ty: Type) -> Option<&'static str> {
    match ty {
        Type::Int => Some("int"),
        Type::F32 => Some("f32"),
        Type::F64 => Some("f64"),
        _ => None,
    }
}

/// Instead of the `Debug` form: `Zero(100, 0)` is `Division by zero: 100 / 0`.
impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&match self {
            Reason::Zero(a, b) => format!("Division by zero: {a} / {b}"),
            Reason::Boundary { expected, actual } => {
                let text = format!("Type check failed: expected {expected:?}, got {actual:?}");
                text + &conversion(*expected, *actual)
            }
            Reason::Field {
                class,
                field,
                declared,
                given,
                expected,
                actual,
            } => {
                let text = format!("Field '{field}' of {class} is {declared}, not {given}");
                text + &conversion(*expected, *actual)
            }
            Reason::Invalid => "Invalid operation for these values".into(),
            Reason::Bounds { index, length } => {
                format!("Index {index} is out of bounds for length {length}")
            }
            Reason::Member(name) => format!("No member '{name}' on this value"),
            Reason::Stale => "Use of a stale handle (the value was released)".into(),
            Reason::Steps(n) => {
                format!("Step budget of {n} instructions exceeded: is there an infinite loop?")
            }
            Reason::Depth(n) => format!("Call depth {n} exceeded: is there infinite recursion?"),
            Reason::Registers => "Register limit exceeded".into(),
            Reason::Heap => "Heap limit exceeded".into(),
            Reason::Cancelled => "Execution was cancelled".into(),
            Reason::Uninitialized => "Read of a value before it was initialized".into(),
            Reason::FunctionRemoved => "Call to a function removed by a reload".into(),
            Reason::FailedAwait(why) if why.is_empty() => "Awaited task failed".into(),
            Reason::FailedAwait(why) => why.clone(),
            // The message already names the operation and says what went wrong.
            #[cfg(feature = "bindings")]
            Reason::Host {
                error: crate::bindings::Error::Failed(message),
                ..
            } => format!("host error: {message}"),
            #[cfg(feature = "bindings")]
            Reason::Host { name, error, .. } => format!("Host function {name} failed: {error:?}"),
            Reason::Explicit(TrapKind::ZeroDivisor) => "Division by zero".into(),
            Reason::Explicit(TrapKind::TypeCheck) => "Type check failed".into(),
            Reason::Explicit(TrapKind::Index) => "Index out of bounds".into(),
            Reason::Explicit(TrapKind::Member) => "No such member".into(),
        })
    }
}
