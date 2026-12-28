//! Comment-preserving designer write-back for Hex (WP-3.9).
//!
//! Hex's designer sends structural operations against the document version it shows. Each one
//! becomes minimal text changes on the current source: a value is replaced in place; a new entry
//! goes on its own line with the surrounding indentation and comma style; a removed entry takes
//! its own leading comments, annotations and same-line comment with it; a moved entry carries
//! them to where it lands. No other byte of the file changes, so every other comment survives.
//!
//! Operations apply in order, each against the text the previous one produced, so the component
//! ids an operation names are those of the tree after the operations before it. The result is a
//! single LSP text edit over the smallest changed region of the original text, and it is refused
//! unless the edited text still parses.
use super::{
    Analysis, TextEdit,
    design::{
        DesignNode, DesignTree, DesignValue, LineIndex, PropertyKind, design_tree_of, is_ident,
        is_path, leading_comments, line_tail,
    },
};
use hidl_syntax::Span;

/// One structural designer change.
#[derive(Clone, Debug, PartialEq)]
pub enum DesignerOp {
    /// Set a field, replacing its value in place or adding it after the component's other
    /// properties.
    SetProperty {
        node: String,
        name: String,
        value: DesignValue,
    },
    RemoveProperty {
        node: String,
        name: String,
    },
    /// Add a component under `parent` before its child at `index` (`None` appends). An empty
    /// `parent` adds the root of a layout that has none.
    InsertComponent {
        parent: String,
        index: Option<usize>,
        kind: String,
        name: Option<String>,
        style: Option<String>,
        properties: Vec<(String, DesignValue)>,
    },
    RemoveComponent {
        node: String,
    },
    /// Move a component, with its comments and annotations, under `parent` before the child at
    /// `index` (counted without the moved component; `None` appends).
    MoveComponent {
        node: String,
        parent: String,
        index: Option<usize>,
    },
    /// Rename a component; `None` removes its name.
    RenameComponent {
        node: String,
        name: Option<String>,
    },
    /// Set the component's `: style`; `None` removes it.
    SetStyle {
        node: String,
        style: Option<String>,
    },
    /// Add components written as code, with everything in them, under `parent` before its child at
    /// `index` (`None` appends). A name that is taken gets a number behind it.
    InsertCode {
        parent: String,
        index: Option<usize>,
        code: String,
    },
    /// Put components that are in the same one into a new one, in the place of the first.
    WrapComponents {
        nodes: Vec<String>,
        kind: String,
        name: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesignerErrorKind {
    /// The document is not in the workspace.
    Document,
    /// The document has syntax errors; designer edits need code that parses.
    SyntaxErrors,
    UnknownNode,
    UnknownProperty,
    InvalidValue,
    InvalidName,
    DuplicateName,
    InvalidMove,
    /// The change has to be made in the code (computed or bound values, conditional components,
    /// slot components, the root component).
    Unsupported,
    /// The change would leave text that does not parse; nothing was applied.
    SyntaxBroken,
}

impl DesignerErrorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::SyntaxErrors => "syntaxErrors",
            Self::UnknownNode => "unknownNode",
            Self::UnknownProperty => "unknownProperty",
            Self::InvalidValue => "invalidValue",
            Self::InvalidName => "invalidName",
            Self::DuplicateName => "duplicateName",
            Self::InvalidMove => "invalidMove",
            Self::Unsupported => "unsupported",
            Self::SyntaxBroken => "syntaxBroken",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesignerError {
    pub kind: DesignerErrorKind,
    /// Index of the failing operation.
    pub operation: Option<usize>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesignerResult {
    /// At most one edit, in the original text's coordinates.
    pub edits: Vec<TextEdit>,
    /// The whole edited text.
    pub text: String,
    /// Per operation, the id of the component it touched in the text right after it, `None`
    /// for a removal.
    pub nodes: Vec<Option<String>>,
    pub changed: bool,
}

type Fail = (DesignerErrorKind, String);

impl Analysis {
    /// Turn designer operations on a workspace file into a versionable text edit.
    pub fn designer_edits(
        &self,
        path: &str,
        ops: &[DesignerOp],
    ) -> Result<DesignerResult, DesignerError> {
        let text = self.text(path).map_err(|e| DesignerError {
            kind: DesignerErrorKind::Document,
            operation: None,
            message: format!("{path}: {e:?}"),
        })?;
        apply_designer_ops(path, text, ops)
    }
}

/// Apply designer operations to any text.
pub fn apply_designer_ops(
    path: &str,
    text: &str,
    ops: &[DesignerOp],
) -> Result<DesignerResult, DesignerError> {
    let parsed = hidl_syntax::parse(text, hidl_syntax::ParseOptions::default());
    if let Some(e) = parsed.errors.first() {
        return Err(DesignerError {
            kind: DesignerErrorKind::SyntaxErrors,
            operation: None,
            message: format!(
                "{path}: fix {} {} first ({} syntax errors)",
                e.code,
                e.message,
                parsed.errors.len()
            ),
        });
    }
    let mut current = text.to_owned();
    let mut nodes = Vec::with_capacity(ops.len());
    for (i, op) in ops.iter().enumerate() {
        let fail = |(kind, message): Fail| DesignerError {
            kind,
            operation: Some(i),
            message,
        };
        let (next, id) = apply_one(&current, op).map_err(fail)?;
        let check = hidl_syntax::parse(&next, hidl_syntax::ParseOptions::default());
        if let Some(e) = check.errors.first() {
            return Err(fail((
                DesignerErrorKind::SyntaxBroken,
                format!(
                    "the change would cause a syntax error: {} {}",
                    e.code, e.message
                ),
            )));
        }
        current = next;
        nodes.push(id);
    }
    let changed = current != text;
    let edits = if changed {
        vec![minimal_edit(text, &current)]
    } else {
        vec![]
    };
    Ok(DesignerResult {
        edits,
        text: current,
        nodes,
        changed,
    })
}

fn minimal_edit(old: &str, new: &str) -> TextEdit {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let max_suffix = a.len().min(b.len()) - prefix;
    let mut suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    while !old.is_char_boundary(a.len() - suffix) || !new.is_char_boundary(b.len() - suffix) {
        suffix -= 1;
    }
    let lines = LineIndex::new(old);
    TextEdit {
        range: lines.range(
            old,
            Span {
                start: prefix,
                end: a.len() - suffix,
            },
        ),
        new_text: new[prefix..b.len() - suffix].to_owned(),
    }
}

struct Edit {
    start: usize,
    end: usize,
    text: String,
}

impl Edit {
    fn insert(at: usize, text: String) -> Self {
        Self {
            start: at,
            end: at,
            text,
        }
    }
}

/// An insertion and the part of its text that is the new entry.
struct Placed {
    edits: Vec<Edit>,
    /// Index into `edits` of the edit carrying the entry, and the entry's byte range within it.
    carrier: usize,
    entry: (usize, usize),
}

struct Doc<'a> {
    text: &'a str,
    tree: DesignTree,
    nl: &'static str,
    unit: String,
}

impl<'a> Doc<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            tree: design_tree_of("", text),
            nl: if text.contains("\r\n") { "\r\n" } else { "\n" },
            unit: indent_unit(text),
        }
    }

    fn node(&self, id: &str) -> Result<&DesignNode, Fail> {
        self.tree.find(id).ok_or_else(|| {
            (
                DesignerErrorKind::UnknownNode,
                format!("component '{id}' not found"),
            )
        })
    }

    fn line_start(&self, pos: usize) -> usize {
        self.text[..pos].rfind(['\n', '\r']).map_or(0, |i| i + 1)
    }

    fn line_end(&self, pos: usize) -> usize {
        pos + self.text[pos..]
            .find(['\n', '\r'])
            .unwrap_or(self.text.len() - pos)
    }

    fn after_newline(&self, pos: usize) -> usize {
        let rest = &self.text[pos..];
        if rest.starts_with("\r\n") {
            pos + 2
        } else if rest.starts_with(['\n', '\r']) {
            pos + 1
        } else {
            pos
        }
    }

    fn starts_line(&self, pos: usize) -> bool {
        self.text[self.line_start(pos)..pos].trim().is_empty()
    }

    fn indent(&self, pos: usize) -> String {
        let line = &self.text[self.line_start(pos)..];
        let n = line.len() - line.trim_start_matches([' ', '\t']).len();
        line[..n].to_owned()
    }

    /// Byte just past the comma that follows `end`, skipping whitespace only.
    fn comma_after(&self, end: usize) -> Option<usize> {
        let rest = &self.text[end..];
        let skipped = rest.len() - rest.trim_start().len();
        rest[skipped..]
            .starts_with(',')
            .then_some(end + skipped + 1)
    }

    /// Byte of the comma directly before `start` on the same line, skipping spaces and tabs only.
    fn comma_before(&self, start: usize) -> Option<usize> {
        let before = self.text[..start].trim_end_matches([' ', '\t']);
        before.ends_with(',').then(|| before.len() - 1)
    }

    fn entries(&self, node: &DesignNode, without: Option<Span>) -> Vec<Span> {
        let mut out: Vec<Span> = node
            .properties
            .iter()
            .map(|p| p.span)
            .chain(node.children.iter().map(|c| c.spans.entry))
            .filter(|s| {
                Some(*s) != without
                    && without.is_none_or(|w| !(s.start >= w.start && s.end <= w.end))
            })
            .collect();
        out.sort_by_key(|s| (s.start, s.end));
        out.dedup_by_key(|s| s.start);
        out
    }

    fn indented(&self, entry: &str, indent: &str) -> String {
        let mut out = String::with_capacity(entry.len() + indent.len() * 4);
        for (i, line) in entry.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if i > 0 {
                out.push_str(self.nl);
            }
            if !line.is_empty() {
                out.push_str(indent);
            }
            out.push_str(line);
        }
        out
    }

    fn trailing(trailing: &str) -> String {
        if trailing.is_empty() {
            String::new()
        } else {
            format!(" {trailing}")
        }
    }

    /// Insert `entry` before the entry spanning `target`, above its leading comments.
    fn insert_before(&self, target: Span, entry: &str, trailing: &str) -> Placed {
        if self.starts_line(target.start) {
            let (_, anchor) = leading_comments(self.text, target.start);
            let indent = self.indent(target.start);
            let body = self.indented(entry, &indent);
            let text = format!("{body},{}{}", Self::trailing(trailing), self.nl);
            Placed {
                entry: (indent.len(), body.len()),
                edits: vec![Edit::insert(anchor, text)],
                carrier: 0,
            }
        } else {
            let flat = self.indented(entry, "");
            let text = format!("{flat}, ");
            Placed {
                entry: (0, flat.len()),
                edits: vec![Edit::insert(target.start, text)],
                carrier: 0,
            }
        }
    }

    /// Insert `entry` after the entry spanning `after`, inside `node`'s body.
    fn insert_after(&self, node: &DesignNode, after: Span, entry: &str, trailing: &str) -> Placed {
        let comma = self.comma_after(after.end);
        let body = node.spans.body;
        let multiline = self.text[body.start..body.end].contains(['\n', '\r']);
        if multiline {
            let indent = if self.starts_line(after.start) {
                self.indent(after.start)
            } else {
                format!("{}{}", self.indent(body.start), self.unit)
            };
            let tail = line_tail(self.text, comma.unwrap_or(after.end));
            let lines = self.indented(entry, &indent);
            let mut edits = vec![];
            let mut prefix = String::new();
            if comma.is_none() {
                if tail == after.end {
                    prefix.push(',');
                } else {
                    edits.push(Edit::insert(after.end, ",".into()));
                }
            }
            prefix.push_str(self.nl);
            let start = prefix.len() + indent.len();
            let text = format!("{prefix}{lines},{}", Self::trailing(trailing));
            edits.push(Edit::insert(tail, text));
            Placed {
                carrier: edits.len() - 1,
                entry: (start, lines.len() - indent.len()),
                edits,
            }
        } else {
            let flat = self.indented(entry, "");
            match comma {
                Some(c) => Placed {
                    entry: (1, flat.len()),
                    edits: vec![Edit::insert(c, format!(" {flat},"))],
                    carrier: 0,
                },
                None => Placed {
                    entry: (2, flat.len()),
                    edits: vec![Edit::insert(after.end, format!(", {flat}"))],
                    carrier: 0,
                },
            }
        }
    }

    /// Insert `entry` into a body with no entries.
    fn insert_empty(&self, node: &DesignNode, entry: &str, trailing: &str) -> Placed {
        let body = node.spans.body;
        let close = body.end - 1;
        let inner = &self.text[body.start + 1..close];
        let outer = self.indent(node.spans.construction.start);
        let inner_indent = format!("{outer}{}", self.unit);
        let lines = self.indented(entry, &inner_indent);
        let trail = Self::trailing(trailing);
        if inner.trim().is_empty() {
            let prefix = self.nl.to_owned();
            let text = format!("{prefix}{lines},{trail}{}{outer}", self.nl);
            Placed {
                entry: (
                    prefix.len() + inner_indent.len(),
                    lines.len() - inner_indent.len(),
                ),
                edits: vec![Edit {
                    start: body.start + 1,
                    end: close,
                    text,
                }],
                carrier: 0,
            }
        } else if self.starts_line(close) {
            let indent = format!("{}{}", self.indent(close), self.unit);
            let lines = self.indented(entry, &indent);
            let text = format!("{lines},{trail}{}", self.nl);
            Placed {
                entry: (indent.len(), lines.len() - indent.len()),
                edits: vec![Edit::insert(self.line_start(close), text)],
                carrier: 0,
            }
        } else {
            let flat = self.indented(entry, "");
            Placed {
                entry: (1, flat.len()),
                edits: vec![Edit::insert(close, format!(" {flat} "))],
                carrier: 0,
            }
        }
    }

    /// Remove an entry with its leading comments, its comma and a same-line comment, and return
    /// its text dedented, with that same-line comment, for moving.
    fn cut(&self, entry: Span) -> (Edit, String, String) {
        let end = self.comma_after(entry.end).unwrap_or(entry.end);
        let tail = line_tail(self.text, end);
        if self.starts_line(entry.start) && tail == self.line_end(end) {
            let (_, start) = leading_comments(self.text, entry.start);
            let indent = self.indent(entry.start);
            let moved = dedent(&self.text[start..entry.end], &indent);
            let trailing = self.text[end..tail].trim().to_owned();
            (
                Edit {
                    start,
                    end: self.after_newline(tail),
                    text: String::new(),
                },
                moved,
                trailing,
            )
        } else {
            let after = self.comma_after(entry.end);
            let (start, stop) = if let Some(end) = after {
                let mut stop = end;
                while self.text[stop..].starts_with([' ', '\t']) {
                    stop += 1;
                }
                (entry.start, stop)
            } else if let Some(comma) = self.comma_before(entry.start) {
                (comma, entry.end)
            } else {
                let mut stop = entry.end;
                while self.text[stop..].starts_with([' ', '\t']) {
                    stop += 1;
                }
                (entry.start, stop)
            };
            let moved = dedent(
                &self.text[entry.start..entry.end],
                &self.indent(entry.start),
            );
            (
                Edit {
                    start,
                    end: stop,
                    text: String::new(),
                },
                moved,
                String::new(),
            )
        }
    }

    /// Place `entry` under `parent` before the child at `index` (or at the end), ignoring the
    /// entry spanning `without`.
    fn place_child(
        &self,
        parent: &DesignNode,
        index: Option<usize>,
        entry: &str,
        trailing: &str,
        without: Option<Span>,
    ) -> Placed {
        let kids: Vec<&DesignNode> = parent
            .children
            .iter()
            .filter(|c| Some(c.spans.entry) != without)
            .collect();
        if let Some(i) = index
            && let Some(kid) = kids.get(i)
        {
            return self.insert_before(kid.spans.entry, entry, trailing);
        }
        match self.entries(parent, without).last() {
            Some(&last) => self.insert_after(parent, last, entry, trailing),
            None => self.insert_empty(parent, entry, trailing),
        }
    }

    fn duplicate(&self, name: &str, except: Option<&str>) -> bool {
        self.tree
            .nodes()
            .iter()
            .any(|n| n.name.as_deref() == Some(name) && Some(n.id.as_str()) != except)
    }
}

/// Components written as code, one entry after the other, with names that `taken` doesn't have.
fn pasted(code: &str, taken: impl Fn(&str) -> bool) -> Result<String, Fail> {
    let wrong = |message: &str| (DesignerErrorKind::InvalidValue, message.to_owned());
    let head = "layout\nstack {\n";
    let whole = format!("{head}{code}\n}}");
    let parsed = hidl_syntax::parse(&whole, hidl_syntax::ParseOptions::default());
    if let Some(error) = parsed.errors.first() {
        return Err(wrong(&format!("not a component: {}", error.message)));
    }
    let tree = design_tree_of("", &whole);
    let root = tree
        .roots
        .first()
        .filter(|root| root.spans.body.end == whole.len());
    let parts = root.map_or(&[][..], |root| &root.children);
    if parts.is_empty() || root.is_some_and(|root| !root.properties.is_empty()) {
        return Err(wrong("no components in this code"));
    }
    let named: Vec<_> = tree
        .nodes()
        .into_iter()
        .filter_map(|n| Some((n.name.clone()?, n.spans.name?)))
        .collect();
    let mut fresh: Vec<(String, String)> = vec![];
    for (name, _) in &named {
        if taken(name) {
            let free = |new: &String| !taken(new) && !named.iter().any(|(other, _)| other == new);
            let new = (2..).map(|n| format!("{name}_{n}")).find(free).unwrap();
            fresh.push((name.clone(), new));
        }
    }
    let renamed = |word: &str| {
        fresh
            .iter()
            .find(|(old, _)| old == word)
            .map(|(_, new)| new.clone())
    };
    let tokens = hidl_syntax::lex(&whole, hidl_syntax::ParseOptions::default()).tokens;
    let mut edits = vec![];
    for (i, token) in tokens.iter().enumerate() {
        let Some(new) = token.span.text(&whole).and_then(renamed) else {
            continue;
        };
        let next = tokens
            .get(i + 1)
            .is_some_and(|next| next.span.text(&whole) == Some("."));
        let after = i > 0 && tokens[i - 1].span.text(&whole) == Some(".");
        // Its own name, and code that reads something of it. A property can be called the same.
        if named.iter().any(|(_, span)| *span == token.span) || (next && !after) {
            edits.push(Edit {
                start: token.span.start,
                end: token.span.end,
                text: new,
            });
        }
    }
    let whole = apply_edits(&whole, edits);
    let tree = design_tree_of("", &whole);
    let parts = tree
        .roots
        .iter()
        .flat_map(|root| &root.children)
        .map(|part| {
            let (_, start) = leading_comments(&whole, part.spans.entry.start);
            let line = &whole[whole[..part.spans.entry.start]
                .rfind('\n')
                .map_or(0, |at| at + 1)..];
            let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
            dedent(whole[start..part.spans.entry.end].trim_start(), indent)
        });
    Ok(parts.collect::<Vec<_>>().join(",\n"))
}

fn dedent(block: &str, indent: &str) -> String {
    block
        .split('\n')
        .map(|l| {
            let l = l.strip_suffix('\r').unwrap_or(l);
            l.strip_prefix(indent)
                .unwrap_or(l.trim_start_matches([' ', '\t']))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn indent_unit(text: &str) -> String {
    let mut best: Option<usize> = None;
    for line in text.lines().take(400) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            return "\t".into();
        }
        let n = line.len() - line.trim_start_matches(' ').len();
        if n > 0 {
            best = Some(best.map_or(n, |b| b.min(n)));
        }
    }
    " ".repeat(best.filter(|n| (1..=8).contains(n)).unwrap_or(4))
}

fn apply_edits(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by(|a, b| b.start.cmp(&a.start).then(b.end.cmp(&a.end)));
    let mut out = text.to_owned();
    for e in edits {
        out.replace_range(e.start..e.end, &e.text);
    }
    out
}

/// Apply placed edits (plus `extra`) and find the component the placed entry became.
fn apply_placed(
    text: &str,
    placed: Placed,
    extra: Vec<Edit>,
) -> Result<(String, Option<String>), Fail> {
    let carrier = &placed.edits[placed.carrier];
    let mut all: Vec<Edit> = extra;
    let carrier_start = carrier.start;
    for e in &all {
        if e.start < carrier_start && e.end > carrier_start {
            return Err((
                DesignerErrorKind::InvalidMove,
                "a component can't be moved into itself".into(),
            ));
        }
    }
    all.extend(placed.edits);
    let shift: isize = all
        .iter()
        .filter(|e| e.start < carrier_start)
        .map(|e| e.text.len() as isize - (e.end - e.start) as isize)
        .sum();
    let final_start = (carrier_start as isize + shift) as usize;
    let region = (
        final_start + placed.entry.0,
        final_start + placed.entry.0 + placed.entry.1,
    );
    let next = apply_edits(text, all);
    let tree = design_tree_of("", &next);
    let id = tree
        .nodes()
        .into_iter()
        .find(|n| (region.0..region.1.max(region.0 + 1)).contains(&n.spans.construction.start))
        .map(|n| n.id.clone());
    Ok((next, id))
}

fn apply_one(text: &str, op: &DesignerOp) -> Result<(String, Option<String>), Fail> {
    let doc = Doc::new(text);
    let invalid = |m: String| (DesignerErrorKind::InvalidValue, m);
    match op {
        DesignerOp::SetProperty { node, name, value } => {
            let n = doc.node(node)?;
            if !is_path(name) {
                return Err((
                    DesignerErrorKind::InvalidName,
                    format!("'{name}' isn't a property name"),
                ));
            }
            if matches!(value, DesignValue::Component) {
                return Err(invalid("insert a component as a child instead".into()));
            }
            let src = value.to_source().map_err(invalid)?;
            let edit = match n.property(name) {
                Some(p) => match p.kind {
                    PropertyKind::Field if matches!(p.value, DesignValue::Component) => {
                        return Err((
                            DesignerErrorKind::Unsupported,
                            format!("'{name}' contains a component. Edit it in the tree"),
                        ));
                    }
                    PropertyKind::Field => Edit {
                        start: p.value_span.start,
                        end: p.value_span.end,
                        text: src,
                    },
                    PropertyKind::Flag if *value == DesignValue::Bool(true) => {
                        return Ok((text.to_owned(), Some(node.clone())));
                    }
                    PropertyKind::Flag => Edit {
                        start: p.value_span.start,
                        end: p.value_span.end,
                        text: format!("{name}: {src}"),
                    },
                    _ => {
                        return Err((
                            DesignerErrorKind::Unsupported,
                            format!("'{name}' is computed or bound in code"),
                        ));
                    }
                },
                None => {
                    let entry = format!("{name}: {src}");
                    let last_property = n
                        .properties
                        .iter()
                        .filter(|p| !matches!(p.value, DesignValue::Component))
                        .map(|p| p.span)
                        .max_by_key(|s| s.start);
                    let all = doc.entries(n, None);
                    let placed = match (last_property, all.first()) {
                        (Some(last), _) => doc.insert_after(n, last, &entry, ""),
                        (None, Some(&first)) => doc.insert_before(first, &entry, ""),
                        (None, None) => doc.insert_empty(n, &entry, ""),
                    };
                    let next = apply_edits(text, placed.edits);
                    return Ok((next, Some(node.clone())));
                }
            };
            Ok((apply_edits(text, vec![edit]), Some(node.clone())))
        }
        DesignerOp::RemoveProperty { node, name } => {
            let n = doc.node(node)?;
            let p = n.property(name).ok_or_else(|| {
                (
                    DesignerErrorKind::UnknownProperty,
                    format!("'{node}' has no property '{name}'"),
                )
            })?;
            let (edit, _, _) = doc.cut(p.span);
            Ok((apply_edits(text, vec![edit]), Some(node.clone())))
        }
        DesignerOp::InsertComponent {
            parent,
            index,
            kind,
            name,
            style,
            properties,
        } => {
            if !is_path(kind) {
                return Err((
                    DesignerErrorKind::InvalidName,
                    format!("'{kind}' isn't a component type"),
                ));
            }
            let mut header = kind.clone();
            if let Some(name) = name {
                if !is_ident(name) {
                    return Err((
                        DesignerErrorKind::InvalidName,
                        format!("'{name}' isn't a valid name"),
                    ));
                }
                if doc.duplicate(name, None) {
                    return Err((
                        DesignerErrorKind::DuplicateName,
                        format!("duplicate component name '{name}'"),
                    ));
                }
                header.push(' ');
                header.push_str(name);
            }
            if let Some(style) = style {
                if !is_path(style) {
                    return Err((
                        DesignerErrorKind::InvalidName,
                        format!("'{style}' isn't a style"),
                    ));
                }
                header.push_str(" : ");
                header.push_str(style);
            }
            let entry = if properties.is_empty() {
                format!("{header} {{}}")
            } else {
                let mut s = format!("{header} {{");
                for (k, v) in properties {
                    if !is_path(k) {
                        return Err((
                            DesignerErrorKind::InvalidName,
                            format!("'{k}' isn't a property name"),
                        ));
                    }
                    s.push('\n');
                    s.push_str(&doc.unit);
                    s.push_str(&format!("{k}: {},", v.to_source().map_err(invalid)?));
                }
                s.push_str("\n}");
                s
            };
            if parent.is_empty() {
                if !doc.tree.roots.is_empty() {
                    return Err((
                        DesignerErrorKind::Unsupported,
                        "a layout can only have one root component".into(),
                    ));
                }
                let mut prefix = String::new();
                if !text.is_empty() && !text.ends_with(['\n', '\r']) {
                    prefix.push_str(doc.nl);
                }
                let body = doc.indented(&entry, "");
                let placed = Placed {
                    entry: (prefix.len(), body.len()),
                    edits: vec![Edit::insert(
                        text.len(),
                        format!("{prefix}{body}{}", doc.nl),
                    )],
                    carrier: 0,
                };
                return apply_placed(text, placed, vec![]);
            }
            let p = doc.node(parent)?;
            let placed = doc.place_child(p, *index, &entry, "", None);
            apply_placed(text, placed, vec![])
        }
        DesignerOp::InsertCode {
            parent,
            index,
            code,
        } => {
            let p = doc.node(parent)?;
            let entry = pasted(code, |name| doc.duplicate(name, None))?;
            let placed = doc.place_child(p, *index, &entry, "", None);
            apply_placed(text, placed, vec![])
        }
        DesignerOp::WrapComponents { nodes, kind, name } => {
            let (holder, _) = nodes
                .first()
                .and_then(|first| first.rsplit_once('.'))
                .ok_or_else(|| {
                    (
                        DesignerErrorKind::Unsupported,
                        "the root component can't be moved into another component".to_owned(),
                    )
                })?;
            if !is_ident(kind) || name.as_ref().is_some_and(|name| !is_ident(name)) {
                return Err((DesignerErrorKind::InvalidName, "invalid name".into()));
            }
            if name.as_ref().is_some_and(|name| doc.duplicate(name, None)) {
                return Err((
                    DesignerErrorKind::DuplicateName,
                    "duplicate component name".into(),
                ));
            }
            let mut parts = nodes
                .iter()
                .map(|id| doc.node(id))
                .collect::<Result<Vec<_>, _>>()?;
            parts.sort_by_key(|part| part.spans.entry.start);
            parts.dedup_by_key(|part| part.spans.entry.start);
            for part in &parts {
                if part
                    .id
                    .rsplit_once('.')
                    .is_none_or(|(parent, _)| parent != holder)
                {
                    return Err((
                        DesignerErrorKind::InvalidMove,
                        "only components with the same parent can be grouped".into(),
                    ));
                }
                if part.condition.is_some() || part.slot.is_some() {
                    return Err((
                        DesignerErrorKind::Unsupported,
                        "conditional and slot components can only be moved in code".into(),
                    ));
                }
            }
            let mut entry = kind.clone();
            if let Some(name) = name {
                entry.push(' ');
                entry.push_str(name);
            }
            entry.push_str(" {");
            let mut cuts: Vec<Edit> = vec![];
            for part in &parts {
                let (mut cut, moved, trailing) = doc.cut(part.spans.entry);
                if let Some(prev) = cuts.last() {
                    cut.start = cut.start.max(prev.end);
                }
                cuts.push(cut);
                entry.push('\n');
                entry.push_str(&doc.indented(&moved, &doc.unit));
                entry.push(',');
                entry.push_str(&Doc::trailing(&trailing));
            }
            entry.push_str("\n}");
            let first = parts[0].spans.entry;
            let cut = cuts.remove(0);
            // It takes the place of the first one, which was cut with its line if it had one of its own.
            let own_line = doc.starts_line(first.start) && text[..cut.end].ends_with(['\n', '\r']);
            let indent = doc.indent(first.start);
            let body = doc.indented(&entry, if own_line { &indent } else { "" });
            let (at, new) = if own_line {
                (indent.len(), format!("{body},{}", doc.nl))
            } else {
                (0, format!("{body}, "))
            };
            let placed = Placed {
                entry: (at, body.len() - at),
                edits: vec![Edit {
                    start: cut.start,
                    end: cut.end,
                    text: new,
                }],
                carrier: 0,
            };
            apply_placed(text, placed, cuts)
        }
        DesignerOp::RemoveComponent { node } => {
            let n = doc.node(node)?;
            if !node.contains('.') {
                return Err((
                    DesignerErrorKind::Unsupported,
                    "the root component of a layout can't be removed".into(),
                ));
            }
            if n.condition.is_some() {
                return Err((
                    DesignerErrorKind::Unsupported,
                    "the component is conditional. Edit its `if` in code".into(),
                ));
            }
            let (edit, _, _) = doc.cut(n.spans.entry);
            Ok((apply_edits(text, vec![edit]), None))
        }
        DesignerOp::MoveComponent {
            node,
            parent,
            index,
        } => {
            let n = doc.node(node)?;
            if !node.contains('.') {
                return Err((
                    DesignerErrorKind::Unsupported,
                    "the root component can't be moved".into(),
                ));
            }
            if n.condition.is_some() || n.slot.is_some() {
                return Err((
                    DesignerErrorKind::Unsupported,
                    "conditional and slot components can only be moved in code".into(),
                ));
            }
            let p = doc.node(parent)?;
            if p.id == n.id || p.id.starts_with(&format!("{}.", n.id)) {
                return Err((
                    DesignerErrorKind::InvalidMove,
                    "a component can't be moved into itself".into(),
                ));
            }
            let (removal, moved, trailing) = doc.cut(n.spans.entry);
            let placed = doc.place_child(p, *index, &moved, &trailing, Some(n.spans.entry));
            for e in &placed.edits {
                if e.start > removal.start && e.start < removal.end {
                    return Err((
                        DesignerErrorKind::InvalidMove,
                        "the destination is inside the moved component".into(),
                    ));
                }
            }
            apply_placed(text, placed, vec![removal])
        }
        DesignerOp::RenameComponent { node, name } => {
            let n = doc.node(node)?;
            let edit = match (name, n.spans.name) {
                (Some(new), current) => {
                    if !is_ident(new) {
                        return Err((
                            DesignerErrorKind::InvalidName,
                            format!("'{new}' isn't a valid name"),
                        ));
                    }
                    if doc.duplicate(new, Some(node.as_str())) {
                        return Err((
                            DesignerErrorKind::DuplicateName,
                            format!("duplicate component name '{new}'"),
                        ));
                    }
                    match current {
                        Some(s) => Edit {
                            start: s.start,
                            end: s.end,
                            text: new.clone(),
                        },
                        None => Edit::insert(n.spans.kind.end, format!(" {new}")),
                    }
                }
                (None, Some(s)) => Edit {
                    start: n.spans.kind.end,
                    end: s.end,
                    text: String::new(),
                },
                (None, None) => return Ok((text.to_owned(), Some(node.clone()))),
            };
            Ok((apply_edits(text, vec![edit]), Some(node.clone())))
        }
        DesignerOp::SetStyle { node, style } => {
            let n = doc.node(node)?;
            let after = n.spans.name.unwrap_or(n.spans.kind).end;
            let edit = match (style, n.spans.style) {
                (Some(new), current) => {
                    if !is_path(new) {
                        return Err((
                            DesignerErrorKind::InvalidName,
                            format!("'{new}' isn't a style"),
                        ));
                    }
                    match current {
                        Some(s) => Edit {
                            start: s.start,
                            end: s.end,
                            text: new.clone(),
                        },
                        None => Edit::insert(after, format!(" : {new}")),
                    }
                }
                (None, Some(s)) => Edit {
                    start: after,
                    end: s.end,
                    text: String::new(),
                },
                (None, None) => return Ok((text.to_owned(), Some(node.clone()))),
            };
            Ok((apply_edits(text, vec![edit]), Some(node.clone())))
        }
    }
}
