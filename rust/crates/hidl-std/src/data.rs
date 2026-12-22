//! `core.hidl`: the data-only grammar. No expression or identifier is ever
//! evaluated. JSON lives in `json.rs`.
use super::*;
const BAD: Error = Error::Data("invalid data");
const DEPTH: usize = 48;
const FIELDS: usize = 4096;
struct Parser<'a> {
    rest: &'a str,
    count: usize,
}
impl Parser<'_> {
    fn take(&mut self, s: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(s) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn space(&mut self) {
        loop {
            self.rest = self.rest.trim_start_matches([' ', '\r', '\t', '\n']);
            if !self.take("//") {
                break;
            }
            self.rest = self.rest.split_once('\n').map_or("", |(_, rest)| rest)
        }
    }
    fn quoted(&mut self) -> Result<String> {
        let mut d = serde_json::Deserializer::from_str(self.rest).into_iter::<String>();
        let value = d.next().ok_or(BAD)?.map_err(|_| BAD)?;
        self.rest = &self.rest[d.byte_offset()..];
        Ok(value)
    }
    fn key(&mut self) -> Result<String> {
        let n = self
            .rest
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
        let (key, rest) = self.rest.split_at(n);
        if !identifier(key) {
            return Err(BAD);
        }
        self.rest = rest;
        Ok(key.to_owned())
    }
    fn number(&mut self) -> Result<V> {
        let n = self
            .rest
            .bytes()
            .take_while(|c| c.is_ascii_digit() || b"-+.eE".contains(c))
            .count();
        let (token, rest) = self.rest.split_at(n);
        self.rest = rest;
        if token == "-0" {
            return Ok(V::Int(0));
        }
        if token.contains(['.', 'e', 'E']) {
            let n = serde_json::from_str::<f64>(token).map_err(|_| BAD)?;
            if !n.is_finite() {
                return Err(BAD);
            }
            Ok(V::F64(n))
        } else {
            serde_json::from_str::<i64>(token)
                .map(V::Int)
                .map_err(|_| BAD)
        }
    }
    fn value(&mut self, h: &mut Heap, depth: usize) -> Result<V> {
        self.count += 1;
        if depth > DEPTH || self.count > ITEMS {
            return Err(SIZE);
        }
        self.space();
        if self.take("null") {
            return Ok(V::Null);
        }
        if self.take("true") {
            return Ok(V::Bool(true));
        }
        if self.take("false") {
            return Ok(V::Bool(false));
        }
        if self.rest.starts_with('"') {
            return Ok(V::Text(self.quoted()?.into()));
        }
        let array = self.take("[");
        if !array {
            if !self.take("new") {
                return self.number();
            }
            self.space();
            if !self.take("{") {
                return Err(BAD);
            }
        }
        let close = if array { "]" } else { "}" };
        let container = if array {
            V::List(h.alloc_list()?)
        } else {
            V::Object(h.alloc_object()?)
        };
        self.space();
        if self.take(close) {
            return Ok(container);
        }
        loop {
            if let V::List(l) = container {
                let v = self.value(h, depth + 1)?;
                h.push(l, v)?;
            } else {
                let fields = fields(h, &container)?;
                if fields.iter().len() >= FIELDS {
                    return Err(SIZE);
                }
                let key = self.key()?;
                self.space();
                if !self.take(":") || fields.get(&key).is_some() {
                    return Err(BAD);
                }
                let v = self.value(h, depth + 1)?;
                match container {
                    V::Object(o) => h.set_field(o, &key, v)?,
                    _ => return Err(BAD),
                }
            }
            self.space();
            if self.take(close) {
                break;
            }
            if !self.take(",") {
                return Err(BAD);
            }
            self.space();
            if self.take(close) {
                break;
            }
        }
        Ok(container)
    }
}
fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn parse(h: &mut Heap, a: &[V]) -> Result<V> {
    let mut p = Parser {
        rest: text(a, 0)?,
        count: 0,
    };
    let v = p.value(h, 0)?;
    p.space();
    if !p.rest.is_empty() {
        return Err(BAD);
    }
    Ok(v)
}
struct Writer {
    out: String,
    path: Vec<V>,
    count: usize,
}
impl Writer {
    fn write(&mut self, s: &str) -> Result<()> {
        append(&mut self.out, s)
    }
    fn quote(&mut self, s: &str) -> Result<()> {
        if s.len() > LIMIT {
            return Err(SIZE);
        }
        self.write(&serde_json::to_string(s).map_err(|_| BAD)?)
    }
    fn value(&mut self, h: &Heap, v: &V) -> Result<()> {
        self.count += 1;
        if self.path.len() > DEPTH || self.count > ITEMS {
            return Err(SIZE);
        }
        match v {
            V::Null => return self.write("null"),
            V::Bool(b) => return self.write(if *b { "true" } else { "false" }),
            V::Text(s) => return self.quote(s.as_str()),
            V::Int(n) => return self.write(&n.to_string()),
            V::F64(n) if n.is_finite() => {
                return self.write(&serde_json::to_string(n).map_err(|_| BAD)?);
            }
            V::F32(n) if n.is_finite() => {
                return self.write(&serde_json::to_string(n).map_err(|_| BAD)?);
            }
            V::Object(_) | V::Map(_) | V::List(_) => {}
            _ => return Err(BAD),
        }
        if self.path.contains(v) {
            return Err(Error::Data("cyclic data"));
        }
        self.path.push(v.clone());
        if let V::List(l) = v {
            self.write("[")?;
            for (i, item) in h.list(*l)?.iter().enumerate() {
                if i != 0 {
                    self.write(",")?
                }
                self.value(h, item)?;
            }
            self.write("]")?;
        } else {
            self.write("new {")?;
            let f = fields(h, v)?;
            if f.iter().len() > FIELDS {
                return Err(SIZE);
            }
            for (i, (key, item)) in f.iter().enumerate() {
                if i != 0 {
                    self.write(",")?
                }
                if !identifier(key.as_str()) {
                    return Err(BAD);
                }
                self.write(key.as_str())?;
                self.write(":")?;
                self.value(h, item)?;
            }
            self.write("}")?;
        }
        self.path.pop();
        Ok(())
    }
}
/// The third argument is unused: the writer only writes the HIDL form. It stays
/// so that `core.print` keeps its call.
pub(super) fn encode(h: &Heap, v: &V, _hidl: bool) -> Result<V> {
    let mut writer = Writer {
        out: String::new(),
        path: vec![],
        count: 0,
    };
    writer.value(h, v)?;
    string(writer.out)
}
pub(super) const FUNCTIONS: &[Export] = exports! {
    "hidl.parse"(source:"text")->"dynamic"=>|h,a|parse(h,a),
    "hidl.stringify"(value:"dynamic")->"text"=>|h,a|encode(h,&a[0],true),
};
