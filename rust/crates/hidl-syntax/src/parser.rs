mod body;
mod declarations;
mod expressions;

use crate::{
    Ast, Diagnostic, Lexed, Node, NodeId, NodeKind as N, ParseResult, Span, Token, TokenKind as K,
};

pub fn parse(src: &str, lexed: Lexed, trivia: bool) -> ParseResult {
    // Keep the lossless token stream independent of contextual punctuation
    // splitting and trivia filtering in the grammar cursor.
    let compact;
    let tokens = if trivia {
        compact = lexed
            .tokens
            .iter()
            .copied()
            .filter(|t| !t.kind.is_trivia())
            .collect::<Vec<_>>();
        &compact
    } else {
        &lexed.tokens
    };
    // Avoid rescanning the rest of the file for each unmatched '(' or '['.
    let mut matching = vec![None; tokens.len()];
    let (mut parens, mut brackets) = (Vec::new(), Vec::new());
    for (i, t) in tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| t.kind == K::Punctuation)
    {
        let open = match t.span.text(src) {
            Some("(") => {
                parens.push(i);
                continue;
            }
            Some("[") => {
                brackets.push(i);
                continue;
            }
            Some(")") => parens.pop(),
            Some("]") => brackets.pop(),
            _ => continue,
        };
        if let Some(j) = open {
            matching[j] = Some(i);
        }
    }
    let mut p = Parser {
        src,
        tokens,
        matching,
        pos: 0,
        split: 0,
        last: 0,
        nodes: vec![],
        pending: vec![],
        errors: lexed.errors,
        depth: 0,
        functions: 0,
        loops: 0,
        quotes: 0,
        in_world: false,
    };
    p.file();
    let root = p.finish(
        Mark {
            start: 0,
            children: 0,
        },
        N::File,
        None,
        None,
    );
    p.nodes[root].span.end = src.len();
    p.errors.sort_by_key(|d| (d.span.start, d.code));
    let Parser { errors, nodes, .. } = p;
    ParseResult {
        ast: std::sync::Arc::new(Ast {
            root,
            nodes,
            tokens: lexed.tokens,
            source: src.into(),
            clean: errors.is_empty(),
        }),
        errors,
    }
}

#[derive(Clone, Copy)]
struct Mark {
    start: usize,
    children: usize,
}

struct Parser<'a> {
    src: &'a str,
    tokens: &'a [Token],
    split: usize,
    matching: Vec<Option<usize>>,
    pos: usize,
    last: usize,
    nodes: Vec<Node>,
    pending: Vec<NodeId>,
    errors: Vec<Diagnostic>,
    depth: usize,
    functions: usize,
    loops: usize,
    quotes: usize,
    in_world: bool,
}

impl<'a> Parser<'a> {
    fn mark(&self) -> Mark {
        Mark {
            start: self.span().start,
            children: self.pending.len(),
        }
    }
    fn finish(&mut self, m: Mark, kind: N, name: Option<Span>, operator: Option<Span>) -> NodeId {
        let id = self.nodes.len();
        // A missing child can have a zero-width span at the next token,
        // beyond the last consumed byte when intervening trivia is present.
        let children = self.pending.split_off(m.children);
        let end = children
            .iter()
            .map(|&child| self.nodes[child].span.end)
            .fold(self.last.max(m.start), usize::max);
        self.nodes.push(Node {
            kind,
            span: Span::new(m.start, end),
            name,
            operator,
            children,
        });
        self.pending.push(id);
        id
    }
    fn end(&mut self, m: Mark, kind: N) {
        self.finish(m, kind, None, None);
    }
    fn named(&mut self, m: Mark, kind: N, name: Option<Span>) {
        self.finish(m, kind, name, None);
    }
    fn token(&self, n: usize) -> Token {
        let mut t = self.tokens[(self.pos + n).min(self.tokens.len() - 1)];
        if n == 0 {
            t.span.start += self.split;
        }
        t
    }
    fn span(&self) -> Span {
        self.token(0).span
    }
    fn kind(&self) -> K {
        self.token(0).kind
    }
    fn eof(&self) -> bool {
        self.kind() == K::Eof
    }
    fn look(&self, n: usize) -> &'a str {
        let t = self.token(n);
        // The interpolation delimiters are not ordinary body punctuation.
        match t.kind {
            K::HoleStart | K::HoleEnd | K::Text | K::InterpolationEnd => "\0",
            _ => &self.src[t.span.start..t.span.end],
        }
    }
    fn word(&self) -> &'a str {
        self.look(0)
    }
    fn at(&self, s: &str) -> bool {
        self.word() == s
    }
    fn bump(&mut self) -> Span {
        let s = self.span();
        if !self.eof() {
            self.pos += 1;
            self.split = 0;
            self.last = s.end;
        }
        s
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.at(s) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn eat_split(&mut self, s: &str, compound: &str) -> bool {
        if self.eat(s) {
            true
        } else if self.at(compound) {
            self.split += s.len();
            self.last = self.span().start;
            true
        } else {
            false
        }
    }
    fn error(&mut self, code: &'static str, msg: impl Into<String>) {
        self.errors.push(Diagnostic::new(code, self.span(), msg));
    }
    fn require(&mut self, s: &str) {
        if !self.eat(s) {
            self.error("P003", format!("Expected '{s}'"));
        }
    }
    fn ident(&mut self) -> Option<Span> {
        if self.kind() == K::Word {
            Some(self.bump())
        } else if self.at("`") {
            self.splice();
            None
        } else {
            self.error("P003", "Expected a name");
            None
        }
    }
    fn reserved(&self) -> bool {
        matches!(
            self.word(),
            "let"
                | "var"
                | "const"
                | "func"
                | "if"
                | "else"
                | "while"
                | "for"
                | "in"
                | "return"
                | "break"
                | "continue"
                | "true"
                | "false"
                | "null"
                | "this"
                | "new"
                | "try"
                | "await"
                | "comptime"
                | "switch"
                | "as"
                | "with"
                | "ref"
                | "quote"
        )
    }
    fn declaration_name(&mut self) -> Option<Span> {
        if self.reserved() {
            self.error("P003", "Expected an identifier, found a reserved word");
        }
        self.ident()
    }
    /// Whether the token `n` ahead can be a name. In a scene or a prefab a text
    /// can, as Horizon reads it.
    fn names(&self, n: usize) -> bool {
        match self.token(n).kind {
            K::Word => true,
            K::String => self.in_world && !matches!(self.look(n), "\"\"" | "\""),
            _ => false,
        }
    }
    fn world_name(&mut self) -> Option<Span> {
        if self.kind() == K::String && self.names(0) {
            Some(self.bump())
        } else if self.in_world && self.at("\"\"") {
            self.error("P003", "A name can't be empty");
            self.bump();
            None
        } else {
            self.ident()
        }
    }
    fn path(&mut self) -> Option<Span> {
        let m = self.mark();
        let name = self.world_name();
        while self.at(".") && self.look(1) != "{" {
            self.bump();
            self.world_name();
        }
        self.named(m, N::Path, name);
        name
    }
    fn missing(&mut self, s: &'static str, opener: Option<Span>) {
        let pos = self.span().start;
        let mut d = Diagnostic::new(
            if opener.is_some() { "P001" } else { "P002" },
            Span::new(pos, pos),
            format!("Expected '{s}'"),
        );
        d.insert = Some(s);
        d.opener = opener;
        self.errors.push(d);
    }
    fn close(&mut self, s: &'static str, open: Span) {
        if !self.eat(s) {
            self.missing(s, Some(open));
        }
    }
    fn semi(&mut self) {
        if !self.eat(";")
            && !self.errors.last().is_some_and(|d| {
                d.span == self.span() && (self.eof() || d.code == "P003" && self.boundary())
            })
        {
            self.missing(";", None);
        }
    }
    fn progress(&mut self, start: usize) {
        if self.pos == start && !self.eof() {
            self.bump();
        }
    }
    fn boundary(&self) -> bool {
        self.eof()
            || self.kind() == K::HoleEnd
            || matches!(
                self.word(),
                ";" | "}" | ")" | "]" | "|" | "," | "let" | "var" | "const" | "func" | "return"
            )
    }
    fn comma(&mut self, close: &str) -> bool {
        if self.eat(",") {
            return true;
        }
        if self.at(close) || self.boundary() {
            return false;
        }
        self.missing(",", None);
        true
    }
    fn sequence(&mut self, close: &'static str, mut entry: impl FnMut(&mut Self)) {
        let open = self.bump();
        while !self.at(close) && !self.eof() {
            let pos = self.pos;
            entry(self);
            if self.pos == pos && !self.at(",") {
                break;
            }
            if !self.comma(close) {
                break;
            }
        }
        self.close(close, open);
    }
    // Cap nested descent independently of input size. Sibling lists, postfix
    // chains, operator runs and tree destruction are iterative.
    fn nested(&mut self, f: impl FnOnce(&mut Self)) {
        if self.depth >= 64 {
            self.error("P003", "Syntax nesting limit exceeded");
            self.bump();
            return;
        }
        self.depth += 1;
        f(self);
        self.depth -= 1;
    }
    fn in_function(&mut self, body: impl FnOnce(&mut Self)) {
        let loops = std::mem::take(&mut self.loops);
        self.functions += 1;
        body(self);
        self.functions -= 1;
        self.loops = loops;
    }
    fn file(&mut self) {
        let mut layout = false;
        for header in ["version", "layout", "loose", "namespace"] {
            if !self.at(header) {
                continue;
            }
            let m = self.mark();
            self.bump();
            match header {
                "version" => {
                    if self.kind() == K::Decimal {
                        self.bump();
                    } else {
                        self.error("P004", "Expected a schema revision");
                    }
                    self.eat(";");
                }
                "layout" => {
                    layout = true;
                    self.eat(";");
                }
                "loose" => self.semi(),
                _ => {
                    self.path();
                    self.semi();
                }
            }
            self.end(
                m,
                if header == "namespace" {
                    N::Namespace
                } else {
                    N::Header
                },
            );
        }
        while matches!(self.word(), "using" | "import") {
            let m = self.mark();
            let using = self.eat("using");
            let selection = if using {
                self.path();
                self.eat(".")
            } else {
                self.bump();
                true
            };
            if selection && self.at("{") {
                if self.look(1) == "}" {
                    self.error("P003", "Expected at least one imported name");
                }
                self.sequence("}", |p| {
                    let m = p.mark();
                    let n = p.ident();
                    p.named(m, N::Name, n);
                });
            } else if selection {
                self.error("P003", "Expected import selection");
            }
            if !using {
                self.require("from");
                if self.kind() == K::String {
                    self.bump();
                } else {
                    self.error("P003", "Expected import path");
                }
            }
            self.semi();
            self.end(m, if using { N::Using } else { N::Import });
        }
        let world = (self.at("scene") || self.at("prefab")) && matches!(self.look(1), "2d" | "3d")
            || self.at("prefab") && matches!(self.look(1), "{" | "entity" | "namespace" | ";" | "")
            || self.at("prefab") && self.look(2) == "{";
        if world {
            self.world_document();
            return;
        }
        let mut roots = 0;
        let mut projects = 0;
        let mut contracts = 0;
        while !self.eof() {
            let pos = self.pos;
            let previous = self.pending.len();
            self.statement(true, false);
            for &id in &self.pending[previous..] {
                let node = &self.nodes[id];
                let duplicate = match node.kind {
                    N::Layout => {
                        roots += 1;
                        layout && roots > 1
                    }
                    N::Project => {
                        projects += 1;
                        projects > 1
                    }
                    N::Contract => {
                        contracts += 1;
                        contracts > 1
                    }
                    _ => false,
                };
                if duplicate {
                    self.errors.push(Diagnostic::new(
                        "P004",
                        self.tokens[pos].span,
                        "Duplicate top-level construct",
                    ));
                }
            }
            self.progress(pos);
        }
        if layout && roots == 0 {
            self.error("P004", "Layout requires a root component");
        }
    }
    fn block(&mut self, items: bool, tail: bool) {
        if !self.at("{") {
            self.error("P003", "Expected block");
            return;
        }
        let m = self.mark();
        let open = self.bump();
        while !self.eof() && !self.at("}") && self.kind() != K::HoleEnd {
            let pos = self.pos;
            self.statement(items, tail);
            self.progress(pos);
        }
        self.close("}", open);
        self.end(m, N::Block);
    }
    fn statement(&mut self, items: bool, tail: bool) {
        self.nested(|p| p.statement_inner(items, tail));
    }
    fn statement_inner(&mut self, items: bool, tail: bool) {
        let m = self.mark();
        if self.kind() == K::Invalid {
            let directive = self.at("#");
            self.bump();
            if directive {
                while !self.boundary()
                    && !self.src[self.last..self.span().start].contains(['\n', '\r'])
                {
                    self.bump();
                }
            }
            self.end(m, N::Error);
            return;
        }
        self.annotations();
        if items && matches!(self.word(), "public" | "internal" | "private") {
            self.bump();
        }
        if self.declaration(m, items) {
            return;
        }
        let kind = match self.word() {
            "namespace" | "using" | "import" if items => {
                self.error("P004", "Misplaced or duplicate file header");
                self.bump();
                while !self.boundary() {
                    self.bump();
                }
                self.eat(";");
                N::Error
            }
            "{" => {
                self.block(false, true);
                return;
            }
            "return" | "break" | "continue" => {
                let kw = self.word();
                if kw == "return" && self.functions == 0 {
                    self.error("P005", "Return outside function");
                }
                if kw != "return" && self.loops == 0 {
                    self.error("P005", "Loop control outside loop");
                }
                self.bump();
                if kw == "return" && !self.at(";") {
                    self.expr();
                }
                self.semi();
                match kw {
                    "return" => N::Return,
                    "break" => N::Break,
                    _ => N::Continue,
                }
            }
            "par" if self.look(1) == "for" => {
                let par_op = self.bump();
                self.bump();
                self.condition(true);
                self.loops += 1;
                self.statement(false, false);
                self.loops -= 1;
                self.finish(m, N::For, None, Some(par_op));
                return;
            }
            "if" | "while" | "for" => {
                let kw = self.word();
                self.bump();
                self.condition(kw == "for");
                if kw != "if" {
                    self.loops += 1;
                }
                self.statement(false, false);
                if kw != "if" {
                    self.loops -= 1;
                }
                if kw == "if" && self.eat("else") {
                    self.statement(false, false);
                }
                match kw {
                    "if" => N::If,
                    "while" => N::While,
                    _ => N::For,
                }
            }
            _ => {
                let pos = self.pos;
                self.expr();
                if pos == self.pos {
                    self.eat(";");
                    self.end(m, N::Error);
                    return;
                }
                let lhs = &self.nodes[*self.pending.last().unwrap()];
                if matches!(self.word(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
                    if !matches!(lhs.kind, N::Name | N::Member | N::Index) {
                        self.errors.push(Diagnostic::new(
                            "P005",
                            lhs.span,
                            "Invalid assignment target",
                        ));
                    }
                    let op = self.bump();
                    self.expr();
                    self.semi();
                    self.finish(m, N::Assignment, None, Some(op));
                    return;
                }
                if items && lhs.kind == N::Construction && !self.at(";") {
                    self.end(m, N::Layout);
                    return;
                }
                if tail && self.at("}") {
                    N::Tail
                } else {
                    self.semi();
                    N::Statement
                }
            }
        };
        self.end(m, kind);
    }
    fn condition(&mut self, iteration: bool) {
        if iteration && !self.at("(") {
            let m = self.mark();
            let name = self.ident();
            if self.eat(",") {
                self.ident();
            }
            self.named(m, N::Pattern, name);
            self.require("in");
            self.before_body();
            return;
        }
        let open = self.span();
        self.require("(");
        if iteration {
            let m = self.mark();
            let name = self.ident();
            if self.eat(",") {
                self.ident();
            }
            self.named(m, N::Pattern, name);
            self.require("in");
        }
        self.expr();
        self.close(")", open);
    }
}
