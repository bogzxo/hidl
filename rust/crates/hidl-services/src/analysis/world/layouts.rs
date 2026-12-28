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
                "It keeps its own size, or takes as much as what is in it needs.",
            ),
            (
                "horizontal",
                "As wide as its parent has room for. The height stays its own.",
            ),
            (
                "vertical",
                "As high as its parent has room for. The width stays its own.",
            ),
            ("both", "As wide and as high as its parent has room for."),
        ],
    ),
    (
        "direction",
        &[
            ("vertical", "From top to bottom."),
            ("horizontal", "From left to right."),
        ],
    ),
    (
        "intro",
        &[
            ("none", "It is simply there."),
            ("pop", "It grows out of nothing, a little too far and back."),
            ("fade", "It appears out of nothing where it belongs."),
            (
                "slide",
                "It comes in from `intro_offset` and fades in on the way.",
            ),
        ],
    ),
    (
        "intro_easing",
        &[
            ("linear", "The same speed all the way."),
            ("out_quad", "Fast at first, then slower and slower."),
            ("out_cubic", "Very fast at first, with a long soft end."),
            (
                "in_out_cubic",
                "Slow at first, fast in the middle and slow at the end.",
            ),
            (
                "out_back",
                "A little too far, then back to where it belongs.",
            ),
            (
                "out_elastic",
                "Past the end and back a few times, as on a spring.",
            ),
            (
                "out_bounce",
                "It bounces at the end like a ball that was dropped.",
            ),
        ],
    ),
    (
        "hover",
        &[
            ("none", "Nothing happens."),
            (
                "grow",
                "It gets a little bigger around its middle. `hover_amount` is a part of its size, 0.025 when left alone.",
            ),
            (
                "shrink",
                "It gets a little smaller, as if it was pushed in. `hover_amount` is a part of its size, 0.025 when left alone.",
            ),
            (
                "lift",
                "It rises. `hover_amount` is how far, 1.5 when left alone.",
            ),
            (
                "nudge",
                "It steps to the right, as the rows of a menu do. `hover_amount` is how far, 2 when left alone.",
            ),
            (
                "pulse",
                "It breathes in and out for as long as the pointer stays.",
            ),
            (
                "glow",
                "It lights up, with the skin's hover color laid over it.",
            ),
        ],
    ),
    (
        "slide",
        &[
            ("none", "It is there or it isn't, without a movement."),
            (
                "left",
                "It goes off to the left, as a side bar on the left does.",
            ),
            ("right", "It goes off to the right."),
            ("up", "It goes up and away, as a bar along the top does."),
            (
                "down",
                "It goes down and away, as a panel along the bottom does.",
            ),
        ],
    ),
    (
        "indicator",
        &[
            ("none", "No line."),
            ("left", "A line down its left edge while it is selected."),
            ("right", "A line down its right edge while it is selected."),
            ("top", "A line along its top while it is selected."),
            ("bottom", "A line along its bottom while it is selected."),
            (
                "horizontal",
                "A line down its left and its right edge while it is selected.",
            ),
            (
                "vertical",
                "A line along its top and its bottom while it is selected.",
            ),
            ("all", "A line on all four edges while it is selected."),
        ],
    ),
    (
        "tone",
        &[
            ("neutral", "No meaning of its own, in the ordinary colors."),
            ("accent", "The skin's accent, for what matters most."),
            ("success", "For something that went well."),
            ("warning", "For something to be careful with."),
            (
                "danger",
                "For something that went wrong or can't be taken back.",
            ),
            ("info", "For something worth knowing."),
        ],
    ),
    (
        "ink_role",
        &[
            ("default", "The color of ordinary text."),
            (
                "muted",
                "Quieter than ordinary text, for what is less important.",
            ),
            ("accent", "The skin's accent color."),
            ("success", "The color for something that went well."),
            ("warning", "The color for something to be careful with."),
            ("danger", "The color for something that went wrong."),
            ("info", "The color for something worth knowing."),
            (
                "on_accent",
                "The color that can be read on the accent color.",
            ),
        ],
    ),
    (
        "chrome",
        &[
            (
                "auto",
                "Cards with round corners, or flat in a skin with square ones. Embedded when what it stands on asks for that.",
            ),
            ("none", "No headers and no tabs, only what is in the panes."),
            ("flat", "Square panes side by side with a line around each."),
            (
                "embedded",
                "No ground of its own, what it stands on shows between the panes.",
            ),
            (
                "carded",
                "Every group of panes is a card with round corners and a gap around it.",
            ),
        ],
    ),
    (
        "surface_role",
        &[
            ("none", "No role."),
            (
                "canvas",
                "The background of the whole window, without an edge.",
            ),
            ("panel", "The ground of a panel, with a line around it."),
            ("raised", "A step above the panel it stands on."),
            ("card", "An island with large round corners on a panel."),
            (
                "overlay",
                "What floats above everything else, solid and with a strong edge.",
            ),
            ("field", "The ground of a box somebody types into."),
            ("control", "The ground of a button."),
            ("control_hover", "A button with the pointer over it."),
            ("control_pressed", "A button that is held down."),
            (
                "control_disabled",
                "A button that can't be used, half see-through.",
            ),
            ("accent_tint", "A breath of the accent color."),
            (
                "success_tint",
                "A breath of the color for something that went well.",
            ),
            (
                "warning_tint",
                "A breath of the color for something to be careful with.",
            ),
            (
                "danger_tint",
                "A breath of the color for something that went wrong.",
            ),
            (
                "info_tint",
                "A breath of the color for something worth knowing.",
            ),
            (
                "selection",
                "The ground of what is selected, with an edge of the accent color.",
            ),
            (
                "embedded",
                "No ground, for a section of a surface that has one.",
            ),
            ("pane_header", "The strip with the name of a pane over it."),
            ("splitter", "The line between two panes."),
            ("tab", "The ground of a tab."),
            (
                "menu",
                "The ground of a menu, solid and with a strong edge.",
            ),
            (
                "tooltip",
                "The ground of a tooltip, solid and with a thin edge.",
            ),
            ("scroll_thumb", "The part of a scroll bar that is dragged."),
            (
                "scroll_track",
                "What the thumb of a scroll bar runs in, which can't be seen.",
            ),
            ("status", "The strip along the bottom of a window."),
        ],
    ),
    (
        "resize",
        &[
            ("left", "Its left edge can be dragged."),
            ("right", "Its right edge can be dragged."),
            ("top", "Its top can be dragged."),
            ("bottom", "Its bottom can be dragged."),
            ("horizontal", "Its left and its right edge can be dragged."),
            ("vertical", "Its top and its bottom can be dragged."),
            (
                "all",
                "All four edges can be dragged, and the corners drag two at once.",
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
        "The entities of the scene, by their names.",
    )];
    for name in layouts::FUNCTIONS {
        rows.push(match *name {
            "world.query" => {
                let doc = "The entities with a tag. `.length` says how many there are.";
                row(*name, CompletionKind::Function, "", doc).snippet("world.query(${1:tag})")
            }
            name => {
                let known = receiver::globals().find(|known| known[0] == name);
                let doc = match (known, name) {
                    (Some([_, _, _, doc]), _) => doc,
                    (None, "sign") => {
                        "-1, 0 or 1, by whether the number is below, at or above zero."
                    }
                    (None, "trunc") => "The number without what is behind its point.",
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
            shape("(8, 4)", "beside, above and below", "(${1:8}, ${2:4})"),
            shape(
                "(8, 4, 8, 4)",
                "left, top, right, bottom",
                "(${1:8}, ${2:4}, ${3:8}, ${4:4})",
            ),
        ],
        "color" => vec![
            shape("0xffffff", "red, green and blue", "0x${1:ffffff}"),
            shape("0xffffff80", "and how solid", "0x${1:ffffff80}"),
        ],
        "text" => vec![
            shape("\"\"", "a text", "\"$0\""),
            shape("$\"{ }\"", "a text with values in it", "\\$\"{$0}\""),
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
        let detail = if part.holds { "holds others" } else { "" };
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
        let offers = match entry.as_slice() {
            _ if in_hole => sources(),
            _ if quoted => match (&around, entry.as_slice()) {
                (Some(Around::Part(part)), ["file", ":"]) => self.layout_files(path, part.name),
                _ => Vec::new(),
            },
            // `stack hud : quiet`.
            [kind, .., ":"] if block && layouts::part(kind).is_some() && spot.tokens.len() > 1 => {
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
                        let doc = "One part for each item of a list.";
                        rows.push(keyword(
                            "for",
                            doc,
                            "for ${1:item} in ${2:list} { label { text: \\$\"{${1:item}}\" } }",
                        ));
                    }
                    let doc = "What counts only while the condition is true, a property or a part. `else { }` behind it has what counts otherwise.";
                    rows.push(keyword("if", doc, "if ${1:condition} { $0 }"));
                    if spot.after_block() == Some("if") {
                        rows.push(keyword("else", "What counts while the condition isn't true.", "else { $0 }"));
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
        let loops: Vec<_> = spot.frames.iter().filter(|frame| frame.opener == b'{').filter_map(|frame| looped(&spot.words(frame.header.clone()))).collect();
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
            return vec![keyword("layout", "What a game shows over its scene.", text)];
        }
        let mut rows = vec![
            keyword(
                "style",
                "Properties that several parts have.",
                "style ${1:name} { $0 }",
            ),
            keyword(
                "@preview",
                "Values to show while no game runs.",
                "@preview { scene.${1:Hero}: $0 }",
            ),
        ];
        let noted = |name| {
            let notes = ast.nodes.iter().filter(|node| node.kind == N::Annotation);
            notes.filter_map(|node| node.name?.text(ast.source())).any(|own| own == name)
        };
        if !noted("design") {
            let doc = "The screen the layout is made for. On another one it is scaled.";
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
