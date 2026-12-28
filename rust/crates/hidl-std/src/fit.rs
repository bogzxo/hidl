//! What `let save: Save = json.parse(text)` does with the data: it goes through it with a description of the type,
//! which the compiler hands over, and tells a mistake with its place, as in "players[2].name is missing".
//!
//! Numbers, texts, vectors, lists and maps come out finished. A struct comes out as an object with the fields that
//! are there, and an enum as a list with the number of the case and what stands behind it. The program makes the
//! rest of these, because the default values of a struct are code.
use crate::json::INVALID;
use crate::support::*;
use hidl_runtime::Text;
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;

/// So many layouts are kept. A program has one for each place where it reads data.
const KEPT: usize = 256;

thread_local! {
    /// The layouts that were read already. Reading one takes longer than going through a small message with it.
    static LAYOUTS: RefCell<BTreeMap<Box<str>, Rc<Layout>>> = const { RefCell::new(BTreeMap::new()) };
}

#[derive(Deserialize)]
struct Layout {
    /// The function of the library that read the data.
    from: String,
    /// Give `null` for what doesn't fit.
    quiet: bool,
    root: Type,
    made: Vec<Made>,
}

/// A word such as `int`, or a word with more behind it, `["list", "int"]`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Type {
    One(String),
    Of(Vec<Type>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Made {
    Struct {
        #[serde(rename = "struct")]
        name: String,
        open: bool,
        fields: Vec<Field>,
    },
    Enum {
        #[serde(rename = "enum")]
        name: String,
        cases: Vec<Case>,
    },
}

#[derive(Deserialize)]
struct Field {
    name: String,
    /// Whether it has a default value.
    given: bool,
    #[serde(rename = "type")]
    ty: Type,
    range: Option<Range>,
}

/// The first number, the last one, and whether that may be reached. An end that is open is `null`.
type Range = (Option<f64>, Option<f64>, bool);

#[derive(Deserialize)]
struct Case {
    name: String,
    has: Vec<Type>,
    /// The range of each of them, if one has a range.
    #[serde(default)]
    ranges: Vec<Option<Range>>,
}

enum Stop {
    /// The place, and what is wrong there.
    Wrong(String, String),
    Failed(Error),
}
impl<E: Into<Error>> From<E> for Stop {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}
type Fitted<T = V> = std::result::Result<T, Stop>;

fn wrong<T>(path: &str, why: impl Into<String>) -> Fitted<T> {
    Err(Stop::Wrong(path.into(), why.into()))
}

/// The number, if it isn't in the range. One with a point may miss an end by next to nothing, as everywhere.
fn outside(value: &V, (first, last, takes_last): Range) -> Option<String> {
    let (number, near, shown) = match value {
        V::Int(n) | V::Frames(n) => (*n as f64, 0.0, n.to_string()),
        V::F32(n) => (f64::from(*n), 1e-6, n.to_string()),
        V::F64(n) => (*n, 1e-6, n.to_string()),
        V::Degrees(n) => (*n, 1e-6, format!("{n}deg")),
        V::Seconds(n) => (*n, 1e-6, format!("{n}s")),
        V::Milliseconds(n) => (*n / 1000.0, 1e-6, format!("{n}ms")),
        _ => return None,
    };
    let miss = |end: f64| near * end.abs().max(1.0);
    let fits = first.is_none_or(|end| number >= end - miss(end))
        && last.is_none_or(|end| if takes_last { number <= end + miss(end) } else { number < end });
    (!fits).then_some(shown)
}

fn in_range(value: &V, range: Option<Range>, path: &str) -> Fitted<()> {
    match range.and_then(|range| Some((outside(value, range)?, goes(range)))) {
        Some((n, goes)) => wrong(path, format!("is {n}, and it {goes}")),
        None => Ok(()),
    }
}

fn goes((first, last, takes_last): Range) -> String {
    match (first, last) {
        (Some(first), Some(last)) if takes_last => format!("goes from {first} to {last}"),
        (Some(first), Some(last)) => format!("is at least {first} and less than {last}"),
        (Some(first), None) => format!("is at least {first}"),
        (None, Some(last)) => format!("is {} {last}", if takes_last { "at most" } else { "less than" }),
        (None, None) => "is a number".into(),
    }
}

/// `a list`, `an int`.
fn article(name: &str) -> String {
    let vowel =
        name.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) || name == "f32";
    format!("{} {name}", if vowel { "an" } else { "a" })
}

/// How a value is written that JSON has no form for.
fn example(word: &str) -> Option<&'static str> {
    Some(match word {
        "length" | "px" => "\"12px\"",
        "pt" => "\"12pt\"",
        "em" => "\"2em\"",
        "percent" => "\"50%\"",
        "angle" => "\"90deg\"",
        "duration" => "\"250ms\"",
        "frames" => "\"4fr\"",
        "vec2" => "[1, 2]",
        "vec3" => "[1, 2, 3]",
        "vec4" | "quat" => "[1, 2, 3, 4]",
        _ => return None,
    })
}

/// What a value of the data is.
fn kind(value: &V) -> String {
    match value {
        V::Null => "null".into(),
        V::Bool(b) => b.to_string(),
        V::Int(n) => n.to_string(),
        V::F64(n) => n.to_string(),
        V::Text(text) if text.as_str().chars().count() <= 24 => format!("{:?}", text.as_str()),
        V::Text(_) => "a text".into(),
        V::List(_) => "a list".into(),
        V::Map(_) => "a map".into(),
        _ => "something else".into(),
    }
}

/// The names as `a, b and c`.
fn listed<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<_> = names.collect();
    match names.split_last() {
        Some((last, [])) => (*last).into(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => "none".into(),
    }
}

fn is_text(ty: &Type) -> bool {
    match ty {
        Type::One(word) => word == "text",
        Type::Of(all) => matches!(&all[..], [Type::One(word), of] if word == "optional" && is_text(of)),
    }
}

/// The number or the `true` that stands in a text.
fn from_text(text: &str, word: &str) -> Option<V> {
    // `nan` and `inf` are words in a table.
    let float = || text.parse().ok().filter(|n: &f64| n.is_finite());
    match word {
        "int" => text.parse().ok().map(V::Int),
        "u8" => text.parse::<u8>().ok().map(|n| V::Int(n.into())),
        "f32" => float().map(|n| V::F32(n as f32)),
        "float" => float().map(V::F64),
        "bool" => text.to_ascii_lowercase().parse().ok().map(V::Bool),
        _ => None,
    }
}

impl Layout {
    fn read(written: &str) -> Result<Rc<Self>> {
        LAYOUTS.with_borrow_mut(|known| {
            if let Some(layout) = known.get(written) {
                return Ok(layout.clone());
            }
            let layout: Rc<Self> = Rc::new(serde_json::from_str(written).map_err(|_| INVALID)?);
            // A script that is reloaded again and again brings new ones.
            if known.len() >= KEPT {
                known.clear();
            }
            known.insert(written.into(), layout.clone());
            Ok(layout)
        })
    }
}

struct Fit<'h> {
    heap: &'h mut Heap,
    /// All the data is text, as in a CSV file, and a number stands in it as `2.5`.
    texts: bool,
    made: &'h [Made],
}

impl Fit<'_> {
    fn number(&self, index: &Type) -> Fitted<usize> {
        let Type::One(index) = index else {
            return Err(INVALID.into());
        };
        index
            .parse()
            .ok()
            .filter(|&at| at < self.made.len())
            .ok_or(INVALID.into())
    }

    fn name(&self, ty: &Type) -> String {
        let made = |index| match self.number(index).ok().map(|at| &self.made[at]) {
            Some(Made::Struct { name, .. }) => format!("a map with the fields of {name}"),
            Some(Made::Enum { name, .. }) => format!("a case of {name}"),
            None => "something else".into(),
        };
        match ty {
            Type::One(word) => match example(word) {
                Some(example) => format!("{} as in {example}", article(word)),
                None => article(word),
            },
            Type::Of(all) => match (&all[..], all.first()) {
                ([_, of], Some(Type::One(word))) if word == "made" => made(of),
                ([_, of], Some(Type::One(word))) if word == "optional" => self.name(of),
                ([_, rest @ ..], Some(Type::One(word))) if word == "tuple" => {
                    format!("a list with {} values", rest.len())
                }
                (_, Some(Type::One(word))) => article(word),
                _ => "something else".into(),
            },
        }
    }

    fn value(&mut self, value: &V, ty: &Type, path: &mut String) -> Fitted {
        let bad = |this: &Self| {
            wrong(
                path,
                format!("should be {} and is {}", this.name(ty), kind(value)),
            )
        };
        let cell = match value {
            V::Text(cell) if self.texts => Some(cell.as_str().trim()),
            _ => None,
        };
        if let (Some(cell), Type::One(word)) = (cell, ty)
            && let Some(value) = from_text(cell, word)
        {
            return Ok(value);
        }
        let word = match ty {
            Type::One(word) => return self.one(value, word).map_or_else(|| bad(self), Ok),
            Type::Of(all) => all,
        };
        let [Type::One(word), of @ ..] = &word[..] else {
            return Err(INVALID.into());
        };
        let length = path.len();
        match (word.as_str(), of, value) {
            ("optional", [_], V::Null) => Ok(V::Null),
            ("optional", [of], _) if cell == Some("") && !is_text(of) => Ok(V::Null),
            ("optional", [of], _) => self.value(value, of, path),
            ("list", [of], V::List(list)) => {
                let items = self.heap.list(*list)?.to_vec();
                let out = self.heap.alloc_list()?;
                for (at, item) in items.iter().enumerate() {
                    let _ = write!(path, "[{at}]");
                    let item = self.value(item, of, path)?;
                    path.truncate(length);
                    self.heap.push(out, item)?;
                }
                Ok(V::List(out))
            }
            ("tuple", of, V::List(list)) => {
                let items = self.heap.list(*list)?.to_vec();
                if items.len() != of.len() {
                    return wrong(
                        path,
                        format!("should have {} values and has {}", of.len(), items.len()),
                    );
                }
                let mut values = vec![];
                for (at, (item, of)) in items.iter().zip(of).enumerate() {
                    let _ = write!(path, "[{at}]");
                    values.push(self.value(item, of, path)?);
                    path.truncate(length);
                }
                Ok(V::Tuple(self.heap.list_from(values)?))
            }
            ("map", [of], V::Map(map)) => {
                let entries = self.entries(*map)?;
                let out = self.heap.alloc_map()?;
                for (key, item) in &entries {
                    let _ = write!(path, "[{:?}]", key.as_str());
                    let item = self.value(item, of, path)?;
                    path.truncate(length);
                    self.heap.map_insert(out, key.as_str(), item)?;
                }
                Ok(V::Map(out))
            }
            ("made", [index], _) => {
                let made = self.made;
                match (&made[self.number(index)?], value) {
                    (Made::Struct { fields, open, .. }, V::Map(map)) => {
                        let entries = self.entries(*map)?;
                        self.object(&entries, fields, *open, path)
                    }
                    (Made::Enum { name, cases }, _) => self.case(value, name, cases, path),
                    _ => bad(self),
                }
            }
            _ => bad(self),
        }
    }

    fn entries(&self, map: hidl_runtime::Handle<hidl_runtime::Map>) -> Fitted<Vec<(Text, V)>> {
        let fields = self.heap.map(map)?.iter();
        Ok(fields.map(|(key, value)| (key.clone(), value.clone())).collect())
    }

    fn object(
        &mut self,
        entries: &[(Text, V)],
        fields: &[Field],
        open: bool,
        path: &mut String,
    ) -> Fitted {
        let length = path.len();
        let out = self.heap.alloc_object()?;
        for field in fields {
            if length > 0 {
                path.push('.');
            }
            path.push_str(&field.name);
            let optional = matches!(&field.ty, Type::Of(all) if matches!(&all[..], [Type::One(word), _] if word == "optional"))
                || matches!(&field.ty, Type::One(word) if word == "any");
            // An empty cell says nothing, and then the field has the value it starts with.
            let says = |value: &V| !self.texts || is_text(&field.ty) || !matches!(value, V::Text(cell) if cell.as_str().trim().is_empty());
            let entry = entries.iter().find(|(key, value)| key.as_str() == field.name && (!field.given || says(value)));
            match entry {
                Some((_, value)) => {
                    let value = self.value(value, &field.ty, path)?;
                    in_range(&value, field.range, path)?;
                    self.heap.set_field(out, &field.name, value)?;
                }
                None if field.given || optional => {}
                None => return wrong(path, "is missing"),
            }
            path.truncate(length);
        }
        // `...` in a struct keeps what the others leave out.
        for (key, value) in entries.iter().filter(|_| open) {
            if fields.iter().all(|field| field.name != key.as_str()) {
                self.heap.set_field(out, key.as_str(), value.clone())?;
            }
        }
        Ok(V::Object(out))
    }

    /// `"calm"`, or `{ "circle": [2.5] }` for a case with something behind it.
    fn case(&mut self, value: &V, name: &str, cases: &[Case], path: &mut String) -> Fitted {
        let (case, has) = match value {
            V::Text(text) => (text.as_str().to_owned(), vec![]),
            V::Map(map) => match &self.entries(*map)?[..] {
                [(case, V::List(has))] => (case.as_str().to_owned(), self.heap.list(*has)?.to_vec()),
                [(case, value)] => (case.as_str().to_owned(), vec![value.clone()]),
                _ => return wrong(path, format!("should be one case of {name}")),
            },
            _ => {
                return wrong(
                    path,
                    format!("should be a case of {name} and is {}", kind(value)),
                );
            }
        };
        let Some((at, of)) = cases.iter().enumerate().find(|(_, of)| of.name == case) else {
            let known = listed(cases.iter().map(|case| case.name.as_str()));
            return wrong(path, format!("is {case:?}, and {name} only has {known}"));
        };
        if of.has.len() != has.len() {
            let values = |count| match count {
                0 => "no value".into(),
                1 => "one value".to_owned(),
                _ => format!("{count} values"),
            };
            let (has, wants) = (values(has.len()), values(of.has.len()));
            return wrong(
                path,
                format!("is {case:?} with {has}, and that case has {wants}"),
            );
        }
        let length = path.len();
        let mut out = vec![V::Int(at as i64)];
        let ranges = &of.ranges;
        for (at, (value, of)) in has.iter().zip(&of.has).enumerate() {
            let _ = write!(path, "{}{case}[{at}]", if length > 0 { "." } else { "" });
            let value = self.value(value, of, path)?;
            in_range(&value, ranges.get(at).copied().flatten(), path)?;
            out.push(value);
            path.truncate(length);
        }
        Ok(V::List(self.heap.list_from(out)?))
    }

    /// The numbers of a vector or a matrix.
    fn lanes<const N: usize>(&self, value: &V) -> Option<[f32; N]> {
        let V::List(list) = value else {
            return None;
        };
        let items = self.heap.list(*list).ok()?;
        let mut lanes = [0.0; N];
        if items.len() != N {
            return None;
        }
        for (lane, item) in lanes.iter_mut().zip(items) {
            *lane = match item {
                V::Int(n) => *n as f32,
                V::F64(n) => *n as f32,
                _ => return None,
            };
        }
        Some(lanes)
    }

    fn one(&self, value: &V, word: &str) -> Option<V> {
        let number = match value {
            V::Int(n) => Some(*n as f64),
            V::F64(n) => Some(*n),
            _ => None,
        };
        // Other programs write a whole number as `2.0` as well.
        let whole = match value {
            V::Int(n) => Some(*n),
            V::F64(n) if n.fract() == 0.0 && n.abs() < 9e15 => Some(*n as i64),
            _ => None,
        };
        let text = match value {
            V::Text(text) => Some(text.as_str()),
            _ => None,
        };
        let measure = |units: &[&str]| {
            let text = text?.trim();
            let at = text.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
            let (number, unit) = text.split_at(at);
            let number: f64 = number.trim().parse().ok().filter(|n: &f64| n.is_finite())?;
            units.contains(&unit).then_some(())?;
            Some(match unit {
                "px" => V::Px(number),
                "pt" => V::Pt(number),
                "em" => V::Em(number),
                "%" => V::Percent(number),
                "deg" => V::Degrees(number),
                "ms" => V::Milliseconds(number),
                "s" => V::Seconds(number),
                "fr" if number.fract() == 0.0 => V::Frames(number as i64),
                _ => return None,
            })
        };
        match word {
            "any" => Some(value.clone()),
            "bool" => matches!(value, V::Bool(_)).then(|| value.clone()),
            "int" => whole.map(V::Int),
            "u8" => whole.filter(|n| (0..256).contains(n)).map(V::Int),
            "f32" => number.map(|n| V::F32(n as f32)),
            "float" => number.map(V::F64),
            "text" => text.map(|_| value.clone()),
            "vec2" => self.lanes(value).map(V::Vec2),
            "vec3" => self.lanes(value).map(V::Vec3),
            "vec4" => self
                .lanes(value)
                .map(|lanes: [f32; 4]| V::Vec4(lanes.into())),
            "quat" => self
                .lanes(value)
                .map(|lanes: [f32; 4]| V::Quat(lanes.into())),
            "mat4" => self.lanes(value).map(|lanes| V::Mat4(lanes.into())),
            "length" => measure(&["px", "pt", "em", "%"]),
            "percent" => measure(&["%"]),
            "angle" => measure(&["deg"]),
            "duration" => measure(&["ms", "s"]),
            "frames" => measure(&["fr"]),
            "px" | "pt" | "em" => measure(&[word]),
            _ => None,
        }
    }
}

fn fit(h: &mut Heap, a: &[V]) -> Result<V> {
    let layout = Layout::read(text(a, 1)?)?;
    let mut path = String::new();
    let mut fit = Fit {
        heap: h,
        texts: layout.from == "csv.parse",
        made: &layout.made,
    };
    match fit.value(&a[0], &layout.root, &mut path) {
        Ok(value) => Ok(value),
        Err(Stop::Wrong(..)) if layout.quiet => Ok(V::Null),
        Err(Stop::Wrong(path, why)) => {
            let place = if path.is_empty() { "the data" } else { &path };
            Err(fail(&layout.from, format!("{place} {why}")))
        }
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// Only the compiler calls it, a script has no name with a `$`.
pub(crate) const GROUPS: &[Group] = &[(
    &[],
    &[export!("json.$fit"(value: "dynamic", layout: "text") -> "dynamic" => fit)],
)];
pub(crate) const DOCS: &[Doc] = &[];
