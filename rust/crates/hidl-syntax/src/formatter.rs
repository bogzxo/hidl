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
        if t.span.start < skip || matches!(t.kind, K::Whitespace | K::Eof) {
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

    /// Puts every entry of a scene or prefab on a line of its own. They need no commas, so nothing else
    /// would keep them apart.
    fn entries(&mut self, ast: &Ast) {
        let header = |id: usize| matches!(ast.nodes[id].kind, N::Scene | N::Prefab);
        let mut todo = ast.nodes[ast.root].children.to_vec();
        todo.retain(|&id| header(id));
        while let Some(id) = todo.pop() {
            let node = &ast.nodes[id];
            todo.extend(&node.children);
            if !header(id) && node.kind != N::Body {
                continue;
            }
            for (i, &child) in node.children.iter().enumerate() {
                if i == 0 && (!header(id) || ast.nodes[child].kind == N::Body) {
                    continue;
                }
                let start = ast.nodes[child].span.start;
                let before = ast.tokens.partition_point(|t| t.span.start < start);
                if let Some(t) = ast.tokens[..before].iter().rev().find(|t| !t.kind.is_trivia()) {
                    self.breaks.insert(t.span.end);
                }
            }
        }
    }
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
        let blank = prev.is_some_and(|x| x.kind == K::DocComment) && breaks > 1;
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
