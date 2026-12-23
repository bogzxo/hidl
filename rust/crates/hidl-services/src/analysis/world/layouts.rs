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
                &sentence(property.doc),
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
