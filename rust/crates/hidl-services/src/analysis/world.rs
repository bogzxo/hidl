//! Incremental world indexing, separate from lexical name resolution.
use super::*;
use hidl_compiler::gameplay::{
    self, Declared, Finding, Place,
    schema::{self, D2, D3, EngineSchema, Member as EngineMember, MemberKind},
};
use hidl_compiler::inspector::Conditional;
use hidl_compiler::limits::Values;
use hidl_compiler::markers::{self, Kind};
use hidl_compiler::presets::Kind as PresetKind;
use hidl_compiler::tests::SceneTest;
use hidl_compiler::world::{self, DocumentKind, DocumentTree, Entity, Segment};
use hidl_syntax::{Ast, NodeId, TokenKind};
use queries::Db;
use std::collections::btree_map::Entry;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) mod documents;
mod effects;
mod fixed;
mod layouts;
mod listeners;
pub(super) mod places;
mod presets;
mod ranges;
pub(super) mod regrouped;
mod staged;
mod tiles;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Anchor {
    path: String,
    span: Span,
}

impl Ord for Anchor {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (&self.path, self.span.start, self.span.end).cmp(&(
            &other.path,
            other.span.start,
            other.span.end,
        ))
    }
}

impl PartialOrd for Anchor {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Anchor {
    fn new(path: &str, span: Span) -> Self {
        Self {
            path: path.into(),
            span,
        }
    }

    fn location(&self, db: &dyn Db, workspace: Workspace) -> Location {
        workspace.files(db).get(&self.path).map_or_else(
            || Location {
                path: self.path.clone(),
                range: Range::default(),
            },
            |&file| queries::location(db, file, self.span),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldKind {
    Entity,
    Component,
    Prefab,
    Asset,
    Event,
    Field,
    Method,
    Namespace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub ty: String,
    pub kind: WorldKind,
    pub partial: bool,
    /// What the engine's table says about it.
    engine: Option<&'static EngineMember>,
    doc: &'static str,
    /// The parameters of a function of the project, in their brackets.
    takes: Option<String>,
    origin: Option<Anchor>,
    children: Members,
    /// Why this name alone can't be used, if it can't.
    refused: Option<String>,
}

type Members = BTreeMap<String, Member>;

impl Member {
    fn new(ty: impl Into<String>, kind: WorldKind, origin: Option<Anchor>) -> Self {
        Self {
            ty: ty.into(),
            kind,
            partial: false,
            engine: None,
            doc: "",
            takes: None,
            origin,
            children: Members::new(),
            refused: None,
        }
    }

    /// Whether it is one of the names that `project.hor` declares.
    fn is_project_name(&self) -> bool {
        self.kind == WorldKind::Field && matches!(&*self.ty, "layers" | "tags" | "actions")
    }

    fn namespace() -> Self {
        Self::new("namespace", WorldKind::Namespace, None)
    }

    /// A name of the engine with these members below it.
    pub(super) fn of_engine(members: impl Iterator<Item = &'static EngineMember>) -> Self {
        let mut namespace = Self::namespace();
        namespace.children.extend(members.map(|engine| {
            let kind = match engine.kind {
                MemberKind::Field => WorldKind::Field,
                MemberKind::Method => WorldKind::Method,
                MemberKind::Event => WorldKind::Event,
            };
            let mut member = Self::new(engine.ty, kind, None);
            member.engine = Some(engine);
            (engine.name.to_owned(), member)
        }));
        namespace
    }

    pub(super) fn children(&self) -> &BTreeMap<String, Member> {
        &self.children
    }

    /// Its type, and the parameters of a function.
    pub fn signature(&self) -> String {
        let own = || match &self.takes {
            Some(takes) => {
                let result = self.ty.trim_start_matches("func → ");
                receiver::signature(takes, if result == "dynamic" { "" } else { result })
            }
            None => self.ty.clone(),
        };
        self.engine.map_or_else(own, EngineMember::signature)
    }

    /// What the engine says about it.
    pub fn documentation(&self) -> Option<String> {
        match self.engine {
            Some(engine) => engine_documentation(engine),
            None => (!self.doc.is_empty()).then(|| self.doc.to_owned()),
        }
    }

    pub(super) fn location(&self, db: &dyn Db, workspace: Workspace) -> Option<Location> {
        self.origin
            .as_ref()
            .map(|origin| origin.location(db, workspace))
    }
}

/// What is in a group of fields.
fn in_group(group: &EngineMember) -> String {
    let names: Vec<_> = group.members.iter().map(|member| format!("`{}`", member.name)).collect();
    format!("Contains: {}", names.join(", "))
}

/// What the engine's table says about a member, with what it can be set to.
pub(super) fn engine_documentation(engine: &EngineMember) -> Option<String> {
    let mut parts = Vec::new();
    if !engine.doc.is_empty() {
        parts.push(engine.doc.to_owned());
    }
    if !engine.values.is_empty() {
        parts.push(format!("One of {}.", engine.values.join(", ")));
    }
    if engine.is_group() {
        parts.push(in_group(engine));
        return Some(parts.join("\n\n"));
    }
    if !engine.default.is_empty() {
        parts.push(format!("Default: `{}`", engine.default));
    }
    if engine.kind == MemberKind::Field && !engine.writable {
        parts.push("Read-only.".into());
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Behaviour {
    name: String,
    span: Span,
    target: Vec<Segment>,
    target_span: Option<Span>,
    expects: Members,
    /// The names of its parameters.
    takes: Vec<String>,
    /// Those of them that have no value of their own.
    needs: Vec<String>,
    /// What it asks its own components for that has an effect only under a condition.
    uses: Vec<effects::Used>,
    /// Whether it is a test in a scene, which is on no entity. Its target is that scene.
    is_test: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Authored {
    tree: Option<DocumentTree>,
    types: Members,
    behaviours: Vec<Behaviour>,
    project: Members,
    /// Whether this is a `project.hor`.
    manifest: bool,
    /// Its actions, and whether each has one list of keys only.
    one_way: Vec<(String, bool)>,
    /// Its patterns under `keep`.
    keep: Vec<String>,
    /// What has an `@asset("prefab")`.
    prefabs: Vec<String>,
    /// The components and behaviours as a document sees them.
    fields: BTreeMap<String, Place>,
    enums: BTreeMap<String, Vec<String>>,
    cases_with_values: Vec<(String, String)>,
    /// The components it declares.
    components: Vec<String>,
    functions: Vec<(String, Vec<(String, String)>)>,
    /// What can be called of its behaviours.
    called: BTreeMap<String, BTreeMap<String, gameplay::Function>>,
    /// The names of the fields that a script sets, of whatever it is.
    sets: BTreeSet<String>,
    /// Its components and behaviours with values that count only under a condition.
    conditional: BTreeMap<String, Conditional>,
    /// Those with a value that has a range.
    ranges: BTreeMap<String, Values>,
    /// The type aliases of the file.
    aliases: BTreeMap<String, hidl_compiler::limits::Alias>,
}

fn name(ast: &Ast, node: NodeId) -> Option<&str> {
    ast.nodes[node].name?.text(ast.source())
}

fn annotation(ast: &Ast, node: NodeId) -> Option<&str> {
    ast.nodes[node].children.iter().find_map(|&id| {
        let n = &ast.nodes[id];
        (n.kind == N::Type)
            .then(|| n.span.text(ast.source()))
            .flatten()
    })
}

fn field(ast: &Ast, path: &str, id: NodeId) -> Option<(String, Member)> {
    let node = &ast.nodes[id];
    let name = name(ast, id)?;
    let ty = annotation(ast, id).unwrap_or("dynamic");
    if node.operator.and_then(|word| word.text(ast.source())) == Some("on") {
        // The engine calls it, and nobody else can.
        return None;
    }
    let (kind, ty) = match node.kind {
        N::Function if !node.is_computed(ast.source()) => (WorldKind::Method, format!("func → {ty}")),
        N::Event => (WorldKind::Event, "event".into()),
        N::Field | N::Parameter | N::Let | N::Var | N::Const | N::Function => (WorldKind::Field, ty.into()),
        _ => return None,
    };
    let mut member = Member::new(ty, kind, Some(Anchor::new(path, node.name?)));
    if kind == WorldKind::Method {
        let parameters = node.children.iter().map(|&child| &ast.nodes[child]);
        let parameters = parameters.filter(|child| child.kind == N::Parameter);
        let parameters: Vec<_> = parameters.filter_map(|child| child.span.text(ast.source())).collect();
        member.takes = Some(format!("({})", parameters.join(", ")));
    }
    Some((name.into(), member))
}

#[salsa::tracked(returns(ref))]
pub(super) fn document_tree(db: &dyn Db, file: Source) -> Option<DocumentTree> {
    world::document_tree(&queries::parse(db, file).ast)
}

#[salsa::tracked(returns(ref))]
fn authored(db: &dyn Db, file: Source) -> Authored {
    let ast = &queries::parse(db, file).ast;
    let path = file.path(db);
    let mut result = Authored {
        tree: document_tree(db, file).clone(),
        fields: world::component_types(ast),
        called: gameplay::functions(ast),
        prefabs: world::prefabs_in(ast).map(str::to_owned).collect(),
        sets: effects::sets(ast),
        conditional: hidl_compiler::inspector::conditional(ast),
        ranges: hidl_compiler::limits::of_values(ast),
        aliases: hidl_compiler::limits::of_aliases(ast),
        ..Default::default()
    };
    for &id in &ast.nodes[ast.root].children {
        let node = &ast.nodes[id];
        let declared = node.operator.and_then(|s| s.text(ast.source()));
        if ast.scene_test(id).is_some()
            && let Some(name) = name(ast, id)
        {
            let at = SceneTest::of(ast, id).ok().map(|test| test.at);
            result.behaviours.push(Behaviour {
                name: hidl_syntax::sentence(name).unwrap_or(name).into(),
                span: node.span,
                target_span: at,
                target: at.map_or_else(Vec::new, |at| world::path_segments(ast, at)),
                expects: Members::new(),
                takes: vec![],
                needs: vec![],
                uses: vec![],
                is_test: true,
            });
        }
        if matches!(declared, Some("component" | "behaviour"))
            && let Some(name) = name(ast, id)
            && let Some(span) = node.name
        {
            let mut member = Member::new(name, WorldKind::Component, Some(Anchor::new(path, span)));
            member.children.extend(
                node.children
                    .iter()
                    .filter_map(|&child| field(ast, path, child)),
            );
            if declared == Some("component") {
                // The engine gives every one of them its entity.
                let doc = "The entity this component belongs to.";
                let entity = || Member { doc, ..Member::new("Entity", WorldKind::Field, None) };
                member.children.entry("entity".into()).or_insert_with(entity);
            }
            result.types.insert(name.into(), member);
            if declared == Some("behaviour") {
                let mut behaviour = Behaviour {
                    name: name.into(),
                    span: node.span,
                    target: vec![],
                    target_span: None,
                    expects: Members::new(),
                    takes: vec![],
                    needs: vec![],
                    uses: effects::uses(ast, id),
                    is_test: false,
                };
                for &child in &node.children {
                    let part = &ast.nodes[child];
                    if part.kind == N::Reference
                        && let Some(&target) = part.children.first()
                    {
                        behaviour.target = world::path_segments(ast, ast.nodes[target].span);
                        behaviour.target_span = Some(part.span);
                    } else if part.kind == N::Contract {
                        for &field_id in &part.children {
                            if let Some((name, mut requirement)) = field(ast, path, field_id) {
                                requirement.kind = WorldKind::Component;
                                behaviour.expects.insert(name, requirement);
                            }
                        }
                    } else if part.kind == N::Parameter {
                        let name = self::name(ast, child).map(str::to_owned);
                        let is_value = |&part: &NodeId| !matches!(ast.nodes[part].kind, N::Type | N::Limits | N::Annotation);
                        if !part.children.iter().any(is_value) {
                            behaviour.needs.extend(name.clone());
                        }
                        behaviour.takes.extend(name);
                    }
                }
                result.behaviours.push(behaviour);
            } else {
                result.components.push(name.into());
            }
        }
        if let Some(name) = name(ast, id) {
            match node.kind {
                N::Enum | N::Union => {
                    let cases = node.children.iter().filter(|&&case| ast.nodes[case].kind == N::Variant);
                    let has_values = |&&case: &&NodeId| ast.nodes[case].children.iter().any(|&part| ast.nodes[part].kind != N::Annotation);
                    let full = cases.clone().filter(has_values).filter_map(|&case| self::name(ast, case));
                    result.cases_with_values.extend(full.map(|case| (name.to_owned(), case.to_owned())));
                    let cases = cases.filter_map(|&case| self::name(ast, case)).map(str::to_owned).collect();
                    result.enums.insert(name.into(), cases);
                }
                N::Function => {
                    let params = node.children.iter().filter(|&&child| ast.nodes[child].kind == N::Parameter);
                    let params = params
                        .map(|&p| {
                            let ty = annotation(ast, p).unwrap_or("dynamic");
                            (self::name(ast, p).unwrap_or("").to_owned(), ty.to_owned())
                        })
                        .collect();
                    result.functions.push((name.into(), params));
                }
                _ => {}
            }
        }
        if node.kind == N::Project {
            result.manifest = true;
            let actions = hidl_compiler::packages::actions(ast.source());
            result.one_way = actions.into_iter().map(|action| (action.name, action.minus.is_empty())).collect();
            for &body in &node.children {
                for &entry in &ast.nodes[body].children {
                    if name(ast, entry) == Some("keep")
                        && let Some(&patterns) = ast.nodes[entry].children.last()
                    {
                        let written = ast.nodes[patterns].children.iter();
                        let written = written.filter_map(|&one| ast.nodes[one].span.text(ast.source()));
                        result.keep = written.map(|one| one.trim().trim_matches('"').to_owned()).collect();
                    }
                    let Some(namespace @ ("layers" | "tags" | "actions")) = name(ast, entry) else {
                        continue;
                    };
                    let mut group = Member::namespace();
                    if let Some(&value) = ast.nodes[entry].children.last() {
                        let value = &ast.nodes[value];
                        for &child in &value.children {
                            let node = &ast.nodes[child];
                            // Accept either a list of names or an object with authored keys.
                            let items = if node.kind == N::Body {
                                node.children.as_slice()
                            } else {
                                std::slice::from_ref(&child)
                            };
                            for &item in items {
                                let node = &ast.nodes[item];
                                let span = node.name.unwrap_or(node.span);
                                let Some(key) =
                                    span.text(ast.source()).map(|s| s.trim_matches('"'))
                                else {
                                    continue;
                                };
                                if identifier(key) {
                                    group.children.insert(
                                        key.into(),
                                        Member::new(
                                            namespace,
                                            WorldKind::Field,
                                            Some(Anchor::new(path, span)),
                                        ),
                                    );
                                }
                            }
                        }
                    }
                    result.project.insert(namespace.into(), group);
                }
            }
        }
    }
    result
}

/// The engine's own members, with everything below them that has a name.
fn engine_members(schema: &'static EngineSchema, members: &'static [EngineMember]) -> Members {
    let is_3d = std::ptr::eq(schema, &D3);
    let member = |engine: &'static EngineMember| {
        let kind = match engine.kind {
            MemberKind::Field => WorldKind::Field,
            MemberKind::Method => WorldKind::Method,
            MemberKind::Event => WorldKind::Event,
        };
        let mut member = Member::new(engine.ty, kind, None);
        member.engine = Some(engine);
        if kind == WorldKind::Field {
            member.children = match engine.ty {
                "vec2" if is_3d => lanes(&["x", "y"]),
                "vec3" if is_3d => lanes(&["x", "y", "z"]),
                "vec4" | "quat" if is_3d => lanes(&["x", "y", "z", "w"]),
                ty => schema.shape(ty).map_or_else(Members::new, |shape| engine_members(schema, shape)),
            };
        }
        (engine.name.into(), member)
    };
    members.iter().map(member).collect()
}

fn lanes(names: &[&str]) -> Members {
    names.iter().map(|&name| (name.into(), Member::new("float", WorldKind::Field, None))).collect()
}

/// The components of the engine under the names scripts see.
fn builtin_components(schema: &'static EngineSchema) -> impl Iterator<Item = (String, Member)> {
    schema.components.iter().map(move |component| {
        let mut member = Member::new(component.name, WorldKind::Component, None);
        member.children = engine_members(schema, component.members);
        member.doc = component.doc;
        (component.name.into(), member)
    })
}

/// What an entity has without any component.
fn entity_fields(is_3d: bool) -> Members {
    let schema: &EngineSchema = if is_3d { &D3 } else { &D2 };
    schema.root("me").map_or_else(Members::new, |me| engine_members(schema, me.members))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedEntity {
    entity: Member,
    pub components: Members,
    pub children: BTreeMap<String, ResolvedEntity>,
    pub is_3d: bool,
    /// The components and fields that have a value in a document, with that value if it is a single word or number. Without
    /// a component it can be a field of any.
    given: BTreeMap<(Option<String>, String), String>,
    /// The markers with a `@needs` among its components, with the field it asks for and what a document writes there.
    asked: BTreeMap<String, (String, Option<String>)>,
}

impl Member {
    /// Whether no document switches off this component of `entity`.
    fn is_on(&self, entity: &ResolvedEntity, name: &str) -> bool {
        entity.given.get(&(Some(name.to_owned()), "enabled".to_owned())).is_none_or(|value| value != "false")
    }
}

impl ResolvedEntity {
    /// Whether it or something below it has a model, as far as that is known.
    fn has_a_mesh(&self) -> bool {
        self.entity.partial || self.components.values().any(|component| component.ty == "Mesh3D") || self.children.values().any(Self::has_a_mesh)
    }

    fn as_member(&self) -> Member {
        let mut member = self.entity.clone();
        member.children.extend(self.members());
        member
    }

    /// Notes that a document gives a value to what `path` names from here.
    fn give(&mut self, path: &[Segment], value: &str) {
        match path {
            [field] => drop(self.given.insert((None, field.name.clone()), value.into())),
            [component, field] if !self.children.contains_key(&component.name) => {
                self.given.insert((Some(component.name.clone()), field.name.clone()), value.into());
            }
            [child, rest @ ..] => {
                if let Some(child) = self.children.get_mut(&child.name) {
                    child.give(rest, value);
                }
            }
            [] => {}
        }
    }

    /// Notes what a document writes for what `path` names from here, if a `@needs` asks for it.
    fn answer(&mut self, path: &[Segment], value: &str) {
        let mut set = |of: Option<&str>, field: &str| {
            for (component, (asked, written)) in &mut self.asked {
                if asked == field && of.is_none_or(|of| of == component) {
                    *written = Some(value.into());
                }
            }
        };
        match path {
            [field] => set(None, &field.name),
            [component, field] if self.components.contains_key(&component.name) => set(Some(&component.name), &field.name),
            [child, rest @ ..] => {
                if let Some(child) = self.children.get_mut(&child.name) {
                    child.answer(rest, value);
                }
            }
            [] => {}
        }
    }

    /// What the markers of `kind` here and below have in the field that is asked for.
    fn answers<'a>(&'a self, kind: &str, out: &mut Vec<Option<&'a str>>) {
        for (name, (_, written)) in &self.asked {
            if self.components.get(name).is_some_and(|component| component.ty == kind) {
                out.push(written.as_deref());
            }
        }
        self.children.values().for_each(|child| child.answers(kind, out));
    }

    /// The parameters of the behaviours on this entity that nothing has a value for, with the component they are of.
    fn needs<'a>(&self, behaviours: &[&'a Behaviour]) -> Vec<(String, &'a Behaviour, &'a str)> {
        let mut needs = vec![];
        for (name, component) in &self.components {
            let ty = component.ty.rsplit('.').next().unwrap_or("");
            let Some(&behaviour) = behaviours.iter().find(|behaviour| behaviour.name == ty) else { continue };
            for need in &behaviour.needs {
                let given = |of: Option<&String>| self.given.contains_key(&(of.cloned(), need.clone()));
                if !given(None) && !given(Some(name)) {
                    needs.push((name.clone(), behaviour, need.as_str()));
                }
            }
        }
        needs
    }

    /// The same of this entity and all below it.
    fn all_needs<'a>(&self, behaviours: &[&'a Behaviour]) -> Vec<(String, &'a Behaviour, &'a str)> {
        let below = self.children.values().flat_map(|child| child.all_needs(behaviours));
        self.needs(behaviours).into_iter().chain(below).collect()
    }

    /// The components of the engine on this entity and below it that are nothing without a field nobody has given.
    /// With each stands the component it is and that field.
    fn unfinished(&self) -> Vec<(&str, &'static str, &'static str)> {
        let own = self.components.iter().filter_map(|(name, component)| {
            let ty = component.ty.rsplit('.').next().unwrap_or("");
            let known = if self.is_3d { D3.component(ty).or_else(|| D2.component(ty)) } else { D2.component(ty) }?;
            let given = |need: &str| self.given.contains_key(&(Some(name.clone()), need.to_owned()));
            let need = known.members.iter().find(|member| member.needed && !given(member.name))?;
            Some((name.as_str(), known.name, need.name))
        });
        own.chain(self.children.values().flat_map(Self::unfinished)).collect()
    }

    /// Whether a component of this type is on the entity.
    fn has_itself(&self, ty: &str) -> bool {
        self.components.values().any(|component| component.ty.rsplit('.').next() == Some(ty))
    }

    /// Whether a component of this type is on the entity or on one below it.
    fn has(&self, ty: &str) -> bool {
        self.has_itself(ty) || self.children.values().any(|child| child.has(ty))
    }

    /// What the entity has itself wins over what is below it, as in the game.
    fn members(&self) -> Members {
        let children = self.children.iter();
        let mut result: Members = children.map(|(name, child)| (name.clone(), child.as_member())).collect();
        result.extend(entity_fields(self.is_3d));
        result.extend(self.components.clone());
        result
    }

    /// Everything below it by its name. A name that is there more than once is refused.
    fn descendants(&self) -> Members {
        let mut found: BTreeMap<&str, (Member, Vec<String>)> = BTreeMap::new();
        let mut todo = vec![("me".to_owned(), self)];
        while let Some((above, entity)) = todo.pop() {
            for (name, child) in &entity.children {
                let way = format!("{above}.{name}");
                let (_, ways) = found.entry(name).or_insert_with(|| (child.as_member(), vec![]));
                ways.push(way.clone());
                todo.push((way, child));
            }
        }
        let refuse = |(name, (mut member, ways)): (&str, (Member, Vec<String>))| {
            if ways.len() > 1 {
                member.refused = Some(gameplay::several(name, &ways));
                member.origin = None;
            }
            (name.to_owned(), member)
        };
        found.into_iter().map(refuse).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Issue {
    at: Anchor,
    code: &'static str,
    message: String,
    related: Vec<Anchor>,
    fix: Option<(Anchor, String)>,
    /// Whether it is about a 3D document.
    is_3d: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BindingScope {
    pub me: Members,
    pub nodes: Members,
    pub scene: Members,
    /// Whether everything this behaviour is on, or is written for, is in 3D.
    pub is_3d: bool,
    /// Whether one of those has parts nobody knows here.
    open: bool,
    /// Whether it is that of a test in a scene, which has no `me` and can press what a player presses.
    pub is_test: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Project {
    /// Whether one of its documents is 3D. The names of the 3D engine are there only then.
    is_3d: bool,
    types: Members,
    /// The engine's roots that no document adds to, in a 3D project.
    engine: Members,
    /// Those of a behaviour in 2D.
    engine_2d: Members,
    fields: BTreeMap<String, Place>,
    declared: Declared,
    namespaces: Members,
    documents: BTreeMap<String, BTreeMap<String, ResolvedEntity>>,
    /// The kinds of marker with a `@needs`.
    asking: BTreeMap<String, Kind>,
    /// The fields that some script sets, so that nobody knows here what they are later.
    sets: BTreeSet<String>,
    conditional: BTreeMap<String, Conditional>,
    /// Those with a value that has a range.
    ranges: BTreeMap<String, Values>,
    effective: BTreeMap<Anchor, ResolvedEntity>,
    /// The prefab of an entity that names its file, by where it does.
    files: BTreeMap<Anchor, String>,
    scopes: BTreeMap<(String, usize), BindingScope>,
    sites: BTreeMap<(String, usize), Vec<Anchor>>,
    issues: Vec<Issue>,
}

fn key(path: &str, suffix: &str) -> Option<String> {
    path.rsplit('/')
        .next()?
        .strip_suffix(suffix)
        .filter(|s| identifier(s))
        .map(str::to_owned)
}

fn doc_key(path: &str, tree: &DocumentTree) -> Option<(&'static str, String)> {
    let (root, suffix) = match tree.kind {
        DocumentKind::Prefab => ("prefabs", ".prefab.hor"),
        DocumentKind::Scene => ("scenes", ".scene.hor"),
    };
    Some((root, key(path, suffix)?))
}

/// Puts a scene of the project into what is said about a test without one, and offers to write it.
pub(super) fn name_a_scene(db: &dyn Db, file: Source, lacking: &mut Diagnostic) {
    let (workspace, path) = (*file.workspace(db), file.path(db));
    let root = queries::package_root(db, workspace, path);
    let scenes = workspace.files(db).keys().filter(|scene| scene.starts_with(root));
    let Some(scene) = scenes.filter_map(|scene| key(scene, ".scene.hor")).min() else { return };
    let note = format!("@scene(scenes.{scene})");
    lacking.message = lacking.message.replace(hidl_compiler::tests::A_SCENE, &note);
    let ast = &queries::parse(db, file).ast;
    let tests = ast.nodes.iter().enumerate().filter(|&(id, _)| ast.test_name(id).is_some());
    let here = lacking.location.range;
    let is_around = |span: &Span| {
        let test = queries::location(db, file, *span).range;
        test.start <= here.start && here.end <= test.end
    };
    if let Some(test) = tests.map(|(_, node)| node.span).find(is_around) {
        let before = queries::location(db, file, Span { start: test.start, end: test.start });
        lacking.fixes.push(DiagnosticFix {
            title: format!("Add `{note}` before the test"),
            edits: vec![(before, format!("{note}\n"))],
            applicability: Applicability::MaybeIncorrect,
        });
    }
    lacking.suggestion = Some(note);
}

pub(super) fn identifier(s: &str) -> bool {
    let mut bytes = s.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A name as a document writes it that is no identifier.
pub(super) fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

fn dotted(segments: &[Segment]) -> String {
    segments
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

const AREA: &str = "Area3D";
const LANDSCAPE: &str = "Landscape3D";
/// The kinds of `GroundCover3D` a biome can have several of.
const SEVERAL: [&str; 4] = ["flower", "bush", "debris", "rock"];

/// What is in the prefab of a `Landscape3D`.
#[derive(Default)]
struct Biome {
    has_forest: bool,
    has_ground: bool,
    partial: bool,
    /// Stands without trees.
    empty: Vec<String>,
    /// The entity of each kind that a biome has one of.
    kinds: BTreeMap<String, String>,
    /// Two entities of such a kind.
    twice: Vec<(String, String, String)>,
}

impl Biome {
    fn read(&mut self, name: &str, entity: &ResolvedEntity) {
        if entity.given.get(&(None, "enabled".to_owned())).is_some_and(|value| value == "false") {
            return;
        }
        self.partial |= entity.entity.partial;
        let on = |kind: &str| entity.components.iter().find(|(name, component)| component.ty == kind && component.is_on(entity, name));
        let value = |component: &str, field: &str| entity.given.get(&(Some(component.to_owned()), field.to_owned())).map(String::as_str);
        self.has_ground |= on("Terrain3D").is_some();
        if let Some((stand, _)) = on("TreeStand3D") {
            self.has_forest |= value(stand, "habitat").is_none_or(|habitat| habitat == "mixed");
            if !entity.children.values().any(ResolvedEntity::has_a_mesh) {
                self.empty.push(name.to_owned());
            }
            return;
        }
        if let Some((cover, _)) = on("GroundCover3D") {
            let kind = value(cover, "kind").unwrap_or("grass");
            if !SEVERAL.contains(&kind)
                && let Some(first) = self.kinds.insert(kind.to_owned(), name.to_owned())
            {
                self.twice.push((first, name.to_owned(), kind.to_owned()));
            }
        }
        entity.children.iter().for_each(|(name, child)| self.read(name, child));
    }
}

struct Resolver<'a> {
    db: &'a dyn Db,
    workspace: Workspace,
    sources: &'a BTreeMap<String, &'a Authored>,
    documents: BTreeMap<String, String>,
    /// The files of the prefabs by their name, also of those that can't be read.
    prefabs: BTreeMap<String, Vec<String>>,
    busy: BTreeSet<String>,
    project: Project,
}

impl Resolver<'_> {
    fn is_3d(&self, path: &str) -> bool {
        self.sources.get(path).and_then(|raw| raw.tree.as_ref()).is_some_and(|tree| tree.is_3d)
    }

    /// The file a document means, looked up as Horizon does: beside the document, then in the project.
    fn file(&self, document: &str, file: &str) -> Option<String> {
        let file = match file.ends_with(".hor") {
            true => file.replace('\\', "/"),
            false => format!("{}.prefab.hor", file.replace(['.', '\\'], "/")),
        };
        let beside = document.rsplit_once('/').map_or("", |(folder, _)| folder);
        let folders = [beside, queries::package_root(self.db, self.workspace, document)];
        folders.into_iter().find_map(|folder| {
            let mut parts: Vec<_> = folder.split('/').filter(|part| !part.is_empty()).collect();
            for part in file.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        parts.pop()?;
                    }
                    _ => parts.push(part),
                }
            }
            let path = parts.join("/");
            self.sources.contains_key(&path).then_some(path)
        })
    }

    /// The value behind a key of a document, if it is a single word or number.
    fn written(&self, path: &str, key: Span) -> &str {
        let Some(&file) = self.workspace.files(self.db).get(path) else { return "" };
        let source = queries::parse(self.db, file).ast.source();
        let rest = source.get(key.end..).unwrap_or("").trim_start().strip_prefix(':').unwrap_or("");
        rest.split([',', '}', '\n', ';']).next().unwrap_or("").trim()
    }

    fn document(&mut self, path: &str) {
        if self.project.documents.contains_key(path) || !self.busy.insert(path.into()) {
            return;
        }
        let mut result = BTreeMap::new();
        if let Some(tree) = self.sources.get(path).and_then(|raw| raw.tree.as_ref()) {
            for entity in &tree.entities {
                let mut resolved = self.entity(path, entity, None);
                self.area(path, entity, &mut resolved);
                self.landscapes(path, entity, &resolved);
                result.insert(entity.name.name.clone(), resolved);
            }
        }
        self.busy.remove(path);
        self.project.documents.insert(path.into(), result);
    }

    /// Puts what is in the scene of an `Area3D` below its entity, as the engine does. An entity at the root of a scene can have one.
    fn area(&mut self, path: &str, raw: &Entity, entity: &mut ResolvedEntity) {
        const ONCE: [&str; 4] = ["Camera3D", "DirectionalLight3D", "Environment3D", "Streaming3D"];
        let mut below = Vec::new();
        collect_authored_entities(&raw.children, &mut below);
        for component in below.iter().flat_map(|child| &child.components).filter(|component| component.ty.name == AREA) {
            self.wrong_area(path, component.ty.span, "Only an entity at the root of the scene can have an `Area3D`.".into());
        }
        let area = entity.components.iter().find(|(_, component)| component.ty == AREA).map(|(name, _)| name.clone());
        let Some(scene) = area.and_then(|area| entity.given.get(&(Some(area), "scene".to_owned()))) else { return };
        // A file that isn't there is told where the document is looked through.
        let Some(file) = self.file(path, scene.trim_matches('"')) else { return };
        let own = raw.components.iter().find(|component| component.ty.name == AREA);
        let key = own.and_then(|own| own.fields.iter().filter_map(|field| field.first()).rfind(|key| key.name == "scene"));
        let span = key.map_or(raw.name.span, |key| key.span);
        if self.busy.contains(&file) {
            return self.wrong_area(path, span, "This area contains itself.".into());
        }
        let Some(tree) = self.sources.get(&file).and_then(|raw| raw.tree.as_ref()) else { return };
        if tree.kind != DocumentKind::Scene || !tree.is_3d {
            return self.wrong_area(path, span, format!("'{file}' isn't a 3D scene. An area requires one."));
        }
        self.document(&file);
        for (name, inner) in self.project.documents.get(&file).cloned().unwrap_or_default() {
            let has = |kinds: &[&str]| inner.components.values().any(|component| kinds.contains(&&*component.ty));
            if has(&[AREA]) {
                self.wrong_area(path, span, format!("'{name}' in '{file}' has an `Area3D` itself. An area can't contain another one."));
            } else if !has(&ONCE) {
                entity.children.entry(name).or_insert(inner);
            }
        }
        self.project.effective.insert(Anchor::new(path, raw.name.span), entity.clone());
    }

    /// Looks through the biome of every `Landscape3D` of an entity and those below it, where a document names it.
    fn landscapes(&mut self, path: &str, raw: &Entity, entity: &ResolvedEntity) {
        for (name, component) in entity.components.iter().filter(|(_, component)| component.ty == LANDSCAPE) {
            let own = raw.components.iter().filter(|own| own.name.name == *name).flat_map(|own| &own.fields).filter_map(|field| field.first());
            let given = raw.overrides.iter().filter(|value| value.len() == 2 && value[0].name == *name).map(|value| &value[1]);
            let Some(key) = own.chain(given).filter(|key| key.name == "biome").last() else { continue };
            // A file that isn't there is told where the document is looked through.
            let file = component.is_on(entity, name).then(|| entity.given.get(&(Some(name.clone()), "biome".to_owned()))).flatten();
            let Some(file) = file.and_then(|file| self.file(path, file.trim_matches('"'))) else { continue };
            for message in self.wrong_in_biome(&file) {
                self.wrong_area(path, key.span, message);
            }
        }
        for child in &raw.children {
            if let Some(resolved) = entity.children.get(&child.name.name) {
                self.landscapes(path, child, resolved);
            }
        }
    }

    /// What keeps a prefab from being a biome, as Horizon tells it when the scene is loaded.
    fn wrong_in_biome(&mut self, file: &str) -> Vec<String> {
        let Some(tree) = self.sources.get(file).and_then(|raw| raw.tree.as_ref()) else { return Vec::new() };
        if tree.kind != DocumentKind::Prefab || !tree.is_3d {
            return vec![format!("'{file}' isn't a 3D prefab. A `Landscape3D` requires one.")];
        }
        if self.busy.contains(file) {
            return vec!["This biome contains its own landscape.".into()];
        }
        self.document(file);
        let mut biome = Biome::default();
        let documents = &self.project.documents;
        documents.get(file).into_iter().flatten().for_each(|(name, root)| biome.read(name, root));
        let mut wrong: Vec<_> = biome.empty.iter().map(|name| format!("The stand '{name}' in '{file}' has no trees. Add entities with a `Mesh3D` below it.")).collect();
        wrong.extend(biome.twice.iter().map(|(one, two, kind)| {
            format!("'{one}' and '{two}' in '{file}' both have a `GroundCover3D` with `kind: {kind}`. A biome can have only one.")
        }));
        // Nobody knows what is in a prefab that can't be read.
        if !biome.partial && !biome.has_forest {
            wrong.push(format!("'{file}' has no `TreeStand3D` with `habitat: mixed`. A biome requires one."));
        }
        if !biome.partial && !biome.has_ground {
            wrong.push(format!("'{file}' has no `Terrain3D` for the ground. A biome requires one."));
        }
        wrong
    }

    fn wrong_area(&mut self, path: &str, span: Span, message: String) {
        self.project.issues.push(Issue { at: Anchor::new(path, span), code: "T023", message, related: vec![], fix: None, is_3d: true });
    }

    /// The file of the prefab an entity is made from, or what is wrong with it. `None` if nobody knows here what is in it.
    fn prefab(&mut self, path: &str, raw: &Entity) -> std::result::Result<Option<String>, String> {
        let tree = |prefab: &str| self.sources.get(prefab).and_then(|raw| raw.tree.as_ref());
        let (name, prefab) = match &raw.base_file {
            Some(file) => {
                let found = self.file(path, &file.name);
                if let Some(found) = &found {
                    self.project.files.insert(Anchor::new(path, file.span), found.clone());
                }
                (key(&file.name, ".prefab.hor").unwrap_or_else(|| file.name.clone()), found)
            }
            None => {
                let last = raw.base.last().map_or("", |last| &*last.name);
                if raw.base.len() != 2 || raw.base[0].name != "prefabs" {
                    return Err(format!("Prefabs are identified by their file name only: `prefabs.{last}`."));
                }
                match self.prefabs.get(last).map_or(&[][..], Vec::as_slice) {
                    [one, two, ..] => return Err(format!("Duplicate name: '{one}' and '{two}'. Rename one of them.")),
                    files => (last.to_owned(), files.first().cloned()),
                }
            }
        };
        let Some(prefab) = prefab else {
            let own = self.documents.keys().filter_map(|key| key.strip_prefix("prefabs."));
            let hint = hidl_syntax::layouts::hint(&name, own);
            return Err(format!("Unknown prefab '{name}'{}", if hint.is_empty() { "." } else { &hint }));
        };
        let Some(found) = tree(&prefab) else { return Ok(None) };
        if found.kind != DocumentKind::Prefab {
            return Err(format!("'{prefab}' is a scene. An entity requires a prefab."));
        }
        if self.busy.contains(&prefab) {
            return Err(format!("The prefab '{name}' contains itself."));
        }
        if found.is_3d != self.is_3d(path) {
            let (its, own) = if found.is_3d { ("3D", "2D") } else { ("2D", "3D") };
            return Err(format!("The prefab '{name}' is {its} and this document is {own}. Both must be the same."));
        }
        Ok(Some(prefab))
    }

    fn entity(
        &mut self,
        path: &str,
        raw: &Entity,
        inherited: Option<ResolvedEntity>,
    ) -> ResolvedEntity {
        let origin = Anchor::new(path, raw.name.span);
        let has_prefab = inherited.is_some() || !raw.base.is_empty() || raw.base_file.is_some();
        let mut base = inherited;
        let mut unknown_base = false;
        if !raw.base.is_empty() || raw.base_file.is_some() {
            match self.prefab(path, raw) {
                Ok(Some(prefab)) => {
                    self.document(&prefab);
                    base = self.project.documents[&prefab].values().next().cloned();
                }
                Ok(None) => {}
                Err(message) => {
                    unknown_base = true;
                    self.base_issue(path, raw, message);
                }
            }
            if base.is_none() && !unknown_base {
                // It comes with the engine or can't be read, so what it has can't be told from here.
                let mut entity = Member::new("Entity", WorldKind::Entity, None);
                entity.partial = true;
                base = Some(ResolvedEntity {
                    entity,
                    components: Members::new(),
                    children: BTreeMap::new(),
                    is_3d: self.is_3d(path),
                    given: BTreeMap::new(),
                    asked: BTreeMap::new(),
                });
            }
            // An explicitly instanced prefab introduces a new entity identity.
            if let Some(base) = &mut base {
                base.entity.origin = Some(origin.clone());
            }
        }
        let mut entity = base.unwrap_or_else(|| ResolvedEntity {
            entity: Member::new("Entity", WorldKind::Entity, Some(origin.clone())),
            components: Members::new(),
            children: BTreeMap::new(),
            is_3d: false,
            given: BTreeMap::new(),
            asked: BTreeMap::new(),
        });
        entity.is_3d = self.is_3d(path);
        // Without its prefab nobody knows what else it has.
        entity.entity.partial |= entity.is_3d && unknown_base;
        for value in raw.overrides.iter().filter(|value| value.len() > 1 && !entity.entity.partial && !unknown_base) {
            let first = &value[0];
            let made = raw.components.iter().map(|component| &component.name).chain(raw.children.iter().map(|child| &child.name));
            let is_later = made.clone().any(|made| made.name == first.name && made.span.start > first.span.start);
            let is_there = entity.components.contains_key(&first.name) || entity.children.contains_key(&first.name);
            // Without a prefab the reader of the document has told it.
            if has_prefab && is_later && !is_there {
                self.project.issues.push(Issue {
                    at: Anchor::new(path, Span { start: first.span.start, end: value[value.len() - 1].span.end }),
                    code: "P004",
                    message: hidl_syntax::documents::too_early(&first.name),
                    related: vec![],
                    fix: None,
                    is_3d: entity.is_3d,
                });
            }
        }
        for removal in &raw.removed {
            let component = entity.components.remove(&removal.name).is_some();
            entity.asked.remove(&removal.name);
            let child = entity.children.remove(&removal.name).is_some();
            if !component && !child && !entity.entity.partial && !unknown_base {
                self.project.issues.push(Issue {
                    at: Anchor::new(path, removal.span),
                    code: "T019",
                    message: format!("Component or entity '{}' to remove not found.", removal.name),
                    related: vec![],
                    fix: None,
                    is_3d: entity.is_3d,
                });
            }
        }
        for component in &raw.components {
            let defined = Anchor::new(path, component.name.span);
            let mut member = self
                .project
                .types
                .get(&component.ty.name)
                .cloned()
                .unwrap_or_else(|| Member::new(&component.ty.name, WorldKind::Component, None));
            member.origin = entity
                .components
                .get(&component.name.name)
                .filter(|base| base.ty == component.ty.name)
                .and_then(|base| base.origin.clone())
                .or(Some(defined));
            if let Some(previous) = entity.components.get(&component.name.name)
                && previous.ty == component.ty.name
            {
                for (name, inherited) in &previous.children {
                    member
                        .children
                        .entry(name.clone())
                        .or_insert_with(|| inherited.clone());
                }
            } else {
                if let Some(previous) = entity.components.get(&component.name.name) {
                    let (name, is, wanted) = (&component.name.name, &previous.ty, &component.ty.name);
                    let message = format!(
                        "'{name}' is a component {is} in the prefab and a {wanted} here. Rename this one, or add `remove {name}` before it."
                    );
                    self.project.issues.push(Issue {
                        at: Anchor::new(path, component.name.span),
                        code: "T010",
                        message,
                        related: previous.origin.iter().cloned().collect(),
                        fix: None,
                        is_3d: entity.is_3d,
                    });
                }
                entity.given.retain(|(of, _), _| of.as_ref() != Some(&component.name.name));
                entity.asked.remove(&component.name.name);
            }
            if let Some(needs) = self.project.asking.get(&component.ty.name).and_then(|kind| kind.needs.as_ref()) {
                let own = component.fields.iter().filter_map(|field| field.first()).rfind(|key| key.name == needs.field);
                let own = own.map(|key| self.written(path, key.span).to_owned());
                let (_, written) = entity.asked.entry(component.name.name.clone()).or_insert_with(|| (needs.field.clone(), None));
                *written = own.or(written.take());
            }
            for field in &component.fields {
                let Some(key) = field.first() else {
                    continue;
                };
                // The empty path of a file is none.
                let of = &component.ty.name;
                let is_of_engine = || D2.component(of).is_some() || D3.component(of).is_some();
                let written = self.written(path, key.span);
                let is_none = written == "\"\"" && is_of_engine();
                let given = (Some(component.name.name.clone()), key.name.clone());
                let written = if field.len() == 1 { written.to_owned() } else { String::new() };
                if is_none { entity.given.remove(&given) } else { entity.given.insert(given, written) };
                let authored = Some(Anchor::new(path, key.span));
                let item = member
                    .children
                    .entry(key.name.clone())
                    .or_insert_with(|| Member::new("authored", WorldKind::Field, None));
                // A script component's field keeps pointing at its declaration.
                if item.origin.is_none() {
                    item.origin = authored;
                }
                let in_group = field.get(1).and_then(|key| Some((key, item.children.get_mut(&key.name)?)));
                if let Some((key, item)) = in_group {
                    item.origin = Some(Anchor::new(path, key.span));
                }
            }
            entity
                .components
                .insert(component.name.name.clone(), member);
        }
        for child in &raw.children {
            let inherited = entity.children.remove(&child.name.name);
            entity
                .children
                .insert(child.name.name.clone(), self.entity(path, child, inherited));
        }
        for value in &raw.overrides {
            let written = value.last().map_or("", |key| self.written(path, key.span)).to_owned();
            entity.give(value, &written);
            if !self.project.asking.is_empty() {
                entity.answer(value, &written);
            }
        }
        self.hidden_children(path, raw, &entity);
        self.project.effective.insert(origin, entity.clone());
        entity
    }

    /// Reports what is written here and gives an entity the name of something that the one above it has itself. If both
    /// are written in one place, that is reported where a document is read.
    fn hidden_children(&mut self, path: &str, raw: &Entity, entity: &ResolvedEntity) {
        let own = entity_fields(entity.is_3d);
        let children = raw.children.iter().map(|child| &child.name);
        let components = raw.components.iter().map(|component| &component.name);
        for name in children.clone().chain(components.clone()) {
            let what = match entity.components.get(&name.name) {
                Some(component) => format!("the component {}", component.ty),
                None if own.contains_key(&name.name) => "a member of every entity".into(),
                None => continue,
            };
            let is_it = |other: &Segment| other.name == name.name;
            let both = children.clone().any(is_it) && components.clone().any(is_it);
            if entity.children.contains_key(&name.name) && !both {
                self.project.issues.push(Issue {
                    at: Anchor::new(path, name.span),
                    code: "P004",
                    message: format!(
                        "An entity below '{}' and {what} are both named '{1}'. Scripts only find {what} with `{1}`.",
                        raw.name.name, name.name
                    ),
                    related: vec![],
                    fix: None,
                    is_3d: entity.is_3d,
                });
            }
        }
    }

    fn base_issue(&mut self, path: &str, raw: &Entity, message: String) {
        let base = raw.base_file.as_slice().iter().chain(&raw.base);
        let span = Span {
            start: base.clone().next().unwrap().span.start,
            end: base.last().unwrap().span.end,
        };
        self.project.issues.push(Issue {
            at: Anchor::new(path, span),
            code: "T023",
            message,
            related: vec![],
            fix: None,
            is_3d: self.is_3d(path),
        });
    }
}

struct Site<'a> {
    path: &'a str,
    entity: &'a ResolvedEntity,
}

fn collect_sites<'a>(
    path: &'a str,
    roots: &'a BTreeMap<String, ResolvedEntity>,
    behaviour: &str,
    sites: &mut Vec<Site<'a>>,
) {
    for entity in roots.values() {
        if entity
            .components
            .values()
            .any(|member| member.ty == behaviour)
        {
            sites.push(Site { path, entity });
        }
        collect_sites(path, &entity.children, behaviour, sites);
    }
}

fn intersect(tables: &[Members]) -> Members {
    let mut result = Members::new();
    for name in tables
        .iter()
        .flat_map(|table| table.keys())
        .collect::<BTreeSet<_>>()
    {
        let matches: Vec<_> = tables.iter().filter_map(|table| table.get(name)).collect();
        let mut member = matches[0].clone();
        member.partial =
            matches.len() != tables.len() || matches.iter().any(|m| m.ty != member.ty || m.partial);
        member.refused = matches.iter().find_map(|m| m.refused.clone());
        if member.partial || matches.iter().any(|m| m.origin != member.origin) {
            member.origin = None;
        }
        member.children = intersect(
            &matches
                .into_iter()
                .map(|m| m.children.clone())
                .collect::<Vec<_>>(),
        );
        result.insert(name.clone(), member);
    }
    result
}

fn collect_authored_entities<'a>(entities: &'a [Entity], result: &mut Vec<&'a Entity>) {
    for entity in entities {
        result.push(entity);
        collect_authored_entities(&entity.children, result);
    }
}

impl Resolver<'_> {
    /// What to say about a behaviour that nothing of its target has. `found` says whether there is such a file.
    fn nowhere(&self, behaviour: &Behaviour, found: bool) -> String {
        let target = dotted(&behaviour.target);
        let (own, name) = (&behaviour.name, target.rsplit('.').next().unwrap_or(""));
        if found {
            return format!("`{target}` contains no {own}. Add `{own} {} {{}},` to its entity.", hidl_compiler::field_for(own));
        }
        let kind = if target.starts_with("scenes.") { "scene" } else { "prefab" };
        let folder = format!("{kind}s.");
        let hint = hidl_syntax::layouts::hint(name, self.documents.keys().filter_map(|key| key.strip_prefix(&folder)));
        format!("Unknown {kind} '{name}'{}", if hint.is_empty() { "." } else { &hint })
    }

    /// A test sees the entities of the scene that it names, and is on none of them.
    fn scope_of_a_test(&mut self, file: &str, test: &Behaviour) {
        let path = self.documents.get(&dotted(&test.target)).cloned();
        if path.is_none()
            && let Some(span) = test.target_span
        {
            let message = self.nowhere(test, false);
            self.project.issues.push(Issue { at: Anchor::new(file, span), code: "T021", message, related: vec![], fix: None, is_3d: false });
        }
        let roots = path.as_ref().and_then(|path| self.project.documents.get(path));
        let scene = roots.into_iter().flatten().map(|(name, root)| (name.clone(), root.as_member())).collect();
        let is_3d = path.map_or(self.project.is_3d, |path| self.is_3d(&path));
        let scope = BindingScope { me: Members::new(), nodes: Members::new(), scene, is_3d, open: true, is_test: true };
        self.project.scopes.insert((file.to_owned(), test.span.start), scope);
    }

    fn scopes(&mut self) {
        for (file, source) in self.sources {
            for behaviour in &source.behaviours {
                if behaviour.is_test {
                    self.scope_of_a_test(file, behaviour);
                    continue;
                }
                let mut sites = vec![];
                for (path, roots) in &self.project.documents {
                    collect_sites(path, roots, &behaviour.name, &mut sites);
                }
                let explicit = self.documents.get(&dotted(&behaviour.target));
                let mut active: Vec<_> = sites
                    .iter()
                    .filter(|site| {
                        behaviour.target.is_empty()
                            || explicit.is_some_and(|path| path == site.path)
                    })
                    .collect();
                // Before anything attaches it, `for prefabs.x` still names the entity to expect.
                let target = explicit.and_then(|path| {
                    let mut roots = self.project.documents.get(path)?.values();
                    let entity = roots.next()?;
                    roots.next().is_none().then_some(Site { path, entity })
                });
                if active.is_empty()
                    && let Some(span) = behaviour.target_span
                {
                    let fix = explicit.and_then(|path| {
                        let tree = self.sources.get(path)?.tree.as_ref()?;
                        let [root] = tree.entities.as_slice() else {
                            return None;
                        };
                        let end = root.body.end.checked_sub(1)?;
                        let anchor = Anchor::new(path, Span { start: end, end });
                        let params = &source.types[&behaviour.name].children;
                        if params
                            .values()
                            .any(|param| param.kind == WorldKind::Field && param.ty == "dynamic")
                        {
                            return None;
                        }
                        Some((
                            anchor,
                            format!("\n    {} {} {{}},\n", behaviour.name, hidl_compiler::field_for(&behaviour.name)),
                        ))
                    });
                    self.project.issues.push(Issue {
                        at: Anchor::new(file, span), code: "T021",
                        message: self.nowhere(behaviour, explicit.is_some()),
                        related: vec![], fix,
                        is_3d: explicit.is_some_and(|path| self.is_3d(path)),
                    });
                }
                let own = &self.project.types;
                let known = |ty: &str| own.contains_key(ty) || D3.component(ty).or_else(|| D2.component(ty)).is_some();
                let unknown: Vec<_> = behaviour.expects.values().filter(|contract| !known(&contract.ty)).cloned().collect();
                for contract in &unknown {
                    let Some(at) = contract.origin.clone() else { continue };
                    let known = own.keys().map(String::as_str).chain(D2.usable().chain(D3.usable()).map(|c| c.name));
                    let hint = hidl_syntax::layouts::hint(&contract.ty, known);
                    // One for each kind of game.
                    let both = ["2D", "3D"].map(|kind| format!("{}{kind}", contract.ty));
                    let elsewhere = hidl_compiler::part_elsewhere(&contract.ty, contract.ty.ends_with("3D"));
                    let hint = match hint.is_empty() {
                        true if elsewhere.is_some() => match elsewhere.unwrap_or(Err("")) {
                            Ok(own) => format!(". Did you mean '{own}'?"),
                            Err(more) => format!(". {more}."),
                        },
                        true if both.iter().all(|ty| D3.component(ty).or_else(|| D2.component(ty)).is_some()) => format!(". Available: {} and {}.", both[0], both[1]),
                        true => ".".into(),
                        false => hint,
                    };
                    self.project.issues.push(Issue {
                        at, code: "R001",
                        message: format!("Unknown component '{}'{hint}", contract.ty),
                        related: vec![], fix: None, is_3d: false,
                    });
                }
                for site in &sites {
                    for (required, contract) in &behaviour.expects {
                        if unknown.iter().any(|other| other.ty == contract.ty) {
                            continue;
                        }
                        if site
                            .entity
                            .components
                            .get(required)
                            .is_none_or(|item| item.ty != contract.ty)
                            && let Some(at) = &site.entity.entity.origin
                        {
                            // Report once at the authored entity, including inherited attachments.
                            let issue = Issue {
                                at: at.clone(),
                                code: "T022",
                                message: format!(
                                    "{0} requires a {2} with the name '{1}' in the same entity. Add `{2} {1} {{}},` here",
                                    behaviour.name, required, contract.ty
                                ),
                                related: contract.origin.clone().into_iter().collect(),
                                fix: None,
                                is_3d: site.entity.is_3d,
                            };
                            if !self.project.issues.contains(&issue) {
                                self.project.issues.push(issue);
                            }
                        }
                    }
                }
                if active.is_empty() {
                    active.extend(target.as_ref());
                }
                let is_3d = if active.is_empty() {
                    // Nothing has it yet. What it expects says which kind of game it is for, and else the project.
                    let mut expects = behaviour.expects.values().map(|contract| contract.ty.as_str());
                    let mut trees = self.sources.values().filter_map(|raw| raw.tree.as_ref());
                    expects.any(|ty| D3.component(ty).is_some() && D2.component(ty).is_none())
                        || self.project.is_3d && trees.all(|tree| tree.is_3d)
                } else {
                    active.iter().all(|site| site.entity.is_3d)
                };
                let open = active.iter().any(|site| site.entity.entity.partial);
                let mut me = if active.is_empty() {
                    entity_fields(is_3d)
                } else {
                    intersect(
                        &active
                            .iter()
                            .map(|site| site.entity.members())
                            .collect::<Vec<_>>(),
                    )
                };
                let nodes = intersect(
                    &active
                        .iter()
                        .map(|site| site.entity.descendants())
                        .collect::<Vec<_>>(),
                );
                for (name, contract) in &behaviour.expects {
                    let mut contract = contract.clone();
                    let actual = me.get(name).filter(|m| !m.partial && m.ty == contract.ty);
                    if let Some(actual) = actual {
                        contract.origin = actual.origin.clone().or(contract.origin);
                    }
                    contract.children = self
                        .project
                        .types
                        .get(&contract.ty)
                        .map_or_else(Members::new, |ty| ty.children.clone());
                    me.insert(name.clone(), contract);
                }
                let scene_paths: BTreeSet<_> = active
                    .iter()
                    .map(|s| s.path)
                    .filter(|path| {
                        self.sources[*path]
                            .tree
                            .as_ref()
                            .is_some_and(|tree| tree.kind == DocumentKind::Scene)
                    })
                    .collect();
                let entities = |path: &str| -> Members {
                    self.project.documents[path]
                        .iter()
                        .map(|(name, root)| (name.clone(), root.as_member()))
                        .collect()
                };
                let scene = if scene_paths.is_empty() {
                    // A spawned prefab can run in any scene, so offer the entities of all of them.
                    let mut all = Members::new();
                    for (path, source) in self.sources {
                        if source
                            .tree
                            .as_ref()
                            .is_some_and(|tree| tree.kind == DocumentKind::Scene)
                        {
                            for (name, member) in entities(path) {
                                match all.entry(name) {
                                    Entry::Vacant(slot) => {
                                        slot.insert(member);
                                    }
                                    // Which of the two it is depends on the scene.
                                    Entry::Occupied(mut slot) if is_3d => slot.get_mut().partial = true,
                                    Entry::Occupied(_) => {}
                                }
                            }
                        }
                    }
                    all
                } else {
                    intersect(
                        &scene_paths
                            .iter()
                            .map(|path| entities(path))
                            .collect::<Vec<_>>(),
                    )
                };
                let key = (file.clone(), behaviour.span.start);
                self.project.sites.insert(
                    key.clone(),
                    sites
                        .iter()
                        .filter_map(|site| {
                            site.entity
                                .entity
                                .origin
                                .as_ref()
                                .map(|origin| Anchor::new(site.path, origin.span))
                                .filter(|_| {
                                    site.entity
                                        .entity
                                        .origin
                                        .as_ref()
                                        .is_some_and(|anchor| anchor.path == site.path)
                                })
                        })
                        .collect(),
                );
                self.project
                    .scopes
                    .insert(key, BindingScope { me, nodes, scene, is_3d, open, is_test: false });
            }
        }
    }
}

/// The kind of file that the path of an image, a map, a sound, a font, a model, a shaped block, its hair or a table of colors ends
/// like. The server tells only of these which ones there are, so a file of any other kind that a field names is reported as missing.
pub(crate) fn asset_kind(path: &str) -> Option<&'static str> {
    if path.to_ascii_lowercase().ends_with(".block.json") {
        return Some("blocks");
    }
    Some(match path.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ase" | "aseprite" => "sprites",
        "atlas" | "spritesheet" => "sheets",
        "tmx" | "tsx" | "ldtk" => "maps",
        "wav" | "ogg" | "mp3" | "flac" | "opus" => "audio",
        "ttf" | "otf" | "woff" | "woff2" => "fonts",
        "glb" | "gltf" | "obj" => "models",
        "groom" => "grooms",
        "cube" => "tables",
        _ => return None,
    })
}

#[salsa::tracked(returns(copy))]
fn is_3d_document(db: &dyn Db, file: Source) -> bool {
    schema::is_3d_document(file.text(db))
}

/// Whether the project has a 3D document, and with it the names of the 3D engine.
#[salsa::tracked(returns(copy))]
pub(super) fn is_3d(db: &dyn Db, workspace: Workspace) -> bool {
    workspace.files(db).values().any(|&file| is_3d_document(db, file))
}

#[salsa::tracked(returns(ref))]
fn project_world(db: &dyn Db, workspace: Workspace) -> Project {
    let files = workspace.files(db);
    let sources: BTreeMap<_, _> = files
        .iter()
        .map(|(path, &file)| (path.clone(), authored(db, file)))
        .collect();
    let mut resolver = Resolver {
        db,
        workspace,
        sources: &sources,
        documents: BTreeMap::new(),
        prefabs: BTreeMap::new(),
        busy: BTreeSet::new(),
        project: Project::default(),
    };
    let named = |schema: &'static EngineSchema, names: &[&str]| -> Members {
        let roots = names.iter().filter_map(|name| schema.root(name));
        let members = roots.map(|root| {
            let children = engine_members(schema, root.members);
            (root.name.to_owned(), Member { children, doc: root.doc, ..Member::namespace() })
        });
        members.collect()
    };
    let project = &mut resolver.project;
    project.types = builtin_components(&D2).collect();
    project.engine_2d = named(&D2, &["debug", "input", "physics2d"]);
    if is_3d(db, workspace) {
        project.is_3d = true;
        project.types.extend(builtin_components(&D3));
        project.engine = named(&D3, &[&["world", "input"][..], schema::NAMES_3D].concat());
    }
    let is_3d = resolver.project.is_3d;
    let namespaces = &mut resolver.project.namespaces;
    for root in ["prefabs", "environments", "materials", "garments", "scenes", "layouts", "layers", "tags", "actions"] {
        namespaces.insert(root.into(), Member::namespace());
    }
    let layers = &mut namespaces.get_mut("layers").unwrap().children;
    layers.insert("default".into(), Member::new("layers", WorldKind::Field, None));
    let actions = &mut namespaces.get_mut("actions").unwrap().children;
    for (name, keys) in schema::actions(is_3d) {
        let mut action = Member::new("actions", WorldKind::Field, None);
        action.doc = if keys.is_empty() { "It follows the mouse." } else { keys };
        actions.insert(name.into(), action);
    }
    for (path, source) in &sources {
        if let Some(name) = key(path, ".prefab.hor") {
            resolver.prefabs.entry(name).or_default().push(path.clone());
        }
        resolver.project.types.extend(source.types.clone());
        for (key, namespace) in &source.project {
            namespaces
                .get_mut(key)
                .unwrap()
                .children
                .extend(namespace.children.clone());
        }
        if let Some(tree) = &source.tree
            && let Some((root, name)) = doc_key(path, tree)
        {
            let qualified = format!("{root}.{name}");
            if let Some(previous) = resolver.documents.insert(qualified.clone(), path.clone())
                && !previous.is_empty()
            {
                resolver.documents.insert(qualified, String::new());
            }
        }
        if let Some((kind, name)) = PresetKind::of(path).and_then(|kind| Some((kind, key(path, kind.ending())?))) {
            let preset = Member::new("asset", WorldKind::Asset, Some(Anchor::new(path, Span::default())));
            namespaces.get_mut(kind.list()).unwrap().children.insert(name, preset);
        }
        if let Some(name) = key(path, ".garment.hor") {
            let garment = Member::new("asset", WorldKind::Asset, Some(Anchor::new(path, Span::default())));
            namespaces.get_mut("garments").unwrap().children.insert(name, garment);
        }
        if let Some(name) = key(path, ".layout.hor") {
            namespaces.get_mut("layouts").unwrap().children.insert(
                name,
                Member::new(
                    "Layout",
                    WorldKind::Asset,
                    Some(Anchor::new(path, Span::default())),
                ),
            );
        }
    }
    resolver.project.asking = asking(db, workspace, &sources);
    for path in sources.keys().filter(|path| sources[*path].tree.is_some()) {
        resolver.document(path);
    }
    for (name, path) in &resolver.documents {
        let (namespace, name) = name.split_once('.').unwrap();
        if let Some(entities) = resolver.project.documents.get(path) {
            let (kind, ty) = if namespace == "prefabs" {
                (WorldKind::Prefab, "Prefab")
            } else {
                (WorldKind::Entity, "Scene")
            };
            let span = sources[path].tree.as_ref().map_or_else(Span::default, declaration);
            let mut entry = Member::new(ty, kind, Some(Anchor::new(path, span)));
            entry.children.extend(
                entities
                    .iter()
                    .map(|(name, entity)| (name.clone(), entity.as_member())),
            );
            resolver
                .project
                .namespaces
                .get_mut(namespace)
                .unwrap()
                .children
                .insert(name.into(), entry);
        }
    }
    declare(&mut resolver.project, &sources);
    let project = &mut resolver.project;
    let kinds = sources.values().flat_map(|source| &source.components);
    let kinds = kinds.filter_map(|name| Some((name.clone(), project.place(project.types.get(name)?)))).collect();
    project.declared.components = Some(kinds);
    let parts = project.parts();
    resolver.project.declared.has_all_parts = !parts.is_empty() && resolver.project.declared.tags.is_some();
    resolver.project.declared.parts = parts;
    let copies = resolver.documents.iter().filter_map(|(name, path)| {
        let mut roots = resolver.project.documents.get(path)?.values();
        let entity = roots.next().filter(|_| roots.next().is_none())?;
        Some((name.strip_prefix("prefabs.")?.to_owned(), resolver.project.place(&entity.as_member())))
    });
    resolver.project.declared.copies = copies.collect();
    resolver.scopes();
    resolver.project
}

/// The whole declaration of a document, which keeps its identity apart from the root entity's.
fn declaration(tree: &DocumentTree) -> Span {
    tree.entities.first().map_or_else(Span::default, |entity| entity.span)
}

/// The kinds of marker with a `@needs`, by their names.
fn asking(db: &dyn Db, workspace: Workspace, sources: &BTreeMap<String, &Authored>) -> BTreeMap<String, Kind> {
    let scripts = workspace.files(db).iter().filter(|(path, _)| sources[*path].tree.is_none());
    let scripts = scripts.map(|(_, &file)| &queries::parse(db, file).ast);
    let scripts: Vec<_> = scripts.filter(|ast| ast.source().contains("@needs")).collect();
    if scripts.is_empty() {
        return BTreeMap::new();
    }
    let mut enums: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, cases) in sources.values().flat_map(|source| &source.enums) {
        enums.entry(name.clone()).or_default().extend(cases.iter().cloned());
    }
    let kinds = scripts.into_iter().flat_map(|ast| markers::kinds(ast, &enums)).filter(|kind| kind.needs.is_some());
    kinds.map(|kind| (kind.name.clone(), kind)).collect()
}

/// The markers that a scene lacks although the `@needs` of their kind asks for them, told at the first one it has.
fn lacking(path: &str, tree: &DocumentTree, project: &Project) -> Vec<Finding> {
    if !matches!(doc_key(path, tree), Some(("scenes", _))) {
        return vec![];
    }
    let mut findings = vec![];
    for (name, kind) in &project.asking {
        let (mut there, mut first) = (vec![], None);
        for raw in &tree.entities {
            let Some(entity) = project.effective.get(&Anchor::new(path, raw.name.span)) else { continue };
            entity.answers(name, &mut there);
            first = first.or_else(|| (!there.is_empty()).then_some(raw.name.span));
        }
        if let Some((span, says)) = first.zip(kind.lacking(there)) {
            let message = format!("{says}. `@needs` of {name} requires one of each.");
            findings.push(Finding { span, code: "W011", message, suggestion: None });
        }
    }
    findings
}

/// Writes a type without the type alias that it is.
fn stands_for(ty: &mut String, aliases: &BTreeMap<String, hidl_compiler::limits::Alias>) {
    for _ in 0..16 {
        let bare = ty.trim_end_matches('?').trim_end();
        let Some(alias) = aliases.get(bare) else { break };
        let mark = if bare.len() < ty.len() && !alias.ty.ends_with('?') { "?" } else { "" };
        *ty = format!("{}{mark}", alias.ty);
    }
}

/// Collects what the texts, calls and values of a project can name.
fn declare(project: &mut Project, sources: &BTreeMap<String, &Authored>) {
    let mut functions: BTreeMap<_, Vec<_>> = BTreeMap::new();
    let mut aliases = BTreeMap::new();
    let mut twice = BTreeSet::new();
    for source in sources.values() {
        project.sets.extend(source.sets.iter().cloned());
        project.conditional.extend(source.conditional.clone());
        project.ranges.extend(source.ranges.clone());
        aliases.extend(source.aliases.iter().map(|(name, alias)| (name.clone(), alias.clone())));
        project.fields.extend(source.fields.clone());
        for (name, cases) in &source.enums {
            project.declared.enums.entry(name.clone()).or_default().extend(cases.iter().cloned());
        }
        project.declared.cases_with_values.extend(source.cases_with_values.iter().cloned());
        project.declared.keep.extend(source.keep.iter().cloned());
        project.declared.prefabs.extend(source.prefabs.iter().cloned());
        for (name, params) in &source.functions {
            functions.entry(name.clone()).or_default().push(params);
        }
        for (name, called) in &source.called {
            if project.declared.called.insert(name.clone(), called.clone()).is_some() {
                twice.insert(name);
            }
        }
    }
    if !aliases.is_empty() {
        for field in project.fields.values_mut().flat_map(|place| place.children.values_mut()) {
            stands_for(&mut field.ty, &aliases);
        }
    }
    project.ranges.retain(|_, values| {
        values.complete(&aliases);
        !values.ranges.is_empty()
    });
    // Of two with one name nobody knows here which is called.
    project.declared.called.retain(|name, _| !twice.contains(name));
    let once = functions.into_iter().filter(|(_, all)| all.len() == 1);
    project.declared.functions = once.map(|(name, all)| (name, all[0].clone())).collect();
    if sources.values().any(|source| source.manifest) {
        let names = |of: &str| Some(project.namespaces.get(of)?.children.keys().cloned().collect());
        project.declared.layers = names("layers");
        project.declared.tags = names("tags");
        project.declared.actions = names("actions");
        let engine = schema::actions(project.is_3d).filter(|(_, keys)| !keys.starts_with('{'));
        project.declared.one_way = engine.map(|(name, _)| name.to_owned()).collect();
        for (name, is_one_way) in sources.values().flat_map(|source| &source.one_way) {
            if *is_one_way {
                project.declared.one_way.insert(name.clone());
            } else {
                project.declared.one_way.remove(name);
            }
        }
    }
}

impl Project {
    /// The entities and components below every entity of every document, by their names.
    fn parts(&self) -> BTreeMap<String, Place> {
        let mut parts: BTreeMap<String, Place> = BTreeMap::new();
        let mut todo: Vec<_> = self.documents.values().flat_map(BTreeMap::values).collect();
        while let Some(entity) = todo.pop() {
            for name in entity.children.keys() {
                // What it has below it is another thing in each place.
                let child = Place { ty: "Entity".into(), ..Place::default() };
                parts.entry(name.clone()).and_modify(|part| *part = both(part, &child.ty)).or_insert(child);
            }
            todo.extend(entity.children.values());
            for (name, component) in &entity.components {
                let ty = component.ty.rsplit('.').next().unwrap_or("");
                match parts.get_mut(name) {
                    Some(part) => *part = both(part, ty),
                    None => drop(parts.insert(name.clone(), self.place(component))),
                }
            }
        }
        /// The part, or one that nothing is known of if the name stands for something else somewhere.
        fn both(part: &Place, ty: &str) -> Place {
            if part.ty == ty { part.clone() } else { Place { open: true, ..Place::default() } }
        }
        parts
    }

    /// The names of all entities of all documents. `None` when one of them has parts that nobody here knows.
    fn names(&self) -> Option<BTreeSet<&str>> {
        let mut names = BTreeSet::new();
        let mut todo: Vec<_> = self.documents.values().flatten().collect();
        while let Some((name, entity)) = todo.pop() {
            if entity.entity.partial {
                return None;
            }
            names.insert(name.as_str());
            todo.extend(&entity.children);
        }
        Some(names)
    }

    /// What the checker of the compiler knows of a member.
    fn place(&self, member: &Member) -> Place {
        let ty = member.ty.rsplit('.').next().unwrap_or("");
        if member.refused.is_some() {
            return Place { refused: member.refused.clone(), ..Place::default() };
        }
        if member.partial {
            // It isn't the same everywhere the behaviour is.
            return Place { open: true, ..Place::default() };
        }
        let mut place = Place { ty: member.ty.clone(), writable: true, ..Place::default() };
        match member.kind {
            WorldKind::Entity => {
                let parts = (member.children.iter())
                    .filter(|(_, m)| matches!(m.kind, WorldKind::Entity | WorldKind::Component));
                place.children = parts.map(|(name, part)| (name.clone(), self.place(part))).collect();
                place.ty = "Entity".into();
                place.writable = false;
            }
            WorldKind::Component => {
                place.ty = ty.into();
                place.writable = false;
                if let Some(own) = self.fields.get(ty) {
                    place.open = own.open;
                    let fields = member.children.iter().filter(|(_, field)| field.ty != "authored");
                    let worked_out = |name: &String, field: &Member| Place {
                        worked_out: !own.open && !own.children.contains_key(name),
                        // Nobody can give it another entity.
                        writable: field.origin.is_some(),
                        ..self.place(field)
                    };
                    place.children = fields.map(|(name, field)| (name.clone(), worked_out(name, field))).collect();
                } else {
                    place.open = D3.component(ty).or_else(|| D2.component(ty)).is_none();
                }
            }
            _ => {}
        }
        place
    }

    /// The names a behaviour sees.
    fn world(&self, scope: &BindingScope) -> gameplay::World {
        let mut world = gameplay::engine_world();
        let places = |members: &Members| -> BTreeMap<String, Place> {
            members.iter().map(|(name, member)| (name.clone(), self.place(member))).collect()
        };
        for root in D3.roots {
            world.insert(root.name.into(), gameplay::root_place(root.name));
        }
        // They are looked at in the whole file, see `check_scenes`.
        world.remove("scenes");
        if !scope.is_3d {
            world.insert("pipeline".into(), gameplay::root_place("RenderPipeline2D"));
            for name in schema::NAMES_2D {
                world.insert((*name).into(), gameplay::root_place(name));
            }
        }
        let mut add = |name: &str, children, open| {
            if let Some(root) = world.get_mut(name) {
                root.children = children;
                root.open = open;
            }
        };
        let own = |members: &Members| -> Members {
            let kept = |m: &Member| matches!(m.kind, WorldKind::Entity | WorldKind::Component);
            members.iter().filter(|(_, m)| kept(m)).map(|(n, m)| (n.clone(), m.clone())).collect()
        };
        add("me", places(&own(&scope.me)), scope.open);
        add("nodes", places(&scope.nodes), scope.open);
        add("scene", places(&scope.scene), scope.scene.is_empty());
        add("world", places(&self.namespaces), false);
        let declared = self.declared.layers.is_some();
        for name in ["layers", "tags", "actions", "prefabs", "environments", "materials", "garments"] {
            let children = self.namespaces.get(name).map_or_else(BTreeMap::new, |m| places(&m.children));
            add(name, children, !matches!(name, "prefabs" | "environments" | "materials" | "garments") && !declared);
        }
        world
    }
}

/// What a layout reads: the entities of the scenes that show it. If none does, such as for one that another layout
/// includes, those of every scene, any of which may not be there.
#[salsa::tracked(returns(ref))]
fn layout_scope(db: &dyn Db, layout: Source) -> BindingScope {
    let workspace = *layout.workspace(db);
    let project = project_world(db, workspace);
    let folder = queries::package_root(db, workspace, layout.path(db));
    let name = layout.path(db)[folder.len()..].trim_start_matches('/');
    let scenes: Vec<_> = (workspace.files(db).iter())
        .filter(|(path, _)| project.documents.contains_key(*path))
        .filter(|(_, file)| document_tree(db, **file).as_ref().is_some_and(|tree| tree.kind == DocumentKind::Scene))
        .collect();
    let shows = |file: Source| {
        let ast = &queries::parse(db, file).ast;
        ast.nodes.iter().any(|node| {
            let value = node.children.last().filter(|_| node.kind == N::Property);
            let text = value.and_then(|&value| ast.nodes[value].span.text(ast.source()));
            text.and_then(hidl_syntax::unquote).is_some_and(|text| text == name)
        })
    };
    let showing: Vec<_> = scenes.iter().filter(|(_, file)| shows(**file)).copied().collect();
    let open = showing.is_empty();
    let used = if open { scenes } else { showing };
    let entities = |path: &String| -> Members {
        project.documents[path].iter().map(|(name, root)| (name.clone(), root.as_member())).collect()
    };
    let is_3d = used.iter().any(|(_, file)| is_3d_document(db, **file));
    let scene = intersect(&used.iter().map(|(path, _)| entities(path)).collect::<Vec<_>>());
    BindingScope { scene, is_3d, open, ..BindingScope::default() }
}

/// What is wrong in a layout: what no game could show, and what the scenes that show it don't have.
fn layout_findings(db: &dyn Db, layout: Source) -> Vec<Finding> {
    let ast = &queries::parse(db, layout).ast;
    let mistake = |mistake: hidl_syntax::layouts::Mistake| Finding {
        span: mistake.span,
        code: "T011",
        message: mistake.message,
        suggestion: None,
    };
    let mut findings: Vec<_> = hidl_syntax::layouts::check(ast).into_iter().map(mistake).collect();
    let workspace = *layout.workspace(db);
    let path = layout.path(db);
    let root = queries::package_root(db, workspace, path);
    let beside = path.strip_prefix(root).map_or("", |path| path.trim_start_matches('/'));
    let beside = beside.rsplit_once('/').map_or("", |(folder, _)| folder);
    let text = |id: hidl_syntax::NodeId| ast.nodes[id].span.text(ast.source()).unwrap_or_default();
    for part in ast.nodes.iter().filter(|node| node.kind == N::Construction) {
        let (Some(&kind), Some(&body)) = (part.children.first(), part.children.last()) else { continue };
        let kind = text(kind);
        if !matches!(kind, "image" | "include") {
            continue;
        }
        for &entry in &ast.nodes[body].children {
            let node = &ast.nodes[entry];
            let named = node.name.and_then(|name| name.text(ast.source()));
            let value = match node.kind {
                N::Property if named == Some("file") => node.children.last().copied(),
                N::Literal => Some(entry),
                _ => None,
            };
            let Some(value) = value.filter(|&value| ast.nodes[value].kind == N::Literal) else { continue };
            let Some(file) = text(value).strip_prefix('"').and_then(|file| file.strip_suffix('"')) else { continue };
            // An `include` begins at its own layout.
            let whole = match kind {
                "include" if !beside.is_empty() => format!("{beside}/{file}"),
                _ => file.to_owned(),
            };
            if !file.is_empty()
                && !file.contains("..")
                && let Some(message) = missing_file(db, workspace, path, &whole)
            {
                findings.push(Finding { span: ast.nodes[value].span, code: "T019", message, suggestion: None });
            }
        }
    }
    // One for a class has nothing of a scene.
    if hidl_syntax::layouts::class_of(ast).is_some() {
        return findings;
    }
    let project = project_world(db, workspace);
    let scope = layout_scope(db, layout);
    let children = scope.scene.iter().map(|(name, member)| (name.clone(), project.place(member))).collect();
    let scene = Place { ty: "scene".into(), children, open: scope.open, ..Place::default() };
    let sums = ast.nodes.iter().filter(|node| node.kind == N::Binary);
    findings.extend(sums.filter_map(|node| text_and_other(ast, node, &scene)));
    findings.extend(gameplay::check_reads(ast, &scene, scope.is_3d, &project.declared));
    findings.extend(listeners::unheard(db, workspace, ast));
    findings
}

/// `"Lives " + scene.Game.lives`: a text is only put together with a text, and the layout would say so in the game.
fn text_and_other(ast: &Ast, node: &hidl_syntax::Node, scene: &Place) -> Option<Finding> {
    let text = |span: Span| span.text(ast.source()).unwrap_or_default();
    let &[left, right] = &node.children[..] else { return None };
    if node.operator.map(text) != Some("+") {
        return None;
    }
    // Nothing is said about what isn't known.
    let is_text = |id: NodeId| {
        let node = &ast.nodes[id];
        let written = text(node.span);
        match node.kind {
            N::Interpolation => Some(true),
            N::Literal => Some(written.starts_with('"')),
            N::Member => {
                let mut names = written.split('.').map(str::trim);
                let place = names.next().filter(|&first| first == "scene").map(|_| scene)?;
                match &*names.try_fold(place, |place, name| place.children.get(name))?.ty {
                    "text" => Some(true),
                    "int" | "float" | "f32" | "f64" | "bool" => Some(false),
                    _ => None,
                }
            }
            _ => None,
        }
    };
    let (is_left, is_right) = (is_text(left)?, is_text(right)?);
    if is_left == is_right {
        return None;
    }
    let inside = |id: NodeId, is_text: bool| {
        let node = &ast.nodes[id];
        let written = text(node.span);
        let quoted = written.strip_prefix('$').unwrap_or(written);
        match is_text && node.kind != N::Member {
            // Outside of a `$"…"` a brace is only a brace.
            true if node.kind == N::Literal && quoted.contains(['{', '}']) => None,
            true => quoted.strip_prefix('"')?.strip_suffix('"').map(str::to_owned),
            false => Some(format!("{{{written}}}")),
        }
    };
    let whole = inside(left, is_left).zip(inside(right, is_right)).map(|(left, right)| format!("$\"{left}{right}\""));
    let example = whole.as_deref().map_or_else(String::new, |whole| format!(" Use `{whole}`."));
    let message = format!("Text can only be combined with text.{example}");
    Some(Finding { span: node.span, code: "T010", message, suggestion: whole })
}

/// What is wrong about the engine's world in one file, apart from the [`Issue`]s. In 2D that is only what scripts
/// do with the components of the engine.
#[salsa::tracked(returns(ref))]
pub(super) fn findings(db: &dyn Db, file: Source) -> Vec<Finding> {
    let workspace = *file.workspace(db);
    let in_3d = is_3d(db, workspace);
    let project = project_world(db, workspace);
    let ast = &queries::parse(db, file).ast;
    let path = file.path(db);
    if queries::is_manifest(path) {
        let of = |node: &&hidl_syntax::Node| {
            node.kind == N::Property && node.name.and_then(|name| name.text(ast.source())) == Some("entry_scene")
        };
        let scene = ast.nodes.iter().find(of).and_then(|node| node.children.last());
        return scene
            .and_then(|&scene| {
                let file = ast.nodes[scene].span.text(ast.source())?.trim_matches('"');
                let span = ast.nodes[scene].span;
                if file.is_empty() {
                    return None;
                }
                if file.ends_with(".hor") {
                    let message = missing_file(db, workspace, path, file)?;
                    return Some(Finding { span, code: "T019", message, suggestion: None });
                }
                // Only its file says which scene it is. The name alone leads to that.
                let root = queries::package_root(db, workspace, path);
                let scenes = workspace.files(db).keys().filter_map(|scene| Some((key(scene, ".scene.hor")?, scene.strip_prefix(root)?)));
                let scenes: BTreeMap<_, _> = scenes.collect();
                let near = hidl_syntax::layouts::nearest(file, scenes.keys().map(String::as_str));
                let meant = scenes.get(file).or_else(|| scenes.get(near?)).map(|scene| format!("\"{scene}\""));
                let shown = meant.as_deref().unwrap_or("\"scenes/Main.scene.hor\"");
                let message = format!("`entry_scene` must be a scene file, for example `{shown}`.");
                Some(Finding { span, code: "T019", message, suggestion: meant })
            })
            .into_iter()
            .collect();
    }
    let is_whole = queries::parse(db, file).errors.is_empty();
    if let Some(tree) = document_tree(db, file) {
        // What follows a syntax error isn't what was meant.
        if !is_whole {
            return vec![];
        }
        let mut entities = vec![];
        collect_authored_entities(&tree.entities, &mut entities);
        let places = places_of(project, path, Some(tree));
        let mut findings = missing_values(db, workspace, path, &tree, project, &entities);
        findings.extend(unfinished(path, project, &entities));
        findings.extend(lacking(path, &tree, project));
        findings.extend(ranges::of_document(path, project, &entities));
    findings.extend(effects::of_document(path, project, &entities));
        findings.extend(without_nav_mesh(path, &tree, project, &entities));
        let names = project.names();
        let missing = |asset: &str| missing_file(db, workspace, path, asset);
        findings.extend(world::check_document(
            ast,
            &surroundings(project, &|name| places.get(&name.start), &missing, names.as_ref()),
        ));
        return findings;
    }
    if queries::is_document(path) {
        return if is_whole { world::unreadable(ast) } else { vec![] };
    }
    if hidl_compiler::tiles::is_tiles(path) {
        // What follows a syntax error isn't what was meant.
        let missing = |image: &str| missing_file(db, workspace, path, image);
        return if is_whole { hidl_compiler::tiles::check(ast, &missing) } else { vec![] };
    }
    if hidl_compiler::garments::is_garment(path) {
        let missing = |asset: &str| missing_file(db, workspace, path, asset);
        return if is_whole { hidl_compiler::garments::check(ast, &missing) } else { vec![] };
    }
    if let Some(kind) = PresetKind::of(path) {
        return if is_whole { presets::findings(kind, db, workspace, path, ast) } else { vec![] };
    }
    // The engine alone knows what stands in a sheet, a list of clips or a rig, and none of it is code.
    if hidl_syntax::files::is_data(path) {
        return vec![];
    }
    if queries::is_layout(path) {
        let written = queries::parse(db, file).errors.is_empty();
        return if written { layout_findings(db, file) } else { vec![] };
    }
    let engine = gameplay::engine_world();
    let worlds = |wanted: bool| -> BTreeMap<_, _> {
        let of = |behaviour: &Behaviour| {
            let start = behaviour.span.start;
            let scope = project.scopes.get(&(path.into(), start)).filter(|scope| scope.is_3d == wanted)?;
            Some((start, project.world(scope)))
        };
        authored(db, file).behaviours.iter().filter_map(of).collect()
    };
    let types = queries::types(db, file);
    let shadowed = |byte| {
        let own = types.starting_at(byte)?;
        Some(gameplay::Own { function: own.kind == N::Function, ty: own.ty.clone() })
    };
    let (flat, deep) = (worlds(false), worlds(true));
    let all = |start| flat.get(&start).or_else(|| deep.get(&start));
    // What is in no behaviour is in 2D as well if the whole game is.
    let is_flat = !in_3d && project.declared.layers.is_some() && !project.documents.is_empty();
    let free = is_flat.then(|| project.world(&BindingScope { open: true, ..BindingScope::default() }));
    let world = |start| flat.get(&start).or(free.as_ref());
    let mut findings = gameplay::check_script_2d(ast, &world, &all, &shadowed, &project.declared);
    if project.declared.layers.is_some() {
        findings.extend(gameplay::check_scenes(ast, &shadowed, project.namespaces["scenes"].children.keys()));
        if ast.source().contains("change_scene") || ast.source().contains("spawn") {
            let all = all_behaviours(db, workspace);
            findings.extend(gameplay::check_values(ast, &shadowed, &|root, of| {
                let takes = all.iter().filter(|behaviour| is_for(behaviour, root, of));
                let suffix = if root == "scenes" { ".scene.hor" } else { ".prefab.hor" };
                let is_it = |path: &str| key(path, suffix).is_some_and(|name| name.eq_ignore_ascii_case(of));
                let document = project.documents.iter().find(|(path, _)| is_it(path));
                // A scene says itself what is missing in it.
                let needs = document.into_iter().flat_map(|(_, entities)| entities.values());
                let needs = needs.flat_map(|entity| entity.all_needs(&all));
                let needs = needs.map(|(_, behaviour, need)| {
                    (need.to_owned(), behaviour.name.clone(), is_for(behaviour, root, of))
                });
                gameplay::Taking {
                    takes: takes.map(|behaviour| &behaviour.takes[..]).collect(),
                    needs: needs.filter(|(.., along)| *along || root == "prefabs").collect(),
                }
            }));
        }
    }
    findings.extend(effects::of_script(path, project, &authored(db, file).behaviours));
    findings.extend(hidl_compiler::inspector::check(ast, &project.declared.enums));
    findings.extend(gameplay::drawings::check(ast, &shadowed));
    findings.extend(gameplay::check_sounds(ast, &shadowed, &|sound| missing_file(db, workspace, path, sound)));
    findings.extend(gameplay::assembled::check(ast, &shadowed, &project.declared.keep));
    if !in_3d {
        return findings;
    }
    let world = |start| deep.get(&start).unwrap_or(&engine);
    findings.extend(gameplay::check_script(ast, &world, &shadowed, &project.declared));
    findings.extend(world::check_annotations(ast, &|asset| missing_file(db, workspace, path, asset).is_none()));
    findings
}

fn all_behaviours(db: &dyn Db, workspace: Workspace) -> Vec<&Behaviour> {
    let scripts = workspace.files(db).values().filter(|&&script| !queries::is_document(script.path(db)));
    scripts.flat_map(|&script| &authored(db, script).behaviours).filter(|behaviour| !behaviour.is_test).collect()
}

/// Whether the behaviour is written `for scenes.cave`, whatever the capitals.
fn is_for(behaviour: &Behaviour, root: &str, of: &str) -> bool {
    matches!(&behaviour.target[..], [first, name] if first.name == root && name.name.eq_ignore_ascii_case(of))
}

/// The entities of a document with everything they have from their prefabs, by where their names stand.
fn places_of(project: &Project, path: &str, tree: Option<&DocumentTree>) -> BTreeMap<usize, Place> {
    let mut entities = vec![];
    tree.into_iter().for_each(|tree| collect_authored_entities(&tree.entities, &mut entities));
    let place = |entity: &&Entity| {
        let mut resolved = project.effective.get(&Anchor::new(path, entity.name.span))?.as_member();
        let open = std::mem::take(&mut resolved.partial);
        Some((entity.name.span.start, Place { open, ..project.place(&resolved) }))
    };
    entities.iter().filter_map(place).collect()
}

fn surroundings<'a>(
    project: &'a Project,
    entity: &'a dyn Fn(Span) -> Option<&'a Place>,
    missing: &'a dyn Fn(&str) -> Option<String>,
    names: Option<&'a BTreeSet<&'a str>>,
) -> world::Surroundings<'a> {
    world::Surroundings { declared: &project.declared, types: &project.fields, entity, missing, names }
}

/// The parameters in a scene that have no value, neither there nor in the prefab nor of their own. What the behaviours
/// `for` this scene need comes with `change_scene`, and what a prefab needs comes with those who place it.
fn missing_values(
    db: &dyn Db,
    workspace: Workspace,
    path: &str,
    tree: &DocumentTree,
    project: &Project,
    entities: &[&Entity],
) -> Vec<Finding> {
    let Some(("scenes", scene)) = doc_key(path, tree) else { return vec![] };
    let behaviours = all_behaviours(db, workspace);
    if behaviours.iter().all(|behaviour| behaviour.needs.is_empty()) {
        return vec![];
    }
    let mut findings = vec![];
    for raw in entities {
        let Some(entity) = project.effective.get(&Anchor::new(path, raw.name.span)) else { continue };
        let unwritten = entity.children.iter().filter(|(name, _)| raw.children.iter().all(|child| child.name.name != **name));
        let below = unwritten.flat_map(|(_, child)| child.all_needs(&behaviours));
        for (component, behaviour, need) in entity.needs(&behaviours).into_iter().chain(below) {
            if is_for(behaviour, "scenes", &scene) {
                continue;
            }
            let written = raw.components.iter().find(|written| written.name.name == component);
            findings.push(Finding {
                span: written.map_or(raw.name.span, |written| written.name.span),
                code: "T010",
                message: format!("{} requires a value for `{need}`.", behaviour.name),
                suggestion: None,
            });
        }
    }
    findings
}

/// The components of the engine without a field that they are nothing without, such as a map without its file.
fn unfinished(path: &str, project: &Project, entities: &[&Entity]) -> Vec<Finding> {
    let mut findings = vec![];
    for raw in entities {
        let Some(entity) = project.effective.get(&Anchor::new(path, raw.name.span)) else { continue };
        let is_written = |name: &str| raw.children.iter().any(|child| child.name.name == name);
        let below = entity.children.iter().filter(|(name, _)| !is_written(name)).flat_map(|(_, child)| child.unfinished());
        let own = ResolvedEntity { children: BTreeMap::new(), ..entity.clone() };
        for (component, ty, need) in own.unfinished().into_iter().chain(below) {
            let written = raw.components.iter().find(|written| written.name.name == component);
            let span = written.map_or(raw.name.span, |written| written.name.span);
            findings.push(Finding { span, code: "T010", message: format!("{ty} requires a value for `{need}`."), suggestion: None });
        }
    }
    findings
}

/// The figures of a scene that are to find their path while nothing in it has a `NavMesh3D`. A script could still spawn one,
/// so it is a warning.
fn without_nav_mesh(path: &str, tree: &DocumentTree, project: &Project, entities: &[&Entity]) -> Vec<Finding> {
    let is_scene = doc_key(path, tree).is_some_and(|(root, _)| root == "scenes");
    let Some(all) = project.documents.get(path).filter(|_| is_scene) else { return vec![] };
    // A component of the project with this name needs nothing of the engine.
    let is_own = project.types.get("NavMeshAgent3D").is_some_and(|ty| ty.origin.is_some());
    if is_own || all.values().any(|entity| entity.has("NavMesh3D")) {
        return vec![];
    }
    let lost = entities.iter().filter(|raw| {
        let Some(entity) = project.effective.get(&Anchor::new(path, raw.name.span)) else { return false };
        // One that is written here says it itself.
        let is_written = |name: &str| raw.children.iter().any(|child| child.name.name == name);
        entity.has_itself("NavMeshAgent3D")
            || entity.children.iter().any(|(name, child)| !is_written(name) && child.has("NavMeshAgent3D"))
    });
    let finding = |raw: &&Entity| Finding {
        span: raw.name.span,
        code: "W010",
        message: format!("'{}' has a `NavMeshAgent3D`, but the scene has no `NavMesh3D`, so it can't find a path.", raw.name.name),
        suggestion: None,
    };
    lost.map(finding).collect()
}

/// What to say if the project with the file `path` has no `asset`. Nothing if nobody has told which other files there
/// are.
fn missing_file(db: &dyn Db, workspace: Workspace, path: &str, asset: &str) -> Option<String> {
    let asset = hidl_syntax::files::file_of(asset);
    let folder = queries::package_root(db, workspace, path);
    // Whoever publishes the game asks the same function where it lies.
    let place = hidl_syntax::files::places("project.hor", asset).pop();
    let inside = place.as_deref().unwrap_or(asset);
    let whole = if folder.is_empty() { inside.to_owned() } else { format!("{folder}/{inside}") };
    let (files, assets) = (workspace.files(db), workspace.assets(db));
    // A sprite sheet or a painted map ends like a source, but it is told among the assets, as an image is.
    let lower = asset.to_ascii_lowercase();
    let is_data = hidl_syntax::files::is_data(asset);
    // Hex publishes from a copy that has no assets, and an editor may have told of no layout yet.
    let untold = match queries::is_layout(asset) {
        true => !files.keys().any(|file| queries::is_layout(file)),
        false => assets.is_empty() && !*workspace.has_all_assets(db) && (is_data || !lower.ends_with(".hor")),
    };
    if untold || files.contains_key(&whole) || assets.contains(&whole) {
        return None;
    }
    let ending = whole.split_once('.').map_or("", |(_, ending)| ending);
    let alike = files.keys().chain(assets).filter(|file| file.ends_with(ending));
    let alike = alike.filter_map(|file| file.strip_prefix(folder).map(|file| file.trim_start_matches('/')));
    let near = hidl_syntax::layouts::hint(asset, alike);
    Some(format!("File '{asset}' not found in the project{}", if near.is_empty() { ".".into() } else { near }))
}

/// What is wrong between the files of a project.
fn issues(db: &dyn Db, workspace: Workspace) -> impl Iterator<Item = &Issue> {
    project_world(db, workspace).issues.iter().chain(fixed::broken(db, workspace))
}

pub(super) fn diagnostics(db: &dyn Db, file: Source) -> impl Iterator<Item = Diagnostic> + '_ {
    let workspace = *file.workspace(db);
    let path = file.path(db);
    issues(db, workspace)
        .filter(move |issue| issue.at.path == path)
        .map(move |issue| Diagnostic {
            code: issue.code,
            severity: Severity::Error,
            location: issue.at.location(db, workspace),
            message: issue.message.clone(),
            related: issue
                .related
                .iter()
                .map(|origin| origin.location(db, workspace))
                .collect(),
            related_messages: vec![],
            suggestion: None,
            help: None,
            fixes: vec![],
            cost: None,
            hot: false,
        })
}

fn lookup<'a>(
    mut root: &'a Members,
    path: impl IntoIterator<Item = &'a str>,
) -> Option<&'a Member> {
    let mut member = None;
    for key in path {
        let item = root.get(key)?;
        member = Some(item);
        root = &item.children;
    }
    member
}

fn scope<'a>(
    db: &'a dyn Db,
    file: Source,
    project: &'a Project,
    byte: usize,
) -> Option<&'a BindingScope> {
    if queries::is_layout(file.path(db)) {
        return Some(layout_scope(db, file));
    }
    let b = authored(db, file)
        .behaviours
        .iter()
        .find(|item| item.span.start <= byte && byte <= item.span.end)?;
    project.scopes.get(&(file.path(db).into(), b.span.start))
}

fn roots<'a>(
    project: &'a Project,
    scope: Option<&'a BindingScope>,
    root: &str,
) -> Option<&'a Members> {
    let is_3d = scope.is_none_or(|scope| scope.is_3d);
    let engine = if is_3d { &project.engine } else { &project.engine_2d };
    // Those that the host itself gives are there in every function.
    let everywhere = [&project.engine_2d, &project.engine].into_iter().filter(|_| schema::is_host_name(root));
    if let Some(engine) = std::iter::once(engine).chain(everywhere).find_map(|engine| engine.get(root)) {
        return Some(&engine.children);
    }
    match root {
        "me" => scope.map(|scope| &scope.me),
        "nodes" => scope.map(|scope| &scope.nodes),
        "scene" => scope.map(|scope| &scope.scene),
        "world" => scope.map(|_| &project.namespaces),
        _ => project
            .namespaces
            .get(root)
            .map(|namespace| &namespace.children),
    }
}

fn member_chain(ast: &Ast, mut id: NodeId) -> Vec<Segment> {
    let mut out = Vec::new();
    while let Some(node) = ast.nodes.get(id) {
        if let Some(span) = node.name
            && let Some(name) = span.text(ast.source())
        {
            out.push(Segment {
                name: name.into(),
                span,
            });
        }
        if node.kind != N::Member {
            if node.kind != N::Name {
                return Vec::new();
            }
            break;
        }
        id = node.children[0];
    }
    out.reverse();
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Occurrence {
    span: Span,
    label: String,
    member: Member,
    declaration: bool,
}

fn push(out: &mut Vec<Occurrence>, segment: &Segment, member: &Member, declaration: bool) {
    let mut member = member.clone();
    member.children.clear();
    out.push(Occurrence {
        span: segment.span,
        label: segment.name.clone(),
        member,
        declaration,
    });
}

fn path_hits(out: &mut Vec<Occurrence>, mut members: &Members, path: &[Segment]) {
    for segment in path {
        let Some(member) = members.get(&segment.name) else {
            break;
        };
        push(out, segment, member, false);
        members = &member.children;
    }
}

fn world_hits(
    project: &Project,
    path: &str,
    tree: &DocumentTree,
    declared: impl Fn(&str) -> Span,
    result: &mut Vec<Occurrence>,
) {
    let mut entities = vec![];
    collect_authored_entities(&tree.entities, &mut entities);
    for entity in entities {
        let Some(resolved) = project.effective.get(&Anchor::new(path, entity.name.span)) else {
            continue;
        };
        push(result, &entity.name, &resolved.entity, true);
        path_hits(result, &project.namespaces, &entity.base);
        let file = entity.base_file.as_ref();
        let prefab = file.and_then(|file| project.files.get(&Anchor::new(path, file.span)));
        if let (Some(file), Some(prefab)) = (file, prefab) {
            let origin = Anchor::new(prefab, declared(prefab));
            push(result, file, &Member::new("Prefab", WorldKind::Prefab, Some(origin)), false);
        }
        for member in &entity.components {
            if let Some(ty) = project.types.get(&member.ty.name) {
                push(result, &member.ty, ty, false);
            }
            if let Some(component) = resolved.components.get(&member.name.name) {
                push(result, &member.name, component, true);
                for field in &member.fields {
                    // The name of a group stands there once, before its block.
                    let mut hits = vec![];
                    path_hits(&mut hits, &component.children, field);
                    result.extend(hits.into_iter().skip(field.len() - 1));
                }
            }
        }
        for property in &entity.overrides {
            path_hits(result, &resolved.members(), property);
        }
        for removal in &entity.removed {
            let mut base_hits = vec![];
            path_hits(&mut base_hits, &project.namespaces, &entity.base);
            let Some(path) = base_hits
                .last()
                .and_then(|hit| hit.member.origin.as_ref())
                .map(|anchor| &anchor.path)
                .or(prefab)
            else {
                continue;
            };
            if let Some(roots) = project.documents.get(path)
                && let Some(root) = roots
                    .get(&entity.name.name)
                    .or_else(|| (roots.len() == 1).then(|| roots.values().next()).flatten())
                && let Some(member) = root.members().get(&removal.name)
            {
                push(result, removal, member, false);
            }
        }
        for event in entity.events.iter().chain(
            entity
                .components
                .iter()
                .flat_map(|component| &component.events),
        ) {
            push(
                result,
                event,
                &Member::new("event", WorldKind::Event, None),
                true,
            );
        }
    }
}

#[salsa::tracked(returns(ref))]
fn occurrences(db: &dyn Db, file: Source) -> Vec<Occurrence> {
    find_occurrences(db, file, &|byte| {
        queries::types(db, file).starting_at(byte).is_some()
    })
}

/// The tags, layers, actions and components that a file names, and where `project.hor` declares them.
fn project_name_hits(
    db: &dyn Db,
    file: Source,
    project: &Project,
    shadowed: &dyn Fn(usize) -> bool,
    result: &mut Vec<Occurrence>,
) {
    let (path, ast) = (file.path(db), &queries::parse(db, file).ast);
    if ast.nodes.iter().any(|node| node.kind == N::Project) {
        for (name, member) in ["layers", "tags", "actions"].iter().flat_map(|group| &project.namespaces[*group].children) {
            if let Some(origin) = member.origin.as_ref().filter(|origin| origin.path == path) {
                push(result, &Segment { name: name.clone(), span: origin.span }, member, true);
            }
        }
        return;
    }
    let names = match queries::is_document(path) {
        true => {
            let places = places_of(project, path, authored(db, file).tree.as_ref());
            world::names_in_document(ast, &surroundings(project, &|name| places.get(&name.start), &|_| None, None))
        }
        false => hidl_compiler::gameplay::names_in_script(ast),
    };
    for named in names {
        let group = |of: &str| project.namespaces.get(of)?.children.get(&named.name);
        let member = match named.of {
            "tag" => group("tags"),
            "layer" => group("layers"),
            "action" => group("actions"),
            _ => project.types.get(&named.name),
        };
        // A variable of the script by that name is no tag. A component is what `world.all` wants, declared or not.
        let own = named.of != "component" && !queries::is_document(path) && shadowed(named.span.start);
        if let Some(member) = member.filter(|_| !own) {
            push(result, &Segment { name: named.name.clone(), span: named.span }, member, false);
        }
    }
}

/// [`occurrences`] for looking through many files.
#[salsa::tracked(returns(ref))]
fn occurrences_of_many(db: &dyn Db, file: Source) -> Vec<Occurrence> {
    find_occurrences(db, file, &|byte| queries::links(db, file).starts_at(byte))
}

/// `shadowed` says whether the word at a place means something that is declared.
fn find_occurrences(
    db: &dyn Db,
    file: Source,
    shadowed: &dyn Fn(usize) -> bool,
) -> Vec<Occurrence> {
    let workspace = *file.workspace(db);
    let project = project_world(db, workspace);
    let ast = &queries::parse(db, file).ast;
    let local = authored(db, file);
    let mut result = vec![];
    if let Some(tree) = &local.tree {
        let declared = |path: &str| {
            let tree = workspace.files(db).get(path).and_then(|&file| document_tree(db, file).as_ref());
            tree.map_or_else(Span::default, declaration)
        };
        world_hits(project, file.path(db), tree, declared, &mut result);
    }
    if let Some(kind) = PresetKind::of(file.path(db))
        && let Some(component) = project.types.get(kind.component())
    {
        for (field, member) in presets::fields(ast, component) {
            push(&mut result, &field, member, false);
        }
        let base = presets::base_named(kind, ast).and_then(|base| Some((project.namespaces[kind.list()].children.get(&base.name)?, base)));
        if let Some((member, base)) = base {
            push(&mut result, &base, member, false);
        }
    }
    for ty in local.types.values() {
        if let Some(origin) = &ty.origin
            && let Some(label) = origin.span.text(ast.source())
        {
            push(
                &mut result,
                &Segment {
                    name: label.into(),
                    span: origin.span,
                },
                ty,
                true,
            );
        }
    }
    for b in &local.behaviours {
        path_hits(&mut result, &project.namespaces, &b.target);
    }
    project_name_hits(db, file, project, shadowed, &mut result);
    for (id, node) in ast.nodes.iter().enumerate() {
        if !matches!(node.kind, N::Name | N::Member) {
            continue;
        }
        let chain = member_chain(ast, id);
        let Some(root) = chain.first() else {
            continue;
        };
        let binding = scope(db, file, project, node.span.start);
        let Some(mut members) = roots(project, binding, &root.name) else {
            continue;
        };
        if local.tree.is_none() && shadowed(root.span.start) {
            continue;
        }
        if chain.len() == 1 {
            if matches!(root.name.as_str(), "me" | "nodes" | "scene" | "world")
                || schema::is_host_name(&root.name) {
                push(&mut result, root, &Member::namespace(), false);
            }
        } else {
            // Each member node contributes one token, leaving the chain's ancestors to their own nodes.
            for next in &chain[1..] {
                let Some(member) = members.get(&next.name) else {
                    break;
                };
                if Some(next.span) == node.name {
                    push(&mut result, next, member, false);
                }
                members = &member.children;
            }
        }
    }
    result.sort_by_key(|hit| (hit.span.start, !hit.declaration, hit.span.end));
    result.dedup_by_key(|hit| hit.span);
    result
}

pub(super) struct Options {
    pub context: Context,
    pub start: usize,
    pub members: Members,
    pub insert_colon: bool,
}

fn previous_path(ast: &Ast, start: usize) -> Option<Vec<&str>> {
    let before = ast.tokens.partition_point(|tok| tok.span.start < start);
    let mut tokens = ast.tokens[..before].iter().rev();
    if !matches!(tokens.next()?.span.text(ast.source())?, "." | "?.") {
        return None;
    }
    let mut names = Vec::new();
    loop {
        let token = tokens.next()?;
        if token.kind != TokenKind::Word {
            return None;
        }
        names.push(token.span.text(ast.source())?);
        if !tokens
            .next()
            .is_some_and(|next| matches!(next.span.text(ast.source()), Some("." | "?.")))
        {
            break;
        }
    }
    names.reverse();
    Some(names)
}

fn everything_in(db: &dyn Db, workspace: Workspace, file: Source) -> Vec<Finding> {
    let path = file.path(db);
    let mut result = vec![];
    // Nobody but this reads them, so what the parser says of them is told here.
    let is_read = queries::is_document(path) || queries::is_layout(path);
    if is_read || hidl_syntax::files::is_data(path) {
        let finding = |e: &hidl_syntax::Diagnostic| Finding {
            span: e.span,
            code: e.code,
            message: e.message.clone(),
            suggestion: None,
        };
        result.extend(queries::parse(db, file).errors.iter().map(finding));
    }
    result.extend(findings(db, file).iter().cloned());
    result.extend(issues(db, workspace).filter(|issue| issue.at.path == path).map(|issue| Finding {
        span: issue.at.span,
        code: issue.code,
        message: issue.message.clone(),
        suggestion: None,
    }));
    result.sort_by_key(|finding| finding.span.start);
    // What stops the parser is found by whoever parses the document again.
    result.dedup_by(|a, b| (a.span, a.code, &a.message) == (b.span, b.code, &b.message));
    result
}

impl Analysis {
    /// What is wrong in a file while the line `written` is being written. In a scene a comma that is missing there is
    /// still to come, and an error about it would come and go.
    pub(crate) fn diagnostics_while_writing(&self, path: &str, written: Option<usize>) -> Result<Vec<Diagnostic>> {
        let mut result = self.all_diagnostics(path)?;
        if let Some(line) = written.filter(|_| queries::is_document(path)) {
            result.retain(|d| d.code != "P002" || d.location.range.start.line != line);
        }
        Ok(result)
    }

    /// Whether this is a 3D project, by the documents it has.
    pub fn is_3d(&self) -> bool {
        is_3d(&self.db, self.workspace)
    }

    /// Everything wrong about the engine's world in one file: what the editor shows, apart from what every project
    /// is checked for.
    pub fn findings_3d(&self, path: &str) -> Result<Vec<Finding>> {
        Ok(everything_in(&self.db, self.workspace, self.source(path)?))
    }

    /// [`Self::findings_3d`] of many files, on all cores.
    pub fn findings_3d_of(&self, files: &[&str]) -> Result<Vec<Vec<Finding>>> {
        /// For how many files a thread is worth it.
        const SHARE: usize = 8;
        let files = files.iter().map(|path| self.source(path));
        let files = files.collect::<Result<Vec<_>>>()?;
        let workspace = self.workspace;
        let next = AtomicUsize::new(0);
        let work = |db: queries::Database| {
            let mut found = vec![];
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(&file) = files.get(at) else { return found };
                found.push((at, everything_in(&db, workspace, file)));
            }
        };
        // These are threads of their own and not the ones the compiler shares out its work to. One of those would take
        // up another file while it waits for a part of the first, and salsa sees a question that needs its own answer.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(files.len() / SHARE);
        let mut found = std::thread::scope(|scope| {
            let others: Vec<_> = (1..threads).map(|_| (self.db.clone(), &work)).collect();
            let others: Vec<_> = others.into_iter().map(|(db, work)| scope.spawn(move || work(db))).collect();
            let mut found = work(self.db.clone());
            for other in others {
                found.extend(other.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
            }
            found
        });
        found.sort_by_key(|(at, _)| *at);
        Ok(found.into_iter().map(|(_, found)| found).collect())
    }

    pub fn document_tree(&self, path: &str) -> Result<Option<&DocumentTree>> {
        Ok(document_tree(&self.db, self.source(path)?).as_ref())
    }

    /// Effective prefab or scene, indexed by root entity name.
    pub fn prefab_schema(&self, path: &str) -> Result<Option<&BTreeMap<String, ResolvedEntity>>> {
        self.source(path)?;
        Ok(project_world(&self.db, self.workspace).documents.get(path))
    }

    pub fn attachments(&self, path: &str, behaviour: &str) -> Result<Vec<Location>> {
        let file = self.source(path)?;
        let project = project_world(&self.db, self.workspace);
        Ok(authored(&self.db, file)
            .behaviours
            .iter()
            .find(|b| b.name == behaviour)
            .and_then(|b| project.sites.get(&(path.into(), b.span.start)))
            .into_iter()
            .flatten()
            .map(|anchor| anchor.location(&self.db, self.workspace))
            .collect())
    }

    pub fn binding_scope(&self, path: &str, behaviour: &str) -> Result<Option<&BindingScope>> {
        let file = self.source(path)?;
        let project = project_world(&self.db, self.workspace);
        Ok(authored(&self.db, file)
            .behaviours
            .iter()
            .find(|b| b.name == behaviour)
            .and_then(|b| project.scopes.get(&(path.into(), b.span.start))))
    }

    pub fn set_asset_file(&mut self, path: &str, present: bool) -> Result<()> {
        if !valid(path) {
            return Err(Error::InvalidPath);
        }
        let mut assets = self.workspace.assets(&self.db).clone();
        let changed = if present {
            assets.insert(path.into())
        } else {
            assets.remove(path)
        };
        if changed {
            self.bump()?;
            self.workspace.set_assets(&mut self.db).to(assets);
        }
        Ok(())
    }

    /// Whether all files that are there have been told, so that one is missing also where there are none at all.
    pub fn set_has_all_assets(&mut self, has_all: bool) -> Result<()> {
        if *self.workspace.has_all_assets(&self.db) != has_all {
            self.bump()?;
            self.workspace.set_has_all_assets(&mut self.db).to(has_all);
        }
        Ok(())
    }

    /// [`Self::set_asset_file`] for many that are there.
    pub fn add_asset_files(&mut self, new: Vec<String>) -> Result<()> {
        let mut assets = self.workspace.assets(&self.db).clone();
        let before = assets.len();
        assets.extend(new.into_iter().filter(|path| valid(path)));
        if assets.len() != before {
            self.bump()?;
            self.workspace.set_assets(&mut self.db).to(assets);
        }
        Ok(())
    }

    fn world_occurrence(&self, path: &str, byte: usize) -> Option<&Occurrence> {
        let file = self.source(path).ok()?;
        let hits = occurrences(&self.db, file);
        let at = hits.partition_point(|hit| hit.span.start <= byte);
        hits.get(at.checked_sub(1)?)
            .filter(|hit| byte <= hit.span.end)
    }

    /// What a name of the world, such as `me` or `prefabs`, has below it at `byte`.
    pub(super) fn world_namespace(&self, path: &str, byte: usize, name: &str) -> Option<Member> {
        let project = project_world(&self.db, self.workspace);
        let mut namespace = Member::namespace();
        let scope = scope(&self.db, self.source(path).ok()?, project, byte);
        namespace.children = roots(project, scope, name)?.clone();
        namespace.children.retain(|_, member| member.refused.is_none());
        if name == "input" && !scope.is_some_and(|scope| scope.is_test) {
            namespace.children.retain(|name, _| !schema::ONLY_IN_TESTS.contains(&name.as_str()));
        }
        Some(namespace)
    }

    /// The components of all entities of the project's documents, for an entity that can be any of them.
    pub(super) fn world_parts(&self) -> Members {
        let project = project_world(&self.db, self.workspace);
        let mut parts = Members::new();
        for (name, part) in project
            .effective
            .values()
            .flat_map(|entity| &entity.components)
        {
            let known = parts.entry(name.clone()).or_insert_with(|| part.clone());
            known.partial = true;
            if known.origin != part.origin {
                known.origin = None;
            }
        }
        parts
    }

    /// The world member named at `byte`, whether or not it has an authored definition.
    fn world_member(&self, path: &str, byte: usize) -> Option<(Span, String, Member)> {
        let hit = self.world_occurrence(path, byte)?;
        Some((hit.span, hit.label.clone(), hit.member.clone()))
    }

    /// The authored location of the world member at `byte`.
    pub(super) fn world_definition(&self, path: &str, byte: usize) -> Option<Location> {
        let (_, _, member) = self.world_member(path, byte)?;
        member.location(&self.db, self.workspace)
    }

    pub(super) fn world_hover(&self, path: &str, byte: usize) -> Option<Hover> {
        let (span, name, member) = self.world_member(path, byte)?;
        if matches!(member.kind, WorldKind::Namespace) && member.origin.is_none() {
            return None;
        }
        // A built-in member has no authored declaration, so the hover points at its use.
        let definition = member
            .location(&self.db, self.workspace)
            .unwrap_or_else(|| {
                queries::location(&self.db, self.source(path).expect("indexed file"), span)
            });
        Some(Hover {
            declaration: match member.engine {
                // Written the way the list of suggestions and the scripts themselves write a function.
                Some(engine) if engine.kind == MemberKind::Method => completion::declaration_of(
                    &name,
                    Some(&engine.signature()),
                    CompletionKind::Function,
                    true,
                ),
                _ => format!("{name}: {}", member.ty),
            },
            // A document can set what a script can only read.
            documentation: match member.engine.filter(|_| queries::is_document(path) || hidl_compiler::presets::is_preset(path)) {
                Some(engine) => documents::field_documentation(engine),
                None => self.world_documentation(&member),
            },
            name,
            definition,
        })
    }

    /// What there is to say about a member of the world: the engine's words, the comment of what it is, or the
    /// file it comes from.
    pub(super) fn world_documentation(&self, member: &Member) -> Option<String> {
        let own = member.documentation();
        if own.is_some() {
            return own;
        }
        let project = project_world(&self.db, self.workspace);
        let ty = project.types.get(&member.ty);
        match member.kind {
            WorldKind::Component => ty.and_then(Member::documentation).or_else(|| {
                let place = ty?.location(&self.db, self.workspace)?;
                let file = self.source(&place.path).ok()?;
                let ast = &queries::parse(&self.db, file).ast;
                let at = self.offset(&place.path, place.range.start).ok()?;
                let name = ast
                    .nodes
                    .iter()
                    .filter_map(|node| node.name)
                    .find(|name| name.start == at)?;
                semantic::declared(&self.db, file, name).0
            }),
            WorldKind::Prefab | WorldKind::Asset | WorldKind::Entity => {
                let place = member.location(&self.db, self.workspace)?;
                let what = match member.kind {
                    WorldKind::Prefab => "The prefab of",
                    WorldKind::Entity => "An entity of",
                    _ => "The file",
                };
                Some(format!("{what} `{}`.", place.path))
            }
            WorldKind::Method | WorldKind::Field | WorldKind::Event => {
                let origin = member.origin.as_ref()?;
                let file = *self.workspace.files(&self.db).get(&origin.path)?;
                semantic::documented(&self.db, file, origin.span)
            }
            _ => None,
        }
    }

    pub(super) fn world_completions(
        &self,
        path: &str,
        byte: usize,
        start: usize,
    ) -> Option<Options> {
        let mut options = self.world_options(path, byte, start)?;
        // Such as `My Thing`, which a document writes in quotes and a script can't.
        let document = queries::is_document(path);
        let members = std::mem::take(&mut options.members).into_iter();
        options.members = members
            .filter_map(|(name, member)| match identifier(&name) {
                true => Some((name, member)),
                false => document.then(|| (quoted(&name), member)),
            })
            .collect();
        Some(options)
    }

    fn world_options(&self, path: &str, byte: usize, start: usize) -> Option<Options> {
        let db = &self.db;
        let file = self.source(path).ok()?;
        let project = project_world(db, self.workspace);
        let ast = &queries::parse(db, file).ast;
        let binding = scope(db, file, project, byte);
        let tree = document_tree(db, file);
        let mut entities = Vec::new();
        if let Some(tree) = tree {
            collect_authored_entities(&tree.entities, &mut entities);
        }
        let entity = entities
            .iter()
            .rev()
            .copied()
            .find(|entity| entity.body.start < byte && byte <= entity.body.end);
        let effective =
            entity.and_then(|entity| project.effective.get(&Anchor::new(path, entity.name.span)));
        if let Some(mut chain) = previous_path(ast, start) {
            let root = chain.remove(0);
            let root_start = ast.source()[..start].rfind(root).unwrap_or(start);
            if tree.is_none() && queries::types(db, file).starting_at(root_start).is_some() {
                return None;
            }
            let owned;
            let members = if let Some(members) = roots(project, binding, root) {
                members
            } else {
                owned = effective?.members();
                &owned.get(root)?.children
            };
            let members = if chain.is_empty() {
                members
            } else {
                &lookup(members, chain)?.children
            };
            let mut members = members.clone();
            members.retain(|_, member| member.refused.is_none());
            if tree.is_some() {
                // A document can't call functions, or set what the engine works out.
                members.retain(|_, member| {
                    !matches!(member.kind, WorldKind::Method | WorldKind::Event)
                        && member
                            .engine
                            .is_none_or(|engine| !engine.default.is_empty())
                });
            }
            return Some(Options {
                context: Context::Member,
                start,
                members,
                insert_colon: effective.is_some() && !matches!(root, "prefabs" | "scenes"),
            });
        }
        None
    }

    pub(super) fn world_reference_locations(
        &self,
        path: &str,
        byte: usize,
    ) -> Option<Vec<Location>> {
        let hit = self.world_occurrence(path, byte)?;
        let identity = hit.member.origin.as_ref()?;
        let mut result: Vec<_> = self
            .workspace
            .files(&self.db)
            .values()
            .flat_map(|&file| {
                occurrences_of_many(&self.db, file)
                    .iter()
                    .filter(|candidate| candidate.member.origin.as_ref() == Some(identity))
                    .map(move |candidate| queries::location(&self.db, file, candidate.span))
            })
            .collect();
        let origin = identity.location(&self.db, self.workspace);
        if !result.contains(&origin) {
            result.push(origin);
        }
        result.sort_by(|a, b| (&a.path, a.range.start).cmp(&(&b.path, b.range.start)));
        result.dedup();
        Some(result)
    }

    /// The declaration in a script of the field, function or event a document or a chain such as
    /// `me.stats.coins` names at `byte`.
    pub(super) fn world_field(&self, path: &str, byte: usize) -> Option<(Source, usize)> {
        let hit = self.world_occurrence(path, byte)?;
        let origin = hit.member.origin.as_ref()?;
        let named = matches!(
            hit.member.kind,
            WorldKind::Field | WorldKind::Method | WorldKind::Event
        );
        let written = origin.span.start < origin.span.end && !queries::is_document(&origin.path);
        (named && written && !hit.member.is_project_name()).then_some(())?;
        Some((self.source(&origin.path).ok()?, origin.span.start))
    }

    /// Where documents and chains of the engine's names mean the declaration at a place of a script.
    pub(super) fn world_references_of(&self, path: &str, span: Span) -> Vec<Location> {
        let declared = Anchor::new(path, span);
        let files = self.workspace.files(&self.db).values();
        files
            .flat_map(|&file| {
                occurrences_of_many(&self.db, file)
                    .iter()
                    .filter(|hit| hit.member.origin.as_ref() == Some(&declared))
                    .map(move |hit| queries::location(&self.db, file, hit.span))
            })
            .collect()
    }

    pub(super) fn world_rename(&self, path: &str, byte: usize) -> Option<(Range, String)> {
        let hit = self.world_occurrence(path, byte)?;
        let origin = hit.member.origin.as_ref()?;
        if !matches!(hit.member.kind, WorldKind::Entity | WorldKind::Component) && !hit.member.is_project_name()
            || origin.span.start == origin.span.end
        {
            return None;
        }
        let range = queries::location(&self.db, self.source(path).ok()?, hit.span).range;
        Some((range, hit.label.clone()))
    }

    pub(super) fn world_rename_conflict(&self, path: &str, byte: usize, new_name: &str) -> bool {
        let Some(hit) = self.world_occurrence(path, byte) else {
            return false;
        };
        let Some(origin) = &hit.member.origin else {
            return false;
        };
        let project = project_world(&self.db, self.workspace);
        if hit.member.is_project_name() {
            return project.namespaces.get(&hit.member.ty).is_some_and(|group| group.children.contains_key(new_name));
        }
        let incompatible = |other: Option<&Member>| {
            other.is_some_and(|other| other.origin.as_ref() != Some(origin))
        };
        for entry in project.effective.values() {
            let siblings = entry.members();
            if siblings
                .values()
                .any(|member| member.origin.as_ref() == Some(origin))
                && incompatible(siblings.get(new_name))
            {
                return true;
            }
        }
        project.documents.values().any(|roots| {
            roots
                .values()
                .any(|root| root.entity.origin.as_ref() == Some(origin))
                && incompatible(roots.get(new_name).map(|root| &root.entity))
        })
    }

    pub(super) fn world_semantic(
        &self,
        path: &str,
    ) -> Result<BTreeMap<usize, (&'static str, u32)>> {
        let file = self.source(path)?;
        Ok(occurrences(&self.db, file)
            .iter()
            .filter_map(|hit| {
                let (kind, modifier) = match hit.member.kind {
                    WorldKind::Entity => ("entity", 0),
                    WorldKind::Component => ("component", 0),
                    WorldKind::Prefab => ("prefab", 0),
                    WorldKind::Asset => ("asset", 0),
                    WorldKind::Event => ("event", 0),
                    WorldKind::Namespace
                        if matches!(hit.label.as_str(), "me" | "nodes" | "scene" | "world")
                            || schema::is_host_name(&hit.label) =>
                    {
                        ("variable", 1 << 6)
                    }
                    WorldKind::Method => ("method", 0),
                    WorldKind::Field => ("property", 0),
                    _ => return None,
                };
                Some((
                    hit.span.start,
                    (kind, modifier | u32::from(hit.declaration)),
                ))
            })
            .collect())
    }

    pub(super) fn world_quick_fixes(&self, path: &str, range: Range) -> Vec<CodeAction> {
        project_world(&self.db, self.workspace)
            .issues
            .iter()
            .filter_map(|issue| {
                let (target, text) = issue.fix.as_ref()?;
                let location = issue.at.location(&self.db, self.workspace);
                if location.path != path
                    || location.range.end < range.start
                    || range.end < location.range.start
                {
                    return None;
                }
                let target = target.location(&self.db, self.workspace);
                Some(CodeAction {
                    title: "Attach behaviour to the target entity".into(),
                    kind: "quickfix",
                    edit: WorkspaceEdit {
                        changes: BTreeMap::from([(
                            target.path,
                            vec![TextEdit {
                                range: target.range,
                                new_text: text.clone(),
                            }],
                        )]),
                    },
                    is_preferred: true,
                })
            })
            .collect()
    }
}
