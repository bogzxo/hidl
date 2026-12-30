//! Authored scene and prefab declarations, before resolving inheritance.
use crate::gameplay::{
    Declared, Finding, Place, literal_text, plain_name, quoted,
    schema::{self, D2, D3, EngineSchema},
    type_of, unknown_name,
};
use hidl_syntax::presets::Kind;
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span, TokenKind, files::file_of, spoken};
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

/// The fields that stand in the body of a component, each followed by those that stand in its block.
fn written_fields(ast: &Ast, body: &[NodeId]) -> Vec<Vec<Segment>> {
    let mut fields = vec![];
    for &id in body.iter().filter(|&&id| matches!(ast.nodes[id].kind, N::Property | N::Binding | N::Computed)) {
        let Some(path) = keys(ast, id) else { continue };
        fields.push(path.clone());
        for &inside in block(ast, id) {
            fields.extend(keys(ast, inside).map(|own| [&path[..], &own].concat()));
        }
    }
    fields
}

/// The lines in the block that a property has as its value, or none if it has another value.
pub fn block(ast: &Ast, property: NodeId) -> &[NodeId] {
    let value = ast.nodes[property].children.last().map(|&value| &ast.nodes[value]).filter(|value| value.kind == N::Object);
    let Some(value) = value else { return &[] };
    let body = value.children.last().map(|&body| &ast.nodes[body]).filter(|body| body.kind == N::Body);
    &body.unwrap_or(value).children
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
        fields: written_fields(ast, &body.children),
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
    Some(DocumentTree {
        kind,
        is_3d: schema::is_3d_document(ast.source()),
        entities: doc.children.iter().filter_map(|&id| entity(ast, id)).collect(),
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
                        () if annotation(ast, child, "color").is_some() => "color".into(),
                        () if annotation(ast, child, "asset").is_some() => "asset".into(),
                        () => type_of(ast, child).unwrap_or_else(|| "dynamic".into()),
                    };
                    place.children.insert(name.into(), Place { ty: ty.into_owned(), ..Place::default() });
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

/// Checks `@asset(kind)` on parameters and fields: the type, the kind, and that the default names a file `exists` knows.
pub fn check_annotations(ast: &Ast, exists: &dyn Fn(&str) -> bool) -> Vec<Finding> {
    let mut findings = Vec::new();
    let finding = |span, code, message| Finding { span, code, message, suggestion: None };
    for (id, node) in ast.nodes.iter().enumerate() {
        if !is_declared(node.kind) {
            continue;
        }
        let name = node.name.and_then(|s| s.text(ast.source())).unwrap_or("");
        let ty = type_of(ast, id).unwrap_or_else(|| "dynamic".into());
        let Some(asset) = annotation(ast, id, "asset") else {
            continue;
        };
        let span = ast.nodes[asset].span;
        if ty != "text" {
            findings.push(finding(span, "T010", format!("@asset requires text, but '{name}' is {ty}.")));
            continue;
        }
        let kind = ast.tokens_in(span).iter().find(|t| t.kind == TokenKind::String);
        let kind = kind.and_then(|t| t.span.text(ast.source())).map_or("", |t| t.trim_matches('"'));
        let Some((_, endings)) = ASSET_KINDS.iter().find(|(known, _)| *known == kind) else {
            let message = format!("Unknown @asset kind '{kind}'.");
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
            let message = format!("'{path}' isn't a {kind}. Supported extensions: {}.", endings.join(", "));
            findings.push(finding(span, "T010", message));
        } else if !exists(&path) {
            findings.push(finding(span, "T019", format!("File '{path}' not found in the project.")));
        }
    }
    findings
}

struct Checker<'a> {
    ast: &'a Ast,
    around: &'a Surroundings<'a>,
    is_3d: bool,
    findings: Vec<Finding>,
    names: Vec<ProjectName>,
}

/// Where a file says a name that `project.hor` or a script declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectName {
    pub span: Span,
    /// What it is one of: `tag`, `layer`, `action` or `component`.
    pub of: &'static str,
    pub name: String,
}

/// Compares a document with the engine and the project: the types and fields of components, the values they
/// get, and the names of layers and tags. First comes what no game can read, whatever the project has.
pub fn check_document<'a>(ast: &'a Ast, around: &'a Surroundings<'a>) -> Vec<Finding> {
    let mut findings = unreadable(ast);
    let apart = |a: Span, b: Span| a.end < b.start || b.end < a.start;
    let more = checked(ast, around).findings.into_iter();
    let more: Vec<_> = more.filter(|more| findings.iter().all(|one: &Finding| apart(one.span, more.span))).collect();
    findings.extend(more);
    findings
}

/// The fields and values of a preset against those that the component of a scene has.
pub(crate) fn check_preset(kind: Kind, ast: &Ast, missing: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let (declared, types) = (Declared::default(), BTreeMap::new());
    let around = Surroundings { declared: &declared, types: &types, entity: &|_| None, missing, names: None };
    let mut checker = Checker { ast, around: &around, is_3d: true, findings: vec![], names: vec![] };
    let block = ast.nodes.iter().position(|node| node.kind == N::Construction);
    let fields = block.map_or(vec![], |block| checker.fields(block));
    for (property, key) in &fields {
        let Some(field) = checker.field(key, kind.component()) else { continue };
        if let Some(group) = field.member.filter(|member| member.is_group()) {
            checker.group(*property, group);
        } else if crate::presets::takes(kind, &key.name) {
            checker.property(*property, &key.name, field);
        } else {
            let (what, whose) = match kind {
                Kind::Environment => ("preset", "scene"),
                Kind::Material => ("material file", "entity"),
            };
            let message = format!("'{}' isn't allowed in a {what}. Set it in the `{}` of the {whose}.", key.name, kind.component());
            checker.error(key.span, "T003", message);
        }
    }
    if kind == Kind::Material {
        let builds_on = block.is_some_and(|block| ast.nodes[block].children.len() > 2);
        checker.against_each_other(&fields, kind.component());
        checker.surface(&fields, !builds_on);
    }
    checker.findings
}

/// The tags and layers that a document names, in its entities and in the fields of their components.
pub fn names_in_document<'a>(ast: &'a Ast, around: &'a Surroundings<'a>) -> Vec<ProjectName> {
    checked(ast, around).names
}

fn checked<'a>(ast: &'a Ast, around: &'a Surroundings<'a>) -> Checker<'a> {
    let is_3d = schema::is_3d_document(ast.source());
    let mut checker = Checker { ast, around, is_3d, findings: Vec::new(), names: Vec::new() };
    for (id, _) in ast.nodes.iter().enumerate().filter(|(_, node)| node.kind == N::Entity) {
        checker.entity(id);
    }
    for scene in ast.nodes.iter().filter(|node| node.kind == N::Scene) {
        for &id in scene.children.iter().filter(|&&id| ast.nodes[id].kind == N::Construction) {
            checker.settings(id);
        }
    }
    checker
}

/// What no game can read in a scene or a prefab, such as a file without its first words or a prefab with two entities
/// at its top.
pub fn unreadable(ast: &Ast) -> Vec<Finding> {
    let mistakes = hidl_syntax::documents::mistakes(ast).into_iter();
    mistakes.map(|one| Finding { span: one.span, code: one.code, message: one.message, suggestion: None }).collect()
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
    members: [&'static [schema::Member]; 2],
}

impl EngineFields {
    /// `None` for a component of the project.
    pub fn of_component(is_3d: bool, name: &str) -> Result<Option<Self>, String> {
        let schemas: &[&'static EngineSchema] = if is_3d { &[&D3, &D2] } else { &[&D2] };
        // Until the engine has it a project can have one of its own with that name.
        let known = schemas.iter().find_map(|schema| schema.component(name)).filter(|component| schema::not_yet(component.name).is_none());
        if let Some(component) = known {
            return Ok(Some(Self { of: component.name, members: [component.members, &[]] }));
        }
        let short = name.rsplit('.').next().unwrap_or(name);
        let known = schemas.iter().flat_map(|schema| schema.usable()).map(|component| component.name);
        respelled(short, known).map_or(Ok(None), |new| Err(is_called(short, new)))
    }

    pub fn of_entity(is_3d: bool) -> Self {
        Self { of: "Entity", members: schema::entity_keys(is_3d) }
    }

    /// Whether the value of the field `name` is one of the known names, which stand without quotes.
    pub fn takes_names(&self, name: &str) -> Result<bool, String> {
        let members = || self.members.iter().copied().flatten().filter(|member| !member.default.is_empty());
        if let Some(member) = members().find(|member| member.name == name) {
            return Ok(matches!(member.ty.trim_end_matches('?'), "choice" | "tag" | "tags" | "layer" | "layers"));
        }
        let known = || members().map(|member| member.name);
        let new = schema::renamed(self.of, name).filter(|new| known().any(|field| field == *new));
        match (new.or_else(|| respelled(name, known())), schema::in_a_group(self.members[0], name)) {
            (Some(new), _) => Err(is_called(name, new)),
            (None, Some((group, field))) => Err(in_the_block(name, group, field)),
            (None, None) => Ok(false),
        }
    }

    /// The fields in the group `name`, which stand in a block of their own. `None` for a field that is no group.
    pub fn group(&self, name: &str) -> Option<Self> {
        let group = self.members.iter().copied().flatten().find(|member| member.name == name && member.is_group())?;
        Some(Self { of: group.ty, members: [group.members, &[]] })
    }
}

/// What to say of a field of a component that belongs into the block of a group.
fn in_the_block(name: &str, group: &schema::Member, field: &schema::Member) -> String {
    format!("'{name}' belongs in the block of `{0}`, for example `{0}: {{ {1}: {2} }}`.", group.name, field.name, field.default)
}

/// What is wrong with a known name in quotes, if it could stand without them.
pub fn quoted_name(name: &str) -> Option<String> {
    plain_name(name).then(|| quoted(Span::default(), name.to_owned()).message)
}

fn is_called(name: &str, new: &str) -> String {
    format!("Use '{new}' instead of '{name}'.")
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
        self.paths(&body.children);
        let mut edit_layers = 0;
        for &child in &body.children {
            match ast.nodes[child].kind {
                N::Entity | N::Remove => {}
                N::Construction => {
                    let Some(component) = component(ast, child) else { continue };
                    let ty = component.ty.name.rsplit('.').next().unwrap_or("");
                    if self.is_3d && ty == "TerrainEditLayer3D" && !self.around.types.contains_key(ty) {
                        edit_layers += 1;
                        if edit_layers == 9 {
                            self.error(component.ty.span, "T010", "An entity can have up to eight `TerrainEditLayer3D` components.".into());
                        }
                    }
                    self.component(child, component);
                }
                N::Property => {
                    let whole = node.name.and_then(|name| (self.around.entity)(name));
                    if let Some(path) = keys(ast, child)
                        && let Some(field) = self.entity_field(&path, whole)
                    {
                        match field.member.filter(|member| member.is_group()) {
                            Some(group) => self.path_to_a_group(child, &path, group),
                            None => self.property(child, &path[path.len() - 1].name, field),
                        }
                    }
                }
                // `unreadable` tells of anything else.
                _ => {}
            }
        }
    }

    /// What a scene says of itself before its entities.
    fn settings(&mut self, id: NodeId) {
        let members = schema::settings(self.is_3d);
        for (child, key) in self.fields(id) {
            let names = members.iter().map(|member| member.name);
            let Some(member) = members.iter().find(|member| member.name == key.name) else {
                if !self.respelled(key.span, &key.name, names.clone()) {
                    let message = format!("Unknown scene setting '{}'.", key.name);
                    self.findings.push(Finding::unknown(key.span, "T003", message, &key.name, names));
                }
                continue;
            };
            let Some(&value) = self.ast.nodes[child].children.last() else { continue };
            let is_plain = || number(self.ast, value).is_some_and(|color| (0.0..=16_777_215.0).contains(&color) && color.fract() == 0.0);
            if member.ty != "color" || is_plain() {
                self.property(child, member.name, Field { member: Some(member), ..Field::new(member.ty, member.values) });
            } else {
                let message = format!("'{}' must be an RGB color such as `0x203040`. Transparency isn't supported.", member.name);
                self.error(self.ast.nodes[value].span, "T010", message);
            }
        }
    }

    /// The fields of a component, one for each name.
    fn fields(&self, id: NodeId) -> Vec<(NodeId, Segment)> {
        let ast = self.ast;
        let body = ast.nodes[id].children.last().map_or(&[][..], |&body| &ast.nodes[body].children);
        let mut fields: Vec<(NodeId, Segment)> = vec![];
        for &child in body.iter().filter(|&&child| ast.nodes[child].kind == N::Property) {
            let Some([key]) = keys(ast, child).and_then(|keys| <[Segment; 1]>::try_from(keys).ok()) else { continue };
            if !fields.iter().any(|(_, other)| other.name == key.name) {
                fields.push((child, key));
            }
        }
        fields
    }

    fn property(&mut self, id: NodeId, name: &str, field: Field) {
        let [_, value] = self.ast.nodes[id].children[..] else { return };
        let known = self.findings.len();
        self.value(value, name, &field.ty, &field);
        let Some(member) = field.member.filter(|_| self.findings.len() == known) else { return };
        let ast = self.ast;
        let is_list = field.ty.starts_with("list<");
        let items = if is_list { ast.nodes[value].children.as_slice() } else { std::slice::from_ref(&value) };
        if is_list && items.len() < member.least {
            let message = format!("'{name}' requires at least {} items, found {}.", member.least, items.len());
            return self.error(ast.nodes[value].span, "T010", message);
        }
        for &item in items.iter().filter(|_| member.above_zero) {
            let span = ast.nodes[item].span;
            if number(ast, item).is_some_and(|number| number <= 0.0) {
                let message = match field.ty.ends_with('?') {
                    true => format!("'{name}' must be greater than 0, or omitted."),
                    false if is_list => format!("All values of '{name}' must be greater than 0."),
                    false => format!("'{name}' must be greater than 0."),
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
                let message = format!("'{}' has {} items, but '{}' only has {most}.", member.name, list.children.len(), member.belongs_to);
                self.error(ast.nodes[first].span, "T010", message);
            }
        }
    }

    fn component(&mut self, id: NodeId, component: Component) {
        let ast = self.ast;
        let fields = self.fields(id);
        let name = component.ty.name.rsplit('.').next().unwrap_or("");
        let own = self.around.types;
        if !own.contains_key(name) && self.engine_component(name).is_none() {
            // Nothing else is known of one that is in the wrong world.
            let schema = self.schema();
            if D3.component(name).is_some() {
                let message = format!("'{name}' is only available in 3D, but this document is 2D.");
                self.error(component.ty.span, "R001", message);
            } else {
                let known = schema.usable().map(|c| c.name).chain(own.keys().map(String::as_str));
                if self.respelled(component.ty.span, name, known.clone()) {
                    return;
                }
                let mut message = format!("Unknown component '{name}'.");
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
        if !own.contains_key(name)
            && let Some(message) = schema::not_yet(name)
        {
            self.error(component.ty.span, "R001", message);
        }
        for (child, key) in &fields {
            if let Some(field) = self.field(key, name) {
                if let Some(group) = field.member.filter(|member| member.is_group()) {
                    self.group(*child, group);
                    continue;
                }
                self.property(*child, &key.name, field);
                if NAMES_AN_ENTITY.contains(&(name, &key.name)) && !own.contains_key(name) {
                    self.names_an_entity(*child);
                }
            }
        }
        self.left_over(&fields, name);
        if !own.contains_key(name) {
            self.against_each_other(&fields, name);
            if name == "Material3D" {
                // The rest may stand in its file or come from the textures of the model.
                let is_whole = !fields.iter().any(|(_, key)| matches!(&*key.name, "material" | "model_maps"));
                self.surface(&fields, is_whole);
            }
        }
    }

    /// Fields of a material that can't be there together, and those that nothing comes of. `is_whole` says that nothing else adds
    /// to these fields.
    fn surface(&mut self, fields: &[(NodeId, Segment)], is_whole: bool) {
        let ast = self.ast;
        let group = |name: &str| fields.iter().find(|(_, key)| key.name == name);
        let inside = |name: &str, field: &str| {
            let (id, key) = self.fields_of(group(name)?.0).into_iter().find(|(_, key)| key.name == field)?;
            Some((key.span, *ast.nodes[id].children.last()?))
        };
        let is = |name: &str, field: &str, test: &dyn Fn(f64) -> bool| {
            inside(name, field).and_then(|(_, value)| number(ast, value)).is_some_and(test)
        };
        let word = |value: NodeId| spoken(ast.nodes[value].span.text(ast.source()).unwrap_or("")).into_owned();
        let above_zero = |number: f64| number > 0.0;
        let is_woven = inside("fabric", "weave").is_some_and(|(_, value)| word(value) != "none");
        // Each of these has a way of its own to answer to light, and a surface has one.
        let responses = [
            ("glass", is("glass", "opacity", &|opacity| opacity < 1.0)),
            ("skin", is("skin", "depth", &above_zero)),
            ("fabric", is_woven || is("fabric", "fuzz", &above_zero)),
            ("brushed", is("brushed", "strength", &above_zero)),
            ("coat", is("coat", "strength", &above_zero)),
        ];
        let mut used: Vec<_> = responses.iter().filter(|(_, is_used)| *is_used).filter_map(|(name, _)| Some((*name, group(name)?.1.span))).collect();
        used.sort_by_key(|(_, span)| span.start);
        let mut wrong: Vec<(Span, String)> = vec![];
        if let [(first, _), (second, span), ..] = used[..] {
            wrong.push((span, format!("'{first}' and '{second}' can't be used together. A surface has only one of `coat`, `fabric`, `skin`, `brushed` and `glass`.")));
        }
        let has_file = |(_, value): &(Span, NodeId)| !matches!(ast.nodes[*value].span.text(ast.source()), Some("\"\""));
        if inside("maps", "orm").is_some_and(|orm| has_file(&orm)) {
            for part in ["occlusion", "roughness", "metallic"] {
                if let Some((span, _)) = inside("maps", part).filter(has_file) {
                    wrong.push((span, format!("'orm' already contains '{part}'. Use only one of them.")));
                }
            }
        }
        let tile = group("tile_size").filter(|(id, _)| ast.nodes[*id].children.last().and_then(|&value| number(ast, value)).is_some_and(above_zero));
        if let (Some((_, one)), Some((_, other))) = (group("uv_scale"), tile) {
            let later = if one.span.start > other.span.start { one } else { other };
            wrong.push((later.span, "'uv_scale' and 'tile_size' set the same value. Use only one of them.".into()));
        }
        if is_whole {
            let has_height = inside("maps", "height").is_some_and(|height| has_file(&height));
            if let Some((_, key)) = group("displacement").filter(|_| !has_height && is("displacement", "depth", &above_zero)) {
                wrong.push((key.span, "`displacement` requires a height map. Add `maps: { height: \"….png\" }`.".into()));
            }
            let is_sheer = is("sheer", "denier", &above_zero) || is("sheer", "coverage", &|part| part < 1.0);
            if let Some((_, key)) = group("sheer").filter(|_| is_sheer && group("fabric").is_none()) {
                wrong.push((key.span, "`sheer` requires `fabric`. Add `fabric: { weave: knit }`.".into()));
            }
        }
        wrong.into_iter().for_each(|(span, message)| self.error(span, "T010", message));
    }

    /// The fields in the block of a group.
    fn fields_of(&self, group: NodeId) -> Vec<(NodeId, Segment)> {
        let lines = block(self.ast, group).iter().filter(|&&line| self.ast.nodes[line].kind == N::Property);
        lines.filter_map(|&line| Some((line, <[Segment; 1]>::try_from(keys(self.ast, line)?).ok()?.into_iter().next()?))).collect()
    }

    /// The block of a group of fields.
    fn group(&mut self, property: NodeId, group: &'static schema::Member) {
        let ast = self.ast;
        let Some(&value) = ast.nodes[property].children.last() else { return };
        if ast.nodes[value].kind != N::Object {
            let (field, meant) = self.meant_in(group, value);
            let message = format!("'{0}' is a group of fields and must be a block, for example `{0}: {{ {field}: {meant} }}`.", group.name);
            return self.error(ast.nodes[value].span, "T010", message);
        }
        for &line in block(ast, property).iter().filter(|&&line| ast.nodes[line].kind == N::Property) {
            // `unreadable` tells of a path.
            let Some([key]) = keys(ast, line).and_then(|path| <[Segment; 1]>::try_from(path).ok()) else { continue };
            if let Some(field) = self.field(&key, group.ty) {
                self.property(line, &key.name, field);
            }
        }
    }

    /// The field of a group that somebody means who gives the group itself a value, such as `mode` with `sky: color`, and
    /// that value.
    fn meant_in(&self, group: &'static schema::Member, value: NodeId) -> (&'static str, String) {
        let text = self.ast.nodes[value].span.text(self.ast.source()).unwrap_or("");
        let chosen = group.members.iter().find(|member| member.values.iter().any(|known| *known == spoken(text)));
        let first = group.members.iter().find(|member| member.name == group.first_of_group());
        match (chosen, first) {
            (Some(member), _) => (member.name, spoken(text).into_owned()),
            (None, Some(member)) if member.ty == "float" && number(self.ast, value).is_some() => (member.name, text.into()),
            // A switch that such a group had once, as in `bloom: false`.
            (None, Some(member)) if text == "false" && member.ty == "float" => (member.name, "0".into()),
            (None, first) => first.map_or(("", String::new()), |member| (member.name, member.default.into())),
        }
    }

    /// Fields that a component can't have beside each other, and numbers that nothing can be made of.
    fn against_each_other(&mut self, fields: &[(NodeId, Segment)], component: &str) {
        let ast = self.ast;
        let written = |name: &str| fields.iter().find(|(_, key)| key.name == name);
        for (_, [first, second]) in schema::ONE_OF_TWO.iter().filter(|(of, _)| *of == component) {
            if let (Some((_, one)), Some((_, other))) = (written(first), written(second)) {
                let later = if one.span.start > other.span.start { one } else { other };
                self.error(later.span, "T010", format!("'{first}' and '{second}' set the same value. Use only one of them."));
            }
        }
        for (_, field, refused, why) in schema::NOT_THESE.iter().filter(|(of, ..)| *of == component) {
            let Some(&value) = written(field).and_then(|(id, _)| ast.nodes[*id].children.last()) else { continue };
            if number(ast, value).is_some_and(|number| number.fract() == 0.0 && refused.contains(&(number as i64))) {
                self.error(ast.nodes[value].span, "T010", format!("'{field}' {why}"));
            }
        }
    }

    /// What no curve can be made of, and a second one on the same entity, which nobody would ask.
    fn paths(&mut self, body: &[NodeId]) {
        let ast = self.ast;
        let of = |ty: &'static str| {
            let is_own = self.around.types.contains_key(ty);
            body.iter().filter_map(move |&id| Some((id, component(ast, id).filter(|c| !is_own && c.ty.name == ty)?)))
        };
        let (all, is_river): (Vec<_>, _) = (of("Path3D").collect(), of("River3D").next().is_some());
        for (index, (id, path)) in all.iter().enumerate() {
            if index > 0 {
                let message = format!("An entity can only have one `Path3D`. This one already has '{}'.", all[0].1.name.name);
                self.error(path.name.span, "P004", message);
            }
            let fields = self.fields(*id);
            let written = |name: &str| fields.iter().find(|(_, key)| key.name == name).and_then(|(id, _)| ast.nodes[*id].children.last().copied());
            let closed = written("closed").filter(|&id| ast.nodes[id].span.text(ast.source()) == Some("true"));
            if let Some(closed) = closed.filter(|_| is_river) {
                let message = "A river can't use a `closed` `Path3D`.".into();
                self.error(ast.nodes[closed].span, "T010", message);
            }
            let Some(points) = written("points").map(|id| &ast.nodes[id]).filter(|points| points.kind == N::List) else { continue };
            let numbers = |&id: &NodeId| ast.nodes[id].children.iter().map(|&id| number(ast, id)).collect::<Option<Vec<_>>>();
            // One that isn't written right is told already, and so are fewer than two.
            let Some(places) = points.children.iter().map(numbers).collect::<Option<Vec<_>>>() else { continue };
            let mut apart: Vec<Vec<f64>> = vec![];
            for place in places {
                if !apart.contains(&place) {
                    apart.push(place);
                }
            }
            let (least, what) = if closed.is_some() { (3, "A `closed` path requires at least three points") } else { (2, "A path requires at least two points") };
            if points.children.len() >= 2 && apart.len() < least {
                self.error(points.span, "T010", format!("{what} in different places, found {}.", apart.len()));
            }
        }
    }

    /// Nothing gives an entity a name but a scene or a prefab, so one that none of them has is never found in the game.
    fn names_an_entity(&mut self, property: NodeId) {
        let Some(&value) = self.ast.nodes[property].children.last() else { return };
        let Some(name) = literal_text(self.ast, value).filter(|name| !name.is_empty()) else { return };
        let Some(known) = self.around.names else { return };
        if !known.contains(&*name) {
            let message = format!("Entity '{name}' not found in the project.");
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
            let group = self.schema().group(component);
            let members = group.map(|group| group.members).or_else(|| self.engine_component(component).map(|engine| engine.members));
            // What a list of blocks has in each of them.
            let members = members.or_else(|| self.schema().shape(component))?;
            let fields = || members.iter().filter(|m| !m.default.is_empty());
            if let Some(field) = fields().find(|m| m.name == key.name) {
                return Some(Field { member: Some(field), ..Field::new(field.ty, field.values) });
            }
            if let Some((finding, new)) = Finding::renamed(key.span, component, &key.name)
                && fields().any(|m| m.name == new)
            {
                self.findings.push(finding);
                return None;
            }
            // It may stand in a group of this component, or in another one than its own.
            let beside = group.and(component.rsplit_once('.')).and_then(|(of, _)| self.engine_component(of));
            if let Some((group, field)) = schema::in_a_group(beside.map_or(members, |engine| engine.members), &key.name) {
                self.error(key.span, "P007", in_the_block(&key.name, group, field));
                return None;
            }
            if key.name == "triplanar"
                && let Some(own) = crate::names::asked_of_the_engine(component, &key.name)
            {
                self.error(key.span, "P007", format!("{component} has no field '{}'. {own}", key.name));
                return None;
            }
            if let (Some(group), Some(engine)) = (group, beside)
                && engine.members.iter().any(|member| member.name == key.name && !member.default.is_empty())
            {
                let message = format!("'{}' belongs next to `{}`, not in its block.", key.name, group.name);
                self.error(key.span, "T003", message);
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

    /// The same of an entity. `body.mass` and `Arm.position` change what its prefab says.
    fn entity_field(&mut self, path: &[Segment], entity: Option<&Place>) -> Option<Field> {
        let (key, rest) = path.split_first()?;
        if rest.is_empty() {
            let members = schema::entity_keys(self.is_3d);
            let keys = || members.into_iter().flatten().map(|member| member.name);
            if let Some(member) = members.into_iter().flatten().find(|member| member.name == key.name) {
                return Some(Field::new(member.ty, member.values));
            }
            if let Some((finding, new)) = Finding::renamed(key.span, "Entity", &key.name)
                && keys().any(|name| name == new)
            {
                self.findings.push(finding);
                return None;
            }
            if key.name == "size" {
                let message = "A 3D entity has no 'size'. Set the size of its block or collider.".into();
                self.error(key.span, "T003", message);
                return None;
            }
            let known = keys();
            if self.respelled(key.span, &key.name, known.clone()) {
                return None;
            }
            let message = format!("An entity has no field '{}'.", key.name);
            self.findings.push(Finding::unknown(key.span, "T003", message, &key.name, known));
            return None;
        }
        // A prefab that wasn't found is reported on its own.
        let entity = entity?;
        let Some(place) = entity.children.get(&key.name) else {
            if !entity.open {
                let message = format!("No component or entity '{}' found here.", key.name);
                let known = entity.children.keys().map(String::as_str);
                self.findings.push(Finding::unknown(key.span, "T003", message, &key.name, known));
            }
            return None;
        };
        if place.ty == "Entity" {
            return self.entity_field(rest, Some(place));
        }
        let is_own = self.around.types.contains_key(&place.ty);
        let engine = self.engine_component(&place.ty).filter(|_| !is_own);
        // A field of its own may be called as one in a group, such as `fog` and `weather.fog`.
        let grouped = engine.filter(|engine| !engine.members.iter().any(|member| member.name == rest[0].name));
        if let Some((group, field)) = grouped.and_then(|engine| schema::in_a_group(engine.members, &rest[0].name)) {
            let new = format!("{}.{}", group.name, field.name);
            self.findings.push(Finding { span: rest[0].span, code: "P007", message: is_called(&rest[0].name, &new), suggestion: Some(new) });
            return None;
        }
        let mut field = self.field(&rest[0], &place.ty)?;
        let mut names = &rest[..1];
        if let (Some(group), Some(key)) = (field.member.filter(|member| member.is_group()), rest.get(1)) {
            field = self.field(key, group.ty)?;
            names = &rest[..2];
        }
        let Some(inside) = rest.get(names.len()) else { return Some(field) };
        let names: Vec<_> = names.iter().map(|name| &*name.name).collect();
        let message = format!("An override sets a whole field, `{}.{}: …`, not a part of it.", key.name, names.join("."));
        self.error(inside.span, "T003", message);
        None
    }

    /// A line of an instance that ends at a group of fields. It would say nothing of what the prefab has in there.
    fn path_to_a_group(&mut self, property: NodeId, path: &[Segment], group: &'static schema::Member) {
        let ast = self.ast;
        let Some(&value) = ast.nodes[property].children.last() else { return };
        let written = |&line: &NodeId| {
            let [key] = &keys(ast, line)?[..] else { return None };
            let text = ast.nodes[*ast.nodes[line].children.last()?].span.text(ast.source())?;
            Some((key.name.clone(), text.to_owned()))
        };
        let (field, value) = block(ast, property).iter().find_map(written).unwrap_or_else(|| {
            let (field, value) = self.meant_in(group, value);
            (field.into(), value)
        });
        let names: Vec<_> = path.iter().map(|name| &*name.name).collect();
        let message = format!("An override sets one value of a group, for example `{}.{field}: {value}`.", names.join("."));
        self.error(path[path.len() - 1].span, "T010", message);
    }

    /// Reads a value as Horizon does, and reports what it would refuse. `ty` is the type of `field`, or of what is in
    /// its list or map.
    fn value(&mut self, id: NodeId, name: &str, ty: &str, field: &Field) {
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
                return self.error(token.span, "T010", format!("{number} is out of range. The maximum is about 3.4e38."));
            }
        }
        if let Some(item) = ty.strip_prefix("list<").and_then(|ty| ty.strip_suffix('>')) {
            if found != "a list" {
                let such = match item {
                    "vec3" => "points, for example `[(0, 0, 0), (4, 0, 0)]`",
                    "vec2" => "points, for example `[(0, 0), (4, 0)]`",
                    "float" | "int" => "numbers, for example `[4, 2.5]`",
                    "WearEffect3D" => "blocks, for example `[{ effect: scratches }]`",
                    _ => "values in `[ ]`",
                };
                return self.error(node.span, "T010", format!("'{name}' must be a list of {such}, found {found}."));
            }
            for (at, &one) in node.children.iter().enumerate() {
                self.value(one, &format!("{name}[{at}]"), item, field);
            }
            return;
        }
        if let Some((_, item)) = ty.strip_prefix("map<").and_then(|ty| ty.strip_suffix('>')?.split_once(',')) {
            if found != "an object" {
                return self.error(node.span, "T010", format!("'{name}' must be a map, for example `{{ first: 1 }}`, found {found}."));
            }
            let body = node.children.last().filter(|&&body| ast.nodes[body].kind == N::Body).map_or(id, |&body| body);
            for &entry in ast.nodes[body].children.iter().filter(|&&entry| ast.nodes[entry].kind == N::Property) {
                let key = ast.nodes[entry].name.and_then(|key| segment(ast, key));
                if let (Some(key), Some(&one)) = (key, ast.nodes[entry].children.last()) {
                    self.value(one, &format!("{name}.{}", key.name), item.trim(), field);
                }
            }
            return;
        }
        if field.member.is_some_and(schema::Member::is_listed) {
            if found != "an object" {
                let message = format!("'{name}' must be a block, for example `{{ effect: scratches }}`, found {found}.");
                return self.error(node.span, "T010", message);
            }
            let body = node.children.last().filter(|&&body| ast.nodes[body].kind == N::Body).map_or(id, |&body| body);
            for &line in ast.nodes[body].children.iter().filter(|&&line| ast.nodes[line].kind == N::Property) {
                let Some(path) = keys(ast, line) else { continue };
                if let [key] = path.as_slice() {
                    if let Some(field) = self.field(key, ty) {
                        self.property(line, &key.name, field);
                    }
                } else if let Some(&key) = ast.nodes[line].children.first() {
                    let span = ast.nodes[key].span;
                    let name = span.text(ast.source()).unwrap_or_default();
                    self.error(span, "T003", format!("{ty} has no field '{name}'."));
                }
            }
            return;
        }
        let declared = self.around.declared;
        let cases = declared.enums.get(ty);
        if cases.is_some() && found != "text" {
            return self.error(node.span, "T010", format!("'{name}' must be a name of {ty}, found {found}."));
        }
        if cases.is_none() && !WRITTEN.contains(&ty) {
            let message = format!("Values of type `{ty}` can't be written in a document. Set '{name}' in a script.");
            return self.error(node.span, "T010", message);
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
                    ("a number", Some(number)) if !hex => format!(" Use `{number}{unit}`."),
                    _ => String::new(),
                };
                let message = format!("'{name}' must be {what}, found {found}.{help}");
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
                "a color like 0xffb46b or (1, 0.7, 0.4)"
            }
            // Layouts read how much of it is seen from two more digits. Scenes have only the value, which doesn't tell them apart.
            "color" if hex && node.span.text(ast.source()).is_some_and(|text| text.trim_start_matches("0x").len() > 6) => {
                let message = format!("'{name}' must have 6 digits, 0xrrggbb. For transparency, use four numbers, for example (1, 0.7, 0.4, 0.5).");
                return self.error(node.span, "T010", message);
            }
            "list" if found != "a list" => "a list such as `[1, 2]`",
            "map" if found != "an object" => "a map such as `{ first: 1 }`",
            "layers" => return self.layers(id, name, found),
            "tags" => return self.tags(id, name),
            "layer" if !matches!(found, "a number" | "text") => "a layer",
            "choice" if found == "a boolean" && field.values.contains(&"on") && field.values.contains(&"off") => {
                let fix = if node.span.text(ast.source()) == Some("true") { "on" } else { "off" };
                let message = format!("'{name}' must be one of {}, found {found}. Use `{fix}`.", field.values.join(", "));
                self.findings.push(Finding { span: node.span, code: "T010", message, suggestion: Some(fix.into()) });
                return;
            }
            "choice" if found != "text" => "one of its names",
            _ => "",
        };
        let span = node.span;
        if !wanted.is_empty() {
            return self.error(span, "T010", format!("'{name}' must be {wanted}, found {found}{}.", match entries {
                1.. if list => format!(" of {entries}"),
                _ => String::new(),
            }));
        }
        // Only what gives light is brighter than white.
        if ty == "color" && list && !name.contains("emissive") {
            let lane = |&part: &NodeId| ast.nodes[part].span.text(ast.source())?.parse::<u8>().ok();
            let lanes: Option<Vec<_>> = node.children.iter().take(3).map(lane).collect();
            if let Some([red, green, blue]) = lanes.as_deref()
                && red.max(green).max(blue) >= &16
            {
                let message = format!("Color components of '{name}' must be from 0 to 1. Use `0x{red:02x}{green:02x}{blue:02x}`.");
                return self.error(span, "T010", message);
            }
        }
        // Horizon reads the numbers of a vector without units, also the three turns of `rotation` in 3D.
        if matches!(ty, "vec2" | "vec3" | "vec4" | "color") && list {
            for &part in &node.children {
                let found = kind(ast, part);
                if !matches!(found, "a number" | "a value") {
                    let help = if found == "an angle" { " Write the degrees without `deg`." } else { "" };
                    let message = format!("'{name}' must contain plain numbers, found {found}.{help}");
                    return self.error(ast.nodes[part].span, "T010", message);
                }
            }
        }
        if found == "a number"
            && let Some(message) = not_whole(ast, id, name, ty, field.member).or_else(|| no_share(ast, id, field.member?))
        {
            return self.error(span, "T010", message);
        }
        let Some(text) = text else { return };
        if let Some(of) = ["tag", "layer"].into_iter().find(|of| *of == ty) {
            self.names.push(ProjectName { span, of, name: text.clone() });
        }
        if ty == "asset" && node.kind != N::Literal {
            let message = format!("'{name}' must be a file path in quotes, for example `\"assets/sprites/coin.png\"`.");
            return self.error(span, "T010", message);
        }
        // The heights of a terrain lie in a folder, and one that nobody has sculpted yet has none.
        if ty == "asset"
            && name != "heights"
            && !text.is_empty()
            && let Some(message) = (self.around.missing)(&text)
        {
            self.error(span, "T019", message);
        }
        let count = self.findings.len();
        if let Some(cases) = cases {
            let case = text.strip_prefix(ty).and_then(|case| case.strip_prefix('.'));
            if let Some(case) = case.filter(|&case| cases.iter().any(|known| known == case)) {
                let message = format!("Enum cases are written without the type in a document: `{case}`.");
                self.findings.push(Finding { span, code: "T010", message, suggestion: Some(case.into()) });
            } else if !cases.contains(&text) {
                let message = format!("{ty} has no case '{text}'.");
                self.findings.push(Finding::unknown(span, "T010", message, &text, cases.iter().map(String::as_str)));
            } else if declared.cases_with_values.contains(&(ty.to_owned(), text.clone())) {
                let message = format!("`{text}` of {ty} has values and can't be written in a document.");
                self.error(span, "T010", message);
            }
        } else {
            self.findings.extend(unknown_name(span, &text, ty, field.values, declared));
        }
        let named = matches!(ty, "choice" | "tag" | "layer") || cases.is_some();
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

    /// A name of the project, with quotes or without.
    fn written_name(&self, id: NodeId) -> Option<String> {
        let ast = self.ast;
        let text = || ast.nodes[id].span.text(ast.source()).map(str::to_owned);
        (kind(ast, id) == "text").then(|| literal_text(ast, id).or_else(text)).flatten()
    }

    /// `[player, night]`, each of them a tag of the project and there once.
    fn tags(&mut self, id: NodeId, name: &str) {
        let ast = self.ast;
        let node = &ast.nodes[id];
        if node.kind != N::List {
            let one = self.written_name(id).filter(|one| plain_name(one));
            let suggestion = one.as_ref().map(|one| format!("[{one}]"));
            let message = format!("'{name}' must be a list of names, for example `[{}]`.", one.as_deref().unwrap_or("player"));
            return self.findings.push(Finding { span: node.span, code: "T010", message, suggestion });
        }
        let mut seen = std::collections::BTreeSet::new();
        for &tag in &node.children {
            let span = ast.nodes[tag].span;
            let Some(text) = self.written_name(tag) else {
                let what = kind(ast, tag);
                self.error(span, "T010", format!("'{name}' must be names defined in the project, found {what}."));
                continue;
            };
            self.names.push(ProjectName { span, of: "tag", name: text.clone() });
            match unknown_name(span, &text, "tags", &[], self.around.declared) {
                Some(finding) => self.findings.push(finding),
                None => self.unquoted(tag),
            }
            if !seen.insert(text.clone()) {
                self.error(span, "T010", format!("Duplicate '{text}'."));
            }
        }
    }

    /// `camera_blockers`, `[world, 3]`, `all`, or a number whose bits are the layers.
    fn layers(&mut self, id: NodeId, name: &str, found: &str) {
        let ast = self.ast;
        let single = [id];
        let listed = match found {
            "a number" => {
                let is_set = |number: f64| number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&number);
                if !number(ast, id).is_some_and(is_set) {
                    let message = format!(
                        "'{name}' must be `all` or a list of layers, for example `[1, 3]`. A bit mask must be an integer from 0 to {}.",
                        u32::MAX
                    );
                    self.error(ast.nodes[id].span, "T010", message);
                }
                return;
            }
            "a vector" => {
                let message = format!("'{name}' must be a list of layers in `[ ]`, for example `[1, 3]`.");
                return self.error(ast.nodes[id].span, "T010", message);
            }
            "a list" => ast.nodes[id].children.as_slice(),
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
                    self.names.push(ProjectName { span, of: "layer", name: layer_name.clone() });
                    match unknown_name(span, &layer_name, "layers", &[], self.around.declared) {
                        Some(finding) => self.findings.push(finding),
                        None => self.unquoted(layer),
                    }
                }
                _ => {
                    let message = format!(
                        "'{name}' must be `all` or layers of the project, by name or number from 1 to 32. '{text}' isn't valid."
                    );
                    return self.error(span, "T010", message);
                }
            }
        }
    }
}

/// The types of which a document can write a value, beside `list<…>`, `map<…>` and the enums of the project.
const WRITTEN: &[&str] = &[
    "float", "f32", "f64", "number", "int", "i64", "u8", "byte", "bool", "text", "angle", "duration", "frames", "length",
    "vec2", "vec3", "vec4", "color", "asset", "tag", "tags", "layer", "layers", "choice", "action", "list", "map", "dynamic",
];

/// The number that stands there, if it has no unit.
fn number(ast: &Ast, id: NodeId) -> Option<f64> {
    let text = ast.nodes[id].span.text(ast.source())?.replace([' ', '_'], "");
    let digits = text.strip_prefix('-').unwrap_or(&text);
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok()? as f64,
        None => digits.parse().ok()?,
    };
    Some(if digits.len() < text.len() { -value } else { value })
}

/// What is wrong with a number that has to be whole, or can't be as small or as large.
fn not_whole(ast: &Ast, id: NodeId, name: &str, ty: &str, member: Option<&schema::Member>) -> Option<String> {
    // A number of a document has as many digits as a `float` can tell apart.
    const MOST: i64 = 1 << 53;
    let (least, most) = match ty {
        "u8" | "byte" => (0, 255),
        "layer" => (i32::MIN.into(), i32::MAX.into()),
        "int" | "i64" => match member {
            None => (-MOST, MOST),
            // That it is above 0 is said in other words.
            Some(member) if member.above_zero => (-MOST, member.whole.1),
            Some(member) => member.whole,
        },
        _ => return None,
    };
    let number = number(ast, id)?;
    if number.fract() != 0.0 {
        return Some(format!("'{name}' must be an integer, found {number}."));
    }
    let is_inside = (least as f64..=most as f64).contains(&number);
    (!is_inside).then(|| format!("'{name}' must be from {least} to {most}, found {number}."))
}

/// What is wrong with a number that is a share of something.
fn no_share(ast: &Ast, id: NodeId, member: &schema::Member) -> Option<String> {
    let range = member.range()?;
    let number = number(ast, id).filter(|number| !range.contains(number))?;
    Some(format!("'{}' must be from {} to {}, found {number}.", member.name, range.start(), range.end()))
}

/// What is wrong with the number that a script gives the field `member`. A scene is held to the same.
pub(crate) fn out_of_range(ast: &Ast, id: NodeId, member: &schema::Member) -> Option<String> {
    let too_low = || {
        let or = if member.ty.ends_with('?') { ", or `null`" } else { "" };
        let is_it = member.above_zero && number(ast, id).is_some_and(|number| number <= 0.0);
        is_it.then(|| format!("'{}' must be greater than 0{or}.", member.name))
    };
    let whole = not_whole(ast, id, member.name, member.ty.trim_end_matches('?'), Some(member));
    whole.or_else(|| no_share(ast, id, member)).or_else(too_low)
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
        let text = "prefab 2d\nnamespace player;\nentity Player { entity Muzzle {} }";
        let parsed = hidl_syntax::parse(text, Default::default());
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert_eq!(document_tree(&parsed.ast).unwrap().entities.len(), 1);
    }

    #[test]
    fn the_ninth_terrain_edit_layer_is_reported_on_its_type() {
        for count in [8, 9] {
            let mut text = String::from("scene 3d\nentity Land {\nTerrain3D ground { heights: \"terrain/Base\" },\n");
            for index in 0..count {
                text.push_str(&format!("TerrainEditLayer3D layer_{index} {{ heights: \"terrain/Layer{index}\" }},\n"));
            }
            text.push_str("}\n");
            let parsed = hidl_syntax::parse(&text, Default::default());
            assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
            let (declared, types) = (Declared::default(), BTreeMap::new());
            let around = Surroundings { declared: &declared, types: &types, entity: &|_| None, missing: &|_| None, names: None };
            let findings = check_document(&parsed.ast, &around);
            assert_eq!(findings.len(), count - 8, "{findings:?}");
            if let Some(finding) = findings.first() {
                assert_eq!(finding.code, "T010");
                assert_eq!(finding.span.start, text.rfind("TerrainEditLayer3D").unwrap() as _);
                assert!(finding.message.contains("up to eight"));
            }
        }
    }
}
