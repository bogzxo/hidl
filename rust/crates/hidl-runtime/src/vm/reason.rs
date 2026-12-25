//! Faults as sentences for people.
use super::{Reason, TrapKind, Type};
use hidl_compiler::mir::{Element, Module};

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
        Type::F64 => Some("float"),
        _ => None,
    }
}

/// How a script writes a type, as far as that can be said without its program.
fn spelled(ty: Type) -> String {
    let of = |el: Element| match el {
        Element::U8 => "u8".into(),
        el => spelled(el.ty()),
    };
    match ty {
        Type::Class(_) => "an object of a class".into(),
        Type::Record(_) => "a struct".into(),
        Type::Enum(_) => "a value of an enum".into(),
        Type::Product(_) => "tuple".into(),
        Type::List(el) => format!("list<{}>", of(el)),
        Type::Map(el) => format!("map<text, {}>", of(el)),
        Type::Buffer(el) => format!("Buffer<{}>", of(el)),
        ty => Module::default().spelled(ty),
    }
}

/// What a function of the host says about the values it was given.
#[cfg(feature = "bindings")]
fn refused(error: &crate::bindings::Error) -> Option<String> {
    use crate::bindings::Error;
    Some(match error {
        Error::Argument(i) => {
            let place = ["first", "second", "third", "fourth", "fifth"].get(*i);
            let place = place.map_or_else(|| format!("value {}", i + 1), |place| format!("{place} value"));
            format!("can't take what it is given as its {place}")
        }
        Error::Arity { expected: 1, actual } => format!("takes one value and is given {actual}"),
        Error::Arity { expected, actual } => format!("takes {expected} values and is given {actual}"),
        Error::Data(why) => format!("doesn't take this: {why}"),
        _ => return None,
    })
}

/// Instead of the `Debug` form: `Zero(100, 0)` is `Division by zero: 100 / 0`.
impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&match self {
            Reason::Zero(a, b) => format!("Division by zero: {a} / {b}"),
            // A number by itself would have become a `float`.
            Reason::Boundary { expected: Type::F64, actual: actual @ (Type::Int | Type::F32) } => {
                let given = spelled(*actual);
                format!("Type check failed: expected a list or map of float, got one with {given}")
            }
            Reason::Boundary { expected, actual } => {
                let given = match actual {
                    // The machine only knows that it is something else.
                    Type::Dynamic => "another value".into(),
                    &ty => spelled(ty),
                };
                let text = format!("Type check failed: expected {}, got {given}", spelled(*expected));
                text + &conversion(*expected, *actual)
            }
            Reason::Object { wanted, given } => {
                format!("Type check failed: expected an object of {wanted}, got one of {given}")
            }
            Reason::Struct { wanted, why } => format!("Type check failed: expected {wanted}, {why}"),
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
            Reason::Missing { message, .. } => message.clone(),
            Reason::Stale => "Use of a stale handle (the value was released)".into(),
            Reason::Steps(n) => {
                format!("Step budget of {n} instructions exceeded: is there an infinite loop?")
            }
            Reason::Depth(n) => format!("Call depth {n} exceeded: is there infinite recursion?"),
            Reason::Registers => "Register limit exceeded".into(),
            Reason::Heap => "The scripts hold more than their memory allows: does a loop make things without an end, or without an `await`?".into(),
            Reason::Cancelled => "Execution was cancelled".into(),
            Reason::Uninitialized => "Read of a value before it was initialized".into(),
            Reason::FunctionRemoved => "Call to a function removed by a reload".into(),
            Reason::Overtaken => "While this function waited, a reload put a class, a struct or an enum in front of others, changed a case or took one of them away. It can't go on with the old ones and ends here".into(),
            Reason::FailedAwait(why) if why.is_empty() => "Awaited task failed".into(),
            Reason::FailedAwait(why) => why.clone(),
            // The message already names the operation and says what went wrong.
            #[cfg(feature = "bindings")]
            Reason::Host {
                error: crate::bindings::Error::Failed(message),
                ..
            } => message.clone(),
            #[cfg(feature = "bindings")]
            Reason::Host { name, error, .. } if let Some(why) = refused(error) => {
                // What a script calls a function that only the compiler names.
                let name = match name.strip_prefix("core.").unwrap_or(name) {
                    "list.$sorted" => "sort_by",
                    "list.$least" => "min_by",
                    "list.$most" => "max_by",
                    name => name,
                };
                format!("{name} {why}")
            }
            #[cfg(feature = "bindings")]
            Reason::Host { name, error, .. } => format!("Host function {name} failed: {error:?}"),
            Reason::Explicit(TrapKind::ZeroDivisor) => "Division by zero".into(),
            Reason::Explicit(TrapKind::TypeCheck) => "Type check failed".into(),
            Reason::Explicit(TrapKind::Index) => "Index out of bounds".into(),
            Reason::Explicit(TrapKind::Member) => "No such member".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_have_the_names_a_script_gives_them() {
        let says = |expected, actual| Reason::Boundary { expected, actual }.to_string();
        assert_eq!(
            says(Type::List(Element::Int), Type::Null),
            "Type check failed: expected list<int>, got null"
        );
        assert_eq!(
            says(Type::Class(3), Type::Dynamic),
            "Type check failed: expected an object of a class, got another value"
        );
        assert_eq!(
            says(Type::Int, Type::F64),
            "Type check failed: expected int, got float. Write `as int` behind the value to convert it"
        );
    }
}
