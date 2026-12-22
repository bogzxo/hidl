//! OOP, interface, union, generic, extension, event, and partial code-behind
//! metadata and validation (WP-6.5).
//!
//! Operates directly on resolved ASTs without running user code.

use crate::packages::Visibility;
use crate::{Diagnostic, File, Resolution, Site, Slot};
use hidl_syntax::{NodeId, NodeKind as N, Span};
use std::collections::{BTreeMap, BTreeSet};

/// Class inheritance/virtuality modifier (classes are sealed by default).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ClassModifier {
    #[default]
    Sealed,
    Open,
    Abstract,
}

/// Generic type parameter with optional interface constraints (`T: IScored`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeParamInfo {
    pub name: String,
    pub constraints: Vec<String>,
    pub site: Site,
}

/// Member metadata for classes, interfaces, shapes, and extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberInfo {
    pub name: String,
    pub kind: MemberKind,
    pub visibility: Visibility,
    pub ty: Option<String>,
    pub is_override: bool,
    pub has_default_body: bool,
    pub site: Site,
    pub node: NodeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    Field,
    Computed,
    Method,
    Event,
    Variant,
}

/// Fixed-layout and dispatch table metadata for a `class` declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassInfo {
    pub name: String,
    pub modifier: ClassModifier,
    pub base: Option<String>,
    pub interfaces: Vec<String>,
    pub type_params: Vec<TypeParamInfo>,
    pub primary_params: Vec<(String, Option<String>)>,
    pub members: Vec<MemberInfo>,
    /// Fixed slot indices for fields (0-based, inherited fields precede own fields).
    pub field_layout: Vec<(String, u32)>,
    /// Vtable slot indices for open/abstract/override methods.
    pub vtable: Vec<(String, u32)>,
    /// Interface dispatch slots keyed by interface name -> method names.
    pub interface_tables: BTreeMap<String, Vec<String>>,
    pub site: Site,
    pub slot: Option<Slot>,
}

/// Metadata for an `interface` contract, including default method bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceInfo {
    pub name: String,
    pub type_params: Vec<TypeParamInfo>,
    pub methods: Vec<MemberInfo>,
    pub site: Site,
}

/// Variant of a tagged `union` declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnionVariant {
    pub name: String,
    pub tag: u32,
    pub fields: Vec<(String, Option<String>)>,
    pub site: Site,
}

/// Tagged union layout metadata (tag + largest payload field count).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnionInfo {
    pub name: String,
    pub type_params: Vec<TypeParamInfo>,
    pub variants: Vec<UnionVariant>,
    pub payload_slots: u32,
    pub site: Site,
}

/// Extension method block (`extend Target { ... }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionInfo {
    pub target: String,
    pub methods: Vec<MemberInfo>,
    pub site: Site,
}

/// Partial panel / code-behind declaration merged with layout `expects`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialPanelInfo {
    pub name: String,
    pub expects: Vec<(String, Option<String>)>,
    pub methods: Vec<MemberInfo>,
    pub parts: Vec<Site>,
}

/// Aggregated OOP / type-system metadata emitted alongside a `Program`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeMetadata {
    pub classes: BTreeMap<String, ClassInfo>,
    pub interfaces: BTreeMap<String, InterfaceInfo>,
    pub unions: BTreeMap<String, UnionInfo>,
    pub extensions: Vec<ExtensionInfo>,
    pub panels: BTreeMap<String, PartialPanelInfo>,
    pub errors: Vec<Diagnostic>,
}

impl TypeMetadata {
    /// Check that a `switch` over `union_name` covers every declared variant or has a wildcard arm.
    pub fn check_exhaustive_switch(
        &self,
        union_name: &str,
        covered: &[&str],
        has_wildcard: bool,
        site: Site,
    ) -> Option<Diagnostic> {
        if has_wildcard {
            return None;
        }
        let info = self.unions.get(union_name)?;
        let seen: BTreeSet<&str> = covered.iter().copied().collect();
        let missing: Vec<&str> = info
            .variants
            .iter()
            .map(|v| v.name.as_str())
            .filter(|name| !seen.contains(name))
            .collect();
        if missing.is_empty() {
            None
        } else {
            Some(site.error(
                "T012",
                format!(
                    "Non-exhaustive switch on union '{union_name}'; missing variants: {}",
                    missing.join(", ")
                ),
            ))
        }
    }

    /// Resolve a method on `target_type` including declared extension methods.
    pub fn find_extension_method(&self, target_type: &str, method: &str) -> Option<&MemberInfo> {
        self.extensions
            .iter()
            .filter(|ext| ext.target == target_type)
            .flat_map(|ext| ext.methods.iter())
            .find(|m| m.name == method)
    }
}

fn header_tokens<'a>(f: &File<'a>, id: NodeId) -> Vec<&'a str> {
    let n = &f.ast.nodes[id];
    let start = n
        .children
        .iter()
        .map(|&c| &f.ast.nodes[c])
        .take_while(|c| c.kind == N::Annotation)
        .last()
        .map_or(n.span.start, |a| a.span.end);
    f.ast
        .tokens_in(Span {
            start,
            end: n.span.end,
        })
        .iter()
        .filter(|t| !t.kind.is_trivia())
        .filter_map(|t| t.span.text(f.source))
        .take_while(|&s| s != "{")
        .collect()
}

fn parse_access_label(f: &File<'_>, id: NodeId) -> Visibility {
    match header_tokens(f, id).first().copied() {
        Some("public") => Visibility::Public,
        Some("internal") => Visibility::Internal,
        _ => Visibility::Private,
    }
}

fn parse_type_params(f: &File<'_>, file: usize, id: NodeId) -> Vec<TypeParamInfo> {
    let nodes = &f.ast.nodes;
    nodes[id]
        .children
        .iter()
        .filter(|&&c| nodes[c].kind == N::TypeParameter)
        .filter_map(|&c| {
            let n = &nodes[c];
            let name = n.name.and_then(|s| s.text(f.source))?.to_owned();
            let constraints = n
                .children
                .iter()
                .filter(|&&tc| nodes[tc].kind == N::Type || nodes[tc].kind == N::Path)
                .filter_map(|&tc| nodes[tc].span.text(f.source).map(str::to_owned))
                .collect();
            Some(TypeParamInfo {
                name,
                constraints,
                site: Site { file, span: n.span },
            })
        })
        .collect()
}

fn parse_params(f: &File<'_>, id: NodeId) -> Vec<(String, Option<String>)> {
    let nodes = &f.ast.nodes;
    nodes[id]
        .children
        .iter()
        .filter(|&&c| nodes[c].kind == N::Parameter)
        .filter_map(|&c| {
            let n = &nodes[c];
            let name = n.name.and_then(|s| s.text(f.source))?.to_owned();
            let ty = n
                .children
                .iter()
                .find(|&&tc| nodes[tc].kind == N::Type)
                .and_then(|&tc| nodes[tc].span.text(f.source).map(str::to_owned));
            Some((name, ty))
        })
        .collect()
}

fn parse_member_ty(f: &File<'_>, id: NodeId) -> Option<String> {
    let nodes = &f.ast.nodes;
    nodes[id]
        .children
        .iter()
        .find(|&&c| nodes[c].kind == N::Type)
        .and_then(|&tc| nodes[tc].span.text(f.source).map(str::to_owned))
}

fn collect_members(
    f: &File<'_>,
    file: usize,
    id: NodeId,
    default_vis: Visibility,
) -> Vec<MemberInfo> {
    let nodes = &f.ast.nodes;
    let mut vis = default_vis;
    let mut out = Vec::new();
    for &c in &nodes[id].children {
        let m = &nodes[c];
        if m.kind == N::Access {
            vis = parse_access_label(f, c);
            continue;
        }
        let kind = match m.kind {
            N::Field | N::Let | N::Var | N::Const => MemberKind::Field,
            N::Computed => MemberKind::Computed,
            N::Function => MemberKind::Method,
            N::Event => MemberKind::Event,
            N::Variant => MemberKind::Variant,
            _ => continue,
        };
        let Some(name) = m.name.and_then(|s| s.text(f.source)) else {
            continue;
        };
        let tokens = header_tokens(f, c);
        let is_override = tokens.contains(&"override");
        let has_default_body = m
            .children
            .iter()
            .any(|&ch| matches!(nodes[ch].kind, N::Block | N::Tail));
        out.push(MemberInfo {
            name: name.to_owned(),
            kind,
            visibility: vis,
            ty: parse_member_ty(f, c),
            is_override,
            has_default_body,
            site: Site { file, span: m.span },
            node: c,
        });
    }
    out
}

fn parse_base_and_interfaces(f: &File<'_>, id: NodeId) -> (Option<String>, Vec<String>) {
    let tokens = header_tokens(f, id);
    let Some(colon) = tokens.iter().position(|&t| t == ":") else {
        return (None, Vec::new());
    };
    let mut items = Vec::new();
    let mut current = String::new();
    for &tok in &tokens[colon + 1..] {
        if tok == "," {
            if !current.is_empty() {
                items.push(std::mem::take(&mut current));
            }
        } else if tok == "where" {
            break;
        } else {
            current.push_str(tok);
        }
    }
    if !current.is_empty() {
        items.push(current);
    }
    let mut iter = items.into_iter();
    let first = iter.next();
    let rest: Vec<String> = iter.collect();
    match first {
        // Convention: leading 'I' followed by uppercase denotes an interface name.
        Some(f_name)
            if f_name.starts_with('I')
                && f_name.chars().nth(1).is_some_and(char::is_uppercase) =>
        {
            let mut ifaces = Vec::with_capacity(rest.len() + 1);
            ifaces.push(f_name);
            ifaces.extend(rest);
            (None, ifaces)
        }
        Some(base) => (Some(base), rest),
        None => (None, Vec::new()),
    }
}

/// Analyze classes, interfaces, unions, extensions, events, and partial panels
/// across all files in `res`.
pub fn analyze(res: &Resolution<'_>) -> TypeMetadata {
    let mut meta = TypeMetadata::default();
    let mut slot_by_node = BTreeMap::<(usize, NodeId), Slot>::new();
    for (frame, fdata) in res.frames.iter().enumerate() {
        for (index, b) in fdata.slots.iter().enumerate() {
            slot_by_node.insert((fdata.file, b.node), Slot { frame, index });
        }
    }

    for (file, f) in res.files.iter().enumerate() {
        let nodes = &f.ast.nodes;
        for &id in &nodes[f.ast.root].children {
            let n = &nodes[id];
            let site = Site { file, span: n.span };
            match n.kind {
                N::Class => {
                    let Some(name) = n.name.and_then(|s| s.text(f.source)).map(str::to_owned)
                    else {
                        continue;
                    };
                    let tokens = header_tokens(f, id);
                    let modifier = if tokens.contains(&"abstract") {
                        ClassModifier::Abstract
                    } else if tokens.contains(&"open") {
                        ClassModifier::Open
                    } else {
                        ClassModifier::Sealed
                    };
                    let (base, interfaces) = parse_base_and_interfaces(f, id);
                    let members = collect_members(f, file, id, Visibility::Private);
                    let field_layout = members
                        .iter()
                        .filter(|m| m.kind == MemberKind::Field)
                        .enumerate()
                        .map(|(i, m)| (m.name.clone(), i as u32))
                        .collect();
                    let vtable = members
                        .iter()
                        .filter(|m| {
                            m.kind == MemberKind::Method
                                && (modifier != ClassModifier::Sealed || m.is_override)
                        })
                        .enumerate()
                        .map(|(i, m)| (m.name.clone(), i as u32))
                        .collect();
                    meta.classes.insert(
                        name.clone(),
                        ClassInfo {
                            name,
                            modifier,
                            base,
                            interfaces,
                            type_params: parse_type_params(f, file, id),
                            primary_params: parse_params(f, id),
                            members,
                            field_layout,
                            vtable,
                            interface_tables: BTreeMap::new(),
                            site,
                            slot: slot_by_node.get(&(file, id)).copied(),
                        },
                    );
                }
                N::Interface => {
                    let Some(name) = n.name.and_then(|s| s.text(f.source)).map(str::to_owned)
                    else {
                        continue;
                    };
                    meta.interfaces.insert(
                        name.clone(),
                        InterfaceInfo {
                            name,
                            type_params: parse_type_params(f, file, id),
                            methods: collect_members(f, file, id, Visibility::Public),
                            site,
                        },
                    );
                }
                N::Union => {
                    let Some(name) = n.name.and_then(|s| s.text(f.source)).map(str::to_owned)
                    else {
                        continue;
                    };
                    let mut variants = Vec::new();
                    let mut max_fields = 0u32;
                    for &c in &n.children {
                        if nodes[c].kind != N::Variant {
                            continue;
                        }
                        let Some(vname) = nodes[c]
                            .name
                            .and_then(|s| s.text(f.source))
                            .map(str::to_owned)
                        else {
                            continue;
                        };
                        let fields = parse_params(f, c);
                        max_fields = max_fields.max(fields.len() as u32);
                        variants.push(UnionVariant {
                            name: vname,
                            tag: variants.len() as u32,
                            fields,
                            site: Site {
                                file,
                                span: nodes[c].span,
                            },
                        });
                    }
                    meta.unions.insert(
                        name.clone(),
                        UnionInfo {
                            name,
                            type_params: parse_type_params(f, file, id),
                            variants,
                            payload_slots: max_fields,
                            site,
                        },
                    );
                }
                N::Extend => {
                    let target = n
                        .name
                        .and_then(|s| s.text(f.source))
                        .map(str::to_owned)
                        .unwrap_or_default();
                    meta.extensions.push(ExtensionInfo {
                        target,
                        methods: collect_members(f, file, id, Visibility::Public),
                        site,
                    });
                }
                N::Panel => {
                    let Some(name) = n.name.and_then(|s| s.text(f.source)).map(str::to_owned)
                    else {
                        continue;
                    };
                    let entry = meta
                        .panels
                        .entry(name.clone())
                        .or_insert_with(|| PartialPanelInfo {
                            name,
                            expects: Vec::new(),
                            methods: Vec::new(),
                            parts: Vec::new(),
                        });
                    entry.parts.push(site);
                    for m in collect_members(f, file, id, Visibility::Public) {
                        if m.kind == MemberKind::Method {
                            entry.methods.push(m);
                        } else if m.kind == MemberKind::Field {
                            entry.expects.push((m.name, m.ty));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Validate single inheritance against sealed classes and build interface dispatch tables.
    let modifiers: BTreeMap<String, ClassModifier> = meta
        .classes
        .iter()
        .map(|(k, v)| (k.clone(), v.modifier))
        .collect();
    let iface_methods: BTreeMap<String, Vec<String>> = meta
        .interfaces
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                v.methods.iter().map(|m| m.name.clone()).collect(),
            )
        })
        .collect();
    for class in meta.classes.values_mut() {
        if let Some(base) = &class.base
            && matches!(modifiers.get(base), Some(ClassModifier::Sealed))
        {
            meta.errors.push(class.site.error(
                "T013",
                format!("Cannot inherit from sealed class '{base}'"),
            ));
        }
        for iface in &class.interfaces {
            if let Some(methods) = iface_methods.get(iface) {
                class.interface_tables.insert(iface.clone(), methods.clone());
            }
        }
    }

    meta
}
