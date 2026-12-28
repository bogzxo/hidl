mod body;
mod declarations;
mod expressions;
mod habits;

use crate::lexer::{Scanned, Tok};
use crate::tree::{Nodes, Short, Small};
use crate::{Ast, Diagnostic, NodeId, NodeKind as N, ParseResult, Span, TokenKind as K};
use std::borrow::Cow;
use std::collections::HashSet;

pub(crate) fn parse(src: &str, scanned: Scanned, trivia: bool) -> ParseResult {
    // Keep the lossless token stream independent of contextual punctuation
    // splitting and trivia filtering in the grammar cursor.
    let Scanned { tokens, errors } = scanned;
    let joined = crate::lexer::over_lines(src, &tokens, &errors);
    let (nodes, errors) = if let Some(joined) = joined {
        read(src, &joined.tokens, joined.errors)
    } else if trivia {
        let compact: Vec<_> = tokens
            .iter()
            .copied()
            .filter(|t| !t.kind.is_trivia())
            .collect();
        read(src, &compact, errors)
    } else {
        read(src, &tokens, errors)
    };
    ParseResult {
        ast: std::sync::Arc::new(Ast {
            root: nodes.root(),
            deepest: nodes.deepest,
            nodes: nodes.owned(),
            tokens: tokens.into_iter().map(Into::into).collect(),
            source: src.into(),
            clean: errors.is_empty(),
        }),
        errors,
    }
}

/// Whether nothing that a script declares can have this name. As a key and behind a dot every word is fine.
pub fn is_reserved(word: &str) -> bool {
    matches!(word, "let" | "var" | "const" | "func" | "if" | "else" | "while" | "for" | "in" | "return" | "throw" | "break" | "continue" | "true" | "false" | "null" | "this" | "new" | "try" | "catch" | "await" | "comptime" | "as" | "with" | "ref")
}

/// Whether something that is declared can have this name.
pub fn is_name(word: &str) -> bool {
    let begins = word.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_');
    begins && !is_reserved(word) && word.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// The grammar. `tokens` has neither blanks nor comments.
pub(crate) fn read(src: &str, tokens: &[Tok], errors: Vec<Diagnostic>) -> (Nodes, Vec<Diagnostic>) {
    // Avoid rescanning the rest of the file for each unmatched '(' or '['.
    // Nothing is closed by the first token, so zero stands for none.
    let mut matching = vec![0; tokens.len()];
    let (mut parens, mut brackets) = (Vec::new(), Vec::new());
    for (i, t) in tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| t.kind == K::Punctuation)
    {
        let open = match src.as_bytes()[t.start as usize] {
            b'(' => {
                parens.push(i);
                continue;
            }
            b'[' => {
                brackets.push(i);
                continue;
            }
            b')' => parens.pop(),
            b']' => brackets.pop(),
            _ => continue,
        };
        if let Some(j) = open {
            matching[j] = i as u32;
        }
    }
    let mut p = Parser {
        src,
        tokens,
        matching,
        pos: 0,
        now: tokens[0],
        word: "",
        last: 0,
        nodes: Nodes::with_room(tokens.len()),
        levels: Vec::with_capacity(tokens.len()),
        pending: vec![],
        errors,
        depth: 0,
        functions: 0,
        loops: 0,
        in_world: false,
        layout: false,
        siblings: HashSet::new(),
    };
    p.word = p.text(p.now);
    p.file();
    let start = Mark {
        start: 0,
        children: 0,
    };
    let root = p.finish(start, N::File, None, None);
    p.nodes.list[root].end = src.len() as u32;
    p.errors.sort_by_key(|d| (d.span.start, d.code));
    // What stands in a wrong place can be looked at again as something else.
    p.errors.dedup_by(|a, b| a.span == b.span && a.message == b.message);
    (p.nodes, p.errors)
}

/// How long a chain may be, such as `a + b + c`, `a.b().c()` or a row of `else if`. Every part is in the next one.
const LINKS: u16 = 250;
const TOO_LONG: &str = "The expression exceeds the limit of 100 chained parts.";
const SPLIT: &str = "Move a part to a variable, for example `let part = …;`, or to a function.";

#[derive(Clone, Copy)]
struct Mark {
    start: usize,
    children: usize,
}

struct Parser<'a> {
    src: &'a str,
    tokens: &'a [Tok],
    /// The closing bracket of each opening one, or zero.
    matching: Vec<u32>,
    pos: usize,
    /// The token at `pos` without the part that was split off, and its text.
    now: Tok,
    word: &'a str,
    last: usize,
    nodes: Nodes,
    /// How many nodes are in each other below each of them, with it.
    levels: Vec<u16>,
    pending: Vec<u32>,
    errors: Vec<Diagnostic>,
    depth: usize,
    functions: usize,
    loops: usize,
    in_world: bool,
    /// Whether the file starts with `layout`. Only there are styles.
    layout: bool,
    /// The names of entities and components, with where the body they are in starts.
    siblings: HashSet<(usize, Cow<'a, str>)>,
}

impl<'a> Parser<'a> {
    fn mark(&self) -> Mark {
        Mark {
            start: self.span().start,
            children: self.pending.len(),
        }
    }
    fn finish(&mut self, m: Mark, kind: N, name: Option<Span>, operator: Option<Span>) -> NodeId {
        let id = self.nodes.list.len();
        let below = self.pending[m.children..].iter().map(|&child| self.levels[child as usize]).max();
        let mut level = below.unwrap_or(0) + 1;
        let mut kind = kind;
        if level > LINKS && matches!(kind, N::Binary | N::Call | N::Member | N::Index | N::Slice | N::Cast | N::With | N::Switch | N::If) {
            // Whoever walks through the tree goes down into the first of them. So it ends here, and the next part begins.
            if !self.errors.iter().any(|known| known.message.starts_with(TOO_LONG)) {
                let whole = Span::new(m.start, self.last.max(m.start));
                self.errors.push(Diagnostic::new("P003", whole, format!("{TOO_LONG} {SPLIT}")));
            }
            self.pending.truncate(m.children);
            (level, kind) = (1, N::Error);
        }
        self.levels.push(level);
        self.nodes.deepest = self.nodes.deepest.max(level);
        // A missing child can have a zero-width span at the next token,
        // beyond the last consumed byte when intervening trivia is present.
        let children = &self.pending[m.children..];
        let end = children
            .iter()
            .map(|&child| self.nodes.list[child as usize].end)
            .fold(self.last.max(m.start) as u32, u32::max);
        let first = self.nodes.links.len() as u32;
        self.nodes.links.extend_from_slice(children);
        self.nodes.list.push(Small {
            kind,
            start: m.start as u32,
            end,
            name: Short::new(name),
            operator: Short::new(operator),
            first,
            count: children.len() as u32,
        });
        self.pending.truncate(m.children);
        self.pending.push(id as u32);
        id
    }
    /// The node that was finished last, if it has no parent yet.
    fn latest(&self) -> Option<Small> {
        self.pending.last().map(|&id| self.nodes.list[id as usize])
    }
    fn end(&mut self, m: Mark, kind: N) {
        self.finish(m, kind, None, None);
    }
    fn named(&mut self, m: Mark, kind: N, name: Option<Span>) {
        self.finish(m, kind, name, None);
    }
    fn token(&self, n: usize) -> Tok {
        if n == 0 {
            return self.now;
        }
        self.tokens[(self.pos + n).min(self.tokens.len() - 1)]
    }
    /// Where the bracket that opens at the token `pos` is closed.
    fn closing(&self, pos: usize) -> Option<usize> {
        self.matching
            .get(pos)
            .filter(|&&i| i > 0)
            .map(|&i| i as usize)
    }
    fn span(&self) -> Span {
        self.token(0).span()
    }
    fn kind(&self) -> K {
        self.token(0).kind
    }
    fn eof(&self) -> bool {
        self.kind() == K::Eof
    }
    fn look(&self, n: usize) -> &'a str {
        if n == 0 {
            self.word
        } else {
            self.text(self.token(n))
        }
    }
    fn text(&self, t: Tok) -> &'a str {
        // The interpolation delimiters are not ordinary body punctuation.
        match t.kind {
            K::HoleStart | K::HoleEnd | K::Text | K::InterpolationEnd => "\0",
            _ => &self.src[t.start as usize..t.end as usize],
        }
    }
    fn word(&self) -> &'a str {
        self.word
    }
    fn at(&self, s: &str) -> bool {
        self.word() == s
    }
    fn bump(&mut self) -> Span {
        let s = self.span();
        if !self.eof() {
            self.pos += 1;
            self.now = self.tokens[self.pos];
            self.word = self.text(self.now);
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
            self.now.start += s.len() as u32;
            self.word = self.text(self.now);
            self.last = self.span().start;
            true
        } else {
            false
        }
    }
    fn error(&mut self, code: &'static str, msg: impl Into<String>) {
        // Where one thing is missed, the next one behind it is missed as well.
        if code == "P003" && self.errors.last().is_some_and(|last| last.code == code && last.span == self.span()) {
            return;
        }
        self.errors.push(Diagnostic::new(code, self.span(), msg));
    }
    fn require(&mut self, s: &str) {
        if !self.eat(s) {
            self.error("P003", format!("Expected '{s}'"));
        }
    }
    /// Whether a line begins here.
    fn begins_line(&self) -> bool {
        self.src[self.last..self.span().start].contains('\n')
    }
    fn ident(&mut self) -> Option<Span> {
        // Whoever is in the middle of a line has no name yet, and the next line begins with a word of the language.
        if self.kind() == K::Word && !(self.reserved() && self.begins_line() && self.look(1) != ":") {
            Some(self.bump())
        } else {
            self.error("P003", "Expected a name");
            None
        }
    }
    fn reserved(&self) -> bool {
        is_reserved(self.word())
    }
    fn declaration_name(&mut self) -> Option<Span> {
        if self.at("new") {
            let form = "Constructor parameters come after the class name, for example 'class Counter(step: int) { }'";
            self.old_word(None, form);
        } else if self.reserved() && !self.begins_line() {
            self.error("P003", format!("'{}' is a keyword and can't be used as a name", self.word()));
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
            self.error("P003", "Names can't be empty");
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
        // A separator belongs behind what it ends, which can be lines before
        // the next token.
        let pos = if opener.is_some() {
            self.span().start
        } else {
            self.last
        };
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
    /// A form HIDL had before. `new` replaces `span`, if that is all there is to it.
    fn old(&mut self, span: Span, new: Option<&'static str>, msg: impl Into<String>) {
        let mut d = Diagnostic::new("P007", span, msg);
        d.insert = new;
        self.errors.push(d);
    }
    fn old_word(&mut self, new: Option<&'static str>, msg: &str) {
        self.old(self.span(), new, msg);
    }
    fn semi(&mut self) {
        self.choice_from_habit();
        if self.eat(";") {
            return;
        }
        if self.at(",") {
            self.wrong(";", "Statements end with ';', not ','");
        } else if !self.errors.last().is_some_and(|d| {
            d.span == self.span() && (self.eof() || d.code == "P003" && self.boundary())
        }) {
            self.missing(";", None);
        }
    }
    /// The other separator stands where `s` belongs.
    fn wrong(&mut self, s: &'static str, msg: &str) {
        let mut d = Diagnostic::new("P002", self.span(), msg);
        d.insert = Some(s);
        self.errors.push(d);
        self.bump();
    }
    fn no_separator(&mut self, msg: &str) {
        self.wrong("", msg);
    }
    /// At the head of every loop that doesn't plainly begin with a `bump` or an `eat`. A turn that consumes nothing would come again and
    /// again, often with a message each time, until the memory of the computer is gone. Tests end there with the place. Whoever writes a
    /// program goes on behind the token, or at the end of the file behind the loop.
    fn goes_on(&mut self, last: &mut Option<u32>) -> bool {
        let here = self.now.start;
        if last.replace(here) != Some(here) {
            return true;
        }
        debug_assert!(false, "a loop of the parser consumes nothing at byte {here}, {:?}", self.word);
        self.bump();
        !self.eof()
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
        if self.at(";") && close == "}" {
            self.wrong(",", "Entries are separated by ',', not ';'");
            return true;
        }
        if self.at(close) || self.boundary() {
            return false;
        }
        // What is missing at the end of the entry is told, and the ',' behind that is no second mistake.
        let end = Span::new(self.last, self.last);
        if !self.errors.last().is_some_and(|d| d.code == "P003" && d.span == end) {
            self.missing(",", None);
        }
        true
    }
    /// Behind an entry of a body in braces. True when what stands here was named as wrong already, in the place of
    /// the entry's value, and then no ',' is missed before it.
    fn entry_end(&mut self) -> bool {
        if self.at("}") || self.comma("}") || self.eof() {
            return false;
        }
        let named = self.errors.last().is_some_and(|d| d.code == "P003" && d.span == self.span());
        if !named {
            self.missing(",", None);
        }
        named
    }
    fn sequence(&mut self, close: &'static str, mut entry: impl FnMut(&mut Self)) {
        let open = self.bump();
        let mut turn = None;
        while !self.at(close) && !self.eof() && self.goes_on(&mut turn) {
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
            self.error("P003", format!("Nesting is too deep. {SPLIT}"));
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
        for header in ["layout", "loose", "namespace"] {
            if !self.at(header) {
                continue;
            }
            let m = self.mark();
            self.bump();
            match header {
                "layout" => {
                    self.layout = true;
                    // `layout for Notebook`, the class whose members it shows.
                    if self.eat("for") {
                        self.path();
                    }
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
        let mut turn = None;
        while self.goes_on(&mut turn) {
            if self.import_from_habit() {
                continue;
            }
            let m = self.mark();
            let is_meant = self.using_from_habit();
            if !is_meant && !matches!(self.word(), "using" | "import") {
                break;
            }
            let using = is_meant || self.at("using");
            if using {
                self.bump();
            }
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
                let form = match using {
                    true => "Imported names require braces, for example 'using Game.{ Hero };'",
                    false => "Names imported from a file require braces, for example 'import { Hero } from \"hero.hor\";'",
                };
                self.error("P003", form);
                if self.kind() == K::String {
                    self.bump();
                    self.eat(";");
                    self.end(m, N::Import);
                    continue;
                }
            }
            if !using {
                self.require("from");
                if self.kind() == K::String {
                    self.bump();
                } else {
                    self.error("P003", "Expected an import path");
                }
            }
            self.semi();
            self.end(m, if using { N::Using } else { N::Import });
        }
        let world = (self.at("scene") || self.at("prefab")) && matches!(self.look(1), "2d" | "3d")
            || self.at("prefab") && matches!(self.look(1), "{" | "entity" | "namespace" | "")
            || self.at("prefab") && self.look(2) == "{";
        if world {
            self.world_document();
            return;
        }
        let mut roots = 0;
        let mut projects = 0;
        let mut contracts = 0;
        let mut turn = None;
        while !self.eof() && self.goes_on(&mut turn) {
            let pos = self.pos;
            let previous = self.pending.len();
            self.statement(true, false);
            for &id in &self.pending[previous..] {
                let node = &self.nodes.list[id as usize];
                let duplicate = match node.kind {
                    N::Layout => {
                        roots += 1;
                        self.layout && roots > 1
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
                        self.tokens[pos].span(),
                        "Only one is allowed per file",
                    ));
                }
            }
            self.progress(pos);
        }
        if self.layout && roots == 0 {
            self.error("P004", "A layout must have a single root component");
        }
    }
    fn block(&mut self, items: bool, tail: bool) {
        if !self.at("{") {
            self.error("P003", "Expected '{'");
            return;
        }
        let m = self.mark();
        let open = self.bump();
        let mut turn = None;
        while !self.eof() && !self.at("}") && self.kind() != K::HoleEnd && self.goes_on(&mut turn) {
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
        // `@design` and `@preview` belong to the layout, also where a style comes next.
        let m = if self.layout && self.at("style") { self.mark() } else { m };
        if items && matches!(self.word(), "public" | "internal" | "private") {
            self.bump();
        }
        if self.declaration(m, items) || self.statement_from_habit(m) {
            return;
        }
        let kind = match self.word() {
            "namespace" | "using" | "import" if items => {
                self.error("P004", "Only allowed once at the top of the file, first 'namespace', then 'using'");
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
            "throw" => {
                if self.functions == 0 {
                    self.error("P005", "'throw' is only allowed in a function");
                }
                self.bump();
                if self.at(";") {
                    self.error("P003", "'throw' requires an error, for example 'throw \"There is no price\";', or 'throw error;' to rethrow");
                } else {
                    self.thrown_from_habit();
                    self.expr();
                }
                self.semi();
                N::Throw
            }
            "assert" if self.begins_assert() => {
                self.assert();
                N::Assert
            }
            "return" | "break" | "continue" => {
                let kw = self.word();
                if kw == "return" && self.functions == 0 {
                    self.error("P005", "'return' is only allowed in a function");
                }
                if kw != "return" && self.loops == 0 {
                    self.error("P005", format!("'{kw}' is only allowed in a loop"));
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
                let form = "Use `for`, or `let results = par map(items, item => …);` to run on several cores";
                self.old(
                    Span::new(self.span().start, self.token(1).span().end),
                    Some("for"),
                    form,
                );
                self.bump();
                self.statement(items, tail);
                return;
            }
            word if matches!(word, "if" | "while" | "for") || self.each_from_habit() => {
                let kw = if word == "foreach" { "for" } else { word };
                self.bump();
                if kw != "if" {
                    self.loops += 1;
                }
                self.conditional(kw == "for");
                if kw != "if" {
                    self.loops -= 1;
                }
                if kw == "if" {
                    // Each `else if` is in the one before it. A long row of them needs no room for each here.
                    let mut begun = vec![];
                    while self.eat("else") {
                        if !self.at("if") {
                            self.statement(false, false);
                            break;
                        }
                        begun.push(self.mark());
                        self.bump();
                        self.conditional(false);
                    }
                    for m in begun.into_iter().rev() {
                        self.end(m, N::If);
                    }
                }
                match kw {
                    "if" => N::If,
                    "while" => N::While,
                    _ => N::For,
                }
            }
            word @ ("once" | "when") if self.is_remembering() => {
                let word = word.to_owned();
                let op = self.bump();
                if self.at("{") {
                    self.error("P003", format!("Expected a condition after `{word}`, for example `{word} this.is_near {{ … }}`"));
                    // Its block is no value in braces, whatever is wrong in front of it.
                    let nothing = self.mark();
                    self.end(nothing, N::Error);
                    self.statement(false, false);
                } else {
                    self.conditional(false);
                }
                if self.at("else") {
                    self.error("P004", format!("`{word}` doesn't support `else`. Use a separate `if`"));
                    self.bump();
                    self.statement(false, false);
                }
                self.finish(m, N::If, None, Some(op));
                return;
            }
            // What is wrong in front of it has been told of already.
            ";" if self.errors.last().is_some_and(|d| d.span.end >= self.last) => {
                self.bump();
                N::Error
            }
            ";" => {
                self.no_separator("Unnecessary ';' after the '}' of an 'if' or loop");
                N::Error
            }
            _ => {
                let pos = self.pos;
                let is_ended = self.begin_statement();
                if pos == self.pos {
                    self.eat(";");
                    self.end(m, N::Error);
                    return;
                }
                let lhs = self.latest().unwrap();
                if matches!(self.word(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
                    if !matches!(lhs.kind, N::Name | N::Member | N::Index) {
                        self.errors.push(Diagnostic::new(
                            "P005",
                            lhs.span(),
                            "Can't assign to this. Only variables, members and items can be assigned",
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
                } else if is_ended {
                    self.eat(";");
                    N::Statement
                } else {
                    self.semi();
                    N::Statement
                }
            }
        };
        self.end(m, kind);
    }
    /// The condition of an `if` or a loop and what it governs.
    fn conditional(&mut self, iteration: bool) {
        if self.condition(iteration) || self.at("{") {
            self.statement(false, false);
        } else if !self.errors.last().is_some_and(|d| d.span == self.span()) {
            self.error("P003", "Expected '{' after a condition without parentheses");
        }
    }
    /// Says whether the condition is in brackets. Without them only a block can follow.
    fn condition(&mut self, iteration: bool) -> bool {
        if iteration && self.count_from_habit() {
            return true;
        }
        let apart = iteration
            && self
                .closing(self.pos)
                .is_some_and(|end| self.look(end + 1 - self.pos) == "in");
        let brackets = self.at("(") && !apart && (iteration || self.condition_in_brackets());
        let open = self.span();
        if brackets {
            self.bump();
        }
        if iteration {
            self.declared_from_habit();
            let m = self.mark();
            // `for (x, y) in pairs` and `for ((x, y) in pairs)`.
            let apart = self.at("(");
            let name = match apart {
                true => None,
                false => self.ident(),
            };
            if apart || self.eat(",") {
                match self.at("(") {
                    true => self.sequence(")", |p| {
                        p.ident();
                    }),
                    false => {
                        self.ident();
                    }
                }
            }
            self.named(m, N::Pattern, name);
            if self.at("of") || self.at(":") {
                self.old_word(Some("in"), "Use 'for x in list { }'");
                self.bump();
            } else {
                self.require("in");
            }
        }
        if !iteration && self.named_in_condition(brackets) {
            if brackets {
                self.close(")", open);
            }
            return brackets;
        }
        if brackets {
            self.expr();
            if self.compares_from_habit(iteration) {
                self.expr();
            }
            if iteration {
                self.stride_from_habit();
            }
            self.close(")", open);
        } else {
            self.before_body();
            if self.compares_from_habit(iteration) {
                self.before_body();
            }
            if iteration {
                self.stride_from_habit();
            }
        }
        brackets
    }
    /// Whether `once` or `when` begins a statement here. Both are names like others everywhere else, so `once(x);`,
    /// `once = x;` and `when.start();` are what they always were.
    fn is_remembering(&self) -> bool {
        let next = self.token(1);
        match next.kind {
            K::String | K::Decimal | K::Real => true,
            K::Word => !matches!(self.text(next), "in" | "is" | "as" | "with" | "within"),
            _ if matches!(self.text(next), "!" | "{") => true,
            // `once (a || b) && c { … }`: a call has no block behind it.
            _ if matches!(self.text(next), "(" | "[" | "-") => {
                let mut at = self.pos + 1;
                loop {
                    at = match self.tokens.get(at).map(|token| self.text(*token)) {
                        Some("{") => return true,
                        Some("(" | "[") => match self.closing(at) {
                            Some(end) => end + 1,
                            None => return false,
                        },
                        None | Some(";" | "}" | "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "=>") => return false,
                        Some(_) => at + 1,
                    };
                }
            }
            _ => false,
        }
    }
    /// Whether the brackets that open here hold the whole condition. In
    /// `(a || b) && c { }` they don't.
    fn condition_in_brackets(&self) -> bool {
        let Some(end) = self.closing(self.pos) else {
            return true;
        };
        let next = self.token(end + 1 - self.pos);
        !matches!(
            self.text(next),
            "." | "?."
                | "["
                | "?"
                | "??"
                | "||"
                | "&&"
                | "=="
                | "!="
                | "<"
                | "<="
                | ">"
                | ">="
                | "in"
                | "is"
                | "as"
                | "with"
                | ".."
                | "to"
                | "+"
                | "-"
                | "*"
                | "/"
                | "%"
        )
    }
}
