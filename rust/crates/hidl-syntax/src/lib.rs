#![doc = include_str!("../../../../docs/agent/language/syntax.md")]
pub mod data;
pub mod documents;
pub mod environments;
#[doc = include_str!("../../../../docs/agent/language/format.md")]
pub mod files;
pub mod formatter;
pub mod layouts;
mod lexer;
pub use formatter::format;
mod parser;
mod tree;
pub use lexer::{Document, EditError, RelexStats, lex};
pub use parser::{is_name, is_reserved};
pub use tree::{Tree, parse_document};

/// Half-open byte offsets in the original source, including any BOM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}
impl Span {
    pub(crate) fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
    pub fn text(self, source: &str) -> Option<&str> {
        source.get(self.start..self.end)
    }
}

/// What a string literal says, without its quotes and escapes. `None` if it is
/// no complete string.
pub fn unquote(raw: &str) -> Option<String> {
    let mut chars = raw.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut text = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        text.push(match chars.next()? {
            '\\' => '\\',
            '"' => '"',
            'r' => '\r',
            'n' => '\n',
            't' => '\t',
            '0' => '\0',
            'u' if chars.next()? == '{' => {
                let digits: String = chars.by_ref().take_while(|&c| c != '}').collect();
                char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
            }
            _ => return None,
        });
    }
    Some(text)
}

/// A name as it is meant. Scenes and prefabs can write theirs in quotes.
pub fn spoken(name: &str) -> std::borrow::Cow<'_, str> {
    if let Some(inside) = name.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
        && !inside.contains('\\')
    {
        return inside.into();
    }
    unquote(name).map_or(name.into(), Into::into)
}

/// Diagnostic severity shared across syntax, compiler, services, and CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Severity {
    #[default]
    Error,
    Warning,
    Info,
    Hint,
}

impl Severity {
    pub fn is_error(self) -> bool {
        matches!(self, Self::Error)
    }

    pub fn lsp_code(self) -> u8 {
        match self {
            Self::Error => 1,
            Self::Warning => 2,
            Self::Info => 3,
            Self::Hint => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Hint => "hint",
        }
    }
}

/// Confidence level for a machine-applicable diagnostic quick fix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Applicability {
    MachineApplicable,
    MaybeIncorrect,
    Manual,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub span: Span,
    pub message: String,
    pub opener: Option<Span>,
    /// First malformed part of an L002 literal, or a missing digit's insertion point.
    pub offending: Option<Span>,
    /// The text that belongs in the place of `span`.
    pub insert: Option<&'static str>,
}
impl Diagnostic {
    pub fn related(&self) -> impl Iterator<Item = Span> {
        self.opener.into_iter().chain(self.offending)
    }

    /// What puts it right, and the text that goes in the place of `span`.
    pub fn fix(&self) -> Option<(String, &'static str)> {
        let text = self.insert?;
        let title = match (text, self.span.start == self.span.end) {
            ("", _) => "Remove it".into(),
            (_, true) => format!("Insert '{text}'"),
            _ => format!("Change to '{text}'"),
        };
        Some((title, text))
    }

    pub fn new(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Error,
            span,
            message: message.into(),
            opener: None,
            offending: None,
            insert: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ParseOptions {
    pub retain_trivia: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    Word,
    Decimal,
    Real,
    Hex,
    Version,
    Size,
    Measure,
    String,
    InterpolationStart,
    Text,
    HoleStart,
    HoleEnd,
    InterpolationEnd,
    Punctuation,
    Invalid,
    Whitespace,
    Comment,
    DocComment,
    BlockComment,
    Eof,
}
impl TokenKind {
    pub fn is_trivia(self) -> bool {
        matches!(
            self,
            Self::Whitespace | Self::Comment | Self::DocComment | Self::BlockComment
        )
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub errors: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeKind {
    File,
    Header,
    Namespace,
    Using,
    Import,
    Annotation,
    Layout,
    Scene,
    Prefab,
    Entity,
    Remove,
    Path,
    Type,
    /// The range behind the type of what is declared, `in 0 to 100`, see [`Ast::ends`]. It belongs to the declaration and
    /// is no part of the type.
    Limits,
    /// What has to be so: `requires amount > 0` and `ensures result >= 0` of a function, which stand in front of its body, and
    /// `invariant this.has_key when this.is_open;` of a type. The word is the operator, and the children are the condition and
    /// the one behind `when`, see [`Ast::rule`].
    Rule,
    /// A type alias, `type Percent = int in 0 to 100;`: another name for the type that stands in it, and for its range.
    Alias,
    TypeParameter,
    Parameter,
    Let,
    Var,
    Const,
    Pattern,
    Function,
    Class,
    Shape,
    Interface,
    Extend,
    Union,
    Enum,
    Variant,
    Access,
    Event,
    Field,
    /// A member of a class itself and of no object of it. What it declares is its only child.
    Static,
    Computed,
    Style,
    Project,
    Contract,
    Block,
    Return,
    Throw,
    /// `assert condition;` or `assert condition, "what is wrong";`.
    Assert,
    Break,
    Continue,
    While,
    For,
    If,
    Assignment,
    Statement,
    Tail,
    Literal,
    Name,
    Reference,
    Location,
    Interpolation,
    Hole,
    Unary,
    Binary,
    CompareChain,
    Range,
    Conditional,
    /// What may fail and what stands for it then. The name is the one of `catch (name)`, and `else` has none.
    Try,
    Lambda,
    Member,
    Call,
    Argument,
    Index,
    Slice,
    FromEnd,
    Cast,
    Is,
    With,
    Switch,
    Arm,
    List,
    Tuple,
    Group,
    Spread,
    Object,
    Construction,
    Body,
    Property,
    Flag,
    Handler,
    Binding,
    Table,
    HeaderRow,
    Row,
    Error,
}

/// Children are in source order. IDs are local to a single tree.
pub type NodeId = usize;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub span: Span,
    pub name: Option<Span>,
    pub operator: Option<Span>,
    pub children: Children,
}

/// Most nodes have two children at most, and those need no list of their own.
pub type Children = smallvec::SmallVec<[NodeId; 2]>;

/// Post-order arena. Even very long operator chains drop without recursion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ast {
    pub tokens: Vec<Token>,
    pub nodes: Vec<Node>,
    pub root: NodeId,
    /// How many nodes are in each other at the deepest place.
    pub deepest: u16,
    // Compact parses can still recover comments and literal spellings.
    source: std::sync::Arc<str>,
    clean: bool,
}

impl Node {
    /// Whether this is a member that is worked out when somebody reads it, `area: float => width * height;`. It is a
    /// function that is never called with brackets.
    pub fn is_computed(&self, source: &str) -> bool {
        self.kind == NodeKind::Function
            && self.operator.and_then(|op| op.text(source)) == Some("=>")
    }
}
/// What stands between the quotes of a test's name. Nothing for the name of something else.
pub fn sentence(name: &str) -> Option<&str> {
    name.strip_prefix('"')?.strip_suffix('"')
}

impl Ast {
    /// The words that are part of the language only where they stand, and names everywhere else.
    pub fn words_in_place(&self) -> impl Iterator<Item = Span> {
        let first = |id: NodeId, word: &str| {
            let mut tokens = self.tokens_in(self.nodes[id].span).iter().map(|token| token.span);
            tokens.find(|span| span.text(self.source()) == Some(word))
        };
        let own = (0..self.nodes.len()).filter_map(move |id| match self.nodes[id].kind {
            NodeKind::Assert => first(id, "assert"),
            NodeKind::Alias => first(id, "type"),
            NodeKind::Function => self.nodes[id].operator.filter(|_| self.test_name(id).is_some()),
            NodeKind::Rule => self.nodes[id].operator,
            _ => self.nodes[id].operator.filter(|_| self.takes_last(id)),
        });
        let guards = (0..self.nodes.len()).filter_map(|id| {
            let guard = self.rule(id)?.guard?;
            let mut before = self.tokens_in(Span { end: self.nodes[guard].span.start, ..self.nodes[id].span }).iter().rev().map(|token| token.span);
            before.find(|span| span.text(self.source()) == Some("when"))
        });
        own.chain(guards).chain(self.remembering_words().map(|(word, _)| word))
    }
    /// Whether the last value of a range or of a part of a list is in it, as in `1 to 6`. In `1..6` it isn't.
    pub fn takes_last(&self, id: NodeId) -> bool {
        let node = &self.nodes[id];
        matches!(node.kind, NodeKind::Range | NodeKind::Slice | NodeKind::Limits) && node.operator.and_then(|sign| sign.text(self.source())) == Some("to")
    }
}
impl Ast {
    /// The range that belongs to a declaration, `max: int in 1 to 30`.
    pub fn limits(&self, declaration: NodeId) -> Option<NodeId> {
        let children = &self.nodes[declaration].children;
        children.iter().copied().find(|&child| self.nodes[child].kind == NodeKind::Limits)
    }
    /// The first and the last value of [limits](Self::limits). One of them may be open, as in `0..`, and whoever is still
    /// writing may have none yet.
    pub fn ends(&self, limits: NodeId) -> (Option<NodeId>, Option<NodeId>) {
        let node = &self.nodes[limits];
        let Some(sign) = node.operator else {
            return (None, None);
        };
        let first = node.children.first().copied().filter(|&end| self.nodes[end].span.end <= sign.start);
        (first, node.children.get(usize::from(first.is_some())).copied())
    }
    /// The value behind the `=` of a declaration, a field, a parameter or a variable.
    pub fn given(&self, declaration: NodeId) -> Option<NodeId> {
        let last = self.nodes[declaration].children.last().copied();
        last.filter(|&last| {
            use NodeKind as N;
            !matches!(self.nodes[last].kind, N::Type | N::Limits | N::Rule | N::Annotation | N::Pattern | N::Path)
        })
    }
}
/// What has to be so, `requires amount > 0` or `invariant this.has_key when this.is_open;`.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// `requires`, `ensures` or `invariant`.
    pub word: &'static str,
    pub condition: NodeId,
    /// The condition behind `when`. If it isn't so, the other one isn't asked.
    pub guard: Option<NodeId>,
}
impl Ast {
    pub fn rule(&self, id: NodeId) -> Option<Rule> {
        let node = &self.nodes[id];
        let word = node.operator.filter(|_| node.kind == NodeKind::Rule)?.text(self.source())?;
        let word = ["requires", "ensures", "invariant"].into_iter().find(|own| *own == word)?;
        Some(Rule { word, condition: *node.children.first()?, guard: node.children.get(1).copied() })
    }
    /// The rules of a function or of a type with this word.
    pub fn rules<'a>(&'a self, of: NodeId, word: &'a str) -> impl Iterator<Item = (NodeId, Rule)> + 'a {
        let own = self.nodes[of].children.iter().filter_map(|&id| Some((id, self.rule(id)?)));
        own.filter(move |(_, rule)| rule.word == word)
    }
}
/// An arm of a `match`, `calm, happy when quiet => 1,`.
#[derive(Clone, Copy, Debug)]
pub struct Arm<'a> {
    /// What the value is compared with. One of them has to fit.
    pub patterns: &'a [NodeId],
    pub guard: Option<NodeId>,
    pub result: NodeId,
}
impl Ast {
    /// Whether the text had no mistake in its form. What can't be read is left out of the tree or stands in it half finished.
    pub fn is_clean(&self) -> bool {
        self.clean
    }

    pub fn source(&self) -> &str {
        &self.source
    }
    /// The parts of an arm, if it has them all.
    pub fn arm(&self, id: NodeId) -> Option<Arm<'_>> {
        let children = &self.nodes[id].children;
        let is_pattern = |&&id: &&NodeId| self.nodes[id].kind == NodeKind::Pattern;
        let (patterns, rest) = children.split_at(children.iter().take_while(is_pattern).count());
        let (&result, guard) = rest.split_last()?;
        (!patterns.is_empty() && guard.len() < 2).then_some(Arm {
            patterns,
            guard: guard.first().copied(),
            result,
        })
    }
    /// How many names of a `for` stand in brackets, `for i, (x, y) in pairs`.
    pub fn taken_apart(&self, pattern: NodeId) -> usize {
        let tokens = self.tokens_in(self.nodes[pattern].span).iter();
        let inside = tokens.skip_while(|token| token.span.text(&self.source) != Some("("));
        inside.filter(|token| token.kind == TokenKind::Word).count()
    }
    /// The declarations of a class that stand for themselves, `static let most = 3;`.
    pub fn statics(&self, class: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let node = Some(&self.nodes[class]).filter(|node| node.kind == NodeKind::Class);
        let children = node.into_iter().flat_map(|node| &node.children);
        let own = children
            .map(|&child| &self.nodes[child])
            .filter(|child| child.kind == NodeKind::Static);
        own.flat_map(|child| child.children.iter().copied())
    }
    /// The children of a node, with the static members of a class among the others.
    pub fn members(&self, of: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[of].children.iter().flat_map(|&child| {
            let is_static = self.nodes[child].kind == NodeKind::Static;
            let inner = is_static.then(|| self.nodes[child].children.iter().copied());
            inner
                .into_iter()
                .flatten()
                .chain((!is_static).then_some(child))
        })
    }
    /// What exists once in the program, in the order of the source, the static members of a class before the class.
    pub fn top(&self) -> impl Iterator<Item = NodeId> + '_ {
        let children = self.nodes[self.root].children.iter();
        children.flat_map(|&child| self.statics(child).chain([child]))
    }
    pub fn is_top(&self, id: NodeId) -> bool {
        let children = &self.nodes[self.root].children;
        match children.binary_search(&id) {
            Ok(_) => true,
            // The nodes of a class come before the class.
            Err(next) => children
                .get(next)
                .is_some_and(|&class| self.statics(class).any(|child| child == id)),
        }
    }
    /// Whether this is a behaviour, or a [test in a scene](Self::scene_test), which is one to everybody who compiles it.
    pub fn is_behaviour(&self, id: NodeId) -> bool {
        let node = &self.nodes[id];
        let word = node.operator.filter(|_| node.kind == NodeKind::Class).and_then(|word| word.text(self.source()));
        matches!(word, Some("behaviour" | "scene"))
    }
    /// The sentence that a test has as its name, `test "the door opens" { … }`. The node is a function whose name is that text
    /// with its quotes, so it can't be the name of anything else.
    pub fn test_name(&self, id: NodeId) -> Option<&str> {
        let node = &self.nodes[id];
        let word = node.operator.filter(|_| node.kind == NodeKind::Function)?;
        sentence(node.name?.text(self.source())?).filter(|_| word.text(self.source()) == Some("test"))
    }
    /// The function of a test in a scene, `@scene(scenes.Level) test "the door opens" { … }`. The node is a class that has the
    /// name of the test, and in it the annotations and then the function. So the test sees what a behaviour sees.
    pub fn scene_test(&self, id: NodeId) -> Option<NodeId> {
        let node = &self.nodes[id];
        let word = node.operator.filter(|_| node.kind == NodeKind::Class)?;
        node.children.last().copied().filter(|_| word.text(self.source()) == Some("scene"))
    }
    /// Whether this function runs only the first time that somebody calls it, `once func f()`.
    pub fn is_once(&self, id: NodeId) -> bool {
        self.once_of(id).is_some()
    }
    fn once_of(&self, id: NodeId) -> Option<Span> {
        let node = &self.nodes[id];
        let (NodeKind::Function, Some(name)) = (node.kind, node.name) else { return None };
        let head = self.tokens_in(Span { end: name.start, ..node.span }).iter().rev();
        // It stands right in front of `func` or `async func`. An annotation further to the left can have any word in it.
        let mut words = head.filter(|token| !token.kind.is_trivia()).map(|token| (token.span, token.span.text(self.source())));
        let (span, word) = words.find(|(_, word)| !matches!(word, Some("func" | "async")))?;
        (word == Some("once")).then_some(span)
    }
    /// Where `once`, `when` and `change` are words of the language and no names: in front of a statement or of a function, which
    /// is the node that comes with each.
    pub fn remembering_words(&self) -> impl Iterator<Item = (Span, NodeId)> {
        self.nodes.iter().enumerate().filter_map(|(id, node)| {
            let word = self.remembers(id).and(node.operator).or_else(|| self.once_of(id)).or_else(|| self.change_of(id))?;
            Some((word, id))
        })
    }
    /// The variable of a hook `on change health(old) { }`, as the name that stands there.
    pub fn on_change(&self, id: NodeId) -> Option<NodeId> {
        let node = &self.nodes[id];
        if node.kind != NodeKind::Function || node.operator?.text(self.source()) != Some("on") {
            return None;
        }
        let of = node.children.iter().find(|&&child| self.nodes[child].kind == NodeKind::Reference)?;
        self.nodes[*of].children.first().copied()
    }
    /// What people call a declaration, and where that stands: its name, and `change health` for `on change health(old)`.
    pub fn title(&self, id: NodeId) -> Option<(std::borrow::Cow<'_, str>, Span)> {
        let text = |span: Span| Some((span.text(self.source())?.into(), span));
        self.nodes[id].name.and_then(text).or_else(|| {
            let (word, name) = (self.change_of(id)?, self.nodes[self.on_change(id)?].span);
            Some((format!("change {}", name.text(self.source())?).into(), Span { start: word.start, end: name.end }))
        })
    }
    fn change_of(&self, id: NodeId) -> Option<Span> {
        let name = self.nodes[self.on_change(id)?].span;
        let head = self.tokens_in(Span { end: name.start, ..self.nodes[id].span }).iter().rev();
        head.map(|token| token.span).find(|span| span.text(self.source()) == Some("change"))
    }
    /// The word of a statement that remembers what it did, `once x > 3 { }` or `when x > 3 { }`. To the rest it is an `if`.
    pub fn remembers(&self, id: NodeId) -> Option<&str> {
        let node = &self.nodes[id];
        node.operator.filter(|_| node.kind == NodeKind::If).and_then(|word| word.text(self.source()))
    }
    /// Tokens intersecting a byte interval, including any retained trivia.
    /// A token split by the grammar (e.g. >=) can straddle an interval edge.
    pub fn tokens_in(&self, span: Span) -> &[Token] {
        if span.start >= span.end {
            return &[];
        }
        let first = self.tokens.partition_point(|t| t.span.end <= span.start);
        let end = self.tokens.partition_point(|t| t.span.start < span.end);
        &self.tokens[first..end]
    }

    /// Direct operators in evaluation order for a comparison chain, or
    /// the node's operator, excluding operators in its children.
    pub fn operators(&self, id: NodeId) -> impl Iterator<Item = Span> + '_ {
        let node = &self.nodes[id];
        let chain = node.kind == NodeKind::CompareChain;
        node.operator.filter(|_| !chain).into_iter().chain(
            node.children
                .windows(2)
                .take_while(move |_| chain)
                .filter_map(|pair| {
                    let gap =
                        Span::new(self.nodes[pair[0]].span.end, self.nodes[pair[1]].span.start);
                    self.tokens_in(gap)
                        .iter()
                        .find(|t| t.kind == TokenKind::Punctuation)
                        .map(|t| t.span)
                }),
        )
    }

    /// Adjacent leading documentation, also when parsed without trivia. The node
    /// starts at its first annotation, so attributes need no special scan.
    pub fn documentation(&self, id: NodeId, src: &str) -> Option<String> {
        let start = self.nodes.get(id)?.span.start;
        let before = self.tokens.partition_point(|t| t.span.end <= start);
        let last = self.tokens[..before].iter().rfind(|t| !t.kind.is_trivia());
        // Between two tokens there is nothing but blanks and comments.
        let gap = src.get(last.map_or(0, |t| t.span.end)..start)?;
        if !gap.contains("///") {
            return None;
        }
        let mut lines = Vec::new();
        let mut breaks = 0;
        let with_trivia = ParseOptions {
            retain_trivia: true,
        };
        for t in lex(gap, with_trivia).tokens.iter().rev() {
            let text = t.span.text(gap)?;
            match t.kind {
                TokenKind::Whitespace => {
                    breaks += text.matches(['\n', '\r']).count() - text.matches("\r\n").count();
                    if breaks > 1 {
                        break;
                    }
                }
                TokenKind::DocComment => {
                    let doc = text.strip_prefix("///")?;
                    lines.push(doc.strip_prefix(' ').unwrap_or(doc));
                    breaks = 0;
                }
                TokenKind::Eof => {}
                _ => break,
            }
        }
        lines.reverse();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseResult {
    /// Shared, because a compiler and an editor both hold on to it.
    pub ast: std::sync::Arc<Ast>,
    pub errors: Vec<Diagnostic>,
}

pub fn parse(src: &str, opts: ParseOptions) -> ParseResult {
    parser::parse(
        src,
        lexer::scan(src, opts.retain_trivia),
        opts.retain_trivia,
    )
}

/// Reject ill-formed bytes at the boundary without changing the source coordinates.
pub fn parse_bytes(src: &[u8], opts: ParseOptions) -> ParseResult {
    match std::str::from_utf8(src) {
        Ok(text) => parse(text, opts),
        Err(err) => {
            let start = err.valid_up_to();
            let end = err.error_len().map_or(src.len(), |n| start + n);
            let mut result = parse("", opts);
            let ast = std::sync::Arc::make_mut(&mut result.ast);
            ast.clean = false;
            ast.tokens[0].span = Span::new(src.len(), src.len());
            ast.nodes[ast.root].span = Span::new(0, src.len());
            result.errors.push(Diagnostic::new(
                "L001",
                Span::new(start, end),
                "These bytes are no text. A script is saved as UTF-8",
            ));
            result
        }
    }
}
