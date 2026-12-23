use crate::{Ast, NodeKind as N, ParseOptions, Span, Token, TokenKind as K, lex, parse};
use std::collections::BTreeSet;

const FULL: ParseOptions = ParseOptions {
    retain_trivia: true,
};

/// File-oriented entry point. Never replace malformed bytes with an empty
/// tree or a lossy conversion. Diagnostics remain available from parse_bytes.
pub fn format_bytes(bytes: &[u8]) -> Result<String, std::str::Utf8Error> {
    Ok(format(&parse(std::str::from_utf8(bytes)?, FULL).ast))
}

/// Format one complete file. A recovered tree preserves its input verbatim.
pub fn format(ast: &Ast) -> String {
    let src = ast.source();
    if !ast.clean {
        return src.to_owned();
    }
    // The compact stream lacks whitespace and comments. Rescan only when
    // there are byte gaps, including before the first token or EOF.
    let full;
    let tokens = if ast.tokens.first().is_some_and(|t| t.span.start != 0)
        || ast
            .tokens
            .windows(2)
            .any(|pair| pair[0].span.end != pair[1].span.start)
    {
        full = lex(src, FULL);
        &full.tokens
    } else {
        &ast.tokens
    };
    let layout = Layout::new(ast, tokens);
    let mut writer = Writer::default();
    if src.starts_with('\u{feff}') {
        writer.out.push('\u{feff}');
    }
    let mut prev = None;
    let mut skip = 0;
    for &t in tokens {
        if t.span.start < skip
            || matches!(t.kind, K::Whitespace | K::Eof)
            || layout.commas.contains(&t.span.start)
        {
            continue;
        }
        let Some(text) = t.span.text(src) else {
            return src.to_owned();
        };
        let mut token = t;
        if t.kind == K::InterpolationStart {
            // Holes may nest and contain their own comments and literals.
            // Keep the entire interpolation byte-identical.
            if let Some(end) = layout.interpolations.get(&t.span.start) {
                token.span.end = *end;
                token.kind = K::String;
                skip = *end;
            }
        } else if t.kind == K::BlockComment && !text.ends_with("*/") {
            // The incremental scanner emits a fragment per physical line.
            let Some(end) = src[t.span.end..].find("*/") else {
                return src.to_owned();
            };
            token.span.end = t.span.end + end + 2;
            skip = token.span.end;
        }
        if layout.split.contains(&(t.span.start + 1)) && matches!(text, ">=" | "||") {
            let mut first = t;
            first.span.end -= 1;
            writer.emit(src, &layout, prev, first);
            prev = Some(first);
            token.span.start += 1;
        }
        writer.emit(src, &layout, prev, token);
        prev = Some(token);
    }
    if prev.is_some() {
        writer.out.push('\n');
    }
    if src == writer.out {
        return writer.out;
    }
    // Never turn two separate punctuation tokens into an operator or
    // silently change a doc comment into a trailing comment.
    let after = parse(&writer.out, FULL);
    if !after.errors.is_empty()
        || !equivalent(ast, &after.ast)
        || !comments(tokens, src).eq(comments(&after.ast.tokens, &writer.out))
    {
        return src.to_owned();
    }
    writer.out
}

fn comments<'a>(tokens: &'a [Token], src: &'a str) -> impl Iterator<Item = (K, &'a str)> {
    tokens
        .iter()
        .filter(|t| matches!(t.kind, K::Comment | K::DocComment | K::BlockComment))
        .map(|t| (t.kind, t.span.text(src).unwrap()))
}

fn equivalent(a: &Ast, b: &Ast) -> bool {
    a.nodes.len() == b.nodes.len()
        && a.nodes.iter().zip(&b.nodes).all(|(x, y)| {
            x.kind == y.kind
                && x.children == y.children
                && x.name.and_then(|s| s.text(a.source()))
                    == y.name.and_then(|s| s.text(b.source()))
                && x.operator.and_then(|s| s.text(a.source()))
                    == y.operator.and_then(|s| s.text(b.source()))
        })
}

#[derive(Default)]
struct Layout {
    breaks: BTreeSet<usize>, // byte ends
    tight_right: BTreeSet<usize>,
    tight_left: BTreeSet<usize>,
    split: BTreeSet<usize>,
    access: BTreeSet<usize>,
    ternary: BTreeSet<usize>,
    /// Whether this is a scene or a prefab.
    document: bool,
    entries: BTreeSet<usize>,
    /// The ends of the entries that get a comma.
    ends: BTreeSet<usize>,
    /// The commas that are there, wherever they stand.
    commas: BTreeSet<usize>,
    flat: BTreeSet<usize>,
    interpolations: std::collections::BTreeMap<usize, usize>,
}

impl Layout {
    fn new(ast: &Ast, tokens: &[Token]) -> Self {
        let src = ast.source();
        let mut l = Self::default();
        let mut generic = 0;
        let mut opens = BTreeSet::new();
        l.entries(ast);
        for n in &ast.nodes {
            let Span { start, end } = n.span;
            match n.kind {
                N::Header | N::HeaderRow | N::Row | N::Access => {
                    l.breaks.insert(end);
                    if n.kind == N::Access {
                        l.access.insert(start);
                    }
                    if matches!(n.kind, N::Row | N::HeaderRow) {
                        l.split.insert(end);
                    }
                }
                N::Interpolation => {
                    l.interpolations.insert(start, end);
                }
                N::Unary
                    if matches!(n.operator.and_then(|s| s.text(src)), Some("-" | "+" | "!")) =>
                {
                    l.tight_right.insert(start);
                }
                N::Type | N::TypeParameter => {
                    let i = tokens.partition_point(|t| t.span.end <= start);
                    if let Some(t) = tokens[..i].iter().rev().find(|t| !t.kind.is_trivia())
                        && t.span.text(src) == Some("<")
                    {
                        opens.insert(t.span.start);
                    }
                    if n.kind == N::Type {
                        l.split.insert(end);
                        if end != 0 && src.as_bytes().get(end - 1) == Some(&b'?') {
                            l.tight_left.insert(end - 1);
                        }
                    }
                }
                N::Import | N::Using | N::Pattern => {
                    for t in ast.tokens_in(n.span) {
                        if t.span.text(src) == Some("{") {
                            l.flat.insert(t.span.start);
                        }
                    }
                }
                N::Conditional if n.children.len() == 3 => {
                    let lo = ast.nodes[n.children[1]].span.end;
                    let hi = ast.nodes[n.children[2]].span.start;
                    if let Some(t) = ast
                        .tokens_in(Span::new(lo, hi))
                        .iter()
                        .find(|t| t.span.text(src) == Some(":"))
                    {
                        l.ternary.insert(t.span.start);
                    }
                }
                _ => {}
            }
        }
        for t in tokens {
            if opens.contains(&t.span.start) {
                l.tight_right.insert(t.span.start);
                l.tight_left.insert(t.span.start);
                generic += 1;
            } else if generic > 0 && matches!(t.span.text(src), Some(">" | ">=")) {
                l.tight_left.insert(t.span.start);
                generic -= 1;
            }
        }
        l
    }

    /// Puts every entry of a scene or prefab on a line of its own, with a comma after it. Entities beside each
    /// other in no brackets are declarations, which have none.
    fn entries(&mut self, ast: &Ast) {
        let mut todo: Vec<_> = document(ast).into_iter().collect();
        self.document = !todo.is_empty();
        while let Some(id) = todo.pop() {
            let node = &ast.nodes[id];
            todo.extend(&node.children);
            let body = node.kind == N::Body;
            if !body && !matches!(node.kind, N::Scene | N::Prefab) {
                continue;
            }
            for &child in &node.children {
                let Span { start, end } = ast.nodes[child].span;
                if ast.nodes[child].kind == N::Body {
                    continue;
                }
                self.entries.insert(start);
                if body {
                    self.ends.insert(end);
                }
                self.commas.extend(comma_after(ast, end));
            }
        }
    }
}

/// The scene or prefab a file is.
fn document(ast: &Ast) -> Option<usize> {
    let header = |id: &usize| matches!(ast.nodes[*id].kind, N::Scene | N::Prefab);
    ast.nodes[ast.root].children.iter().copied().find(header)
}

/// Where the comma behind an entry is, whatever comments are before it.
fn comma_after(ast: &Ast, end: usize) -> Option<usize> {
    if ast.source().as_bytes().get(end) == Some(&b',') {
        return Some(end);
    }
    let after = ast.tokens.partition_point(|t| t.span.start < end);
    let next = ast.tokens[after..].iter().find(|t| !t.kind.is_trivia())?;
    (next.span.text(ast.source()) == Some(",")).then_some(next.span.start)
}

/// Where a comma belongs in a scene or prefab and is missing, in no order, and whether it is only the one behind the
/// last entry in its brackets. These documents are read without commas too.
pub fn missing_commas(ast: &Ast) -> impl Iterator<Item = (usize, bool)> {
    let nodes = document(ast)
        .filter(|_| ast.clean)
        .map_or(&[][..], |_| &ast.nodes);
    let bodies = nodes.iter().filter(|node| node.kind == N::Body);
    bodies.flat_map(move |body| {
        let last = body.children.last();
        body.children.iter().filter_map(move |child| {
            let end = ast.nodes[*child].span.end;
            comma_after(ast, end)
                .is_none()
                .then_some((end, last == Some(child)))
        })
    })
}

#[derive(Default)]
struct Writer {
    out: String,
    indent: usize,
    delimiters: Vec<bool>, // true for an expanded brace pair
}

impl Writer {
    fn emit(&mut self, src: &str, l: &Layout, prev: Option<Token>, t: Token) {
        let word = t.span.text(src).unwrap();
        let p = prev.and_then(|v| v.span.text(src)).unwrap_or("");
        let start = t.span.start;
        let prev_end = prev.map_or(0, |v| v.span.end);
        let gap = &src[prev_end..start];
        let breaks = gap.matches(['\r', '\n']).count() - gap.matches("\r\n").count();
        let line_comment = prev.is_some_and(|x| matches!(x.kind, K::Comment | K::DocComment));
        let blank = breaks > 1
            && (prev.is_some_and(|x| x.kind == K::DocComment)
                || (l.document && p != "{" && word != "}"));
        let entry = l.entries.contains(&start)
            && prev.is_some_and(|x| !x.kind.is_trivia() || breaks > 0 || gap.contains(','));
        let closing = matches!(word, "}" | ")" | "]");
        let expanded = self.delimiters.last().copied().unwrap_or(false);
        if closing {
            self.delimiters.pop();
            if expanded {
                self.indent = self.indent.saturating_sub(1);
            }
        }
        let newline = if t.kind.is_trivia() {
            line_comment || breaks > 0 || t.kind == K::DocComment
        } else {
            line_comment
                || entry
                || l.breaks.contains(&prev_end)
                || p == ";"
                || (expanded && (p == "{" || p == ",") && word != "}")
                || (word == "}" && expanded && p != "{")
                || (p == "}"
                    && !matches!(
                        word,
                        ";" | ","
                            | ")"
                            | "]"
                            | "."
                            | "?."
                            | "else"
                            | "from"
                            | "="
                            | "("
                            | "["
                            | ":"
                            | "?"
                            | "??"
                            | "with"
                            | "switch"
                            | "as"
                    ))
        };
        if let Some(previous) = prev {
            if newline {
                self.out.push('\n');
                if blank {
                    self.out.push('\n');
                }
                let indent = self
                    .indent
                    .saturating_sub(usize::from(l.access.contains(&start)));
                self.out.extend(std::iter::repeat_n(' ', 4 * indent));
            } else if t.kind.is_trivia()
                || previous.kind.is_trivia()
                || needs_space(l, previous, p, word, start)
            {
                self.out.push(' ');
            }
        }
        self.out.push_str(word);
        if l.ends.contains(&t.span.end) && !t.kind.is_trivia() {
            self.out.push(',');
        }
        if matches!(word, "{" | "(" | "[") {
            let multiline = word == "{" && !l.flat.contains(&start);
            self.delimiters.push(multiline);
            self.indent += usize::from(multiline);
        }
    }
}

fn needs_space(l: &Layout, prev: Token, p: &str, word: &str, start: usize) -> bool {
    if l.tight_left.contains(&start) || l.tight_right.contains(&prev.span.start) {
        return false;
    }
    if word == ":" {
        return l.ternary.contains(&start);
    }
    if matches!(word, ";" | "," | ")" | "]" | "." | "?." | "..")
        || matches!(
            p,
            "(" | "[" | "." | "?." | ".." | "..." | "@" | "$" | "`" | "^" | "!"
        )
    {
        return false;
    }
    if word == "}" && p == "{" {
        return false;
    }
    if word == "(" {
        return !matches!(prev.kind, K::Word) && !matches!(p, ")" | "]" | "}" | ">")
            || matches!(
                p,
                "if" | "for"
                    | "while"
                    | "switch"
                    | "when"
                    | "return"
                    | "let"
                    | "var"
                    | "in"
                    | "await"
                    | "try"
                    | "else"
            );
    }
    if word == "["
        && (prev.kind == K::Word || matches!(p, ")" | "]" | "}"))
        && !matches!(p, "return" | "in" | "await" | "else" | "try")
    {
        return false;
    }
    if word == "!" && !l.tight_right.contains(&start) {
        return false;
    }
    true
}
