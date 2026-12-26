//! A scene with its prefabs put into it, as far as it says what can move.
use super::{Project, Spot, What, text};
use hidl_syntax::data::{Item, Value};
use hidl_syntax::documents::{Edit, Entity as Written, Name};
use hidl_syntax::{Ast, NodeKind as N};
use std::collections::{BTreeMap, BTreeSet};

/// A component or a behaviour on an entity.
#[derive(Clone, Debug)]
pub(super) struct Part {
    /// `RigidBody3D`, `Door`
    pub kind: String,
    pub at: Spot,
    /// What the documents write for its fields, and where. A field in a block is not here by its own name.
    pub fields: BTreeMap<String, (String, Spot)>,
}

impl Part {
    pub fn value(&self, field: &str) -> Option<&str> {
        self.fields.get(field).map(|(value, _)| value.as_str())
    }
}

#[derive(Clone, Debug)]
pub(super) struct Entity {
    pub name: String,
    pub at: Spot,
    pub parent: Option<usize>,
    pub children: BTreeMap<String, usize>,
    pub parts: BTreeMap<String, Part>,
    pub tags: BTreeSet<String>,
    /// Whether it stands away from the center of its parent.
    pub is_apart: bool,
    /// Whether it is made from a prefab that can't be read here.
    pub is_open: bool,
    /// Whether a script makes it, so that it isn't there from the start.
    pub is_spawned: bool,
}

/// The same while the documents are put together.
#[derive(Clone)]
struct Node {
    name: String,
    at: Spot,
    children: Vec<Node>,
    parts: BTreeMap<String, Part>,
    tags: BTreeSet<String>,
    is_apart: bool,
    is_open: bool,
}

/// Prefabs in prefabs beyond this are left out. The engine refuses them earlier.
const DEEPEST: usize = 64;

#[derive(Default)]
pub(super) struct Scene {
    /// Those above come before those below them.
    pub entities: Vec<Entity>,
    /// Those at the top of the scene itself.
    pub top: BTreeMap<String, usize>,
}

impl Scene {
    /// The scene in the file `path`, and one of every prefab that its scripts make.
    pub fn of(project: &Project<'_>, path: &str) -> Self {
        let mut scene = Self::default();
        let Some(file) = project.files.iter().position(|file| file.path == path) else { return scene };
        let What::Document(document) = &project.files[file].what else { return scene };
        for entity in &document.entities {
            let node = project.grown(file, entity, None, 0);
            let id = scene.add(node, None, false);
            scene.top.insert(scene.entities[id].name.clone(), id);
        }
        scene.spawn(project);
        scene
    }

    fn add(&mut self, node: Node, parent: Option<usize>, is_spawned: bool) -> usize {
        let id = self.entities.len();
        let Node { name, at, children, parts, tags, is_apart, is_open } = node;
        self.entities.push(Entity { name, at, parent, children: BTreeMap::new(), parts, tags, is_apart, is_open, is_spawned });
        for child in children {
            let name = child.name.clone();
            let child = self.add(child, Some(id), is_spawned);
            self.entities[id].children.insert(name, child);
        }
        id
    }

    /// Adds what the scripts of the scene can spawn, and what the scripts of that can.
    fn spawn(&mut self, project: &Project<'_>) {
        let (mut seen, mut kinds, mut looked) = (BTreeSet::new(), BTreeSet::new(), 0);
        while looked < self.entities.len() {
            let mut files = BTreeSet::new();
            for part in self.entities[looked].parts.values() {
                files.extend(part.fields.values().filter_map(|(value, _)| project.prefab_of_text(value)));
                if kinds.insert(part.kind.clone()) {
                    project.named_by(&part.kind, &mut files);
                }
            }
            looked += 1;
            for file in files {
                if seen.insert(file)
                    && let What::Document(document) = &project.files[file].what
                    && let Some(entity) = document.entities.first()
                {
                    self.add(project.grown(file, entity, None, 0), None, true);
                }
            }
        }
    }

    /// The entity and all above it, from the inside.
    pub fn way_up(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(id), |&id| self.entities[id].parent)
    }

    /// `Yard/LampA`
    pub fn path(&self, id: usize) -> String {
        let mut names: Vec<_> = self.way_up(id).map(|id| self.entities[id].name.as_str()).collect();
        names.reverse();
        names.join("/")
    }

    /// The entity below `id` with this name, if there is only one.
    pub fn below(&self, id: usize, name: &str) -> Option<usize> {
        let (mut found, mut open) = (None, vec![id]);
        while let Some(id) = open.pop() {
            for (own, &child) in &self.entities[id].children {
                if own == name && found.replace(child).is_some() {
                    return None;
                }
                open.push(child);
            }
        }
        found
    }

    pub fn has(&self, id: usize, kind: &str) -> bool {
        self.entities[id].parts.values().any(|part| part.kind == kind)
    }
}

impl Project<'_> {
    /// An entity of a document with everything that its prefab gives it. `inherited` is what a prefab around it has in its
    /// place already.
    fn grown(&self, file: usize, written: &Written<'_>, inherited: Option<Node>, depth: usize) -> Node {
        let mut node = inherited.unwrap_or_else(|| Node {
            name: String::new(),
            at: Spot { file, span: written.name.span },
            children: vec![],
            parts: BTreeMap::new(),
            tags: BTreeSet::new(),
            is_apart: false,
            is_open: false,
        });
        if let Some(base) = &written.base {
            let prefab = self.prefab(file, base).filter(|_| depth < DEEPEST);
            let document = prefab.and_then(|prefab| match &self.files[prefab].what {
                What::Document(document) => Some((prefab, document.entities.first()?)),
                _ => None,
            });
            match document {
                Some((prefab, entity)) => node = self.grown(prefab, entity, None, depth + 1),
                None => node.is_open = true,
            }
            node.at = Spot { file, span: written.name.span };
        }
        node.name = written.name.text.to_string();
        for edit in &written.edits {
            match edit {
                Edit::Field(path, item) => self.give(file, &mut node, path, item),
                Edit::Component { kind, name, fields } => {
                    let at = Spot { file, span: name.span };
                    let new = || Part { kind: kind.text.to_string(), at, fields: BTreeMap::new() };
                    let part = node.parts.entry(name.text.to_string()).or_insert_with(new);
                    if part.kind != kind.text {
                        *part = new();
                    }
                    for field in fields {
                        let spot = Spot { file, span: field.key_span };
                        part.fields.insert(field.key.to_string(), (self.text(file, &field.item), spot));
                    }
                }
                Edit::Remove(name) => {
                    node.parts.remove(&*name.text);
                    node.children.retain(|child| child.name != name.text);
                }
                Edit::Child(child) => {
                    let place = node.children.iter().position(|known| known.name == child.name.text);
                    let known = place.map(|place| node.children.remove(place));
                    let child = self.grown(file, child, known, depth + 1);
                    node.children.insert(place.unwrap_or(node.children.len()), child);
                }
            }
        }
        node
    }

    fn text(&self, file: usize, item: &Item<'_>) -> String {
        item.span.text(self.files[file].text).unwrap_or("").to_owned()
    }

    /// Writes a value where a path such as `Arm.lamp.color` leads from `node`.
    fn give(&self, file: usize, node: &mut Node, path: &[Name<'_>], item: &Item<'_>) {
        match path {
            [key] if key.text == "position" => node.is_apart = !is_zero(&item.value),
            [transform, key] if transform.text == "transform" && key.text == "position" => node.is_apart = !is_zero(&item.value),
            [key] if key.text == "tags" => node.tags = words(&item.value),
            [nodes, name, rest @ ..] if nodes.text == "nodes" && !rest.is_empty() => {
                if let Some(node) = below(node, &name.text) {
                    self.give(file, node, rest, item);
                }
            }
            [first, rest @ ..] if !rest.is_empty() => {
                if let Some(part) = node.parts.get_mut(&*first.text) {
                    let spot = Spot { file, span: first.span };
                    let names: Vec<_> = rest.iter().map(|name| &*name.text).collect();
                    part.fields.insert(names.join("."), (self.text(file, item), spot));
                } else if let Some(child) = node.children.iter_mut().find(|child| child.name == first.text) {
                    self.give(file, child, rest, item);
                }
            }
            _ => {}
        }
    }

    /// The file of the prefab that a document calls `prefabs.coin` or by its file.
    fn prefab(&self, document: usize, base: &Name<'_>) -> Option<usize> {
        if let Some(name) = base.text.strip_prefix("prefabs.")
            && !name.contains(['.', '/'])
        {
            return self.prefab_named(name);
        }
        let file = match base.text.ends_with(".hor") {
            true => base.text.replace('\\', "/"),
            false => format!("{}.prefab.hor", base.text.replace(['.', '\\'], "/")),
        };
        let beside = crate::graph::canonical(self.files[document].path, &file);
        let is = |wanted: &str| self.files.iter().position(|file| file.path == wanted);
        beside.and_then(|beside| is(&beside)).or_else(|| self.file(&file))
    }

    pub(super) fn prefab_named(&self, name: &str) -> Option<usize> {
        let is_it = |path: &str| path.rsplit('/').next().and_then(|last| last.strip_suffix(".prefab.hor")) == Some(name);
        self.files.iter().position(|file| is_it(file.path))
    }

    /// The file that is called so in the folder of the project, which can be below that of all files.
    fn file(&self, wanted: &str) -> Option<usize> {
        let wanted = wanted.trim_start_matches("./");
        let is_it = |path: &str| path.strip_suffix(wanted).is_some_and(|front| front.is_empty() || front.ends_with('/'));
        self.files.iter().position(|file| is_it(file.path))
    }

    /// The prefabs that the script of the behaviour `kind` names, and those that the scripts name whose functions it calls.
    fn named_by(&self, kind: &str, found: &mut BTreeSet<usize>) {
        let scripts = || (0..self.files.len()).filter_map(|file| Some((file, self.script(file)?)));
        let declares = |ast: &Ast, name: &str, wanted: &[N]| {
            ast.top().any(|id| wanted.contains(&ast.nodes[id].kind) && text(ast, ast.nodes[id].name) == name)
        };
        let is_own = |(_, ast): &(usize, &Ast)| declares(ast, kind, &[N::Class, N::Shape]);
        let mut open: Vec<_> = scripts().find(is_own).into_iter().collect();
        let mut seen: BTreeSet<_> = open.iter().map(|(file, _)| *file).collect();
        while let Some((_, ast)) = open.pop() {
            for node in &ast.nodes {
                let first = node.children.first().map(|&child| &ast.nodes[child]);
                match node.kind {
                    N::Member if first.is_some_and(|first| text(ast, Some(first.span)) == "prefabs") => {
                        found.extend(self.prefab_named(text(ast, node.name)));
                    }
                    N::Literal => found.extend(self.prefab_of_text(text(ast, Some(node.span)))),
                    N::Call => {
                        let name = first.map_or("", |callee| text(ast, callee.name));
                        for (file, other) in scripts() {
                            if !seen.contains(&file) && declares(other, name, &[N::Function]) {
                                seen.insert(file);
                                open.push((file, other));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// The prefab whose file stands in quotes in `value`, as in `loot: "prefabs/coin.prefab.hor"`.
    pub(super) fn prefab_of_text(&self, value: &str) -> Option<usize> {
        let file = value.trim().strip_prefix('"')?.strip_suffix('"')?;
        if file.ends_with(".prefab.hor") { self.file(file) } else { None }
    }
}

fn below<'a>(node: &'a mut Node, name: &str) -> Option<&'a mut Node> {
    if let Some(at) = node.children.iter().position(|child| child.name == name) {
        return Some(&mut node.children[at]);
    }
    node.children.iter_mut().find_map(|child| below(child, name))
}

fn is_zero(value: &Value<'_>) -> bool {
    match value {
        Value::Number(number) => number.value() == 0.0,
        Value::Vector(items) => items.iter().all(|item| is_zero(&item.value)),
        _ => false,
    }
}

/// The words of a list, with quotes or without.
fn words(value: &Value<'_>) -> BTreeSet<String> {
    let Value::List(items) = value else { return BTreeSet::new() };
    let word = |item: &Item<'_>| match &item.value {
        Value::Text(text) => Some(text.clone()),
        Value::Name(name) => Some((*name).to_owned()),
        _ => None,
    };
    items.iter().filter_map(word).collect()
}
