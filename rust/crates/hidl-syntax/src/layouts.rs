//! The parts a layout can have, their properties and what those can be: one table for the engine that shows a layout,
//! `hidl check` and the editor. A test of Hex makes it from the widgets themselves and notices when it falls behind.
use crate::{Ast, Node, NodeId, NodeKind as N, Span, TokenKind as K, spoken};
use std::sync::OnceLock;

/// The table as it is kept.
pub const TABLE: &str = include_str!("layouts.txt");

#[derive(Debug)]
pub struct Property {
    pub name: &'static str,
    /// `text`, `number`, `bool`, `vec2`, `insets`, `color`, `list` or what else the table says.
    pub ty: &'static str,
    /// Of a `text` that is one of a few names, those names. They are written without quotes.
    pub words: Vec<&'static str>,
    pub doc: &'static str,
}

#[derive(Debug)]
pub struct Part {
    pub name: &'static str,
    /// Whether others can be put into it.
    pub holds: bool,
    pub doc: &'static str,
    pub properties: Vec<Property>,
    /// What every other part has and this one doesn't.
    pub without: Vec<&'static str>,
}

/// The whole table. The part `*` has what every part has, and `on` what they answer to.
pub fn table() -> &'static [Part] {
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

/// What the layout of a game can answer to: a name that the behaviours of the scene are told. The functions under `on`
/// are for a program that shows a layout itself.
fn answers() -> &'static [Property; 2] {
    static ANSWERS: OnceLock<[Property; 2]> = OnceLock::new();
    ANSWERS.get_or_init(|| {
        let of = |name, doc| Property { name, ty: "text", words: Vec::new(), doc };
        [
            of("on_pressed", "Name passed to `on_pressed` of all behaviours in the scene when the element is pressed"),
            of("on_changed", "Name passed to `on_changed` of all behaviours in the scene, together with the new value"),
        ]
    })
}

/// Something that a part tells the class a layout is for, `on_pressed: add()`.
#[derive(Debug)]
pub struct Event {
    pub name: &'static str,
    /// The type of `value` in it, empty if it has none.
    pub says: &'static str,
    pub doc: &'static str,
}

/// What only the outermost part of a layout for a class has, since it is about the whole window.
pub fn of_the_window() -> &'static [Property] {
    static ALL: OnceLock<[Property; 1]> = OnceLock::new();
    ALL.get_or_init(|| {
        [Property {
            name: "theme",
            ty: "text",
            words: vec!["system", "dark", "light"],
            doc: "color theme of the window, system follows the OS",
        }]
    })
}

/// What `@design { … }` says, the screen a layout is made for. No part has it, and nothing of a part is in it.
pub fn design() -> &'static Part {
    static DESIGN: OnceLock<Part> = OnceLock::new();
    DESIGN.get_or_init(|| {
        let shared = table().iter().filter(|part| part.name == "*").flat_map(|part| &part.properties);
        let of = |name, ty, words, doc| Property { name, ty, words, doc };
        Part {
            name: "@design",
            holds: false,
            doc: "Reference screen of the layout. Scaled on other screens",
            properties: vec![
                of("size", "vec2", vec![], "Size of the reference screen"),
                of(
                    "fit",
                    "text",
                    vec!["contain", "stretch"],
                    "Scaling for other aspect ratios. contain leaves empty space at the sides, stretch gives it to the layout",
                ),
            ],
            without: shared.map(|property| property.name).collect(),
        }
    })
}

/// Every part that can be written.
pub fn parts() -> impl Iterator<Item = &'static Part> {
    table()
        .iter()
        .filter(|part| !matches!(part.name, "*" | "on"))
}

pub fn part(name: &str) -> Option<&'static Part> {
    parts().find(|part| part.name == name)
}

impl Part {
    /// Its own properties and then those every part has.
    pub fn all(&'static self) -> impl Iterator<Item = &'static Property> {
        let shared = table()
            .iter()
            .filter(|part| part.name == "*")
            .flat_map(|part| &part.properties);
        self.properties
            .iter()
            .chain(shared.filter(|property| !self.without.contains(&property.name)))
    }

    pub fn property(&'static self, name: &str) -> Option<&'static Property> {
        self.all().find(|property| property.name == name)
    }

    /// The property a value without a name is for, as in `label { "Paused" }`.
    pub fn primary(&'static self) -> Option<&'static Property> {
        let name = match self.name {
            "label" | "badge" => "text",
            "button" | "toggle" => "label",
            "progress_bar" => "progress",
            "image" | "include" => "file",
            _ => return None,
        };
        self.property(name)
    }

    /// What it tells the class that a layout is for.
    pub fn events(&self) -> &'static [Event] {
        const fn of(name: &'static str, says: &'static str, doc: &'static str) -> Event {
            Event { name, says, doc }
        }
        const PRESSED: Event = of("on_pressed", "", "called on press, as in `on_pressed: add()`");
        const TYPED: Event = of("on_changed", "text", "called on every change, `value` is the current text");
        const ENTERED: Event = of("on_submitted", "text", "called on Enter, `value` is the current text");
        const CHOSEN: Event = of("on_changed", "text", "called on selection, `value` is the selected entry");
        match self.name {
            "button" => &[PRESSED],
            "toggle" => const { &[of("on_changed", "bool", "called on toggle, `value` is the new state")] },
            "slider" | "number_box" => const {
                &[of("on_changed", "dynamic", "called when the user changes the number, `value` is the new number")]
            }
            "textbox" => const { &[TYPED, ENTERED, of("on_button", "", "called when the button in the box is pressed")] },
            "code_editor" | "text_area" => &[TYPED],
            "dropdown" | "selector" => &[CHOSEN],
            "list" => const { &[CHOSEN, of("on_opened", "text", "called on double-click, `value` is the row")] },
            "tabs" => const { &[of("on_changed", "int", "called when another page is selected, `value` is its index from 0")] },
            "collapsible" => const { &[of("on_changed", "bool", "called on expand and collapse, `value` is true when expanded")] },
            "color_picker" => const { &[of("on_changed", "dynamic", "called on every color change, `value` is the new color")] },
            "window" => const { &[of("on_closed", "", "called when the close button is pressed")] },
            _ => &[],
        }
    }

    /// The property that somebody changes who uses it, such as the text of a `textbox`. A variable of a class that stands there
    /// changes with it.
    pub fn held(&self, property: &str) -> bool {
        match self.name {
            "textbox" | "text_area" | "code_editor" => property == "text",
            "toggle" => property == "state",
            "slider" | "number_box" => property == "value",
            "dropdown" | "selector" | "list" => matches!(property, "value" | "index"),
            "tabs" => property == "selected",
            "collapsible" => property == "expanded",
            "color_picker" => property == "color",
            _ => false,
        }
    }

    /// Every property that can be written in it. What another layout is can be placed from where it is included.
    pub fn writable(&'static self) -> impl Iterator<Item = &'static Property> + Clone {
        let of = |name: &'static str| table().iter().filter(move |part| part.name == name);
        let shared = of("*").flat_map(|part| &part.properties);
        let shared = shared
            .filter(|property| self.name == "include" || !self.without.contains(&property.name));
        let answer = match self.name {
            "button" => "on_pressed",
            "toggle" | "slider" | "textbox" | "list" | "dropdown" | "selector" | "number_box" | "tabs" | "collapsible"
            | "code_editor" | "text_area" | "color_picker" => "on_changed",
            _ => "",
        };
        let answers = answers().iter().filter(move |property| property.name == answer);
        let all = self.properties.iter().chain(shared).chain(answers);
        all.filter(|property| property.name != "parent" && property.ty != "func")
    }

    /// The property with this name, or what to say about a name that is none.
    pub fn named(&'static self, name: &str) -> Result<&'static Property, String> {
        if let Some(property) = self.writable().find(|property| property.name == name) {
            return Ok(property);
        }
        let has = |name: &str| self.writable().any(|property| property.name == name);
        let own = match (self.name, name) {
            ("toggle", "value" | "checked" | "ticked" | "selected" | "is_on" | "on") => Some(("state", "")),
            ("progress_bar", "value" | "percent" | "fraction" | "amount") => Some(("progress", "")),
            _ => elsewhere(name).filter(|(own, _)| has(own)),
        };
        let near = match own {
            Some((own, "")) => format!(". Use '{own}'"),
            Some((_, how)) => format!(". {how}"),
            None => hint(name, self.writable().map(|property| property.name)),
        };
        let near = if near.is_empty() { self.what_it_has() } else { near };
        Err(format!("'{}' has no property '{name}'{near}", self.name))
    }

    /// For a name that is near none of them, so that nobody has to try one after the other.
    fn what_it_has(&'static self) -> String {
        let shared = table().iter().filter(|part| part.name == "*").flat_map(|part| &part.properties);
        let shared: Vec<_> = shared.map(|property| property.name).collect();
        let of_every_part = |property: &&Property| shared.contains(&property.name);
        let own: Vec<_> = self.writable().filter(|p| !of_every_part(p)).map(|property| property.name).collect();
        // The ones that a layout is written with. All of them are in the guide.
        let usual = ["anchor", "pos", "size", "fill", "padding", "visible", "enabled", "tooltip"];
        let usual: Vec<_> = self.writable().filter(|p| usual.contains(&p.name)).map(|property| property.name).collect();
        match (own.is_empty(), usual.is_empty()) {
            (true, true) => String::new(),
            (true, false) => format!(". Properties of every element include {}", usual.join(", ")),
            (false, true) => format!(". Available: {}", own.join(", ")),
            (false, false) => format!(". Available: {}, and the properties of every element, such as {}", own.join(", "), usual.join(", ")),
        }
    }
}

/// The property that does what `name` does on the web and in other engines, and what to say if that is more than its
/// name.
fn elsewhere(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "gap" => ("spacing", ""),
        "font_size" | "text_size" => ("text_scale", "Use 'text_scale: 1.5' for text at 150% size"),
        "width" | "height" => ("size", "Use 'size: (200, 40)' for both, or 'fill: horizontal' for the available width"),
        "opacity" | "alpha" => ("color", "Opacity is set by the last two digits of a color, 0xRRGGBBAA"),
        "margin" => ("padding", "Use 'pos: (8, 8)' to move the element, or 'padding' for the space around its content"),
        "x" | "y" | "position" | "at" | "left" | "top" => ("pos", "Use 'pos: (8, 8)', relative to the 'anchor'"),
        "on_click" | "on_clicked" | "on_press" | "onclick" => ("on_pressed", ""),
        "on_change" | "on_toggled" | "on_selected" | "on_value_changed" => ("on_changed", ""),
        "text" | "title" | "caption" => ("label", ""),
        "label" | "content" | "value" => ("text", ""),
        "border" | "border_color" | "stroke" => ("outline", ""),
        "corner_radius" | "border_radius" | "rounding" => ("radius", ""),
        "src" | "source" | "asset" | "path" | "texture" | "sprite" | "image" => ("file", ""),
        "text_color" | "font_color" | "background_color" | "fill_color" | "foreground" => ("color", ""),
        "hidden" => ("visible", "Use 'visible: false'"),
        "disabled" => ("enabled", "Use 'enabled: false'"),
        "font_weight" => ("bold", ""),
        "orientation" | "flex_direction" => ("direction", ""),
        "z_index" | "z_order" | "order" => ("z", ""),
        _ => return None,
    })
}

impl Property {
    /// Whether it can be this one of its names, or what to say if it can't.
    pub fn takes(&self, word: &str) -> Result<(), String> {
        if self.words.contains(&word) {
            return Ok(());
        }
        // `center_top` and `middle` are the words of other engines.
        let turned = word.split_once('_').map(|(first, second)| format!("{second}_{first}"));
        let plain = word.replace("middle", "center");
        let side = plain.trim_start_matches("center_").trim_end_matches("_center");
        let mut same = [turned.as_deref().unwrap_or(word), side].into_iter();
        let same = same.find_map(|same| self.words.iter().find(|word| **word == same));
        let other = match word {
            "row" => self.words.iter().find(|word| **word == "horizontal"),
            "column" => self.words.iter().find(|word| **word == "vertical"),
            _ => same,
        };
        let near = match other {
            Some(other) => format!(". Did you mean '{other}'?"),
            None => hint(word, self.words.iter().copied()),
        };
        Err(format!(
            "Invalid value '{word}'. Use one of {}{near}",
            self.words.join(", ")
        ))
    }

    /// What to say about a value that is no color.
    pub fn no_color(&self) -> String {
        format!(
            "'{}' must be a color, 0xRRGGBB, or 0xRRGGBBAA with opacity",
            self.name
        )
    }

    /// What to say about a name that stands where a text belongs.
    fn no_text(&self, name: &str) -> String {
        match self.name {
            "background" => NO_ART.into(),
            _ => format!("Expected text in quotes: \"{name}\""),
        }
    }
}

/// The part with this name, or what to say about a name that is none.
pub fn find(name: &str) -> Result<&'static Part, String> {
    // What the web and other engines call them.
    let own = match name {
        "text" | "span" | "h1" | "p" => "label",
        "div" | "box" | "container" => "stack",
        "img" | "picture" | "sprite" => "image",
        "textarea" | "memo" => "text_area",
        "input" | "field" | "text_field" => "textbox",
        "switch" | "checkbox" | "check_box" | "check" => "toggle",
        "select" | "combobox" | "combo_box" => "dropdown",
        "separator" | "hr" => "divider",
        "icon" => "symbol",
        _ => "",
    };
    let near = || match name {
        "row" | "hbox" | "hstack" => ". Use 'stack' with 'direction: horizontal'".into(),
        "column" | "col" | "vbox" | "vstack" => ". Use 'stack' for a vertical arrangement".into(),
        _ if !own.is_empty() => format!(". Use '{own}'"),
        _ => hint(name, parts().map(|part| part.name)),
    };
    part(name).ok_or_else(|| format!("Unknown layout element '{name}'{}", near()))
}

/// `. Did you mean 'top'?`, or nothing if none is near.
pub fn hint<'n>(name: &str, known: impl Iterator<Item = &'n str>) -> String {
    nearest(name, known).map_or(String::new(), |near| format!(". Did you mean '{near}'?"))
}

/// The one name of `known` that `name` was most likely meant to be. A short name has to be closer than a long one, or
/// any two letters would be a slip of the rest. Of two equally close ones it is the one of the same length, and of two
/// that are alike in that too it is none.
pub fn nearest<'n>(name: &str, known: impl Iterator<Item = &'n str>) -> Option<&'n str> {
    let mut near: Vec<_> = known
        .map(|other| {
            (
                (distance(name, other), name.len().abs_diff(other.len())),
                other,
            )
        })
        .filter(|&((d, _), other)| d <= 2 && d * 2 < name.len().min(other.len()))
        .collect();
    near.sort_unstable();
    near.dedup();
    match near[..] {
        [(_, only)] => Some(only),
        [(first, best), (second, _), ..] if first < second => Some(best),
        _ => None,
    }
}

/// How many letters have to be changed, added, left out or swapped with the next. Nothing if only capitals differ,
/// and 3 for whatever is further away than 2.
fn distance(name: &str, other: &str) -> usize {
    if name.len().abs_diff(other.len()) > 2 {
        return 3;
    }
    let letters = |text: &str| {
        text.chars()
            .map(|c| c.to_ascii_lowercase())
            .collect::<Vec<_>>()
    };
    let (name, other) = (letters(name), letters(other));
    let mut rows = vec![(0..=other.len()).collect::<Vec<usize>>()];
    for i in 1..=name.len() {
        let mut row = vec![i];
        for j in 1..=other.len() {
            let same = name[i - 1] == other[j - 1];
            let mut best = (rows[i - 1][j - 1] + usize::from(!same))
                .min(rows[i - 1][j] + 1)
                .min(row[j - 1] + 1);
            if i > 1 && j > 1 && name[i - 1] == other[j - 2] && name[i - 2] == other[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        if row.iter().all(|&far| far > 2) {
            return 3;
        }
        rows.push(row);
    }
    rows[name.len()][other.len()]
}

/// What an expression of a layout can call. It only reads, so nothing else is there.
pub const FUNCTIONS: &[&str] = &[
    "abs",
    "ceil",
    "clamp",
    "floor",
    "lerp",
    "max",
    "min",
    "round",
    "sign",
    "sqrt",
    "trunc",
    "world.query",
];

/// What to say about a call of anything else.
pub fn no_function(name: &str) -> String {
    format!(
        "Unknown layout function '{name}'{}",
        hint(name, FUNCTIONS.iter().copied())
    )
}

pub const NO_HEADER: &str =
    "A layout must start with 'layout', followed by its root element, for example 'stack page { }'";
pub const NO_HANDLER: &str =
    "Event handlers aren't supported in game layouts. Use 'on' in a script";
pub const NO_DESIGN: &str = "Specify the size of the screen, for example '@design { size: (1920, 1080) }'";
pub const NO_BINDING: &str = "Two-way bindings aren't supported in layouts. Use ':' instead of '<=>'";
pub const NO_ELSE: &str = "An 'if' expression requires an 'else'";
const NO_ART: &str =
    "'background' must be the name of a skin sprite in quotes. Use 'color' for a color, 0xRRGGBB";

/// Something wrong in a layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    pub span: Span,
    pub message: String,
}

/// The `layout` that a file begins with, or nothing.
pub fn header(ast: &Ast) -> Option<NodeId> {
    let is_word = |id: &NodeId| {
        let node = &ast.nodes[*id];
        let first = ast.tokens_in(node.span).iter().find(|token| !token.kind.is_trivia());
        node.kind == N::Header && first.is_some_and(|token| token.span.text(ast.source()) == Some("layout"))
    };
    ast.nodes[ast.root].children.iter().copied().find(is_word)
}

/// The class that a layout is for, `Notebook` in `layout for Notebook`. Its members are the names in the layout.
pub fn class_of(ast: &Ast) -> Option<(Span, &str)> {
    let class = *ast.nodes[header(ast)?].children.first()?;
    let span = ast.nodes[class].span;
    Some((span, span.text(ast.source())?.trim()))
}

/// Everything about a layout that is wrong whatever the game does, in all of its branches: its parts, their properties
/// and the values that are written out.
pub fn check(ast: &Ast) -> Vec<Mistake> {
    // What the class has isn't known here, so any name may be one of its own.
    check_with(ast, class_of(ast).map(|_| (|_: &str| true) as fn(&str) -> bool))
}

/// [`check`] for a layout for a class, where `has` knows whether the class has a member.
pub fn check_for(ast: &Ast, has: impl Fn(&str) -> bool) -> Vec<Mistake> {
    check_with(ast, Some(has))
}

fn check_with(ast: &Ast, class: Option<impl Fn(&str) -> bool>) -> Vec<Mistake> {
    let mut check = Check {
        ast,
        class: class.as_ref().map(|has| has as &dyn Fn(&str) -> bool),
        outermost: None,
        names: vec![],
        styles: vec![],
        mistakes: vec![],
    };
    let top = &ast.nodes[ast.root].children;
    if header(ast).is_none() {
        let first = ast.tokens.iter().find(|token| !token.kind.is_trivia());
        let span = first.map_or(Span::default(), |token| token.span);
        return vec![Mistake {
            span,
            message: NO_HEADER.into(),
        }];
    }
    for style in top
        .iter()
        .map(|&id| &ast.nodes[id])
        .filter(|node| node.kind == N::Style)
    {
        check
            .styles
            .extend(style.name.and_then(|name| name.text(ast.source())));
    }
    for &id in top {
        let node = &ast.nodes[id];
        match node.kind {
            N::Style => {
                if let Some(&body) = node.children.last() {
                    check.body(body, None);
                }
            }
            N::Layout => {
                for &child in node
                    .children
                    .iter()
                    .filter(|&&child| ast.nodes[child].kind == N::Construction)
                {
                    check.outermost = ast.nodes[child].children.last().copied();
                    check.part(child);
                }
            }
            _ => {}
        }
    }
    let inner = top.iter().filter(|&&id| ast.nodes[id].kind == N::Layout).flat_map(|&id| &ast.nodes[id].children);
    let notes = top.iter().chain(inner).copied().filter(|&id| ast.nodes[id].kind == N::Annotation);
    check.notes(notes.collect());
    check.mistakes.sort_by_key(|mistake| mistake.span.start);
    check.mistakes
}

struct Check<'a> {
    ast: &'a Ast,
    /// Whether the class that the layout is for has a member with this name.
    class: Option<&'a dyn Fn(&str) -> bool>,
    /// The body of the part that holds all others.
    outermost: Option<NodeId>,
    /// What the `for`s around it call their items.
    names: Vec<&'a str>,
    styles: Vec<&'a str>,
    mistakes: Vec<Mistake>,
}

impl<'a> Check<'a> {
    fn text(&self, id: NodeId) -> &'a str {
        self.ast.nodes[id]
            .span
            .text(self.ast.source())
            .unwrap_or_default()
    }

    fn wrong(&mut self, id: NodeId, message: impl Into<String>) {
        self.mistakes.push(Mistake {
            span: self.ast.nodes[id].span,
            message: message.into(),
        });
    }

    /// What stands with an `@` at the top.
    fn notes(&mut self, notes: Vec<NodeId>) {
        let mut designed = false;
        for id in notes {
            let node = &self.ast.nodes[id];
            let name = node.name.and_then(|name| name.text(self.ast.source())).unwrap_or_default();
            match (name, node.children.last()) {
                ("preview", Some(&body)) => self.samples(body),
                ("preview", None) => {}
                ("design", _) if designed => self.wrong(id, "Duplicate '@design'. A layout has only one reference screen"),
                ("design", Some(&body)) => {
                    designed = true;
                    self.design(id, body);
                }
                ("design", None) => self.wrong(id, NO_DESIGN),
                _ => self.wrong(id, format!("Unknown annotation '@{name}' in a layout. Use '@preview' or '@design'")),
            }
        }
    }

    /// The values of `@preview`. No enum is known there, so the name of a case is a text, which is what the game gives a layout.
    fn samples(&mut self, body: NodeId) {
        let ast = self.ast;
        let entries = ast.nodes[body].children.iter().map(|&entry| &ast.nodes[entry]);
        for entry in entries.filter(|entry| entry.kind == N::Property) {
            let Some(&value) = entry.children.last() else { continue };
            let name = match ast.nodes[value].kind {
                N::Name => self.text(value),
                N::Member => ast.nodes[value].name.and_then(|name| name.text(ast.source())).unwrap_or_default(),
                _ => continue,
            };
            self.wrong(value, format!("'{}' has no value in '@preview'. Use a literal. For an enum case, use its name as text: \"{name}\"", self.text(value)));
        }
    }

    fn design(&mut self, id: NodeId, body: NodeId) {
        let ast = self.ast;
        self.body(body, Some(design()));
        let entries = ast.nodes[body].children.iter().map(|&entry| &ast.nodes[entry]);
        let mut sized = false;
        for entry in entries.filter(|entry| entry.kind == N::Property) {
            let Some(&value) = entry.children.last() else { continue };
            sized |= entry.name.and_then(|name| name.text(ast.source())) == Some("size");
            if !matches!(ast.nodes[value].kind, N::Literal | N::Tuple | N::Name) {
                self.wrong(value, "'@design' only accepts constant values");
            }
        }
        if !sized {
            self.wrong(id, NO_DESIGN);
        }
    }

    fn part(&mut self, id: NodeId) {
        let children = &self.ast.nodes[id].children;
        let (Some(&callee), Some(&body)) = (children.first(), children.last()) else {
            return;
        };
        match find(self.text(callee)) {
            Ok(part) => {
                for &style in &children[1..children.len() - 1] {
                    self.style(style, Some(part));
                }
                self.body(body, Some(part));
            }
            Err(message) => self.wrong(callee, message),
        }
    }

    fn style(&mut self, id: NodeId, kind: Option<&'static Part>) {
        let name = self.text(id);
        if !self.styles.contains(&name) {
            let near = hint(name, self.styles.iter().copied());
            self.wrong(id, format!("Unknown style '{name}'{near}"));
            return;
        }
        // Whatever a style sets, the part that takes it has to have.
        let Some(kind) = kind else { return };
        let ast = self.ast;
        let is_it = |node: &&Node| node.kind == N::Style && node.name.and_then(|own| own.text(ast.source())) == Some(name);
        let body = ast.nodes[ast.root].children.iter().map(|&top| &ast.nodes[top]).find(is_it).and_then(|style| style.children.last());
        let entries = body.map_or(&[][..], |&body| &ast.nodes[body].children);
        for entry in entries.iter().map(|&entry| &ast.nodes[entry]).filter(|entry| matches!(entry.kind, N::Property | N::Flag)) {
            let own = spoken(entry.name.and_then(|own| own.text(ast.source())).unwrap_or_default());
            if let Err(message) = kind.named(&own) {
                self.wrong(id, format!("Style '{name}' doesn't fit here: {message}"));
            }
        }
    }

    /// `kind` is `None` in a style, which can be for any part.
    fn body(&mut self, body: NodeId, kind: Option<&'static Part>) {
        for &id in &self.ast.nodes[body].children {
            if Some(body) == self.outermost && self.class.is_some() && self.of_the_window(id) {
                continue;
            }
            self.entry(id, kind);
        }
    }

    /// Whether this is about the window that the layout is in.
    fn of_the_window(&mut self, id: NodeId) -> bool {
        let node = &self.ast.nodes[id];
        let name = node.name.and_then(|name| name.text(self.ast.source()));
        let property = of_the_window().iter().find(|property| Some(property.name) == name);
        let Some((property, &value)) = property.zip(node.children.last()).filter(|_| node.kind == N::Property) else {
            return false;
        };
        self.value(value, property);
        true
    }

    /// Whether this is what a part tells the class of the layout. What is called then is one of its functions.
    fn event(&mut self, id: NodeId, name: &str, value: Option<NodeId>, kind: Option<&'static Part>) -> bool {
        if self.class.is_none() || !name.starts_with("on_") {
            return false;
        }
        let every = || parts().flat_map(|part| part.events());
        let event = match kind {
            Some(kind) => kind.events().iter().find(|event| event.name == name),
            None => every().find(|event| event.name == name),
        };
        let Some(event) = event else {
            let known: Vec<_> = kind.map_or_else(|| every().collect(), |kind| kind.events().iter().collect());
            let own = elsewhere(name).map(|(own, _)| own).filter(|own| known.iter().any(|event| event.name == *own));
            let near = match own {
                Some(own) => format!(". It is called '{own}'"),
                None => hint(name, known.iter().map(|event| event.name)),
            };
            let near = match &known[..] {
                [] => ". It has no events".into(),
                _ if near.is_empty() => format!(". It has {}", known.iter().map(|event| event.name).collect::<Vec<_>>().join(", ")),
                _ => near,
            };
            let who = kind.map_or("No part".into(), |kind| format!("'{}'", kind.name));
            self.wrong(id, format!("{who} has {}'{name}'{near}", if kind.is_some() { "no " } else { "" }));
            return true;
        };
        let example = if event.says.is_empty() { "add()" } else { "rename(value)" };
        match value {
            Some(value) if self.ast.nodes[value].kind == N::Call => {}
            Some(value) => {
                let named = self.ast.nodes[value].kind == N::Name;
                let call = if named { format!("{}()", self.text(value)) } else { example.into() };
                self.wrong(value, format!("'{name}' takes a call, as in '{name}: {call}'"));
            }
            None => self.wrong(id, format!("'{name}' takes a call, as in '{name}: {example}'")),
        }
        true
    }

    fn property(
        &mut self,
        id: NodeId,
        name: &str,
        kind: Option<&'static Part>,
    ) -> Option<&'static Property> {
        let found = match kind {
            Some(kind) => kind.named(name),
            None => {
                let mut all = parts().flat_map(Part::writable);
                let names = || {
                    parts()
                        .flat_map(Part::writable)
                        .map(|property| property.name)
                };
                let property = all.find(|property| property.name == name);
                property.ok_or_else(|| {
                    format!("Unknown property '{name}'{}", hint(name, names()))
                })
            }
        };
        found.map_err(|message| self.wrong(id, message)).ok()
    }

    fn entry(&mut self, id: NodeId, kind: Option<&'static Part>) {
        let node = &self.ast.nodes[id];
        let own = node
            .name
            .and_then(|name| name.text(self.ast.source()))
            .unwrap_or_default();
        match node.kind {
            N::Annotation => {}
            N::Property | N::Computed => {
                let name = match node.children.first() {
                    Some(&path) if self.ast.nodes[path].kind == N::Path => self.text(path).into(),
                    _ => spoken(own),
                };
                if self.event(id, &name, node.children.last().copied(), kind) {
                    return;
                }
                if let (Some(property), Some(&value)) =
                    (self.property(id, &name, kind), node.children.last())
                {
                    self.value(value, property);
                }
            }
            N::Flag if self.event(id, own, None, kind) => {}
            N::Flag => {
                if self
                    .property(id, own, kind)
                    .is_some_and(|property| property.ty != "bool")
                {
                    self.wrong(id, format!("'{own}' requires a value: '{own}: ...'"));
                }
            }
            N::Construction => {
                if let Some(kind) = kind.filter(|kind| !kind.holds && kind.name != "include") {
                    self.wrong(
                        id,
                        format!(
                            "'{}' can't contain other elements. Use a 'group'",
                            kind.name
                        ),
                    );
                }
                self.part(id);
            }
            N::Spread => node.children.iter().for_each(|&style| self.style(style, kind)),
            N::If => {
                if let Some((&condition, branches)) = node.children.split_first() {
                    self.reads(condition);
                    branches.iter().for_each(|&branch| self.entry(branch, kind));
                }
            }
            N::For => {
                if let [pattern, .., over, what] = node.children[..] {
                    self.reads(over);
                    let held = self.names.len();
                    let words = self.ast.tokens_in(self.ast.nodes[pattern].span).iter();
                    let words = words.filter(|token| token.kind == K::Word);
                    self.names
                        .extend(words.filter_map(|token| token.span.text(self.ast.source())));
                    self.entry(what, kind);
                    self.names.truncate(held);
                }
            }
            N::Body => self.body(id, kind),
            N::Handler => self.wrong(id, NO_HANDLER),
            N::Binding => self.wrong(id, NO_BINDING),
            _ => match kind {
                Some(kind) => match kind.primary() {
                    Some(property) => self.value(id, property),
                    None => self.wrong(
                        id,
                        format!("Missing property name before '{}'", kind.name),
                    ),
                },
                None => self.wrong(id, "Expected a property name before the value"),
            },
        }
    }

    /// The value of a property. What only the game knows is looked at when the game runs.
    fn value(&mut self, id: NodeId, property: &'static Property) {
        let node = &self.ast.nodes[id];
        let text = self.text(id);
        match node.kind {
            N::Construction => {
                self.wrong(id, format!("'{}' requires a value, not an element", property.name))
            }
            N::Group => node
                .children
                .iter()
                .for_each(|&inner| self.value(inner, property)),
            N::Conditional | N::If => {
                if let Some((&condition, arms)) = node.children.split_first() {
                    self.reads(condition);
                    if arms.len() == 1 {
                        self.wrong(id, NO_ELSE);
                    }
                    arms.iter().for_each(|&arm| self.value(arm, property));
                }
            }
            N::Block | N::Tail | N::Statement if node.children.len() == 1 => {
                self.value(node.children[0], property)
            }
            N::Name if self.class.is_some() && !self.names.contains(&text) && property.words.contains(&text) => {}
            N::Name if !self.known(text) => {
                let message = match property.ty {
                    _ if !property.words.is_empty() => match property.takes(text) {
                        Ok(()) => return,
                        Err(message) => message,
                    },
                    "text" => property.no_text(text),
                    "color" => property.no_color(),
                    _ => format!("Unknown name '{text}'"),
                };
                self.wrong(id, message);
            }
            N::Binary if node.operator.and_then(|op| op.text(self.ast.source())) == Some("??") => {
                self.reads(node.children[0]);
                self.value(node.children[1], property);
            }
            N::List if property.ty == "list" => {
                for &item in &node.children {
                    let name = self.text(item);
                    if self.ast.nodes[item].kind == N::Name && !self.known(name) {
                        self.wrong(item, format!("Expected text in quotes: \"{name}\""));
                    } else {
                        self.reads(item);
                    }
                }
            }
            N::Literal | N::Tuple | N::List => {
                self.written(id, property);
                node.children.iter().for_each(|&child| self.reads(child));
            }
            _ => self.reads(id),
        }
    }

    /// A value that is written out.
    fn written(&mut self, id: NodeId, property: &'static Property) {
        let first = self
            .ast
            .tokens_in(self.ast.nodes[id].span)
            .iter()
            .find(|token| !token.kind.is_trivia());
        let first = first.map(|token| token.kind);
        let kind = self.ast.nodes[id].kind;
        let (tuple, several) = (kind == N::Tuple, matches!(kind, N::Tuple | N::List));
        let text = self.text(id);
        let is = |what: &str| Err(format!("'{}' must be {what}", property.name));
        let number = matches!(first, Some(K::Decimal | K::Real | K::Hex)) || !several && text.ends_with("px");
        let said = match property.ty {
            _ if text == "null" => Ok(()),
            "color" if tuple || first != Some(K::Hex) => Err(property.no_color()),
            "color" if !matches!(text.replace('_', "").len(), 8 | 10) => {
                Err("A color must have 6 digits, or 8 with alpha".to_owned())
            }
            _ if !property.words.is_empty() => match crate::unquote(text) {
                Some(word) if property.words.contains(&word.as_str()) => {
                    Err(format!("Write {word} without quotes"))
                }
                _ => is(&format!("one of {}", property.words.join(", "))),
            },
            "number" if !several && first == Some(K::Measure) && text.ends_with('s') => {
                Err(format!("'{}' must be a number of seconds, for example 0.3", property.name))
            }
            "number" if several || !number => is("a number"),
            // How far it smears is a number as well.
            "bool" if property.name == "glass" && number => Ok(()),
            "bool" if !matches!(text, "true" | "false") => is("true or false"),
            "vec2"
                if !(tuple && self.ast.nodes[id].children.len() == 2 || first == Some(K::Size)) =>
            {
                is("two numbers, for example (0, 0)")
            }
            "insets"
                if !(!several && number || tuple && matches!(self.ast.nodes[id].children.len(), 2 | 4)) =>
            {
                is("one number, or two or four in parentheses")
            }
            "text" if property.name == "background" && (several || first == Some(K::Hex)) => Err(NO_ART.into()),
            "text" if several || first == Some(K::Hex) => is("text"),
            "list" => is("a list, for example [\"one\", \"two\"]"),
            _ => Ok(()),
        };
        if let Err(message) = said {
            self.wrong(id, message);
        }
    }

    fn known(&self, name: &str) -> bool {
        self.names.contains(&name)
            || match self.class {
                Some(has) => name == "this" || has(name),
                None => matches!(name, "scene" | "world"),
            }
    }

    fn no_value(&mut self, id: NodeId) {
        self.wrong(id, format!("'{}' isn't supported in a layout", self.text(id)));
    }

    /// An expression that isn't written out as a value. What isn't here the layout can't work out in the game.
    fn reads(&mut self, id: NodeId) {
        if self.class.is_some() {
            // It is an expression like any other, and the compiler looks at it.
            return;
        }
        let node = &self.ast.nodes[id];
        let operator = node.operator.and_then(|operator| operator.text(self.ast.source())).unwrap_or_default();
        match node.kind {
            N::Call => {
                let Some((&callee, arguments)) = node.children.split_first() else {
                    return;
                };
                let name = self.text(callee).trim_start_matches("math.");
                if !FUNCTIONS.contains(&name) {
                    self.wrong(id, no_function(name));
                } else if name != "world.query" {
                    arguments.iter().for_each(|&argument| self.reads(argument));
                }
            }
            N::Name => {
                let name = self.text(id);
                if !self.known(name) {
                    let message = format!("Unknown name '{name}'. Access the game through 'scene', for example scene.Hero.stats.coins");
                    self.wrong(id, message);
                }
            }
            N::Literal => {
                let text = self.text(id);
                let first = self.ast.tokens_in(node.span).iter().find(|token| !token.kind.is_trivia());
                let is_measure = first.is_some_and(|token| matches!(token.kind, K::Measure | K::Version));
                if is_measure && !text.ends_with("px") {
                    self.wrong(id, format!("Units aren't supported in a layout. Use a plain number instead of '{text}'"));
                }
            }
            N::Path | N::Location | N::Flag | N::Error => {}
            // Of `label: scene.Hero.name` only the value is read.
            N::Argument | N::Property => {
                if let Some(&value) = node.children.last() {
                    self.reads(value);
                }
            }
            // `state == attack` compares with the name of a case.
            N::Binary if matches!(operator, "==" | "!=") => {
                for &side in &node.children {
                    let of = &self.ast.nodes[side];
                    let is_type = |&of: &NodeId| self.text(of).starts_with(|c: char| c.is_ascii_uppercase());
                    let case = of.name.filter(|_| of.kind == N::Member && of.children.first().is_some_and(is_type));
                    if let Some(case) = case.and_then(|case| case.text(self.ast.source())) {
                        self.wrong(side, format!("Compare with the case name only: '{case}'"));
                    } else if of.kind != N::Name {
                        self.reads(side);
                    }
                }
            }
            N::Binary if !matches!(operator, "+" | "-" | "*" | "/" | "%" | "&&" | "||" | "??") => self.no_value(id),
            N::Block if node.children.len() != 1 => self.wrong(id, "A layout can't contain statements. Use a single expression"),
            N::If if node.children.len() == 2 => self.wrong(id, NO_ELSE),
            N::Binary
            | N::Block
            | N::Body
            | N::CompareChain
            | N::Conditional
            | N::Group
            | N::Hole
            | N::If
            | N::Index
            | N::Interpolation
            | N::List
            | N::Member
            | N::Object
            | N::Statement
            | N::Tail
            | N::Tuple
            | N::Unary => node.children.iter().for_each(|&child| self.reads(child)),
            _ => self.no_value(id),
        }
    }
}
