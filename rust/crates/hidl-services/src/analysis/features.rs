//! Static editor features on [`Analysis`] feeding the LSP server and Rust Hex (WP-3.7 / WP-3.8).
//!
//! Provides signature help, inlay hints, semantic tokens, code actions, rename, document and
//! workspace symbols, colour swatches, document links, folding, selection ranges, code lenses,
//! linked editing ranges, call hierarchy, and layout tree inspection.
use super::{
    Analysis, Applicability, Location, Position, Range, Result,
    knowledge::{HostBindingKind, default_component_kinds},
    queries,
};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span, TokenKind as K};
use std::collections::{BTreeMap, BTreeSet};

/// Semantic token type legend (indices match LSP `SemanticTokensLegend.tokenTypes`).
pub const SEMANTIC_TOKEN_TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "interface",
    "enum",
    "struct",
    "enumMember",
    "function",
    "method",
    "property",
    "variable",
    "parameter",
    "keyword",
    "string",
    "number",
    "operator",
    "comment",
    "decorator",
    "macro",
    "entity",
    "component",
    "prefab",
    "event",
    "asset",
    "unit",
    "typeParameter",
];

/// Semantic token modifier legend (bit positions match LSP `SemanticTokensLegend.tokenModifiers`).
pub const SEMANTIC_TOKEN_MODIFIERS: &[&str] = &[
    "declaration",
    "readonly",
    "documentation",
    "effect",
    "engine",
    "exported",
    "worldScope",
];

const DECLARATION: u32 = 1 << 0;
const READONLY: u32 = 1 << 1;
const EFFECT: u32 = 1 << 3;
const ENGINE: u32 = 1 << 4;
const EXPORTED: u32 = 1 << 5;
const WORLD_SCOPE: u32 = 1 << 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterInfo {
    pub label: String,
    pub ty: Option<String>,
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureInfo {
    pub label: String,
    pub documentation: Option<String>,
    pub parameters: Vec<ParameterInfo>,
    pub kind_tag: Option<HostBindingKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureHelp {
    pub signatures: Vec<SignatureInfo>,
    pub active_signature: usize,
    pub active_parameter: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlayHintKind {
    Type,
    Parameter,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayHint {
    pub position: Position,
    pub label: String,
    pub kind: InlayHintKind,
}

/// One inline variable value shown while debugging (`textDocument/inlineValue`, WP-5.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineValue {
    pub range: Range,
    pub text: String,
}

/// One per-line execution count entry for execution heatmaps (F7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeatmapEntry {
    /// 1-based source line number.
    pub line: u32,
    pub count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticToken {
    pub line: usize,
    pub start: usize,
    pub length: usize,
    pub token_type: u32,
    pub modifiers: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range,
    pub new_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEdit {
    pub changes: BTreeMap<String, Vec<TextEdit>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeAction {
    pub title: String,
    pub kind: &'static str,
    pub edit: WorkspaceEdit,
    pub is_preferred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Namespace,
    Class,
    Interface,
    Enum,
    Struct,
    Function,
    Method,
    Field,
    Property,
    Variable,
    Constant,
    EnumMember,
    Event,
    Object,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentSymbol {
    pub name: String,
    pub detail: Option<String>,
    pub kind: SymbolKind,
    pub range: Range,
    pub selection_range: Range,
    pub children: Vec<DocumentSymbol>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub location: Location,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RgbaColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorInfo {
    pub range: Range,
    pub color: RgbaColor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentLink {
    pub range: Range,
    pub target: String,
    pub tooltip: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldingKind {
    Comment,
    Imports,
    Region,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldingRange {
    pub start_line: usize,
    pub end_line: usize,
    pub kind: FoldingKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionRange {
    pub range: Range,
    pub parent: Option<Box<SelectionRange>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLens {
    pub range: Range,
    pub title: String,
    pub command: String,
    pub arguments: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallHierarchyItem {
    pub name: String,
    /// What the declaration is in, a behaviour say.
    pub detail: Option<String>,
    pub kind: SymbolKind,
    pub path: String,
    pub range: Range,
    pub selection_range: Range,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallHierarchyCall {
    pub item: CallHierarchyItem,
    pub from_ranges: Vec<Range>,
}

/// Layout component tree node for `hidl/layoutTree` (Hex native panel integration).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutNode {
    pub kind: String,
    pub name: Option<String>,
    pub style: Option<String>,
    pub range: Range,
    pub properties: Vec<(String, String)>,
    pub children: Vec<LayoutNode>,
}

impl Analysis {
    /// Signature help with named arguments, defaults, and `effect`/`engine` tags.
    pub fn signature_help(&self, path: &str, position: Position) -> Result<Option<SignatureHelp>> {
        let byte = self.offset(path, position)?;
        let text = self.text(path)?;
        let prefix = &text[..byte];
        let Some((callee, active_parameter)) = active_call(prefix) else {
            return Ok(None);
        };

        let mut signatures = Vec::new();
        let known = self.called_at(self.source(path)?, byte);
        if let Some((label, detail, documentation)) = known
            && let Some((parameters, result)) = super::completion::split_signature(&detail)
        {
            let result = if matches!(result, "" | "void") {
                String::new()
            } else {
                format!(": {result}")
            };
            let parameters =
                super::completion::parameters_of(parameters).map(|(name, ty, default)| ParameterInfo {
                    label: match (ty, default) {
                        ("", _) => name.to_owned(),
                        (ty, Some(default)) => format!("{name}: {ty} = {default}"),
                        (ty, None) => format!("{name}: {ty}"),
                    },
                    ty: Some(ty.to_owned()).filter(|ty| !ty.is_empty()),
                    default: default.map(str::to_owned),
                });
            let mut parameters: Vec<_> = parameters.collect();
            if matches!(&*label, "change_scene" | "spawn") {
                let behind = prefix.rfind(&*label).map_or("", |at| &prefix[at..]);
                let inside = behind.split_once('(').map_or("", |(_, inside)| inside);
                let scene = super::catalogue::scene_given(&label, inside).unwrap_or_default();
                let ws = self.workspace_index(path);
                let taken = ws.functions.get(scene).into_iter().flatten();
                let taken = taken.map(|(name, ty, default)| ParameterInfo {
                    label: match (ty, default) {
                        (Some(ty), Some(default)) => format!("{name}: {ty} = {default}"),
                        (Some(ty), None) => format!("{name}: {ty}"),
                        (None, _) => name.clone(),
                    },
                    ty: ty.clone(),
                    default: default.clone(),
                });
                // Before the `fade` of the one and behind the `at` of the other.
                let place = if label == "spawn" { 2 } else { 1 };
                parameters.splice(place..place, taken);
            }
            let labels: Vec<_> = parameters
                .iter()
                .map(|parameter| parameter.label.as_str())
                .collect();
            signatures.push(SignatureInfo {
                label: format!("{label}({}){result}", labels.join(", ")),
                documentation,
                parameters,
                kind_tag: None,
            });
            return Ok(Some(SignatureHelp {
                signatures,
                active_signature: 0,
                active_parameter,
            }));
        }
        let ws = self.workspace_index(path);
        if let Some(params) = ws.functions.get(&callee) {
            let param_infos: Vec<ParameterInfo> = params
                .iter()
                .map(|(name, ty, def)| {
                    let label = match (ty, def) {
                        (Some(t), Some(d)) => format!("{name}: {t} = {d}"),
                        (Some(t), None) => format!("{name}: {t}"),
                        (None, Some(d)) => format!("{name} = {d}"),
                        (None, None) => name.clone(),
                    };
                    ParameterInfo {
                        label,
                        ty: ty.clone(),
                        default: def.clone(),
                    }
                })
                .collect();
            let sig_label = format!(
                "func {callee}({})",
                param_infos
                    .iter()
                    .map(|p| p.label.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            signatures.push(SignatureInfo {
                label: sig_label,
                documentation: None,
                parameters: param_infos,
                kind_tag: None,
            });
        }

        let library = callee
            .strip_prefix("std.")
            .map(|rest| format!("core.{rest}"));
        let called = library.as_deref().unwrap_or(&callee);
        for b in super::std_library::bindings()
            .iter()
            .cloned()
            .chain(self.knowledge.host_bindings.iter().cloned())
        {
            if b.name == called || b.name.ends_with(&format!(".{called}")) {
                let param_infos: Vec<ParameterInfo> = b
                    .params
                    .iter()
                    .map(|(n, t)| ParameterInfo {
                        label: format!("{n}: {t}"),
                        ty: Some(t.clone()),
                        default: None,
                    })
                    .collect();
                let sig_label = format!(
                    "{}({}): {}",
                    b.name,
                    param_infos
                        .iter()
                        .map(|p| p.label.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    b.result,
                );
                signatures.push(SignatureInfo {
                    label: sig_label,
                    documentation: b.doc,
                    parameters: param_infos,
                    kind_tag: Some(b.kind),
                });
            }
        }

        if signatures.is_empty() {
            return Ok(None);
        }
        Ok(Some(SignatureHelp {
            signatures,
            active_signature: 0,
            active_parameter,
        }))
    }

    /// Inlay hints for inferred types, move total frames, and localisation key text.
    pub fn inlay_hints(&self, path: &str, range: Range) -> Result<Vec<InlayHint>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();
        let index = queries::types(&self.db, file);
        let ws = self.workspace_index(path);
        let mut hints = Vec::new();

        for n in &ast.nodes {
            if matches!(n.kind, N::Let | N::Var)
                && !n.children.iter().any(|&c| ast.nodes[c].kind == N::Type)
                && let Some(name_span) = n.name
                && let Some(sym) = index.at(name_span.start)
                && let Some(ty) = &sym.ty
                && !ty.starts_with('#')
            {
                let pos = self.position(path, name_span.end)?;
                if in_range(pos, range) {
                    hints.push(InlayHint {
                        position: pos,
                        label: format!(": {ty}"),
                        kind: InlayHintKind::Type,
                    });
                }
            }
            // WP-5.6: append live runtime value hint for bindings observed in the session.
            if matches!(n.kind, N::Let | N::Var | N::Const)
                && let Some(name_span) = n.name
                && let Some(name) = name_span.text(src)
                && let Some(live) = self.knowledge.telemetry.live_values.get(name)
            {
                let pos = self.position(path, name_span.end)?;
                if in_range(pos, range) {
                    hints.push(InlayHint {
                        position: pos,
                        label: format!(" = {}", live.value),
                        kind: InlayHintKind::Info,
                    });
                }
            }
            if n.kind == N::Construction
                && let Some(&head) = n.children.first()
                && ast.nodes[head].span.text(src) == Some("Move")
                && let Some(&body) = n.children.last()
                && ast.nodes[body].kind == N::Body
            {
                let mut total = 0i64;
                let mut parts = 0u8;
                for &c in &ast.nodes[body].children {
                    let p = &ast.nodes[c];
                    if p.kind == N::Property
                        && let Some(k) = p.name.and_then(|s| s.text(src))
                        && matches!(k, "startup" | "active" | "recovery")
                        && let Some(&v) = p.children.last()
                        && let Some(raw) = ast.nodes[v].span.text(src)
                        && let Ok(num) = raw
                            .trim()
                            .strip_suffix("fr")
                            .unwrap_or(raw.trim())
                            .replace('_', "")
                            .parse::<i64>()
                    {
                        total += num;
                        parts += 1;
                    }
                }
                if parts > 0 {
                    let pos = self.position(path, ast.nodes[body].span.start)?;
                    if in_range(pos, range) {
                        hints.push(InlayHint {
                            position: pos,
                            label: format!("/* total: {total}fr */ "),
                            kind: InlayHintKind::Info,
                        });
                    }
                }
            }
        }

        // Localisation key text preview inline (`$welcome.title` -> `"Welcome"`).
        for tok in &ast.tokens {
            let Some(raw) = tok.span.text(src) else {
                continue;
            };
            if let Some(key) = raw.strip_prefix('$')
                && !key.is_empty()
                && !key.starts_with('"')
            {
                let resolved = self
                    .knowledge
                    .locales
                    .get(key)
                    .map(|e| e.text.as_str())
                    .or_else(|| ws.locales.get(key).map(String::as_str));
                if let Some(text) = resolved {
                    let pos = self.position(path, tok.span.end)?;
                    if in_range(pos, range) {
                        let preview: String = text.chars().take(32).collect();
                        hints.push(InlayHint {
                            position: pos,
                            label: format!(" \"{preview}\""),
                            kind: InlayHintKind::Info,
                        });
                    }
                }
            }
        }

        // Non-intrusive hint noting implicit snapshot freeze copy at `thread func` boundaries.
        let res = hidl_compiler::resolve(&[hidl_compiler::Module { path, source: src }]);
        for hint in hidl_compiler::isolation::implicit_freeze_hints(&res) {
            if hint.site.file == 0 {
                let pos = self.position(path, hint.site.span.end)?;
                if in_range(pos, range) {
                    hints.push(InlayHint {
                        position: pos,
                        label: format!(" {}", hint.label),
                        kind: InlayHintKind::Info,
                    });
                }
            }
        }
        Ok(hints)
    }

    /// Resolved symbols and units layered over the client's lexical highlighting.
    pub fn semantic_tokens(&self, path: &str) -> Result<Vec<SemanticToken>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();
        let index = queries::types(&self.db, file);
        let hosts: BTreeMap<_, _> = super::std_library::bindings()
            .iter()
            .cloned()
            .chain(self.knowledge.host_bindings.iter().cloned())
            .map(|binding| (binding.name, binding.kind))
            .collect();
        let mut assets = BTreeMap::new();
        for entry in &self.knowledge.assets {
            if let Some(name) = std::path::Path::new(&entry.path)
                .file_stem()
                .and_then(|s| s.to_str())
            {
                let root = if entry.kind.eq_ignore_ascii_case("prefab")
                    || entry.path.ends_with(".prefab.hor")
                {
                    "prefabs"
                } else {
                    "assets"
                };
                let name = name.strip_suffix(".prefab").unwrap_or(name);
                assets.insert(
                    format!("{root}.{name}"),
                    if root == "prefabs" { "prefab" } else { "asset" },
                );
            }
            // This is also the first namespace member exposed by asset completion.
            if let Some(head) = entry.path.split(['/', '.']).next() {
                assets.insert(format!("assets.{head}"), "asset");
            }
        }
        for file in self.workspace.files(&self.db).keys() {
            if let Some(name) = file
                .rsplit('/')
                .next()
                .and_then(|name| name.strip_suffix(".prefab.hor"))
            {
                assets.insert(format!("prefabs.{name}"), "prefab");
            }
        }

        let defaults = default_component_kinds();
        let components: BTreeSet<_> = defaults
            .iter()
            .chain(&self.knowledge.component_kinds)
            .map(|component| component.name.as_str())
            .collect();
        let literal_keys: BTreeSet<_> = ast
            .nodes
            .iter()
            .filter(|node| node.kind == N::Object)
            .flat_map(|node| node.children.iter().map(|&id| &ast.nodes[id]))
            .filter(|body| body.kind == N::Body)
            .flat_map(|body| body.children.iter().copied())
            .filter(|&id| matches!(ast.nodes[id].kind, N::Property | N::Computed | N::Binding))
            .collect();
        let mut known = BTreeMap::new();
        for node in &ast.nodes {
            let Some(span) = node.name else {
                continue;
            };
            match node.kind {
                N::Name if index.starting_at(span.start).is_none() => {
                    if matches!(
                        span.text(src),
                        Some(
                            "me" | "nodes"
                                | "scene"
                                | "scenes"
                                | "world"
                                | "assets"
                                | "prefabs"
                                | "layers"
                                | "tags"
                                | "actions"
                                | "input"
                                | "this"
                                | "base"
                        )
                    ) {
                        known.insert(span.start, ("variable", WORLD_SCOPE | READONLY));
                    }
                }
                N::Member if index.starting_at(span.start).is_none() => {
                    if let Some(qualified) = qualified_name(ast, node, index)
                        && let Some(&kind) = assets.get(&qualified)
                    {
                        known.insert(span.start, (kind, READONLY));
                    }
                }
                // Unpackaged files can have members without compiler slots. Their named
                // declarations still carry their kind independently of reference resolution.
                N::Field | N::Event | N::Variant | N::TypeParameter => {
                    if let Some((kind, mods)) = semantic_symbol(ast, node, None) {
                        known.insert(span.start, (kind, mods | DECLARATION));
                    }
                }
                _ => {}
            }
        }
        for construction in ast.nodes.iter().filter(|node| node.kind == N::Construction) {
            let Some(&base) = construction.children.first() else {
                continue;
            };
            if let Some(name) = qualified_name(ast, &ast.nodes[base], index) {
                let kind = match name.as_str() {
                    "Entity" => "entity",
                    "Prefab" => "prefab",
                    name if components.contains(name) => "component",
                    _ => continue,
                };
                let span = ast.nodes[base].name.unwrap_or(ast.nodes[base].span);
                known.insert(span.start, (kind, 0));
                if let Some(instance) = construction.name {
                    known.insert(instance.start, (kind, DECLARATION));
                }
            }
        }
        for call in ast.nodes.iter().filter(|n| n.kind == N::Call) {
            if let Some(&callee) = call.children.first() {
                let node = &ast.nodes[callee];
                if let Some(span) = node.name
                    && index.starting_at(span.start).is_none()
                    && let Some(name) = qualified_name(ast, node, index)
                    && let Some(kind) = hosts.get(&name).or_else(|| {
                        let name = super::std_library::canonical(&name)?;
                        hosts.get(&name)
                    })
                {
                    let modifier = match kind {
                        HostBindingKind::Effect => EFFECT,
                        HostBindingKind::Engine => ENGINE,
                    };
                    known.insert(span.start, ("function", modifier));
                }
            }
        }

        let world = self.world_semantic(path)?;
        let mut tokens = Vec::new();
        for tok in &ast.tokens {
            let (kind, modifiers) = match tok.kind {
                K::Measure => ("unit", 0),
                K::Word => {
                    if let Some(&kind) = world.get(&tok.span.start) {
                        kind
                    } else if let Some(sym) = index.starting_at(tok.span.start) {
                        // An anonymous object key can have a local slot without being
                        // a declared or resolved member of a type.
                        if sym.file == file
                            && sym.span.start == tok.span.start
                            && literal_keys.contains(&sym.node)
                        {
                            continue;
                        }
                        let resolved = &queries::parse(&self.db, sym.file).ast;
                        let declaration = if sym.span == tok.span && sym.file == file {
                            DECLARATION
                        } else {
                            0
                        };
                        let Some((kind, modifiers)) =
                            semantic_symbol(resolved, &resolved.nodes[sym.node], sym.ty.as_deref())
                        else {
                            continue;
                        };
                        (kind, modifiers | declaration)
                    } else if let Some(&(kind, modifiers)) = known.get(&tok.span.start) {
                        (kind, modifiers)
                    } else if let Some(word) = tok.span.text(src) {
                        match word {
                            "thread" | "frozen" | "par" | "within" => ("keyword", 0),
                            "Task" | "Buffer" => ("type", 0),
                            "freeze" | "all" | "race" => ("function", 0),
                            _ => continue,
                        }
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            let Some(token_type) = SEMANTIC_TOKEN_TYPES.iter().position(|&name| name == kind)
            else {
                continue;
            };
            let Some(raw) = tok
                .span
                .text(src)
                .filter(|s| !s.is_empty() && !s.contains('\n'))
            else {
                continue;
            };
            let pos = self.position(path, tok.span.start)?;
            tokens.push(SemanticToken {
                line: pos.line,
                start: pos.character,
                length: raw.encode_utf16().count(),
                token_type: token_type as u32,
                modifiers,
            });
        }
        Ok(tokens)
    }

    /// Quick fixes and refactorings for diagnostics and code in `range`.
    pub fn code_actions(&self, path: &str, range: Range) -> Result<Vec<CodeAction>> {
        let diags = self.all_diagnostics(path)?;
        let ws = self.workspace_index(path);
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();
        let mut actions = self.world_quick_fixes(path, range);

        // Collect all non-overlapping MachineApplicable fixes across the file for `source.fixAll.hidl`.
        let mut fix_all_raw: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();

        for d in &diags {
            for fix in &d.fixes {
                if fix.applicability == Applicability::MachineApplicable {
                    for (loc, new_text) in &fix.edits {
                        fix_all_raw
                            .entry(loc.path.clone())
                            .or_default()
                            .push(TextEdit {
                                range: loc.range,
                                new_text: new_text.clone(),
                            });
                    }
                }
            }

            if !ranges_overlap(d.location.range, range) {
                continue;
            }
            // Quick fix: add missing import for R001 unresolved symbol found elsewhere in workspace.
            if d.code == "R001"
                && let Ok(a) = self.offset(path, d.location.range.start)
                && let Ok(b) = self.offset(path, d.location.range.end)
                && let Some(ident) = src.get(a..b)
                && let Some((target_path, target_ns, _)) = ws.unimported.get(ident)
            {
                let insert_text = if let Some(ns) = target_ns {
                    format!("using {ns}.{ident};\n")
                } else {
                    format!("import {{ {ident} }} from \"{target_path}\";\n")
                };
                let mut changes = BTreeMap::new();
                changes.insert(
                    path.to_owned(),
                    vec![TextEdit {
                        range: Range {
                            start: Position::new(0, 0),
                            end: Position::new(0, 0),
                        },
                        new_text: insert_text,
                    }],
                );
                actions.push(CodeAction {
                    title: format!("Import `{ident}` from {target_path}"),
                    kind: "quickfix",
                    edit: WorkspaceEdit { changes },
                    is_preferred: true,
                });
            }
            // An unknown name the compiler has no idea for: the known ones next to it.
            if d.code == "R001"
                && d.fixes.is_empty()
                && d.suggestion.is_none()
                && let Ok(a) = self.offset(path, d.location.range.start)
                && let Ok(b) = self.offset(path, d.location.range.end)
                && let Some(ident) = src.get(a..b)
            {
                let known = self.completions(path, d.location.range.start)?;
                let labels = known.iter().map(|known| known.candidate.label.as_str());
                let near = near_names(ident, labels);
                for (index, (distance, name)) in near.iter().enumerate() {
                    let next = near.get(index + 1).map(|(distance, _)| *distance);
                    actions.push(CodeAction {
                        title: format!("Change to `{name}`"),
                        kind: "quickfix",
                        edit: WorkspaceEdit {
                            changes: BTreeMap::from([(
                                path.to_owned(),
                                vec![TextEdit {
                                    range: d.location.range,
                                    new_text: (*name).to_owned(),
                                }],
                            )]),
                        },
                        is_preferred: index == 0 && next != Some(*distance),
                    });
                }
            }
            // Quick fixes: prefer structured compiler `Fix` entries; only fall back to
            // `suggestion` when it is a single valid identifier/token (never prose advice).
            if !d.fixes.is_empty() {
                for fix in &d.fixes {
                    let mut changes: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
                    for (loc, new_text) in &fix.edits {
                        changes.entry(loc.path.clone()).or_default().push(TextEdit {
                            range: loc.range,
                            new_text: new_text.clone(),
                        });
                    }
                    if !changes.is_empty() {
                        actions.push(CodeAction {
                            title: fix.title.clone(),
                            kind: "quickfix",
                            edit: WorkspaceEdit { changes },
                            is_preferred: fix.applicability == Applicability::MachineApplicable,
                        });
                    }
                }
            } else if let Some(suggestion) = &d.suggestion
                && is_safe_token_suggestion(suggestion)
            {
                let mut changes = BTreeMap::new();
                changes.insert(
                    path.to_owned(),
                    vec![TextEdit {
                        range: d.location.range,
                        new_text: suggestion.clone(),
                    }],
                );
                actions.push(CodeAction {
                    title: format!("Change to `{suggestion}`"),
                    kind: "quickfix",
                    edit: WorkspaceEdit { changes },
                    is_preferred: true,
                });
            }
        }

        // Source action: apply all non-overlapping MachineApplicable fixes in the file.
        let mut fix_all_changes: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
        for (edit_path, mut edits) in fix_all_raw {
            edits.sort_by_key(|e| (e.range.start, e.range.end));
            let mut non_overlapping: Vec<TextEdit> = Vec::new();
            for edit in edits {
                let overlaps = non_overlapping.last().is_some_and(|prev| {
                    edit.range.start < prev.range.end
                        || (edit.range.start == prev.range.start
                            && edit.range.end == prev.range.end)
                });
                if !overlaps {
                    non_overlapping.push(edit);
                }
            }
            if !non_overlapping.is_empty() {
                fix_all_changes.insert(edit_path, non_overlapping);
            }
        }
        if !fix_all_changes.is_empty() {
            actions.push(CodeAction {
                title: "Fix all auto-fixable HIDL issues".into(),
                kind: "source.fixAll.hidl",
                edit: WorkspaceEdit {
                    changes: fix_all_changes,
                },
                is_preferred: false,
            });
        }

        // Source action: migrate legacy syntax if `migrate` makes changes.
        // The migration also rewrites what is fine today, decimals for one, so a file is only offered
        // it for what the language of today does not take.
        let (migrated, notes) = crate::migrate(src);
        let legacy = !queries::parse(&self.db, file).errors.is_empty()
            || notes.iter().any(|n| n.message.starts_with("Changed type"));
        if legacy && migrated != src && !notes.iter().any(|n| n.kind == crate::Kind::Error) {
            let end = self.position(path, src.len())?;
            let mut changes = BTreeMap::new();
            changes.insert(
                path.to_owned(),
                vec![TextEdit {
                    range: Range {
                        start: Position::new(0, 0),
                        end,
                    },
                    new_text: migrated,
                }],
            );
            actions.push(CodeAction {
                title: "Migrate legacy file to current HIDL syntax".into(),
                kind: "source.fixAll",
                edit: WorkspaceEdit { changes },
                is_preferred: false,
            });
        }

        Ok(actions)
    }

    /// Check whether the symbol at `position` can be renamed.
    pub fn prepare_rename(
        &self,
        path: &str,
        position: Position,
    ) -> Result<Option<(Range, String)>> {
        let byte = self.offset(path, position)?;
        if let Some(world) = self.world_rename(path, byte) {
            return Ok(Some(world));
        }
        let sym = match self.world_field(path, byte) {
            Some((file, at)) => self.symbol_in(file, at),
            None if self.world_reference_locations(path, byte).is_some() => None,
            None => self.symbol(path, position)?,
        };
        let Some(sym) = sym else {
            return Ok(None);
        };
        let refs = self.references(path, position)?;
        let here = refs
            .into_iter()
            .find(|loc| loc.path == path && in_range(position, loc.range));
        Ok(here.map(|loc| (loc.range, sym.name.clone())))
    }

    /// Whether something else that is declared beside `symbol` has the name already.
    fn name_taken(&self, symbol: &super::semantic::Symbol, name: &str) -> bool {
        let ast = &queries::parse(&self.db, symbol.file).ast;
        let beside = ast
            .nodes
            .iter()
            .find(|node| node.children.contains(&symbol.node))
            .map_or(&[][..], |node| &node.children);
        beside.iter().any(|&id| {
            let other = ast.nodes[id].name;
            id != symbol.node && other.and_then(|span| span.text(ast.source())) == Some(name)
        })
    }

    /// Workspace-wide rename across every resolved reference and declaration.
    pub fn rename(
        &self,
        path: &str,
        position: Position,
        new_name: &str,
    ) -> Result<Option<WorkspaceEdit>> {
        let byte = self.offset(path, position)?;
        // What only documents name can be called anything, in quotes. Horizon takes a dot for a path.
        let bare = is_valid_ident(new_name);
        let written = match bare {
            true => new_name.to_owned(),
            false => super::world::quoted(new_name),
        };
        let odd = new_name.trim().is_empty() || new_name.contains(|c: char| c == '.' || c.is_control());
        if !bare && (odd || self.world_rename(path, byte).is_none()) {
            return Ok(None);
        }
        let field = self.world_field(path, byte);
        if field.is_none()
            && self.world_reference_locations(path, byte).is_some()
            && (self.world_rename(path, byte).is_none()
                || self.world_rename_conflict(path, byte, new_name))
        {
            return Ok(None);
        }
        let symbol = match field {
            Some((file, at)) => self.symbol_in(file, at),
            None => self.symbol(path, position)?,
        };
        let family = symbol.map(|symbol| self.family(symbol));
        if family
            .into_iter()
            .flatten()
            .any(|symbol| self.name_taken(&symbol, new_name))
        {
            return Err(super::Error::NameTaken);
        }
        let refs = self.references(path, position)?;
        if refs.is_empty() || !bare && refs.iter().any(|loc| !queries::is_document(&loc.path)) {
            return Ok(None);
        }
        let mut changes: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
        for loc in refs {
            changes.entry(loc.path).or_default().push(TextEdit {
                range: loc.range,
                new_text: written.clone(),
            });
        }
        Ok(Some(WorkspaceEdit { changes }))
    }

    /// Hierarchical document outline (declarations and nested layout component trees).
    pub fn document_symbols(&self, path: &str) -> Result<Vec<DocumentSymbol>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let mut out = Vec::new();
        for &id in &ast.nodes[ast.root].children {
            if let Some(sym) = self.build_doc_symbol(path, ast, id)? {
                out.push(sym);
            }
        }
        Ok(out)
    }

    fn build_doc_symbol(
        &self,
        path: &str,
        ast: &Ast,
        id: NodeId,
    ) -> Result<Option<DocumentSymbol>> {
        let src = ast.source();
        let n = &ast.nodes[id];
        let kind = match n.kind {
            N::Namespace => SymbolKind::Namespace,
            N::Class => SymbolKind::Class,
            N::Interface => SymbolKind::Interface,
            N::Enum => SymbolKind::Enum,
            N::Shape => SymbolKind::Struct,
            N::Function if n.is_computed(src) => SymbolKind::Property,
            N::Function => SymbolKind::Function,
            N::Field => SymbolKind::Field,
            N::Property | N::Computed => SymbolKind::Property,
            N::Let | N::Var => SymbolKind::Variable,
            N::Const => SymbolKind::Constant,
            N::Variant => SymbolKind::EnumMember,
            N::Event => SymbolKind::Event,
            N::Style => SymbolKind::Struct,
            N::Construction => SymbolKind::Object,
            _ => return Ok(None),
        };
        let name = if let Some(s) = n.name.and_then(|s| s.text(src)) {
            s.to_owned()
        } else if n.kind == N::Construction
            && let Some(&first) = n.children.first()
            && let Some(t) = ast.nodes[first].span.text(src)
        {
            t.to_owned()
        } else {
            return Ok(None);
        };
        let detail = if n.kind == N::Construction {
            n.children
                .first()
                .and_then(|&c| ast.nodes[c].span.text(src))
                .map(str::to_owned)
        } else {
            n.children
                .iter()
                .map(|&c| &ast.nodes[c])
                .find(|c| c.kind == N::Type)
                .and_then(|c| c.span.text(src))
                .map(str::to_owned)
        };
        let range = self.span_to_range(path, n.span)?;
        let sel_span = n.name.unwrap_or(n.span);
        let selection_range = self.span_to_range(path, sel_span)?;
        let mut children = Vec::new();
        for c in ast.members(id) {
            let child = &ast.nodes[c];
            if child.kind == N::Body {
                for &gc in &child.children {
                    if let Some(s) = self.build_doc_symbol(path, ast, gc)? {
                        children.push(s);
                    }
                }
            } else if let Some(s) = self.build_doc_symbol(path, ast, c)? {
                children.push(s);
            }
        }
        Ok(Some(DocumentSymbol {
            name,
            detail,
            kind,
            range,
            selection_range,
            children,
        }))
    }

    /// Workspace-wide fuzzy symbol search across all open/indexed files.
    pub fn workspace_symbols(&self, query: &str) -> Result<Vec<WorkspaceSymbol>> {
        let q = query.to_ascii_lowercase();
        let mut out = Vec::new();
        let paths: Vec<String> = self.workspace.files(&self.db).keys().cloned().collect();
        for path in paths {
            for sym in self.document_symbols(&path)? {
                collect_ws_symbols(&path, &sym, &q, &mut out);
            }
        }
        Ok(out)
    }

    /// Colour literals (`0xRRGGBB`, `0xRRGGBBAA`, `"#rrggbb"`, `"#rrggbbaa"`) for LSP swatches.
    pub fn document_colors(&self, path: &str) -> Result<Vec<ColorInfo>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();
        let mut out = Vec::new();
        for tok in &ast.tokens {
            let Some(raw) = tok.span.text(src) else {
                continue;
            };
            let parsed = if tok.kind == K::Hex {
                parse_hex_color(
                    raw.strip_prefix("0x")
                        .or_else(|| raw.strip_prefix("0X"))
                        .unwrap_or(""),
                )
            } else if tok.kind == K::String {
                raw.strip_prefix("\"#")
                    .and_then(|s| s.strip_suffix('"'))
                    .and_then(parse_hex_color)
            } else {
                None
            };
            if let Some(color) = parsed {
                out.push(ColorInfo {
                    range: self.span_to_range(path, tok.span)?,
                    color,
                });
            }
        }
        Ok(out)
    }

    /// Clickable document links for `import "..."` and `asset("...")` strings.
    pub fn document_links(&self, path: &str) -> Result<Vec<DocumentLink>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();
        let mut out = Vec::new();

        for n in &ast.nodes {
            if n.kind == N::Import {
                if let Some(tok) = ast.tokens_in(n.span).iter().find(|t| t.kind == K::String)
                    && let Some(raw) = tok.span.text(src)
                    && let Some(target) = hidl_compiler::import_path(path, raw)
                {
                    out.push(DocumentLink {
                        range: self.span_to_range(path, tok.span)?,
                        target,
                        tooltip: Some("Open imported HIDL module".into()),
                    });
                }
            } else if n.kind == N::Call
                && let Some(&callee) = n.children.first()
                && ast.nodes[callee].span.text(src) == Some("asset")
                && let Some(&arg) = n.children.get(1)
                && let Some(raw) = ast.nodes[arg].span.text(src)
                && let Some(inner) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
            {
                out.push(DocumentLink {
                    range: self.span_to_range(path, ast.nodes[arg].span)?,
                    target: inner.to_owned(),
                    tooltip: Some("Open referenced asset".into()),
                });
            }
        }
        Ok(out)
    }

    /// Folding ranges for multi-line blocks, bodies, shapes, functions, tables, and imports.
    pub fn folding_ranges(&self, path: &str) -> Result<Vec<FoldingRange>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let mut ranges = Vec::new();
        let mut import_lines: Vec<usize> = Vec::new();

        for n in &ast.nodes {
            if matches!(n.kind, N::Import | N::Using) {
                import_lines.push(self.position(path, n.span.start)?.line);
                continue;
            }
            if matches!(
                n.kind,
                N::Block
                    | N::Body
                    | N::Function
                    | N::Shape
                    | N::Class
                    | N::Interface
                    | N::Enum
                    | N::Union
                    | N::Style
                    | N::Table
                    | N::Construction
            ) {
                let start = self.position(path, n.span.start)?.line;
                let end = self.position(path, n.span.end)?.line;
                if end > start {
                    ranges.push(FoldingRange {
                        start_line: start,
                        end_line: end,
                        kind: FoldingKind::Region,
                    });
                }
            }
        }
        if import_lines.len() >= 2 {
            let start_line = *import_lines.first().unwrap();
            let end_line = *import_lines.last().unwrap();
            if end_line > start_line {
                ranges.push(FoldingRange {
                    start_line,
                    end_line,
                    kind: FoldingKind::Imports,
                });
            }
        }
        Ok(ranges)
    }

    /// Expanding AST selection ranges for each requested cursor position.
    pub fn selection_ranges(
        &self,
        path: &str,
        positions: &[Position],
    ) -> Result<Vec<SelectionRange>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let mut out = Vec::with_capacity(positions.len());
        for &pos in positions {
            let byte = self.offset(path, pos)?;
            let mut spans: Vec<Span> = ast
                .nodes
                .iter()
                .map(|n| n.span)
                .filter(|s| s.start <= byte && byte <= s.end && s.start < s.end)
                .collect();
            spans.sort_by_key(|s| std::cmp::Reverse(s.end - s.start));
            spans.dedup();
            let mut chain: Option<SelectionRange> = None;
            for span in spans {
                let range = self.span_to_range(path, span)?;
                chain = Some(SelectionRange {
                    range,
                    parent: chain.map(Box::new),
                });
            }
            out.push(chain.unwrap_or(SelectionRange {
                range: Range {
                    start: pos,
                    end: pos,
                },
                parent: None,
            }));
        }
        Ok(out)
    }

    /// Code lenses for `test_*` functions, reference counts on declarations, and Move timing.
    pub fn code_lenses(&self, path: &str) -> Result<Vec<CodeLens>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();
        let mut lenses = Vec::new();

        for &id in &ast.nodes[ast.root].children {
            let n = &ast.nodes[id];
            let Some(name_span) = n.name else {
                continue;
            };
            let Some(name) = name_span.text(src) else {
                continue;
            };
            let pos = self.position(path, name_span.start)?;
            let range = self.span_to_range(path, name_span)?;

            if n.kind == N::Function && name.starts_with("test_") {
                lenses.push(CodeLens {
                    range,
                    title: "Run test".into(),
                    command: "hidl.runTest".into(),
                    arguments: vec![path.to_owned(), name.to_owned()],
                });
            }
            // WP-5.6: show measured per-tick cost for functions observed at runtime.
            if n.kind == N::Function
                && let Some(&cost_us) =
                    self.knowledge
                        .telemetry
                        .tick_costs_us
                        .get(name)
                        .or_else(|| {
                            self.knowledge
                                .telemetry
                                .tick_costs_us
                                .get(&format!("{path}::{name}"))
                        })
            {
                lenses.push(CodeLens {
                    range,
                    title: format!("{cost_us} us/tick"),
                    command: "hidl.showProfile".into(),
                    arguments: vec![path.to_owned(), name.to_owned()],
                });
            }
            if matches!(
                n.kind,
                N::Shape | N::Class | N::Interface | N::Enum | N::Function | N::Style
            ) {
                let refs = self.references(path, pos)?;
                let uses = refs.len().saturating_sub(1);
                lenses.push(CodeLens {
                    range,
                    title: if uses == 1 {
                        "1 reference".into()
                    } else {
                        format!("{uses} references")
                    },
                    command: "hidl.showReferences".into(),
                    arguments: vec![path.to_owned(), name.to_owned()],
                });
            }
        }
        Ok(lenses)
    }

    /// WP-5.6: Inline variable values while paused (`textDocument/inlineValue`).
    pub fn inline_values(&self, path: &str, range: Range) -> Result<Vec<InlineValue>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();
        let telemetry = &self.knowledge.telemetry;
        if telemetry.live_values.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for tok in &ast.tokens {
            if tok.kind != K::Word {
                continue;
            }
            let Some(name) = tok.span.text(src) else {
                continue;
            };
            let Some(live) = telemetry.live_values.get(name) else {
                continue;
            };
            let tok_range = self.span_to_range(path, tok.span)?;
            if !in_range(tok_range.start, range) {
                continue;
            }
            out.push(InlineValue {
                range: tok_range,
                text: format!("{name} = {}", live.value),
            });
        }
        Ok(out)
    }

    /// F7: Per-line execution counts from the last replay or live debug session.
    pub fn execution_heatmap(&self, path: &str) -> Result<Vec<HeatmapEntry>> {
        self.source(path)?;
        let Some(lines) = self.knowledge.telemetry.line_hits.get(path) else {
            return Ok(Vec::new());
        };
        Ok(lines
            .iter()
            .map(|(&line, &count)| HeatmapEntry { line, count })
            .collect())
    }

    /// Linked editing between a component's name and its `expects { name: ... }` declaration.
    pub fn linked_editing_ranges(
        &self,
        path: &str,
        position: Position,
    ) -> Result<Option<Vec<Range>>> {
        let byte = self.offset(path, position)?;
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let src = ast.source();

        let tok = ast
            .tokens
            .iter()
            .find(|t| t.kind == K::Word && t.span.start <= byte && byte <= t.span.end);
        let Some(tok) = tok else {
            return Ok(None);
        };
        let Some(name) = tok.span.text(src) else {
            return Ok(None);
        };

        let mut spans = Vec::new();
        for n in &ast.nodes {
            if matches!(n.kind, N::Construction | N::Property | N::Field)
                && let Some(s) = n.name
                && s.text(src) == Some(name)
            {
                spans.push(s);
            }
        }
        if spans.len() < 2 || !spans.iter().any(|s| s.start <= byte && byte <= s.end) {
            return Ok(None);
        }
        let mut ranges = Vec::with_capacity(spans.len());
        for s in spans {
            ranges.push(self.span_to_range(path, s)?);
        }
        Ok(Some(ranges))
    }

    /// The function whose name is at `position`, or else the one `position` is in.
    pub fn prepare_call_hierarchy(
        &self,
        path: &str,
        position: Position,
    ) -> Result<Option<CallHierarchyItem>> {
        if let Some(item) = self.function_named_at(path, position)? {
            return Ok(Some(item));
        }
        let ast = &queries::parse(&self.db, self.source(path)?).ast;
        let byte = self.offset(path, position)?;
        enclosing_code(ast, byte, true)
            .map(|id| self.call_item(path, ast, Some(id)))
            .transpose()
    }

    /// The function that the name at `position` stands for.
    fn function_named_at(
        &self,
        path: &str,
        position: Position,
    ) -> Result<Option<CallHierarchyItem>> {
        let Some(loc) = self.goto(path, position)? else {
            return Ok(None);
        };
        let ast = &queries::parse(&self.db, self.source(&loc.path)?).ast;
        let byte = self.offset(&loc.path, loc.range.start)?;
        ast.nodes
            .iter()
            .position(|n| n.kind == N::Function && n.name.is_some_and(|name| name.start == byte))
            .map(|id| self.call_item(&loc.path, ast, Some(id)))
            .transpose()
    }

    /// One end of a call: a declaration, or the file itself for what stands outside of all.
    fn call_item(&self, path: &str, ast: &Ast, id: Option<NodeId>) -> Result<CallHierarchyItem> {
        let src = ast.source();
        let Some(id) = id else {
            return Ok(CallHierarchyItem {
                name: path.rsplit('/').next().unwrap_or(path).to_owned(),
                detail: None,
                kind: SymbolKind::Namespace,
                path: path.to_owned(),
                range: Range {
                    start: self.position(path, 0)?,
                    end: self.position(path, src.len())?,
                },
                selection_range: Range::default(),
            });
        };
        let node = &ast.nodes[id];
        let name = node.name.and_then(|name| name.text(src)).unwrap_or("?");
        // What the engine calls, `on ready`, is told apart from a function of that name.
        let hook = node.kind == N::Handler
            || node.kind == N::Function && node.operator.and_then(|op| op.text(src)) == Some("on");
        let detail = ast
            .nodes
            .iter()
            .filter(|n| {
                matches!(
                    n.kind,
                    N::Class | N::Shape | N::Interface | N::Extend | N::Layout
                ) && n.span.start < node.span.start
                    && node.span.end <= n.span.end
            })
            .min_by_key(|n| n.span.end - n.span.start)
            .and_then(|n| n.name?.text(src))
            .map(str::to_owned);
        Ok(CallHierarchyItem {
            name: if hook {
                format!("on {name}")
            } else {
                name.to_owned()
            },
            detail,
            kind: match node.kind {
                N::Function if node.is_computed(src) => SymbolKind::Property,
                N::Function => SymbolKind::Function,
                N::Handler => SymbolKind::Event,
                _ => SymbolKind::Variable,
            },
            path: path.to_owned(),
            range: self.span_to_range(path, node.span)?,
            selection_range: self.span_to_range(path, node.name.unwrap_or(node.span))?,
        })
    }

    /// Find what calls `item` across the workspace: functions, handlers, fields with a value, and the
    /// file for what is outside of all of them.
    pub fn incoming_calls(&self, item: &CallHierarchyItem) -> Result<Vec<CallHierarchyCall>> {
        let refs = self.references(&item.path, item.selection_range.start)?;
        let mut grouped: BTreeMap<(String, Option<NodeId>), Vec<Range>> = BTreeMap::new();
        for loc in refs {
            if loc.path == item.path && loc.range == item.selection_range {
                continue;
            }
            let ast = &queries::parse(&self.db, self.source(&loc.path)?).ast;
            let byte = self.offset(&loc.path, loc.range.start)?;
            // Bringing a name in is not a call of it.
            if ast.nodes.iter().any(|n| {
                matches!(n.kind, N::Import | N::Using) && n.span.start <= byte && byte < n.span.end
            }) {
                continue;
            }
            let caller = enclosing_code(ast, byte, false);
            grouped
                .entry((loc.path, caller))
                .or_default()
                .push(loc.range);
        }
        grouped
            .into_iter()
            .map(|((path, caller), from_ranges)| {
                let ast = &queries::parse(&self.db, self.source(&path)?).ast;
                let item = self.call_item(&path, ast, caller)?;
                Ok(CallHierarchyCall { item, from_ranges })
            })
            .collect()
    }

    /// Find all functions called directly by `item`, in the order of the first call of each.
    pub fn outgoing_calls(&self, item: &CallHierarchyItem) -> Result<Vec<CallHierarchyCall>> {
        let ast = &queries::parse(&self.db, self.source(&item.path)?).ast;
        let start = self.offset(&item.path, item.range.start)?;
        let end = self.offset(&item.path, item.range.end)?;
        let mut names: Vec<_> = ast
            .nodes
            .iter()
            .filter(|n| n.kind == N::Call && n.span.start >= start && n.span.end <= end)
            .filter_map(|n| {
                let callee = &ast.nodes[*n.children.first()?];
                // Of `door.open()` the last name is what is called.
                Some(callee.name.unwrap_or(callee.span))
            })
            .collect();
        names.sort_by_key(|name| name.start);
        let mut calls: Vec<CallHierarchyCall> = Vec::new();
        for name in names {
            let at = self.position(&item.path, name.start)?;
            let Some(target) = self.function_named_at(&item.path, at)? else {
                continue;
            };
            let range = self.span_to_range(&item.path, name)?;
            match calls.iter_mut().find(|call| call.item == target) {
                Some(call) => call.from_ranges.push(range),
                None => calls.push(CallHierarchyCall {
                    item: target,
                    from_ranges: vec![range],
                }),
            }
        }
        Ok(calls)
    }

    /// Extract the nested layout component tree for `hidl/layoutTree` (Hex native UI).
    pub fn layout_tree(&self, path: &str) -> Result<Vec<LayoutNode>> {
        let file = self.source(path)?;
        let ast = &queries::parse(&self.db, file).ast;
        let mut roots = Vec::new();
        for &id in &ast.nodes[ast.root].children {
            if let Some(node) = self.build_layout_node(path, ast, id)? {
                roots.push(node);
            }
        }
        Ok(roots)
    }

    fn build_layout_node(&self, path: &str, ast: &Ast, id: NodeId) -> Result<Option<LayoutNode>> {
        let src = ast.source();
        let n = &ast.nodes[id];
        if n.kind != N::Construction {
            return Ok(None);
        }
        let kind = n
            .children
            .first()
            .and_then(|&c| ast.nodes[c].span.text(src))
            .unwrap_or("component")
            .to_owned();
        let name = n.name.and_then(|s| s.text(src)).map(str::to_owned);
        let range = self.span_to_range(path, n.span)?;
        let mut properties = Vec::new();
        let mut children = Vec::new();
        if let Some(&body) = n.children.last()
            && ast.nodes[body].kind == N::Body
        {
            for &c in &ast.nodes[body].children {
                let child = &ast.nodes[c];
                match child.kind {
                    N::Construction => {
                        if let Some(sub) = self.build_layout_node(path, ast, c)? {
                            children.push(sub);
                        }
                    }
                    N::Property => {
                        if let Some(k) = child.name.and_then(|s| s.text(src)) {
                            let v = child
                                .children
                                .last()
                                .and_then(|&vc| ast.nodes[vc].span.text(src))
                                .unwrap_or("")
                                .trim()
                                .to_owned();
                            properties.push((k.to_owned(), v));
                        }
                    }
                    N::Flag => {
                        if let Some(k) = child.name.and_then(|s| s.text(src)) {
                            properties.push((k.to_owned(), "true".into()));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(Some(LayoutNode {
            kind,
            name,
            style: None,
            range,
            properties,
            children,
        }))
    }

    pub(crate) fn span_to_range(&self, path: &str, span: Span) -> Result<Range> {
        let start = self.position(path, span.start).unwrap_or_default();
        let end = self.position(path, span.end).unwrap_or(start);
        Ok(Range { start, end })
    }
}

/// Format an `RgbaColor` into HIDL v1 colour literal presentations (`0xRRGGBB`, `0xRRGGBBAA`, `#rrggbb`).
pub fn color_presentations(color: RgbaColor) -> Vec<String> {
    let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b, a) = (ch(color.r), ch(color.g), ch(color.b), ch(color.a));
    if a == 255 {
        vec![
            format!("0x{r:02x}{g:02x}{b:02x}"),
            format!("\"#{r:02x}{g:02x}{b:02x}\""),
        ]
    } else {
        vec![
            format!("0x{r:02x}{g:02x}{b:02x}{a:02x}"),
            format!("\"#{r:02x}{g:02x}{b:02x}{a:02x}\""),
        ]
    }
}

fn parse_hex_color(hex: &str) -> Option<RgbaColor> {
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .ok()
            .map(|v| f64::from(v) / 255.0)
    };
    let r = byte(0)?;
    let g = byte(2)?;
    let b = byte(4)?;
    let a = if hex.len() == 8 { byte(6)? } else { 1.0 };
    Some(RgbaColor { r, g, b, a })
}

/// The innermost function or handler around `byte`. Without `only_functions` also a field, a property
/// or a variable whose value is there, when no function is.
fn enclosing_code(ast: &Ast, byte: usize, only_functions: bool) -> Option<NodeId> {
    let innermost = |kinds: &[N]| {
        ast.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                kinds.contains(&n.kind)
                    && n.name.is_some()
                    && n.span.start <= byte
                    && byte <= n.span.end
            })
            .min_by_key(|(_, n)| n.span.end - n.span.start)
            .map(|(id, _)| id)
    };
    innermost(&[N::Function, N::Handler]).or_else(|| {
        (!only_functions)
            .then(|| innermost(&[N::Field, N::Computed, N::Property, N::Let, N::Var, N::Const]))
            .flatten()
    })
}

fn collect_ws_symbols(
    path: &str,
    sym: &DocumentSymbol,
    query_lower: &str,
    out: &mut Vec<WorkspaceSymbol>,
) {
    if query_lower.is_empty() || sym.name.to_ascii_lowercase().contains(query_lower) {
        out.push(WorkspaceSymbol {
            name: sym.name.clone(),
            kind: sym.kind,
            location: Location {
                path: path.to_owned(),
                range: sym.selection_range,
            },
        });
    }
    for child in &sym.children {
        collect_ws_symbols(path, child, query_lower, out);
    }
}

fn active_call(prefix: &str) -> Option<(String, usize)> {
    let bytes = prefix.as_bytes();
    let mut depth = 0i32;
    let mut commas = 0usize;
    let mut open = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' => depth += 1,
            // In a list, whose commas don't lead to another parameter.
            b'[' if depth == 0 => commas = 0,
            b'[' => depth -= 1,
            b'(' => {
                if depth == 0 {
                    open = Some(i);
                    break;
                }
                depth -= 1;
            }
            b',' if depth == 0 => commas += 1,
            b'{' | b'}' | b';' if depth == 0 => return None,
            _ => {}
        }
    }
    let open = open?;
    let before = prefix[..open].trim_end();
    let start = before
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))
        .map_or(0, |i| i + 1);
    let callee = &before[start..];
    if callee.is_empty() || matches!(callee, "if" | "for" | "while" | "func" | "match") {
        return None;
    }
    Some((callee.to_owned(), commas))
}

fn in_range(pos: Position, range: Range) -> bool {
    pos >= range.start && pos <= range.end
}

fn ranges_overlap(a: Range, b: Range) -> bool {
    a.start <= b.end && b.start <= a.end
}

fn is_safe_token_suggestion(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_whitespace) && s.split('.').all(is_valid_ident)
}

fn is_valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !is_keyword(s)
}

fn qualified_name<'a>(
    ast: &'a Ast,
    mut node: &'a hidl_syntax::Node,
    index: &super::semantic::Index,
) -> Option<String> {
    let src = ast.source();
    let mut parts = Vec::new();
    loop {
        let name = node.name?;
        parts.push(name.text(src)?);
        match node.kind {
            N::Name if index.starting_at(name.start).is_none() => {
                parts.reverse();
                return Some(parts.join("."));
            }
            N::Member if node.operator?.text(src) == Some(".") => {
                node = &ast.nodes[*node.children.first()?];
            }
            _ => return None,
        }
    }
}

fn semantic_symbol(
    ast: &Ast,
    node: &hidl_syntax::Node,
    ty: Option<&str>,
) -> Option<(&'static str, u32)> {
    let mut kind = match node.kind {
        N::Namespace => "namespace",
        N::Class => "class",
        N::Interface => "interface",
        N::Enum => "enum",
        N::Shape | N::Union => "struct",
        N::Type | N::Style => "type",
        N::TypeParameter => "typeParameter",
        N::Variant => "enumMember",
        N::Event => "event",
        N::Function if node.is_computed(ast.source()) => "property",
        N::Function => "function",
        N::Field | N::Property | N::Computed | N::Binding => "property",
        N::Parameter | N::Lambda => "parameter",
        N::Let | N::Var | N::Const if ty == Some("Entity") => "entity",
        N::Let | N::Var | N::Const if ty == Some("Prefab") => "prefab",
        N::Let | N::Var | N::Const | N::Pattern | N::Name => "variable",
        _ => return None,
    };
    let mut mods = if matches!(node.kind, N::Let | N::Const | N::Variant) {
        READONLY
    } else {
        0
    };
    for annotation in node.children.iter().map(|&id| &ast.nodes[id]) {
        if annotation.kind != N::Annotation {
            continue;
        }
        match annotation.name.and_then(|span| span.text(ast.source())) {
            Some("export")
                if matches!(
                    node.kind,
                    N::Field | N::Property | N::Computed | N::Let | N::Var | N::Const
                ) =>
            {
                kind = "property";
                mods |= EXPORTED;
            }
            Some("effect") if kind == "function" => mods |= EFFECT,
            _ => {}
        }
    }
    Some((kind, mods))
}

fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "let"
            | "var"
            | "const"
            | "func"
            | "struct"
            | "class"
            | "interface"
            | "enum"
            | "union"
            | "style"
            | "namespace"
            | "using"
            | "import"
            | "from"
            | "public"
            | "internal"
            | "private"
            | "open"
            | "abstract"
            | "override"
            | "static"
            | "extend"
            | "partial"
            | "event"
            | "if"
            | "else"
            | "for"
            | "in"
            | "while"
            | "return"
            | "break"
            | "continue"
            | "match"
            | "when"
            | "try"
            | "await"
            | "new"
            | "this"
            | "base"
            | "with"
            | "as"
            | "is"
            | "true"
            | "false"
            | "null"
            | "table"
            | "layout"
            | "expects"
            | "version"
            | "on"
    )
}

/// Up to three of `known` that `name` may be a slip of, the closest first: at most two letters
/// missing, too many, wrong or swapped, and at most half of a short name.
fn near_names<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> Vec<(usize, &'a str)> {
    let mut near: Vec<_> = known
        .filter(|other| other.len().abs_diff(name.len()) <= 2 && *other != name)
        .map(|other| (slips(name.as_bytes(), other.as_bytes()), other))
        .filter(|&(slips, other)| slips <= 2 && slips * 2 <= name.len().min(other.len()))
        .collect();
    near.sort_unstable();
    near.dedup();
    near.truncate(3);
    near
}

/// How many slips of the hand lead from `a` to `b`. Two swapped letters are one.
fn slips(a: &[u8], b: &[u8]) -> usize {
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let differs = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j - 1] + differs).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}
