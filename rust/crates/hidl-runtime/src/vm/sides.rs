//! What a failed `assert` says about the two sides of a comparison.
use super::{Value as V, Vm};
use crate::show::CLASS_TAG;

/// About how many characters of a side are shown.
const SIDE: usize = 400;
/// From here on nobody sees at a glance where two lines differ.
const LONG: usize = 60;
/// About how many characters are shown of the parts that differ, and of a text on each side of the place.
const PART: usize = 120;
const AROUND: usize = 24;
/// Whatever holds itself has no end.
const DEEPEST: usize = 32;

/// A part of a value, with its name if it isn't one of a list.
type Part<'v> = (Option<&'v str>, &'v V);

impl Vm {
    /// Both sides on a line each, and behind them what those lines leave open. `contents` stands for a comparison of what two
    /// lists or two maps hold. Without it that is `==`, which asks whether both are one.
    pub(super) fn sides(&self, left: &V, right: &V, contents: bool) -> String {
        let [l, r] = [left, right].map(|side| self.heap.show_line(side, SIDE));
        let mut text = format!("\n  left:  {l}\n  right: {r}");
        let is_open = l == r || l.chars().count().max(r.chars().count()) > LONG;
        let more = match self.only_itself(left, right).filter(|_| !contents) {
            Some(why) => Some(why.to_owned()),
            None if is_open => self.difference(left, right, contents),
            None => None,
        };
        if let Some(more) = more {
            text.push_str("\n  ");
            text.push_str(&more);
        }
        text
    }

    /// Why two values can't be equal for `==`, whatever is in them.
    fn only_itself(&self, left: &V, right: &V) -> Option<&'static str> {
        let class = |value: &V| match value {
            V::Object(object) => Some(self.heap.object(*object).ok()?.variant_tag()?).filter(|tag| tag & CLASS_TAG != 0),
            _ => None,
        };
        match (left, right) {
            (V::List(_), V::List(_)) => Some("`==` asks whether both are one list, and `core.list.equal` compares what they hold"),
            (V::Map(_), V::Map(_)) => Some("`==` asks whether both are one map, and `core.map.equal` compares what they hold"),
            _ if class(left).is_some_and(|tag| class(right) == Some(tag)) => Some("An object of a class is only equal to itself"),
            _ => None,
        }
    }

    fn is_same(&self, left: &V, right: &V, contents: bool) -> bool {
        let is_same = if contents { self.heap.same(left, right, true).ok() } else { self.equal_structural(left, right).ok() };
        is_same.unwrap_or(false)
    }

    /// Where two values differ first, and what stands there on either side.
    fn difference(&self, left: &V, right: &V, contents: bool) -> Option<String> {
        let (mut at, mut l, mut r) = (String::new(), left, right);
        for _ in 0..DEEPEST {
            if let (V::Text(l), V::Text(r)) = (l, r) {
                return texts(&at, l.as_str(), r.as_str());
            }
            let Some((ours, theirs)) = self.parts(l).zip(self.parts(r)) else { break };
            let other = |parts: &[Part<'_>], place: usize, name: Option<&str>| match name {
                Some(name) => parts.iter().position(|part| part.0 == Some(name)),
                None => Some(place).filter(|&place| place < parts.len()),
            };
            let only = |mine: &[Part<'_>], others: &[Part<'_>], side: &str| {
                let missing = |&(place, part): &(usize, &Part<'_>)| other(others, place, part.0).is_none();
                let (place, part) = mine.iter().enumerate().find(missing)?;
                let (at, value) = (within(&at, l, place, part.0), self.heap.show_line(part.1, PART));
                Some(format!("They differ at {at}, which only the {side} one has, {value}"))
            };
            let pairs = ours.iter().enumerate().filter_map(|(place, part)| Some((place, part, theirs[other(&theirs, place, part.0)?].1)));
            let Some((place, part, their)) = pairs.into_iter().find(|(_, part, their)| !self.is_same(part.1, their, contents)) else {
                return only(&ours, &theirs, "left").or_else(|| only(&theirs, &ours, "right")).or_else(|| {
                    let what = format!("Both hold the same at {at}, but a list and a map are only equal to themselves");
                    Some(what).filter(|_| !at.is_empty())
                });
            };
            at = within(&at, l, place, part.0);
            (l, r) = (part.1, their);
        }
        if at.is_empty() {
            return None;
        }
        let [l, r] = [l, r].map(|side| self.heap.show_line(side, PART));
        Some(format!("They differ at {at}, {l} on the left and {r} on the right"))
    }

    /// What a value holds, if it is one that is compared part by part.
    fn parts<'v>(&'v self, value: &'v V) -> Option<Vec<Part<'v>>> {
        Some(match value {
            V::List(items) | V::Tuple(items) => self.heap.list(*items).ok()?.iter().map(|item| (None, item)).collect(),
            V::Map(map) => self.heap.map(*map).ok()?.iter().map(|(name, item)| (Some(name.as_str()), item)).collect(),
            V::Object(object) => {
                let fields = self.heap.object(*object).ok()?;
                if fields.variant_tag().is_some_and(|tag| tag & CLASS_TAG != 0) {
                    return None;
                }
                fields.iter().map(|(name, item)| (Some(name.as_str()), item)).collect()
            }
            _ => return None,
        })
    }
}

/// The place of a part, as a script would write it behind the value.
fn within(at: &str, whole: &V, place: usize, name: Option<&str>) -> String {
    match name {
        None => format!("{at}[{place}]"),
        Some(name) if matches!(whole, V::Map(_)) => format!("{at}[{name:?}]"),
        Some(name) if at.is_empty() => name.to_owned(),
        Some(name) => format!("{at}.{name}"),
    }
}

fn texts(at: &str, left: &str, right: &str) -> Option<String> {
    let (l, r): (Vec<char>, Vec<char>) = (left.chars().collect(), right.chars().collect());
    let same = l.iter().zip(&r).take_while(|(l, r)| l == r).count();
    let around = |all: &[char], from: usize| {
        let (from, to) = (from.saturating_sub(AROUND), (from + AROUND).min(all.len()));
        let cut = |is_cut: bool| if is_cut { "…" } else { "" };
        format!("{}{:?}{}", cut(from > 0), all[from..to].iter().collect::<String>(), cut(to < all.len()))
    };
    let at = format!("{at}[{same}]");
    match (l.len() == same, r.len() == same) {
        (true, true) => None,
        (true, false) => Some(format!("They differ at {at}, where the left text ends and the right one goes on, {}", around(&r, same))),
        (false, true) => Some(format!("They differ at {at}, where the right text ends and the left one goes on, {}", around(&l, same))),
        (false, false) => Some(format!("They differ at {at}, {} on the left and {} on the right", around(&l, same), around(&r, same))),
    }
}
