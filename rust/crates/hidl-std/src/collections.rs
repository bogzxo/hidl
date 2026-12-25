use super::*;
use crate::support::{arity, export_opt, float, limits, present};
use std::cmp::Ordering;

fn list<'a>(h: &'a Heap, a: &[V], i: usize) -> Result<&'a [V]> {
    let V::List(k) = a[i] else {
        return Err(Error::Argument(i));
    };
    let items = h.list(k)?;
    if items.len() > ITEMS {
        return Err(SIZE);
    }
    Ok(items)
}
fn range(a: &[V], len: usize) -> Result<std::ops::Range<usize>> {
    let start = int(a, 1)? as u64;
    let end = int(a, 2)? as u64;
    if start > end || end > len as u64 {
        return Err(Error::Data("slice bounds"));
    }
    Ok(start as usize..end as usize)
}
fn split(h: &mut Heap, a: &[V]) -> Result<V> {
    let sep = text(a, 1)?;
    if sep.is_empty() {
        return Err(Error::Data("empty delimiter"));
    }
    let mut out = vec![];
    for s in text(a, 0)?.split(sep) {
        if out.len() == ITEMS {
            return Err(SIZE);
        }
        out.push(V::Text(s.into()))
    }
    Ok(V::List(h.list_from(out)?))
}
fn join(h: &mut Heap, a: &[V]) -> Result<V> {
    let mut out = String::new();
    let sep = text(a, 1)?;
    for (i, v) in list(h, a, 0)?.iter().enumerate() {
        if i > 0 {
            append(&mut out, sep)?
        }
        let V::Text(s) = v else {
            return Err(Error::Argument(0));
        };
        append(&mut out, s.as_str())?;
    }
    string(out)
}
/// Where an item is in a list, compared as `==` does.
fn place(h: &Heap, a: &[V]) -> Result<Option<usize>> {
    Ok(list(h, a, 0)?.iter().position(|item| same(item, &a[1])))
}
/// Numbers count by their value whatever their type, everything else as it is.
fn same(a: &V, b: &V) -> bool {
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}
fn number(v: &V) -> Option<f64> {
    match v {
        V::Int(n) => Some(*n as f64),
        V::F32(n) => Some(f64::from(*n)),
        V::F64(n) => Some(*n),
        _ => None,
    }
}
/// A new list, smallest first. It holds numbers alone or texts alone. What is
/// the same stays in the order it had.
fn sort(h: &mut Heap, a: &[V]) -> Result<V> {
    let mut items = list(h, a, 0)?.to_vec();
    let numbers = items.iter().all(|v| number(v).is_some_and(|n| !n.is_nan()));
    if numbers {
        items.sort_by(|a, b| match (a, b) {
            (V::Int(a), V::Int(b)) => a.cmp(b),
            _ => number(a).partial_cmp(&number(b)).unwrap_or(Ordering::Equal),
        });
    } else if items.iter().all(|v| matches!(v, V::Text(_))) {
        items.sort_by(|a, b| match (a, b) {
            (V::Text(a), V::Text(b)) => a.as_str().cmp(b.as_str()),
            _ => Ordering::Equal,
        });
    } else {
        return Err(Error::Data(
            "only numbers alone or texts alone can be sorted",
        ));
    }
    Ok(V::List(h.list_from(items)?))
}
/// The items of a list in the order of their `keys`, for `sort_by`. Those with the same key stay as they were.
fn sorted(h: &mut Heap, a: &[V]) -> Result<V> {
    let (items, keys) = (list(h, a, 0)?, list(h, a, 1)?);
    if items.len() != keys.len() {
        return Err(Error::Data("the list was changed while it was sorted"));
    }
    let fit = keys
        .iter()
        .all(|key| number(key).is_some_and(|n| !n.is_nan()))
        || keys.iter().all(|key| matches!(key, V::Text(_)))
        || keys.iter().all(|key| matches!(key, V::Bool(_)));
    if !fit {
        return Err(Error::Data(
            "`sort_by` goes by numbers alone or by texts alone",
        ));
    }
    let mut places: Vec<_> = (0..items.len()).collect();
    places.sort_by(|&a, &b| match (&keys[a], &keys[b]) {
        (V::Int(a), V::Int(b)) => a.cmp(b),
        (V::Text(a), V::Text(b)) => a.as_str().cmp(b.as_str()),
        (V::Bool(a), V::Bool(b)) => a.cmp(b),
        (a, b) => number(a).partial_cmp(&number(b)).unwrap_or(Ordering::Equal),
    });
    let out = places.into_iter().map(|at| items[at].clone()).collect();
    Ok(V::List(h.list_from(out)?))
}
/// The numbers of a list added together. It is an int if all of them are.
fn sum(h: &mut Heap, a: &[V]) -> Result<V> {
    let items = list(h, a, 0)?;
    let mut whole = Some(0i64);
    let mut all = 0.0;
    for item in items {
        all += number(item).ok_or(Error::Data("only numbers have a sum"))?;
        whole = match (whole, item) {
            (Some(sum), V::Int(n)) => Some(
                sum.checked_add(*n)
                    .ok_or(Error::Data("the sum is too large for an int"))?,
            ),
            _ => None,
        };
    }
    Ok(whole.map_or(V::F64(all), V::Int))
}
fn keys_or_values(heap: &mut Heap, a: &[V], keys: bool) -> Result<V> {
    let fields = fields(heap, &a[0])?;
    if fields.iter().len() > ITEMS {
        return Err(SIZE);
    }
    let values = fields
        .iter()
        .map(|(k, v)| if keys { V::Text(k.clone()) } else { v.clone() })
        .collect();
    Ok(V::List(heap.list_from(values)?))
}
fn update(heap: &mut Heap, a: &[V], insert: bool) -> Result<V> {
    let key = text(a, 1)?;
    let fields = fields(heap, &a[0])?;
    if fields.iter().len() > 4096 {
        return Err(SIZE);
    }
    let pairs = fields
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect::<Vec<_>>();
    let result = heap.alloc_map()?;
    for (k, v) in pairs {
        if insert || k.as_str() != key {
            heap.map_insert(result, k.as_str(), v)?;
        }
    }
    if insert {
        heap.map_insert(result, key, a[2].clone())?;
    }
    Ok(V::Map(result))
}
fn format(heap: &mut Heap, a: &[V]) -> Result<V> {
    let mut chars = text(a, 0)?.chars();
    let mut values = list(heap, a, 1)?.iter();
    let mut out = String::new();
    let bad = Error::Data("invalid format or value count");
    while let Some(c) = chars.next() {
        if matches!(c, '{' | '}') {
            match (c, chars.next()) {
                ('{', Some('}')) => {
                    match values.next().ok_or_else(|| bad.clone())? {
                        V::Text(s) => append(&mut out, s.as_str())?,
                        V::Int(n) => append(&mut out, &n.to_string())?,
                        V::F32(n) => append(&mut out, &n.to_string())?,
                        V::F64(n) => append(&mut out, &n.to_string())?,
                        V::Bool(b) => append(&mut out, if *b { "true" } else { "false" })?,
                        V::Null => append(&mut out, "null")?,
                        _ => return Err(bad),
                    }
                    continue;
                }
                (_, Some(next)) if next == c => {}
                _ => return Err(bad),
            }
        }
        append(&mut out, c.encode_utf8(&mut [0; 4]))?;
    }
    if values.next().is_some() {
        return Err(bad);
    }
    string(out)
}
/// `a[0]` with the part `a[1]` changed to `a[2]`, if it is a vector or a tuple, and `null` for everything else. Only the
/// compiler calls it, for `thing.at.x = 1` where it doesn't know what `at` is.
fn with_part(h: &mut Heap, a: &[V]) -> Result<V> {
    let name = text(a, 1)?;
    let at = match name {
        "x" | "r" => 0,
        "y" | "g" => 1,
        "z" | "b" => 2,
        "w" | "a" => 3,
        _ if a[0].lanes().is_some() || matches!(a[0], V::Tuple(_)) => {
            return Err(Error::Failed(format!(
                "Only one part is set at a time, and '{name}' is none"
            )));
        }
        _ => return Ok(V::Null),
    };
    let missing = |what: &str, count: usize| {
        let names = ["x", "y", "z", "w"][..count.min(4)].join(", ");
        Error::Failed(format!("A {what} has {names} and no other parts"))
    };
    if let V::Tuple(tuple) = &a[0] {
        let mut items = h.list(*tuple)?.to_vec();
        let count = items.len();
        *items.get_mut(at).ok_or_else(|| missing("tuple", count))? = a[2].clone();
        return Ok(V::Tuple(h.list_from(items)?));
    }
    if let V::Quat(_) = &a[0] {
        return Err(Error::Failed("A rotation is changed as a whole".into()));
    }
    let Some(lanes) = a[0].lanes() else {
        return Ok(V::Null);
    };
    let value = match &a[2] {
        V::Int(n) => *n as f32,
        V::F32(n) => *n,
        V::F64(n) => *n as f32,
        _ => return Err(Error::Failed("A part of a vector is a number".into())),
    };
    let mut lanes = lanes.to_vec();
    let count = lanes.len();
    *lanes
        .get_mut(at)
        .ok_or_else(|| missing(&format!("vec{count}"), count))? = value;
    Ok(match lanes[..] {
        [x, y] => V::Vec2([x, y]),
        [x, y, z] => V::Vec3([x, y, z]),
        _ => V::Vec4([lanes[0], lanes[1], lanes[2], lanes[3]].into()),
    })
}
/// The number with so many decimals, `2.50`. A half goes away from zero, as people round.
fn fixed(_: &mut Heap, a: &[V]) -> Result<V> {
    let value = float(a, 0)?;
    let decimals = usize::try_from(int(a, 1)?).ok().filter(|n| *n <= 15);
    let decimals = decimals.ok_or(Error::Data("a number has 0 to 15 decimals"))?;
    let mut out = format!("{value:.decimals$}");
    // `2.675` is a little less than that as a number. What its shortest form says counts.
    let shown = value.to_string();
    if let Some((_, digits)) = shown.split_once('.')
        && digits.len() == decimals + 1
        && digits.ends_with('5')
    {
        let up = format!("{shown}1").parse::<f64>().unwrap_or(value);
        out = format!("{up:.decimals$}");
    }
    if value.is_finite() && out.starts_with('-') && !out.contains(|c: char| matches!(c, '1'..='9'))
    {
        out.remove(0);
    }
    string(out)
}
/// The text with so many letters at least, filled up in front or behind.
fn pad(a: &[V], front: bool) -> Result<V> {
    arity(a, 2, 3)?;
    let value = text(a, 0)?;
    let width = usize::try_from(int(a, 1)?).unwrap_or(0);
    let fill = if present(a, 2) { text(a, 2)? } else { " " };
    let mut letters = fill.chars();
    let (Some(fill), None) = (letters.next(), letters.next()) else {
        return Err(Error::Data("a text is filled up with one letter"));
    };
    let missing = width.saturating_sub(value.chars().count());
    if missing.saturating_mul(fill.len_utf8()) > limits().text_bytes {
        return Err(SIZE);
    }
    let more: String = std::iter::repeat_n(fill, missing).collect();
    string(if front {
        more + value
    } else {
        value.to_owned() + &more
    })
}
pub(super) const PADS: &[Export] = &[
    export_opt!("text.pad_end"(value: "text", width: "int", fill: "text?") -> "text" => |_, a| pad(a, false)),
    export_opt!("text.pad_start"(value: "text", width: "int", fill: "text?") -> "text" => |_, a| pad(a, true)),
];
pub(super) const FUNCTIONS: &[Export] = exports! {
    "value.$part"(value:"dynamic",part:"text",to:"dynamic")->"dynamic"=>with_part,
    "value.len"(value:"dynamic")->"int"=>|heap,a|{
        let n=match &a[0]{
            V::Text(s)=>s.as_str().chars().count(),
            V::List(h)|V::Tuple(h)=>heap.list(*h)?.len(),
            V::Object(_)|V::Map(_)=>fields(heap,&a[0])?.iter().len(),
            _=>return Err(Error::Argument(0)),
        };
        Ok(V::Int(n as i64))
    },
    "value.typeof"(value:"dynamic")->"text"=>|_,a|{
        let name=match &a[0]{
            V::Null=>"null",V::Int(_)=>"int",V::F32(_)=>"f32",V::F64(_)=>"float",V::Text(_)=>"text",V::Bool(_)=>"bool",
            V::List(_)=>"list",V::Tuple(_)=>"tuple",V::Map(_)=>"map",V::Object(_)=>"object",V::Closure(_)=>"function",
            V::Vec2(_)=>"vec2",V::Vec3(_)=>"vec3",V::Vec4(_)=>"vec4",V::Quat(_)=>"quat",V::Mat4(_)=>"mat4",V::Frames(_)=>"frames",V::Motion(_)=>"motion",
            V::Px(_)|V::Pt(_)|V::Em(_)=>"length",V::Percent(_)=>"percent",V::Degrees(_)=>"angle",V::Milliseconds(_)|V::Seconds(_)=>"duration",V::Version(_)=>"version",V::Coroutine(_)=>"coroutine",V::Frozen(_)=>"frozen",V::Buffer(_)=>"buffer",V::Task(_)=>"task",V::Cell(_)=>return Err(Error::Argument(0))
        };
        Ok(V::Text(name.into()))
    },
    "format.render"(template:"text",values:"list")->"text"=>format,
    "text.length"(value:"text")->"int"=>|_,a|Ok(V::Int(text(a,0)?.chars().count() as i64)),
    "text.trim"(value:"text")->"text"=>|_,a|Ok(V::Text(text(a,0)?.trim().into())),
    "text.upper"(value:"text")->"text"=>|_,a|string(text(a,0)?.to_uppercase()),
    "text.lower"(value:"text")->"text"=>|_,a|string(text(a,0)?.to_lowercase()),
    "text.slice"(value:"text",start:"int",end:"int")->"text"=>|_,a|{
        let s=text(a,0)?;
        let r=range(a,s.chars().count())?;
        string(s.chars().skip(r.start).take(r.len()).collect())
    },
    "text.starts_with"(value:"text",start:"text")->"bool"=>|_,a|Ok(V::Bool(text(a,0)?.starts_with(text(a,1)?))),
    "text.ends_with"(value:"text",end:"text")->"bool"=>|_,a|Ok(V::Bool(text(a,0)?.ends_with(text(a,1)?))),
    "text.replace"(value:"text",old:"text",new:"text")->"text"=>|_,a|{
        if text(a,1)?.is_empty(){return Err(Error::Data("empty text to replace"))}
        string(text(a,0)?.replace(text(a,1)?,text(a,2)?))
    },
    "text.index_of"(value:"text",needle:"text")->"int"=>|_,a|{
        let s=text(a,0)?;
        let at=s.find(text(a,1)?).map(|at|s[..at].chars().count() as i64);
        Ok(V::Int(at.unwrap_or(-1)))
    },
    "text.int"(value:"text")->"int"=>|_,a|{
        let n=text(a,0)?.trim().parse().map_err(|_|Error::Data("no whole number in this text"))?;
        Ok(V::Int(n))
    },
    "text.float"(value:"text")->"float"=>|_,a|{
        // The parser of Rust knows `inf` and `nan` as well.
        let value=text(a,0)?.trim();
        let digits=value.trim_start_matches(['+','-']).starts_with(|c:char|c.is_ascii_digit()||c=='.');
        let n:Option<f64>=value.parse().ok().filter(|_|digits);
        Ok(V::F64(n.ok_or(Error::Data("no number in this text"))?))
    },
    "text.fixed"(value:"float",decimals:"int")->"text"=>fixed,
    "text.split"(value:"text",separator:"text")->"list<text>"=>split,
    "text.join"(items:"list",separator:"text")->"text"=>join,
    "list.slice"(value:"list",start:"int",end:"int")->"list"=>|h,a|{
        let xs=list(h,a,0)?;
        Ok(V::List(h.list_from(xs[range(a,xs.len())?].to_vec())?))
    },
    "list.concat"(left:"list",right:"list")->"list"=>|h,a|{
        let x=list(h,a,0)?;
        let y=list(h,a,1)?;
        if x.len()+y.len()>ITEMS{return Err(SIZE)}
        Ok(V::List(h.list_from([x,y].concat())?))
    },
    "list.reverse"(value:"list")->"list"=>|h,a|Ok(V::List(h.list_from(list(h,a,0)?.iter().rev().cloned().collect())?)),
    "list.index_of"(value:"list",item:"dynamic")->"int"=>|h,a|Ok(V::Int(place(h,a)?.map_or(-1,|at|at as i64))),
    "list.sort"(value:"list")->"list"=>sort,
    "list.$sorted"(value:"list",keys:"list")->"list"=>sorted,
    "list.sum"(value:"list")->"dynamic"=>sum,
    "map.keys"(value:"map")->"list<text>"=>|h,a|keys_or_values(h,a,true),
    "map.values"(value:"map")->"list"=>|h,a|keys_or_values(h,a,false),
    "map.with"(value:"map",key:"text",item:"dynamic")->"map"=>|h,a|update(h,a,true),
    "map.without"(value:"map",key:"text")->"map"=>|h,a|update(h,a,false),
};
