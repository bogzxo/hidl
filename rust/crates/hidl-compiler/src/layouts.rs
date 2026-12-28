//! A layout for a class, `layout for Notebook`, as the script that it stands for.
//!
//! Whoever loads a program calls [`scripts`] and gives the result to the compiler beside the other files. So a name in a layout
//! is a member of its class, with its type, and a mistake is found before anything runs. The script is one function that has the
//! name of the file and tells `core.ui` part by part what is there now. `layouts.main` in a script is that function.
//!
//! The text of the layout stands behind the script, in comments, with where each piece of the script comes from. [`home`] reads
//! it, so whoever shows a mistake, stops at a line or looks at a word shows the layout and never the script.
use crate::{Diagnostic, Module, Site};
use hidl_syntax::layouts::{self, Mistake, Part, Property};
use hidl_syntax::{Ast, NodeId, NodeKind as N, ParseOptions, Span, TokenKind as K, parse};
use std::collections::BTreeMap;
use std::fmt::Write;

/// What the namespace of the layouts ends in.
pub const NAMESPACE: &str = "layouts";
/// What a script begins with that was made of a layout.
const BEGINS: &str = "/*layout*/";
const MAP: &str = "\n//~ from";
const LINE: &str = "\n//~|";
const WRONG: &str = "\n//~!";

/// Whether the text is a layout for a class.
pub fn is_one(path: &str, source: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".layout.hor") && source.contains("for") && class_of(source).is_some()
}

/// Whether a script was made of a layout.
pub fn is_made(source: &str) -> bool {
    source.starts_with(BEGINS) && source.contains(MAP)
}

/// The class that a layout is for, by its first words alone.
fn class_of(source: &str) -> Option<&str> {
    let mut rest = source.trim_start_matches('\u{feff}').trim_start();
    while let Some(comment) = rest.strip_prefix("//") {
        rest = comment.split_once('\n')?.1.trim_start();
    }
    let rest = rest.strip_prefix("layout")?.strip_prefix(char::is_whitespace)?.trim_start();
    let rest = rest.strip_prefix("for")?.strip_prefix(char::is_whitespace)?.trim_start();
    let end = rest.find(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '.')).unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// The scripts of all layouts that are for a class, by the paths of the layouts. `root` is the namespace of the project, and
/// `modules` are its scripts. If it's empty the namespace of the class takes its place.
pub fn scripts(root: &str, modules: &[Module<'_>], documents: &[Module<'_>]) -> Vec<(String, String)> {
    let ours: Vec<_> = documents.iter().filter(|document| is_one(document.path, document.source)).copied().collect();
    if ours.is_empty() {
        return vec![];
    }
    let mut known = Known::default();
    for module in modules.iter().filter(|module| has_shapes(module.source)) {
        known.add(&parse(module.source, ParseOptions { retain_trivia: false }).ast);
    }
    known.scripts(root, &ours)
}

/// [`scripts`] for somebody who has read the scripts of the project already. The documents are all for a class.
pub fn scripts_of<'a>(root: &str, modules: impl Iterator<Item = &'a Ast>, documents: &[Module<'_>]) -> Vec<(String, String)> {
    let mut known = Known::default();
    modules.filter(|ast| has_shapes(ast.source())).for_each(|ast| known.add(ast));
    known.scripts(root, documents)
}

/// Whether a script may have something that a layout names.
fn has_shapes(source: &str) -> bool {
    ["class", "struct", "behaviour", "extend"].iter().any(|word| source.contains(word))
}

fn plain(path: &str) -> String {
    path.replace('\\', "/")
}

/// The function that a layout is, with its namespace, and that namespace.
fn function(root: &str, path: &str) -> Option<(String, String)> {
    let path = plain(path);
    let path = path.get(..path.len().checked_sub(".layout.hor".len())?)?;
    let within = path.rfind("layouts/").map_or_else(|| path.rsplit('/').next().unwrap_or(path), |at| &path[at + "layouts/".len()..]);
    let is_name = |part: &str| {
        !part.is_empty() && !part.starts_with(|c: char| c.is_ascii_digit()) && part.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    let mut space = if root.is_empty() { NAMESPACE.to_owned() } else { format!("{root}.{NAMESPACE}") };
    let mut parts: Vec<&str> = within.split('/').collect();
    let name = parts.pop().filter(|name| is_name(name))?;
    for part in parts {
        if !is_name(part) {
            return None;
        }
        let _ = write!(space, ".{part}");
    }
    Some((format!("{space}.{name}"), space))
}

/// A class or a struct of the project, as far as a layout needs it.
#[derive(Default)]
struct Shape {
    /// What it has, whether that can be changed, and its type if one is written there or can be seen.
    members: BTreeMap<String, (bool, String)>,
    /// Whether its fields can be changed. Those of a struct can't, somebody makes a new one.
    is_class: bool,
    bases: Vec<String>,
    space: String,
}

#[derive(Default)]
struct Known {
    shapes: BTreeMap<String, Shape>,
}

impl Known {
    fn scripts(&self, root: &str, documents: &[Module<'_>]) -> Vec<(String, String)> {
        let roots = documents.iter().map(|one| match (root, class_of(one.source).and_then(|class| self.shape(class))) {
            ("", Some(shape)) => shape.space.as_str(),
            _ => root,
        });
        let ours: Vec<_> = roots.zip(documents).collect();
        let functions: BTreeMap<String, String> = ours.iter().filter_map(|(root, one)| Some((plain(one.path), function(root, one.path)?.0))).collect();
        ours.into_iter().map(|(root, one)| (one.path.to_owned(), Writer::write(root, one, self, &functions))).collect()
    }

    fn add(&mut self, ast: &Ast) {
        let source = ast.source();
        let text = |span: Option<Span>| span.and_then(|span| span.text(source)).unwrap_or_default();
        let top = &ast.nodes[ast.root].children;
        let space = top.iter().find(|&&id| ast.nodes[id].kind == N::Namespace);
        let space = space.and_then(|&id| ast.nodes[id].children.first()).map(|&id| text(Some(ast.nodes[id].span)).to_owned());
        for &id in top {
            let node = &ast.nodes[id];
            if !matches!(node.kind, N::Class | N::Shape | N::Extend) {
                continue;
            }
            // `extend Note { … }` adds to what it names.
            let first_type = || node.children.iter().find(|&&child| ast.nodes[child].kind == N::Type);
            let name = match node.kind {
                N::Extend if node.name.is_none() => first_type().map_or("", |&of| text(Some(ast.nodes[of].span))),
                _ => text(node.name),
            };
            let shape = self.shapes.entry(name.to_owned()).or_default();
            if node.kind != N::Extend {
                shape.is_class |= node.kind == N::Class;
                shape.space = space.clone().unwrap_or_default();
                let types = node.children.iter().filter(|&&child| ast.nodes[child].kind == N::Type);
                shape.bases.extend(types.map(|&of| text(Some(ast.nodes[of].span)).to_owned()));
            }
            for &child in &node.children {
                let member = &ast.nodes[child];
                let name = text(member.name);
                let is_field = matches!(member.kind, N::Var | N::Field | N::Let | N::Const | N::Parameter);
                let is_one = is_field || matches!(member.kind, N::Function | N::Event | N::Computed);
                if name.is_empty() || !is_one || text(member.operator) == "on" {
                    continue;
                }
                if member.kind == N::Parameter && !ast.is_behaviour(id) {
                    continue;
                }
                let ty = member.children.iter().find(|&&of| ast.nodes[of].kind == N::Type);
                let ty = ty.map(|&of| text(Some(ast.nodes[of].span)).to_owned());
                let ty = ty.or_else(|| seen(ast, ast.given(child)?)).unwrap_or_default();
                let changes = matches!(member.kind, N::Var | N::Field);
                shape.members.entry(name.to_owned()).or_insert((changes, ty));
            }
        }
    }

    fn shape(&self, ty: &str) -> Option<&Shape> {
        let name = ty.trim().trim_end_matches('?');
        self.shapes.get(name.rsplit('.').next().unwrap_or(name))
    }

    /// Whether the member can be changed, and its type.
    fn member(&self, ty: &str, name: &str) -> Option<(bool, &str)> {
        let mut todo = vec![ty];
        let mut seen = 0;
        while let Some(ty) = todo.pop() {
            seen += 1;
            let Some(shape) = self.shape(ty).filter(|_| seen < 64) else { continue };
            if let Some((changes, ty)) = shape.members.get(name) {
                return Some((*changes, ty));
            }
            todo.extend(shape.bases.iter().map(String::as_str));
        }
        None
    }

    fn members<'k>(&'k self, ty: &'k str) -> Vec<&'k str> {
        let (mut todo, mut found, mut seen) = (vec![ty], vec![], 0);
        while let Some(ty) = todo.pop() {
            seen += 1;
            let Some(shape) = self.shape(ty).filter(|_| seen < 64) else { continue };
            found.extend(shape.members.keys().map(String::as_str));
            todo.extend(shape.bases.iter().map(String::as_str));
        }
        found
    }
}

/// The type of a value that shows it by itself, `Note()`, `Note { }` or a list of them.
fn seen(ast: &Ast, value: NodeId) -> Option<String> {
    let node = &ast.nodes[value];
    let first = || node.children.first().copied();
    match node.kind {
        N::Call | N::Construction => {
            let name = ast.nodes[first()?].span.text(ast.source())?;
            name.rsplit('.').next()?.starts_with(char::is_uppercase).then(|| name.to_owned())
        }
        N::List => Some(format!("list<{}>", seen(ast, first()?)?)),
        _ => None,
    }
}

/// What a list or a map holds.
fn item_of(ty: &str) -> &str {
    let ty = ty.trim().trim_end_matches('?');
    let within = |kind: &str| ty.strip_prefix(kind).and_then(|inner| inner.strip_suffix('>'));
    // No key of a map has a comma in its type.
    let held = within("map<").and_then(|inner| inner.split_once(',')).map(|(_, held)| held.trim());
    within("list<").or(held).or_else(|| ty.strip_suffix("[]")).unwrap_or_default()
}

/// A name that a `for` gives.
struct Local {
    name: String,
    ty: String,
    /// How the class has it, `app.notes[i]`, if a change of it can go there.
    place: Option<String>,
}

struct Writer<'a> {
    ast: &'a Ast,
    known: &'a Known,
    /// The functions of all layouts by their paths.
    functions: &'a BTreeMap<String, String>,
    path: String,
    class: &'a str,
    styles: BTreeMap<&'a str, NodeId>,
    locals: Vec<Local>,
    out: String,
    /// Where pieces of the script come from: their place in it, their length and their place in the layout.
    from: Vec<(usize, usize, usize)>,
    mistakes: Vec<Mistake>,
    parts: usize,
    loops: usize,
    /// How many styles are in each other.
    depth: usize,
}

/// A piece of the text that the script has in another way.
struct Edit {
    at: Span,
    text: String,
}

impl<'a> Writer<'a> {
    fn write(root: &str, document: &Module<'_>, known: &Known, functions: &BTreeMap<String, String>) -> String {
        let parsed = parse(document.source, ParseOptions { retain_trivia: true });
        let ast = &parsed.ast;
        let (class_span, class) = layouts::class_of(ast).unwrap_or_default();
        let mut mistakes: Vec<_> = parsed.errors.iter().map(|error| Mistake { span: error.span, message: error.message.clone() }).collect();
        let is_known = known.shape(class).is_some();
        if mistakes.is_empty() {
            let members = known.members(class);
            // Of a class that isn't there the compiler says so. Its members would be as many mistakes more.
            mistakes = layouts::check_for(ast, |name| !is_known || members.contains(&name));
        }
        let made = function(root, document.path);
        if made.is_none() {
            let message = "Invalid layout file name. Use only letters, digits and `_`, since `layouts/main.layout.hor` becomes `layouts.main`";
            mistakes.push(Mistake { span: class_span, message: message.into() });
        }
        let (function, space) = made.unwrap_or_else(|| ("unnamed".into(), format!("{root}.{NAMESPACE}").trim_start_matches('.').to_owned()));
        let mut writer = Writer {
            ast,
            known,
            functions,
            path: plain(document.path),
            class,
            styles: BTreeMap::new(),
            locals: vec![],
            out: String::with_capacity(document.source.len() * 4),
            from: vec![],
            mistakes,
            parts: 0,
            loops: 0,
            depth: 0,
        };
        let _ = write!(writer.out, "{BEGINS}namespace {space};");
        let own_space = known.shape(class).map(|shape| shape.space.as_str()).filter(|space| !space.is_empty());
        let spaces = own_space.into_iter().chain((!root.is_empty()).then_some(root));
        let mut used: Vec<&str> = vec![];
        for space in spaces.filter(|space| known.shapes.values().any(|shape| shape.space == **space)) {
            if !used.contains(&space) {
                let _ = write!(writer.out, "using {space};");
                used.push(space);
            }
        }
        let top = &ast.nodes[ast.root].children;
        for &id in top.iter().filter(|&&id| ast.nodes[id].kind == N::Using) {
            writer.copy(ast.nodes[id].span, vec![]);
        }
        let _ = write!(writer.out, "public func {}(app: ", function.rsplit('.').next().unwrap_or("unnamed"));
        writer.copy(class_span, vec![]);
        writer.out.push_str("){");
        if writer.mistakes.is_empty() {
            writer.whole(top);
        }
        writer.out.push('}');
        writer.end(document.source)
    }

    /// The script with the layout behind it.
    fn end(mut self, source: &str) -> String {
        self.out.push_str(MAP);
        for (at, length, from) in &self.from {
            let _ = write!(self.out, " {at}:{length}:{from}");
        }
        for Mistake { span, message } in &self.mistakes {
            let _ = write!(self.out, "{WRONG}{} {} {}", span.start, span.end, message.replace('\n', " "));
        }
        for line in source.split('\n') {
            self.out.push_str(LINE);
            self.out.push_str(line);
        }
        self.out
    }

    fn whole(&mut self, top: &[NodeId]) {
        let ast = self.ast;
        let mut design = None;
        let mut root = None;
        for &id in top {
            let node = &ast.nodes[id];
            match node.kind {
                N::Style => {
                    if let (Some(name), Some(&body)) = (self.name(id), node.children.last()) {
                        self.styles.insert(name, body);
                    }
                }
                N::Annotation if self.name(id) == Some("design") => design = Some(id),
                N::Layout => {
                    root = node.children.iter().copied().find(|&child| ast.nodes[child].kind == N::Construction);
                    design = node.children.iter().copied().find(|&child| self.name(child) == Some("design")).or(design);
                }
                _ => {}
            }
        }
        if let Some(&body) = design.and_then(|id| ast.nodes[id].children.last()) {
            self.design(body);
        }
        if let Some(root) = root {
            self.part(root);
        }
    }

    fn design(&mut self, body: NodeId) {
        for &entry in &self.ast.nodes[body].children {
            let (Some(name), Some(&value)) = (self.name(entry), self.ast.nodes[entry].children.last()) else { continue };
            let _ = write!(self.out, "core.ui.design({name:?},");
            self.value(value, layouts::design().property(name));
            self.out.push_str(");");
        }
    }

    fn name(&self, id: NodeId) -> Option<&'a str> {
        self.ast.nodes[id].name.and_then(|name| name.text(self.ast.source()))
    }

    fn text(&self, id: NodeId) -> &'a str {
        self.ast.nodes[id].span.text(self.ast.source()).unwrap_or_default()
    }

    fn wrong(&mut self, id: NodeId, message: impl Into<String>) {
        self.mistakes.push(Mistake { span: self.ast.nodes[id].span, message: message.into() });
    }

    /// The text of the layout itself, with some pieces of it in another way.
    fn copy(&mut self, span: Span, mut edits: Vec<Edit>) {
        edits.sort_by_key(|edit| (edit.at.start, edit.at.end));
        let mut at = span.start;
        for edit in edits {
            self.piece(Span { start: at, end: edit.at.start });
            // What is put in, such as `app.`, stands for nothing in the layout and is as long as nothing there.
            let length = if edit.at.end > edit.at.start { edit.text.len() } else { 0 };
            self.from.push((self.out.len(), length, edit.at.start));
            self.out.push_str(&edit.text);
            at = edit.at.end;
        }
        self.piece(Span { start: at, end: span.end });
    }

    fn piece(&mut self, span: Span) {
        if let Some(text) = span.text(self.ast.source()).filter(|text| !text.is_empty()) {
            self.from.push((self.out.len(), text.len(), span.start));
            self.out.push_str(text);
        }
    }

    fn part(&mut self, id: NodeId) {
        let node = &self.ast.nodes[id];
        let (Some(&callee), Some(&body)) = (node.children.first(), node.children.last()) else { return };
        let Some(part) = layouts::part(self.text(callee)) else { return };
        self.parts += 1;
        let line = 1 + self.ast.source()[..node.span.start].matches('\n').count();
        if part.name == "include" {
            self.include(id, body, part);
            return;
        }
        let _ = write!(self.out, "core.ui.part({:?},{:?},{},{line});", part.name, self.name(id).unwrap_or(""), self.parts);
        for &style in &node.children[1..node.children.len() - 1] {
            self.style(style, part);
        }
        self.body(body, part);
        self.out.push_str("core.ui.end();");
    }

    /// Another layout for the same class, with what is written here on top of its own.
    fn include(&mut self, id: NodeId, body: NodeId, part: &'static Part) {
        let entries = &self.ast.nodes[body].children;
        let is_file = |&&entry: &&NodeId| match self.ast.nodes[entry].kind {
            N::Property => self.name(entry) == Some("file"),
            kind => kind == N::Literal,
        };
        let Some(&file) = entries.iter().find(is_file) else {
            self.wrong(id, "'include' needs its 'file'");
            return;
        };
        let value = self.ast.nodes[file].children.last().copied().unwrap_or(file);
        let Some(named) = hidl_syntax::unquote(self.text(value)) else {
            self.wrong(value, "'file' of 'include' must be a string literal");
            return;
        };
        let places = hidl_syntax::files::places(&self.path, &named);
        let Some(function) = places.iter().find_map(|place| self.functions.get(place)) else {
            let message = match named.ends_with(".layout.hor") {
                true => format!("No layout '{named}' for class '{}'", self.class),
                false => format!("'{named}' isn't a layout file (`.layout.hor`)"),
            };
            self.wrong(value, message);
            return;
        };
        self.from.push((self.out.len(), function.len(), self.ast.nodes[value].span.start));
        let _ = write!(self.out, "{function}(app);core.ui.again({:?},{});", self.name(id).unwrap_or(""), self.parts);
        for &entry in entries.iter().filter(|&&entry| entry != file) {
            self.entry(entry, part);
        }
        self.out.push_str("core.ui.end();");
    }

    fn style(&mut self, id: NodeId, part: &'static Part) {
        let Some(&body) = self.styles.get(self.text(id)) else { return };
        if self.depth > 16 {
            self.wrong(id, format!("The style '{}' contains itself", self.text(id)));
            return;
        }
        self.depth += 1;
        self.body(body, part);
        self.depth -= 1;
    }

    fn body(&mut self, body: NodeId, part: &'static Part) {
        for &entry in &self.ast.nodes[body].children {
            self.entry(entry, part);
        }
    }

    fn entry(&mut self, id: NodeId, part: &'static Part) {
        let node = &self.ast.nodes[id];
        match node.kind {
            N::Annotation => {}
            N::Property | N::Computed => {
                let name = match node.children.first() {
                    Some(&path) if self.ast.nodes[path].kind == N::Path => self.text(path).into(),
                    _ => hidl_syntax::spoken(self.name(id).unwrap_or_default()),
                };
                if let Some(&value) = node.children.last() {
                    self.property(part, &name, value, id);
                }
            }
            N::Flag => {
                let _ = write!(self.out, "core.ui.set({:?},true);", self.name(id).unwrap_or_default());
            }
            N::Construction => self.part(id),
            N::Spread => {
                if let Some(&style) = node.children.first() {
                    self.style(style, part);
                }
            }
            N::If => {
                let [condition, then, ..] = node.children[..] else { return };
                self.out.push_str("if ");
                self.value(condition, None);
                self.braced(then, part);
                if let Some(&other) = node.children.get(2) {
                    self.out.push_str("else");
                    self.braced(other, part);
                }
            }
            N::Body => self.body(id, part),
            N::For => self.repeat(id, part),
            _ => {
                if let Some(property) = part.primary() {
                    self.property(part, property.name, id, id);
                }
            }
        }
    }

    fn braced(&mut self, entry: NodeId, part: &'static Part) {
        self.out.push('{');
        self.entry(entry, part);
        self.out.push('}');
    }

    fn repeat(&mut self, id: NodeId, part: &'static Part) {
        let [pattern, .., over, what] = self.ast.nodes[id].children[..] else { return };
        self.loops += 1;
        let words = self.ast.tokens_in(self.ast.nodes[pattern].span).iter().filter(|token| token.kind == K::Word);
        let names: Vec<&str> = words.filter_map(|token| token.span.text(self.ast.source())).collect();
        self.out.push_str("for ");
        let is_plain = !self.text(pattern).contains('(');
        let index = format!("i_{}", self.loops);
        let (index, item) = match names[..] {
            [item] if is_plain => {
                let _ = write!(self.out, "{index},");
                (index, item)
            }
            [index, item] if is_plain => (index.to_owned(), item),
            _ => (String::new(), ""),
        };
        self.copy(self.ast.nodes[pattern].span, vec![]);
        self.out.push_str(" in ");
        self.value(over, None);
        // A change goes to where the item is, unless the list is worked out.
        let place = self.place(over).map(|(place, _)| place).filter(|place| !place.is_empty() && !index.is_empty());
        let place = place.map(|place| format!("{place}[{index}]"));
        let ty = self.type_of(over);
        let held = self.locals.len();
        for name in names {
            let is_item = name == item;
            let ty = if is_item { item_of(&ty).to_owned() } else { "int".into() };
            self.locals.push(Local { name: name.to_owned(), ty, place: place.clone().filter(|_| is_item) });
        }
        self.braced(what, part);
        self.locals.truncate(held);
    }

    fn property(&mut self, part: &'static Part, name: &str, value: NodeId, entry: NodeId) {
        if name.starts_with("on_") {
            self.event(part, name, value);
            return;
        }
        let window = || layouts::of_the_window().iter().find(|property| property.name == name);
        let property = part.writable().find(|property| property.name == name).or_else(window);
        if part.held(name) {
            self.held(part, name, value, entry, property);
            return;
        }
        let call = match property.map(|property| property.ty) {
            Some("bool") if name != "glass" => "flag",
            Some("number") => "number",
            _ => "set",
        };
        let _ = write!(self.out, "core.ui.{call}({name:?},");
        self.value(value, property);
        self.out.push_str(");");
    }

    /// What somebody changes who uses the part. A variable that stands there changes with it.
    fn held(&mut self, part: &'static Part, name: &str, value: NodeId, entry: NodeId, property: Option<&'static Property>) {
        let place = self.place(value);
        let _ = write!(self.out, "core.ui.hold({name:?},");
        self.value(value, property);
        self.out.push(',');
        match &place {
            Some((place, ty)) if !place.is_empty() => {
                // The host gives a value of the type that it got.
                let ty = match (ty.as_str(), property.map(|property| property.ty)) {
                    ("text" | "int" | "float" | "bool", _) => ty,
                    ("", Some(ty @ ("text" | "bool"))) => ty,
                    _ => "dynamic",
                };
                let _ = match ty {
                    "dynamic" => write!(self.out, "value=>{{"),
                    _ => write!(self.out, "(value:{ty})=>{{"),
                };
                let from = self.out.len();
                self.change(value, "value");
                self.from.push((from, self.out.len() - from, self.ast.nodes[value].span.start));
                self.out.push_str("}");
            }
            _ => self.out.push_str("null"),
        }
        self.out.push_str(");");
        // Somebody would type into it, and it would jump back.
        let is_answered = || self.siblings(entry).any(|name| name.starts_with("on_changed") || name == "enabled" || name == "read_only");
        let reason = match place {
            Some((place, reason)) => place.is_empty().then_some(reason),
            None => self.no_place(value),
        };
        if let Some(reason) = reason.filter(|_| !is_answered()) {
            let what = self.text(value);
            let event = part.events().iter().any(|event| event.name == "on_changed");
            let event = if event { ". Handle the change with 'on_changed: set(value)'" } else { "" };
            self.wrong(value, format!("'{}' can't write to '{what}': {reason}{event}", part.name));
        }
    }

    /// The names of the other properties of the part.
    fn siblings(&self, entry: NodeId) -> impl Iterator<Item = &'a str> {
        let is_around = |node: &&hidl_syntax::Node| node.kind == N::Body && node.children.contains(&entry);
        let around = self.ast.nodes.iter().find(is_around);
        around.into_iter().flat_map(|body| &body.children).filter_map(|&id| self.name(id))
    }

    fn event(&mut self, part: &'static Part, name: &str, value: NodeId) {
        let Some(event) = part.events().iter().find(|event| event.name == name) else { return };
        let _ = write!(self.out, "core.ui.on({name:?},");
        let held = self.locals.len();
        match event.says {
            "" => self.out.push_str("()=>"),
            says => {
                self.locals.push(Local { name: "value".into(), ty: says.into(), place: None });
                match says {
                    "dynamic" => self.out.push_str("value=>"),
                    _ => {
                        let _ = write!(self.out, "(value:{says})=>");
                    }
                }
            }
        }
        self.value(value, None);
        self.locals.truncate(held);
        self.out.push_str(");");
    }

    /// Where a change of this goes and its type: `app.query`, `app.notes[i].title`. If it can't go anywhere the place is empty and
    /// the other one says why. Nothing for what isn't a name or a member.
    fn place(&self, value: NodeId) -> Option<(String, String)> {
        let node = &self.ast.nodes[value];
        let fixed = |why: String| Some((String::new(), why));
        match node.kind {
            N::Group => self.place(*node.children.first()?),
            // `notes[at]`, as long as somebody can change the list.
            N::Index => {
                let &[list, at] = &node.children[..] else { return None };
                let (place, why) = self.place(list)?;
                match place.is_empty() {
                    true => fixed(why),
                    false => Some((format!("{place}[{}]", self.rewritten(at)), self.type_of(value))),
                }
            }
            N::Name => {
                let name = self.text(value);
                if let Some(local) = self.locals.iter().rev().find(|local| local.name == name) {
                    return match &local.place {
                        Some(place) => Some((place.clone(), local.ty.clone())),
                        None => fixed(format!("'{name}' comes from a computed list")),
                    };
                }
                match self.known.member(self.class, name)? {
                    (true, ty) => Some((format!("app.{name}"), ty.to_owned())),
                    (false, _) => fixed(format!("'{name}' is computed")),
                }
            }
            N::Member => {
                let (name, &of) = (self.name(value)?, node.children.first()?);
                if self.ast.nodes[of].kind == N::Name && self.text(of) == "this" {
                    let (changes, ty) = self.known.member(self.class, name)?;
                    return match changes {
                        true => Some((format!("app.{name}"), ty.to_owned())),
                        false => fixed(format!("'{name}' is computed")),
                    };
                }
                let around = self.type_of(of);
                let (changes, ty) = self.known.member(&around, name)?;
                let is_class = self.known.shape(&around)?.is_class;
                if is_class && !changes {
                    return fixed(format!("'{name}' is computed"));
                }
                match self.place(of)? {
                    // Whoever has an object changes the object.
                    (place, _) if place.is_empty() && is_class => Some((format!("{}.{name}", self.rewritten(of)), ty.to_owned())),
                    (place, why) if place.is_empty() => fixed(why),
                    (place, _) => Some((format!("{place}.{name}"), ty.to_owned())),
                }
            }
            _ => None,
        }
    }

    /// Why a value without a [`place`](Self::place) takes no change. Nothing for what the compiler says something about by itself,
    /// such as a name that isn't there.
    fn no_place(&self, value: NodeId) -> Option<String> {
        let node = &self.ast.nodes[value];
        let first = || node.children.first().copied();
        match node.kind {
            N::Name => None,
            N::Group | N::Index => self.no_place(first()?),
            N::Member => {
                let of = first()?;
                let around = self.type_of(of);
                if around.is_empty() {
                    return self.no_place(of).or_else(|| Some(format!("the type of '{0}' is unknown. Declare it, as in 'var {0}: Item'", self.text(of))));
                }
                self.known.shape(&around)?;
                self.known.member(&around, self.name(value)?)?;
                self.no_place(of)
            }
            N::Literal => Some("it is a constant".into()),
            _ => Some("it is an expression".into()),
        }
    }

    fn type_of(&self, value: NodeId) -> String {
        let node = &self.ast.nodes[value];
        let of = |ty: Option<&str>| ty.unwrap_or_default().to_owned();
        match node.kind {
            N::Name if self.text(value) == "this" => self.class.to_owned(),
            N::Name => {
                let name = self.text(value);
                let local = self.locals.iter().rev().find(|local| local.name == name);
                local.map_or_else(|| of(self.known.member(self.class, name).map(|(_, ty)| ty)), |local| local.ty.clone())
            }
            N::Member => {
                let around = node.children.first().map(|&of| self.type_of(of)).unwrap_or_default();
                of(self.name(value).and_then(|name| self.known.member(&around, name)).map(|(_, ty)| ty))
            }
            N::Group => node.children.first().map(|&inner| self.type_of(inner)).unwrap_or_default(),
            N::Index => node.children.first().map(|&list| item_of(&self.type_of(list)).to_owned()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// The expression as the script has it.
    fn rewritten(&self, value: NodeId) -> String {
        let mut edits = vec![];
        let mut locals = vec![];
        self.edits(value, None, &mut locals, &mut edits);
        edits.sort_by_key(|edit| (edit.at.start, edit.at.end));
        let (span, mut out) = (self.ast.nodes[value].span, String::new());
        let mut at = span.start;
        for edit in edits {
            out.push_str(Span { start: at, end: edit.at.start }.text(self.ast.source()).unwrap_or_default());
            out.push_str(&edit.text);
            at = edit.at.end;
        }
        out.push_str(Span { start: at, end: span.end }.text(self.ast.source()).unwrap_or_default());
        out
    }

    /// Gives what a [`place`](Self::place) names another value. In a struct nothing changes, so there a new one takes the place of
    /// the old one.
    fn change(&mut self, value: NodeId, new: &str) {
        let node = &self.ast.nodes[value];
        let of = node.children.first().copied().filter(|_| node.kind == N::Member);
        let (Some((place, _)), Some(of)) = (self.place(value), of) else {
            if let Some((place, _)) = self.place(value) {
                let _ = write!(self.out, "{place}={new};");
            }
            return;
        };
        let around = self.type_of(of);
        if self.known.shape(&around).is_none_or(|shape| shape.is_class) {
            let _ = write!(self.out, "{place}={new};");
            return;
        }
        let (Some((around, _)), Some(name)) = (self.place(of), self.name(value)) else { return };
        let new = format!("{around} with {{{name}:{new}}}");
        self.change(of, &new);
    }

    fn value(&mut self, id: NodeId, property: Option<&'static Property>) {
        let mut edits = vec![];
        let mut locals = vec![];
        self.edits(id, property, &mut locals, &mut edits);
        self.copy(self.ast.nodes[id].span, edits);
    }

    /// What has to be written in another way in an expression. `property` is the one that the value is for, which decides what a
    /// plain name and a hex number in it are. `inner` are the names that functions in it give their values.
    fn edits(&self, id: NodeId, property: Option<&Property>, inner: &mut Vec<&'a str>, out: &mut Vec<Edit>) {
        let node = &self.ast.nodes[id];
        let is_word = |name: &str| property.is_some_and(|property| property.words.contains(&name));
        let replace = |text: String| Edit { at: node.span, text };
        match node.kind {
            N::Type | N::Pattern | N::Path => {}
            N::Name => {
                let name = self.text(id);
                if inner.contains(&name) || self.locals.iter().any(|local| local.name == name) {
                } else if is_word(name) {
                    out.push(replace(format!("{name:?}")));
                } else if name == "this" {
                    out.push(replace("app".into()));
                } else if self.known.member(self.class, name).is_some() {
                    out.push(Edit { at: Span { start: node.span.start, end: node.span.start }, text: "app.".into() });
                }
            }
            N::Literal => {
                let text = self.text(id);
                let kind = self.ast.tokens_in(node.span).iter().find(|token| !token.kind.is_trivia()).map(|token| token.kind);
                match kind {
                    // The last two digits say how much is seen through it, which a number alone doesn't.
                    Some(K::Hex) if property.is_some_and(|property| property.ty == "color") => {
                        let digits = text.replace('_', "");
                        if digits.len() == 10 {
                            out.push(replace(format!("\"#{}\"", &digits[2..])));
                        }
                    }
                    Some(K::Size) if text.contains('x') => out.push(replace(format!("({})", text.replace('x', ",")))),
                    _ if text.ends_with("px") => out.push(replace(text.trim_end_matches("px").to_owned())),
                    _ => {}
                }
            }
            N::Location => out.push(replace(format!("\"@{}\"", self.text(id).trim_start_matches('$')))),
            N::Conditional | N::If => {
                let Some((&condition, arms)) = node.children.split_first() else { return };
                self.edits(condition, None, inner, out);
                arms.iter().for_each(|&arm| self.edits(arm, property, inner, out));
            }
            N::Group | N::Block | N::Tail | N::Statement | N::List => {
                node.children.iter().for_each(|&child| self.edits(child, property, inner, out));
            }
            N::Binary if node.operator.and_then(|operator| operator.text(self.ast.source())) == Some("??") => {
                self.edits(node.children[0], None, inner, out);
                self.edits(node.children[1], property, inner, out);
            }
            N::Object => {
                if self.text(id).starts_with('{') {
                    out.push(Edit { at: Span { start: node.span.start, end: node.span.start }, text: "new ".into() });
                }
                node.children.iter().for_each(|&child| self.edits(child, None, inner, out));
            }
            N::Lambda => {
                let held = inner.len();
                inner.extend(node.name.and_then(|name| name.text(self.ast.source())));
                let parameters = node.children.iter().filter(|&&child| self.ast.nodes[child].kind == N::Parameter);
                inner.extend(parameters.filter_map(|&parameter| self.name(parameter)));
                node.children.iter().for_each(|&child| self.edits(child, None, inner, out));
                inner.truncate(held);
            }
            N::Arm => {
                let held = inner.len();
                for &pattern in node.children.iter().filter(|&&child| self.ast.nodes[child].kind == N::Pattern) {
                    let names = self.ast.nodes[pattern].children.iter().skip(1);
                    inner.extend(names.filter_map(|&name| self.name(name)));
                }
                node.children.iter().for_each(|&child| self.edits(child, None, inner, out));
                inner.truncate(held);
            }
            _ => node.children.iter().for_each(|&child| self.edits(child, None, inner, out)),
        }
    }
}

/// The layout that a script was made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    pub text: String,
    from: Vec<(usize, usize, usize)>,
    /// Where the lines of the layout stand in the script, and where they begin in the layout.
    lines: Vec<(usize, usize)>,
}

/// The layout that this script was made of. Nothing for any other text.
pub fn home(source: &str) -> Option<Home> {
    let map = source.rfind(MAP)?;
    let entries = source[map + MAP.len()..].split('\n').next()?;
    let entry = |entry: &str| {
        let mut numbers = entry.splitn(3, ':').map(|number| number.parse::<usize>().ok());
        Some((numbers.next()??, numbers.next()??, numbers.next()??))
    };
    let from = entries.split_ascii_whitespace().filter_map(entry).collect();
    let (mut text, mut lines) = (String::with_capacity(source.len() - map), vec![]);
    for (at, _) in source[map..].match_indices(LINE) {
        let start = map + at + LINE.len();
        if !lines.is_empty() {
            text.push('\n');
        }
        lines.push((start, text.len()));
        text.push_str(source[start..].split('\n').next().unwrap_or_default());
    }
    Some(Home { text, from, lines })
}

impl Home {
    /// Where a piece of the script comes from.
    pub fn span(&self, span: Span) -> Span {
        let start = self.place(span.start, false);
        let end = self.place(span.end.max(span.start + 1), true);
        Span { start, end: end.max(start) }
    }

    fn place(&self, at: usize, is_end: bool) -> usize {
        let last = self.lines.partition_point(|&(start, _)| start <= at);
        if let Some(&(start, own)) = last.checked_sub(1).and_then(|last| self.lines.get(last)) {
            return (own + at - start).min(self.text.len());
        }
        let last = self.from.partition_point(|&(start, _, _)| if is_end { start < at } else { start <= at });
        // What stands between two pieces belongs to the one before it.
        let Some(&(start, length, own)) = last.checked_sub(1).and_then(|last| self.from.get(last)) else {
            let first = self.from.iter().map(|&(_, _, own)| own).min();
            return first.unwrap_or_default().min(self.text.len());
        };
        let place = own + (at - start).min(length);
        if is_end || at < start + length { place.min(self.text.len()) } else { own.min(self.text.len()) }
    }

    /// The first piece of the script that comes from this line, the first of which is 1.
    pub fn line(&self, line: usize) -> Option<Span> {
        let start = self.text.split_inclusive('\n').take(line.checked_sub(1)?).map(str::len).sum::<usize>();
        let end = start + self.text.get(start..)?.lines().next()?.len();
        let first = self.from.iter().find(|&&(_, length, own)| length > 0 && (start..=end).contains(&own))?;
        Some(Span { start: first.0, end: first.0 + first.1 })
    }

    /// Where a place of the layout stands in the script, for whoever asks about a word or wants to stop there.
    pub fn script(&self, at: usize) -> Option<usize> {
        let of = self.from.iter().filter(|&&(_, length, own)| length > 0 && (own..=own + length).contains(&at));
        of.min_by_key(|&&(_, length, _)| length).map(|&(start, _, own)| start + at - own)
    }
}

/// What is wrong with the layouts themselves. The places are the ones of the layouts in the scripts.
pub(crate) fn mistakes<'a>(files: impl Iterator<Item = (usize, &'a str)>) -> Vec<Diagnostic> {
    let mut found = vec![];
    for (file, source) in files {
        if !is_made(source) {
            continue;
        }
        let Some(map) = source.rfind(MAP) else { continue };
        let Some(home) = home(source) else { continue };
        let here = |at: usize| {
            let last = home.lines.partition_point(|&(_, own)| own <= at);
            last.checked_sub(1).map_or(0, |last| home.lines[last].0 + at - home.lines[last].1)
        };
        for (at, _) in source[map..].match_indices(WRONG) {
            let line = source[map + at + WRONG.len()..].split('\n').next().unwrap_or_default();
            let mut parts = line.splitn(3, ' ');
            let mut number = || parts.next().and_then(|number| number.parse().ok()).unwrap_or_default();
            let span = Span { start: here(number()), end: here(number()) };
            let message = parts.next().unwrap_or_default();
            found.push(Site { file, span }.error("T011", message));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "namespace Notes;
struct Note { id: int, title: text, done: bool = false, }
class Line { public: var text: text = \"\"; }
class Notebook {
public:
    var notes: list<Note> = [];
    var lines: list<Line> = [];
    var query: text = \"\";
    var picked = Note { id: 1, title: \"\" };
    var found = first();
    var named: map<text, Note> = {};
    shown: list<Note> => notes.filter(n => query in n.title);
    func add() { }
    func open(id: int) { }
    func rename(id: int, title: text) { }
}";

    fn made(layout: &str) -> String {
        let script = Module { path: "scripts/main.hor", source: SCRIPT };
        let layout = Module { path: "layouts/main.layout.hor", source: layout };
        let mut made = scripts("Notes", &[script], &[layout]);
        assert_eq!(made.len(), 1);
        made.remove(0).1
    }

    /// The script alone, without what stands behind it.
    fn script(layout: &str) -> String {
        let made = made(layout);
        assert!(!made.contains(WRONG), "{made}");
        made[made.find("){").unwrap() + 2..made.rfind(MAP).unwrap() - 1].to_owned()
    }

    #[test]
    fn a_name_is_a_member_of_the_class() {
        let written = script("layout for Notebook\nstack main {\n    label { $\"{notes.length} notes\" },\n    button add { label: \"New\", on_pressed: add() },\n}");
        assert!(written.contains("core.ui.set(\"text\",$\"{app.notes.length} notes\");"), "{written}");
        assert!(written.contains("core.ui.on(\"on_pressed\",()=>app.add());"), "{written}");
        assert!(made("layout for Notebook\nstack { }").starts_with("/*layout*/namespace Notes.layouts;using Notes;public func main(app: Notebook){"));
    }

    #[test]
    fn what_somebody_types_goes_to_the_variable() {
        let hold = |layout: &str| {
            let written = script(&format!("layout for Notebook\nstack {{ {layout} }}"));
            written[written.find("(value:").unwrap()..].split_once('}').unwrap().0.to_owned() + "}"
        };
        assert_eq!(hold("textbox { text: query },"), "(value:text)=>{app.query=value;}");
        assert_eq!(hold("for line in lines { textbox { text: line.text } },"), "(value:text)=>{app.lines[i_1].text=value;}");
        let picked = script("layout for Notebook\nstack { textbox { text: picked.title } }");
        assert!(picked.contains("(value:text)=>{app.picked=app.picked with {title:value};}"), "{picked}");
        let one = script("layout for Notebook\nstack { textbox { text: notes[lines.length].title } }");
        let change = "{app.notes[app.lines.length]=app.notes[app.lines.length] with {title:value};}";
        assert!(one.contains(change), "{one}");
        let done = script("layout for Notebook\nstack { for i, note in notes { toggle { state: note.done } } }");
        assert!(done.contains("(value:bool)=>{app.notes[i]=app.notes[i] with {done:value};}"), "{done}");
    }

    #[test]
    fn what_cant_change_says_so_unless_something_is_called() {
        let wrong = made("layout for Notebook\nstack { for note in shown { toggle { state: note.done } } }");
        assert!(wrong.contains("can't write to 'note.done': 'note' comes from a computed list"), "{wrong}");
        script("layout for Notebook\nstack { for note in shown { textbox { text: note.title, on_changed: rename(note.id, value) } } }");
        for (value, why) in [
            ("query + \"!\"", "it is an expression"),
            ("\"Milk\"", "it is a constant"),
            ("found.title", "the type of 'found' is unknown. Declare it, as in 'var found: Item'"),
        ] {
            let wrong = made(&format!("layout for Notebook\nstack {{ textbox {{ text: {value} }} }}"));
            let message = format!("'textbox' can't write to '{value}': {why}. Handle the change with 'on_changed: set(value)'");
            assert!(wrong.contains(&message), "{wrong}");
            script(&format!("layout for Notebook\nstack {{ textbox {{ text: {value}, enabled: false }} }}"));
        }
        let held = script("layout for Notebook\nstack { textbox { text: named[\"a\"].title } }");
        assert!(held.contains("{app.named[\"a\"]=app.named[\"a\"] with {title:value};}"), "{held}");
    }

    #[test]
    fn a_place_leads_back_to_the_layout() {
        let layout = "layout for Notebook\r\nstack main {\r\n    label { text: query + 1 },\r\n}";
        let made = made(layout);
        let home = home(&made).unwrap();
        assert_eq!(home.text, layout);
        let at = made.find("app.query").unwrap();
        let span = home.span(Span { start: at, end: at + 9 });
        assert_eq!(span.text(layout), Some("query"));
        let class = made.find("Notebook){").unwrap();
        assert_eq!(home.span(Span { start: class, end: class + 8 }).text(layout), Some("Notebook"));
        assert_eq!(home.script(layout.find("query").unwrap()), Some(at + "app.".len()));
        assert_eq!(home.script(layout.len() - 1), None);
    }

    #[test]
    fn a_mistake_stands_where_it_is_in_the_layout() {
        let layout = "layout for Notebook\r\nstack main {\r\n    label { text: titel },\r\n    label { text: query + 1 },\r\n}";
        let made = made(layout);
        let found = mistakes([(0, made.as_str())].into_iter());
        let [wrong] = &found[..] else { panic!("{found:?}") };
        assert_eq!(home(&made).unwrap().span(wrong.site.span).text(layout), Some("titel"));
    }

    #[test]
    fn only_a_layout_for_a_class_is_one() {
        assert!(is_one("layouts/a.layout.hor", "// The window\nlayout for Notebook\nstack { }"));
        assert!(!is_one("layouts/a.layout.hor", "layout\nstack { }"));
        assert!(!is_one("a.hor", "layout for Notebook"));
    }
}
