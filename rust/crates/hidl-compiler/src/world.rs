//! Authored scene and prefab declarations, before resolving inheritance.
use crate::gameplay::{
    Declared, Finding, Place, literal_text, members_of,
    schema::{self, D2, D3},
    type_of, unknown_name,
};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span, TokenKind, spoken};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentKind {
    Scene,
    Prefab,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub name: Segment,
    pub ty: Segment,
    pub span: Span,
    pub body: Span,
    pub fields: Vec<Vec<Segment>>,
    pub events: Vec<Segment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    pub name: Segment,
    pub span: Span,
    pub body: Span,
    /// The prefab by its name, as in `prefabs.player`.
    pub base: Vec<Segment>,
    /// The prefab by its file, as in `"prefabs/player.prefab.hor"`.
    pub base_file: Option<Segment>,
    pub components: Vec<Component>,
    pub overrides: Vec<Vec<Segment>>,
    pub removed: Vec<Segment>,
    pub events: Vec<Segment>,
    pub children: Vec<Entity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentTree {
    pub kind: DocumentKind,
    /// Whether it is a `scene 3d` or a `prefab 3d`.
    pub is_3d: bool,
    pub name: Option<Segment>,
    pub entities: Vec<Entity>,
}

fn segment(ast: &Ast, span: Span) -> Option<Segment> {
    Some(Segment {
        name: spoken(span.text(ast.source())?).into(),
        span,
    })
}

pub fn path_segments(ast: &Ast, span: Span) -> Vec<Segment> {
    ast.tokens_in(span)
        .iter()
        .filter(|token| matches!(token.kind, TokenKind::Word | TokenKind::String))
        .filter_map(|token| segment(ast, token.span))
        .collect()
}

fn keys(ast: &Ast, id: NodeId) -> Option<Vec<Segment>> {
    let node = &ast.nodes[id];
    let name = node.name?;
    if let Some(path) = node.children.first().map(|&i| &ast.nodes[i])
        && path.kind == N::Path
    {
        return Some(path_segments(ast, path.span));
    }
    Some(vec![segment(ast, name)?])
}

fn component(ast: &Ast, id: NodeId) -> Option<Component> {
    let node = &ast.nodes[id];
    let head = ast.nodes.get(*node.children.first()?)?;
    let body = ast.nodes.get(*node.children.last()?)?;
    if body.kind != N::Body {
        return None;
    }
    let ty = Segment {
        name: path_segments(ast, head.span)
            .into_iter()
            .map(|s| s.name)
            .collect::<Vec<_>>()
            .join("."),
        span: head.span,
    };
    if ty.name.is_empty() {
        return None;
    }
    let name = match node.name {
        Some(name) => segment(ast, name)?,
        None => Segment {
            name: ty.name.rsplit('.').next()?.into(),
            span: ty.span,
        },
    };
    Some(Component {
        name,
        ty,
        span: node.span,
        body: body.span,
        fields: body
            .children
            .iter()
            .filter(|&&i| matches!(ast.nodes[i].kind, N::Property | N::Binding | N::Computed))
            .filter_map(|&i| keys(ast, i))
            .collect(),
        events: body
            .children
            .iter()
            .filter_map(|&i| {
                let node = &ast.nodes[i];
                (node.kind == N::Handler)
                    .then(|| node.name.and_then(|s| segment(ast, s)))
                    .flatten()
            })
            .collect(),
    })
}

fn entity(ast: &Ast, id: NodeId) -> Option<Entity> {
    let node = &ast.nodes[id];
    if node.kind != N::Entity {
        return None;
    }
    let body = ast.nodes.get(*node.children.last()?)?;
    let mut entity = Entity {
        name: segment(ast, node.name?)?,
        span: node.span,
        body: body.span,
        base: node
            .children
            .iter()
            .map(|&id| &ast.nodes[id])
            .find(|n| n.kind == N::Path)
            .map_or_else(Vec::new, |n| path_segments(ast, n.span)),
        base_file: node
            .children
            .iter()
            .map(|&id| &ast.nodes[id])
            .find(|n| n.kind == N::Literal)
            .and_then(|n| segment(ast, n.span)),
        components: vec![],
        overrides: vec![],
        removed: vec![],
        events: vec![],
        children: vec![],
    };
    if body.kind != N::Body {
        return Some(entity);
    }
    for &child in &body.children {
        let n = &ast.nodes[child];
        match n.kind {
            N::Entity => entity.children.extend(self::entity(ast, child)),
            N::Construction => entity.components.extend(component(ast, child)),
            N::Property | N::Binding | N::Computed => entity.overrides.extend(keys(ast, child)),
            N::Remove => entity.removed.extend(n.name.and_then(|s| segment(ast, s))),
            N::Handler => entity.events.extend(n.name.and_then(|s| segment(ast, s))),
            _ => {}
        }
    }
    Some(entity)
}

pub fn document_tree(ast: &Ast) -> Option<DocumentTree> {
    let doc = ast.nodes[ast.root]
        .children
        .iter()
        .map(|&id| &ast.nodes[id])
        .find(|node| matches!(node.kind, N::Scene | N::Prefab))?;
    let kind = if doc.kind == N::Scene {
        DocumentKind::Scene
    } else {
        DocumentKind::Prefab
    };
    let children = doc
        .children
        .iter()
        .map(|&id| &ast.nodes[id])
        .find(|n| n.kind == N::Body)
        .map_or(doc.children.as_slice(), |n| &n.children);
    Some(DocumentTree {
        kind,
        is_3d: schema::is_3d_document(ast.source()),
        name: doc.name.and_then(|s| segment(ast, s)),
        entities: children.iter().filter_map(|&id| entity(ast, id)).collect(),
    })
}

/// What a 3D document is checked against.
pub struct Surroundings<'a> {
    pub declared: &'a Declared,
    /// The project's own components and behaviours, from [`component_types`].
    pub types: &'a BTreeMap<String, Place>,
    /// An entity with everything it has from its prefab, by where its name stands.
    pub entity: &'a dyn Fn(Span) -> Option<&'a Place>,
}

/// The keys an entity of a 3D document has besides its components.
const ENTITY_KEYS: &[(&str, &str)] = &[
    ("at", "vec3"),
    ("pos", "vec3"),
    ("position", "vec3"),
    ("rotation", "vec3"),
    ("scale", "vec3"),
    ("tag", "tag"),
    ("layer", "layer"),
    ("enabled", "bool"),
    ("spatial", "choice"),
];

/// The fields a document can give the components and behaviours of a script. `@color` and `@asset` are part of
/// their types here.
pub fn component_types(ast: &Ast) -> BTreeMap<String, Place> {
    let mut types = BTreeMap::new();
    for &id in &ast.nodes[ast.root].children {
        let node = &ast.nodes[id];
        let text = |span: Option<Span>| span?.text(ast.source());
        let (Some("component" | "behaviour"), Some(name)) = (text(node.operator), text(node.name)) else {
            continue;
        };
        let mut place = Place { ty: name.into(), ..Place::default() };
        for &child in &node.children {
            let field = &ast.nodes[child];
            match field.kind {
                // Its base class has fields as well.
                N::Type => place.open = true,
                N::Parameter | N::Field | N::Let | N::Var | N::Const => {
                    let Some(name) = text(field.name) else { continue };
                    let ty = match () {
                        () if annotation(ast, child, "color").is_some() => "color",
                        () if annotation(ast, child, "asset").is_some() => "asset",
                        () => type_of(ast, child).unwrap_or("dynamic"),
                    };
                    place.children.insert(name.into(), Place { ty: ty.into(), ..Place::default() });
                }
                _ => {}
            }
        }
        types.insert(name.to_owned(), place);
    }
    types
}

/// The annotation called `name` of a declaration.
fn annotation(ast: &Ast, declaration: NodeId, name: &str) -> Option<NodeId> {
    ast.nodes[declaration].children.iter().copied().find(|&id| {
        let node = &ast.nodes[id];
        let word = ast.tokens_in(node.span).iter().find(|t| t.kind == TokenKind::Word);
        node.kind == N::Annotation && word.and_then(|t| t.span.text(ast.source())) == Some(name)
    })
}

/// Which files an [`@asset`](check_annotations) of each kind can name.
const ASSET_KINDS: &[(&str, &[&str])] = &[
    ("model", &[".glb", ".gltf", ".obj"]),
    ("texture", &[".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif", ".svg", ".ase", ".aseprite"]),
    ("sound", &[".wav", ".ogg", ".mp3", ".flac", ".opus"]),
    ("prefab", &[".prefab.hor"]),
    ("material", &[".hor"]),
];

/// Checks `@color` and `@asset(kind)` on parameters and fields: the type, the kind, and that the default names
/// a file `exists` knows.
pub fn check_annotations(ast: &Ast, exists: &dyn Fn(&str) -> bool) -> Vec<Finding> {
    let mut findings = Vec::new();
    let finding = |span, code, message| Finding { span, code, message, suggestion: None };
    for (id, node) in ast.nodes.iter().enumerate() {
        if !matches!(node.kind, N::Parameter | N::Field | N::Let | N::Var | N::Const) {
            continue;
        }
        let name = node.name.and_then(|s| s.text(ast.source())).unwrap_or("");
        let ty = type_of(ast, id).unwrap_or("dynamic");
        if let Some(color) = annotation(ast, id, "color")
            && !matches!(ty, "vec3" | "vec4")
        {
            let message = format!("@color is for a vec3 or a vec4, and '{name}' is {ty}.");
            findings.push(finding(ast.nodes[color].span, "T010", message));
        }
        let Some(asset) = annotation(ast, id, "asset") else {
            continue;
        };
        let span = ast.nodes[asset].span;
        if ty != "text" {
            findings.push(finding(span, "T010", format!("@asset is for a text, and '{name}' is {ty}.")));
            continue;
        }
        let kind = ast.tokens_in(span).iter().find(|t| t.kind == TokenKind::String);
        let kind = kind.and_then(|t| t.span.text(ast.source())).map_or("", |t| t.trim_matches('"'));
        let Some((_, endings)) = ASSET_KINDS.iter().find(|(known, _)| *known == kind) else {
            let message = format!("@asset has no kind '{kind}'.");
            findings.push(Finding::unknown(span, "T010", message, kind, ASSET_KINDS.iter().map(|(k, _)| *k)));
            continue;
        };
        let Some((value, path)) = node.children.iter().rev().find_map(|&c| Some((c, literal_text(ast, c)?))) else {
            continue;
        };
        let span = ast.nodes[value].span;
        if path.is_empty() {
            continue;
        }
        if !endings.iter().any(|ending| path.to_ascii_lowercase().ends_with(ending)) {
            let message = format!("'{path}' is no {kind}. Its files end with {}.", endings.join(", "));
            findings.push(finding(span, "T010", message));
        } else if !exists(&path) {
            findings.push(finding(span, "T019", format!("The project has no file '{path}'.")));
        }
    }
    findings
}

/// A place where a scene or prefab has no comma between two entries, and what to say about it. It is a hint, as the
/// document is read all the same. Nothing in `but` counts, for the line that is being written.
pub fn missing_comma(ast: &Ast, but: std::ops::RangeInclusive<usize>) -> Option<(Span, &'static str)> {
    let (at, _) = hidl_syntax::missing_commas(ast).find(|(at, last)| !last && !but.contains(at))?;
    let message = "Entries have a comma after them. `hidl fmt` puts in every one that is missing in this file.";
    Some((Span { start: at, end: at }, message))
}

struct Checker<'a> {
    ast: &'a Ast,
    around: &'a Surroundings<'a>,
    findings: Vec<Finding>,
}

/// Compares a 3D document with the engine and the project: the types and fields of components, the values they
/// get, and the names of layers and tags.
pub fn check_document<'a>(ast: &'a Ast, around: &'a Surroundings<'a>) -> Vec<Finding> {
    let mut checker = Checker { ast, around, findings: Vec::new() };
    for (id, node) in ast.nodes.iter().enumerate() {
        match node.kind {
            N::Entity => checker.entity(id),
            N::Scene => {
                for &child in &node.children {
                    if ast.nodes[child].kind == N::Construction {
                        checker.fields(child);
                    }
                }
            }
            _ => {}
        }
    }
    checker.findings
}

/// The type of a field, and the values it can have if those have names.
type Field = (String, &'static [&'static str]);

impl Checker<'_> {
    fn error(&mut self, span: Span, code: &'static str, message: String) {
        self.findings.push(Finding { span, code, message, suggestion: None });
    }

    fn entity(&mut self, id: NodeId) {
        let ast = self.ast;
        let node = &ast.nodes[id];
        let Some(body) = node.children.last().map(|&id| &ast.nodes[id]).filter(|n| n.kind == N::Body) else {
            return;
        };
        for &child in &body.children {
            match ast.nodes[child].kind {
                N::Entity | N::Remove => {}
                N::Construction => self.component(child),
                N::Property => {
                    if !self.plain(child) {
                        continue;
                    }
                    let whole = node.name.and_then(|name| (self.around.entity)(name));
                    if let Some(path) = keys(ast, child)
                        && let Some(field) = self.entity_field(&path, whole)
                    {
                        self.property(child, &path[path.len() - 1].name, field);
                    }
                }
                _ => {
                    let message = "Expected `name: value`, a component with a name, or an entity.".into();
                    self.error(ast.nodes[child].span, "P004", message);
                }
            }
        }
    }

    /// The fields of a component or of `settings`, without those Horizon can't read.
    fn fields(&mut self, id: NodeId) -> Vec<(NodeId, Segment)> {
        let ast = self.ast;
        let body = ast.nodes[id].children.last().map_or(&[][..], |&body| &ast.nodes[body].children);
        let mut fields: Vec<(NodeId, Segment)> = vec![];
        for &child in body {
            let node = &ast.nodes[child];
            let key = keys(ast, child).filter(|key| key.len() == 1 && node.kind == N::Property);
            let Some(key) = key.and_then(|mut key| key.pop()) else {
                self.error(node.span, "P004", "Expected `name: value`.".into());
                continue;
            };
            if fields.iter().any(|(_, other)| other.name == key.name) {
                self.error(key.span, "T003", format!("'{}' is there twice.", key.name));
            } else if self.plain(child) {
                fields.push((child, key));
            }
        }
        fields
    }

    /// Whether Horizon can read the value of a field. It doesn't work anything out.
    fn plain(&mut self, property: NodeId) -> bool {
        fn plain(ast: &Ast, id: NodeId) -> bool {
            let node = &ast.nodes[id];
            let all = |ids: &[NodeId]| ids.iter().all(|&id| plain(ast, id));
            let text = |id: NodeId| ast.nodes[id].span.text(ast.source()).unwrap_or("");
            match node.kind {
                N::Name | N::Literal => true,
                N::Tuple | N::List | N::Group | N::Member | N::Argument => all(&node.children),
                N::Unary => kind(ast, node.children[0]) == "a number" && text(id).starts_with('-'),
                N::Call => text(node.children[0]) == "vec" && all(&node.children[1..]),
                N::Object | N::Body => all(&node.children),
                N::Property => node.children.last().is_some_and(|&value| plain(ast, value)),
                _ => false,
            }
        }
        let value = self.ast.nodes[property].children.last().copied().unwrap_or(property);
        let fine = plain(self.ast, value);
        if !fine {
            let message = "A document has plain values only: numbers, texts, names, lists and vectors.".into();
            self.error(self.ast.nodes[value].span, "P004", message);
        }
        fine
    }

    fn property(&mut self, id: NodeId, name: &str, (ty, values): Field) {
        if let [_, value] = self.ast.nodes[id].children[..] {
            self.value(value, name, &ty, values);
        }
    }

    fn component(&mut self, id: NodeId) {
        let ast = self.ast;
        let Some(component) = component(ast, id) else {
            return;
        };
        if ast.nodes[id].name.is_none() {
            let message = format!("A component needs a name, such as `{0} {1} {{ }}`.", component.ty.name, "part");
            self.error(component.ty.span, "P004", message);
        }
        let fields = self.fields(id);
        let name = component.ty.name.rsplit('.').next().unwrap_or("");
        let own = self.around.types;
        if !own.contains_key(name) && D3.component(name).is_none() {
            // A HUD has components of the 2D world. Those are not checked any further.
            if D2.component(name).is_none() {
                let known = D3.components.iter().map(|c| c.name).chain(own.keys().map(String::as_str));
                let message = format!("There is no component '{name}'.");
                self.findings.push(Finding::unknown(component.ty.span, "R001", message, name, known));
            }
            return;
        }
        for (child, key) in fields {
            if let Some(field) = self.field(&key, name) {
                self.property(child, &key.name, field);
            }
        }
    }

    /// The field of a component called `key`, or a finding.
    fn field(&mut self, key: &Segment, component: &str) -> Option<Field> {
        let known: Vec<&str>;
        if let Some(own) = self.around.types.get(component) {
            if let Some(field) = own.children.get(&key.name) {
                return Some((field.ty.clone(), &[]));
            }
            if own.open {
                return None;
            }
            known = own.children.keys().map(String::as_str).collect();
        } else {
            D3.component(component)?;
            let fields = || members_of(component).unwrap_or(&[]).iter().filter(|m| !m.default.is_empty());
            if let Some(field) = fields().find(|m| m.name == key.name || m.aliases.contains(&key.name.as_str())) {
                return Some((field.ty.into(), field.values));
            }
            known = fields().map(|m| m.name).collect();
        }
        let message = format!("{component} has no field '{}'.", key.name);
        self.findings.push(Finding::unknown(key.span, "T003", message, &key.name, known.iter().copied()));
        None
    }

    /// The same of an entity. `body.mass` and `Arm.at` change what its prefab says.
    fn entity_field(&mut self, path: &[Segment], entity: Option<&Place>) -> Option<Field> {
        let (key, rest) = path.split_first()?;
        if rest.is_empty() {
            if let Some((name, ty)) = ENTITY_KEYS.iter().find(|(name, _)| *name == key.name) {
                return Some(((*ty).into(), if *name == "spatial" { &["none"] } else { &[] }));
            }
            if key.name == "size" {
                let message = "A 3D entity has no 'size'. A block or a collider has one.".into();
                self.error(key.span, "T003", message);
                return None;
            }
            let message = format!("An entity has no '{}'.", key.name);
            let known = ENTITY_KEYS.iter().map(|(name, _)| *name);
            self.findings.push(Finding::unknown(key.span, "T003", message, &key.name, known));
            return None;
        }
        // A prefab that wasn't found is reported on its own.
        let entity = entity?;
        let Some(place) = entity.children.get(&key.name) else {
            if !entity.open {
                let message = format!("There is no component or entity '{}' here.", key.name);
                let known = entity.children.keys().map(String::as_str);
                self.findings.push(Finding::unknown(key.span, "T003", message, &key.name, known));
            }
            return None;
        };
        if place.ty == "Entity" {
            return self.entity_field(rest, Some(place));
        }
        let field = self.field(&rest[0], &place.ty)?;
        (rest.len() == 1).then_some(field)
    }

    /// Reads a value as Horizon does, and reports what it would refuse.
    fn value(&mut self, id: NodeId, name: &str, ty: &str, values: &'static [&'static str]) {
        let ast = self.ast;
        let node = &ast.nodes[id];
        let ty = ty.trim_end_matches('?');
        let found = match node.kind {
            N::Name | N::Literal | N::Tuple | N::List => kind(ast, id),
            N::Unary => "a number",
            // `vec(1, 2, 3)` is `(1, 2, 3)`.
            N::Call | N::Group => "a vector",
            N::Member => "text",
            N::Object => "an object",
            _ => return,
        };
        let text = literal_text(ast, id).or_else(|| {
            matches!(node.kind, N::Name | N::Member).then(|| node.span.text(ast.source()).map(str::to_owned)).flatten()
        });
        let entries = node.children.iter().filter(|&&c| node.kind != N::Call || ast.nodes[c].kind == N::Argument).count();
        let list = matches!(found, "a vector" | "a list");
        let wanted = match ty {
            "float" | "f32" | "f64" | "number" | "int" | "i64" | "u8" | "byte" if found != "a number" => "a number",
            "bool" if !matches!(found, "a boolean" | "a number") => "true or false",
            "text" | "tag" | "asset" if found != "text" => "text",
            "vec2" if !list || entries != 2 => "two numbers like (1, 2)",
            "vec3" if !list || entries != 3 => "three numbers like (1, 2, 3)",
            "vec4" if !list || entries != 4 => "four numbers like (1, 2, 3, 4)",
            "color" if !(found == "a number" || list && matches!(entries, 3 | 4)) => {
                "a colour like 0xffb46b or (1, 0.7, 0.4)"
            }
            "layers" => return self.layers(id, name, found),
            "layer" if !matches!(found, "a number" | "text") => "a layer",
            "choice" if !matches!(found, "a number" | "text") => "one of its names",
            _ => "",
        };
        let span = node.span;
        if !wanted.is_empty() {
            return self.error(span, "T010", format!("'{name}' is {wanted}, and this is {found}{}.", match entries {
                1.. if list => format!(" of {entries}"),
                _ => String::new(),
            }));
        }
        let Some(text) = text else { return };
        if let Some(cases) = self.around.declared.enums.get(ty) {
            if !cases.contains(&text) {
                let message = format!("{ty} has no '{text}'.");
                self.findings.push(Finding::unknown(span, "T010", message, &text, cases.iter().map(String::as_str)));
            }
        } else if ty != "layer" || text != "all" {
            self.findings.extend(unknown_name(span, &text, ty, values, self.around.declared));
        }
    }

    /// `camera_blockers`, `[world, 3]`, `all`, or a number whose bits are the layers.
    fn layers(&mut self, id: NodeId, name: &str, found: &str) {
        let ast = self.ast;
        let single = [id];
        let listed = match found {
            "a number" => return,
            "a vector" | "a list" => ast.nodes[id].children.as_slice(),
            _ => &single,
        };
        for &layer in listed {
            let span = ast.nodes[layer].span;
            let text = span.text(ast.source()).unwrap_or("");
            match kind(ast, layer) {
                "a number" if text.parse().is_ok_and(|n: u32| (1..=32).contains(&n)) => {}
                // `all` is every layer, so it stands alone.
                "text" if layer == id || text.trim_matches('"') != "all" => {
                    let layer = literal_text(ast, layer).unwrap_or_else(|| text.to_owned());
                    self.findings.extend(unknown_name(span, &layer, "layers", &[], self.around.declared));
                }
                _ => {
                    let message = format!(
                        "'{name}' is `all` or layers of the project, by name or by number from 1 to 32, and {text} is \
                         neither."
                    );
                    return self.error(span, "T010", message);
                }
            }
        }
    }
}

/// What a value of a document is, in the words Horizon has for it.
fn kind(ast: &Ast, id: NodeId) -> &'static str {
    let node = &ast.nodes[id];
    match node.kind {
        N::Tuple => "a vector",
        N::List => "a list",
        N::Name => "text",
        _ => match ast.tokens_in(node.span).first().map(|t| t.kind) {
            Some(TokenKind::String) => "text",
            Some(TokenKind::Decimal | TokenKind::Hex | TokenKind::Real) => "a number",
            _ => match node.span.text(ast.source()) {
                Some("true" | "false") => "a boolean",
                Some("null") => "null",
                _ => "a value",
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_namespace_hides_no_entity() {
        for text in [
            "prefab\nnamespace player;\nentity Player { entity Muzzle {} }",
            "prefab;\nnamespace player;\n{ entity Player { entity Muzzle {} } }",
        ] {
            let parsed = hidl_syntax::parse(text, Default::default());
            assert!(parsed.errors.is_empty(), "{text} {:?}", parsed.errors);
            let tree = document_tree(&parsed.ast).unwrap();
            assert_eq!(tree.entities.len(), 1, "{text}");
        }
    }
}
