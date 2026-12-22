//! Gameplay declaration metadata for hosts and authoring tools.
use crate::{Diagnostic, File, Resolution, Site, mir::FnId};
use hidl_syntax::{NodeId, NodeKind as N};
use std::collections::BTreeMap;

pub const WORLD_BINDINGS: &[&str] = &[
    "me", "nodes", "scene", "world", "assets", "prefabs", "layers", "tags", "actions", "input",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Lifecycle {
    Ready,
    Tick,
    FixedTick,
    Enable,
    Disable,
    Destroy,
    Reload,
}

impl Lifecycle {
    pub const COUNT: usize = 7;

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "ready" => Self::Ready,
            "tick" => Self::Tick,
            "fixed_tick" => Self::FixedTick,
            "enable" => Self::Enable,
            "disable" => Self::Disable,
            "destroy" => Self::Destroy,
            "reload" => Self::Reload,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    pub name: String,
    pub arguments: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthoredField {
    pub name: String,
    pub ty: Option<String>,
    /// Source expression, evaluated by the ordinary shape or class constructor.
    pub default: Option<String>,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub site: Site,
    pub fields: Vec<AuthoredField>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Behaviour {
    pub name: String,
    pub site: Site,
    pub parameters: Vec<AuthoredField>,
    pub target: Option<String>,
    pub expects: Vec<AuthoredField>,
    pub constructor: FnId,
    pub hooks: [Option<FnId>; Lifecycle::COUNT],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gameplay {
    pub components: Vec<Component>,
    pub behaviours: Vec<Behaviour>,
}

/// Host-provided closed maps of ambient fields and prefab sibling components.
/// A root or target absent from the schema remains dynamically resolved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldSchema {
    /// For each root (e.g. `nodes`), the available first-level property names and types.
    pub bindings: BTreeMap<String, BTreeMap<String, String>>,
    /// For each target path, the available sibling instance names and nominal types.
    pub targets: BTreeMap<String, BTreeMap<String, String>>,
}

fn name<'a>(file: &File<'a>, id: NodeId) -> Option<&'a str> {
    file.ast.nodes[id].name?.text(file.source)
}

fn field(file: &File<'_>, id: NodeId) -> Option<AuthoredField> {
    let ast = &file.ast;
    let mut out = AuthoredField {
        name: name(file, id)?.into(),
        ty: None,
        default: None,
        annotations: vec![],
    };
    for &id in &ast.nodes[id].children {
        let node = &ast.nodes[id];
        match node.kind {
            N::Annotation => out.annotations.push(Annotation {
                name: name(file, id)?.into(),
                arguments: node
                    .children
                    .iter()
                    .filter_map(|&arg| ast.nodes[arg].span.text(file.source).map(str::to_owned))
                    .collect(),
            }),
            N::Type => out.ty = node.span.text(file.source).map(str::to_owned),
            _ => out.default = node.span.text(file.source).map(str::to_owned),
        }
    }
    Some(out)
}

pub(crate) fn collect(res: &Resolution<'_>) -> Gameplay {
    let mut out = Gameplay::default();
    let owners: BTreeMap<_, _> = res
        .frames
        .iter()
        .enumerate()
        .map(|(index, f)| ((f.file, f.owner), FnId(index as u32)))
        .collect();
    for (index, file) in res.files.iter().enumerate() {
        let ast = &file.ast;
        for (id, node) in ast.nodes.iter().enumerate() {
            let Some(word) = node.operator.and_then(|op| op.text(file.source)) else {
                continue;
            };
            let site = Site {
                file: index,
                span: node.span,
            };
            match (node.kind, word) {
                (N::Shape, "component") => {
                    if let Some(name) = name(file, id) {
                        out.components.push(Component {
                            name: name.into(),
                            site,
                            fields: node
                                .children
                                .iter()
                                .copied()
                                .filter(|&id| ast.nodes[id].kind == N::Field)
                                .filter_map(|id| field(file, id))
                                .collect(),
                        });
                    }
                }
                (N::Class, "behaviour") => {
                    let (Some(name), Some(&constructor)) =
                        (name(file, id), owners.get(&(index, id)))
                    else {
                        continue;
                    };
                    let mut behaviour = Behaviour {
                        name: name.into(),
                        site,
                        parameters: vec![],
                        target: None,
                        expects: vec![],
                        constructor,
                        hooks: [None; Lifecycle::COUNT],
                    };
                    for &id in &node.children {
                        let child = &ast.nodes[id];
                        match child.kind {
                            N::Parameter => behaviour.parameters.extend(field(file, id)),
                            N::Reference => {
                                behaviour.target = child.children.first().map(|&path| {
                                    crate::shapes::spelling(file, ast.nodes[path].span)
                                });
                            }
                            N::Contract => {
                                behaviour.expects.extend(
                                    child.children.iter().filter_map(|&id| field(file, id)),
                                );
                            }
                            N::Function
                                if child.operator.and_then(|s| s.text(file.source))
                                    == Some("on") =>
                            {
                                if let Some(hook) = child
                                    .name
                                    .and_then(|s| s.text(file.source))
                                    .and_then(Lifecycle::from_name)
                                {
                                    behaviour.hooks[hook as usize] =
                                        owners.get(&(index, id)).copied();
                                }
                            }
                            _ => {}
                        }
                    }
                    out.behaviours.push(behaviour);
                }
                _ => {}
            }
        }
    }
    out
}

impl WorldSchema {
    pub(crate) fn validate(&self, res: &Resolution<'_>, gameplay: &Gameplay) -> Vec<Diagnostic> {
        let mut errors = Vec::new();
        for behaviour in &gameplay.behaviours {
            let file = &res.files[behaviour.site.file];
            let resolved: std::collections::BTreeSet<_> = res
                .references
                .iter()
                .filter(|r| r.site.file == behaviour.site.file)
                .map(|r| r.node)
                .collect();
            for node in &file.ast.nodes {
                if node.kind != N::Member
                    || node.span.start < behaviour.site.span.start
                    || node.span.end > behaviour.site.span.end
                {
                    continue;
                }
                let root = node.children[0];
                let receiver = &file.ast.nodes[root];
                if receiver.kind != N::Name || resolved.contains(&root) {
                    continue;
                }
                let Some(binding) = receiver
                    .span
                    .text(file.source)
                    .and_then(|n| self.bindings.get(n))
                else {
                    continue;
                };
                if let Some(span) = node.name
                    && let Some(member) = span.text(file.source)
                    && !binding.contains_key(member)
                {
                    errors.push(
                        Site {
                            file: behaviour.site.file,
                            span,
                        }
                        .error("T019", format!("Unknown world member '{member}'")),
                    );
                }
            }
            if let Some(target) = behaviour
                .target
                .as_ref()
                .and_then(|name| self.targets.get(name))
            {
                for field in &behaviour.expects {
                    if target.get(&field.name) != field.ty.as_ref() || field.ty.is_none() {
                        errors.push(behaviour.site.error(
                            "T019",
                            format!(
                                "Prefab target does not satisfy expected sibling '{}'",
                                field.name
                            ),
                        ));
                    }
                }
            }
        }
        errors
    }
}
