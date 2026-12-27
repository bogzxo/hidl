//! The range behind the type of what is declared, `current: int in 0 to max`: what of it is known before the program runs,
//! and how it is told.
use crate::{File, Resolution, Slot};
use hidl_syntax::{Ast, NodeId, NodeKind as N, TokenKind as K};
use std::{collections::BTreeMap, fmt::Write as _};

/// A number that stands in the source, in the unit that it is compared in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Amount {
    pub number: f64,
    /// `s` for all times, and nothing for a plain number.
    pub unit: &'static str,
}

/// The ends of a range that are known. One that is open is not there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub first: Option<Amount>,
    pub last: Option<Amount>,
    pub takes_last: bool,
}

impl Range {
    /// Whether a value lies in it, exactly. With another unit than the ends nobody knows.
    pub fn has(&self, value: Amount) -> bool {
        let fits = |end: Option<Amount>, is_fine: &dyn Fn(f64) -> bool| end.is_none_or(|end| end.unit != value.unit || is_fine(end.number));
        let is_last = |end: f64| value.number < end || self.takes_last && value.number == end;
        fits(self.first, &|end| value.number >= end) && fits(self.last, &is_last)
    }
    /// Whether no number is in it, as in `5 to 1`.
    pub fn is_empty(&self) -> bool {
        let (Some(first), Some(last)) = (self.first, self.last) else { return false };
        first.unit == last.unit && if self.takes_last { first.number > last.number } else { first.number >= last.number }
    }
}

/// The type of a number with this unit, as [`Amount`] has it.
pub fn type_of(unit: &str) -> Option<&'static str> {
    Some(match unit {
        "s" => "duration",
        "fr" => "frames",
        "deg" => "angle",
        "px" | "em" | "pt" => "length",
        "%" => "percent",
        _ => return None,
    })
}

/// The number that is written there, with a `-` or in brackets too.
pub fn amount(ast: &Ast, id: NodeId) -> Option<Amount> {
    let node = &ast.nodes[id];
    match node.kind {
        N::Group => amount(ast, *node.children.first()?),
        N::Unary if node.operator?.text(ast.source()) == Some("-") => {
            let amount = amount(ast, *node.children.first()?)?;
            Some(Amount { number: -amount.number, ..amount })
        }
        N::Literal => {
            let text = node.span.text(ast.source())?.replace('_', "");
            let plain = |number| Some(Amount { number, unit: "" });
            match ast.tokens_in(node.span).first()?.kind {
                K::Hex => plain(i64::from_str_radix(text.get(2..)?, 16).ok()? as f64),
                K::Decimal | K::Real => plain(text.parse().ok()?),
                K::Measure => {
                    let split = text.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
                    let (number, unit) = text.split_at(split);
                    let number: f64 = number.parse().ok()?;
                    let (number, unit) = match unit {
                        "ms" => (number / 1000.0, "s"),
                        "s" => (number, "s"),
                        other => (number, *["deg", "px", "em", "pt", "fr", "%"].iter().find(|unit| **unit == other)?),
                    };
                    Some(Amount { number, unit })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The number at a place, also by way of something that never has another one, `const MAX = 100;`. `target` finds what a name
/// means.
pub fn known_amount(res: &Resolution<'_>, (index, id): (usize, NodeId), target: &dyn Fn((usize, NodeId)) -> Option<Slot>) -> Option<Amount> {
    fn found(res: &Resolution<'_>, (index, id): (usize, NodeId), target: &dyn Fn((usize, NodeId)) -> Option<Slot>, left: usize) -> Option<Amount> {
        let ast = &res.files[index].ast;
        let node = &ast.nodes[id];
        let next = |place| found(res, place, target, left.checked_sub(1)?);
        amount(ast, id).or_else(|| match node.kind {
            N::Group => next((index, *node.children.first()?)),
            N::Unary if node.operator?.text(ast.source()) == Some("-") => {
                let amount = next((index, *node.children.first()?))?;
                Some(Amount { number: -amount.number, ..amount })
            }
            N::Name | N::Member => {
                let binding = res.binding(target((index, id))?);
                let (index, declared) = (binding.site.file, binding.node);
                let ast = &res.files[index].ast;
                let node = &ast.nodes[declared];
                let is_fixed = matches!(node.kind, N::Let | N::Const) && node.name.is_some();
                next((index, ast.given(declared).filter(|_| is_fixed)?))
            }
            _ => None,
        })
    }
    found(res, (index, id), target, 16)
}

/// The range at a place, if all of it is [known](known_amount).
pub fn known_in(res: &Resolution<'_>, (index, limits): (usize, NodeId)) -> Option<Range> {
    let target = |(index, id): (usize, NodeId)| {
        let reference = res.references.iter().find(|r| r.node == id && r.site.file == index)?;
        res.target(reference)
    };
    known_by(&res.files[index].ast, limits, |end| known_amount(res, (index, end), &target))
}

/// The range at `limits` as far as `number` knows its ends. `None` if one of them is only known once the program runs.
pub fn known_by(ast: &Ast, limits: NodeId, mut number: impl FnMut(NodeId) -> Option<Amount>) -> Option<Range> {
    ast.nodes[limits].operator?;
    let (first, last) = ast.ends(limits);
    let mut end = |end: Option<NodeId>| match end {
        Some(end) => number(end).map(Some),
        None => Some(None),
    };
    Some(Range { first: end(first)?, last: end(last)?, takes_last: ast.takes_last(limits) })
}

/// The range at `limits`, if its ends are written there as numbers.
pub fn known(ast: &Ast, limits: NodeId) -> Option<Range> {
    known_by(ast, limits, |end| amount(ast, end))
}

/// What the sentence about a range is made of: a text, or a value that only the running program has.
#[derive(Clone, Debug, PartialEq)]
pub enum Part<V> {
    Text(String),
    Value(V),
}

/// [`Spelled::outside`] for the range at `limits`.
pub fn outside<V: Clone>(ast: &Ast, limits: NodeId, name: &str, ends: [Option<V>; 2], value: Part<V>) -> Vec<Part<V>> {
    Spelled::of(ast, limits).outside(name, ends, value)
}

/// The same for a range that holds nothing, `'chosen' goes from 0 to items.length - 1, which is -1, so nothing fits.`
pub fn nothing_fits<V: Clone>(ast: &Ast, limits: NodeId, name: &str, ends: [Option<V>; 2], begins: Option<&str>) -> Vec<Part<V>> {
    let mut all = Spelled::of(ast, limits).told(name, ends);
    all.push(Part::Text(match begins {
        Some(begins) => format!(", so nothing fits, and it can only be {begins} then, which it begins with."),
        None => ", so nothing fits.".into(),
    }));
    all
}

/// The ends of a range as they are written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spelled {
    pub first: Option<String>,
    pub last: Option<String>,
    pub takes_last: bool,
    /// What stands behind a `const` of the same file that an end names.
    fixed: [Option<String>; 2],
}

impl Spelled {
    pub fn of(ast: &Ast, limits: NodeId) -> Self {
        let text = |end: Option<NodeId>| {
            let text = ast.nodes[end?].span.text(ast.source())?;
            Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
        };
        let (first, last) = ast.ends(limits);
        let (first, last) = (text(first), text(last));
        let fixed = [&first, &last].map(|end| {
            let is_it = |id: &NodeId| ast.nodes[*id].kind == N::Const && ast.nodes[*id].name.and_then(|name| name.text(ast.source())) == end.as_deref();
            let given = ast.given(ast.top().find(is_it)?)?;
            ast.nodes[given].span.text(ast.source()).map(str::to_owned)
        });
        Self { first, last, takes_last: ast.takes_last(limits), fixed }
    }

    fn told<V: Clone>(&self, name: &str, [first, last]: [Option<V>; 2]) -> Vec<Part<V>> {
        let mut all = vec![];
        let say = |all: &mut Vec<Part<V>>, before: String, text: &str, value: Option<V>| {
            all.push(Part::Text(format!("{before}{text}")));
            if let Some(value) = value {
                all.push(Part::Text(", which is ".into()));
                all.push(Part::Value(value));
            }
        };
        match (&self.first, &self.last) {
            (Some(from), Some(to)) => {
                let (begin, end) = if self.takes_last { ("goes from", " to ") } else { ("is at least", " and less than ") };
                say(&mut all, format!("{name} {begin} "), from, first.clone());
                let comma = if first.is_some() { "," } else { "" };
                say(&mut all, format!("{comma}{end}"), to, last);
            }
            (Some(from), None) => say(&mut all, format!("{name} is at least "), from, first),
            (None, Some(to)) => say(&mut all, format!("{name} is {} ", if self.takes_last { "at most" } else { "less than" }), to, last),
            (None, None) => all.push(Part::Text(name.to_owned())),
        }
        all
    }

    /// `'current' goes from 0 to max, which is 3, and 7 is outside of that.` The values of the ends and the one that is
    /// outside are what the caller has of them, and an end that says its number itself has none.
    pub fn outside<V: Clone>(&self, name: &str, ends: [Option<V>; 2], value: Part<V>) -> Vec<Part<V>> {
        let mut all = self.told(name, ends);
        all.push(Part::Text(", and ".into()));
        all.push(value);
        all.push(Part::Text(" is outside of that.".into()));
        all
    }
}

/// The sentence where everything in it is known.
pub fn told(parts: Vec<Part<Amount>>) -> String {
    let mut all = String::new();
    for part in parts {
        match part {
            Part::Text(text) => all.push_str(&text),
            Part::Value(Amount { number, unit }) => {
                let _ = write!(all, "{number}{unit}");
            }
        }
    }
    all
}

/// The names of the same thing that the ends of its ranges use: other fields of a struct, or the members of a class behind
/// `this.`. Whoever sets one of them may put a value outside of its range.
pub fn names_in<'a>(file: &'a File<'_>, limits: NodeId) -> Vec<&'a str> {
    let ast = &file.ast;
    let text = |span: Option<hidl_syntax::Span>| span.and_then(|span| span.text(file.source));
    let mut found = vec![];
    let mut todo = ast.nodes[limits].children.to_vec();
    while let Some(id) = todo.pop() {
        let node = &ast.nodes[id];
        match node.kind {
            N::Name => found.extend(text(node.name)),
            N::Member if node.children.first().is_some_and(|&of| text(Some(ast.nodes[of].span)) == Some("this")) => {
                found.extend(text(node.name));
                continue;
            }
            _ => {}
        }
        todo.extend(&node.children);
    }
    found
}

/// The rules of what stays: the ranges of the fields of a type and what is `invariant` in it, or the range of a variable of the
/// file or of a type alias. The first of them has the function that looks at them all.
pub fn rules(ast: &Ast, id: NodeId) -> Vec<NodeId> {
    let ranges = declared(ast, id).into_iter().filter_map(|declaration| ast.limits(declaration));
    ranges.chain(ast.rules(id, "invariant").map(|(rule, _)| rule)).collect()
}

/// The declarations whose range is one of the [`rules`], whether they have one or not.
pub(crate) fn declared(ast: &Ast, id: NodeId) -> Vec<NodeId> {
    let node = &ast.nodes[id];
    match node.kind {
        N::Let | N::Var | N::Const | N::Alias => vec![id],
        N::Class | N::Shape => {
            let is_ruled = |member: &NodeId| match ast.nodes[*member].kind {
                N::Field | N::Let | N::Var | N::Const => true,
                // One of another class is only there while the object is made.
                N::Parameter => ast.is_behaviour(id),
                _ => false,
            };
            node.children.iter().copied().filter(is_ruled).collect()
        }
        _ => vec![],
    }
}

/// The values of a component or a behaviour as a scene has them: what each begins with, and the ranges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values {
    /// By name, how it is written what they begin with.
    pub begin: BTreeMap<String, Option<String>>,
    pub ranges: Vec<(String, Spelled)>,
    /// The values whose type may be an alias of another file, with its name. See [`Values::complete`].
    pub named: Vec<(String, String)>,
}

/// A type alias as a project sees it: how the type is written that it stands for, and its range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias {
    pub ty: String,
    pub range: Option<Spelled>,
}

/// The type aliases of a file.
pub fn of_aliases(ast: &Ast) -> BTreeMap<String, Alias> {
    let of = |id: NodeId| {
        let name = ast.nodes[id].name?.text(ast.source())?.to_owned();
        let range = crate::aliases::limits_within(ast, id).map(|limits| Spelled::of(ast, limits));
        Some((name, Alias { ty: crate::aliases::within_file(ast, id)?.into_owned(), range }))
    };
    ast.top().filter(|&id| ast.nodes[id].kind == N::Alias).filter_map(of).collect()
}

/// The components and behaviours of a file that have a value with a range.
pub fn of_values(ast: &Ast) -> BTreeMap<String, Values> {
    let text = |span: Option<hidl_syntax::Span>| span.and_then(|span| span.text(ast.source())).map(|text| text.trim().to_owned());
    let owners = ast.nodes.iter().filter(|node| matches!(text(node.operator).as_deref(), Some("behaviour" | "component")));
    let mut found = BTreeMap::new();
    for owner in owners {
        let wanted = if owner.kind == N::Class { N::Parameter } else { N::Field };
        let mut values = Values::default();
        for &id in owner.children.iter().filter(|&&id| ast.nodes[id].kind == wanted) {
            let Some(name) = text(ast.nodes[id].name) else { continue };
            match crate::aliases::limits_within(ast, id) {
                Some(limits) => values.ranges.push((name.clone(), Spelled::of(ast, limits))),
                None => {
                    let ty = crate::aliases::within_file(ast, id);
                    let ty = ty.as_deref().map(|ty| ty.trim_end_matches('?').trim_end());
                    let is_name = |ty: &&str| ty.chars().all(|c| c.is_alphanumeric() || c == '_') && !crate::arguments::PLAIN.contains(ty);
                    values.named.extend(ty.filter(is_name).map(|ty| (name.clone(), ty.to_owned())));
                }
            }
            values.begin.insert(name, ast.given(id).and_then(|given| text(Some(ast.nodes[given].span))));
        }
        if let Some(name) = text(owner.name).filter(|_| !values.ranges.is_empty() || !values.named.is_empty()) {
            found.insert(name, values);
        }
    }
    found
}

impl Values {
    /// Adds the ranges that come with the type aliases of other files.
    pub fn complete(&mut self, aliases: &BTreeMap<String, Alias>) {
        for (name, ty) in std::mem::take(&mut self.named) {
            let mut ty = Some(ty);
            for _ in 0..16 {
                let Some(alias) = ty.take().and_then(|ty| aliases.get(ty.trim_end_matches('?').trim_end())) else { break };
                if let Some(range) = &alias.range {
                    self.ranges.push((name, range.clone()));
                    break;
                }
                ty = Some(alias.ty.clone());
            }
        }
    }

    /// The number that a value has: what `written` says, or else what it begins with. That may be another value of the same.
    fn number(&self, name: &str, written: &dyn Fn(&str) -> Option<String>, left: usize) -> Option<Amount> {
        let text = written(name).or_else(|| self.begin.get(name)?.clone())?;
        self.read(&text, written, left)
    }

    fn read(&self, text: &str, written: &dyn Fn(&str) -> Option<String>, left: usize) -> Option<Amount> {
        let bare = text.strip_prefix("this.").unwrap_or(text);
        if self.begin.contains_key(bare) {
            return self.number(bare, written, left.checked_sub(1)?);
        }
        let ast = hidl_syntax::parse(&format!("let it = {text};"), Default::default()).ast;
        ast.top().find_map(|id| amount(&ast, ast.given(id)?))
    }

    /// The first value that is certainly outside of its range, with the sentence about it, and the names of those that its
    /// ends ask for. `written` is what a scene says.
    pub fn outside(&self, written: &dyn Fn(&str) -> Option<String>) -> Option<(&str, String)> {
        self.ranges.iter().find_map(|(name, spelled)| {
            let value = self.number(name, written, 16)?;
            let read = |end: &Option<String>| end.as_ref().and_then(|end| self.read(end, written, 16));
            let [first, last] = &spelled.fixed;
            let (first, last) = (read(&spelled.first).or_else(|| read(first)), read(&spelled.last).or_else(|| read(last)));
            let range = Range { first, last, takes_last: spelled.takes_last };
            // An end that is only known in the game may leave nothing, and then this may be what it begins with.
            let is_known = spelled.first.is_some() == range.first.is_some() && spelled.last.is_some() == range.last.is_some();
            if range.has(value) || !is_known && written(name).is_none() {
                return None;
            }
            let own = |end: &Option<String>, amount: Option<Amount>| {
                amount.filter(|_| end.as_ref().is_some_and(|end| !end.starts_with(|c: char| c.is_ascii_digit() || c == '-')))
            };
            let ends = [own(&spelled.first, range.first), own(&spelled.last, range.last)];
            Some((name.as_str(), told(spelled.outside(&format!("'{name}'"), ends, Part::Value(value)))))
        })
    }
}
