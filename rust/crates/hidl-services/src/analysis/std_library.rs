//! Editor knowledge of the standard library, taken from [`hidl_std::catalog`].
//!
//! `json.parse`, `std.json.parse` and `core.json.parse` are one function. The short
//! spellings apply only while nothing the user declared has the same name.

use super::{Hover, Location, Range, knowledge::HostBindingKind, knowledge::HostBindingMeta};
use std::sync::OnceLock;

/// Every function of the library as editor metadata, built once.
pub(super) fn bindings() -> &'static [HostBindingMeta] {
    static BINDINGS: OnceLock<Vec<HostBindingMeta>> = OnceLock::new();
    BINDINGS.get_or_init(|| {
        hidl_std::catalog()
            .into_iter()
            .map(|entry| HostBindingMeta {
                name: entry.name.into(),
                kind: HostBindingKind::Engine,
                params: entry
                    .params
                    .iter()
                    .map(|&(name, ty)| (name.into(), ty.into()))
                    .collect(),
                result: entry.result.into(),
                doc: (!entry.doc.is_empty()).then(|| entry.doc.into()),
                owner: entry.name.rsplit_once('.').map(|(owner, _)| owner.into()),
            })
            .collect()
    })
}

/// The first segment of a dotted path: the name a declaration could shadow.
pub(super) fn head(path: &str) -> &str {
    path.split_once('.').map_or(path, |(head, _)| head)
}

/// The `core.` spelling of a path into the library, or `None` when it is not one.
pub(super) fn canonical(path: &str) -> Option<String> {
    let head = head(path);
    let rest = &path[head.len()..];
    match head {
        "core" => Some(path.to_owned()),
        "std" => Some(format!("core{rest}")),
        "print" | "println" => rest.is_empty().then(|| format!("core.{head}")),
        _ if hidl_compiler::STD_MODULES.contains(&head) => Some(format!("core.{path}")),
        _ => None,
    }
}

fn is_path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.'
}

/// The dotted path that ends just before the `.` preceding `member_start`.
pub(super) fn path_before(text: &str, member_start: usize) -> &str {
    let before = text[..member_start].trim_end();
    let before = before.strip_suffix('.').unwrap_or(before);
    let before = before.strip_suffix('?').unwrap_or(before).trim_end();
    let start = before
        .bytes()
        .rposition(|b| !is_path_byte(b))
        .map_or(0, |index| index + 1);
    &before[start..]
}

/// The dotted path under `byte`, up to the end of the word there, and where it starts.
pub(super) fn path_at(text: &str, byte: usize) -> (&str, usize) {
    let bytes = text.as_bytes();
    let byte = byte.min(bytes.len());
    let start = bytes[..byte]
        .iter()
        .rposition(|&b| !is_path_byte(b))
        .map_or(0, |index| index + 1);
    let end = bytes[byte..]
        .iter()
        .position(|&b| !is_path_byte(b) || b == b'.')
        .map_or(bytes.len(), |index| byte + index);
    (&text[start..end], start)
}

fn module_size(module: &str) -> usize {
    let prefix = format!("{module}.");
    bindings()
        .iter()
        .filter(|b| b.name.starts_with(&prefix))
        .count()
}

/// Hover text for a library function or module written as `written`.
pub(super) fn hover(written: &str, path: &str, range: Range) -> Option<Hover> {
    let name = canonical(written)?;
    let (declaration, documentation) = match bindings().iter().find(|b| b.name == name) {
        Some(function) => {
            let params = function
                .params
                .iter()
                .map(|(name, ty)| format!("{name}: {ty}"))
                .collect::<Vec<_>>()
                .join(", ");
            (
                format!("{}({params}): {}", function.name, function.result),
                function.doc.clone(),
            )
        }
        None => {
            let size = module_size(&name);
            if size == 0 {
                return None;
            }
            (
                format!("module {name}"),
                Some(format!("Standard library module with {size} functions.")),
            )
        }
    };
    Some(Hover {
        name: written.to_owned(),
        declaration,
        documentation,
        definition: Location {
            path: path.to_owned(),
            range,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_a_library_path_are_one() {
        for (written, full) in [
            ("json", "core.json"),
            ("std", "core"),
            ("std.fs.read_text", "core.fs.read_text"),
            ("core.fs", "core.fs"),
            ("print", "core.print"),
        ] {
            assert_eq!(canonical(written).as_deref(), Some(full), "{written}");
        }
        assert_eq!(canonical("player.json"), None);
        assert_eq!(path_before("let a = std.json.", 17), "std.json");
        assert_eq!(path_at("x(json.parse)", 9), ("json.parse", 2));
        assert_eq!(path_at("x(json.parse)", 3), ("json", 2));
    }
}
