//! Editor knowledge of the standard library, taken from [`hidl_std::catalog`].
//!
//! `json.parse`, `std.json.parse` and `core.json.parse` are one function. The short
//! spellings apply only while nothing the user declared has the same name.

use super::{Hover, Location, Range, knowledge::HostBindingKind, knowledge::HostBindingMeta};
use hidl_compiler::library;
use std::sync::OnceLock;

/// What functions do that the library itself says nothing about.
const TEXTS: &[(&str, &str)] = &[
    ("math.exp", "e to the power of the number."),
    ("math.exp2", "2 to the power of the number."),
    ("math.log", "The natural logarithm."),
    ("math.log2", "The logarithm to the base 2."),
    ("math.log10", "The logarithm to the base 10."),
    ("math.cbrt", "The cube root."),
    ("math.trunc", "The number without what is behind its point."),
    ("math.pow", "The first number to the power of the second."),
    (
        "math.hypot",
        "How long the line from `(0, 0)` to `(x, y)` is.",
    ),
    (
        "random.int",
        "A whole number by chance, from the first up to the second, with both. `random.int(1, 6)` throws a die.",
    ),
    (
        "random.float",
        "A number by chance, from the first up to the second.",
    ),
    (
        "random.pick",
        "One item of the list by chance. An empty list is an error.",
    ),
    (
        "random.shuffle",
        "A new list with the items in an order by chance.",
    ),
    (
        "random.seed",
        "Where chance starts. The same number gives the same row of numbers again.",
    ),
    (
        "random.bits",
        "A number that looks like chance, 64 bits of it. The same `seed` and `index` always give the same one.",
    ),
    (
        "random.unit",
        "A number from 0 up to 1 that looks like chance. The same `seed` and `index` always give the same one.",
    ),
    (
        "value.typeof",
        "The name of the type a value has now, such as `\"int\"` or `\"list\"`.",
    ),
    (
        "format.render",
        "Puts the values into the `{}` of the template, in their order.",
    ),
    (
        "text.int",
        "The whole number written in the text. `try core.text.int(typed) else 0` takes another one if there is none.",
    ),
    (
        "text.float",
        "The number written in the text, with or without a point.",
    ),
    (
        "text.trim",
        "The text without the blanks at its start and end.",
    ),
    ("text.upper", "The text in capital letters."),
    ("text.lower", "The text in small letters."),
    (
        "text.slice",
        "The letters from `start` up to `end`, the first being 0. `end` isn't in it.",
    ),
    (
        "text.starts_with",
        "Whether the text starts with the other one.",
    ),
    (
        "text.ends_with",
        "Whether the text ends with the other one.",
    ),
    ("text.replace", "The text with `new` wherever `old` was."),
    (
        "text.index_of",
        "How many letters are before the other text, or -1 if it is not in there.",
    ),
    (
        "text.to_fixed",
        "The number as a text with so many decimals. `core.text.to_fixed(2.5, 2)` is `\"2.50\"`.",
    ),
    (
        "text.pad_end",
        "The text with `fill` behind it until it has `width` letters, which are blanks if none is given. Makes columns.",
    ),
    (
        "text.pad_start",
        "The text with `fill` in front of it until it has `width` letters. `core.text.pad_start(\"7\", 3, \"0\")` is `\"007\"`.",
    ),
    (
        "text.split",
        "The parts of the text between the separators.",
    ),
    (
        "text.join",
        "One text from the texts of a list, with the separator between them.",
    ),
    (
        "text.repeat",
        "The text so many times in a row. `core.text.repeat(\"-\", 3)` is `\"---\"`.",
    ),
    (
        "list.slice",
        "The items from `start` up to `end`, the first being 0. `end` isn't in it.",
    ),
    ("list.concat", "A new list with the items of both."),
    (
        "list.equal",
        "Whether both lists hold the same items in the same order, also in lists and maps inside of them. `==` only says \
         whether they are one and the same list.",
    ),
    (
        "list.reverse",
        "A new list with the items from the last to the first.",
    ),
    (
        "list.index_of",
        "The place of an item in the list, or -1 if it is not in there.",
    ),
    (
        "list.sort",
        "A new list with the smallest first. It holds numbers alone or texts alone.",
    ),
    ("map.keys", "The keys of the map as a list."),
    ("map.values", "The values of the map as a list."),
    (
        "map.with",
        "A copy of the map in which the key has this value.",
    ),
    (
        "map.without",
        "A copy of the map that doesn't have the key.",
    ),
    (
        "map.equal",
        "Whether both maps have the same keys with the same values, in any order. `==` only says whether they are one and \
         the same map.",
    ),
    (
        "color.from_hex",
        "The color of a number like `0xRRGGBB`, or `0xRRGGBBAA` with its opacity.",
    ),
    (
        "color.oklch",
        "A color from its lightness (0 to 1), its strength (from 0) and its hue as an angle.",
    ),
    (
        "color.to_oklch",
        "The lightness, the strength, the hue in degrees and the opacity of a color.",
    ),
    (
        "color.lighter",
        "The color with this much more lightness, 0 to 1.",
    ),
    (
        "color.darker",
        "The color with this much less lightness, 0 to 1.",
    ),
    (
        "color.gradient",
        "A list of `steps` colors that go evenly from one to the other. At least 2.",
    ),
    (
        "hidl.parse",
        "The value that a text in the way of HIDL stands for.",
    ),
    (
        "hidl.stringify",
        "The value as a text in the way of HIDL, for `hidl.parse`.",
    ),
    (
        "print",
        "Writes to the output, without going to the next line.",
    ),
    ("println", "Writes a line to the output."),
    (
        "read_line",
        "Waits for a line somebody types into the terminal and gives it without its end, or `null` when no more comes. A game has no terminal, so there it is always `null`.",
    ),
    ("log.info", "Writes a line with `[info]` in front."),
    ("log.warn", "Writes a line with `[warn]` in front."),
    ("log.error", "Writes a line with `[error]` in front."),
    (
        "ui.app",
        "A program with this title, its windows and its theme.",
    ),
    (
        "ui.window",
        "A window. Takes `title`, `width`, `height`, `resizable`, `theme` and `root`, what it shows.",
    ),
    ("ui.run", "Shows the window and goes on when it is closed."),
    ("ui.stack", "Holds its `children` below each other."),
    ("ui.row", "Holds its `children` beside each other."),
    ("ui.column", "Holds its `children` below each other."),
    ("ui.panel", "A box with a background around its `children`."),
    (
        "ui.scroll",
        "Holds its `children` below each other and can be scrolled.",
    ),
    (
        "ui.label",
        "Shows a text. Takes the text, or an object with `text`.",
    ),
    (
        "ui.button",
        "Can be pressed. Takes its text, or an object with `label`.",
    ),
    (
        "ui.textbox",
        "A line to type in. Takes its text, or an object with `value`.",
    ),
    (
        "ui.image",
        "Shows an image. Takes its file, or an object with `src`.",
    ),
    (
        "ui.style",
        "Sets fields of a part that is there already, and gives it back.",
    ),
    (
        "ui.theme",
        "The colors of a window, by a name such as `\"dark\"`, or an object with the ones to change.",
    ),
    (
        "ui.state",
        "A value that parts of a window can show and change.",
    ),
    (
        "ui.bind",
        "Connects a part with the field `key` of a state.",
    ),
    (
        "ui.dispatch",
        "Notes an event for a part. Gives how many are waiting.",
    ),
    (
        "ui.layout_tree",
        "Where each part is and how big, as an object.",
    ),
    (
        "ui.checkbox",
        "A box to tick. Takes whether it is ticked, or an object.",
    ),
    (
        "ui.slider",
        "A value to drag. Takes the value, or an object.",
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
            (made.name.to_owned(), Some(format!("{}\n\nIt has {} and `{}`.", made.doc, rest.join(", "), last.name)))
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
        let mut functions = format!("\n## {}\n\n| Call | Gives | What it does |\n| --- | --- | --- |\n", written.name());
        let mut types = String::new();
        let needs = if written.name() == "ws" { " Needs net." } else { " Needs a window." };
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
                types += &format!("\n### {name}\n\n{doc}\n\n| Part | Type | What it is |\n| --- | --- | --- |\n");
            } else if words.contains(&"enum") {
                types += &format!("\n### {name}\n\n{doc}\n\n| Choice | What it says |\n| --- | --- |\n");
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
             Written by a test from the table the editor shows its help from. Change it in\n\
             `hidl-services/src/analysis/std_library.rs` and run\n\
             `HIDL_WRITE_LISTS=1 cargo test -p hidl-services the_specification_lists`.\n\n\
             A module that has a short name can be written without `core.`, unless a script\n\
             declares that name itself. `needs` is what a project or a host has to allow.\n",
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
                    "\n## {title}\n\n| Call | Gives | What it does |\n| --- | --- | --- |\n"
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
                doc += &format!(" Needs {}.", needs.collect::<Vec<_>>().join(", "));
            }
            page += &format!("| `{core}{name}({params})` | {} | {doc} |\n", entry.result);
        }
        let written = hidl_compiler::packages::written::ALL.map(page_of);
        page.extend(written.iter().map(|[functions, _]| functions.as_str()));
        page += "\n## Types of the library\n\nWhat a function above gives under one of these names has these parts. A script can \
                 write the name as a type, as in `func shown(answer: HttpResponse): text`. A type of its own with \
                 the same name comes first.\n";
        for made in &library::MADE {
            page += &format!("\n### {}\n\n{}\n\n| Part | Type | What it is |\n| --- | --- | --- |\n", made.name, made.doc);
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
        page += "\n## Numbers, vectors and rotations\n\nThese need no module either. What these give for a `number` has the type that \
                 adding the numbers would give, so a `float` stays one and an `f32` too. Whole numbers stay whole in \
                 `abs`, `min`, `max` and `clamp`, and the others make a `float` of them. A unit is kept, as in \
                 `max(10deg, turn)`.\n\n\
                 | Call | Gives | What it does |\n| --- | --- | --- |\n";
        for [name, params, gives, doc] in crate::analysis::receiver::globals() {
            // An example has no room in a cell.
            let doc = doc.split("\n\n").next().unwrap_or_default();
            page += &format!("| `{name}{params}` | {gives} | {doc} |\n");
        }
        page += "\n## Lists, maps, texts and tasks\n\nWhat a value of the language itself has behind its point, as in \
                 `scores.push(3)`. `T` is the type of the items. What else there is for them are the functions of `text`, `list` and `map` above, \
                 as in `core.text.upper(name)`.\n";
        for (kind, members) in crate::analysis::receiver::of_values() {
            page += &format!("\n### `{kind}`\n\n| | Gives | What it does |\n| --- | --- | --- |\n");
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
