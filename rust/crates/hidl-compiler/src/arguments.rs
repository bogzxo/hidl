//! What stands in the brackets of a type, as in `map<text, int>`. A type with the wrong number of them says nothing that
//! anybody could check, so whatever is in there would only be wrong once it is used.
use crate::{Diagnostic, Resolution, Site, shapes::spelling};
use hidl_syntax::NodeKind as N;

/// The types that never have any.
pub(crate) const PLAIN: &[&str] = &[
    "int", "float", "f32", "f64", "bool", "text", "dynamic", "duration", "frames", "color", "vec2", "vec3", "vec4", "ivec2", "quat", "mat4",
];

pub(crate) fn mistakes(res: &Resolution<'_>, file: usize) -> Vec<Diagnostic> {
    let f = &res.files[file];
    let nodes = &f.ast.nodes;
    let mut found = vec![];
    for ty in nodes.iter().filter(|node| node.kind == N::Type) {
        let of_kind = |kind| ty.children.iter().map(|&id| &nodes[id]).filter(move |node| node.kind == kind);
        let Some(path) = of_kind(N::Path).next() else { continue };
        let given: Vec<_> = of_kind(N::Type).map(|node| spelling(f, node.span)).collect();
        if given.is_empty() {
            continue;
        }
        let name = spelling(f, path.span);
        // A type of the script comes before one of the language that has the same name.
        let own = res.file_scopes[file].get(&name).and_then(|slot| {
            let binding = res.binding(slot);
            let nodes = &res.files.get(binding.site.file)?.ast.nodes;
            let node = &nodes[binding.node];
            let is_type = matches!(node.kind, N::Shape | N::Class | N::Interface | N::Enum | N::Union | N::Alias);
            is_type.then(|| node.children.iter().filter(|&&id| nodes[id].kind == N::TypeParameter).count())
        });
        let message = match (own, &*name) {
            (Some(count), _) if count == given.len() => continue,
            (Some(0), _) => format!("{name} has no type arguments."),
            (Some(count), _) => format!("{name} requires {}, got {}.", types(count), given.len()),
            (None, "map") if given.len() == 2 && given[0] == "text" => continue,
            (None, "map") => {
                let of = given.last().filter(|_| given.len() < 3).map_or("int", |of| of);
                format!("The keys of a map must be texts: `map<text, {of}>`. Convert other keys with `$\"{{key}}\"`.")
            }
            (None, "list" | "Task" | "Buffer") if given.len() == 1 => continue,
            (None, "list" | "Task" | "Buffer") => format!("{name} requires 1 type argument, for example `{name}<int>`."),
            (None, plain) if PLAIN.contains(&plain) => format!("{name} has no type arguments."),
            _ => continue,
        };
        found.push(Site { file, span: ty.span }.error("T010", message));
    }
    found
}

fn types(count: usize) -> String {
    match count {
        1 => "1 type argument".into(),
        count => format!("{count} type arguments"),
    }
}
