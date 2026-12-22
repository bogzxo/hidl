//! Safe static layout previews for Hex (WP-3.9).
//!
//! A preview is the layout as Hex should draw it beside the code: styles applied, localisation
//! keys and theme colours looked up, `@preview { ... }` sample data (SD46) bound into `for`
//! repeats, and the stand-in items of includes and templates filled the way Hex's designer
//! fills them (at most [`MAX_PREVIEW_ITEMS`] items, templates nested [`MAX_TEMPLATE_NESTING`]
//! deep). Nothing is executed: no host bindings, no effects, no file system access. Values that
//! need running stay [`DesignValue::Expression`] and are flagged `dynamic`; sample data is never
//! invented.
use super::{
    Analysis, Range, Result, RgbaColor,
    design::{
        DesignNode, DesignProperty, DesignTree, DesignValue, PropertyKind, is_color_property,
        parse_color,
    },
};
use std::collections::BTreeMap;

/// Most stand-in items shown for one template, as in Hex's designer.
pub const MAX_PREVIEW_ITEMS: usize = 64;
/// How deep templates inside template items are filled, as in Hex's designer.
pub const MAX_TEMPLATE_NESTING: usize = 2;
/// Most nodes in one preview. Further nodes set [`Preview::truncated`].
pub const MAX_PREVIEW_NODES: usize = 50_000;
/// Deepest include chain followed.
pub const MAX_INCLUDE_DEPTH: usize = 16;
/// Deepest chain of styles spreading other styles.
pub const MAX_STYLE_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewOptions {
    /// Items per template and per sampled `for`, capped at [`MAX_PREVIEW_ITEMS`].
    pub max_items: usize,
    /// Template nesting, capped at [`MAX_TEMPLATE_NESTING`].
    pub template_nesting: usize,
    /// Bind `@preview` sample data. Off shows every repeat once, unbound.
    pub samples: bool,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        Self {
            max_items: MAX_PREVIEW_ITEMS,
            template_nesting: MAX_TEMPLATE_NESTING,
            samples: true,
        }
    }
}

/// Where a preview node comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewOrigin {
    /// A component of the previewed document.
    Document,
    /// The content of an `include` component's file.
    Include,
    /// A stand-in item made from a container's `template`.
    Template,
    /// One item of a `for` repeat bound to `@preview` sample data.
    Repeat,
}

impl PreviewOrigin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Include => "include",
            Self::Template => "template",
            Self::Repeat => "repeat",
        }
    }
}

/// Which layer an effective property value comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewLayer {
    /// Written on the component.
    Own,
    /// From the named style (`: style` or `...style`).
    Style(String),
    /// Substituted from `@preview` sample data or a sampled repeat.
    Sample,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewAsset {
    pub path: String,
    /// Kind from the host's asset index, when the path is indexed.
    pub kind: Option<String>,
    pub indexed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewProperty {
    pub name: String,
    pub kind: PropertyKind,
    /// The value after sample substitution; otherwise as written.
    pub value: DesignValue,
    pub layer: PreviewLayer,
    /// Only known by running the layout; Hex shows the source instead of a value.
    pub dynamic: bool,
    /// A localisation key's text in the current locale.
    pub text: Option<String>,
    /// A colour literal or a theme colour by name.
    pub color: Option<RgbaColor>,
    pub asset: Option<PreviewAsset>,
    pub warning: Option<String>,
    /// Where the value was written: file and range.
    pub file: String,
    pub range: Range,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewNode {
    /// The component's design-tree id when it belongs to the previewed document (designer
    /// selection and edits); `None` for content of other files.
    pub id: Option<String>,
    /// File and design-tree id of the component the node was made from.
    pub file: String,
    pub source_id: String,
    pub range: Range,
    pub origin: PreviewOrigin,
    /// Index of a template or repeat item.
    pub item: Option<usize>,
    /// Intro delay of a template item: item index times the container's `stagger`, in seconds.
    pub delay: Option<f64>,
    /// Shown, not edited: include content, template items, and repeat items after the first.
    pub stand_in: bool,
    pub kind: String,
    pub name: Option<String>,
    pub style: Option<String>,
    pub slot: Option<String>,
    pub conditional: bool,
    pub properties: Vec<PreviewProperty>,
    pub handlers: Vec<String>,
    pub children: Vec<PreviewNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewProblem {
    pub code: &'static str,
    pub file: String,
    pub range: Option<Range>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub path: String,
    pub is_layout: bool,
    pub has_errors: bool,
    pub roots: Vec<PreviewNode>,
    pub problems: Vec<PreviewProblem>,
    /// Every workspace file the preview read, the previewed one first.
    pub files: Vec<String>,
    pub truncated: bool,
}

type Scope = Vec<(String, DesignValue)>;

struct Builder<'a> {
    analysis: &'a Analysis,
    options: PreviewOptions,
    styles: BTreeMap<String, (String, Vec<DesignProperty>)>,
    locales: BTreeMap<String, String>,
    theme: BTreeMap<String, RgbaColor>,
    trees: BTreeMap<String, Option<DesignTree>>,
    files: Vec<String>,
    problems: Vec<PreviewProblem>,
    includes: Vec<String>,
    count: usize,
    truncated: bool,
}

impl Analysis {
    /// Static preview of a workspace file's layout (Hex's `hidl/preview`).
    pub fn preview(&self, path: &str, options: PreviewOptions) -> Result<Preview> {
        let tree = self.design_tree(path)?;
        let options = PreviewOptions {
            max_items: options.max_items.min(MAX_PREVIEW_ITEMS),
            template_nesting: options.template_nesting.min(MAX_TEMPLATE_NESTING),
            samples: options.samples,
        };
        let mut b = Builder::new(self, path, options);
        b.trees.insert(path.to_owned(), Some(tree.clone()));
        b.files.push(path.to_owned());
        if tree.has_errors {
            b.problems.push(PreviewProblem {
                code: "syntax",
                file: path.to_owned(),
                range: None,
                message: "The file has syntax errors; the preview shows what could be read".into(),
            });
        }
        b.includes.push(path.to_owned());
        let roots = tree
            .roots
            .iter()
            .filter_map(|r| {
                b.node(
                    path,
                    r,
                    true,
                    PreviewOrigin::Document,
                    None,
                    false,
                    &Scope::new(),
                    0,
                )
            })
            .collect();
        Ok(Preview {
            path: path.to_owned(),
            is_layout: tree.is_layout,
            has_errors: tree.has_errors,
            roots,
            problems: b.problems,
            files: b.files,
            truncated: b.truncated,
        })
    }
}

impl<'a> Builder<'a> {
    fn new(analysis: &'a Analysis, path: &str, options: PreviewOptions) -> Self {
        let index = analysis.workspace_index(path);
        let mut theme = BTreeMap::new();
        for (name, literal) in &index.theme_colors {
            if let Some(c) = parse_color(literal) {
                theme.insert(name.clone(), c);
            }
        }
        for tc in &analysis.knowledge().theme_colors {
            if let Some(c) = parse_color(&tc.hex) {
                theme.insert(tc.name.clone(), c);
            }
        }
        let mut styles = BTreeMap::new();
        // The previewed file's own styles win over same-named styles elsewhere.
        let mut paths = analysis.file_paths();
        paths.retain(|p| p != path);
        paths.push(path.to_owned());
        for p in paths {
            let Ok(text) = analysis.text(&p) else {
                continue;
            };
            if !text.contains("style") {
                continue;
            }
            if let Ok(tree) = analysis.design_tree(&p) {
                for s in tree.styles {
                    styles.insert(s.name, (p.clone(), s.properties));
                }
            }
        }
        Self {
            analysis,
            options,
            styles,
            locales: index.locales,
            theme,
            trees: BTreeMap::new(),
            files: vec![],
            problems: vec![],
            includes: vec![],
            count: 0,
            truncated: false,
        }
    }

    fn problem(&mut self, code: &'static str, file: &str, range: Option<Range>, message: String) {
        if self.problems.len() < 1_000 {
            self.problems.push(PreviewProblem {
                code,
                file: file.to_owned(),
                range,
                message,
            });
        }
    }

    fn tree(&mut self, path: &str) -> Option<DesignTree> {
        if let Some(t) = self.trees.get(path) {
            return t.clone();
        }
        let tree = self.analysis.design_tree(path).ok();
        if tree.is_some() && !self.files.iter().any(|f| f == path) {
            self.files.push(path.to_owned());
        }
        self.trees.insert(path.to_owned(), tree.clone());
        tree
    }

    #[allow(clippy::too_many_arguments)]
    fn node(
        &mut self,
        file: &str,
        n: &DesignNode,
        editable: bool,
        origin: PreviewOrigin,
        item: Option<usize>,
        stand_in: bool,
        scope: &Scope,
        template_depth: usize,
    ) -> Option<PreviewNode> {
        if self.count >= MAX_PREVIEW_NODES {
            self.truncated = true;
            return None;
        }
        self.count += 1;
        let mut scope = scope.clone();
        if self.options.samples {
            scope.extend(n.preview.iter().cloned());
        }
        let properties = self.properties(file, n, &scope);
        let mut node = PreviewNode {
            id: editable.then(|| n.id.clone()),
            file: file.to_owned(),
            source_id: n.id.clone(),
            range: n.range,
            origin,
            item,
            delay: None,
            stand_in,
            kind: n.kind.clone(),
            name: n.name.clone(),
            style: n.style.clone(),
            slot: n.slot.clone(),
            conditional: n.condition.is_some(),
            properties,
            handlers: n.handlers.clone(),
            children: vec![],
        };
        for child in &n.children {
            self.child(
                file,
                child,
                editable,
                stand_in,
                &scope,
                template_depth,
                &mut node.children,
            );
        }
        let last = n.kind.rsplit('.').next().unwrap_or(&n.kind);
        if last == "include" {
            // What an include's file fills from its own templates is filled one level in, as Hex does.
            if let Some(children) = self.include_children(file, &node, template_depth.max(1)) {
                node.children.extend(children);
            }
        } else if template_depth < self.options.template_nesting
            && let Some(items) = self.template(file, &node, template_depth)
        {
            node.children.extend(items);
        }
        Some(node)
    }

    #[allow(clippy::too_many_arguments)]
    fn child(
        &mut self,
        file: &str,
        child: &DesignNode,
        editable: bool,
        stand_in: bool,
        scope: &Scope,
        template_depth: usize,
        out: &mut Vec<PreviewNode>,
    ) {
        if let Some(condition) = &child.condition {
            let known = scope
                .iter()
                .rev()
                .find(|(k, _)| *k == condition.source)
                .and_then(|(_, v)| match v {
                    DesignValue::Bool(b) => Some(*b),
                    _ => None,
                });
            let shown = match known {
                Some(b) => b != condition.negated,
                None => !condition.negated,
            };
            if !shown {
                return;
            }
        }
        if let Some(repeat) = &child.repeat {
            let items = if self.options.samples {
                lookup(scope, &repeat.iterable).and_then(|v| match v {
                    DesignValue::List(items) => Some(items),
                    _ => None,
                })
            } else {
                None
            };
            if let Some(items) = items {
                let total = items.len();
                for (i, value) in items.into_iter().take(self.options.max_items).enumerate() {
                    let mut inner = scope.clone();
                    inner.push((repeat.variable.clone(), value));
                    if let Some(index) = &repeat.index {
                        inner.push((index.clone(), DesignValue::Int(i as i64)));
                    }
                    if let Some(node) = self.node(
                        file,
                        child,
                        editable && i == 0,
                        PreviewOrigin::Repeat,
                        Some(i),
                        stand_in || i > 0,
                        &inner,
                        template_depth,
                    ) {
                        out.push(node);
                    }
                }
                if total > self.options.max_items {
                    self.problem(
                        "item-limit",
                        file,
                        Some(repeat.range),
                        format!("Showing {} of {total} sample items", self.options.max_items),
                    );
                }
                return;
            }
        }
        let origin = if child.repeat.is_some() {
            PreviewOrigin::Repeat
        } else {
            PreviewOrigin::Document
        };
        if let Some(node) = self.node(
            file,
            child,
            editable,
            origin,
            None,
            stand_in,
            scope,
            template_depth,
        ) {
            out.push(node);
        }
    }

    fn include_children(
        &mut self,
        file: &str,
        node: &PreviewNode,
        template_depth: usize,
    ) -> Option<Vec<PreviewNode>> {
        let target = text_property(node, "file")?;
        let Some(path) = relative_path(file, &target) else {
            self.problem(
                "missing-file",
                file,
                Some(node.range),
                format!("The included '{target}' is outside the workspace"),
            );
            return None;
        };
        if self.includes.iter().any(|p| *p == path) {
            self.problem(
                "include-cycle",
                file,
                Some(node.range),
                format!("'{target}' includes itself"),
            );
            return None;
        }
        if self.includes.len() > MAX_INCLUDE_DEPTH {
            self.problem(
                "include-depth",
                file,
                Some(node.range),
                "Includes nest too deeply".into(),
            );
            return None;
        }
        let Some(tree) = self.tree(&path) else {
            self.problem(
                "missing-file",
                file,
                Some(node.range),
                format!("The included '{target}' isn't next to the layout"),
            );
            return None;
        };
        self.includes.push(path.clone());
        let mut out = vec![];
        for r in &tree.roots {
            if let Some(n) = self.node(
                &path,
                r,
                false,
                PreviewOrigin::Include,
                None,
                true,
                &Scope::new(),
                template_depth,
            ) {
                out.push(n);
            }
        }
        self.includes.pop();
        Some(out)
    }

    fn template(
        &mut self,
        file: &str,
        node: &PreviewNode,
        template_depth: usize,
    ) -> Option<Vec<PreviewNode>> {
        let target = text_property(node, "template")?;
        let count = match node
            .properties
            .iter()
            .rev()
            .find(|p| p.name == "preview_count")
            .map(|p| &p.value)
        {
            Some(DesignValue::Int(n)) if *n > 0 => *n as usize,
            Some(DesignValue::Float(f)) if *f >= 1.0 => *f as usize,
            _ => return None,
        };
        let stagger = match node
            .properties
            .iter()
            .rev()
            .find(|p| p.name == "stagger")
            .map(|p| &p.value)
        {
            Some(DesignValue::Int(n)) => (*n).max(0) as f64,
            Some(DesignValue::Float(f)) => f.max(0.0),
            Some(DesignValue::Measure { value, unit, .. }) => match unit.as_str() {
                "s" => value.max(0.0),
                "ms" => value.max(0.0) / 1000.0,
                _ => 0.0,
            },
            _ => 0.0,
        };
        let Some(path) = relative_path(file, &target) else {
            self.problem(
                "missing-file",
                file,
                Some(node.range),
                format!("The template '{target}' is outside the workspace"),
            );
            return None;
        };
        if self.includes.iter().any(|p| *p == path) {
            self.problem(
                "include-cycle",
                file,
                Some(node.range),
                format!("The template '{target}' names itself"),
            );
            return None;
        }
        let Some(tree) = self.tree(&path) else {
            self.problem(
                "missing-file",
                file,
                Some(node.range),
                format!("The template '{target}' isn't next to the layout"),
            );
            return None;
        };
        let shown = count.min(self.options.max_items);
        self.includes.push(path.clone());
        let mut out = vec![];
        for i in 0..shown {
            for r in &tree.roots {
                if let Some(mut n) = self.node(
                    &path,
                    r,
                    false,
                    PreviewOrigin::Template,
                    Some(i),
                    true,
                    &Scope::new(),
                    template_depth + 1,
                ) {
                    n.delay = Some(i as f64 * stagger);
                    out.push(n);
                }
            }
        }
        self.includes.pop();
        Some(out)
    }

    fn style_props(
        &mut self,
        file: &str,
        name: &str,
        depth: usize,
        range: Range,
        out: &mut Vec<(DesignProperty, String, PreviewLayer)>,
    ) {
        if depth > MAX_STYLE_DEPTH {
            self.problem(
                "style-cycle",
                file,
                Some(range),
                format!("Style '{name}' spreads styles too deeply"),
            );
            return;
        }
        let Some((style_file, props)) = self.styles.get(name).cloned() else {
            self.problem(
                "unknown-style",
                file,
                Some(range),
                format!("No style named '{name}'"),
            );
            return;
        };
        for p in props {
            if p.kind == PropertyKind::Spread
                && let DesignValue::Expression(e) = &p.value
                && self.styles.contains_key(e.as_str())
            {
                let inner = e.clone();
                self.style_props(&style_file, &inner, depth + 1, p.range, out);
                continue;
            }
            out.push((p, style_file.clone(), PreviewLayer::Style(name.to_owned())));
        }
    }

    fn properties(&mut self, file: &str, n: &DesignNode, scope: &Scope) -> Vec<PreviewProperty> {
        let mut layered: Vec<(DesignProperty, String, PreviewLayer)> = vec![];
        if let Some(style) = &n.style {
            self.style_props(
                file,
                style,
                0,
                n.style_range.unwrap_or(n.range),
                &mut layered,
            );
        }
        for p in &n.properties {
            if p.kind == PropertyKind::Spread
                && let DesignValue::Expression(e) = &p.value
                && self.styles.contains_key(e.as_str())
            {
                let name = e.clone();
                self.style_props(file, &name, 0, p.range, &mut layered);
                continue;
            }
            layered.push((p.clone(), file.to_owned(), PreviewLayer::Own));
        }
        let mut out: Vec<PreviewProperty> = vec![];
        for (p, from, layer) in layered {
            let resolved = self.resolve(&from, &p, layer, scope);
            if resolved.kind != PropertyKind::Spread
                && let Some(existing) = out
                    .iter_mut()
                    .find(|e| e.name == resolved.name && e.kind != PropertyKind::Spread)
            {
                *existing = resolved;
            } else {
                out.push(resolved);
            }
        }
        out
    }

    fn resolve(
        &mut self,
        file: &str,
        p: &DesignProperty,
        layer: PreviewLayer,
        scope: &Scope,
    ) -> PreviewProperty {
        let mut layer = layer;
        let mut value = p.value.clone();
        if p.kind == PropertyKind::Field
            && let Some(bound) = substitute(&value, scope)
        {
            value = bound;
            layer = PreviewLayer::Sample;
        }
        let mut out = PreviewProperty {
            name: p.name.clone(),
            kind: p.kind,
            dynamic: matches!(
                p.kind,
                PropertyKind::Computed | PropertyKind::Binding | PropertyKind::Spread
            ) || value.is_dynamic(),
            value,
            layer,
            text: None,
            color: None,
            asset: None,
            warning: None,
            file: file.to_owned(),
            range: p.range,
        };
        match &out.value {
            DesignValue::Locale { key, relative, .. } => {
                let full = if *relative {
                    format!("{}.{key}", file_stem(file))
                } else {
                    key.clone()
                };
                let analysis = self.analysis;
                let knowledge = analysis.knowledge().locales.get(&full);
                let text = knowledge
                    .map(|e| e.text.clone())
                    .or_else(|| self.locales.get(&full).cloned())
                    .or_else(|| {
                        full.rsplit('.')
                            .next()
                            .and_then(|leaf| self.locales.get(leaf).cloned())
                    });
                match &text {
                    None => {
                        out.warning = Some(format!("No text for '{full}' in the current locale"));
                        self.problem(
                            "missing-locale",
                            file,
                            Some(p.range),
                            format!("No text for '{full}'"),
                        );
                    }
                    Some(t) => {
                        if let Some(max) = knowledge.and_then(|e| e.max_width)
                            && t.chars().count() > max
                        {
                            out.warning = Some(format!(
                                "'{full}' is {} characters, wider than {max}",
                                t.chars().count()
                            ));
                        }
                    }
                }
                out.text = text;
            }
            DesignValue::Color { color, .. } => out.color = Some(*color),
            DesignValue::Word(w) | DesignValue::Path(w) if is_color_property(&p.name) => {
                let leaf = w.rsplit('.').next().unwrap_or(w);
                if let Some(c) = self.theme.get(w.as_str()).or_else(|| self.theme.get(leaf)) {
                    out.color = Some(*c);
                    out.dynamic = false;
                }
            }
            DesignValue::Text(t) if is_color_property(&p.name) => out.color = parse_color(t),
            DesignValue::Asset(path) => {
                let indexed = self
                    .analysis
                    .knowledge()
                    .assets
                    .iter()
                    .find(|a| a.path == *path);
                out.asset = Some(PreviewAsset {
                    path: path.clone(),
                    kind: indexed.map(|a| a.kind.clone()),
                    indexed: indexed.is_some(),
                });
            }
            _ => {}
        }
        out
    }
}

/// The value bound to a name or a dotted path in sample scope.
fn lookup(scope: &Scope, path: &str) -> Option<DesignValue> {
    let mut parts = path.split('.');
    let head = parts.next()?;
    let mut value = scope.iter().rev().find(|(k, _)| k == head)?.1.clone();
    for field in parts {
        value = match value {
            DesignValue::Object(entries) => entries.into_iter().rev().find(|(k, _)| k == field)?.1,
            _ => return None,
        };
    }
    Some(value)
}

fn substitute(value: &DesignValue, scope: &Scope) -> Option<DesignValue> {
    if scope.is_empty() {
        return None;
    }
    match value {
        DesignValue::Word(w) | DesignValue::Path(w) => lookup(scope, w),
        DesignValue::Expression(e) => lookup(scope, e.trim()),
        DesignValue::Tuple(items) | DesignValue::List(items) => {
            let mut changed = false;
            let replaced: Vec<DesignValue> = items
                .iter()
                .map(|v| match substitute(v, scope) {
                    Some(s) => {
                        changed = true;
                        s
                    }
                    None => v.clone(),
                })
                .collect();
            changed.then(|| match value {
                DesignValue::Tuple(_) => DesignValue::Tuple(replaced),
                _ => DesignValue::List(replaced),
            })
        }
        _ => None,
    }
}

fn text_property(node: &PreviewNode, name: &str) -> Option<String> {
    match &node.properties.iter().rev().find(|p| p.name == name)?.value {
        DesignValue::Text(t) if !t.is_empty() => Some(t.clone()),
        _ => None,
    }
}

fn file_stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".hor").unwrap_or(file)
}

/// Resolve `target` next to the virtual path `from`, rejecting paths that leave the workspace.
pub(crate) fn relative_path(from: &str, target: &str) -> Option<String> {
    let target = target.replace('\\', "/");
    if target.starts_with('/') || target.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    (!joined.is_empty()).then_some(joined)
}
