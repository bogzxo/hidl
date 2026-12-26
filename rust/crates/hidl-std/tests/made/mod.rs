//! Whether a value of the library has what the compiler says of its type.
use hidl_compiler::library;
use hidl_runtime::{Heap, Value as V};

/// Looks at `value`, which the library gave where it says that it gives a `name`.
#[track_caller]
pub fn has_its_parts(heap: &Heap, name: &str, value: &V) {
    let made = library::made(name).unwrap_or_else(|| panic!("{name} is no type of the library"));
    let V::Object(object) = value else { panic!("{name} is {value:?}") };
    let fields = heap.object(*object).unwrap();
    // By these two the library knows its own handles again.
    let is_handle = fields.shape().is_some_and(|shape| shape.starts_with("#std."));
    let found = fields.iter().map(|(name, _)| name.as_str());
    let mut found: Vec<_> = found.filter(|name| !is_handle || !["kind", "id"].contains(name)).collect();
    let mut known: Vec<_> = made.parts.iter().map(|part| part.name).collect();
    found.sort_unstable();
    known.sort_unstable();
    assert_eq!(found, known, "{name}");
    for part in made.parts {
        let value = fields.get(part.name).unwrap();
        let ty = part.ty().unwrap_or("a function");
        assert!(is(ty, value), "{name}.{} is {value:?} and no {ty}", part.name);
    }
}

fn is(ty: &str, value: &V) -> bool {
    match (ty.strip_suffix('?'), value) {
        (Some(_), V::Null) => true,
        (Some(some), value) => is(some, value),
        (None, value) => matches!(
            (ty, value),
            ("int", V::Int(_))
                | ("bool", V::Bool(_))
                | ("text", V::Text(_))
                | ("Buffer<u8>", V::Buffer(_))
                | ("list<text?>", V::List(_))
                | ("map<text, text>" | "map<text, text?>", V::Map(_))
                | ("a function", V::Closure(_))
        ),
    }
}
