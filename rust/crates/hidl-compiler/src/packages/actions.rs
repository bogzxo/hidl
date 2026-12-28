//! What the player can do and which keys do it, as `actions` of a `project.hor` has it.
//!
//! The checker, the editor and the running game read it here, and so do the keys that
//! the engine's own actions have in [`ACTIONS`].
use super::{
    manifest::{fields, project},
    *,
};
use crate::gameplay::schema::{self, ACTIONS, ACTIONS_3D, KEYS, MOUSE, PAD};
use hidl_syntax::{ParseOptions, layouts::hint, parse};

/// Something a player holds down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    /// One of [`KEYS`].
    Key(&'static str),
    /// One of [`MOUSE`].
    Mouse(&'static str),
    /// One of [`PAD`].
    Pad(&'static str),
}

impl Button {
    /// `Space`, `Mouse.Left` or `Pad.A`.
    pub fn parse(text: &str) -> Option<Self> {
        let known = |names: &[&'static str], name: &str| names.iter().copied().find(|known| *known == name);
        match text.split_once('.') {
            None => known(KEYS, text).map(Self::Key),
            Some(("Mouse", name)) => known(MOUSE, name).map(Self::Mouse),
            Some(("Pad", name)) => known(PAD, name).map(Self::Pad),
            Some(_) => None,
        }
    }

    /// What is wrong with `text` if it is none.
    pub(crate) fn mistake(text: &str) -> Option<String> {
        let end = |what: &str| if what.ends_with('?') { "" } else { "." };
        Self::parse(text).is_none().then(|| Self::unknown(text)).map(|what| format!("{what}{}", end(&what)))
    }

    /// Why `text` is none, and what it may have been.
    fn unknown(text: &str) -> String {
        let (group, name, names) = match text.split_once('.') {
            Some(("Mouse", name)) => ("Mouse.", name, MOUSE),
            Some(("Pad", name)) => ("Pad.", name, PAD),
            _ => ("", text, KEYS),
        };
        let all: Vec<_> = names.iter().map(|name| format!("{group}{name}")).collect();
        let what = match group {
            "Mouse." => "The mouse has no button",
            "Pad." => "A gamepad has no button",
            _ => "There is no key",
        };
        format!("{what} '{name}'{}", hint(text, all.iter().map(String::as_str)))
    }
}

impl std::fmt::Display for Button {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Key(name) => write!(f, "{name}"),
            Self::Mouse(name) => write!(f, "Mouse.{name}"),
            Self::Pad(name) => write!(f, "Pad.{name}"),
        }
    }
}

/// What a player can do, and what has to be held for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub name: String,
    /// `[Q]` of `{ minus: [Q], plus: [E] }`, which make its axis negative.
    pub minus: Vec<Button>,
    /// The others, or all of them if there is one way only.
    pub plus: Vec<Button>,
}

/// As a `project.hor` has it, for [`action`] to read again.
impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = |buttons: &[Button]| buttons.iter().map(Button::to_string).collect::<Vec<_>>().join(", ");
        let (name, plus) = (&self.name, list(&self.plus));
        match &self.minus[..] {
            [] => write!(f, "{name}: [{plus}]"),
            minus => write!(f, "{name}: {{ minus: [{}], plus: [{plus}] }}", list(minus)),
        }
    }
}

/// The actions of a `project.hor`. What is written wrong is left out, for `hidl check` says so.
pub fn actions(source: &str) -> Vec<Action> {
    let ast = parse(source, ParseOptions::default()).ast;
    let f = File { source, path: String::new(), ast, aliased: Default::default() };
    let Some(value) = project(&f).and_then(|body| fields(&f, body).ok()?.get("actions").copied()) else {
        return Vec::new();
    };
    read(&f, value).0
}

/// One action as it stands in `actions`, such as `map: [M, Tab]`.
pub fn action(entry: &str) -> Option<Action> {
    actions(&format!("project {{ actions: {{ {entry} }} }}")).pop()
}

/// The engine's own, with the keys they have as long as the project gives them no others.
pub fn engine_actions(is_3d: bool) -> Vec<Action> {
    let none = |name: &str| Action { name: name.into(), minus: vec![], plus: vec![] };
    let all = schema::actions(is_3d);
    all.map(|(name, keys)| action(&format!("{name}: {keys}")).unwrap_or_else(|| none(name))).collect()
}

/// The actions in the value of `actions`, and the first mistake there with its place.
pub(super) fn read(f: &File<'_>, value: NodeId) -> (Vec<Action>, Option<(Span, String)>) {
    let mut found = Vec::new();
    let mut mistake = None;
    let mut wrong = |span: Span, message: String| {
        mistake.get_or_insert((span, message));
    };
    let node = &f.ast.nodes[value];
    let body = node.children.last().filter(|_| node.kind == N::Object);
    let Some(&body) = body else {
        wrong(
            node.span,
            "Actions stand here with their keys, as in `actions: { map: [M, Tab] }`. Those of the engine, such as `jump`, have some and need no entry".into(),
        );
        return (found, mistake);
    };
    let entries = match fields(f, body) {
        Ok(entries) => entries,
        Err(e) => {
            wrong(Span { start: e.start, end: e.end }, e.message);
            return (found, mistake);
        }
    };
    for (name, value) in entries {
        let node = &f.ast.nodes[value];
        let of_the_engine = ACTIONS.iter().chain(ACTIONS_3D).find(|(known, _)| *known == name);
        let two_ways = of_the_engine.is_some_and(|(_, keys)| keys.starts_with('{'));
        if of_the_engine.is_some_and(|(_, keys)| keys.is_empty()) {
            let what = if name.starts_with("pointer") { "where the pointer is" } else { "how far the mouse went" };
            wrong(node.span, format!("`{name}` is {what}, so it has no keys"));
            continue;
        }
        // `match` begins an expression, so it can't stand alone either.
        if hidl_syntax::is_reserved(&name) || name == "match" {
            wrong(node.span, format!("`{name}` is a word of the language, so no script could ask for it. Use another name, such as `{name}_it`"));
            continue;
        }
        let mut list = |id: NodeId| {
            let list = &f.ast.nodes[id];
            if list.kind != N::List {
                wrong(list.span, format!("The keys of `{name}` stand in a list, as in `[M, Pad.Y]`"));
                return vec![];
            }
            let mut buttons = Vec::new();
            for &item in &list.children {
                let span = f.ast.nodes[item].span;
                let text = span.text(f.source).unwrap_or("");
                match Button::parse(text) {
                    Some(button) => buttons.push(button),
                    None => wrong(span, Button::unknown(text)),
                }
            }
            buttons
        };
        let mut action = Action { name: name.clone(), minus: vec![], plus: vec![] };
        let sides = node.children.last().filter(|_| node.kind == N::Object);
        match sides.map(|&body| fields(f, body).ok()) {
            Some(Some(sides)) if sides.keys().eq(["minus", "plus"]) => {
                action.minus = list(sides["minus"]);
                action.plus = list(sides["plus"]);
            }
            None if !two_ways => action.plus = list(value),
            _ => {
                let message = format!("`{name}` has keys for both ways, as in `{{ minus: [A, Left], plus: [D, Right] }}`");
                wrong(node.span, message);
                continue;
            }
        }
        found.push(action);
    }
    (found, mistake)
}
