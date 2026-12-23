//! Source-to-source migration for legacy HIDL. No source code is executed.
use hidl_compiler::{Module, resolve};
use hidl_syntax::{NodeKind as N, ParseOptions, Span, TokenKind as K, lex, parse};
use std::collections::BTreeSet;
pub mod analysis;
mod layout;
pub mod live;
#[doc = include_str!("../../../../docs/agent/language/lsp.md")]
pub mod lsp;
pub use analysis::Analysis;
pub use lsp::{LspListener, LspServer, serve_lsp, serve_lsp_io, serve_lsp_tcp};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// One-based line in the converted source, or zero for the file.
    pub line: usize,
    pub kind: Kind,
    pub message: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Change,
    Review,
    Error,
}

struct Changes<'a> {
    source: &'a str,
    edits: Vec<(Span, String)>,
    lines: Vec<usize>,
    notes: Vec<Note>,
}
impl<'a> Changes<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            edits: vec![],
            notes: vec![],
            lines: source.match_indices('\n').map(|(i, _)| i).collect(),
        }
    }
    fn note(&mut self, offset: usize, kind: Kind, message: impl Into<String>) {
        self.notes.push(Note {
            line: self.lines.partition_point(|&pos| pos < offset) + 1,
            kind,
            message: message.into(),
        });
    }
    fn replace(&mut self, span: Span, replacement: impl Into<String>) {
        self.edits.push((span, replacement.into()));
    }
    fn apply(mut self, notes: &mut Vec<Note>) -> String {
        notes.append(&mut self.notes);
        self.edits.sort_by_key(|(s, _)| (s.start, s.end));
        let mut out = String::new();
        let mut pos = 0;
        for (s, value) in self.edits {
            if s.start < pos {
                continue;
            }
            out.push_str(&self.source[pos..s.start]);
            out.push_str(&value);
            pos = s.end;
        }
        out.push_str(&self.source[pos..]);
        out
    }
}

// Legacy backticks delimit templates. Only literal text needs escaping.
// Consume whole quoted strings and comments inside holes before balancing braces.
fn template(source: &str, start: usize) -> Option<(usize, String)> {
    let mut output = String::from("$\"");
    let mut it = source[start + 1..].char_indices().peekable();
    let mut depth = 0usize;
    while let Some((i, ch)) = it.next() {
        if depth == 0 {
            match ch {
                '`' => {
                    output.push('"');
                    return Some((start + 2 + i, output));
                }
                '"' => output.push_str("\\\""),
                '\\' => match it.next()?.1 {
                    '{' => output.push_str("{{"),
                    '}' => output.push_str("}}"),
                    '`' => output.push('`'),
                    other => {
                        output.push('\\');
                        output.push(other);
                    }
                },
                '}' => output.push_str("}}"),
                '{' => {
                    output.push('{');
                    depth = 1;
                }
                _ => output.push(ch),
            }
        } else {
            output.push(ch);
            match ch {
                '"' => {
                    while let Some((_, c)) = it.next() {
                        output.push(c);
                        if c == '"' {
                            break;
                        }
                        if c == '\\' {
                            output.push(it.next()?.1);
                        }
                    }
                }
                '/' if it.peek()?.1 == '/' => {
                    for (_, c) in it.by_ref() {
                        output.push(c);
                        if c == '\n' {
                            break;
                        }
                    }
                }
                '/' if it.peek()?.1 == '*' => {
                    output.push(it.next()?.1);
                    while let Some((_, c)) = it.next() {
                        output.push(c);
                        if c == '*' && it.peek()?.1 == '/' {
                            output.push(it.next()?.1);
                            break;
                        }
                    }
                }
                '`' => return None,
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
        }
    }
    None
}

fn lexical(source: &str, notes: &mut Vec<Note>) -> (String, bool) {
    let mut layout = false;
    let mut edits = Changes::new(source);
    let mut offset = 0;
    while offset < source.len() {
        let mut resume = None;
        for token in lex(
            &source[offset..],
            ParseOptions {
                retain_trivia: true,
            },
        )
        .tokens
        {
            let s = Span {
                start: token.span.start + offset,
                end: token.span.end + offset,
            };
            let raw = s.text(source).unwrap();
            if raw == "`" && token.kind != K::Text {
                if let Some((end, text)) = template(source, s.start) {
                    edits.replace(
                        Span {
                            start: s.start,
                            end,
                        },
                        text,
                    );
                    edits.note(
                        s.start,
                        Kind::Change,
                        "Converted backtick template to interpolation",
                    );
                    resume = Some(end);
                } else {
                    edits.note(s.start, Kind::Error, "Malformed or nested legacy template");
                }
                break;
            }
            if raw == "#" && token.kind != K::Text {
                let line = source[s.end..].split(['\r', '\n']).next().unwrap();
                if let Some(name) = line.strip_prefix("define ") {
                    if name.trim() == "layout" {
                        layout = true;
                        edits.replace(
                            Span {
                                start: s.start,
                                end: s.end + line.len(),
                            },
                            "",
                        );
                    } else {
                        edits.replace(s, "// #");
                        edits.note(s.start,Kind::Review,format!("Preserved #define {} as metadata. Configure the corresponding project or host flag",name.trim()));
                    }
                } else {
                    edits.note(
                        s.start,
                        Kind::Error,
                        "Select a legacy preprocessor branch before migration",
                    );
                }
            }
            if token.kind == K::Comment {
                let comment = raw.trim_start_matches('/').trim_start();
                if let Some(text) = comment
                    .strip_prefix("@doc ")
                    .or_else(|| comment.strip_prefix("@comment "))
                {
                    let prefix = source[..s.start].rsplit('\n').next().unwrap();
                    if prefix.trim().is_empty() {
                        edits.replace(s, format!("/// {text}"));
                    } else {
                        edits.note(
                            s.start,
                            Kind::Review,
                            "Move trailing documentation above its declaration",
                        );
                    }
                }
            }
        }
        if let Some(next) = resume {
            offset = next;
        } else {
            break;
        }
    }
    (edits.apply(notes), layout)
}

/// Convert a legacy module, returning review notes and any blocking conversion errors.
/// The caller chooses where to write the result and supplies the host environment.
pub fn migrate(old_src: &str) -> (String, Vec<Note>) {
    let mut notes = vec![];
    // A current layout header unambiguously identifies a converted component tree.
    if old_src.trim_start().starts_with("layout\n")
        && parse(old_src, ParseOptions::default()).errors.is_empty()
    {
        return (old_src.to_owned(), notes);
    }
    let (raw, layout) = lexical(old_src, &mut notes);
    if layout {
        if let Some(converted) = layout::convert(&raw, &mut notes) {
            return (converted, notes);
        }
        notes.push(Note {
            line: 0,
            kind: Kind::Review,
            message: "Dynamic or unsupported layout. Retained imperative calls for host migration"
                .into(),
        });
    }
    let mut syntax = Changes::new(&raw);
    let tokens = lex(&raw, ParseOptions::default()).tokens;
    for slice in tokens.windows(5) {
        let [a, b, c, d, e] = slice else { continue };
        if a.span.text(&raw) == Some("for")
            && b.span.text(&raw) == Some("(")
            && c.span.text(&raw) == Some("let")
            && d.kind == K::Word
            && e.span.text(&raw) == Some("in")
        {
            syntax.replace(c.span, "");
            syntax.note(
                c.span.start,
                Kind::Change,
                "Removed the legacy for-loop binding keyword",
            );
        }
    }
    // Rename legacy variable `quote` when it is not a `quote { ... }` expression.
    let uses_quote_var = tokens.windows(2).any(|w| {
        matches!(w[0].span.text(&raw), Some("let" | "var" | "const"))
            && w[1].span.text(&raw) == Some("quote")
    });
    if uses_quote_var {
        for (i, tok) in tokens.iter().enumerate() {
            if tok.span.text(&raw) == Some("quote") {
                let next_is_brace = tokens
                    .get(i + 1)
                    .and_then(|t| t.span.text(&raw))
                    == Some("{");
                if !next_is_brace {
                    syntax.replace(tok.span, "quote_val");
                }
            }
        }
        syntax.note(
            0,
            Kind::Change,
            "Renamed legacy identifier 'quote' to 'quote_val' (reserved keyword in HIDL)",
        );
    }
    // Rewrite legacy `delete obj[key];` statements to `obj.remove(key);`.
    let mut i = 0;
    while i + 5 < tokens.len() {
        if tokens[i].span.text(&raw) == Some("delete")
            && tokens[i + 1].kind == K::Word
            && tokens[i + 2].span.text(&raw) == Some("[")
        {
            let mut depth = 1usize;
            let mut j = i + 3;
            while j < tokens.len() && depth > 0 {
                match tokens[j].span.text(&raw) {
                    Some("[") => depth += 1,
                    Some("]") => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            if depth == 0 && j >= i + 5 {
                let close_idx = j - 1;
                let obj = tokens[i + 1].span.text(&raw).unwrap_or("");
                let key_start = tokens[i + 3].span.start;
                let key_end = tokens[close_idx].span.start;
                let key_expr = raw[key_start..key_end].trim();
                syntax.replace(
                    Span {
                        start: tokens[i].span.start,
                        end: tokens[close_idx].span.end,
                    },
                    format!("{obj}.remove({key_expr})"),
                );
                syntax.note(
                    tokens[i].span.start,
                    Kind::Change,
                    "Converted legacy delete statement to .remove()",
                );
                i = j;
                continue;
            }
        }
        i += 1;
    }
    let mut source = syntax.apply(&mut notes);
    let initial = parse(&source, ParseOptions::default());
    if initial
        .errors
        .iter()
        .any(|e| e.code == "P002" && e.insert == Some(";") && source[e.span.end..].trim().is_empty())
        && let Some(last) = initial.ast.tokens.iter().rev().find(|t| t.kind != K::Eof)
    {
        source.insert(last.span.end, ';');
        notes.push(Note {
            line: source.lines().count(),
            kind: Kind::Change,
            message: "Inserted the required final semicolon".into(),
        });
    }
    let mut changes = Changes::new(&source);
    let res = resolve(&[Module {
        path: "input.hor",
        source: &source,
    }]);
    let ast = &res.files[0].ast;
    let assignments: BTreeSet<_> = ast
        .nodes
        .iter()
        .filter(|n| n.kind == N::Assignment)
        .filter_map(|n| n.children.first().copied())
        .collect();
    let contextual: BTreeSet<_> = ast
        .nodes
        .iter()
        .filter(|n| {
            matches!(n.kind, N::Let | N::Var | N::Const | N::Field)
                && n.children.iter().any(|&c| ast.nodes[c].kind == N::Type)
        })
        .filter_map(|n| n.children.last().copied())
        .collect();
    let mut mutable = BTreeSet::new();
    for r in &res.references {
        if assignments.contains(&r.node)
            && let Some(slot) = res.target(r)
        {
            mutable.insert(res.binding(slot).node);
        }
    }
    let mut hosts = BTreeSet::new();
    let mut numbers = false;
    let mut reals = false;
    let mut objects = 0;
    for (id, n) in ast.nodes.iter().enumerate() {
        match n.kind {
            N::Let if mutable.contains(&id) => {
                if let Some(kw) = ast
                    .tokens_in(n.span)
                    .iter()
                    .find(|t| t.span.text(&source) == Some("let"))
                {
                    changes.replace(kw.span, "var");
                    changes.note(
                        kw.span.start,
                        Kind::Change,
                        "Reassigned binding requires var",
                    );
                }
            }
            N::Object
                if !contextual.contains(&id)
                    && n.span.text(&source).is_some_and(|s| s.starts_with('{')) =>
            {
                changes.replace(
                    Span {
                        start: n.span.start,
                        end: n.span.start,
                    },
                    "new ",
                );
                objects += 1;
            }
            N::Type => {
                let text = n.span.text(&source).unwrap().trim_end_matches('?');
                if let Some(new) = match text {
                    "any" => Some("dynamic"),
                    "number" => Some("float"),
                    _ => None,
                } {
                    changes.replace(
                        Span {
                            start: n.span.start,
                            end: n.span.start + text.len(),
                        },
                        new,
                    );
                    changes.note(
                        n.span.start,
                        Kind::Change,
                        format!("Changed type {text} to {new}"),
                    );
                }
            }
            N::Property => {
                if let Some(s) = n.name
                    && let Some(key) = s
                        .text(&source)
                        .and_then(|s| s.strip_prefix('"'))
                        .and_then(|s| s.strip_suffix('"'))
                    && key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    changes.replace(s, key);
                }
            }
            N::Parameter
                if ast
                    .tokens_in(n.span)
                    .iter()
                    .any(|t| t.span.text(&source) == Some("=")) =>
            {
                changes.note(
                    n.span.start,
                    Kind::Review,
                    "In HIDL explicit null no longer selects the omitted-argument default",
                );
            }
            N::Literal
                if ast
                    .tokens_in(n.span)
                    .first()
                    .is_some_and(|t| t.kind == K::Real) =>
            {
                reals = true;
                // A decimal in a loose object has no contextual f32 type.
                // Emit the exact legacy value as the shortest round-tripping f64.
                let raw = n.span.text(&source).unwrap().replace('_', "");
                if let Ok(legacy) = raw.parse::<f32>() {
                    if !legacy.is_finite() {
                        changes.note(
                            n.span.start,
                            Kind::Error,
                            "Decimal outside the legacy f32 range",
                        );
                    } else if raw.parse::<f64>().ok() != Some(f64::from(legacy)) {
                        changes.replace(n.span, format!("{:?}", f64::from(legacy)));
                    }
                }
            }
            N::Literal
                if ast
                    .tokens_in(n.span)
                    .first()
                    .is_some_and(|t| matches!(t.kind, K::Decimal | K::Hex)) =>
            {
                numbers = true
            }
            N::Call => {
                // A legacy vector lane was already a float. Migrating -0 through
                // HIDL's integer unary minus would erase its sign bit.
                if ast.nodes[n.children[0]].span.text(&source) == Some("vec") {
                    // Nothing is known here about the type that is expected.
                    if let lanes @ 2..=4 = n.children.len() - 1 {
                        changes.replace(ast.nodes[n.children[0]].span, format!("vec{lanes}"));
                    }
                    for &argument in &n.children[1..] {
                        let Some(&expr) = ast.nodes[argument].children.first() else {
                            continue;
                        };
                        let value = &ast.nodes[expr];
                        if value.kind == N::Unary
                            && value.operator.and_then(|s| s.text(&source)) == Some("-")
                            && let Some(&inner) = value.children.first()
                            && ast.nodes[inner].span.text(&source) == Some("0")
                        {
                            changes.replace(ast.nodes[inner].span, "0.0");
                            changes.note(
                                value.span.start,
                                Kind::Change,
                                "Preserved a negative zero vector lane as -0.0",
                            );
                        }
                    }
                }
                if let Some(callee) = n
                    .children
                    .first()
                    .and_then(|&i| ast.nodes[i].span.text(&source))
                    && callee == "include"
                {
                    changes.note(
                        n.span.start,
                        Kind::Review,
                        "Replace include with explicit imports after identifying dependencies",
                    );
                }
            }
            _ => {}
        }
    }
    for error in res.errors.iter().filter(|e| e.code == "P007") {
        if let Some(new) = &error.suggestion {
            changes.replace(error.site.span, new.clone());
        }
    }
    if objects > 0 {
        changes.note(
            0,
            Kind::Change,
            format!("Made {objects} loose object constructions explicit"),
        );
    }
    if reals {
        changes.note(
            0,
            Kind::Review,
            "Decimal literals preserve the original f32 value. HIDL arithmetic may use f64 precision",
        );
    }
    if numbers {
        changes.note(
            0,
            Kind::Review,
            "Whole literals are HIDL integers. Check division, large values and overflow",
        );
    }
    for error in &res.errors {
        if error.code == "R001"
            && let Some(name) = error.site.span.text(&source)
            && hosts.insert(name)
        {
            changes.note(
                error.site.span.start,
                Kind::Review,
                format!("Provide a declaration or host binding for '{name}'"),
            );
        }
    }
    let result = dedup_entry_comments(&changes.apply(&mut notes), &mut notes);
    let mut diagnostics = Changes::new(&result);
    for e in parse(&result, ParseOptions::default()).errors {
        diagnostics.note(
            e.span.start,
            Kind::Error,
            format!("{} at byte {}: {}", e.code, e.span.start, e.message),
        );
    }
    notes.extend(diagnostics.notes);
    notes.sort_by_key(|n| n.line);
    (result, notes)
}

/// SD37: Remove identical repeated per-entry comments so documentation lives once
/// on the shape field instead of repeating on every entry.
fn dedup_entry_comments(source: &str, notes: &mut Vec<Note>) -> String {
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for line in source.lines() {
        let trimmed = line.trim();
        if (trimmed.starts_with("// ") || trimmed.starts_with("/// "))
            && !trimmed.starts_with("// #")
        {
            *counts.entry(trimmed.to_owned()).or_insert(0) += 1;
        }
    }
    let mut seen = BTreeSet::new();
    let mut removed = 0usize;
    let mut out = String::with_capacity(source.len());
    for (idx, line) in source.split_inclusive('\n').enumerate() {
        let trimmed = line.trim();
        if counts.get(trimmed).copied().unwrap_or(0) >= 2 && !seen.insert(trimmed.to_owned()) {
            removed += 1;
            notes.push(Note {
                line: idx + 1,
                kind: Kind::Change,
                message: "Removed duplicate per-entry comment (SD37)".into(),
            });
            continue;
        }
        out.push_str(line);
    }
    if removed > 0 { out } else { source.to_owned() }
}
