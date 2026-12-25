//! Authored scene and prefab declarations, before resolving inheritance.
use crate::gameplay::{
    Declared, Finding, Place, literal_text, plain_name, quoted,
    schema::{self, D2, D3, EngineSchema},
    type_of, unknown_name,
};
use hidl_syntax::{Ast, Node, NodeId, NodeKind as N, Span, TokenKind, files::file_of, spoken};
use std::collections::{BTreeMap, BTreeSet};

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

/// What a document is checked against.
pub struct Surroundings<'a> {
    pub declared: &'a Declared,
    /// The project's own components and behaviours, from [`component_types`].
    pub types: &'a BTreeMap<String, Place>,
    /// An entity with everything it has from its prefab, by where its name stands.
    pub entity: &'a dyn Fn(Span) -> Option<&'a Place>,
    /// What to say about a file the project does not have.
    pub missing: &'a dyn Fn(&str) -> Option<String>,
    /// The names of all entities in the scenes and prefabs of the project. `None` when some of them aren't known.
    pub names: Option<&'a BTreeSet<&'a str>>,
}

/// The fields that hold the name of an entity. Without a name they mean something else or nothing.
const NAMES_AN_ENTITY: &[(&str, &str)] = &[("Camera2D", "follow"), ("Joint3D", "to")];

type Values = &'static [&'static str];

const ORIGINS: Values =
    &["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"];

/// The keys an entity has besides its components: those of its pose, and then the ones of both worlds.
const POSE_2D: &[(&str, &str, Values)] = &[
    ("at", "vec2", &[]),
    ("size", "vec2", &[]),
    ("rotation", "angle", &[]),
    ("scale", "vec2", &[]),
    ("origin", "choice", ORIGINS),
    ("z_offset", "float", &[]),
];
const POSE_3D: &[(&str, &str, Values)] = &[("at", "vec3", &[]), ("rotation", "vec3", &[]), ("scale", "vec3", &[])];
const ENTITY_KEYS: &[(&str, &str, Values)] = &[
    ("tag", "tag", &[]),
    ("layer", "layer", &[]),
    ("enabled", "bool", &[]),
    ("locked", "bool", &[]),
    ("spatial", "choice", &["none"]),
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
pub(crate) fn annotation(ast: &Ast, declaration: NodeId, name: &str) -> Option<NodeId> {
    ast.nodes[declaration].children.iter().copied().find(|&id| {
        let node = &ast.nodes[id];
        let word = ast.tokens_in(node.span).iter().find(|t| t.kind == TokenKind::Word);
        node.kind == N::Annotation && word.and_then(|t| t.span.text(ast.source())) == Some(name)
    })
}

pub(crate) const SOUNDS: &[&str] = &[".wav", ".ogg", ".mp3", ".flac", ".opus"];
pub(crate) fn is_sound(file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    SOUNDS.iter().any(|ending| file.ends_with(ending))
}

/// Which files an [`@asset`](check_annotations) of each kind can name.
const ASSET_KINDS: &[(&str, &[&str])] = &[
    ("model", &[".glb", ".gltf", ".obj"]),
    ("texture", &[".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif", ".svg", ".ase", ".aseprite"]),
    ("sound", SOUNDS),
    ("prefab", &[".prefab.hor"]),
    ("material", &[".hor"]),
];

/// Whether something can have annotations that say more of its value.
pub(crate) fn is_declared(kind: N) -> bool {
    matches!(kind, N::Parameter | N::Field | N::Let | N::Var | N::Const)
}

/// The kind of file in the `@asset` of a declaration.
pub(crate) fn asset_of(ast: &Ast, declaration: NodeId) -> Option<&str> {
    let span = ast.nodes[annotation(ast, declaration, "asset")?].span;
    let kind = ast.tokens_in(span).iter().find(|t| t.kind == TokenKind::String)?;
    Some(kind.span.text(ast.source())?.trim_matches('"'))
}

/// The names of everything in a file that has an `@asset("prefab")`.
pub fn prefabs_in(ast: &Ast) -> impl Iterator<Item = &str> {
    let declared = ast.nodes.iter().enumerate().filter(|(_, node)| is_declared(node.kind));
    let prefabs = declared.filter(|&(id, _)| asset_of(ast, id) == Some("prefab"));
    prefabs.filter_map(|(_, node)| node.name?.text(ast.source()))
}

/// Checks that what has a `@range` begins in it. That needs to know nothing of a project.
pub fn check_ranges(ast: &Ast) -> Vec<Finding> {
    let number = |id: NodeId| ast.nodes[id].span.text(ast.source())?.replace('_', "").parse::<f64>().ok();
    let outside = |(id, node): (NodeId, &Node)| {
        let range = annotation(ast, id, "range").filter(|_| is_declared(node.kind))?;
        let ends: Vec<f64> = ast.nodes[range].children.iter().filter_map(|&end| number(end)).collect();
        let [low, high] = ends[..] else { return None };
        let default = *node.children.iter().rev().find(|&&c| !matches!(ast.nodes[c].kind, N::Type | N::Annotation))?;
        let value = number(default).filter(|value| *value < low || *value > high)?;
        let name = node.name.and_then(|s| s.text(ast.source())).unwrap_or("");
        let message = format!("'{name}' goes from {low} to {high}, and {value} is outside of that.");
        Some(Finding { span: ast.nodes[default].span, code: "T010", message, suggestion: None })
    };
    ast.nodes.iter().enumerate().filter_map(outside).collect()
}

/// Checks `@asset(kind)` on parameters and fields: the type, the kind, and that the default names a file `exists` knows.
pub fn check_annotations(ast: &Ast, exists: &dyn Fn(&str) -> bool) -> Vec<Finding> {
    let mut findings = Vec::new();
    let finding = |span, code, message| Finding { span, code, message, suggestion: None };
    for (id, node) in ast.nodes.iter().enumerate() {
        if !is_declared(node.kind) {
            continue;
        }
        let name = node.name.and_then(|s| s.text(ast.source())).unwrap_or("");
        let ty = type_of(ast, id).unwrap_or("dynamic");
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
        if !endings.iter().any(|ending| file_of(&path).to_ascii_lowercase().ends_with(ending)) {
            let message = format!("'{path}' is no {kind}. Its files end with {}.", endings.join(", "));
            findings.push(finding(span, "T010", message));
        } else if !exists(&path) {
            findings.push(finding(span, "T019", format!("The project has no file '{path}'.")));
        }
    }
    findings
}

struct Checker<'a> {
    ast: &'a Ast,
    around: &'a Surroundings<'a>,
    is_3d: bool,
    findings: Vec<Finding>,
}

/// Compares a document with the engine and the project: the types and fields of components, the values they
/// get, and the names of layers and tags.
pub fn check_document<'a>(ast: &'a Ast, around: &'a Surroundings<'a>) -> Vec<Finding> {
    let is_3d = schema::is_3d_document(ast.source());
    let mut checker = Checker { ast, around, is_3d, findings: Vec::new() };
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

/// What to say about a scene or a prefab whose first words aren't the kind of document it is, such as an empty file.
pub fn missing_header(ast: &Ast) -> Option<Finding> {
    let words = || ast.tokens.iter().filter(|t| !t.kind.is_trivia() && t.span.start < t.span.end);
    let mut texts = words().map(|t| t.span.text(ast.source()).unwrap_or(""));
    if matches!(texts.next(), Some("scene" | "prefab")) && matches!(texts.next(), Some("2d" | "3d")) {
        return None;
    }
    let span = words().next().map_or(Span::default(), |t| t.span);
    let message = "A document starts with 'scene 2d', 'scene 3d', 'prefab 2d' or 'prefab 3d'.".into();
    Some(Finding { span, code: "P001", message, suggestion: None })
}

/// The name of `names` that differs from `name` only in capitals and in `_`.
fn respelled<'a>(name: &str, mut names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let letters = |name: &str| name.chars().filter(|&c| c != '_').flat_map(char::to_lowercase).collect::<String>();
    let wanted = letters(name);
    names.find(|known| *known != name && letters(known) == wanted)
}

/// The fields the engine knows of a component or an entity in a document. What reads a document for a game asks here
/// how names are written, so that no game takes what [`check_document`] refuses.
#[derive(Clone, Copy)]
pub struct EngineFields {
    of: &'static str,
    members: &'static [schema::Member],
    keys: [&'static [(&'static str, &'static str, Values)]; 2],
}

impl EngineFields {
    /// `None` for a component of the project.
    pub fn of_component(is_3d: bool, name: &str) -> Result<Option<Self>, String> {
        let schemas: &[&'static EngineSchema] = if is_3d { &[&D3, &D2] } else { &[&D2] };
        if let Some(component) = schemas.iter().find_map(|schema| schema.component(name)) {
            return Ok(Some(Self { of: component.name, members: component.members, keys: [&[], &[]] }));
        }
        let short = name.rsplit('.').next().unwrap_or(name);
        let known = schemas.iter().flat_map(|schema| schema.components).map(|component| component.name);
        respelled(short, known).map_or(Ok(None), |new| Err(is_called(short, new)))
    }

    pub fn of_entity(is_3d: bool) -> Self {
        Self { of: "Entity", members: &[], keys: [if is_3d { POSE_3D } else { POSE_2D }, ENTITY_KEYS] }
    }

    /// Whether the value of the field `name` is one of the known names, which stand without quotes.
    pub fn takes_names(&self, name: &str) -> Result<bool, String> {
        let member = self.members.iter().find(|member| member.name == name && !member.default.is_empty());
        let key = || self.keys.iter().copied().flatten().find(|key| key.0 == name);
        if let Some(ty) = member.map(|member| member.ty).or_else(|| key().map(|key| key.1)) {
            return Ok(matches!(ty.trim_end_matches('?'), "choice" | "tag" | "layer" | "layers"));
        }
        let known = || {
            let members = self.members.iter().filter(|member| !member.default.is_empty());
            members.map(|member| member.name).chain(self.keys.iter().copied().flatten().map(|key| key.0))
        };
        let new = schema::renamed(self.of, name).filter(|new| known().any(|field| field == *new));
        let new = new.or_else(|| respelled(name, known()));
        new.map_or(Ok(false), |new| Err(is_called(name, new)))
    }
}

/// What is wrong with a known name in quotes, if it could stand without them.
pub fn quoted_name(name: &str) -> Option<String> {
    plain_name(name).then(|| quoted(Span::default(), name.to_owned()).message)
}

fn is_called(name: &str, new: &str) -> String {
    format!("'{name}' is called '{new}'.")
}

/// The type of a field, and the values it can have if those have names.
struct Field {
    ty: String,
    values: &'static [&'static str],
    /// Of a component of the engine.
    member: Option<&'static schema::Member>,
}

impl Field {
    fn new(ty: impl Into<String>, values: &'static [&'static str]) -> Self {
        Self { ty: ty.into(), values, member: None }
    }
}

impl Checker<'_> {
    fn schema(&self) -> &'static EngineSchema {
        if self.is_3d { &D3 } else { &D2 }
    }

    /// The HUD of a 3D document has components of the 2D world.
    fn engine_component(&self, name: &str) -> Option<&'static schema::Component> {
        let hud = || D2.component(name).filter(|_| self.is_3d);
        self.schema().component(name).or_else(hud)
    }

    fn error(&mut self, span: Span, code: &'static str, message: String) {
        self.findings.push(Finding { span, code, message, suggestion: None });
    }

    /// Reports a name that is known in other capitals.
    fn respelled<'a>(&mut self, span: Span, name: &str, known: impl Iterator<Item = &'a str>) -> bool {
        let Some(new) = respelled(name, known) else { return false };
        self.findings.push(Finding { span, code: "P007", message: is_called(name, new), suggestion: Some(new.into()) });
        true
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
                N::Unary => is_number(kind(ast, node.children[0])) && text(id).starts_with('-'),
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

    fn property(&mut self, id: NodeId, name: &str, field: Field) {
        let [_, value] = self.ast.nodes[id].children[..] else { return };
        let known = self.findings.len();
        self.value(value, name, &field.ty, field.values);
        let Some(member) = field.member.filter(|_| self.findings.len() == known) else { return };
        let ast = self.ast;
        let is_list = field.ty.starts_with("list<");
        let items = if is_list { ast.nodes[value].children.as_slice() } else { std::slice::from_ref(&value) };
        if is_list && items.len() < member.least {
            let message = format!("'{name}' needs {} items at least, and these are {}.", member.least, items.len());
            return self.error(ast.nodes[value].span, "T010", message);
        }
        for &item in items.iter().filter(|_| member.above_zero) {
            let span = ast.nodes[item].span;
            let number = span.text(ast.source()).and_then(|text| text.replace([' ', '_'], "").parse::<f64>().ok());
            if number.is_some_and(|number| number <= 0.0) {
                let message = match field.ty.ends_with('?') {
                    true => format!("'{name}' has to be more than 0. Leave it out, and the engine works it out."),
                    false if is_list => format!("Everything in '{name}' has to be more than 0."),
                    false => format!("'{name}' has to be more than 0."),
                };
                self.error(span, "T010", message);
            }
        }
    }

    /// Two lists of a component go together, and the items of one that the other has nothing for are left over.
    fn left_over(&mut self, fields: &[(NodeId, Segment)], component: &str) {
        let Some(engine) = self.engine_component(component).filter(|_| !self.around.types.contains_key(component)) else { return };
        let ast = self.ast;
        let written = |name: &str| {
            let (id, _) = fields.iter().find(|(_, key)| key.name == name)?;
            let value = &ast.nodes[*ast.nodes[*id].children.last()?];
            (value.kind == N::List).then_some(value)
        };
        for member in engine.members.iter().filter(|member| !member.belongs_to.is_empty()) {
            let Some(list) = written(member.name) else { continue };
            let default = || engine.members.iter().find(|other| other.name == member.belongs_to).map_or(0, |other| other.default_length());
            let most = written(member.belongs_to).map_or_else(default, |other| other.children.len());
            if let Some(&first) = list.children.get(most) {
                let message = format!("'{}' has {} items and '{}' only {most}, so this one belongs to nothing.", member.name, list.children.len(), member.belongs_to);
                self.error(ast.nodes[first].span, "T010", message);
            }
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
        if !own.contains_key(name) && self.engine_component(name).is_none() {
            // Nothing else is known of one that is in the wrong world.
            let schema = self.schema();
            if D3.component(name).is_some() {
                let message = format!("'{name}' is for a 3D document, and this one is 2D.");
                self.error(component.ty.span, "R001", message);
            } else {
                let known = schema.components.iter().map(|c| c.name).chain(own.keys().map(String::as_str));
                if self.respelled(component.ty.span, name, known.clone()) {
                    return;
                }
                let mut message = format!("There is no component '{name}'.");
                if let Some(own) = crate::names::part_elsewhere(name, self.is_3d) {
                    let suggestion = match own {
                        Ok(own) => Some(own),
                        Err(more) => {
                            message.push_str(&format!(" {more}."));
                            None
                        }
                    };
                    self.findings.push(Finding { span: component.ty.span, code: "R001", message, suggestion });
                    return;
                }
                self.findings.push(Finding::unknown(component.ty.span, "R001", message, name, known));
            }
            return;
        }
        for (child, key) in &fields {
            if let Some(field) = self.field(key, name) {
                self.property(*child, &key.name, field);
                if NAMES_AN_ENTITY.contains(&(name, &key.name)) && !own.contains_key(name) {
                    self.names_an_entity(*child);
                }
            }
        }
        self.left_over(&fields, name);
    }

    /// Nothing gives an entity a name but a scene or a prefab, so one that none of them has is never found in the game.
    fn names_an_entity(&mut self, property: NodeId) {
        let Some(&value) = self.ast.nodes[property].children.last() else { return };
        let Some(name) = literal_text(self.ast, value).filter(|name| !name.is_empty()) else { return };
        let Some(known) = self.around.names else { return };
        if !known.contains(&*name) {
            let message = format!("The project has no entity '{name}'.");
            self.findings.push(Finding::unknown(self.ast.nodes[value].span, "T019", message, &name, known.iter().copied()));
        }
    }

    /// The field of a component called `key`, or a finding.
    fn field(&mut self, key: &Segment, component: &str) -> Option<Field> {
        let known: Vec<&str>;
        if let Some(own) = self.around.types.get(component) {
            if let Some(field) = own.children.get(&key.name) {
                return Some(Field::new(field.ty.clone(), &[]));
            }
            if own.open {
                return None;
            }
            known = own.children.keys().map(String::as_str).collect();
        } else {
            let members = self.engine_component(component)?.members;
            let fields = || members.iter().filter(|m| !m.default.is_empty());
            if let Some(field) = fields().find(|m| m.name == key.name) {
                return Some(Field { member: Some(field), ..Field::new(field.ty, field.values) });
            }
            if let Some(finding) = Finding::renamed(key.span, component, &key.name)
                && fields().any(|m| Some(m.name) == finding.suggestion.as_deref())
            {
                self.findings.push(finding);
                return None;
            }
            known = fields().map(|m| m.name).collect();
        }
        if self.respelled(key.span, &key.name, known.iter().copied()) {
            return None;
        }
        let message = format!("{component} has no field '{}'.", key.name);
        self.findings.push(Finding::unknown(key.span, "T003", message, &key.name, known.iter().copied()));
        None
    }

    /// The same of an entity. `body.mass` and `Arm.at` change what its prefab says.
    fn entity_field(&mut self, path: &[Segment], entity: Option<&Place>) -> Option<Field> {
        let (key, rest) = path.split_first()?;
        if rest.is_empty() {
            let pose = if self.is_3d { POSE_3D } else { POSE_2D };
            let keys = || pose.iter().chain(ENTITY_KEYS);
            if let Some((_, ty, values)) = keys().find(|(name, ..)| *name == key.name) {
                return Some(Field::new(*ty, values));
            }
            if let Some(finding) = Finding::renamed(key.span, "Entity", &key.name)
                && keys().any(|(name, ..)| Some(*name) == finding.suggestion.as_deref())
            {
                self.findings.push(finding);
                return None;
            }
            if key.name == "size" {
                let message = "A 3D entity has no 'size'. A block or a collider has one.".into();
                self.error(key.span, "T003", message);
                return None;
            }
            let known = keys().map(|(name, ..)| *name);
            if self.respelled(key.span, &key.name, known.clone()) {
                return None;
            }
            let message = format!("An entity has no '{}'.", key.name);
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
        let (ty, may_miss) = (ty.trim_end_matches('?'), ty.ends_with('?'));
        let found = match node.kind {
            N::Name | N::Literal | N::Tuple | N::List => kind(ast, id),
            N::Unary => kind(ast, node.children[0]),
            N::Group => "a vector",
            N::Member => "text",
            N::Object => "an object",
            _ => return,
        };
        // An entity can take back what its prefab says.
        if may_miss && found == "null" {
            return;
        }
        let text = literal_text(ast, id).or_else(|| {
            matches!(node.kind, N::Name | N::Member).then(|| node.span.text(ast.source()).map(str::to_owned)).flatten()
        });
        // The engine keeps numbers with 32 bits, and one that is larger would be no number there.
        for token in ast.tokens_in(node.span) {
            let number = token.span.text(ast.source()).unwrap_or("").replace('_', "");
            if matches!(token.kind, TokenKind::Decimal | TokenKind::Real)
                && number.parse::<f64>().is_ok_and(|number| number > f64::from(f32::MAX))
            {
                return self.error(token.span, "T010", format!("{number} is too large, a number goes up to about 3.4e38."));
            }
        }
        if let Some(item) = ty.strip_prefix("list<").and_then(|ty| ty.strip_suffix('>')) {
            if found != "a list" {
                let such = match item {
                    "vec3" => "points such as `[(0, 0, 0), (4, 0, 0)]`",
                    "vec2" => "points such as `[(0, 0), (4, 0)]`",
                    "float" | "int" => "numbers such as `[4, 2.5]`",
                    _ => "values in `[ ]`",
                };
                return self.error(node.span, "T010", format!("'{name}' is a list of {such}, and this is {found}."));
            }
            for (at, &one) in node.children.iter().enumerate() {
                self.value(one, &format!("{name}[{at}]"), item, values);
            }
            return;
        }
        let entries = node.children.len();
        let list = matches!(found, "a vector" | "a list");
        let hex = ast.tokens_in(node.span).first().is_some_and(|t| t.kind == TokenKind::Hex);
        let wanted = match ty {
            "angle" | "duration" | "frames" if is_number(found) => {
                let (what, unit) = match ty {
                    "angle" => ("an angle", "deg"),
                    "duration" => ("a duration", "s"),
                    _ => ("a number of frames", "fr"),
                };
                if what == found {
                    return;
                }
                let help = match (found, node.span.text(ast.source())) {
                    ("a number", Some(number)) if !hex => format!(" Write `{number}{unit}`."),
                    _ => String::new(),
                };
                let message = format!("'{name}' is {what}, and this is {found}.{help}");
                return self.error(node.span, "T010", message);
            }
            "angle" => "an angle such as `90deg`",
            "duration" => "a duration such as `0.5s`",
            "frames" => "a number of frames such as `4fr`",
            "length" if matches!(found, "a number" | "a length") => return,
            "length" => "a length such as `8px`",
            "float" | "f32" | "f64" | "number" | "int" | "i64" | "u8" | "byte" if found != "a number" => "a number",
            "bool" if found != "a boolean" => "true or false",
            "text" | "tag" | "asset" if found != "text" => "text",
            "vec2" if !list || entries != 2 => "two numbers like (1, 2)",
            "vec3" if !list || entries != 3 => "three numbers like (1, 2, 3)",
            "vec4" if !list || entries != 4 => "four numbers like (1, 2, 3, 4)",
            // A plain number would be the strength of a light, which is not what a color is.
            "color" if !(hex || list && matches!(entries, 3 | 4)) => {
                "a colour like 0xffb46b or (1, 0.7, 0.4)"
            }
            // Layouts read how much of it is seen from two more digits. Scenes have only the value, which doesn't tell them apart.
            "color" if hex && node.span.text(ast.source()).is_some_and(|text| text.trim_start_matches("0x").len() > 6) => {
                let message = format!("'{name}' has six digits, 0xrrggbb. How much of it is seen is the last of four numbers, as in (1, 0.7, 0.4, 0.5).");
                return self.error(node.span, "T010", message);
            }
            "layers" => return self.layers(id, name, found),
            "layer" if !matches!(found, "a number" | "text") => "a layer",
            "choice" if found != "text" => "one of its names",
            _ => "",
        };
        let span = node.span;
        if !wanted.is_empty() {
            return self.error(span, "T010", format!("'{name}' is {wanted}, and this is {found}{}.", match entries {
                1.. if list => format!(" of {entries}"),
                _ => String::new(),
            }));
        }
        // Horizon reads the numbers of a vector without units, also the three turns of `rotation` in 3D.
        if matches!(ty, "vec2" | "vec3" | "vec4" | "color") && list {
            for &part in &node.children {
                let found = kind(ast, part);
                if !matches!(found, "a number" | "a value") {
                    let help = if found == "an angle" { " Write the degrees without `deg`." } else { "" };
                    let message = format!("'{name}' is made of plain numbers, and this is {found}.{help}");
                    return self.error(ast.nodes[part].span, "T010", message);
                }
            }
        }
        let Some(text) = text else { return };
        if ty == "asset" && node.kind == N::Member {
            let message = format!("'{name}' is a file, and its path stands in quotes, as in `\"assets/sprites/coin.png\"`.");
            return self.error(span, "T010", message);
        }
        // Without an ending it is a name of the engine's own, such as `cube`.
        if ty == "asset"
            && text.rsplit('/').next().is_some_and(|name| name.contains('.'))
            && let Some(message) = (self.around.missing)(&text)
        {
            self.error(span, "T019", message);
        }
        let count = self.findings.len();
        if let Some(cases) = self.around.declared.enums.get(ty) {
            if !cases.contains(&text) {
                let message = format!("{ty} has no '{text}'.");
                self.findings.push(Finding::unknown(span, "T010", message, &text, cases.iter().map(String::as_str)));
            }
        } else if ty != "layer" || text != "all" {
            self.findings.extend(unknown_name(span, &text, ty, values, self.around.declared));
        }
        let named = matches!(ty, "choice" | "tag" | "layer") || self.around.declared.enums.contains_key(ty);
        if named && self.findings.len() == count {
            self.unquoted(id);
        }
    }

    /// The names a value is chosen from stand without quotes.
    fn unquoted(&mut self, id: NodeId) {
        if let Some(name) = literal_text(self.ast, id).filter(|name| plain_name(name)) {
            self.findings.push(quoted(self.ast.nodes[id].span, name));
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
                    let layer_name = literal_text(ast, layer).unwrap_or_else(|| text.to_owned());
                    match unknown_name(span, &layer_name, "layers", &[], self.around.declared) {
                        Some(finding) => self.findings.push(finding),
                        None => self.unquoted(layer),
                    }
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

/// Whether a [`kind`] is written with digits.
fn is_number(kind: &str) -> bool {
    matches!(kind, "a number" | "an angle" | "a duration" | "a number of frames" | "a length")
}

/// What a value of a document is, in the words Horizon has for it.
fn kind(ast: &Ast, id: NodeId) -> &'static str {
    let node = &ast.nodes[id];
    match node.kind {
        N::Tuple => "a vector",
        N::List => "a list",
        N::Name => "text",
        N::Unary => kind(ast, node.children[0]),
        _ => match ast.tokens_in(node.span).first().map(|t| t.kind) {
            Some(TokenKind::String) => "text",
            Some(TokenKind::Decimal | TokenKind::Hex | TokenKind::Real) => "a number",
            Some(TokenKind::Measure) => match node.span.text(ast.source()).unwrap_or("").trim_start_matches(|c: char| {
                c.is_ascii_digit() || matches!(c, '-' | '.' | '_' | '+')
            }) {
                "deg" => "an angle",
                "s" | "ms" => "a duration",
                "fr" => "a number of frames",
                _ => "a length",
            },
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
            "prefab 2d\nnamespace player;\nentity Player { entity Muzzle {} }",
            "prefab 2d\nnamespace player;\n{ entity Player { entity Muzzle {} } }",
        ] {
            let parsed = hidl_syntax::parse(text, Default::default());
            assert!(parsed.errors.is_empty(), "{text} {:?}", parsed.errors);
            let tree = document_tree(&parsed.ast).unwrap();
            assert_eq!(tree.entities.len(), 1, "{text}");
        }
    }
}
