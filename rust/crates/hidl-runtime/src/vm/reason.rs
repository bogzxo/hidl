//! Faults as sentences for people.
use super::{Reason, TrapKind, Type};
use crate::Value;
use hidl_compiler::mir::{Binary, Element, Module, Unit};

/// What to write where a number does not fit. Only one written out in the source
/// changes its type by itself.
fn conversion(expected: Type, actual: Type) -> String {
    match (number(expected), number(actual)) {
        (Some(name), Some(_)) => format!(". Add `as {name}` after the value to convert it"),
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

/// What a value is, in the words of a sentence.
pub(super) fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a bool",
        Value::Int(_) => "an int",
        Value::F32(_) | Value::F64(_) => "a float",
        Value::Text(_) => "text",
        Value::List(_) | Value::Frozen(_) => "a list",
        Value::Tuple(_) => "a tuple",
        Value::Map(_) => "a map",
        Value::Buffer(_) => "a Buffer",
        Value::Object(_) => "an object",
        Value::Closure(_) => "a function",
        Value::Vec2(_) => "a vec2",
        Value::Vec3(_) => "a vec3",
        Value::Vec4(_) => "a vec4",
        Value::Quat(_) => "a quat",
        value => match value.unit() {
            Some(Unit::Frames) => "a number of frames",
            Some(Unit::Ms | Unit::Seconds) => "a duration",
            Some(Unit::Deg) => "an angle",
            Some(_) => "a length",
            None => "a value of another kind",
        },
    }
}

/// Why `a op b` gives nothing.
#[cold]
pub(super) fn apart(op: Binary, a: &Value, b: &Value) -> Reason {
    let sign = match op {
        Binary::Add => "+",
        Binary::Sub => "-",
        Binary::Mul => "*",
        Binary::Div => "/",
        Binary::Rem => "%",
        Binary::Eq => "==",
        Binary::Ne => "!=",
        Binary::Lt => "<",
        Binary::Le => "<=",
        Binary::Gt => ">",
        Binary::Ge => ">=",
    };
    let mut text = format!("`{sign}` can't be used with {} and {}.", kind(a), kind(b));
    match (a, b) {
        (Value::Null, _) | (_, Value::Null) => {
            text.push_str(" One of the values is null.");
        }
        (Value::Text(_), _) | (_, Value::Text(_)) if op == Binary::Add => {
            text.push_str(" Use `$\"{a}{b}\"` to join both as text.");
        }
        (Value::List(_), Value::List(_)) if op == Binary::Add => {
            text.push_str(" Use `core.list.concat(a, b)` to join them.");
        }
        _ => {}
    }
    Reason::Unfit(text)
}

/// Why there is no `-value`.
#[cold]
pub(super) fn unsigned(value: &Value) -> Reason {
    Reason::Unfit(format!("`-` requires a number, found {}.", kind(value)))
}

/// Why a loop over `value` does nothing.
#[cold]
pub(super) fn unlooped(value: &Value) -> Reason {
    Reason::Unfit(format!("A loop requires a list, a map or text, found {}.", kind(value)))
}

impl Reason {
    /// Whether a function that waited while its script was changed can end this way because what it goes on with is gone or
    /// another one since. A host ends it quietly then. One that calculates with `null` is a mistake as ever.
    pub fn is_from_a_change(&self) -> bool {
        use Reason as R;
        let gone = matches!(self, R::Member(_) | R::Missing { .. } | R::Field { .. } | R::FunctionRemoved);
        gone || matches!(self, R::Boundary { .. } | R::Overtaken)
    }

    /// Why calling `value` does nothing. Compiled code asks as well.
    #[cold]
    #[doc(hidden)]
    pub fn uncalled(value: &Value) -> Self {
        Self::Unfit(format!("Only functions can be called, found {}.", kind(value)))
    }

    /// Why `word`, which is `race`, `all` or `within`, does nothing with `value`.
    #[cold]
    pub(super) fn untasked(word: &str, value: &Value) -> Self {
        Self::Unfit(format!("`{word}` requires calls and tasks, found {}.", kind(value)))
    }
}

/// Why a function that takes `wanted` values does nothing with `given`.
#[cold]
pub(super) fn miscounted(wanted: usize, given: usize) -> Reason {
    let values = if wanted == 1 { "value" } else { "values" };
    Reason::Unfit(format!("This function takes {wanted} {values}, but {given} were passed."))
}

/// Why brackets behind `value` with `key` in them give nothing.
#[cold]
pub(super) fn unindexed(value: &Value, key: &Value) -> Reason {
    let (of, key) = (kind(value), kind(key));
    Reason::Unfit(match value {
        Value::Null => {
            let message = "`null` can't be indexed.";
            return Reason::Missing { name: "[]".into(), message: message.into() };
        }
        Value::Map(_) | Value::Object(_) => format!("The key of {of} must be text, found {key}."),
        Value::List(_) | Value::Frozen(_) | Value::Tuple(_) | Value::Buffer(_) | Value::Text(_) => {
            format!("The index of {of} must be an int, found {key}.")
        }
        _ => format!("Only a list, a map or text can be indexed, found {of}."),
    })
}

/// What a function of the host says about the values it was given.
#[cfg(feature = "bindings")]
fn refused(error: &crate::bindings::Error) -> Option<String> {
    use crate::bindings::Error;
    Some(match error {
        Error::Argument(i) => {
            let place = ["first", "second", "third", "fourth", "fifth"].get(*i);
            let place = place.map_or_else(|| format!("value {}", i + 1), |place| format!("{place} value"));
            format!("doesn't support this type as its {place}")
        }
        Error::Arity { expected: 1, actual } => format!("takes one value, but {actual} were passed"),
        Error::Arity { expected, actual } => format!("takes {expected} values, found {actual}"),
        Error::Data(why) => format!("doesn't support this: {why}"),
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
            Reason::Unfit(message) => message.clone(),
            // `pop()` and `[^1]`.
            Reason::Bounds { index: -1, length: 0 } => "There is no last item because it is empty".into(),
            Reason::Bounds { index, length: 0 } => format!("There is no item at {index} because it is empty"),
            Reason::Bounds { index: -1, length } => {
                format!("Index -1 is out of bounds for length {length}. The last item is `[^1]`")
            }
            Reason::Bounds { index, length } => {
                format!("Index {index} is out of bounds for length {length}")
            }
            Reason::Member(name) => format!("No member '{name}' on this value"),
            Reason::Missing { message, .. } => message.clone(),
            Reason::Stale => "Invalid handle. The value was released".into(),
            Reason::Steps(n) => {
                format!("Limit of {n} instructions exceeded. Check for an infinite loop")
            }
            Reason::Depth(n) => format!("Call depth {n} exceeded. Check for infinite recursion"),
            Reason::Registers => "Register limit exceeded".into(),
            Reason::Heap => "Script memory limit exceeded. Check for a loop that creates objects endlessly or has no `await`".into(),
            Reason::Cancelled => "Execution canceled".into(),
            Reason::Uninitialized => "Read of a value before it was initialized".into(),
            Reason::FunctionRemoved => "Call to a function removed by a reload".into(),
            Reason::Overtaken => "A reload changed or removed a type that this function was using while it waited, so it was stopped".into(),
            Reason::FailedAwait(why) if why.text.is_empty() => "Awaited task failed".into(),
            Reason::FailedAwait(why) => why.text.clone(),
            Reason::Thrown(failure) => failure.message.clone(),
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
                    "list.$sum" => "sum",
                    name => name,
                };
                format!("{name} {why}")
            }
            #[cfg(feature = "bindings")]
            Reason::Host { name, error, .. } => format!("Host function {name} failed: {error:?}"),
            Reason::Explicit(TrapKind::ZeroDivisor) => "Division by zero".into(),
            Reason::Explicit(TrapKind::TypeCheck | TrapKind::Said(_)) => "Type check failed".into(),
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
            "Type check failed: expected int, got float. Add `as int` after the value to convert it"
        );
    }
}
