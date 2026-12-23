//! Values as people read them. What `print` writes, what `$"{value}"` puts into
//! a text and what the debugger shows all come from here, so that a value looks
//! the same everywhere. Names are written as in a script: `Item { price: 5 }`,
//! `Color.green`, `vec3(1, 0, 0)`.
use crate::{Handle, Heap, Object, Value as V};

/// Set in [`crate::Fields::variant_tag`] for class instances. The low bits are
/// the class ID. Enum tags number the variants of a module and never reach it.
pub const CLASS_TAG: u32 = 1 << 31;
/// How much `print` writes of one value, in characters, and how deep it goes.
const PRINTED: (usize, usize) = (1 << 16, 16);
/// How deep a value goes that is shown on one line.
const LINE_DEPTH: usize = 2;

/// Whether people want to see this part of an object. What the compiler and the
/// host put there, and methods, are left out.
pub fn shows(name: &str, value: &V) -> bool {
    (!name.starts_with("$hidl.") || placed(name).is_some()) && !matches!(value, V::Closure(_))
}
/// The place of what an enum case holds, which has no name.
pub fn placed(name: &str) -> Option<&str> {
    let place = name.strip_prefix("$hidl.")?;
    place.bytes().all(|b| b.is_ascii_digit()).then_some(place)
}

impl Heap {
    /// A value as a script prints it: a text without quotes, everything else as
    /// it is written. It always gives something, also for what holds itself.
    pub fn show(&self, value: &V) -> String {
        match value {
            V::Text(text) => text.as_str().to_owned(),
            _ => {
                let (room, depth) = PRINTED;
                self.shown(value, room, depth)
            }
        }
    }
    /// A value on one line of about `room` characters, texts in quotes.
    pub fn show_line(&self, value: &V, room: usize) -> String {
        self.shown(value, room, LINE_DEPTH)
    }
    fn shown(&self, value: &V, room: usize, depth: usize) -> String {
        let mut line = Line {
            heap: self,
            room,
            depth,
            out: String::new(),
            inside: Vec::new(),
        };
        line.value(value);
        line.out
    }
    /// The name of the type of an object: its class, its struct or its enum.
    /// Nothing for objects that were written without a type.
    pub fn type_shown(&self, object: Handle<Object>) -> Option<&str> {
        let fields = self.object(object).ok()?;
        let names = self.type_names();
        if let Some(shape) = fields.shape() {
            let mut cases = names.into_iter().flat_map(|names| &names.variants);
            return Some(match cases.find(|case| case.identity == shape) {
                Some(case) => &case.enum_name,
                None => shape.rsplit([':', '#', '.', '/']).next().unwrap_or(shape),
            });
        }
        let class = fields.variant_tag().filter(|tag| tag & CLASS_TAG != 0)?;
        let class = names?.classes.get((class & !CLASS_TAG) as usize)?;
        Some(&class.name)
    }
    /// The name of an object of the host that has one, such as `Hero`.
    pub fn entity_shown(&self, object: Handle<Object>) -> Option<&str> {
        let fields = self.object(object).ok()?;
        match (
            fields.shape(),
            fields.variant_tag(),
            fields.get("id"),
            fields.get("name"),
        ) {
            (None, None, Some(_), Some(V::Text(name))) => Some(name.as_str()),
            _ => None,
        }
    }
}

struct Line<'a> {
    heap: &'a Heap,
    /// About how many characters may still be written.
    room: usize,
    depth: usize,
    out: String,
    /// What the value that is written now is in.
    inside: Vec<V>,
}
impl Line<'_> {
    fn word(&mut self, word: &str) {
        self.out.push_str(word);
        self.room = self.room.saturating_sub(word.chars().count());
    }
    /// `parts` between brackets, as many as there is room for.
    fn within<'a>(
        &mut self,
        whole: &V,
        [open, close]: [&str; 2],
        parts: impl ExactSizeIterator<Item = (Option<&'a str>, &'a V)>,
    ) {
        let count = parts.len();
        if count == 0 {
            self.word(open.trim_end());
            self.word(close.trim_start());
            return;
        }
        if self.inside.len() > self.depth || self.room == 0 || self.inside.contains(whole) {
            for word in [open.trim_end(), "…", close.trim_start()] {
                self.word(word);
            }
            return;
        }
        self.inside.push(whole.clone());
        self.word(open);
        for (at, (name, value)) in parts.enumerate() {
            if at > 0 {
                self.word(", ");
            }
            if self.room == 0 {
                self.word(&format!("… {} more", count - at));
                break;
            }
            if let Some(name) = name {
                // A map is written with its keys in quotes, and so is a name
                // that is no word.
                match matches!(whole, V::Map(_)) || !word(name) {
                    true => self.word(&format!("{name:?}: ")),
                    false => self.word(&format!("{name}: ")),
                }
            }
            self.value(value);
        }
        self.word(close);
        self.inside.pop();
    }
    fn value(&mut self, value: &V) {
        let heap = self.heap;
        let word = match value {
            V::List(items) | V::Tuple(items) => {
                let brackets = if matches!(value, V::List(_)) {
                    ["[", "]"]
                } else {
                    ["(", ")"]
                };
                let items = heap.list(*items).unwrap_or_default().iter();
                return self.within(value, brackets, items.map(|item| (None, item)));
            }
            V::Map(map) => {
                let entries: Vec<_> = heap.map(*map).into_iter().flat_map(|m| m.iter()).collect();
                let entries = entries
                    .into_iter()
                    .map(|(key, item)| (Some(key.as_str()), item));
                return self.within(value, ["{ ", " }"], entries);
            }
            V::Object(object) => return self.object(value, *object),
            V::Cell(cell) => match heap.cell(*cell) {
                Ok(inner) if !matches!(inner, V::Cell(_)) => return self.value(inner),
                _ => "<cell>".into(),
            },
            V::Text(text) => {
                format!(
                    "{:?}",
                    text.as_str()
                        .chars()
                        .take(self.room.max(512))
                        .collect::<String>()
                )
            }
            _ => simple(heap, value),
        };
        self.word(&word);
    }
    fn object(&mut self, value: &V, object: Handle<Object>) {
        let heap = self.heap;
        let Ok(fields) = heap.object(object) else {
            return self.word("<stale>");
        };
        let shape = fields.shape();
        // A host handle is a sealed `#std.{kind}` object with an `id`.
        if let Some(kind) = shape.and_then(|shape| shape.strip_prefix("#std.")) {
            return self.word(&match fields.get("id") {
                Some(V::Int(id)) => format!("<{kind} #{id}>"),
                _ => format!("<{kind}>"),
            });
        }
        let entity = heap.entity_shown(object);
        // In what a script prints an entity goes by its name alone: all its
        // components would be a page.
        if let Some(name) = entity
            && self.depth > LINE_DEPTH
        {
            return self.word(&format!("entity {name}"));
        }
        let parts: Vec<_> = fields
            .iter()
            .filter(|(name, value)| shows(name.as_str(), value))
            .filter(|(name, _)| entity.is_none() || !matches!(name.as_str(), "id" | "name"))
            .map(|(name, value)| (Some(name.as_str()).filter(|n| placed(n).is_none()), value))
            .collect();
        let mut cases = heap
            .type_names()
            .into_iter()
            .flat_map(|names| &names.variants);
        if let Some(case) = shape.and_then(|shape| cases.find(|case| case.identity == shape)) {
            let name = format!("{}.{}", case.enum_name, case.case);
            return match parts.is_empty() {
                true => self.word(&name),
                false => self.within(value, [&format!("{name}("), ")"], parts.into_iter()),
            };
        }
        let open = match (entity, heap.type_shown(object)) {
            (Some(name), _) => format!("\"{name}\" {{ "),
            (None, Some(name)) => format!("{name} {{ "),
            (None, None) => "{ ".to_owned(),
        };
        self.within(value, [&open, " }"], parts.into_iter());
    }
}

fn word(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c == '_' || c.is_alphanumeric())
        && !name.is_empty()
}
/// A value without parts.
fn simple(heap: &Heap, value: &V) -> String {
    let endless = |below: bool| if below { "-Infinity" } else { "Infinity" }.to_owned();
    match value {
        V::Null => "null".into(),
        V::Bool(b) => b.to_string(),
        V::Int(n) => n.to_string(),
        V::F32(n) if n.is_infinite() => endless(*n < 0.0),
        V::F64(n) if n.is_infinite() => endless(*n < 0.0),
        V::F32(n) => n.to_string(),
        V::F64(n) => n.to_string(),
        V::Closure(_) => "<function>".into(),
        V::Coroutine(_) => "<coroutine>".into(),
        V::Task(task) => match heap.task(*task) {
            Ok(task) => format!("<Task {}:{}>", task.id.spawn_tick, task.id.spawn_seq),
            Err(_) => "<stale>".into(),
        },
        V::Buffer(buffer) => match heap.buffer(*buffer) {
            Ok(buffer) => format!("<buffer {} bytes>", buffer.bytes.len()),
            Err(_) => "<buffer>".into(),
        },
        V::Frozen(_) => "<frozen>".into(),
        V::Motion(text) => text.as_str().to_owned(),
        V::Frames(n) => format!("{n}fr"),
        V::Px(n) => format!("{n}px"),
        V::Pt(n) => format!("{n}pt"),
        V::Em(n) => format!("{n}em"),
        V::Percent(n) => format!("{n}%"),
        V::Degrees(n) => format!("{n}deg"),
        V::Milliseconds(n) => format!("{n}ms"),
        V::Seconds(n) => format!("{n}s"),
        V::Version([a, b, c]) => format!("{a}.{b}.{c}"),
        V::Vec2(_) | V::Vec3(_) | V::Vec4(_) => {
            let lanes = value.lanes().unwrap_or_default();
            format!("vec{}({})", lanes.len(), numbers(lanes))
        }
        V::Quat(q) => format!("quat({})", numbers(q.as_slice())),
        V::Mat4(m) => {
            let columns = m
                .chunks(4)
                .map(|column| format!("vec4({})", numbers(column)));
            format!("mat4({})", columns.collect::<Vec<_>>().join(", "))
        }
        V::Text(_) | V::List(_) | V::Tuple(_) | V::Map(_) | V::Object(_) | V::Cell(_) => "…".into(),
    }
}
/// Lanes as they are written in a script.
fn numbers(lanes: &[f32]) -> String {
    let parts: Vec<String> = lanes.iter().map(f32::to_string).collect();
    parts.join(", ")
}
