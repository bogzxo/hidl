//! What can be written in a layout: the parts `compositor` makes, their properties and the values of those. The table
//! is made from the code that reads a layout, by a test of Hex that also notices when it falls behind.
use super::documents::{Offer, Offers, Spot, row};
use super::*;
use std::sync::OnceLock;

const TABLE: &str = include_str!("../layouts.txt");

struct Property {
    name: &'static str,
    ty: &'static str,
    words: Vec<&'static str>,
    doc: &'static str,
}

struct Part {
    name: &'static str,
    /// Whether others can be put into it.
    holds: bool,
    doc: &'static str,
    properties: Vec<Property>,
    /// What every other part has and this one doesn't.
    without: Vec<&'static str>,
}

fn parts() -> &'static [Part] {
    static PARTS: OnceLock<Vec<Part>> = OnceLock::new();
    PARTS.get_or_init(|| {
        let mut parts: Vec<Part> = Vec::new();
        for line in TABLE.lines().filter(|line| !line.starts_with('#')) {
            if let Some(name) = line.strip_prefix("  -") {
                if let Some(part) = parts.last_mut() {
                    part.without.push(name);
                }
            } else if let Some(property) = line.strip_prefix("  ") {
                let mut columns = property.splitn(4, '|');
                let mut next = || columns.next().unwrap_or("");
                let (name, ty, words, doc) = (next(), next(), next(), next());
                let words = words.split(' ').filter(|word| !word.is_empty()).collect();
                if let Some(part) = parts.last_mut() {
                    part.properties.push(Property {
                        name,
                        ty,
                        words,
                        doc,
                    });
                }
            } else {
                let (name, doc) = line.split_once('|').unwrap_or((line, ""));
                let holds = name.ends_with('+');
                parts.push(Part {
                    name: name.trim_end_matches('+'),
                    holds,
                    doc,
                    properties: Vec::new(),
                    without: Vec::new(),
                });
            }
        }
        parts
    })
}

fn part(name: &str) -> Option<&'static Part> {
    parts()
        .iter()
        .find(|part| part.name == name && !matches!(name, "*" | "on"))
}

/// Everything a part can be told: its own properties, those every part has, and what it answers to.
fn properties(part: &'static Part) -> impl Iterator<Item = &'static Property> {
    let shared = |name: &'static str| {
        parts()
            .iter()
            .filter(move |part| part.name == name)
            .flat_map(|part| &part.properties)
    };
    let common = move || shared("*").filter(move |property| !part.without.contains(&property.name));
    let parent = common().filter(|property| property.name == "parent");
    let rest = common().filter(|property| property.name != "parent");
    parent
        .chain(&part.properties)
        .chain(rest)
        .chain(shared("on"))
}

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
                "It lights up, with the skin's hover colour laid over it.",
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
            ("neutral", "No meaning of its own, in the ordinary colours."),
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
            ("default", "The colour of ordinary text."),
            (
                "muted",
                "Quieter than ordinary text, for what is less important.",
            ),
            ("accent", "The skin's accent colour."),
            ("success", "The colour for something that went well."),
            ("warning", "The colour for something to be careful with."),
            ("danger", "The colour for something that went wrong."),
            ("info", "The colour for something worth knowing."),
            (
                "on_accent",
                "The colour that can be read on the accent colour.",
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
            ("accent_tint", "A breath of the accent colour."),
            (
                "success_tint",
                "A breath of the colour for something that went well.",
            ),
            (
                "warning_tint",
                "A breath of the colour for something to be careful with.",
            ),
            (
                "danger_tint",
                "A breath of the colour for something that went wrong.",
            ),
            (
                "info_tint",
                "A breath of the colour for something worth knowing.",
            ),
            (
                "selection",
                "The ground of what is selected, with an edge of the accent colour.",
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

fn values(property: &Property, quoted: bool) -> Vec<Offer> {
    if !property.words.is_empty() {
        let words = property.words.iter().map(|word| {
            let text = if quoted {
                (*word).to_owned()
            } else {
                format!("\"{word}\"")
            };
            row(
                *word,
                CompletionKind::EnumMember,
                "",
                &word_help(property, word),
            )
            .inserts(text)
        });
        return words.collect();
    }
    if quoted {
        return Vec::new();
    }
    let shape = |label: &str, detail: &str, text: &str| {
        row(label, CompletionKind::Snippet, detail, "").snippet(text)
    };
    match property.ty {
        "bool" => ["true", "false"]
            .iter()
            .map(|&word| row(word, CompletionKind::Constant, "", &sentence(property.doc)))
            .collect(),
        "vec2" => vec![shape("vec(0, 0)", "x and y", "vec(${1:0}, ${2:0})")],
        "insets" => vec![
            shape("8", "all four sides", "${1:8}"),
            shape(
                "vec(8, 4)",
                "beside, above and below",
                "vec(${1:8}, ${2:4})",
            ),
            shape(
                "vec(8, 4, 8, 4)",
                "left, top, right, bottom",
                "vec(${1:8}, ${2:4}, ${3:8}, ${4:4})",
            ),
        ],
        "color" => vec![shape(
            "vec(1, 1, 1, 1)",
            "red, green, blue and how solid",
            "vec(${1:1}, ${2:1}, ${3:1}, ${4:1})",
        )],
        "func" => vec![shape(
            "func() { }",
            "what happens then",
            "func() {\n    $0\n}",
        )],
        _ => Vec::new(),
    }
}

impl Analysis {
    /// What can be written at `byte` of a layout, or `None` where it is code like any other.
    pub(in crate::analysis) fn layout_offers(
        &self,
        path: &str,
        byte: usize,
        start: usize,
    ) -> Option<Offers> {
        if !path.to_ascii_lowercase().ends_with(".layout.hor") {
            return None;
        }
        let ast = &queries::parse(&self.db, self.source(path).ok()?).ast;
        let (quoted, start, end) = documents::between_quotes(ast, byte)
            .map_or((false, start, byte), |(from, to)| (true, from, to));
        let spot = Spot::read(ast, if quoted { start - 1 } else { start });
        let words = |range: std::ops::Range<usize>| spot.words(range);
        let count = spot.tokens.len();
        if !quoted && count >= 2 && words(count - 2..count) == ["compositor", "."] {
            let known = parts()
                .iter()
                .filter(|part| !matches!(part.name, "*" | "on"));
            let offers = known.map(|part| {
                let mut row = row(part.name, CompletionKind::Function, "", part.doc)
                    .snippet(format!("{}({{\n    $0\n}})", part.name));
                row.candidate.detail =
                    Some(if part.holds { "holds others" } else { "" }.to_owned())
                        .filter(|said| !said.is_empty());
                row
            });
            return Some(Offers {
                start,
                end,
                offers: offers.collect(),
            });
        }
        // `compositor.label({ … })`: the braces are in the brackets of the call.
        let [.., call, _] = spot.frames.as_slice() else {
            return None;
        };
        if (spot.frame().opener, call.opener) != (b'{', b'(') || !spot.frame().header.is_empty() {
            return None;
        }
        let made = words(call.header.clone());
        let [.., "compositor", ".", name] = made.as_slice() else {
            return None;
        };
        let part = part(name)?;
        let entry = spot.entry();
        let offers = match entry.as_slice() {
            [] if quoted => Vec::new(),
            [] => {
                let used = spot.used(ast, byte);
                let mut rows = Vec::new();
                for property in properties(part).filter(|property| !used.contains(property.name)) {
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
                    let name = property.name;
                    rows.push(match property.ty {
                        "text" if property.words.is_empty() => {
                            row.snippet(format!("{name}: \"$0\""))
                        }
                        "func" => row.snippet(format!("{name}: func() {{\n    $0\n}}")),
                        _ => row.inserts(format!("{name}: ")),
                    });
                }
                rows
            }
            ["parent", ":"] if !quoted => {
                // The parts made above this one that others can be put into, the last one first.
                let mut rows = Vec::new();
                for at in 0..count.saturating_sub(5) {
                    if let ["let" | "var", own, "=", "compositor", ".", kind] =
                        words(at..at + 6).as_slice()
                        && self::part(kind).is_some_and(|kind| kind.holds)
                        && !made.contains(own)
                    {
                        let mut row = row(*own, CompletionKind::Variable, *kind, "");
                        let span = spot.tokens[at + 1].span;
                        row.definition = self
                            .source(path)
                            .ok()
                            .map(|file| queries::location(&self.db, file, span));
                        rows.insert(0, row);
                    }
                }
                rows
            }
            [key, ":"] => {
                let property = properties(part).find(|property| property.name == *key)?;
                let offers = values(property, quoted);
                if offers.is_empty() && !quoted {
                    return None;
                }
                offers
            }
            _ if quoted => Vec::new(),
            _ => return None,
        };
        Some(Offers { start, end, offers })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both ways: no text for a word that can't be written, and none of these properties has a word without a text.
    #[test]
    fn the_texts_are_for_the_words_of_the_table() {
        let all = || parts().iter().flat_map(|part| &part.properties);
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
