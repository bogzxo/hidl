//! Editor knowledge of the standard library, taken from [`hidl_std::catalog`].
//!
//! `json.parse`, `std.json.parse` and `core.json.parse` are one function. The short
//! spellings apply only while nothing the user declared has the same name.

use super::{Hover, Location, Range, knowledge::HostBindingKind, knowledge::HostBindingMeta};
use hidl_compiler::library;
use std::sync::OnceLock;

/// What functions do that the library itself says nothing about.
const TEXTS: &[(&str, &str)] = &[
    ("math.exp", "e raised to the power of the number."),
    ("math.exp2", "2 raised to the power of the number."),
    ("math.log", "The natural logarithm."),
    ("math.log2", "The logarithm to the base 2."),
    ("math.log10", "The logarithm to the base 10."),
    ("math.cbrt", "The cube root."),
    ("math.trunc", "The number without its decimals."),
    ("math.pow", "The first number raised to the power of the second."),
    (
        "math.hypot",
        "The length of the vector `(x, y)`.",
    ),
    (
        "random.int",
        "A random integer between two numbers, both included. `random.int(1, 6)` rolls a die.",
    ),
    (
        "random.float",
        "A random number between two numbers.",
    ),
    (
        "random.pick",
        "A random item of the list. Fails if the list is empty.",
    ),
    (
        "random.shuffle",
        "Returns a new list with the items in random order.",
    ),
    (
        "random.seed",
        "Sets the random seed. The same seed gives the same sequence.",
    ),
    (
        "random.bits",
        "A 64-bit pseudorandom number. The same `seed` and `index` always give the same number.",
    ),
    (
        "random.unit",
        "A pseudorandom number from 0 (inclusive) to 1 (exclusive). The same `seed` and `index` always give the same number.",
    ),
    (
        "value.typeof",
        "The name of the value's type at runtime, for example `\"int\"` or `\"list\"`.",
    ),
    (
        "format.render",
        "Inserts the values into the `{}` placeholders of the template, in order.",
    ),
    (
        "text.int",
        "Parses an integer. Use `try core.text.int(typed) else 0` for a fallback value.",
    ),
    (
        "text.float",
        "Parses a number, with or without decimals.",
    ),
    (
        "text.trim",
        "Removes whitespace at the start and end.",
    ),
    ("text.upper", "Converts the text to uppercase."),
    ("text.lower", "Converts the text to lowercase."),
    (
        "text.slice",
        "The characters from `start` (inclusive, starting at 0) to `end` (exclusive).",
    ),
    (
        "text.starts_with",
        "Whether the text starts with the other text.",
    ),
    (
        "text.ends_with",
        "Whether the text ends with the other text.",
    ),
    ("text.replace", "Replaces every `old` with `new`."),
    (
        "text.index_of",
        "The index of the other text, or -1 if it isn't found.",
    ),
    (
        "text.to_fixed",
        "Formats a number with a fixed number of decimals. `core.text.to_fixed(2.5, 2)` is `\"2.50\"`.",
    ),
    (
        "text.pad_end",
        "Adds `fill` at the end until the text has `width` characters. The default is a space.",
    ),
    (
        "text.pad_start",
        "Adds `fill` at the start until the text has `width` characters. `core.text.pad_start(\"7\", 3, \"0\")` is `\"007\"`.",
    ),
    (
        "text.split",
        "Splits the text at each separator.",
    ),
    (
        "text.join",
        "Joins the texts of a list with a separator.",
    ),
    (
        "text.repeat",
        "Repeats the text. `core.text.repeat(\"-\", 3)` is `\"---\"`.",
    ),
    (
        "list.slice",
        "The items from `start` (inclusive, starting at 0) to `end` (exclusive).",
    ),
    ("list.concat", "Returns a new list with the items of both lists."),
    (
        "list.equal",
        "Whether both lists have the same items in the same order, including nested lists and maps. `==` compares lists by identity.",
    ),
    (
        "list.reverse",
        "Returns a new list with the items in reverse order.",
    ),
    (
        "list.index_of",
        "The index of an item, or -1 if it isn't found.",
    ),
    (
        "list.sort",
        "Returns a new list in ascending order. The list must contain only numbers or only text.",
    ),
    ("map.keys", "The keys of the map as a list."),
    ("map.values", "The values of the map as a list."),
    (
        "map.with",
        "Returns a copy of the map with this value for the key.",
    ),
    (
        "map.without",
        "Returns a copy of the map without the key.",
    ),
    (
        "map.equal",
        "Whether both maps have the same keys and values, in any order. `==` compares maps by identity.",
    ),
    (
        "color.from_hex",
        "Creates a color from a number, `0xRRGGBB` or `0xRRGGBBAA` with opacity.",
    ),
    (
        "color.oklch",
        "Creates a color from lightness (0 to 1), chroma (from 0) and hue (an angle).",
    ),
    (
        "color.to_oklch",
        "The lightness, chroma, hue in degrees and opacity of a color.",
    ),
    (
        "color.lighter",
        "Increases the lightness by an amount from 0 to 1.",
    ),
    (
        "color.darker",
        "Decreases the lightness by an amount from 0 to 1.",
    ),
    (
        "color.gradient",
        "Returns a list of `steps` colors evenly spaced between two colors. The minimum is 2.",
    ),
    (
        "hidl.parse",
        "Parses HIDL data from text.",
    ),
    (
        "hidl.stringify",
        "Converts the value to HIDL data text for `hidl.parse`.",
    ),
    (
        "print",
        "Writes to the output without a line break.",
    ),
    ("println", "Writes a line to the output."),
    (
        "read_line",
        "Waits for a line of input in the terminal and returns it without the line break, or `null` at the end of the input. Always `null` in a game.",
    ),
    ("log.info", "Writes a line with the prefix `[info]`."),
    ("log.warn", "Writes a line with the prefix `[warn]`."),
    ("log.error", "Writes a line with the prefix `[error]`."),
    (
        "ui.app",
        "An app with a title, windows and a theme.",
    ),
    (
        "ui.window",
        "A window. Fields: `title`, `width`, `height`, `resizable`, `theme` and `root` (its content).",
    ),
    ("ui.run", "Shows the window and returns when it is closed."),
    ("ui.stack", "Arranges its `children` vertically."),
    ("ui.row", "Arranges its `children` horizontally."),
    ("ui.column", "Arranges its `children` vertically."),
    ("ui.panel", "A container with a background for its `children`."),
    (
        "ui.scroll",
        "A scrollable container that arranges its `children` vertically.",
    ),
    (
        "ui.label",
        "Shows text. Takes the text or an object with `text`.",
    ),
    (
        "ui.button",
        "A button. Takes its text or an object with `label`.",
    ),
    (
        "ui.textbox",
        "A text field. Takes its text or an object with `value`.",
    ),
    (
        "ui.image",
        "Shows an image. Takes its file or an object with `src`.",
    ),
    (
        "ui.style",
        "Updates fields of an existing component and returns it.",
    ),
    (
        "ui.theme",
        "The colors of a window: the name of a theme, for example `\"dark\"`, or an object with the colors to change.",
    ),
    (
        "ui.state",
        "A value that components of a window can show and change.",
    ),
    (
        "ui.bind",
        "Binds a component to the field `key` of a state.",
    ),
    (
        "ui.dispatch",
        "Queues an event for a component. Returns the number of pending events.",
    ),
    (
        "ui.layout_tree",
        "The position and size of each component, as an object.",
    ),
    (
        "ui.checkbox",
        "A checkbox. Takes whether it is checked or an object.",
    ),
    (
        "ui.slider",
        "A slider. Takes the value or an object.",
    ),
];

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
                doc: Some(entry.doc)
                    .filter(|doc| !doc.is_empty())
                    .or_else(|| {
                        let name = entry.name.strip_prefix("core.")?;
                        TEXTS.iter().find(|text| text.0 == name).map(|text| text.1)
                    })
                    .map(Into::into),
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
        "print" | "println" | "read_line" => rest.is_empty().then(|| format!("core.{head}")),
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

/// Hover text for a function, a module or a type of the library written as `written`.
pub(super) fn hover(written: &str, path: &str, range: Range) -> Option<Hover> {
    let (declaration, documentation) = match library::made(written) {
        Some(made) => {
            let (last, rest) = made.parts.split_last()?;
            let rest: Vec<_> = rest.iter().map(|part| format!("`{}`", part.name)).collect();
            (made.name.to_owned(), Some(format!("{}\n\nMembers: {} and `{}`.", made.doc, rest.join(", "), last.name)))
        }
        None => described(&canonical(written)?)?,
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

/// How a function or a module is declared, and what it does.
fn described(name: &str) -> Option<(String, Option<String>)> {
    Some(match bindings().iter().find(|b| b.name == name) {
        Some(function) => {
            let params = function
                .params
                .iter()
                .map(|(name, ty)| format!("{name}: {ty}"))
                .collect::<Vec<_>>()
                .join(", ");
            (
                format!("func {}({params}): {}", function.name, function.result),
                function.doc.clone(),
            )
        }
        None => {
            let size = module_size(name);
            if size == 0 {
                return None;
            }
            (
                format!("module {name}"),
                Some(format!("Standard library module with {size} functions.")),
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_function_says_what_it_does() {
        let silent = bindings().iter().filter(|binding| binding.doc.is_none());
        let silent: Vec<_> = silent.map(|binding| binding.name.as_str()).collect();
        assert!(silent.is_empty(), "{silent:?}");
        for (name, _) in TEXTS {
            let name = format!("core.{name}");
            assert!(
                bindings().iter().any(|binding| binding.name == name),
                "{name} is gone"
            );
        }
    }

    /// What a part of the library says of itself that is written in HIDL, the functions in a table like those of the others
    /// and the types behind each other.
    fn page_of(written: &hidl_compiler::packages::written::Written) -> [String; 2] {
        let mut functions = format!("\n## {}\n\n| Call | Returns | Description |\n| --- | --- | --- |\n", written.name());
        let mut types = String::new();
        let needs = if written.name() == "ws" { " Requires net." } else { " Requires a window." };
        let mut doc = String::new();
        for line in written.library.script.source.lines() {
            let bare = line.trim_start();
            if let Some(more) = bare.strip_prefix("/// ") {
                doc += if doc.is_empty() { "" } else { " " };
                doc += more;
                continue;
            }
            if doc.is_empty() {
                continue;
            }
            let doc = std::mem::take(&mut doc);
            let end = bare.find([',', '(', ':', '{']).unwrap_or(bare.len());
            let words: Vec<_> = bare[..end].split_whitespace().collect();
            let name = words.last().and_then(|name| name.split('<').next()).expect("something with a name");
            if words.contains(&"class") {
                types += &format!("\n### {name}\n\n{doc}\n\n| Member | Type | Description |\n| --- | --- | --- |\n");
            } else if words.contains(&"enum") {
                types += &format!("\n### {name}\n\n{doc}\n\n| Value | Description |\n| --- | --- |\n");
            } else if words.contains(&"func") {
                let rest = &bare[end..];
                let (params, gives) = rest.split_once("): ").unwrap_or_else(|| (rest.split_once(") ").expect("a list").0, "unit"));
                let gives = gives.split_once(" =>").or(gives.split_once(" {")).map_or(gives, |(ty, _)| ty);
                let (page, of, needs) = match line == bare {
                    true => (&mut functions, format!("{}.", written.name()), needs),
                    false => (&mut types, String::new(), ""),
                };
                let waits = if words.contains(&"async") { "await " } else { "" };
                *page += &format!("| `{waits}{of}{name}{params})` | {gives} | {doc}{needs} |\n");
            } else if let Some((_, ty)) = bare.split_once(": ") {
                types += &format!("| `{name}` | {} | {doc} |\n", ty.split_once(" =>").expect("a value that is worked out").0);
            } else {
                types += &format!("| `{name}` | {doc} |\n");
            }
        }
        [functions, types]
    }

    /// The list of functions in the specification comes from the same table as
    /// the help. `HIDL_WRITE_LISTS=1` writes it anew.
    #[test]
    fn the_specification_lists_every_function() {
        let place = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../docs/spec/v1/library.md"
        );
        let mut page = String::from(
            "# The standard library\n\n\
             Generated from the descriptions that the editor shows. Edit them in\n\
             `hidl-services/src/analysis/std_library.rs` and run\n\
             `HIDL_WRITE_LISTS=1 cargo test -p hidl-services the_specification_lists`.\n\n\
             Modules with a short name can be used without `core.`, unless the script declares\n\
             the same name. \"Requires\" lists the permissions that the project or host must grant.\n",
        );
        let mut module = None;
        for entry in hidl_std::catalog() {
            let name = entry.name.strip_prefix("core.").unwrap_or(entry.name);
            let (of, _) = name.rsplit_once('.').unwrap_or(("", name));
            if module != Some(of) {
                module = Some(of);
                let title = if of.is_empty() {
                    "Without a module"
                } else {
                    of
                };
                page += &format!(
                    "\n## {title}\n\n| Call | Returns | Description |\n| --- | --- | --- |\n"
                );
            }
            let short = of.is_empty() || hidl_compiler::STD_MODULES.contains(&of);
            let core = if short { "" } else { "core." };
            let params = entry
                .params
                .iter()
                .map(|(name, ty)| format!("{name}: {ty}"));
            let params = params.collect::<Vec<_>>().join(", ");
            let binding = bindings().iter().find(|binding| binding.name == entry.name);
            let doc = binding
                .and_then(|binding| binding.doc.clone())
                .unwrap_or_default();
            let mut doc = doc.replace('\n', " ").replace('|', "\\|");
            if !entry.requires.is_empty() {
                let needs = entry
                    .requires
                    .iter()
                    .map(|need| format!("{need:?}").to_lowercase());
                doc += &format!(" Requires {}.", needs.collect::<Vec<_>>().join(", "));
            }
            page += &format!("| `{core}{name}({params})` | {} | {doc} |\n", entry.result);
        }
        let written = hidl_compiler::packages::written::ALL.map(page_of);
        page.extend(written.iter().map(|[functions, _]| functions.as_str()));
        page += "\n## Types of the library\n\nReturn types of the functions above. A script can use the names as types, for example \
                 `func shown(answer: HttpResponse): text`. A type of the script with the same name takes precedence.\n";
        for made in &library::MADE {
            page += &format!("\n### {}\n\n{}\n\n| Member | Type | Description |\n| --- | --- | --- |\n", made.name, made.doc);
            for part in made.parts {
                let Some(path) = part.calls() else {
                    page += &format!("| `{}` | {} | {} |\n", part.name, part.ty().unwrap_or_default(), part.doc);
                    continue;
                };
                let function = bindings().iter().find(|binding| binding.name.strip_prefix("core.") == Some(path));
                let function = function.expect("a test of hidl-std looks for each");
                let given = function.params[1..].iter().map(|(name, ty)| format!("{name}: {ty}"));
                let given = given.collect::<Vec<_>>().join(", ");
                page += &format!("| `{}({given})` | {} | Calls `{path}`. |\n", part.name, function.result);
            }
        }
        page.extend(written.iter().map(|[_, types]| types.as_str()));
        page += "\n## Numbers, vectors and rotations\n\nAvailable without a module. For `number` arguments, the result has the type of their sum: \
                 `float` stays `float` and `f32` stays `f32`. `abs`, `min`, `max` and `clamp` keep integers, all others convert \
                 them to `float`. Units are kept, for example `max(10deg, turn)`.\n\n\
                 | Call | Returns | Description |\n| --- | --- | --- |\n";
        for [name, params, gives, doc] in crate::analysis::receiver::globals() {
            // An example has no room in a cell.
            let doc = doc.split("\n\n").next().unwrap_or_default();
            page += &format!("| `{name}{params}` | {gives} | {doc} |\n");
        }
        page += "\n## Lists, maps, texts and tasks\n\nMembers of built-in types, for example `scores.push(3)`. `T` is the type of the items. \
                 More functions are in `text`, `list` and `map` above, for example `core.text.upper(name)`.\n";
        for (kind, members) in crate::analysis::receiver::of_values() {
            page += &format!("\n### `{kind}`\n\n| | Returns | Description |\n| --- | --- | --- |\n");
            for [name, gives, doc] in members {
                let doc = doc.split("\n\n").next().unwrap_or_default().replace('\n', " ").replace('|', "\\|");
                let gives = if gives == "void" { "" } else { &gives };
                page += &format!("| `{name}` | {gives} | {doc} |\n");
            }
        }
        if std::env::var_os("HIDL_WRITE_LISTS").is_some() {
            std::fs::write(place, &page).expect("the list");
        }
        let written = std::fs::read_to_string(place)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(written == page, "library.md is out of date, see its head");
    }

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
