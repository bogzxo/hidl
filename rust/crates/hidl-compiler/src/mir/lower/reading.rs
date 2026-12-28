//! Data from outside in the types of the program, as in `let save: Save = json.parse(text)`.
//!
//! It happens in two steps. The library goes through the data with a description of the type, so that a mistake is told
//! with its place, and gives values that are right except for structs and enums. Those are made here, because the
//! default values of a struct are code.
use super::{variants::Variant, *};
use crate::{library, shapes::Field, types::Unit};
use std::collections::VecDeque;
use std::fmt::Write;

/// What reads data, and whether it gives `null` instead of a fault.
const READS: [(&str, bool); 7] = [
    ("csv.parse", false),
    ("json.parse", false),
    ("json.read_file", false),
    ("json.try_parse", true),
    ("http.response_json", false),
    ("toml.parse", false),
    ("toml.try_parse", true),
];

/// The engine's function, which reads what `save` kept.
const LOAD: (&str, bool) = ("load", true);

/// A type that data can be read into.
#[derive(Clone)]
pub(super) enum Wanted {
    Any,
    /// With the word the library has for it.
    One(&'static str),
    Optional(Box<Wanted>),
    List(Box<Wanted>),
    Map(Box<Wanted>),
    Tuple(Vec<Wanted>),
    /// The key of a struct or an enum in [`Reading`].
    Made(String),
}
impl Wanted {
    /// Whether the library gives the finished value.
    fn finished(&self) -> bool {
        match self {
            Self::Any | Self::One(_) => true,
            Self::Optional(of) | Self::List(of) | Self::Map(of) => of.finished(),
            Self::Tuple(all) => all.iter().all(Self::finished),
            Self::Made(_) => false,
        }
    }
}

enum Made {
    Struct {
        record: u32,
        fields: Vec<Wanted>,
    },
    Enum {
        site: Site,
        cases: Vec<(Variant, Vec<Wanted>)>,
    },
}

/// The structs and enums that data is read into.
#[derive(Default)]
pub(super) struct Reading {
    made: BTreeMap<String, Made>,
    readers: BTreeMap<String, FnId>,
    /// Those without a body yet.
    open: VecDeque<(FnId, String)>,
}

/// The types behind the parameters of a generic struct.
type Given = BTreeMap<String, Wanted>;
/// Why a type can't be read.
type Said<T> = std::result::Result<T, String>;

/// A range for the library: the first number, the last one, and whether that may be reached.
fn spelled(range: crate::limits::Range) -> String {
    let end = |end: Option<crate::limits::Amount>| end.map_or("null".into(), |end| end.number.to_string());
    format!("[{},{},{}]", end(range.first), end(range.last), range.takes_last)
}

/// The parts of `text, list<int>`.
fn split(text: &str) -> Vec<&str> {
    let (mut depth, mut from, mut parts) = (0, 0, vec![]);
    for (at, c) in text.char_indices() {
        match c {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(text[from..].trim());
    parts.retain(|part| !part.is_empty());
    parts
}

impl Context<'_, '_> {
    /// The type written as `text` in a file.
    fn wanted(&mut self, file: usize, text: &str, given: &Given) -> Said<Wanted> {
        let text = text.trim();
        if let Some(of) = text.strip_suffix('?') {
            return Ok(match self.wanted(file, of, given)? {
                of @ (Wanted::Any | Wanted::Optional(_)) => of,
                of => Wanted::Optional(of.into()),
            });
        }
        if let Some(of) = text.strip_prefix('(').and_then(|of| of.strip_suffix(')')) {
            let all = split(of).into_iter().map(|of| self.wanted(file, of, given));
            return all.collect::<Said<_>>().map(Wanted::Tuple);
        }
        let (name, args) = match text.split_once('<') {
            Some((name, args)) => (name.trim(), split(args.strip_suffix('>').unwrap_or(args))),
            None => (text, vec![]),
        };
        match (name, &args[..]) {
            ("list", []) => return Ok(Wanted::List(Wanted::Any.into())),
            ("map", []) => return Ok(Wanted::Map(Wanted::Any.into())),
            ("list", [of]) => return Ok(Wanted::List(self.wanted(file, of, given)?.into())),
            ("map", ["text", of]) => return Ok(Wanted::Map(self.wanted(file, of, given)?.into())),
            ("map", _) => {
                return Err("the names in the data are texts, so it is a `map<text, …>`".into());
            }
            _ => {}
        }
        if let Some(of) = given.get(name) {
            return Ok(of.clone());
        }
        let res = self.res;
        let binding = res.file_scopes[file]
            .get(name)
            .map(|slot| res.binding(slot));
        if let Some(binding) = binding {
            let source = &res.files[binding.site.file];
            match source.ast.nodes[binding.node].kind {
                N::Shape => {
                    return self.wanted_struct(file, binding.site, binding.node, &args, given);
                }
                N::Enum | N::Union => {
                    return self.wanted_enum(file, binding.site.file, binding.node, &args, given);
                }
                N::Class => {
                    return Err(format!("{name} is a class, and data only becomes a struct"));
                }
                N::Interface => {
                    return Err(format!(
                        "{name} is an interface, and data only becomes a struct"
                    ));
                }
                _ => {}
            }
        }
        Ok(Wanted::One(match name {
            "dynamic" => return Ok(Wanted::Any),
            "bool" => "bool",
            "int" => "int",
            "u8" | "byte" => "u8",
            "f32" => "f32",
            "float" | "f64" | "number" => "float",
            "text" | "str" => "text",
            "vec2" | "Vec2" => "vec2",
            "vec3" | "Vec3" => "vec3",
            "vec4" | "Vec4" => "vec4",
            "quat" => "quat",
            "mat4" => "mat4",
            _ => match Unit::parse(name) {
                Some(Unit::Length) => "length",
                Some(Unit::Px) => "px",
                Some(Unit::Pt) => "pt",
                Some(Unit::Em) => "em",
                Some(Unit::Percent) => "percent",
                Some(Unit::Deg) => "angle",
                Some(Unit::Frames) => "frames",
                Some(Unit::Ms | Unit::Seconds) => "duration",
                None => return Err(format!("data can't become a `{text}`")),
            },
        }))
    }

    /// What the parameters of a generic type stand for.
    fn given(
        &mut self,
        from: usize,
        file: usize,
        node: NodeId,
        args: &[&str],
        given: &Given,
    ) -> Said<(Given, String)> {
        let source = &self.res.files[file];
        let nodes = &source.ast.nodes;
        let of = nodes[node]
            .children
            .iter()
            .filter(|&&id| nodes[id].kind == N::TypeParameter);
        let names: Vec<_> = of
            .filter_map(|&id| nodes[id].name?.text(source.source))
            .collect();
        let mut out = Given::new();
        let mut key = String::new();
        for (at, name) in names.into_iter().enumerate() {
            let of = match args.get(at) {
                Some(of) => self.wanted(from, of, given)?,
                None => Wanted::Any,
            };
            self.describe(&of, &mut |made| made.to_owned(), &mut key);
            out.insert(name.into(), of);
        }
        Ok((out, key))
    }

    fn wanted_struct(
        &mut self,
        from: usize,
        site: Site,
        node: NodeId,
        args: &[&str],
        given: &Given,
    ) -> Said<Wanted> {
        let (given, key) = self.given(from, site.file, node, args, given)?;
        let shapes = self.shapes;
        let Some(record) = shapes.shapes.iter().position(|shape| shape.site == site) else {
            return Err("this struct isn't known here".into());
        };
        let key = format!("{record}<{key}>");
        if !self.reading.made.contains_key(&key) {
            let record = record as u32;
            self.reading.made.insert(
                key.clone(),
                Made::Struct {
                    record,
                    fields: vec![],
                },
            );
            let shape = &shapes.shapes[record as usize];
            let of = |field: &Field| {
                let read = self.wanted(site.file, &field.ty, &given);
                read.map_err(|why| {
                    format!("'{}' of {} can't be read: {why}", field.name, shape.name)
                })
            };
            let read: Said<Vec<_>> = shape.fields.iter().map(of).collect();
            if read.is_err() {
                self.reading.made.remove(&key);
            }
            self.reading.made.insert(
                key.clone(),
                Made::Struct {
                    record,
                    fields: read?,
                },
            );
        }
        Ok(Wanted::Made(key))
    }

    fn wanted_enum(
        &mut self,
        from: usize,
        file: usize,
        node: NodeId,
        args: &[&str],
        given: &Given,
    ) -> Said<Wanted> {
        let (given, key) = self.given(from, file, node, args, given)?;
        let key = format!("{file}:{node}<{key}>");
        let nodes = &self.res.files[file].ast.nodes;
        let site = Site {
            file,
            span: nodes[node].name.unwrap_or(nodes[node].span),
        };
        if !self.reading.made.contains_key(&key) {
            self.reading.made.insert(
                key.clone(),
                Made::Enum {
                    site,
                    cases: vec![],
                },
            );
            let source = &self.res.files[file];
            let nodes = &source.ast.nodes;
            let mut cases = vec![];
            for &case in nodes[node]
                .children
                .iter()
                .filter(|&&id| nodes[id].kind == N::Variant)
            {
                let name = nodes[case]
                    .name
                    .and_then(|name| name.text(source.source))
                    .unwrap_or_default();
                let Some(case) = self.variant_in(file, node, name) else {
                    continue;
                };
                let types = case.parameters.iter().map(|&parameter| {
                    let ty = nodes[parameter]
                        .children
                        .iter()
                        .find(|&&id| nodes[id].kind == N::Type);
                    match ty {
                        Some(&ty) => self.wanted(
                            file,
                            &crate::shapes::spelling(source, nodes[ty].span),
                            &given,
                        ),
                        None => Ok(Wanted::Any),
                    }
                });
                let types: Said<Vec<_>> = types.collect();
                if types.is_err() {
                    self.reading.made.remove(&key);
                }
                let types = types.map_err(|why| format!("'{name}' can't be read: {why}"))?;
                cases.push((case, types));
            }
            self.reading
                .made
                .insert(key.clone(), Made::Enum { site, cases });
        }
        Ok(Wanted::Made(key))
    }

    /// The type for the library, as JSON. `made` says how a struct or an enum is named.
    fn describe(&self, of: &Wanted, made: &mut impl FnMut(&str) -> String, out: &mut String) {
        let mut one = |word: &str, of: &Wanted, out: &mut String| {
            let _ = write!(out, "[\"{word}\",");
            self.describe(of, made, out);
            out.push(']');
        };
        match of {
            Wanted::Any => out.push_str("\"any\""),
            Wanted::One(word) => {
                let _ = write!(out, "\"{word}\"");
            }
            Wanted::Optional(of) => one("optional", of, out),
            Wanted::List(of) => one("list", of, out),
            Wanted::Map(of) => one("map", of, out),
            Wanted::Tuple(all) => {
                out.push_str("[\"tuple\"");
                for of in all {
                    out.push(',');
                    self.describe(of, made, out);
                }
                out.push(']');
            }
            Wanted::Made(key) => {
                let _ = write!(out, "[\"made\",\"{}\"]", made(key));
            }
        }
    }

    /// The name that a finished struct of this kind has, if the library can finish it, because it only has to have a value in
    /// each field. One that keeps what isn't known, or has rules of its own, is made by the program.
    fn finished_name(&self, record: u32, fields: &[Wanted]) -> Option<&str> {
        let shape = &self.shapes.shapes[record as usize];
        // What a type parameter stands for may take a null that the field doesn't.
        let is_plain = |(field, of): (&Field, &Wanted)| !matches!(of, Wanted::Optional(_)) || field.ty.ends_with('?');
        let is_plain = !shape.open && !self.is_checked_whole(record) && shape.fields.iter().zip(fields).all(is_plain);
        is_plain.then(|| self.module.records[record as usize].as_str())
    }

    /// The description of a type with all structs and enums in it.
    fn description(&self, of: &Wanted, from: &str, quiet: bool) -> String {
        let mut keys: Vec<String> = vec![];
        let mut number = |key: &str| {
            let at = keys
                .iter()
                .position(|known| known == key)
                .unwrap_or_else(|| {
                    keys.push(key.to_owned());
                    keys.len() - 1
                });
            at.to_string()
        };
        let mut root = String::new();
        self.describe(of, &mut number, &mut root);
        let mut all = String::new();
        let mut at = 0;
        loop {
            let Some(key) = keys.get(at).cloned() else {
                break;
            };
            let mut number = |key: &str| {
                let at = keys
                    .iter()
                    .position(|known| known == key)
                    .unwrap_or_else(|| {
                        keys.push(key.to_owned());
                        keys.len() - 1
                    });
                at.to_string()
            };
            if at > 0 {
                all.push(',');
            }
            at += 1;
            match &self.reading.made[&key] {
                Made::Struct { record, fields } => {
                    let shape = &self.shapes.shapes[*record as usize];
                    let _ = write!(all, "{{\"struct\":\"{}\",\"open\":{},", shape.name, shape.open);
                    if let Some(name) = self.finished_name(*record, fields) {
                        let _ = write!(all, "\"is\":\"{}\",", name.replace('\\', "\\\\").replace('"', "\\\""));
                    }
                    all.push_str("\"fields\":[");
                    for (i, (field, of)) in shape.fields.iter().zip(fields).enumerate() {
                        let comma = if i > 0 { "," } else { "" };
                        let _ = write!(
                            all,
                            "{comma}{{\"name\":\"{}\",\"given\":{},\"type\":",
                            field.name,
                            field.default.is_some()
                        );
                        self.describe(of, &mut number, &mut all);
                        if let Some(range) = field.range {
                            let _ = write!(all, ",\"range\":{}", spelled(range));
                        }
                        all.push('}');
                    }
                    all.push_str("]}");
                }
                Made::Enum { cases, .. } => {
                    let name = cases.first().map_or("", |(case, _)| case.of());
                    let _ = write!(all, "{{\"enum\":\"{name}\",\"cases\":[");
                    for (i, (case, types)) in cases.iter().enumerate() {
                        let comma = if i > 0 { "," } else { "" };
                        let _ = write!(all, "{comma}{{\"name\":\"{}\",\"has\":[", case.name());
                        for (i, of) in types.iter().enumerate() {
                            if i > 0 {
                                all.push(',');
                            }
                            self.describe(of, &mut number, &mut all);
                        }
                        all.push(']');
                        let ranges = case.parameters.iter().map(|&parameter| self.known_range(self.res.limits((case.file, parameter))?));
                        let ranges: Vec<_> = ranges.map(|range| range.map_or("null".into(), spelled)).collect();
                        if ranges.iter().any(|range| range != "null") {
                            let _ = write!(all, ",\"ranges\":[{}]", ranges.join(","));
                        }
                        all.push('}');
                    }
                    all.push_str("]}");
                }
            }
        }
        format!("{{\"from\":\"{from}\",\"quiet\":{quiet},\"root\":{root},\"made\":[{all}]}}")
    }

    /// The function that makes a struct or an enum of what the library gave.
    fn reader(&mut self, key: &str) -> FnId {
        if let Some(&id) = self.reading.readers.get(key) {
            return id;
        }
        let (name, file, result) = match &self.reading.made[key] {
            Made::Struct { record, .. } => {
                let shape = &self.shapes.shapes[*record as usize];
                (shape.name.clone(), shape.site.file, Type::Record(*record))
            }
            Made::Enum { site, cases } => {
                let (name, id) = cases
                    .first()
                    .map_or(("", None), |(case, _)| (case.of(), case.enum_id));
                (
                    name.to_owned(),
                    site.file,
                    id.map_or(Type::Dynamic, Type::Enum),
                )
            }
        };
        let ast = &self.res.files[file].ast;
        // Structs of one name in several files, and one with several types, are told apart for a reload.
        let same = self.reading.readers.len();
        let mut f = Function::new(
            format!("<read:{name}:{same}>"),
            Source(file as u32),
            ast.nodes[ast.root].span,
        );
        f.params.push(Type::Dynamic);
        f.result = result;
        let id = self.module.functions.push(f);
        self.known.insert(id);
        self.reading.readers.insert(key.into(), id);
        self.reading.open.push_back((id, key.into()));
        id
    }

    /// Write the readers that something calls, and say whether there were any.
    pub(super) fn compile_readers(&mut self) -> Result<bool> {
        let any = !self.reading.open.is_empty();
        while let Some((id, key)) = self.reading.open.pop_front() {
            let f = self.module.functions[id].clone();
            let index = f.source.0 as usize;
            let result = f.result;
            let file = &self.res.files[index];
            let mut body = Body {
                implicit: None,
                receiver_cell: None,
                cx: self,
                file,
                index,
                id,
                builder: Builder::new(f)?,
                current: Some(Block(0)),
                locals: BTreeMap::new(),
                loops: vec![],
                tries: vec![],
                homes: vec![],
                result: Some(result),
                present: BTreeMap::new(),
                held: BTreeMap::new(),
                tuples: BTreeMap::new(),
                failed: false,
                checks: Default::default(),
                sides: None,
                receivers: vec![BTreeMap::new()],
            };
            match &body.cx.reading.made[&key] {
                Made::Struct { record, fields } => {
                    let (record, fields) = (*record, fields.clone());
                    body.conversion(record, Some(&fields))?;
                }
                Made::Enum { .. } => body.read_enum(&key)?,
            }
            self.module.functions[id] = body.builder.finish()?;
        }
        Ok(any)
    }
}

impl Body<'_, '_, '_> {
    /// The value of the call `id`, read into the type that is wanted there. `skips` says that a `?.` may leave the
    /// call out, so that `null` can stand there however the call itself reads.
    pub(super) fn read_into(
        &mut self,
        id: NodeId,
        value: Value,
        expected: Option<Type>,
        skips: bool,
    ) -> Result<Value> {
        let Some((Op::CallDyn | Op::Call, args)) = self.builder.made(value) else {
            return Ok(value);
        };
        let callee = args[0];
        let read = match self.library_function(callee) {
            Some((path, _)) => READS.iter().find(|(known, _)| *known == path),
            None if self.engine_name(callee)? == Some(LOAD.0) => Some(&LOAD),
            None => self.reading_part(id, callee),
        };
        let Some(&(name, quiet)) = read else {
            return Ok(value);
        };
        let s = self.file.ast.nodes[id].span;
        let none = Given::new();
        let said = self.said(id);
        let wanted = match &said {
            Some((file, text, _)) => self.cx.wanted(*file, text, &none),
            None => self.wanted_type(expected.unwrap_or(Type::Dynamic)),
        };
        let wanted = match wanted {
            Ok(wanted) => wanted,
            Err(why) => return self.refuse(s, format!("`{name}` can't give this type, {why}.")),
        };
        if matches!(wanted, Wanted::Any) {
            return Ok(value);
        }
        if let Some((_, text, false)) =
            said.filter(|_| quiet && !matches!(wanted, Wanted::Optional(_)))
        {
            let when = if name == LOAD.0 {
                "if nothing was saved"
            } else {
                "for data that doesn't fit"
            };
            let message = format!(
                "`{name}` gives `null` {when}, so the type is `{text}?`, or a value for that case stands behind it, `?? …`."
            );
            return self.refuse(s, message);
        }
        if !quiet && !skips && !matches!(wanted, Wanted::Optional(_)) && self.has_default(id) {
            let mut message = "`??` is for a value that can be `null`, and this one can't.".to_owned();
            let other = name.replace(".parse", ".try_parse");
            if READS.iter().any(|(known, quiet)| *known == other && *quiet) {
                message += &format!(" `core.{other}` gives `null` for data that doesn't fit.");
            }
            return self.refuse(s, message);
        }
        let layout = self.cx.description(&wanted, name, quiet);
        let core = self.emit(Op::Core, &[], Type::Dynamic, s)?;
        let json = self.emit(Op::Member("json".into()), &[core], Type::Dynamic, s)?;
        let fit = self.emit(Op::Member("$fit".into()), &[json], Type::Dynamic, s)?;
        let layout = self.emit(Op::Str(layout), &[], Type::Str, s)?;
        let layout = self.coerce(layout, Type::Dynamic, s)?;
        let fitted = self.emit(Op::CallDyn, &[fit, value, layout], Type::Dynamic, s)?;
        match quiet && !matches!(wanted, Wanted::Optional(_)) {
            true => self.finish_read(fitted, &Wanted::Optional(wanted.into()), s),
            false => self.finish_read(fitted, &wanted, s),
        }
    }

    /// What reads data in the call `id` of a part of a library value, as in `answer.json()`.
    fn reading_part(&self, id: NodeId, callee: Value) -> Option<&'static (&'static str, bool)> {
        let Some(Op::Member(name)) = self.builder.op(callee) else { return None };
        let of = |path: &str| READS.iter().find(|(known, _)| *known == path);
        let parts = library::MADE.iter().flat_map(|made| made.parts);
        let mut readers = parts.filter(|part| part.name == name && part.calls().and_then(of).is_some());
        // Only the types of all files say whether it is one of these.
        readers.next()?;
        self.answers().parts.get(&(self.index, id)).and_then(|path| of(path))
    }

    /// Whether `id` stands in front of a `??`.
    fn has_default(&self, mut id: NodeId) -> bool {
        let nodes = &self.file.ast.nodes;
        while let Some((up, node)) = nodes.iter().enumerate().find(|(_, node)| node.children.contains(&id)) {
            if node.kind != N::Group {
                let is_default = node.operator.and_then(|s| s.text(self.file.source)) == Some("??");
                return node.kind == N::Binary && is_default && node.children[0] == id;
            }
            id = up;
        }
        false
    }

    /// The type somebody wrote for the value of `id`, with its file, and whether a `??` takes care of `null`.
    fn said(&self, id: NodeId) -> Option<(usize, String, bool)> {
        let mut instead = false;
        let nodes = &self.file.ast.nodes;
        let ty = |id: NodeId| {
            nodes[id]
                .children
                .iter()
                .copied()
                .find(|&id| nodes[id].kind == N::Type)
        };
        let spelled = |file: usize, id: NodeId, instead: bool| {
            let source = &self.cx.res.files[file];
            Some((
                file,
                crate::shapes::spelling(source, source.ast.nodes[id].span),
                instead,
            ))
        };
        let mut id = id;
        loop {
            let (up, node) = nodes
                .iter()
                .enumerate()
                .find(|(_, node)| node.children.contains(&id))?;
            match node.kind {
                N::Group | N::Tail | N::Conditional | N::Try | N::Block | N::Switch | N::Arm => {}
                N::Binary if node.operator.and_then(|s| s.text(self.file.source)) == Some("??") => {
                    instead = true;
                }
                N::Let | N::Var | N::Const | N::Field | N::Cast => {
                    return spelled(self.index, ty(up)?, instead);
                }
                N::Return => {
                    let mut at = up;
                    loop {
                        let (up, node) = nodes
                            .iter()
                            .enumerate()
                            .find(|(_, node)| node.children.contains(&at))?;
                        match node.kind {
                            N::Function => return spelled(self.index, ty(up)?, instead),
                            N::Lambda | N::File => return None,
                            _ => at = up,
                        }
                    }
                }
                N::Function => return spelled(self.index, ty(up)?, instead),
                N::Argument if node.name.is_none() => {
                    let (_, call) = nodes
                        .iter()
                        .enumerate()
                        .find(|(_, node)| node.children.contains(&up))?;
                    let binding = self
                        .cx
                        .res
                        .binding(self.target(*call.children.first()?).ok()?);
                    let (file, function) = (binding.site.file, binding.node);
                    let source = &self.cx.res.files[file];
                    let nodes = &source.ast.nodes;
                    if nodes[function].kind != N::Function {
                        return None;
                    }
                    let at = call.children[1..].iter().position(|&arg| arg == up)?;
                    let parameter = *classes::parameters(source, function).get(at)?;
                    let mut children = nodes[parameter].children.iter();
                    return spelled(
                        file,
                        *children.find(|&&id| nodes[id].kind == N::Type)?,
                        instead,
                    );
                }
                _ => return None,
            }
            id = up;
        }
    }

    /// The same for a type of which only this much is known.
    fn wanted_type(&mut self, ty: Type) -> Said<Wanted> {
        let none = Given::new();
        Ok(match ty {
            Type::Record(id) => {
                let shape = &self.cx.shapes.shapes[id as usize];
                let source = &self.cx.res.files[shape.site.file];
                let nodes = &source.ast.nodes;
                let mut top = nodes[source.ast.root].children.iter();
                let Some(&node) = top.find(|&&id| nodes[id].name == Some(shape.site.span)) else {
                    return Ok(Wanted::Any);
                };
                self.cx
                    .wanted_struct(shape.site.file, shape.site, node, &[], &none)?
            }
            Type::Enum(id) => {
                let mut known = self.cx.enum_ids.iter();
                let Some((&(file, node), _)) = known.find(|&(_, known)| *known == id) else {
                    return Ok(Wanted::Any);
                };
                self.cx.wanted_enum(file, file, node, &[], &none)?
            }
            Type::List(of) => Wanted::List(self.wanted_type(of.ty())?.into()),
            Type::Map(of) => Wanted::Map(self.wanted_type(of.ty())?.into()),
            Type::Product(id) => {
                let all = self.cx.module.products[id as usize].clone();
                Wanted::Tuple(
                    all.into_iter()
                        .map(|of| self.wanted_type(of))
                        .collect::<Said<_>>()?,
                )
            }
            Type::Int => Wanted::One("int"),
            Type::F32 => Wanted::One("f32"),
            Type::F64 => Wanted::One("float"),
            Type::Bool => Wanted::One("bool"),
            Type::Str => Wanted::One("text"),
            Type::Vec2 => Wanted::One("vec2"),
            Type::Vec3 => Wanted::One("vec3"),
            Type::Vec4 => Wanted::One("vec4"),
            Type::Quat => Wanted::One("quat"),
            Type::Mat4 => Wanted::One("mat4"),
            Type::Class(_) => return Err("it is a class, and data only becomes a struct".into()),
            _ => Wanted::Any,
        })
    }

    /// Make the structs and enums in what the library gave.
    pub(super) fn finish_read(&mut self, value: Value, of: &Wanted, s: Span) -> Result<Value> {
        if of.finished() {
            return Ok(value);
        }
        match of {
            Wanted::Any | Wanted::One(_) => Ok(value),
            Wanted::Made(key) => {
                let id = self.cx.reader(key);
                let result = self.cx.module.functions[id].result;
                let record = match &self.cx.reading.made[key] {
                    Made::Struct { record, fields } => self.cx.finished_name(*record, fields).map(|_| *record),
                    Made::Enum { .. } => None,
                };
                let Some(record) = record else {
                    let function = self.emit(Op::Function(id), &[], Type::Func(id), s)?;
                    return self.emit(Op::Call, &[function, value], result, s);
                };
                let done = self.builder.block();
                let out = self.builder.param(done, result)?;
                let (yes, no) = (self.builder.block(), self.builder.block());
                let is_finished = self.emit(Op::IsFinished(record), &[value], Type::Bool, s)?;
                self.branch(is_finished, yes, no, s)?;
                self.enter(yes)?;
                let finished = self.emit(Op::Guard, &[value], result, s)?;
                self.jump(done, &[finished], s)?;
                self.enter(no)?;
                let function = self.emit(Op::Function(id), &[], Type::Func(id), s)?;
                let made = self.emit(Op::Call, &[function, value], result, s)?;
                self.jump(done, &[made], s)?;
                self.enter(done)?;
                Ok(out)
            }
            Wanted::Optional(of) => {
                let done = self.builder.block();
                let result = self.builder.param(done, Type::Dynamic)?;
                let there = self.builder.block();
                let null = self.emit(Op::IsNull, &[value], Type::Bool, s)?;
                self.end(
                    Term::Branch(null, [Edge::new(done, &[value]), Edge::new(there, &[])]),
                    s,
                )?;
                self.enter(there)?;
                let value = self.finish_read(value, of, s)?;
                let value = self.coerce(value, Type::Dynamic, s)?;
                self.jump(done, &[value], s)?;
                self.enter(done)?;
                Ok(result)
            }
            Wanted::List(of) => self.each_read(value, None, of, s),
            Wanted::Map(of) => {
                let out = self.emit(Op::Map, &[], Type::Dynamic, s)?;
                self.each_read(value, Some(out), of, s)
            }
            Wanted::Tuple(all) => {
                let mut values = Args::new();
                for (at, of) in all.iter().enumerate() {
                    let at = self.emit(Op::Int(at as i64), &[], Type::Int, s)?;
                    let at = self.coerce(at, Type::Dynamic, s)?;
                    let item = self.emit(Op::Index, &[value, at], Type::Dynamic, s)?;
                    let item = self.finish_read(item, of, s)?;
                    values.push(self.coerce(item, Type::Dynamic, s)?);
                }
                let tuple = self.emit(Op::Tuple, &values, Type::Tuple, s)?;
                self.coerce(tuple, Type::Dynamic, s)
            }
        }
    }

    /// The items of a list in a new one, or the values of a map in `map`.
    fn each_read(
        &mut self,
        value: Value,
        map: Option<Value>,
        of: &Wanted,
        s: Span,
    ) -> Result<Value> {
        let (items, step) = match map {
            Some(_) => (self.emit(Op::Entries, &[value], Type::Dynamic, s)?, 2),
            None => (value, 1),
        };
        let out = match map {
            Some(map) => map,
            None => self.emit(Op::List, &[], Type::Dynamic, s)?,
        };
        let length = self.emit(Op::Member("length".into()), &[items], Type::Dynamic, s)?;
        let bound = self.coerce(length, Type::Int, s)?;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let cursor = self.builder.var(Type::Int);
        self.builder.write(self.here()?, cursor, zero)?;
        let head = self.builder.block();
        let body = self.builder.block();
        let exit = self.builder.block();
        self.jump(head, &[], s)?;
        self.current = Some(head);
        let i = self.builder.read(head, cursor)?;
        let test = self.binary("<", i, bound, s)?;
        self.branch(test, body, exit, s)?;
        self.enter(body)?;
        let step = self.emit(Op::Int(step), &[], Type::Int, s)?;
        let next = self.binary("+", i, step, s)?;
        self.builder.write(body, cursor, next)?;
        let at = self.coerce(i, Type::Dynamic, s)?;
        let mut item = self.emit(Op::Index, &[items, at], Type::Dynamic, s)?;
        let key = item;
        if map.is_some() {
            let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
            let at = self.binary("+", i, one, s)?;
            let at = self.coerce(at, Type::Dynamic, s)?;
            item = self.emit(Op::Index, &[items, at], Type::Dynamic, s)?;
        }
        let item = self.finish_read(item, of, s)?;
        let item = self.coerce(item, Type::Dynamic, s)?;
        match map {
            Some(_) => self.emit(Op::Put, &[out, key, item], Type::Unit, s)?,
            None => self.emit(Op::Push, &[out, item], Type::Unit, s)?,
        };
        self.jump(head, &[], s)?;
        self.builder.seal(head)?;
        self.enter(exit)?;
        Ok(out)
    }

    /// Which case it is stands first in the list the library gave, and what the case has behind it.
    fn read_enum(&mut self, key: &str) -> Result<()> {
        let Made::Enum { site, cases } = &self.cx.reading.made[key] else {
            return Err("an enum");
        };
        let s = site.span;
        let cases: Vec<_> = cases
            .iter()
            .map(|(case, types)| (case.make(), types.clone()))
            .collect();
        let input = self.builder.function().blocks[Block(0)].params[0];
        let place = |body: &mut Self, at: usize| {
            let at = body.emit(Op::Int(at as i64), &[], Type::Int, s)?;
            let at = body.coerce(at, Type::Dynamic, s)?;
            body.emit(Op::Index, &[input, at], Type::Dynamic, s)
        };
        let which = place(self, 0)?;
        let which = self.coerce(which, Type::Int, s)?;
        for (at, ((op, needs, ty), types)) in cases.into_iter().enumerate() {
            let number = self.emit(Op::Int(at as i64), &[], Type::Int, s)?;
            let same = self.binary("==", which, number, s)?;
            let (yes, no) = (self.builder.block(), self.builder.block());
            self.branch(same, yes, no, s)?;
            self.enter(yes)?;
            let mut values = Args::new();
            for (at, (of, needs)) in types.iter().zip(needs).enumerate() {
                let value = place(self, at + 1)?;
                let value = self.finish_read(value, of, s)?;
                values.push(self.coerce(value, needs, s)?);
            }
            let case = self.emit(op, &values, ty, s)?;
            self.ret(Some(case), s)?;
            self.enter(no)?;
        }
        self.end(Term::Trap(TrapKind::TypeCheck), s)
    }
}
