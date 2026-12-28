//! Objects that the engine or a class made, and what a script hears that asks one of them for a name it does not have.
//! Such an object takes no new names from a script, and keeps what can only be read. A misspelled field would be stored there and read by nobody.
use super::typed::shortened;
use super::{Reason, Vm};
use crate::{Handle, Heap, Object, Trap, Value};
use hidl_compiler::gameplay::{
    Finding,
    schema::{MemberKind, engine_types, may_be_read_only, members},
};
use hidl_compiler::mir::Type;

/// What [`close`] writes into an object that is of none of the engine's types, such as a component of a game's own in
/// Rust.
const OTHER: u32 = u32::MAX;

/// From now on scripts can only change what `object` has. Its host can still add to it. `ty` is the type of the engine
/// it is one of, which stands in the messages.
pub fn close(heap: &mut Heap, object: Handle<Object>, ty: &str) -> Result<(), Trap> {
    let kind = engine_types().iter().position(|&known| known == ty);
    heap.close_object(object, kind.map_or(OTHER, |kind| kind as u32))
}

/// The bits in front of the number of a component, which no type of the engine gets to and which [`OTHER`] doesn't have.
const COMPONENT: u32 = 1 << 30;

/// The number of the struct that an object was made as, if [`Vm::close_component`] said so.
pub(super) fn component(kind: u32) -> Option<u32> {
    (kind != OTHER && kind & COMPONENT != 0).then_some(kind & !COMPONENT)
}

/// Why `name` is no member of a value that is no object. `V004 No member 'count' on this value` would not say what to
/// write in its place.
#[cold]
pub(super) fn without(value: &Value, name: &str) -> Reason {
    let (what, module, own): (_, _, &[&str]) = match value {
        Value::Text(_) => ("Text", "text", &["length"]),
        Value::List(_) => (
            "A list",
            "list",
            &[
                "length", "push", "pop", "insert", "remove", "clear", "map", "filter", "find", "any", "all", "sort_by",
                "min_by", "max_by", "sum",
            ],
        ),
        Value::Map(_) => ("This map", "map", &[]),
        Value::Int(_) | Value::F32(_) | Value::F64(_) => ("A number", "", &[]),
        Value::Bool(_) => ("A bool", "", &[]),
        Value::Null => ("`null`", "", &[]),
        _ => return Reason::Member(name.into()),
    };
    let mut message = format!("{what} has no member '{name}'.");
    if let Some(how) = hidl_compiler::asked(module, Some("value"), name).filter(|_| !module.is_empty()) {
        message.push_str(&format!(" {how}"));
    } else if let Some(own) = hidl_compiler::habit(name).filter(|new| own.contains(new)) {
        message.push_str(&format!(" Use '{own}'."));
    } else if let Some(path) = hidl_compiler::library::beside(module, name) {
        message.push_str(&format!(
            " Use `{path}(…)` with the {module} as the first argument."
        ));
    } else if matches!(value, Value::Map(_)) {
        message.push_str(&format!(" `map[\"{name}\"]` returns null for a missing key."));
    } else if !own.is_empty() {
        message.push_str(&format!(" Available: {}.", own.join(", ")));
    }
    Reason::Missing {
        name: name.into(),
        message,
    }
}

impl Vm {
    /// [`close`] for a component of the scripts. `made` is the struct that the script gave for it, which can't be changed, and
    /// `object` the one that lives in the game. From then on the rules of the component hold for that one.
    pub fn close_component(&mut self, object: Handle<Object>, made: Handle<Object>) -> Result<(), Trap> {
        let records = &self.program.mir().records;
        let number = self.heap.object(made)?.shape().and_then(|shape| records.iter().position(|name| name == shape));
        self.heap.close_object(object, number.map_or(OTHER, |number| COMPONENT | number as u32))
    }

    /// `value` as the engine keeps it in the field `name` of an object of its own. It takes any number for a float and a tuple
    /// for a vector, and whoever reads the field gets what its type says. The engine keeps each float as an `f32`. `is_short`
    /// says that one is there now, which spares the look into the tables.
    pub(super) fn as_kept(&self, kind: u32, name: &str, value: Value, is_short: bool) -> Value {
        if !matches!(value, Value::Int(_) | Value::F64(_) | Value::Tuple(_)) || kind as usize >= engine_types().len() {
            return value;
        }
        if is_short && let Some(short) = shortened(&value, Type::F32) {
            return short;
        }
        let mut members = engine_types().get(kind as usize).into_iter().flat_map(|ty| members(ty));
        let ty = match members.find(|member| member.name == name).map(|member| member.ty.trim_end_matches('?')) {
            Some("float") => Type::F32,
            Some("vec2") => Type::Vec2,
            Some("vec3") => Type::Vec3,
            Some("vec4") => Type::Vec4,
            _ => return value,
        };
        shortened(&value, ty).or_else(|| self.as_vector(&value, ty)).unwrap_or(value)
    }

    /// Whether a script can't put `value` into this object as `name`, which it does not have.
    pub(super) fn is_closed(&self, object: Handle<Object>, name: &str, value: &Value) -> bool {
        if self
            .heap
            .object(object)
            .is_ok_and(|fields| fields.closed().is_some())
        {
            return true;
        }
        // While an object is made it gets its functions and events, and what the compiler notes there.
        let made = matches!(value, Value::Closure(_)) || name.starts_with(['$', '<']);
        !made && self.class_of(object).is_some()
    }

    /// Why a script can't give `name` of this object another value, if the engine only shows it. Compiled code asks for
    /// the names that [`may_be_read_only`] alone.
    #[doc(hidden)]
    pub fn read_only(&self, object: Handle<Object>, name: &str) -> Option<Reason> {
        if !may_be_read_only(name) {
            return None;
        }
        let kind = self.heap.object(object).ok()?.closed()?;
        let member = members(engine_types().get(kind as usize)?)
            .iter()
            .find(|member| member.name == name)?;
        let message = match member.kind {
            _ if !member.is_shown() => return None,
            MemberKind::Method => format!("'{name}' is a function and can't be assigned."),
            _ => format!("'{name}' is read-only."),
        };
        Some(Reason::Missing {
            name: name.into(),
            message,
        })
    }

    /// Why `name` can't be read from or written to an object that does not have it.
    #[cold]
    #[doc(hidden)]
    pub fn missing(&self, object: Handle<Object>, name: &str) -> Reason {
        let plain = || Reason::Member(name.into());
        let Ok(fields) = self.heap.object(object) else {
            return plain();
        };
        let class = self
            .class_of(object)
            .and_then(|id| self.program.classes().get(id as usize));
        let kind = fields
            .closed()
            .and_then(|kind| engine_types().get(kind as usize))
            .copied();
        let ty = match (kind, class) {
            (Some(kind), _) => kind,
            (None, Some(class)) => &class.name,
            (None, None) if fields.closed().is_some() => "It",
            (None, None) => "This object",
        };
        let own = match fields.get("name") {
            Some(Value::Text(own)) if matches!(ty, "Entity" | "me") => format!("'{own}'"),
            _ => ty.to_owned(),
        };
        // What begins like this is between the engine and its own scripts.
        let names = fields
            .slots()
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| !name.starts_with(['_', '$', '<']));
        Reason::Missing {
            name: name.into(),
            message: Finding::missing_member(&own, ty, name, names).full(),
        }
    }
}
