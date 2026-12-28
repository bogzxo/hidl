use crate::{Ast, NodeKind as N, ParseOptions, Span, Token, TokenKind as K, lex, parse};
use std::collections::{BTreeMap, BTreeSet};

mod long;
mod part;
pub use part::{Change, finished_at, format_part};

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
    let Some(mut text) = laid_out(ast) else {
        return ast.source().to_owned();
    };
    // Every step breaks each line that is too long at its loosest place, so it is over with the innermost brackets.
    while long::is_long(&text) {
        let tree = parse(&text, FULL).ast;
        let Some(broken) = long::broken(&tree) else {
            break;
        };
        let after = parse(&broken, FULL);
        if !after.errors.is_empty() || !equivalent(&tree, &after.ast) {
            break;
        }
        match laid_out(&after.ast) {
            Some(next) if next.lines().count() > text.lines().count() => text = next,
            _ => break,
        }
    }
    text
}

/// The file with every token in its place, and with the line breaks it has. `None` if that would change what it says.
fn laid_out(ast: &Ast) -> Option<String> {
    let src = ast.source();
    if !ast.clean {
        return None;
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
            || layout.needless.contains(&t.span.start)
        {
            continue;
        }
        let text = t.span.text(src)?;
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
            let end = src[t.span.end..].find("*/")?;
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
        return Some(writer.out);
    }
    // Never turn two separate punctuation tokens into an operator or
    // silently change a doc comment into a trailing comment.
    let after = parse(&writer.out, FULL);
    if !after.errors.is_empty()
        || !equivalent(ast, &after.ast)
        || !comments(tokens, src).eq(comments(&after.ast.tokens, &writer.out))
    {
        return None;
    }
    Some(writer.out)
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
    entries: BTreeSet<usize>,
    /// The ends of the entries that get a comma.
    ends: BTreeSet<usize>,
    /// The commas that are there, wherever they stand.
    commas: BTreeSet<usize>,
    /// The semicolons behind the brace of a `match` that is a statement of its own.
    needless: BTreeSet<usize>,
    /// The commas between the types in `map<text, int>` and between the cases of an arm, which never end a line.
    between_types: BTreeSet<usize>,
    /// The opening brackets that have their closing one on a line of its own.
    wide: BTreeSet<usize>,
    /// The opening braces of blocks. A comma in one is part of a statement, as in `for i, x in xs`.
    blocks: BTreeSet<usize>,
    /// Where the statement or the function of a block begins, by the brace of the block.
    bodies: BTreeMap<usize, usize>,
    begins: BTreeSet<usize>,
    /// What stands between the `if`, `while` or `for` and its block.
    heads: BTreeSet<usize>,
    interpolations: BTreeMap<usize, usize>,
    /// The ends of annotations, which may have a line of their own.
    annotations: BTreeSet<usize>,
    /// Where a rule of a function begins, `requires amount > 0`, and the arrow behind the last one. Each has a line of its own.
    rules: BTreeSet<usize>,
    /// What stands behind `catch (error)`. No bracket of it belongs to the one in front, as in a call.
    apart: BTreeSet<usize>,
}

impl Layout {
    fn new(ast: &Ast, tokens: &[Token]) -> Self {
        let src = ast.source();
        let mut l = Self::default();
        let mut generic = 0;
        let mut opens = BTreeSet::new();
        l.entries(ast);
        l.statements(ast);
        // `@if(…)`, whose word has a space in front of the bracket everywhere else.
        let words: Vec<_> = tokens.iter().filter(|token| !token.kind.is_trivia()).collect();
        for [at, word, open] in words.array_windows() {
            if at.span.text(src) == Some("@") && word.kind == K::Word && open.span.text(src) == Some("(") {
                l.tight_left.insert(open.span.start);
            }
        }
        for n in &ast.nodes {
            let Span { start, end } = n.span;
            if n.kind != N::Lambda {
                let blocks = n.children.iter().map(|&id| &ast.nodes[id]).filter(|child| child.kind == N::Block);
                for block in blocks {
                    l.bodies.insert(block.span.start, start);
                    l.begins.insert(start);
                }
            }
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
                N::Block => {
                    l.blocks.insert(start);
                    // Whatever word a statement starts with, it has a line of its own.
                    let after = n.children.iter().skip(1);
                    l.entries.extend(after.map(|id| ast.nodes[*id].span.start));
                }
                N::Interpolation => {
                    l.interpolations.insert(start, end);
                }
                // `async (n: int) => …`, which would be a call without the space.
                N::Lambda if let Some(word) = n.operator => {
                    let i = tokens.partition_point(|t| t.span.start < word.end);
                    l.apart.extend(tokens[i..].iter().find(|t| !t.kind.is_trivia()).map(|t| t.span.start));
                }
                // `1 to (n)`, which would be a call without the space.
                N::Range | N::Slice | N::Limits if let Some(to) = n.operator.filter(|to| to.text(src) == Some("to")) => {
                    let i = tokens.partition_point(|t| t.span.start < to.end);
                    l.apart.extend(tokens[i..].iter().find(|t| !t.kind.is_trivia()).map(|t| t.span.start));
                }
                N::Annotation => {
                    l.annotations.insert(end);
                }
                N::Rule => {
                    // `requires (a || b)`, which would be a call without the space.
                    l.apart.extend(n.children.iter().map(|&part| ast.nodes[part].span.start));
                    if n.operator.and_then(|word| word.text(src)) != Some("invariant") {
                        l.rules.insert(start);
                    }
                    l.head(ast, n.span);
                }
                // The body stands below the rules and not behind the last one.
                N::Function if let Some(&rule) = n.children.iter().rfind(|&&part| ast.nodes[part].kind == N::Rule) => {
                    let last = ast.nodes[rule].span.end;
                    let i = tokens.partition_point(|t| t.span.start < last);
                    if let Some(body) = tokens[i..].iter().find(|t| !t.kind.is_trivia()) {
                        let is_arrow = body.span.text(src) == Some("=>");
                        if is_arrow { &mut l.rules } else { &mut l.entries }.insert(body.span.start);
                    }
                }
                // `landed(n) when (n > 1 || is_first) => …`, which would be a call without the space.
                N::Arm => {
                    // `1, 2 => …` is one arm, so its commas end no line.
                    for &pattern in n.children.iter().filter(|&&child| ast.nodes[child].kind == N::Pattern) {
                        l.between_types.extend(comma_after(ast, ast.nodes[pattern].span.end).map(|comma| comma + 1));
                    }
                    let guard = n.children.iter().find(|&&child| ast.nodes[child].kind != N::Pattern);
                    l.apart.extend(guard.filter(|_| n.children.len() > 2).map(|&guard| ast.nodes[guard].span.start));
                }
                N::Try => {
                    l.apart.extend(n.children.get(1).map(|&second| ast.nodes[second].span.start));
                }
                N::If | N::While | N::For => {
                    // The comma of `for i, note in notes` ends no entry of a layout.
                    if n.kind == N::For && let Some(&pattern) = n.children.first() {
                        let names = ast.tokens_in(ast.nodes[pattern].span).iter();
                        l.between_types.extend(names.filter(|t| t.span.text(src) == Some(",")).map(|t| t.span.end));
                    }
                    // `once (a) { … }`, which would be a call without the space.
                    if let Some(word) = n.operator {
                        let i = tokens.partition_point(|t| t.span.start < word.end);
                        l.apart.extend(tokens[i..].iter().find(|t| !t.kind.is_trivia()).map(|t| t.span.start));
                    }
                    let block = n.children.iter().map(|&id| &ast.nodes[id]).find(|child| child.kind == N::Block);
                    if let Some(block) = block {
                        l.head(ast, Span::new(start, block.span.start));
                    }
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
            } else if generic > 0 && t.span.text(src) == Some(",") {
                l.between_types.insert(t.span.end);
            }
        }
        l.brackets(ast, tokens);
        l
    }

    /// What goes on in the next line in here stands apart from what comes below.
    fn head(&mut self, ast: &Ast, within: Span) {
        let mut depth = 0;
        for t in ast.tokens_in(within) {
            let word = t.span.text(ast.source()).filter(|_| t.kind == K::Punctuation);
            depth -= usize::from(word == Some("}")).min(depth);
            if depth == 0 && !t.kind.is_trivia() {
                self.heads.insert(t.span.start);
            }
            depth += usize::from(word == Some("{"));
        }
    }

    /// Finds out which brackets go over several lines: those that do so
    /// already, and code with more than one statement or member in one line.
    /// What is listed in them ends with a comma then.
    fn brackets(&mut self, ast: &Ast, tokens: &[Token]) {
        let src = ast.source();
        // The braces of code, and of what else has no comma at its end.
        let mut code = BTreeSet::new();
        for node in &ast.nodes {
            let kind = |id: &usize| ast.nodes[*id].kind;
            let head = |id: &&usize| {
                matches!(
                    kind(id),
                    N::Parameter
                        | N::Type
                        | N::Limits
                        | N::TypeParameter
                        | N::Reference
                        | N::Argument
                        | N::Annotation
                )
            };
            let members = node.children.iter().filter(|id| !head(id));
            let start = match node.kind {
                N::Block => Some(node.span.start),
                N::Table => {
                    let mut tokens = ast.tokens_in(node.span).iter();
                    let open = tokens.find(|t| t.span.text(src) == Some("{"));
                    open.map(|t| t.span.start)
                }
                N::Class | N::Extend | N::Interface | N::Shape => {
                    let last = node.children.last().map(kind);
                    if node.kind == N::Shape && matches!(last, Some(N::Field | N::Rule)) {
                        continue;
                    }
                    let first = members.clone().next().map(|id| ast.nodes[*id].span.start);
                    let before = Span::new(node.span.start, first.unwrap_or(node.span.start));
                    let mut tokens = ast.tokens_in(before).iter().rev();
                    let open = tokens.find(|t| t.span.text(src) == Some("{"));
                    open.map(|t| t.span.start)
                }
                _ => None,
            };
            if let Some(start) = start {
                code.insert(start);
                if members.clone().count() > 1 || members.clone().any(|&id| has_rules(ast, id)) {
                    self.wide.insert(start);
                }
            }
        }
        // The opening bracket, where what follows it starts, and whether
        // braces in it go over several lines.
        let mut open: Vec<(Token, Option<usize>, bool)> = Vec::new();
        let mut last = 0;
        for t in tokens.iter().filter(|t| !t.kind.is_trivia()) {
            let word = t.span.text(src).unwrap_or_default();
            if self.commas.contains(&t.span.start) {
                continue;
            }
            if let Some((_, next @ None, _)) = open.last_mut() {
                *next = Some(t.span.start);
            }
            if matches!(word, "}" | ")" | "]") && t.kind == K::Punctuation {
                let Some((bracket, next, inner)) = open.pop() else {
                    return;
                };
                let Span { start, end } = bracket.span;
                let brace = bracket.span.text(src) == Some("{");
                let next = if brace {
                    t.span.start
                } else {
                    next.unwrap_or(end)
                };
                if last != end && (inner && brace || src[end..next].contains(['\n', '\r'])) {
                    self.wide.insert(start);
                }
                if let Some((_, _, outer)) = open.last_mut() {
                    *outer |= inner || self.wide.contains(&start);
                }
                let listed = word != ")" && !code.contains(&start);
                if listed
                    && last != end
                    && self.wide.contains(&start)
                    && !src[..last].ends_with(',')
                {
                    self.ends.insert(last);
                }
            } else if matches!(word, "{" | "(" | "[") && t.kind == K::Punctuation {
                open.push((*t, None, false));
            }
            last = t.span.end;
        }
    }

    /// A `match` that is a statement ends with its brace. At the end of a block a `;` says that it isn't the value.
    fn statements(&mut self, ast: &Ast) {
        for n in ast.nodes.iter().filter(|n| matches!(n.kind, N::Block | N::File)) {
            let ends = n.children.len() - usize::from(n.kind == N::Block && !n.children.is_empty());
            for &id in &n.children[..ends] {
                let statement = &ast.nodes[id];
                let Some(&value) = statement.children.last() else {
                    continue;
                };
                let (end, close) = (statement.span.end, ast.nodes[value].span.end);
                if statement.kind == N::Statement && ast.nodes[value].kind == N::Switch {
                    self.breaks.insert(close);
                    if end > close {
                        self.needless.insert(end - 1);
                    }
                }
            }
        }
    }

    /// Puts every entry of a scene or prefab on a line of its own, with a comma after it, but leaves a body with a
    /// single value in one line. Entities beside each other in no brackets are declarations, which have no comma.
    fn entries(&mut self, ast: &Ast) {
        let mut todo: Vec<_> = document(ast).into_iter().collect();
        while let Some(id) = todo.pop() {
            let node = &ast.nodes[id];
            todo.extend(&node.children);
            let body = node.kind == N::Body;
            if !body && !matches!(node.kind, N::Scene | N::Prefab) {
                continue;
            }
            let bodies = |id: usize| {
                let inner = &ast.nodes[id].children;
                inner.iter().any(|&id| ast.nodes[id].kind == N::Body)
            };
            let several = match node.children[..] {
                [only] => bodies(only) || ast.nodes[only].children.iter().any(|&id| bodies(id)),
                _ => node.children.len() > 1,
            };
            if body && several {
                self.wide.insert(node.span.start);
            }
            for (i, &child) in node.children.iter().enumerate() {
                let Span { start, end } = ast.nodes[child].span;
                if ast.nodes[child].kind == N::Body {
                    continue;
                }
                if !body || several {
                    self.entries.insert(start);
                }
                if body && i + 1 < node.children.len() {
                    self.ends.insert(end);
                }
                self.commas.extend(comma_after(ast, end));
            }
        }
    }
}

/// Whether a function has a rule in front of its body, which takes a line of its own.
fn has_rules(ast: &Ast, id: usize) -> bool {
    let node = &ast.nodes[id];
    let is_part = |&part: &usize| node.kind == N::Static && has_rules(ast, part) || node.kind == N::Function && ast.nodes[part].kind == N::Rule;
    node.children.iter().any(is_part)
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

/// A bracket that is open.
struct Bracket {
    brace: bool,
    /// Whether it holds statements.
    block: bool,
    wide: bool,
    /// The indentation outside.
    outside: usize,
    /// The indentation of the line it is in.
    line: usize,
}

#[derive(Default)]
struct Writer {
    out: String,
    indent: usize,
    /// The indentation of the line that is written.
    line: usize,
    /// The indentation of the lines in which statements and functions with a block begin.
    begins: BTreeMap<usize, usize>,
    open: Vec<Bracket>,
}

/// Whether a line may start with this in the middle of an expression.
fn goes_on(word: &str) -> bool {
    matches!(
        word,
        "." | "?." | "&&" | "||" | "??" | "?" | "+" | "-" | "*" | "/" | "%" | "==" | "!="
    )
}

/// Whether an expression goes on in the next line behind this.
fn leaves_open(word: &str) -> bool {
    matches!(
        word,
        "&&" | "||" | "??" | "?" | "+" | "-" | "*" | "/" | "%" | "==" | "!=" | "=" | "=>"
    )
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
        // A block comment that has its line for itself keeps it, whatever comes below, and so does one behind the end of an
        // entry or of a statement.
        let comment_line = breaks > 0
            && prev.is_some_and(|x| x.kind == K::BlockComment)
            && self.out.strip_suffix(p).is_some_and(|before| {
                before.trim_end_matches(' ').ends_with(['\n', ',', ';']) || before.trim().is_empty()
            });
        let closing = matches!(word, "}" | ")" | "]") && t.kind == K::Punctuation;
        let opened = matches!(p, "{" | "(" | "[");
        let blank = breaks > 1 && !opened && !closing;
        let entry = l.entries.contains(&start)
            && prev.is_some_and(|x| !x.kind.is_trivia() || breaks > 0 || gap.contains(','));
        let wide = self.open.last().is_some_and(|b| b.wide);
        let brace = self.open.last().is_some_and(|b| b.brace);
        let block = self.open.last().is_some_and(|b| b.block);
        let listed = !wide && !self.open.is_empty();
        // A line that ended in the middle of an expression does so again.
        let within = breaks > 0
            && !t.kind.is_trivia()
            && !closing
            && !opened
            && word != "{"
            && match p {
                ";" => false,
                "," => listed,
                "}" => goes_on(word) && !matches!(word, "+" | "-") || word == ":" && l.ternary.contains(&start),
                "?" if l.tight_left.contains(&(prev_end - 1)) => goes_on(word),
                _ if line_comment => goes_on(word) && !matches!(word, "+" | "-"),
                _ => {
                    goes_on(word)
                        || leaves_open(p)
                        || word == ":" && l.ternary.contains(&start)
                        || p == ":" && l.ternary.contains(&(prev_end - 1))
                }
            };
        let mut indent = self.indent;
        if closing && let Some(bracket) = self.open.pop() {
            self.indent = bracket.outside;
            indent = if wide { bracket.line } else { self.indent };
            // What opens behind it belongs to the line this began in.
            self.line = bracket.line;
        } else if within || listed {
            // What a condition goes on with stands apart from the block below it.
            indent += 1 + usize::from(within && l.heads.contains(&start));
        } else if l.rules.contains(&start) {
            indent += 1;
        }
        let newline = if t.kind.is_trivia() {
            line_comment || breaks > 0 || t.kind == K::DocComment
        } else {
            line_comment
                || comment_line
                || entry
                || l.rules.contains(&start)
                || l.breaks.contains(&prev_end)
                || breaks > 0 && l.annotations.contains(&prev_end)
                || p == ";" && (!closing || wide)
                || within
                || wide && opened != closing
                || wide && p == "," && !block && !l.between_types.contains(&prev_end) && (brace || breaks > 0)
                || (p == "}"
                    && !matches!(
                        word,
                        ";" | ","
                            | ")"
                            | "]"
                            | "}"
                            | "."
                            | "?."
                            | "else"
                            | "catch"
                            | "from"
                            | "="
                            | "("
                            | "["
                            | ":"
                            | "?"
                            | "??"
                            | "with"
                            | "as"
                            | "is"
                    ))
        };
        if let Some(previous) = prev {
            if newline {
                self.out.push('\n');
                if blank && !within {
                    self.out.push('\n');
                }
                indent = indent.saturating_sub(usize::from(l.access.contains(&start)));
                self.line = indent;
                self.out.extend(std::iter::repeat_n(' ', 4 * indent));
            } else if t.kind.is_trivia()
                || previous.kind.is_trivia()
                || needs_space(l, previous, p, word, start)
            {
                self.out.push(' ');
            }
        }
        if l.begins.contains(&start) {
            self.begins.insert(start, self.line);
        }
        self.out.push_str(word);
        if l.ends.contains(&t.span.end) && !t.kind.is_trivia() {
            self.out.push(',');
        }
        if matches!(word, "{" | "(" | "[") && t.kind == K::Punctuation {
            let wide = l.wide.contains(&start);
            // A block belongs to where its statement began, and not to the last line of a long condition.
            let begin = l.bodies.get(&start).and_then(|begin| self.begins.get(begin));
            let line = begin.map_or(self.line, |&line| line);
            self.open.push(Bracket {
                brace: word == "{",
                block: l.blocks.contains(&start),
                wide,
                outside: self.indent,
                line,
            });
            if wide {
                self.indent = line + 1;
            }
        }
    }
}

fn needs_space(l: &Layout, prev: Token, p: &str, word: &str, start: usize) -> bool {
    if l.apart.contains(&start) {
        return true;
    }
    if l.tight_left.contains(&start) || l.tight_right.contains(&prev.span.start) {
        return false;
    }
    if word == ":" {
        return l.ternary.contains(&start);
    }
    // An open end, `money: int in 0.. = 5`. Without the space it would read like a range that ends with the 5.
    if p == ".." && word == "=" || p == "in" && word == ".." {
        return true;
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
        // Behind the types of a call, and not in a comparison.
        let types = p == ">" && l.tight_left.contains(&prev.span.start);
        return !matches!(prev.kind, K::Word) && !matches!(p, ")" | "]" | "}") && !types
            || matches!(
                p,
                "if" | "for"
                    | "while"
                    | "switch"
                    | "return"
                    | "let"
                    | "var"
                    | "in"
                    | "await"
                    | "try"
                    | "catch"
                    | "throw"
                    | "assert"
                    | "else"
            );
    }
    if word == "["
        && (prev.kind == K::Word || matches!(p, ")" | "]" | "}"))
        && !matches!(p, "return" | "throw" | "assert" | "in" | "await" | "else" | "try")
    {
        return false;
    }
    if word == "!" && !l.tight_right.contains(&start) {
        return false;
    }
    true
}
