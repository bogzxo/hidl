//! What can be written in a layout: its parts, their properties and the values of those. What there is stands in the
//! table of [`hidl_syntax::layouts`], which the engine reads as well.
use super::documents::{Offer, Offers, Spot, row};
use super::*;
use crate::analysis::receiver;
use hidl_syntax::layouts::{self, Part, Property, parts};

/// The first letter big and a point at the end, as the other help is.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters
        .next()
        .map(|letter| letter.to_uppercase().collect::<String>())
        .unwrap_or_default();
    let dot = if text.is_empty() || text.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{first}{}{dot}", letters.as_str())
}

/// What a word does as the value of a property, where its name leaves something open. `top_left` says it all.
const WORDS: &[(&str, &[(&str, &str)])] = &[
    (
        "fill",
        &[
            (
                "none",
                "Uses its own size or fits its content.",
            ),
            (
                "horizontal",
                "Fills the width of its parent. The height is unchanged.",
            ),
            (
                "vertical",
                "Fills the height of its parent. The width is unchanged.",
            ),
            ("both", "Fills the width and height of its parent."),
        ],
    ),
    (
        "direction",
        &[
            ("vertical", "Top to bottom."),
            ("horizontal", "Left to right."),
        ],
    ),
    (
        "intro",
        &[
            ("none", "No animation."),
            ("pop", "Scales up from zero with a slight overshoot."),
            ("fade", "Fades in."),
            (
                "slide",
                "Slides in from `intro_offset` and fades in.",
            ),
        ],
    ),
    (
        "intro_easing",
        &[
            ("linear", "Constant speed."),
            ("out_quad", "Starts fast and slows down."),
            ("out_cubic", "Starts very fast and slows down gradually."),
            (
                "in_out_cubic",
                "Starts slowly, speeds up and slows down.",
            ),
            (
                "out_back",
                "Overshoots slightly, then returns.",
            ),
            (
                "out_elastic",
                "Overshoots and swings back several times, like a spring.",
            ),
            (
                "out_bounce",
                "Bounces at the end.",
            ),
        ],
    ),
    (
        "hover",
        &[
            ("none", "No effect."),
            (
                "grow",
                "Scales up slightly. `hover_amount` is a fraction of its size, 0.025 by default.",
            ),
            (
                "shrink",
                "Scales down slightly. `hover_amount` is a fraction of its size, 0.025 by default.",
            ),
            (
                "lift",
                "Moves up. `hover_amount` is the distance, 1.5 by default.",
            ),
            (
                "nudge",
                "Moves to the right, like a menu item. `hover_amount` is the distance, 2 by default.",
            ),
            (
                "pulse",
                "Pulses while the pointer is over it.",
            ),
            (
                "glow",
                "Highlights it with the hover color of the skin.",
            ),
        ],
    ),
    (
        "slide",
        &[
            ("none", "Appears and disappears without an animation."),
            (
                "left",
                "Slides out to the left.",
            ),
            ("right", "Slides out to the right."),
            ("up", "Slides out at the top."),
            (
                "down",
                "Slides out at the bottom.",
            ),
        ],
    ),
    (
        "indicator",
        &[
            ("none", "No line."),
            ("left", "A line on the left edge when selected."),
            ("right", "A line on the right edge when selected."),
            ("top", "A line on the top edge when selected."),
            ("bottom", "A line on the bottom edge when selected."),
            (
                "horizontal",
                "Lines on the left and right edges when selected.",
            ),
            (
                "vertical",
                "Lines on the top and bottom edges when selected.",
            ),
            ("all", "Lines on all four edges when selected."),
        ],
    ),
    (
        "tone",
        &[
            ("neutral", "Neutral, in the default colors."),
            ("accent", "The accent color of the skin, for primary actions."),
            ("success", "Success."),
            ("warning", "Warning."),
            (
                "danger",
                "Errors and destructive actions.",
            ),
            ("info", "Information."),
        ],
    ),
    (
        "ink_role",
        &[
            ("default", "The default text color."),
            (
                "muted",
                "A muted text color for secondary text.",
            ),
            ("accent", "The accent color of the skin."),
            ("success", "The color for success."),
            ("warning", "The color for warnings."),
            ("danger", "The color for errors."),
            ("info", "The color for information."),
            (
                "on_accent",
                "The text color on the accent color.",
            ),
        ],
    ),
    (
        "chrome",
        &[
            (
                "auto",
                "Cards with round corners, or flat in a skin with square corners. Embedded if the parent surface requires it.",
            ),
            ("none", "No headers or tabs, only the content of the panes."),
            ("flat", "Square panes next to each other, each with a border."),
            (
                "embedded",
                "No background. The surface behind shows between the panes.",
            ),
            (
                "carded",
                "Each group of panes is a card with round corners and a gap around it.",
            ),
        ],
    ),
    (
        "surface_role",
        &[
            ("none", "No role."),
            (
                "canvas",
                "The background of the window, without a border.",
            ),
            ("panel", "The background of a panel, with a border."),
            ("raised", "One level above the panel it is on."),
            ("card", "A card with large round corners on a panel."),
            (
                "overlay",
                "A floating surface above everything else, opaque with a strong border.",
            ),
            ("field", "The background of a text field."),
            ("control", "The background of a button."),
            ("control_hover", "A button under the pointer."),
            ("control_pressed", "A pressed button."),
            (
                "control_disabled",
                "A disabled button, half transparent.",
            ),
            ("accent_tint", "A light tint of the accent color."),
            (
                "success_tint",
                "A light tint of the success color.",
            ),
            (
                "warning_tint",
                "A light tint of the warning color.",
            ),
            (
                "danger_tint",
                "A light tint of the error color.",
            ),
            (
                "info_tint",
                "A light tint of the information color.",
            ),
            (
                "selection",
                "The background of a selected item, with a border in the accent color.",
            ),
            (
                "embedded",
                "No background, for a section of a surface that has one.",
            ),
            ("pane_header", "The header of a pane."),
            ("splitter", "The divider between two panes."),
            ("tab", "The background of a tab."),
            (
                "menu",
                "The background of a menu, opaque with a strong border.",
            ),
            (
                "tooltip",
                "The background of a tooltip, opaque with a thin border.",
            ),
            ("scroll_thumb", "The thumb of a scroll bar."),
            (
                "scroll_track",
                "The track of a scroll bar, invisible.",
            ),
            ("status", "The status bar of a window."),
        ],
    ),
    (
        "resize",
        &[
            ("left", "The left edge can be dragged."),
            ("right", "The right edge can be dragged."),
            ("top", "The top edge can be dragged."),
            ("bottom", "The bottom edge can be dragged."),
            ("horizontal", "The left and right edges can be dragged."),
            ("vertical", "The top and bottom edges can be dragged."),
            (
                "all",
                "All four edges and corners can be dragged.",
            ),
        ],
    ),
];

/// The text for `word`, or that of its property.
fn word_help(property: &Property, word: &str) -> String {
    let name = match property.name {
        "chrome_style" => "chrome",
        "resizable" => "resize",
        name => name,
    };
    let own = WORDS.iter().find(|(of, _)| *of == name);
    let own = own.and_then(|(_, words)| words.iter().find(|(known, _)| *known == word));
    own.map_or_else(|| sentence(property.doc), |(_, text)| (*text).to_owned())
}

/// What an expression can begin with.
fn sources() -> Vec<Offer> {
    let mut rows = vec![row(
        "scene",
        CompletionKind::Module,
        "",
        "The entities of the scene, by name.",
    )];
    for name in layouts::FUNCTIONS {
        rows.push(match *name {
            "world.query" => {
                let doc = "The entities with a tag. `.length` is their number.";
                row(*name, CompletionKind::Function, "", doc).snippet("world.query(${1:tag})")
            }
            name => {
                let known = receiver::globals().find(|known| known[0] == name);
                let doc = match (known, name) {
                    (Some([_, _, _, doc]), _) => doc,
                    (None, "sign") => {
                        "-1, 0 or 1, depending on the sign of the number."
                    }
                    (None, "trunc") => "The number without its decimals.",
                    _ => "",
                };
                row(name, CompletionKind::Function, "", doc).snippet(format!("{name}($0)"))
            }
        });
    }
    rows
}

/// The names in front of the caret with a dot behind each of them, `note.title.`. Nothing if something else stands there.
fn chain<'a>(words: &[&'a str]) -> Option<Vec<&'a str>> {
    let mut names = vec![];
    let mut rest = words;
    while let [before @ .., name, "." | "?."] = rest {
        names.push(*name);
        rest = before;
    }
    let is_name = |name: &&str| name.starts_with(|c: char| c.is_alphabetic() || c == '_');
    names.reverse();
    names.iter().all(is_name).then_some(names)
}

/// The words in front of a block. A header ends at the last comma, and `for i, note in notes` has one that belongs to it.
fn whole_header<'a>(spot: &Spot<'a>, header: std::ops::Range<usize>) -> Vec<&'a str> {
    let before = spot.words(0..header.start);
    let begins = before.iter().rposition(|word| matches!(*word, "for" | "{" | "}" | ";" | ":"));
    let start = begins.filter(|&at| before[at] == "for").unwrap_or(header.start);
    spot.words(start..header.end)
}

/// The names of a loop and what it goes through, of `for i, note in notes`.
fn looped<'a>(header: &[&'a str]) -> Option<(Vec<&'a str>, Vec<&'a str>)> {
    let start = header.iter().rposition(|word| *word == "for")? + 1;
    let words: Vec<_> = header[start..].iter().copied().filter(|word| !matches!(*word, "(" | ")" | ",")).collect();
    let at = words.iter().position(|word| *word == "in")?;
    let mut list = words[at + 1..].to_vec();
    list.push(".");
    Some((words[..at].to_vec(), chain(&list).unwrap_or_default()))
}

fn values(property: &Property) -> Vec<Offer> {
    if !property.words.is_empty() {
        let help = |word: &'static str| {
            row(
                word,
                CompletionKind::EnumMember,
                "",
                &word_help(property, word),
            )
        };
        return property.words.iter().map(|&word| help(word)).collect();
    }
    let shape = |label: &str, detail: &str, text: &str| {
        row(label, CompletionKind::Snippet, detail, "").snippet(text)
    };
    let mut rows = match property.ty {
        "bool" => ["true", "false"]
            .iter()
            .map(|&word| row(word, CompletionKind::Constant, "", &sentence(property.doc)))
            .collect(),
        "vec2" => vec![shape("(0, 0)", "x and y", "(${1:0}, ${2:0})")],
        "insets" => vec![
            shape("8", "all four sides", "${1:8}"),
            shape("(8, 4)", "horizontal, top and bottom", "(${1:8}, ${2:4})"),
            shape(
                "(8, 4, 8, 4)",
                "left, top, right, bottom",
                "(${1:8}, ${2:4}, ${3:8}, ${4:4})",
            ),
        ],
        "color" => vec![
            shape("0xffffff", "red, green and blue", "0x${1:ffffff}"),
            shape("0xffffff80", "and opacity", "0x${1:ffffff80}"),
        ],
        "text" => vec![
            shape("\"\"", "text", "\"$0\""),
            shape("$\"{ }\"", "text with inserted values", "\\$\"{$0}\""),
        ],
        _ => Vec::new(),
    };
    if matches!(property.ty, "bool" | "number" | "text") {
        rows.extend(sources());
    }
    rows
}

fn part_rows() -> impl Iterator<Item = Offer> {
    parts().map(|part| {
        let text = match (part.name, part.primary()) {
            ("include", _) => "include ${1:name} { file: \"$0\" }".to_owned(),
            (name, Some(primary)) if primary.ty == "text" => {
                format!("{name} ${{1:name}} {{ {}: \"$0\" }}", primary.name)
            }
            (name, _) => format!("{name} ${{1:name}} {{\n    $0\n}}"),
        };
        let detail = if part.holds { "contains children" } else { "" };
        row(part.name, CompletionKind::Class, detail, part.doc).snippet(text)
    })
}

fn property_rows<'a>(
    properties: impl Iterator<Item = &'static Property>,
    used: &BTreeSet<&'a str>,
) -> Vec<Offer> {
    let mut seen = used.clone();
    let mut rows = Vec::new();
    for property in properties.filter(|property| seen.insert(property.name)) {
        let ty = if property.words.is_empty() {
            property.ty
        } else {
            ""
        };
        let row = row(
            property.name,
            CompletionKind::Field,
            ty,
            &sentence(property.doc),
        );
        rows.push(row.inserts(format!("{}: ", property.name)));
    }
    rows
}

fn keyword(name: &str, doc: &str, text: &str) -> Offer {
    row(name, CompletionKind::Keyword, "", doc).snippet(text)
}

/// What can be told by what stands in front of the `{` around the caret.
enum Around {
    Part(&'static Part),
    Style,
    Preview,
    Design,
}

/// The part in front of a `{`, `stack hud` or `for (row in rows) label`.
fn part_of(header: &[&str]) -> Option<&'static Part> {
    let at = |index: &usize| {
        let first = *index == 0 || matches!(header[index - 1], ")" | "else" | ",");
        first && !matches!(header.get(index + 1), Some(&("." | ":")))
    };
    let index = (0..header.len())
        .rev()
        .filter(at)
        .find(|&index| layouts::part(header[index]).is_some())?;
    layouts::part(header[index])
}

impl Analysis {
    /// What can be written at `byte` of a layout, or `None` where it goes on with a value of the game.
    pub(in crate::analysis) fn layout_offers(
        &self,
        path: &str,
        byte: usize,
        start: usize,
    ) -> Option<Offers> {
        if !queries::is_layout(path) {
            return None;
        }
        let ast = &queries::parse(&self.db, self.source(path).ok()?).ast;
        let (quoted, start, end) = documents::between_quotes(ast, byte)
            .map_or((false, start, byte), |(from, to)| (true, from, to));
        let spot = Spot::read(ast, if quoted { start - 1 } else { start });
        let last = spot
            .tokens
            .last()
            .map(|token| (token.kind, token.span.text(ast.source()).unwrap_or("")));
        let is_member = !quoted && matches!(last, Some((_, "." | "?.")));
        let class = layouts::class_of(ast).map(|(_, class)| class);
        if is_member && class.is_none() {
            return None;
        }
        let around = spot
            .frames
            .iter()
            .rev()
            .filter(|frame| frame.opener == b'{')
            .find_map(|frame| match spot.words(frame.header.clone()).as_slice() {
                ["style", ..] => Some(Around::Style),
                ["@", "preview", ..] | ["@preview", ..] => Some(Around::Preview),
                ["@", "design", ..] | ["@design", ..] => Some(Around::Design),
                header => part_of(header).map(Around::Part),
            });
        let properties = || -> Vec<&'static Property> {
            match around {
                Some(Around::Part(part)) => part.writable().collect(),
                Some(Around::Style) => parts().flat_map(Part::writable).collect(),
                Some(Around::Design) => layouts::design().writable().collect(),
                _ => Vec::new(),
            }
        };
        let sources = || match class {
            Some(class) => self.class_values(path, class, &spot, &ast.source()[end..]),
            None => sources(),
        };
        if is_member {
            return Some(Offers { start, end, offers: sources() });
        }
        let entry = spot.entry();
        let styles = || -> Vec<Offer> {
            let styles = ast.nodes.iter().filter(|node| node.kind == N::Style);
            let names = styles.filter_map(|node| node.name?.text(ast.source()));
            names
                .map(|name| row(name, CompletionKind::Style, "", "A style of this layout."))
                .collect()
        };
        let in_hole = {
            let holes = spot.tokens.iter().rev();
            let mut holes = holes
                .filter(|token| matches!(token.kind, TokenKind::HoleStart | TokenKind::HoleEnd));
            holes
                .next()
                .is_some_and(|token| token.kind == TokenKind::HoleStart)
        };
        let block = matches!(spot.frame().opener, 0 | b'{');
        // `label` is a part, and a property of others.
        let is_property = |name: &str| properties().iter().any(|property| property.name == name);
        let offers = match entry.as_slice() {
            _ if in_hole => sources(),
            _ if quoted => match (&around, entry.as_slice()) {
                (Some(Around::Part(part)), ["file", ":"]) => self.layout_files(path, part.name),
                _ => Vec::new(),
            },
            // `stack hud : quiet`.
            [kind, rest @ .., ":"]
                if block && layouts::part(kind).is_some() && spot.tokens.len() > 1 && !(rest.is_empty() && is_property(kind)) =>
            {
                styles()
            }
            [.., "..."] => styles(),
            [] if spot.frames.len() == 1 => self.layout_top(ast, spot.tokens.is_empty()),
            [] if block => match around {
                Some(Around::Preview) => Vec::new(),
                Some(Around::Style | Around::Design) => {
                    property_rows(properties().into_iter(), &spot.used(ast, byte))
                }
                Some(Around::Part(part)) => {
                    let mut rows = property_rows(properties().into_iter(), &spot.used(ast, byte));
                    if part.holds {
                        rows.extend(part_rows());
                        let doc = "Repeats a component for each item of a list.";
                        rows.push(keyword(
                            "for",
                            doc,
                            "for ${1:item} in ${2:list} { label { text: \\$\"{${1:item}}\" } }",
                        ));
                    }
                    let doc = "A property or component that only applies if the condition is true. `else { }` is the alternative.";
                    rows.push(keyword("if", doc, "if ${1:condition} { $0 }"));
                    if spot.after_block() == Some("if") {
                        rows.push(keyword("else", "Applies if the condition is false.", "else { $0 }"));
                    }
                    rows
                }
                None => Vec::new(),
            },
            [name, ":"] if block => {
                let property = properties()
                    .into_iter()
                    .find(|property| property.name == *name);
                match property {
                    // It can always be something of the class.
                    Some(property) if class.is_some() => {
                        let is_event = property.name.starts_with("on_");
                        let own = if is_event { vec![] } else { values(property) };
                        own.into_iter().chain(sources()).collect()
                    }
                    Some(property) => values(property),
                    None => Vec::new(),
                }
            }
            // `text: "a" + `, `if (`: an expression goes on.
            [] | [_, ":", ..] | ["if", ..] | [.., "in"] => sources(),
            _ if !block => sources(),
            _ => Vec::new(),
        };
        // What closes itself has the comma after it that every entry in brackets has.
        let mut offers = offers;
        if entry.is_empty()
            && spot.frames.len() > 1
            && !quoted
            && !in_hole
            && !ast.source()[end..].trim_start().starts_with(',')
        {
            for candidate in offers.iter_mut().map(|offer| &mut offer.candidate) {
                if let Some(text) = &mut candidate.insert_text
                    && text.ends_with('}')
                {
                    text.push(',');
                }
            }
        }
        Some(Offers { start, end, offers })
    }

    /// What a value in a layout for a class can begin with, or go on with behind a dot. `behind` is what follows the caret.
    fn class_values(&self, path: &str, class: &str, spot: &Spot<'_>, behind: &str) -> Vec<Offer> {
        let made = crate::analysis::script_of_layout(path).and_then(|made| self.source(&made).ok());
        let Some(made) = made else { return Vec::new() };
        let words = spot.words(0..spot.tokens.len());
        let Some(chain) = chain(&words) else { return Vec::new() };
        if chain.is_empty() && matches!(words.last(), Some(&("." | "?."))) {
            return Vec::new();
        }
        let blocks = spot.frames.iter().filter(|frame| frame.opener == b'{');
        let loops: Vec<_> = blocks.filter_map(|frame| looped(&whole_header(spot, frame.header.clone()))).collect();
        let found = self.named_in_layout(made, class, &loops, &chain);
        let mut rows: Vec<_> = found.into_iter().map(|(mut candidate, definition)| {
            let calls = candidate.kind == CompletionKind::Function && !behind.trim_start().starts_with('(');
            if calls && candidate.insert_text.is_none() {
                let is_empty = candidate.detail.as_deref().is_some_and(|detail| detail.contains("()"));
                candidate.insert_text = Some(format!("{}{}", candidate.label, if is_empty { "()" } else { "($0)" }));
                candidate.snippet = !is_empty;
            }
            Offer { candidate, definition }
        }).collect();
        if chain.is_empty() {
            rows.extend(sources().into_iter().filter(|row| !matches!(&*row.candidate.label, "scene" | "world.query")));
        }
        rows
    }

    /// What stands at the top of a layout, in the order it is written in.
    fn layout_top(&self, ast: &Ast, empty: bool) -> Vec<Offer> {
        if empty && !documents::has_word(ast, "layout") {
            let text = "layout\nstack ${1:hud} {\n    anchor: top_left,\n    $0\n}";
            return vec![keyword("layout", "The user interface of a game, shown over its scene.", text)];
        }
        let mut rows = vec![
            keyword(
                "style",
                "Properties shared by several components.",
                "style ${1:name} { $0 }",
            ),
            keyword(
                "@preview",
                "Sample values for the preview while no game runs.",
                "@preview { scene.${1:Hero}: $0 }",
            ),
        ];
        let noted = |name| {
            let notes = ast.nodes.iter().filter(|node| node.kind == N::Annotation);
            notes.filter_map(|node| node.name?.text(ast.source())).any(|own| own == name)
        };
        if !noted("design") {
            let doc = "The screen size the layout is designed for. It is scaled on other screens.";
            rows.push(keyword("@design", doc, "@design { size: (${1:1920}, ${2:1080}) }"));
        }
        if !ast.nodes.iter().any(|node| node.kind == N::Layout) {
            rows.splice(0..0, part_rows());
        }
        rows
    }

    /// The files an `include` or an `image` can name.
    fn layout_files(&self, path: &str, part: &str) -> Vec<Offer> {
        let folder = queries::package_root(&self.db, self.workspace, path);
        let inside = |file: &str| {
            Some(
                file.strip_prefix(folder)?
                    .trim_start_matches('/')
                    .to_owned(),
            )
        };
        let files = self
            .workspace
            .files(&self.db)
            .keys()
            .chain(self.workspace.assets(&self.db));
        let files = files.filter(|file| match part {
            "include" => queries::is_layout(file) && *file != path,
            _ => asset_kind(file).is_some_and(|kind| kind == "sprites"),
        });
        let beside = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let name = |file: &String| match part {
            // From the folder of this layout.
            "include" => file
                .strip_prefix(beside)
                .map(|rest| rest.trim_start_matches('/').to_owned()),
            _ => inside(file),
        };
        files
            .filter_map(name)
            .map(|file| row(file, CompletionKind::File, "", ""))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both ways: no text for a word that can't be written, and none of these properties has a word without a text.
    #[test]
    fn the_texts_are_for_the_words_of_the_table() {
        let all = || layouts::table().iter().flat_map(|part| &part.properties);
        for (name, texts) in WORDS {
            let same: Vec<_> = all().filter(|property| property.name == *name).collect();
            assert!(!same.is_empty(), "{name} is no property");
            for (word, _) in *texts {
                let known = same.iter().any(|property| property.words.contains(word));
                assert!(known, "{name} can't be {word}");
            }
            for word in same.iter().flat_map(|property| &property.words) {
                let told = texts.iter().any(|(known, _)| known == word);
                assert!(told, "nothing is said about {name} {word}");
            }
        }
    }
}
