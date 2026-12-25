//! Completion catalogue providers (IS1–IS26) built on Salsa queries and [`Knowledge`] (WP-3.8, WP-5.6, WP-3.11).
use super::{
    Analysis, Candidate, CompletionKind, Context, Knowledge, Position, Range, completion,
    knowledge::{
        BUILTIN_ANNOTATIONS, BUILTIN_CAPABILITIES, BUILTIN_UNITS, MoveInfo, STANDARD_MOTIONS,
        default_component_kinds, render_motion_arrows,
    },
    queries, receiver,
    semantic::Model,
};
use hidl_syntax::{Ast, NodeKind as N, TokenKind as K};
use std::collections::{BTreeMap, BTreeSet};

/// Detected fine-grained completion context used by the IS1–IS24 & IS26 catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CatalogueContext {
    Standard,
    /// IS3: numeric literal followed by unit suffix (`width: 50|`).
    Unit {
        field_ty: Option<String>,
        field_name: Option<String>,
    },
    /// IS4: localisation key `$welcome.|` or relative `$.|`.
    Locale {
        relative: bool,
        prefix: String,
    },
    /// IS5: string inside `asset("...")` or `assets.` member chain.
    Asset {
        expected_kind: Option<String>,
        in_string: bool,
    },
    /// IS7: motion string inside `input: "23|"`.
    Motion,
    /// IS9: style reference after `:` on a layout component header.
    Style,
    /// IS17: annotation after `@`.
    Annotation,
    /// IS18: layout event handler after `on `.
    Event {
        component_kind: Option<String>,
    },
    /// IS19: two-way binding target after `<=>`.
    Binding {
        receiver: Option<String>,
    },
    /// IS20: capability entry inside `uses: [...]`.
    Capability,
    /// IS23: binding contract entry inside `expects { ... }`.
    Contract,
    /// IS15: enum switch arms inside `match expr { | }`.
    SwitchArms {
        enum_name: String,
        existing: BTreeSet<String>,
    },
    /// IS13: named arguments inside a function call `fn(a, |`.
    CallArg {
        callee: String,
        used: BTreeSet<String>,
        /// How many arguments stand before it without a name.
        given: usize,
    },
}

/// Workspace-wide indexed declarations extracted incrementally from parsed `.hor` files.
#[derive(Default)]
pub(super) struct WorkspaceIndex {
    pub enums: BTreeMap<String, Vec<String>>,
    pub styles: BTreeMap<String, Vec<String>>,
    pub moves: Vec<MoveInfo>,
    pub theme_colors: BTreeMap<String, String>,
    pub locales: BTreeMap<String, String>,
    pub unimported: BTreeMap<String, (String, Option<String>, N)>,
    pub functions: BTreeMap<String, Vec<(String, Option<String>, Option<String>)>>,
    pub repeated_bundles: Vec<(Vec<String>, usize)>,
}

impl Analysis {
    pub(super) fn workspace_index(&self, current_path: &str) -> WorkspaceIndex {
        let mut idx = WorkspaceIndex::default();
        let db = &self.db;
        let files = self.workspace.files(db);
        let mut bundle_counts: BTreeMap<Vec<String>, usize> = BTreeMap::new();

        for (path, &source) in files {
            let ast = &queries::parse(db, source).ast;
            let src = ast.source();
            let is_current = path == current_path;

            for &id in &ast.nodes[ast.root].children {
                let n = &ast.nodes[id];
                let Some(name) = n.name.and_then(|s| s.text(src)) else {
                    continue;
                };
                if !is_current
                    && matches!(
                        n.kind,
                        N::Shape
                            | N::Class
                            | N::Interface
                            | N::Enum
                            | N::Union
                            | N::Function
                            | N::Let
                            | N::Var
                            | N::Const
                            | N::Style
                    )
                {
                    let is_private = ast.tokens_in(n.span).first().and_then(|t| t.span.text(src))
                        == Some("private");
                    if !is_private {
                        let ns = extract_namespace(ast);
                        idx.unimported
                            .entry(name.to_owned())
                            .or_insert_with(|| (path.clone(), ns, n.kind));
                    }
                }
                match n.kind {
                    N::Enum => {
                        let mut variants = Vec::new();
                        for &c in &n.children {
                            let child = &ast.nodes[c];
                            if child.kind == N::Variant
                                && let Some(vname) = child.name.and_then(|s| s.text(src))
                            {
                                variants.push(vname.to_owned());
                            }
                        }
                        if !variants.is_empty() {
                            idx.enums.insert(name.to_owned(), variants);
                        }
                    }
                    N::Style => {
                        let mut props = Vec::new();
                        if let Some(&body) = n.children.last()
                            && ast.nodes[body].kind == N::Body
                        {
                            for &c in &ast.nodes[body].children {
                                if let Some(pname) = ast.nodes[c].name.and_then(|s| s.text(src)) {
                                    props.push(pname.to_owned());
                                }
                            }
                        }
                        idx.styles.insert(name.to_owned(), props);
                    }
                    // What a behaviour `for scenes.cave` takes is what can go along in `change_scene(scenes.cave, …)`,
                    // and what one `for prefabs.bolt` takes in `spawn(prefabs.bolt, …)`.
                    N::Function | N::Class => {
                        let target = n
                            .children
                            .iter()
                            .find(|&&c| ast.nodes[c].kind == N::Reference);
                        let target = target.and_then(|&c| {
                            ast.nodes[ast.nodes[c].children.first().copied()?]
                                .span
                                .text(src)
                        });
                        let target = target.filter(|target| {
                            target.starts_with("scenes.") || target.starts_with("prefabs.")
                        });
                        if n.kind == N::Class && target.is_none() {
                            continue;
                        }
                        let mut params = Vec::new();
                        for &c in &n.children {
                            let child = &ast.nodes[c];
                            if child.kind == N::Parameter
                                && let Some(pname) = child.name.and_then(|s| s.text(src))
                            {
                                let pty = child
                                    .children
                                    .iter()
                                    .map(|&k| &ast.nodes[k])
                                    .find(|k| k.kind == N::Type)
                                    .and_then(|k| k.span.text(src))
                                    .map(str::to_owned);
                                let default = extract_default_text(ast, c);
                                params.push((pname.to_owned(), pty, default));
                            }
                        }
                        match target {
                            Some(scene) => idx
                                .functions
                                .entry(scene.to_owned())
                                .or_default()
                                .extend(params),
                            None => drop(idx.functions.insert(name.to_owned(), params)),
                        }
                    }
                    _ => {}
                }
            }

            // Scan bodies for moves, theme colours, locale keys, and repeated property bundles (IS6, IS7, IS24, IS26).
            let file_is_theme = path.contains("theme");
            let file_is_locale =
                path.contains("locale") || path.contains("localisation") || path.contains("i18n");
            for (id, n) in ast.nodes.iter().enumerate() {
                if n.kind == N::Construction
                    && let Some(&head) = n.children.first()
                    && ast.nodes[head].span.text(src) == Some("Move")
                    && let Some(&body) = n.children.last()
                    && ast.nodes[body].kind == N::Body
                {
                    let move_name = n
                        .name
                        .and_then(|s| s.text(src))
                        .or_else(|| find_parent_binding_name(ast, id))
                        .unwrap_or("move")
                        .to_owned();
                    idx.moves.push(extract_move_info(ast, body, move_name));
                }
                if n.kind == N::Body {
                    let mut prop_names = Vec::new();
                    for &c in &n.children {
                        let prop = &ast.nodes[c];
                        if prop.kind == N::Property
                            && let Some(k) = prop.name.and_then(|s| s.text(src))
                        {
                            prop_names.push(k.to_owned());
                            if let Some(&val) = prop.children.last()
                                && let Some(vtext) = ast.nodes[val].span.text(src)
                            {
                                if file_is_theme && looks_like_color_literal(vtext) {
                                    idx.theme_colors.insert(k.to_owned(), vtext.to_owned());
                                }
                                if file_is_locale && vtext.starts_with('"') && vtext.ends_with('"')
                                {
                                    idx.locales
                                        .insert(k.to_owned(), vtext[1..vtext.len() - 1].to_owned());
                                }
                            }
                        }
                    }
                    if prop_names.len() >= 2 {
                        prop_names.sort();
                        prop_names.dedup();
                        if prop_names.len() >= 2 {
                            *bundle_counts.entry(prop_names).or_default() += 1;
                        }
                    }
                }
            }
        }

        idx.repeated_bundles = bundle_counts
            .into_iter()
            .filter(|(_, count)| *count >= 2)
            .collect();
        idx.repeated_bundles.sort_by(|a, b| b.1.cmp(&a.1));
        idx
    }

    /// Detect specialised catalogue completion context at `byte` (IS3–IS24, IS26).
    pub(super) fn detect_catalogue_context(
        &self,
        ast: &Ast,
        byte: usize,
        start: usize,
        field_owner: Option<&str>,
        field_key: Option<&str>,
        expected: Option<&str>,
        model: &Model,
    ) -> CatalogueContext {
        let text = ast.source();
        let before_caret = &text[..byte];
        let before_prefix = &text[..start];

        // Inside string literal: IS5 (asset), IS7 (motion).
        let tok_idx = ast.tokens.partition_point(|t| t.span.end < byte);
        if let Some(t) = ast.tokens.get(tok_idx)
            && t.span.start < byte
            && matches!(t.kind, K::String | K::Text)
        {
            let before_str = text[..t.span.start].trim_end();
            if before_str.ends_with("asset(") {
                return CatalogueContext::Asset {
                    expected_kind: expected.map(str::to_owned),
                    in_string: true,
                };
            }
            if expected == Some("motion") || field_key == Some("input") {
                return CatalogueContext::Motion;
            }
        }

        // IS3: unit suffix right after digits (`50|` or `50p|`).
        if let Some(num_end) = find_preceding_number_end(text, byte)
            && num_end <= byte
            && text[num_end..byte]
                .chars()
                .all(|c| c.is_ascii_alphabetic() || c == '%')
        {
            return CatalogueContext::Unit {
                field_ty: expected.map(str::to_owned).or_else(|| declared_type(text, num_end)),
                field_name: field_key.map(str::to_owned),
            };
        }

        // IS17: annotation after `@`.
        if before_prefix.ends_with('@') {
            return CatalogueContext::Annotation;
        }

        // IS4: localisation key `$...` or `$.`.
        if let Some(dollar) = before_caret.rfind('$') {
            let tail = &before_caret[dollar + 1..];
            if !tail.starts_with('"')
                && tail
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
            {
                let relative = tail.starts_with('.');
                let prefix = tail.strip_prefix('.').unwrap_or(tail).to_owned();
                return CatalogueContext::Locale { relative, prefix };
            }
        }

        let trimmed = before_prefix.trim_end();

        // IS19: two-way binding `text <=> ...`.
        if trimmed.ends_with("<=>") {
            return CatalogueContext::Binding { receiver: None };
        }
        if let Some(idx_op) = trimmed.rfind("<=>") {
            let rhs = trimmed[idx_op + 3..].trim();
            if !rhs.contains([';', ',', '}', '\n'])
                && let Some(recv) = rhs.strip_suffix('.')
            {
                return CatalogueContext::Binding {
                    receiver: Some(recv.trim().to_owned()),
                };
            }
        }

        // IS18: `on |` event handler inside layout body.
        if trimmed.ends_with(" on")
            || trimmed.ends_with("{on")
            || trimmed.ends_with(",on")
            || trimmed == "on"
        {
            return CatalogueContext::Event {
                component_kind: field_owner.map(str::to_owned),
            };
        }

        // IS20: `uses: [|]` capability list.
        if let Some(bracket) = trimmed.rfind('[') {
            let before_br = trimmed[..bracket].trim_end();
            if before_br.ends_with("uses:") && !trimmed[bracket..].contains(']') {
                return CatalogueContext::Capability;
            }
        }

        // IS23: `expects { | }` binding contract block.
        if let Some(brace) = trimmed.rfind('{') {
            let before_brace = trimmed[..brace].trim_end();
            if before_brace.ends_with("expects") && !trimmed[brace..].contains('}') {
                return CatalogueContext::Contract;
            }
        }

        // IS15: `match expr { | }` missing enum arms.
        if let Some(brace) = trimmed.rfind('{') {
            let before_brace = trimmed[..brace].trim_end();
            let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
            let scrutinee = &before_brace[before_brace.trim_end_matches(name).len()..];
            if (before_brace[..before_brace.len() - scrutinee.len()].trim_end()).ends_with("match")
                && !trimmed[brace..].contains('}')
            {
                if let Some(sym) = model.visible(byte).get(scrutinee)
                    && let Some(ty) = sym.ty.as_deref()
                {
                    let existing = collect_switch_arms(&text[brace + 1..]);
                    return CatalogueContext::SwitchArms {
                        enum_name: ty.trim_end_matches('?').to_owned(),
                        existing,
                    };
                }
            }
        }

        // IS9: `stack header : |` style reference on layout header line.
        if trimmed.ends_with(':') {
            let line_start = trimmed.rfind('\n').map_or(0, |n| n + 1);
            let line = trimmed[line_start..trimmed.len() - 1].trim();
            let words: Vec<&str> = line.split_whitespace().collect();
            if words.len() == 2
                && !matches!(
                    words[0],
                    "let" | "var" | "const" | "func" | "struct" | "class"
                )
            {
                return CatalogueContext::Style;
            }
        }

        // IS13: named arguments inside function call `callee(..., |)`.
        if let Some((callee, used, given)) = detect_call_arg_context(trimmed) {
            return CatalogueContext::CallArg {
                callee,
                used,
                given,
            };
        }

        CatalogueContext::Standard
    }

    /// Generate IS1–IS24 & IS26 candidates for the detected context.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn collect_catalogue_candidates(
        &self,
        path: &str,
        context: Context,
        cat: &CatalogueContext,
        receiver: Option<&str>,
        expected: Option<&str>,
        field_owner: Option<&str>,
        field_key: Option<&str>,
        byte: usize,
        ast: &Ast,
        model: &Model,
        ws_index: &WorkspaceIndex,
        out: &mut Vec<Candidate>,
    ) {
        let knowledge = &self.knowledge;
        let all_bindings = merged_host_bindings(knowledge);

        match cat {
            // IS3: Units valid for the field type
            CatalogueContext::Unit {
                field_ty,
                field_name,
            } => {
                // A plain number has none, and a list of them after its last digit is only in the way.
                let ty = field_ty.as_deref().map(|ty| ty.trim_end_matches('?'));
                if matches!(ty, Some("int" | "f32" | "f64" | "float" | "number")) {
                    return;
                }
                let family = infer_unit_family(field_ty.as_deref(), field_name.as_deref());
                for &(unit, fam, doc) in BUILTIN_UNITS {
                    if family.is_none_or(|f| f == fam) {
                        let is_default = matches!(
                            (family, unit),
                            (Some("length"), "px") | (Some("time"), "fr") | (Some("angle"), "deg")
                        );
                        let mut c = Candidate::new(unit);
                        c.kind = CompletionKind::Unit;
                        c.detail = Some(if is_default {
                            format!("{fam} (default)")
                        } else {
                            fam.to_owned()
                        });
                        c.documentation = Some(doc.to_owned());
                        c.catalogue_id = Some("IS3");
                        c.required = is_default;
                        out.push(c);
                    }
                }
                return;
            }
            // IS4: Localisation keys ($welcome.| or $.|)
            CatalogueContext::Locale { relative, prefix } => {
                let file_ns = file_stem_namespace(path);
                let mut keys: BTreeMap<String, (String, Option<usize>)> = BTreeMap::new();
                for (k, v) in &ws_index.locales {
                    keys.insert(k.clone(), (v.clone(), None));
                }
                for (k, entry) in &knowledge.locales {
                    keys.insert(k.clone(), (entry.text.clone(), entry.max_width));
                }
                for (k, (text, max_width)) in keys {
                    let display_key = if *relative {
                        let ns_prefix = format!("{file_ns}.");
                        let Some(short) = k.strip_prefix(&ns_prefix) else {
                            continue;
                        };
                        short.to_owned()
                    } else {
                        k.clone()
                    };
                    if !prefix.is_empty() && !display_key.starts_with(prefix.as_str()) {
                        continue;
                    }
                    let mut detail = format!("\"{text}\"");
                    if let Some(limit) = max_width
                        && text.chars().count() > limit
                    {
                        detail.push_str(&format!(
                            " [warning: {} > {limit} chars]",
                            text.chars().count()
                        ));
                    }
                    let mut c = Candidate::new(display_key);
                    c.kind = CompletionKind::Value;
                    c.detail = Some(detail);
                    c.documentation = Some(format!("Localisation key `${k}`"));
                    c.catalogue_id = Some("IS4");
                    out.push(c);
                }
                return;
            }
            // IS5: Asset paths filtered by kind
            CatalogueContext::Asset { expected_kind, .. } => {
                for asset in &knowledge.assets {
                    if expected_kind
                        .as_deref()
                        .is_some_and(|k| !k.eq_ignore_ascii_case(&asset.kind) && k != "asset")
                    {
                        continue;
                    }
                    let mut c = Candidate::new(asset.path.clone());
                    c.kind = CompletionKind::File;
                    c.detail = Some(asset.kind.clone());
                    c.documentation = Some(format!("Asset `{}` ({})", asset.path, asset.kind));
                    c.catalogue_id = Some("IS5");
                    out.push(c);
                }
                return;
            }
            // IS7: Motion strings with arrow previews and moves using them
            CatalogueContext::Motion => {
                let mut seen = BTreeSet::new();
                for mv in &ws_index.moves {
                    if let Some(input) = &mv.input
                        && seen.insert(input.clone())
                    {
                        let mut c = Candidate::new(input.clone());
                        c.kind = CompletionKind::Value;
                        c.detail = Some(format!(
                            "{} (used by {})",
                            render_motion_arrows(input),
                            mv.name
                        ));
                        c.catalogue_id = Some("IS7");
                        out.push(c);
                    }
                }
                for &(code, arrows, desc) in STANDARD_MOTIONS {
                    if seen.insert(code.to_owned()) {
                        let mut c = Candidate::new(code);
                        c.kind = CompletionKind::Value;
                        c.detail = Some(format!("{arrows} — {desc}"));
                        c.catalogue_id = Some("IS7");
                        out.push(c);
                    }
                }
                return;
            }
            // IS9: Styles after `:`
            CatalogueContext::Style => {
                for (name, props) in &ws_index.styles {
                    let mut c = Candidate::new(name.clone());
                    c.kind = CompletionKind::Style;
                    c.detail = Some(format!("style ({})", props.join(", ")));
                    c.catalogue_id = Some("IS9");
                    out.push(c);
                }
                return;
            }
            // IS17: Annotations after `@`
            CatalogueContext::Annotation => {
                for &(name, snippet, doc) in BUILTIN_ANNOTATIONS {
                    let mut c = Candidate::new(name);
                    c.kind = CompletionKind::Annotation;
                    c.insert_text = Some(snippet.to_owned());
                    c.snippet = snippet.contains('$');
                    c.documentation = Some(doc.to_owned());
                    c.catalogue_id = Some("IS17");
                    out.push(c);
                }
                return;
            }
            // IS18: Events after `on `
            CatalogueContext::Event { component_kind } => {
                let kinds = effective_component_kinds(knowledge);
                let events: Vec<String> = if let Some(ck) = component_kind {
                    kinds
                        .iter()
                        .find(|k| k.name == *ck)
                        .map(|k| k.events.clone())
                        .unwrap_or_else(|| {
                            vec![
                                "click".into(),
                                "hover".into(),
                                "change".into(),
                                "focus".into(),
                            ]
                        })
                } else {
                    vec![
                        "click".into(),
                        "hover".into(),
                        "change".into(),
                        "submit".into(),
                        "focus".into(),
                        "blur".into(),
                        "key_down".into(),
                        "key_up".into(),
                    ]
                };
                for ev in events {
                    let mut c = Candidate::new(ev.clone());
                    c.kind = CompletionKind::Event;
                    c.insert_text = Some(format!("{ev} => ${{1:}}"));
                    c.snippet = true;
                    c.detail = Some("event handler".into());
                    c.catalogue_id = Some("IS18");
                    out.push(c);
                }
                return;
            }
            // IS19: State fields for two-way bindings (`<=>`)
            CatalogueContext::Binding {
                receiver: bind_recv,
            } => {
                let members = queries::shapes(&self.db, self.source(path).unwrap());
                if let Some(recv) = bind_recv {
                    if let Some(sym) = model.visible(byte).get(recv.as_str())
                        && let Some(ty) = sym.ty.as_deref()
                        && let Some(fields) = members.get(ty.trim_end_matches('?'))
                    {
                        for (fname, fsym) in fields {
                            let mut c = Candidate::new(fname.clone());
                            c.kind = CompletionKind::Field;
                            c.ty = fsym.ty.clone();
                            c.detail = Some("two-way state field".into());
                            c.catalogue_id = Some("IS19");
                            out.push(c);
                        }
                    }
                } else {
                    for (name, sym) in model.visible(byte) {
                        if matches!(sym.kind, N::Var | N::Let | N::Parameter) {
                            let mut c = Candidate::new(name);
                            c.kind = CompletionKind::Variable;
                            c.ty = sym.ty.clone();
                            c.detail = Some("two-way binding source".into());
                            c.catalogue_id = Some("IS19");
                            out.push(c);
                        }
                    }
                }
                return;
            }
            // IS20: Capabilities inside `uses: [...]`
            CatalogueContext::Capability => {
                for &(cap, doc) in BUILTIN_CAPABILITIES {
                    let mut c = Candidate::new(cap);
                    c.kind = CompletionKind::Constant;
                    c.documentation = Some(doc.to_owned());
                    c.detail = Some("capability".into());
                    c.catalogue_id = Some("IS20");
                    out.push(c);
                }
                return;
            }
            // IS23: Binding contracts inside `expects { ... }`
            CatalogueContext::Contract => {
                for contract in &knowledge.contracts {
                    let mut c = Candidate::new(contract.name.clone());
                    c.kind = CompletionKind::Interface;
                    c.insert_text = Some(format!("{}: {}", contract.name, contract.component_kind));
                    c.detail = Some(format!("expects {}", contract.component_kind));
                    c.documentation = contract.doc.clone();
                    c.catalogue_id = Some("IS23");
                    out.push(c);
                }
                return;
            }
            // IS15: Exhaustive missing enum switch arms snippet
            CatalogueContext::SwitchArms {
                enum_name,
                existing,
            } => {
                if let Some(variants) = ws_index.enums.get(enum_name) {
                    let missing: Vec<&String> = variants
                        .iter()
                        .filter(|v| !existing.contains(v.as_str()))
                        .collect();
                    if !missing.is_empty() {
                        let snippet = missing
                            .iter()
                            .enumerate()
                            .map(|(i, v)| format!("{v} => ${{{}:_}},", i + 1))
                            .collect::<Vec<_>>()
                            .join("\n");
                        let mut all =
                            Candidate::new(format!("Fill {} missing arms", missing.len()));
                        all.kind = CompletionKind::Snippet;
                        all.insert_text = Some(snippet);
                        all.snippet = true;
                        all.required = true;
                        all.detail = Some(format!("enum {enum_name}"));
                        all.catalogue_id = Some("IS15");
                        out.push(all);
                        for v in missing {
                            let mut arm = Candidate::new((*v).clone());
                            arm.kind = CompletionKind::EnumMember;
                            arm.insert_text = Some(format!("{v} => ${{1:_}},"));
                            arm.snippet = true;
                            arm.detail = Some(format!("{enum_name}.{v}"));
                            arm.catalogue_id = Some("IS15");
                            out.push(arm);
                        }
                    }
                }
                return;
            }
            // IS13: Named arguments in function calls
            CatalogueContext::CallArg {
                callee,
                used,
                given,
            } => {
                let argument = |name: &str, ty: Option<&str>, default: Option<&str>| {
                    let mut c = Candidate::new(format!("{name}:"));
                    c.kind = CompletionKind::Variable;
                    c.insert_text = Some(format!("{name}: ${{1:}}"));
                    c.snippet = true;
                    c.detail = Some(match (ty, default) {
                        (Some(ty), Some(default)) => format!("{ty} = {default}"),
                        (Some(ty), None) => ty.to_owned(),
                        (None, Some(default)) => format!("= {default}"),
                        (None, None) => "named argument".to_owned(),
                    });
                    c.catalogue_id = Some("IS13");
                    c
                };
                if callee.starts_with("scenes.") && !used.contains("fade") {
                    let mut c = Candidate::new("fade:");
                    c.kind = CompletionKind::Variable;
                    c.insert_text = Some("fade: ${1:0s}".into());
                    c.snippet = true;
                    c.detail = Some("time".into());
                    c.documentation = Some("How long the change takes. `0s` is at once.".into());
                    c.catalogue_id = Some("IS13");
                    out.push(c);
                }
                if callee.starts_with("prefabs.") && !used.contains("at") {
                    let mut c = Candidate::new("at:");
                    c.kind = CompletionKind::Variable;
                    c.insert_text = Some("at: ${1:me.at}".into());
                    c.snippet = true;
                    c.detail = Some("place".into());
                    c.documentation = Some("Where the copy begins.".into());
                    c.catalogue_id = Some("IS13");
                    out.push(c);
                }
                let by_name = callee.starts_with("scenes.") || callee.starts_with("prefabs.");
                let open = |name: &str| !name.is_empty() && !used.contains(name);
                if let Some(params) = ws_index.functions.get(callee) {
                    let given = if by_name { 0 } else { *given };
                    for (name, ty, default) in params.iter().skip(given) {
                        if open(name) {
                            let mut c = argument(name, ty.as_deref(), default.as_deref());
                            c.required = by_name && default.is_none();
                            out.push(c);
                        }
                    }
                } else if let Some(params) = self
                    .source(path)
                    .ok()
                    .and_then(|file| self.named_parameters(file, byte))
                {
                    for (name, ty, default) in completion::parameters_of(&params).skip(*given) {
                        if open(name) {
                            out.push(argument(name, Some(ty).filter(|ty| !ty.is_empty()), default));
                        }
                    }
                }
                // What the library and the host have takes its values by their order alone.
            }
            CatalogueContext::Standard => {}
        }

        // Additional context-sensitive items that layer onto Standard Expression/Member/Field:

        // IS2: Bare enum members when expected type is a known enum.
        if let Some(exp) = expected.map(|t| t.trim_end_matches('?'))
            && let Some(variants) = ws_index.enums.get(exp)
        {
            let known = self
                .source(path)
                .map_or(Vec::new(), |file| self.enum_values(file, exp));
            for v in variants {
                let mut c = Candidate::new(v.clone());
                c.kind = CompletionKind::EnumMember;
                c.ty = Some(exp.to_owned());
                let doc = known.iter().find(|(name, _)| name == v);
                c.documentation = doc.and_then(|(_, doc)| doc.clone());
                c.detail = Some(format!("{exp}.{v}"));
                c.catalogue_id = Some("IS2");
                out.push(c);
            }
        }

        // IS6: Theme & recent colours when expected type is color or field looks like a colour.
        if expected == Some("color") || field_key.is_some_and(is_color_field_name) {
            let mut seen_colors = BTreeSet::new();
            for tc in &knowledge.theme_colors {
                if seen_colors.insert(tc.name.clone()) {
                    let mut c = Candidate::new(tc.name.clone());
                    c.kind = CompletionKind::Color;
                    c.ty = Some("color".into());
                    c.detail = Some(if tc.recent {
                        format!("{} (recent)", tc.hex)
                    } else {
                        tc.hex.clone()
                    });
                    c.catalogue_id = Some("IS6");
                    out.push(c);
                }
            }
            for (name, hex) in &ws_index.theme_colors {
                if seen_colors.insert(name.clone()) {
                    let mut c = Candidate::new(name.clone());
                    c.kind = CompletionKind::Color;
                    c.ty = Some("color".into());
                    c.detail = Some(hex.clone());
                    c.catalogue_id = Some("IS6");
                    out.push(c);
                }
            }
        }

        // IS24: Move timing values inside Move bodies (e.g. `cancel: |`).
        if field_owner == Some("Move")
            && matches!(
                field_key,
                Some("cancel" | "hitstop" | "window" | "active" | "recovery")
            )
        {
            for mv in &ws_index.moves {
                if let (Some(s), Some(a)) = (mv.startup, mv.active) {
                    let label = format!("{}fr", s + a - 1);
                    let mut c = Candidate::new(label);
                    c.kind = CompletionKind::Value;
                    c.detail = Some(format!(
                        "active window end of {} (startup {s}fr + active {a}fr)",
                        mv.name
                    ));
                    c.catalogue_id = Some("IS24");
                    out.push(c);
                }
            }
        }

        // IS10 & IS26: Component kinds and repeated style suggestions inside bodies.
        if context == Context::Field {
            let in_layout = ast.source().trim_start().starts_with("layout")
                || field_owner.is_some_and(|o| matches!(o, "stack" | "panel" | "grid" | "scroll"));
            if in_layout {
                for ck in effective_component_kinds(knowledge) {
                    let mut c = Candidate::new(ck.name.clone());
                    c.kind = CompletionKind::Class;
                    let snippet = if ck.required_fields.is_empty() {
                        format!("{} ${{1:name}} {{\n    ${{2:}}\n}}", ck.name)
                    } else {
                        let body = ck
                            .required_fields
                            .iter()
                            .enumerate()
                            .map(|(i, f)| format!("    {f}: ${{{}:}},", i + 2))
                            .collect::<Vec<_>>()
                            .join("\n");
                        format!("{} ${{1:name}} {{\n{body}\n}}", ck.name)
                    };
                    c.insert_text = Some(snippet);
                    c.snippet = true;
                    c.detail = Some("layout component".into());
                    c.documentation = ck.doc;
                    c.catalogue_id = Some("IS10");
                    out.push(c);
                }
            }
            // IS26: Repeated property bundles offered as existing styles or extract-style hint.
            for (style_name, props) in &ws_index.styles {
                if props.len() >= 2 {
                    let mut c = Candidate::new(format!(": {style_name}"));
                    c.kind = CompletionKind::Style;
                    c.detail = Some(format!("apply style ({})", props.join(", ")));
                    c.catalogue_id = Some("IS26");
                    out.push(c);
                }
            }
            for (bundle, count) in ws_index.repeated_bundles.iter().take(4) {
                let mut c = Candidate::new(format!("extract style ({})", bundle.join(", ")));
                c.kind = CompletionKind::Snippet;
                c.detail = Some(format!("repeated {count} times across workspace"));
                c.catalogue_id = Some("IS26");
                out.push(c);
            }
        }

        // Member completions: IS11 (host API), IS14 (implicit `it`), IS5 (`assets.`).
        if context == Context::Member {
            if let Some(recv) = receiver {
                // IS5: `assets.` generated namespace members.
                if recv == "assets" {
                    for asset in &knowledge.assets {
                        let ident = asset.path.split(['/', '.']).next().unwrap_or(&asset.path);
                        let mut c = Candidate::new(ident.to_owned());
                        c.kind = CompletionKind::File;
                        c.detail = Some(format!("asset namespace ({})", asset.path));
                        c.catalogue_id = Some("IS5");
                        out.push(c);
                    }
                }

                // IS11: Host API bindings matching receiver (`hex.`, `me.`, `core.`, `sys.`, etc.).
                for b in &all_bindings {
                    let matched_member = if b.owner.as_deref() == Some(recv) {
                        b.name.rsplit('.').next()
                    } else {
                        b.name.strip_prefix(&format!("{recv}."))
                    };
                    if let Some(member) = matched_member {
                        let label = member.split('.').next().unwrap_or(member);
                        let is_sub_ns = member.contains('.');
                        let mut c = Candidate::new(label.to_owned());
                        c.kind = if is_sub_ns {
                            CompletionKind::Module
                        } else {
                            CompletionKind::Function
                        };
                        c.ty = if is_sub_ns {
                            None
                        } else {
                            Some(b.result.clone())
                        };
                        let sig = b
                            .params
                            .iter()
                            .map(|(n, t)| format!("{n}: {t}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        c.detail = Some(if is_sub_ns {
                            format!("host module [{recv}.{label}]")
                        } else {
                            receiver::signature(&format!("({sig})"), &b.result)
                        });
                        c.documentation = b.doc.clone();
                        c.catalogue_id = Some("IS11");
                        out.push(c);
                    }
                }

                // IS14: Implicit `it` receiver inferred from `.filter(it.|)` / `.map(it.|)`.
                if recv == "it"
                    && let Some(elem_ty) = infer_implicit_it_type(ast, byte, model)
                {
                    let members = queries::shapes(&self.db, self.source(path).unwrap());
                    if let Some(fields) = members.get(elem_ty.trim_end_matches('?')) {
                        for (fname, fsym) in fields {
                            let mut c = Candidate::new(fname.clone());
                            c.kind = CompletionKind::Field;
                            c.ty = fsym.ty.clone();
                            c.detail = Some(format!("member of implicit it: {elem_ty}"));
                            c.catalogue_id = Some("IS14");
                            out.push(c);
                        }
                    }
                }

                // IS25 (WP-5.6): Untyped member completion from runtime-observed hidden classes,
                // ranked by occurrence frequency.
                for (member, count) in knowledge.telemetry.ranked_members(recv) {
                    let mut c = Candidate::new(member.to_owned());
                    c.kind = CompletionKind::Field;
                    c.detail = Some(format!("observed {count}x at runtime (IS25)"));
                    c.documentation = Some(format!(
                        "Seen {count} time(s) on `{recv}` in the attached debug session or recording."
                    ));
                    c.catalogue_id = Some("IS25");
                    out.push(c);
                }
            }
        }

        // IS12: Auto-import symbols from other workspace modules in Expression / Type context.
        if matches!(context, Context::Expression | Context::Type) {
            let visible = model.visible(byte);
            let insert_pos = import_insert_range(ast);
            for (name, (target_path, target_ns, kind)) in &ws_index.unimported {
                if visible.contains_key(name.as_str()) {
                    continue;
                }
                if context == Context::Type
                    && !matches!(
                        kind,
                        N::Shape | N::Class | N::Interface | N::Enum | N::Union
                    )
                {
                    continue;
                }
                let import_stmt = if let Some(ns) = target_ns {
                    format!("using {ns}.{name};\n")
                } else {
                    format!("import {{ {name} }} from \"{target_path}\";\n")
                };
                let mut c = Candidate::new(name.clone());
                c.kind = node_to_completion_kind(*kind);
                c.detail = Some(target_path.clone());
                c.documentation = Some(format!("Comes with `{}`.", import_stmt.trim()));
                c.additional_edits.push((insert_pos, import_stmt));
                c.catalogue_id = Some("IS12");
                out.push(c);
            }
        }
    }
}

fn merged_host_bindings(knowledge: &Knowledge) -> Vec<super::knowledge::HostBindingMeta> {
    let mut out = super::std_library::bindings().to_vec();
    out.extend(knowledge.host_bindings.iter().cloned());
    out
}

fn effective_component_kinds(knowledge: &Knowledge) -> Vec<super::knowledge::ComponentKindMeta> {
    if knowledge.component_kinds.is_empty() {
        default_component_kinds()
    } else {
        knowledge.component_kinds.clone()
    }
}

fn node_to_completion_kind(kind: N) -> CompletionKind {
    match kind {
        N::Function => CompletionKind::Function,
        N::Shape => CompletionKind::Struct,
        N::Class => CompletionKind::Class,
        N::Interface => CompletionKind::Interface,
        N::Enum => CompletionKind::Enum,
        N::Variant => CompletionKind::EnumMember,
        N::Field | N::Property => CompletionKind::Field,
        N::Style => CompletionKind::Style,
        N::Event => CompletionKind::Event,
        N::Const => CompletionKind::Constant,
        _ => CompletionKind::Variable,
    }
}

pub(super) fn extract_namespace(ast: &Ast) -> Option<String> {
    let src = ast.source();
    for &id in &ast.nodes[ast.root].children {
        let n = &ast.nodes[id];
        if n.kind == N::Namespace
            && let Some(&child) = n.children.first()
        {
            return ast.nodes[child].span.text(src).map(str::to_owned);
        }
    }
    None
}

fn extract_default_text(ast: &Ast, param_id: usize) -> Option<String> {
    let src = ast.source();
    let n = &ast.nodes[param_id];
    let text = n.span.text(src)?;
    let (_, rhs) = text.split_once('=')?;
    Some(rhs.trim().to_owned())
}

fn find_parent_binding_name(ast: &Ast, target: usize) -> Option<&str> {
    let src = ast.source();
    for n in &ast.nodes {
        if matches!(n.kind, N::Let | N::Var | N::Const | N::Property)
            && n.children.contains(&target)
            && let Some(name) = n.name.and_then(|s| s.text(src))
        {
            return Some(name);
        }
    }
    None
}

fn extract_move_info(ast: &Ast, body: usize, name: String) -> MoveInfo {
    let src = ast.source();
    let mut info = MoveInfo {
        name,
        input: None,
        startup: None,
        active: None,
        recovery: None,
        on_block: None,
    };
    for &c in &ast.nodes[body].children {
        let prop = &ast.nodes[c];
        if prop.kind != N::Property {
            continue;
        }
        let Some(key) = prop.name.and_then(|s| s.text(src)) else {
            continue;
        };
        let Some(&val_node) = prop.children.last() else {
            continue;
        };
        let Some(raw) = ast.nodes[val_node].span.text(src) else {
            continue;
        };
        match key {
            "input" => {
                if let Some(s) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                    info.input = Some(s.to_owned());
                }
            }
            "startup" => info.startup = parse_frame_int(raw),
            "active" => info.active = parse_frame_int(raw),
            "recovery" => info.recovery = parse_frame_int(raw),
            "on_block" => info.on_block = parse_frame_int(raw),
            _ => {}
        }
    }
    info
}

fn parse_frame_int(raw: &str) -> Option<i64> {
    raw.trim()
        .strip_suffix("fr")
        .unwrap_or(raw.trim())
        .replace('_', "")
        .parse::<i64>()
        .ok()
}

fn looks_like_color_literal(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with("0x") && matches!(t.len(), 8 | 10))
        || (t.starts_with("\"#") && t.ends_with('"') && matches!(t.len(), 6 | 7 | 9 | 11))
        || t.starts_with("color(")
        || t.starts_with("oklch(")
}

fn is_color_field_name(name: &str) -> bool {
    matches!(
        name,
        "color" | "colour" | "accent" | "background" | "foreground" | "tint" | "fill" | "border"
    ) || name.ends_with("_color")
        || name.ends_with("_bg")
        || name.ends_with("_fg")
}

fn find_preceding_number_end(text: &str, byte: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = byte;
    while i > 0 && (bytes[i - 1].is_ascii_alphabetic() || bytes[i - 1] == b'%') {
        i -= 1;
    }
    if i == 0 || !bytes[i - 1].is_ascii_digit() {
        return None;
    }
    let mut j = i;
    while j > 0 && (bytes[j - 1].is_ascii_digit() || bytes[j - 1] == b'_' || bytes[j - 1] == b'.') {
        j -= 1;
    }
    if j > 0 && (bytes[j - 1].is_ascii_alphabetic() || bytes[j - 1] == b'_') {
        return None;
    }
    Some(i)
}

/// The type of what is declared with the number that ends at `end` as its value, as in `speed: f32 = 180`.
fn declared_type(text: &str, end: usize) -> Option<String> {
    let number = |c: char| c.is_ascii_digit() || matches!(c, '.' | '_' | '-');
    let before = text[..end].trim_end_matches(number).trim_end().strip_suffix('=')?.trim_end();
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '?');
    let name = before.trim_end_matches(word);
    name.trim_end().ends_with(':').then(|| before[name.len()..].to_owned())
}

fn infer_unit_family(ty: Option<&str>, field_name: Option<&str>) -> Option<&'static str> {
    match ty.map(|t| t.trim_end_matches('?')) {
        Some("px" | "length" | "size") => return Some("length"),
        Some("frames" | "fr" | "duration" | "ms" | "s") => return Some("time"),
        Some("angle" | "deg") => return Some("angle"),
        _ => {}
    }
    match field_name {
        Some("width" | "height" | "spacing" | "padding" | "margin" | "radius" | "gap" | "size") => {
            Some("length")
        }
        Some("startup" | "active" | "recovery" | "window" | "delay" | "duration" | "hitstop") => {
            Some("time")
        }
        Some("angle" | "rotation") => Some("angle"),
        _ => None,
    }
}

fn file_stem_namespace(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".hor").unwrap_or(file)
}

fn collect_switch_arms(body: &str) -> BTreeSet<String> {
    let mut arms = BTreeSet::new();
    // Several cases may stand in front of one arrow, `calm, happy => 1`.
    let mut before = vec![];
    for segment in body.split(',') {
        let (cases, arrow) = match segment.split_once("=>") {
            Some((cases, _)) => (cases, true),
            None => (segment, false),
        };
        before.extend(cases.split_whitespace().next().filter(|word| *word != "_").map(str::to_owned));
        match arrow {
            true => arms.extend(before.drain(..)),
            // What stands behind an arrow and holds commas isn't a case.
            false if cases.trim().contains(|c: char| !(c.is_alphanumeric() || c == '_')) => before.clear(),
            false => {}
        }
    }
    arms
}

fn detect_call_arg_context(trimmed: &str) -> Option<(String, BTreeSet<String>, usize)> {
    let bytes = trimmed.as_bytes();
    let mut depth = 0i32;
    let mut open = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b')' => depth += 1,
            b'(' => {
                if depth == 0 {
                    open = Some(i);
                    break;
                }
                depth -= 1;
            }
            b'{' | b'}' | b';' if depth == 0 => return None,
            _ => {}
        }
    }
    let open = open?;
    let before = trimmed[..open].trim_end();
    let callee_start = before
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))
        .map_or(0, |i| i + 1);
    let callee = &before[callee_start..];
    if callee.is_empty() || matches!(callee, "if" | "for" | "while" | "func" | "match") {
        return None;
    }
    let inside = &trimmed[open + 1..];
    let (mut used, mut given) = (BTreeSet::new(), 0);
    let mut depth = 0i32;
    let mut parts = inside.split(|c: char| {
        depth += match c {
            '(' | '[' | '{' => 1,
            ')' | ']' | '}' => -1,
            _ => 0,
        };
        c == ',' && depth == 0
    });
    // What stands behind the last comma is the argument at the caret.
    parts.next_back();
    for part in parts {
        let name = part.split_once(':').map(|(name, _)| name.trim());
        match name.filter(|name| name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')) {
            Some(name) => _ = used.insert(name.to_owned()),
            None => given += 1,
        }
    }
    let callee = match scene_given(callee, inside) {
        Some(scene) => scene.to_owned(),
        None => callee.to_owned(),
    };
    Some((callee, used, given))
}

/// The scene in `change_scene(scenes.cave, …)` and the prefab in `spawn(prefabs.bolt, …)`, behind which stand the
/// parameters of the behaviours that are written `for` it. `inside` is what is written behind the bracket. One that
/// isn't named there is `scenes.` or `prefabs.`.
pub(super) fn scene_given<'a>(callee: &str, inside: &'a str) -> Option<&'a str> {
    let root = match callee {
        "change_scene" => "scenes.",
        "spawn" => "prefabs.",
        _ => return None,
    };
    let (target, _) = inside.split_once(',')?;
    Some(
        Some(target.trim())
            .filter(|target| target.starts_with(root))
            .unwrap_or(root),
    )
}

fn infer_implicit_it_type(ast: &Ast, byte: usize, model: &Model) -> Option<String> {
    let text = &ast.source()[..byte];
    let open = text.rfind('(')?;
    let before = text[..open].trim_end();
    let dot = before.rfind('.')?;
    let method = before[dot + 1..].trim();
    if !matches!(
        method,
        "filter" | "map" | "find" | "any" | "all" | "each" | "sort_by" | "flat_map"
    ) {
        return None;
    }
    let recv_text = before[..dot].trim_end();
    let recv_name = recv_text
        .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()?;
    let visible = model.visible(byte);
    let sym = visible.get(recv_name)?;
    let ty = sym.ty.as_deref()?;
    let inner = ty
        .strip_prefix("list<")
        .and_then(|s| s.strip_suffix('>'))
        .or_else(|| {
            ty.strip_prefix("map<")
                .and_then(|s| s.strip_suffix('>'))
                .and_then(|s| s.split_once(',').map(|(_, v)| v.trim()))
        })?;
    Some(inner.to_owned())
}

fn import_insert_range(ast: &Ast) -> Range {
    let src = ast.source();
    let mut line = 0usize;
    for &id in &ast.nodes[ast.root].children {
        let n = &ast.nodes[id];
        if matches!(n.kind, N::Namespace | N::Import | N::Using | N::Header) {
            line = src[..n.span.end].matches('\n').count() + 1;
        }
    }
    Range {
        start: Position::new(line, 0),
        end: Position::new(line, 0),
    }
}
