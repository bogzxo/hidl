//! Layout design model shared by Hex's layout tree, previews and designer write-back (WP-3.9).
//!
//! Everything here is static and engine-free: it reads C1's error-recovering parse and never
//! executes HIDL code, calls host bindings or touches the file system.
//!
//! Component addresses are index paths (`"0"`, `"0.2"`, `"0.2.1"`) over the component children
//! of each body, in source order. An address is only meaningful for the document version it was
//! read from; designer operations are therefore always sent with that version.
use super::{Analysis, Position, Range, Result, RgbaColor, queries};
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span, TokenKind as K};

/// Deepest component nesting reported in a tree. Deeper components set [`DesignTree::truncated`].
pub const MAX_DESIGN_DEPTH: usize = 64;
/// Most components reported in one tree. Further components set [`DesignTree::truncated`].
pub const MAX_DESIGN_NODES: usize = 20_000;
/// Units a HIDL measure literal can carry (SD2, SD33), longest spelling first.
pub const MEASURE_UNITS: &[&str] = &["deg", "px", "em", "pt", "fr", "ms", "s", "%"];

/// UTF-16 line index over one text, matching LSP positions and [`Analysis::position`].
#[derive(Clone, Debug)]
pub(crate) struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub(crate) fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\n' || (b == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                starts.push(i + 1);
            }
        }
        Self { starts }
    }

    pub(crate) fn position(&self, text: &str, byte: usize) -> Position {
        let mut byte = byte.min(text.len());
        while !text.is_char_boundary(byte) {
            byte -= 1;
        }
        let line = self.starts.partition_point(|&n| n <= byte) - 1;
        Position::new(line, text[self.starts[line]..byte].encode_utf16().count())
    }

    pub(crate) fn range(&self, text: &str, span: Span) -> Range {
        Range {
            start: self.position(text, span.start),
            end: self.position(text, span.end),
        }
    }
}

/// A property value as written, classified without evaluation.
///
/// `1` is [`DesignValue::Int`] and `1.0` is [`DesignValue::Float`]; the distinction survives
/// reading, the wire and designer write-back.
#[derive(Clone, Debug, PartialEq)]
pub enum DesignValue {
    Int(i64),
    Float(f64),
    /// A number with a unit; `integral` is true when the number was written without a point or
    /// exponent (`50px`), false for `50.0px` or `0.5s`.
    Measure {
        value: f64,
        integral: bool,
        unit: String,
    },
    Size {
        width: u64,
        height: u64,
    },
    Version(String),
    Bool(bool),
    Null,
    Text(String),
    /// A colour literal on a colour property. `literal` is the spelling in the source, empty for
    /// a colour supplied by a designer edit (written as `0xRRGGBB` or `0xRRGGBBAA`).
    Color {
        color: RgbaColor,
        literal: String,
    },
    /// A localisation key (`$menu.start`, or `$.start` relative to the file, SD35).
    Locale {
        key: String,
        relative: bool,
        arguments: bool,
    },
    /// `asset("path")`.
    Asset(String),
    /// A bare word: an enum member (SD22), a theme colour name or a name in scope.
    Word(String),
    /// A dotted path such as `theme.accent` or `state.title`.
    Path(String),
    /// A typed reference, `ref moves.jab`.
    Reference(String),
    Tuple(Vec<DesignValue>),
    List(Vec<DesignValue>),
    Object(Vec<(String, DesignValue)>),
    /// The value is a nested component, listed among the node's children with its slot name.
    Component,
    /// Anything that is only known by running it. Previews never evaluate it.
    Expression(String),
}

impl DesignValue {
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Measure { .. } => "measure",
            Self::Size { .. } => "size",
            Self::Version(_) => "version",
            Self::Bool(_) => "bool",
            Self::Null => "null",
            Self::Text(_) => "text",
            Self::Color { .. } => "color",
            Self::Locale { .. } => "locale",
            Self::Asset(_) => "asset",
            Self::Word(_) => "word",
            Self::Path(_) => "path",
            Self::Reference(_) => "reference",
            Self::Tuple(_) => "tuple",
            Self::List(_) => "list",
            Self::Object(_) => "object",
            Self::Component => "component",
            Self::Expression(_) => "expression",
        }
    }

    /// Whether the value is only known at run time.
    pub fn is_dynamic(&self) -> bool {
        match self {
            Self::Expression(_) | Self::Path(_) => true,
            Self::Tuple(v) | Self::List(v) => v.iter().any(Self::is_dynamic),
            Self::Object(v) => v.iter().any(|(_, v)| v.is_dynamic()),
            _ => false,
        }
    }

    /// HIDL source for the value, as the designer writes it. Integers stay integers and floats
    /// always carry a point or an exponent, so `1` and `1.0` keep their types.
    pub fn to_source(&self) -> std::result::Result<String, String> {
        Ok(match self {
            Self::Int(n) => n.to_string(),
            Self::Float(f) => float_source(*f)?,
            Self::Measure {
                value,
                integral,
                unit,
            } => {
                if !MEASURE_UNITS.contains(&unit.as_str()) {
                    return Err(format!("unknown unit '{unit}'"));
                }
                let number = if *integral {
                    if value.fract() != 0.0
                        || !value.is_finite()
                        || value.abs() > 9.007_199_254_740_992e15
                    {
                        return Err(format!("{value} is not a whole number"));
                    }
                    format!("{}", *value as i64)
                } else {
                    float_source(*value)?
                };
                format!("{number}{unit}")
            }
            Self::Size { width, height } => {
                if *width == 0 {
                    return Err("a size width cannot be zero".into());
                }
                format!("{width}x{height}")
            }
            Self::Version(v) => {
                let parts: Vec<&str> = v.split('.').collect();
                if parts.len() < 3
                    || parts
                        .iter()
                        .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
                {
                    return Err(format!("'{v}' is not a version"));
                }
                v.clone()
            }
            Self::Bool(b) => b.to_string(),
            Self::Null => "null".into(),
            Self::Text(s) => quote(s),
            Self::Color { color, literal } => {
                if !literal.is_empty() && parse_color(literal).is_some() {
                    literal.clone()
                } else {
                    color_literal(*color)?
                }
            }
            Self::Locale { key, relative, .. } => {
                if !is_path(key) {
                    return Err(format!("'{key}' is not a localisation key"));
                }
                if *relative {
                    format!("$.{key}")
                } else {
                    format!("${key}")
                }
            }
            Self::Asset(path) => format!("asset({})", quote(path)),
            Self::Word(w) => {
                if !is_ident(w) {
                    return Err(format!("'{w}' is not a name"));
                }
                w.clone()
            }
            Self::Path(p) => {
                if !is_path(p) {
                    return Err(format!("'{p}' is not a path"));
                }
                p.clone()
            }
            Self::Reference(p) => {
                if !is_path(p) {
                    return Err(format!("'{p}' is not a path"));
                }
                format!("ref {p}")
            }
            Self::Tuple(items) => {
                if items.len() < 2 {
                    return Err("a tuple needs at least two items".into());
                }
                let parts = items
                    .iter()
                    .map(Self::to_source)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                format!("({})", parts.join(", "))
            }
            Self::List(items) => {
                let parts = items
                    .iter()
                    .map(Self::to_source)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                format!("[{}]", parts.join(", "))
            }
            Self::Object(entries) => {
                if entries.is_empty() {
                    return Ok("{}".into());
                }
                let mut parts = Vec::with_capacity(entries.len());
                for (k, v) in entries {
                    if !is_path(k) {
                        return Err(format!("'{k}' is not a field name"));
                    }
                    parts.push(format!("{k}: {}", v.to_source()?));
                }
                format!("{{ {} }}", parts.join(", "))
            }
            Self::Component => {
                return Err("a component is inserted as a child, not as a value".into());
            }
            Self::Expression(e) => {
                if !single_expression(e) {
                    return Err(format!("'{e}' is not a single HIDL expression"));
                }
                e.trim().to_owned()
            }
        })
    }
}

fn float_source(f: f64) -> std::result::Result<String, String> {
    if !f.is_finite() {
        return Err("a float must be finite".into());
    }
    let s = format!("{f}");
    Ok(if s.contains(['.', 'e', 'E']) {
        s
    } else {
        format!("{s}.0")
    })
}

pub(crate) fn color_literal(c: RgbaColor) -> std::result::Result<String, String> {
    let lane = |v: f64| -> std::result::Result<u8, String> {
        if !(0.0..=1.0).contains(&v) {
            return Err(format!("colour channel {v} is outside 0..1"));
        }
        Ok((v * 255.0).round() as u8)
    };
    let (r, g, b, a) = (lane(c.r)?, lane(c.g)?, lane(c.b)?, lane(c.a)?);
    Ok(if a == 255 {
        format!("0x{r:02x}{g:02x}{b:02x}")
    } else {
        format!("0x{r:02x}{g:02x}{b:02x}{a:02x}")
    })
}

/// `0xRRGGBB`, `0xRRGGBBAA`, `#rrggbb`, `#rrggbbaa`, optionally quoted.
pub fn parse_color(text: &str) -> Option<RgbaColor> {
    let t = text.trim();
    let t = t
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(t);
    let hex = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .or_else(|| t.strip_prefix('#'))?
        .replace('_', "");
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let lane = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .ok()
            .map(|v| f64::from(v) / 255.0)
    };
    Some(RgbaColor {
        r: lane(0)?,
        g: lane(2)?,
        b: lane(4)?,
        a: if hex.len() == 8 { lane(6)? } else { 1.0 },
    })
}

/// Whether a property takes a colour, following the engine's own colour property names.
pub fn is_color_property(name: &str) -> bool {
    let last = name.rsplit('.').next().unwrap_or(name);
    matches!(last, "color" | "colour" | "tint" | "outline" | "accent")
        || last.ends_with("_color")
        || last.ends_with("_colour")
}

pub(crate) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn unquote(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '"' => '"',
            '\\' => '\\',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '0' => '\0',
            _ => return None,
        });
    }
    Some(out)
}

pub(crate) fn is_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !is_reserved(s)
}

pub(crate) fn is_path(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(is_ident)
}

fn is_reserved(s: &str) -> bool {
    matches!(
        s,
        "let"
            | "var"
            | "const"
            | "func"
            | "return"
            | "if"
            | "else"
            | "for"
            | "while"
            | "in"
            | "true"
            | "false"
            | "null"
            | "this"
            | "match"
            | "with"
            | "when"
            | "as"
            | "at"
            | "matches"
            | "ref"
            | "new"
            | "import"
            | "using"
            | "break"
            | "continue"
            | "await"
            | "comptime"
            | "on"
    )
}

/// Whether `text` parses as exactly one expression (a tuple or a second entry is rejected).
pub(crate) fn single_expression(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let probe = format!("let __hidl_design_probe = ({t})");
    let parsed = hidl_syntax::parse(&probe, hidl_syntax::ParseOptions::default());
    if !parsed.errors.is_empty() {
        return false;
    }
    let ast = &parsed.ast;
    let items = &ast.nodes[ast.root].children;
    let [only] = items.as_slice() else {
        return false;
    };
    let node = &ast.nodes[*only];
    node.kind == N::Let
        && node
            .children
            .last()
            .is_some_and(|&v| ast.nodes[v].kind == N::Group)
}

/// How a body entry sets a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyKind {
    /// `name: value`
    Field,
    /// A bare `name`, meaning `true`.
    Flag,
    /// `name => expression`, computed each time it is read.
    Computed,
    /// `name <=> state.path`, a two-way binding.
    Binding,
    /// `...expression`, spreading another value's fields in.
    Spread,
}

impl PropertyKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Flag => "flag",
            Self::Computed => "computed",
            Self::Binding => "binding",
            Self::Spread => "spread",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesignProperty {
    pub name: String,
    pub kind: PropertyKind,
    pub value: DesignValue,
    /// The value exactly as written.
    pub source: String,
    pub range: Range,
    pub value_range: Range,
    pub(crate) span: Span,
    pub(crate) value_span: Span,
}

/// `for (variable, index in iterable) component { ... }` around a component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repeat {
    pub variable: String,
    pub index: Option<String>,
    pub iterable: String,
    pub range: Range,
}

/// `if (condition) component { ... } else ...` around a component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub source: String,
    /// True for the `else` branch.
    pub negated: bool,
    pub range: Range,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesignAnnotation {
    pub name: String,
    pub source: String,
    pub range: Range,
}

/// Byte spans of one component, for designer write-back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NodeSpans {
    /// The whole body entry: leading annotations, and the `for`, `if` or slot property around
    /// the component when there is one.
    pub entry: Span,
    pub construction: Span,
    pub kind: Span,
    pub name: Option<Span>,
    pub style: Option<Span>,
    pub body: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesignNode {
    /// Index path of the component in this document version.
    pub id: String,
    pub kind: String,
    pub name: Option<String>,
    pub style: Option<String>,
    /// The property this component is the value of (`header: label { ... }`).
    pub slot: Option<String>,
    pub range: Range,
    pub kind_range: Range,
    pub name_range: Option<Range>,
    pub style_range: Option<Range>,
    pub body_range: Range,
    pub properties: Vec<DesignProperty>,
    /// Event names with an `on name => ...` handler.
    pub handlers: Vec<String>,
    pub annotations: Vec<DesignAnnotation>,
    /// Sample data from `@preview { ... }` (SD46), as written.
    pub preview: Vec<(String, DesignValue)>,
    pub repeat: Option<Repeat>,
    pub condition: Option<Condition>,
    /// Comment lines directly above the component, kept by every designer edit.
    pub comments: Vec<String>,
    pub children: Vec<DesignNode>,
    pub(crate) spans: NodeSpans,
}

impl DesignNode {
    pub fn property(&self, name: &str) -> Option<&DesignProperty> {
        self.properties
            .iter()
            .rev()
            .find(|p| p.name == name && p.kind != PropertyKind::Spread)
    }

    pub(crate) fn find(&self, id: &str) -> Option<&DesignNode> {
        if self.id == id {
            return Some(self);
        }
        let rest = id.strip_prefix(self.id.as_str())?.strip_prefix('.')?;
        let index: usize = rest.split('.').next()?.parse().ok()?;
        self.children.get(index)?.find(id)
    }

    fn at(&self, byte: usize) -> Option<&DesignNode> {
        let s = self.spans.construction;
        if byte < s.start || byte > s.end {
            return None;
        }
        self.children.iter().find_map(|c| c.at(byte)).or(Some(self))
    }

    pub(crate) fn walk<'a>(&'a self, out: &mut Vec<&'a DesignNode>) {
        out.push(self);
        for c in &self.children {
            c.walk(out);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesignStyle {
    pub name: String,
    pub range: Range,
    pub properties: Vec<DesignProperty>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesignTree {
    pub path: String,
    /// The file declares a layout (`layout` header or a root component).
    pub is_layout: bool,
    pub roots: Vec<DesignNode>,
    pub styles: Vec<DesignStyle>,
    /// C1 reported syntax errors; the tree is the error-recovering parse.
    pub has_errors: bool,
    /// Depth or node limits cut the tree short.
    pub truncated: bool,
}

impl DesignTree {
    pub fn find(&self, id: &str) -> Option<&DesignNode> {
        let first = id.split('.').next()?.parse::<usize>().ok()?;
        self.roots.get(first)?.find(id)
    }

    /// The innermost component whose construction contains `byte`.
    pub(crate) fn at(&self, byte: usize) -> Option<&DesignNode> {
        self.roots.iter().find_map(|r| r.at(byte))
    }

    pub fn nodes(&self) -> Vec<&DesignNode> {
        let mut out = vec![];
        for r in &self.roots {
            r.walk(&mut out);
        }
        out
    }
}

/// Build the design tree of any text, independent of an [`Analysis`] (designer scratch copies,
/// the CLI).
pub fn design_tree_of(path: &str, text: &str) -> DesignTree {
    let parsed = hidl_syntax::parse(text, hidl_syntax::ParseOptions::default());
    build_tree(path, &parsed.ast, text, !parsed.errors.is_empty())
}

pub(crate) fn build_tree(path: &str, ast: &Ast, text: &str, has_errors: bool) -> DesignTree {
    let lines = LineIndex::new(text);
    let mut b = Builder {
        ast,
        src: text,
        lines: &lines,
        count: 0,
        truncated: false,
    };
    let (roots, styles, header) = b.roots();
    DesignTree {
        path: path.to_owned(),
        is_layout: header || !roots.is_empty(),
        roots,
        styles,
        has_errors,
        truncated: b.truncated,
    }
}

#[derive(Clone)]
struct Ctx {
    entry: Span,
    annotations: Vec<NodeId>,
    slot: Option<String>,
    repeat: Option<Repeat>,
    condition: Option<Condition>,
}

impl Ctx {
    fn plain(entry: Span, annotations: Vec<NodeId>) -> Self {
        Self {
            entry,
            annotations,
            slot: None,
            repeat: None,
            condition: None,
        }
    }
}

struct Builder<'a> {
    ast: &'a Ast,
    src: &'a str,
    lines: &'a LineIndex,
    count: usize,
    truncated: bool,
}

impl<'a> Builder<'a> {
    fn text(&self, id: NodeId) -> &'a str {
        self.ast.nodes[id].span.text(self.src).unwrap_or("")
    }

    fn range(&self, span: Span) -> Range {
        self.lines.range(self.src, span)
    }

    fn roots(&mut self) -> (Vec<DesignNode>, Vec<DesignStyle>, bool) {
        let ast = self.ast;
        let mut roots = vec![];
        let mut styles = vec![];
        let mut header = false;
        let mut pending: Vec<NodeId> = vec![];
        for &id in &ast.nodes[ast.root].children {
            let n = &ast.nodes[id];
            match n.kind {
                N::Annotation => {
                    pending.push(id);
                    continue;
                }
                N::Header => {
                    header |= self.text(id).split_whitespace().next() == Some("layout");
                }
                N::Layout => {
                    let mut own = std::mem::take(&mut pending);
                    let mut construction = None;
                    for &c in &n.children {
                        match ast.nodes[c].kind {
                            N::Annotation => own.push(c),
                            N::Construction => construction = Some(c),
                            _ => {}
                        }
                    }
                    if let Some(c) = construction {
                        let start = own
                            .first()
                            .map_or(n.span.start, |&a| ast.nodes[a].span.start.min(n.span.start));
                        let ctx = Ctx::plain(
                            Span {
                                start,
                                end: n.span.end,
                            },
                            own,
                        );
                        let id = roots.len().to_string();
                        if let Some(node) = self.component(c, id, 0, ctx) {
                            roots.push(node);
                        }
                    }
                }
                N::Style => {
                    if let (Some(name), Some(&body)) =
                        (n.name.and_then(|s| s.text(self.src)), n.children.last())
                        && ast.nodes[body].kind == N::Body
                    {
                        let mut scratch = self.empty_node(String::new(), Span::default());
                        self.body(body, &mut scratch, 0);
                        styles.push(DesignStyle {
                            name: name.to_owned(),
                            range: self.range(n.span),
                            properties: scratch.properties,
                        });
                    }
                }
                _ => {}
            }
            pending.clear();
        }
        (roots, styles, header)
    }

    fn empty_node(&self, id: String, span: Span) -> DesignNode {
        let range = self.range(span);
        DesignNode {
            id,
            kind: String::new(),
            name: None,
            style: None,
            slot: None,
            range,
            kind_range: range,
            name_range: None,
            style_range: None,
            body_range: range,
            properties: vec![],
            handlers: vec![],
            annotations: vec![],
            preview: vec![],
            repeat: None,
            condition: None,
            comments: vec![],
            children: vec![],
            spans: NodeSpans::default(),
        }
    }

    fn component(
        &mut self,
        id: NodeId,
        address: String,
        depth: usize,
        ctx: Ctx,
    ) -> Option<DesignNode> {
        let ast = self.ast;
        let n = &ast.nodes[id];
        if n.kind != N::Construction {
            return None;
        }
        if depth > MAX_DESIGN_DEPTH || self.count >= MAX_DESIGN_NODES {
            self.truncated = true;
            return None;
        }
        let callee = *n.children.first()?;
        let body = *n.children.last()?;
        if callee == body || ast.nodes[body].kind != N::Body {
            return None;
        }
        self.count += 1;
        let style = n.children[1..n.children.len() - 1]
            .iter()
            .copied()
            .find(|&c| ast.nodes[c].kind == N::Path)
            .map(|c| ast.nodes[c].span);
        let kind_span = ast.nodes[callee].span;
        let mut node = self.empty_node(address, n.span);
        node.kind = self.text(callee).to_owned();
        node.kind_range = self.range(kind_span);
        node.name = n.name.and_then(|s| s.text(self.src)).map(str::to_owned);
        node.name_range = n.name.map(|s| self.range(s));
        node.style = style.and_then(|s| s.text(self.src)).map(str::to_owned);
        node.style_range = style.map(|s| self.range(s));
        node.body_range = self.range(ast.nodes[body].span);
        node.slot = ctx.slot;
        node.repeat = ctx.repeat;
        node.condition = ctx.condition;
        node.comments = leading_comments(self.src, ctx.entry.start).0;
        node.spans = NodeSpans {
            entry: ctx.entry,
            construction: n.span,
            kind: kind_span,
            name: n.name,
            style,
            body: ast.nodes[body].span,
        };
        for a in ctx.annotations {
            let an = &ast.nodes[a];
            let name = an
                .name
                .and_then(|s| s.text(self.src))
                .unwrap_or("")
                .to_owned();
            if name == "preview"
                && let Some(&pb) = an.children.last()
                && ast.nodes[pb].kind == N::Body
            {
                node.preview = self.object_entries(pb);
            }
            node.annotations.push(DesignAnnotation {
                name,
                source: self.text(a).to_owned(),
                range: self.range(an.span),
            });
        }
        self.body(body, &mut node, depth);
        Some(node)
    }

    fn push_child(&mut self, node: &mut DesignNode, id: NodeId, depth: usize, ctx: Ctx) {
        let address = if node.id.is_empty() {
            node.children.len().to_string()
        } else {
            format!("{}.{}", node.id, node.children.len())
        };
        if let Some(child) = self.component(id, address, depth + 1, ctx) {
            node.children.push(child);
        }
    }

    fn body(&mut self, body: NodeId, node: &mut DesignNode, depth: usize) {
        let ast = self.ast;
        let mut pending: Vec<NodeId> = vec![];
        for &c in &ast.nodes[body].children {
            let child = &ast.nodes[c];
            if child.kind == N::Annotation {
                pending.push(c);
                continue;
            }
            let start = pending
                .first()
                .map_or(child.span.start, |&a| ast.nodes[a].span.start);
            let entry = Span {
                start,
                end: child.span.end,
            };
            let annotations = std::mem::take(&mut pending);
            // One part, or those in braces.
            let governed = |id: NodeId| -> Vec<NodeId> {
                let part = |id: &NodeId| ast.nodes[*id].kind == N::Construction;
                match ast.nodes[id].kind {
                    N::Body => ast.nodes[id]
                        .children
                        .iter()
                        .copied()
                        .filter(part)
                        .collect(),
                    _ => vec![id].into_iter().filter(part).collect(),
                }
            };
            match child.kind {
                N::Construction => self.push_child(node, c, depth, Ctx::plain(entry, annotations)),
                N::For => {
                    let (Some(&pattern), Some(&inner)) =
                        (child.children.first(), child.children.last())
                    else {
                        continue;
                    };
                    if child.children.len() < 3 {
                        continue;
                    }
                    let iterable = child.children[child.children.len() - 2];
                    let p = &ast.nodes[pattern];
                    let variable = p
                        .name
                        .and_then(|s| s.text(self.src))
                        .unwrap_or("")
                        .to_owned();
                    let index = ast
                        .tokens_in(p.span)
                        .iter()
                        .filter(|t| t.kind == K::Word)
                        .nth(1)
                        .and_then(|t| t.span.text(self.src))
                        .map(str::to_owned);
                    let mut ctx = Ctx::plain(entry, annotations);
                    ctx.repeat = Some(Repeat {
                        variable,
                        index,
                        iterable: self.text(iterable).trim().to_owned(),
                        range: self.range(entry),
                    });
                    for part in governed(inner) {
                        self.push_child(node, part, depth, ctx.clone());
                    }
                }
                N::If => {
                    let Some(&cond) = child.children.first() else {
                        continue;
                    };
                    let source = self.text(cond).trim().to_owned();
                    for (i, &branch) in child.children.iter().enumerate().skip(1) {
                        let mut ctx =
                            Ctx::plain(entry, if i == 1 { annotations.clone() } else { vec![] });
                        ctx.condition = Some(Condition {
                            source: source.clone(),
                            negated: i > 1,
                            range: self.range(entry),
                        });
                        for part in governed(branch) {
                            self.push_child(node, part, depth, ctx.clone());
                        }
                    }
                }
                N::Property | N::Computed | N::Binding => {
                    let Some(name) = self.entry_name(c) else {
                        continue;
                    };
                    let Some(&value) = child.children.last() else {
                        continue;
                    };
                    let missing = child.children.len() == 1 && ast.nodes[value].kind == N::Path;
                    let kind = match child.kind {
                        N::Computed => PropertyKind::Computed,
                        N::Binding => PropertyKind::Binding,
                        _ => PropertyKind::Field,
                    };
                    let is_component = !missing
                        && kind == PropertyKind::Field
                        && ast.nodes[value].kind == N::Construction;
                    let value_span = if missing {
                        Span {
                            start: child.span.end,
                            end: child.span.end,
                        }
                    } else {
                        ast.nodes[value].span
                    };
                    let classified = if missing {
                        DesignValue::Expression(String::new())
                    } else if kind == PropertyKind::Field {
                        self.value(value, &name)
                    } else {
                        DesignValue::Expression(self.text(value).trim().to_owned())
                    };
                    node.properties.push(DesignProperty {
                        name: name.clone(),
                        kind,
                        value: classified,
                        source: value_span.text(self.src).unwrap_or("").trim().to_owned(),
                        range: self.range(entry),
                        value_range: self.range(value_span),
                        span: entry,
                        value_span,
                    });
                    if is_component {
                        let mut ctx = Ctx::plain(entry, annotations);
                        ctx.slot = Some(name);
                        self.push_child(node, value, depth, ctx);
                    }
                }
                N::Flag => {
                    if let Some(name) = child.name.and_then(|s| s.text(self.src)) {
                        node.properties.push(DesignProperty {
                            name: name.to_owned(),
                            kind: PropertyKind::Flag,
                            value: DesignValue::Bool(true),
                            source: name.to_owned(),
                            range: self.range(entry),
                            value_range: self.range(child.span),
                            span: entry,
                            value_span: child.span,
                        });
                    }
                }
                N::Spread => {
                    if let Some(&value) = child.children.first() {
                        let text = self.text(value).trim().to_owned();
                        node.properties.push(DesignProperty {
                            name: "...".into(),
                            kind: PropertyKind::Spread,
                            value: DesignValue::Expression(text.clone()),
                            source: text,
                            range: self.range(entry),
                            value_range: self.range(ast.nodes[value].span),
                            span: entry,
                            value_span: ast.nodes[value].span,
                        });
                    }
                }
                N::Handler => {
                    if let Some(name) = child.name.and_then(|s| s.text(self.src)) {
                        node.handlers.push(name.to_owned());
                    }
                }
                _ => {}
            }
        }
    }

    /// The full dotted or quoted name of a property-like entry.
    fn entry_name(&self, id: NodeId) -> Option<String> {
        let ast = self.ast;
        let n = &ast.nodes[id];
        if let Some(&first) = n.children.first()
            && ast.nodes[first].kind == N::Path
        {
            return Some(self.text(first).trim().to_owned());
        }
        let raw = n.name?.text(self.src)?;
        Some(unquote(raw).unwrap_or_else(|| raw.to_owned()))
    }

    fn object_entries(&self, body: NodeId) -> Vec<(String, DesignValue)> {
        let ast = self.ast;
        let mut out = vec![];
        for &c in &ast.nodes[body].children {
            let child = &ast.nodes[c];
            match child.kind {
                N::Property => {
                    if let (Some(name), Some(&value)) = (self.entry_name(c), child.children.last())
                        && !(child.children.len() == 1 && ast.nodes[value].kind == N::Path)
                    {
                        let v = self.value(value, &name);
                        out.push((name, v));
                    }
                }
                N::Flag => {
                    if let Some(name) = child.name.and_then(|s| s.text(self.src)) {
                        out.push((name.to_owned(), DesignValue::Bool(true)));
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn value(&self, id: NodeId, prop: &str) -> DesignValue {
        let ast = self.ast;
        let n = &ast.nodes[id];
        let text = self.text(id).trim();
        let expression = || DesignValue::Expression(text.to_owned());
        match n.kind {
            N::Literal => self.literal(id, text, prop).unwrap_or_else(expression),
            N::Unary => {
                let op = n.operator.and_then(|s| s.text(self.src));
                match (op, n.children.first().map(|&c| self.value(c, prop))) {
                    (Some("-"), Some(DesignValue::Int(v))) => {
                        v.checked_neg().map_or_else(expression, DesignValue::Int)
                    }
                    (Some("-"), Some(DesignValue::Float(v))) => DesignValue::Float(-v),
                    (
                        Some("-"),
                        Some(DesignValue::Measure {
                            value,
                            integral,
                            unit,
                        }),
                    ) => DesignValue::Measure {
                        value: -value,
                        integral,
                        unit,
                    },
                    (Some("!"), Some(DesignValue::Bool(b))) => DesignValue::Bool(!b),
                    _ => expression(),
                }
            }
            N::Location => {
                let relative = text.starts_with("$.");
                let rest = text
                    .strip_prefix("$.")
                    .or_else(|| text.strip_prefix('$'))
                    .unwrap_or("");
                let (key, arguments) = match rest.find('(') {
                    Some(i) => (rest[..i].trim(), true),
                    None => (rest.trim(), false),
                };
                DesignValue::Locale {
                    key: key.to_owned(),
                    relative,
                    arguments,
                }
            }
            N::Call => {
                let Some(&callee) = n.children.first() else {
                    return expression();
                };
                let args: Vec<NodeId> = n.children[1..]
                    .iter()
                    .map(|&a| {
                        let an = &ast.nodes[a];
                        if an.kind == N::Argument {
                            an.children.last().copied().unwrap_or(a)
                        } else {
                            a
                        }
                    })
                    .collect();
                if self.text(callee).trim() == "asset"
                    && let [arg] = args.as_slice()
                    && let DesignValue::Text(path) = self.value(*arg, "")
                {
                    return DesignValue::Asset(path);
                }
                expression()
            }
            N::Name => {
                if is_ident(text) {
                    DesignValue::Word(text.to_owned())
                } else {
                    expression()
                }
            }
            N::Member => {
                if is_path(text) {
                    DesignValue::Path(text.to_owned())
                } else {
                    expression()
                }
            }
            N::Reference => {
                let path = text.strip_prefix("ref").unwrap_or("").trim();
                if is_path(path) {
                    DesignValue::Reference(path.to_owned())
                } else {
                    expression()
                }
            }
            N::Group => match n.children.as_slice() {
                [only] => self.value(*only, prop),
                _ => expression(),
            },
            N::Tuple => {
                DesignValue::Tuple(n.children.iter().map(|&c| self.value(c, prop)).collect())
            }
            N::List => {
                if n.children.iter().any(|&c| ast.nodes[c].kind == N::Spread) {
                    expression()
                } else {
                    DesignValue::List(n.children.iter().map(|&c| self.value(c, prop)).collect())
                }
            }
            N::Object => match n.children.last() {
                Some(&body) if ast.nodes[body].kind == N::Body => {
                    DesignValue::Object(self.object_entries(body))
                }
                _ => expression(),
            },
            N::Construction => DesignValue::Component,
            _ => expression(),
        }
    }

    fn literal(&self, id: NodeId, text: &str, prop: &str) -> Option<DesignValue> {
        let ast = self.ast;
        let token = ast
            .tokens_in(ast.nodes[id].span)
            .iter()
            .find(|t| !t.kind.is_trivia())?;
        let digits = || text.replace('_', "");
        Some(match token.kind {
            K::Decimal => DesignValue::Int(digits().parse().ok()?),
            K::Real => DesignValue::Float(digits().parse().ok()?),
            K::Hex => {
                let hex = digits();
                let body = hex.strip_prefix("0x").or_else(|| hex.strip_prefix("0X"))?;
                if is_color_property(prop) && matches!(body.len(), 6 | 8) {
                    DesignValue::Color {
                        color: parse_color(&hex)?,
                        literal: text.to_owned(),
                    }
                } else {
                    DesignValue::Int(i64::from_str_radix(body, 16).ok()?)
                }
            }
            K::Measure => {
                let unit = MEASURE_UNITS.iter().find(|u| text.ends_with(*u))?;
                let number = text[..text.len() - unit.len()].replace('_', "");
                DesignValue::Measure {
                    value: number.parse().ok()?,
                    integral: !number.contains(['.', 'e', 'E']),
                    unit: (*unit).to_owned(),
                }
            }
            K::Size => {
                let (w, h) = text.split_once(['x', 'X'])?;
                DesignValue::Size {
                    width: w.replace('_', "").parse().ok()?,
                    height: h.replace('_', "").parse().ok()?,
                }
            }
            K::Version => DesignValue::Version(text.to_owned()),
            K::String => {
                let s = unquote(text)?;
                if is_color_property(prop)
                    && s.starts_with('#')
                    && let Some(color) = parse_color(&s)
                {
                    DesignValue::Color {
                        color,
                        literal: text.to_owned(),
                    }
                } else {
                    DesignValue::Text(s)
                }
            }
            K::Word => match text {
                "true" => DesignValue::Bool(true),
                "false" => DesignValue::Bool(false),
                "null" => DesignValue::Null,
                _ => return None,
            },
            _ => return None,
        })
    }
}

/// Comment lines directly above `start` (no blank line between), and the byte offset where that
/// block begins (the start of `start`'s line when there are none, or `start` itself when other
/// code shares the line before it).
pub(crate) fn leading_comments(src: &str, start: usize) -> (Vec<String>, usize) {
    let start = start.min(src.len());
    let line_start = src[..start].rfind(['\n', '\r']).map_or(0, |i| i + 1);
    if !src[line_start..start].trim().is_empty() {
        return (vec![], start);
    }
    let mut lines = vec![];
    let mut block_start = line_start;
    let mut cursor = line_start;
    while cursor > 0 {
        let prev_end = cursor - 1;
        let bytes = src.as_bytes();
        let prev_end = if prev_end > 0 && bytes[prev_end - 1] == b'\r' && bytes[prev_end] == b'\n' {
            prev_end - 1
        } else {
            prev_end
        };
        let prev_start = src[..prev_end].rfind(['\n', '\r']).map_or(0, |i| i + 1);
        let line = src[prev_start..prev_end].trim();
        let is_comment = line.starts_with("//") || (line.starts_with("/*") && line.ends_with("*/"));
        if !is_comment {
            break;
        }
        lines.push(line.to_owned());
        block_start = prev_start;
        cursor = prev_start;
    }
    lines.reverse();
    (lines, block_start)
}

/// Byte offset just past a same-line `//` comment and whitespace following `end`, or `end`.
pub(crate) fn line_tail(src: &str, end: usize) -> usize {
    let end = end.min(src.len());
    let rest = &src[end..];
    let line_len = rest.find(['\n', '\r']).unwrap_or(rest.len());
    let line = &rest[..line_len];
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with("//") {
        end + line_len
    } else {
        end
    }
}

impl Analysis {
    /// The layout design tree of a workspace file (Hex's `hidl/layoutTree`).
    pub fn design_tree(&self, path: &str) -> Result<DesignTree> {
        let file = self.source(path)?;
        let text = file.text(&self.db);
        let parsed = queries::parse(&self.db, file);
        Ok(build_tree(
            path,
            &parsed.ast,
            text,
            !parsed.errors.is_empty(),
        ))
    }

    /// Theme colours declared in the workspace's theme files, by name, as written.
    pub fn workspace_theme_colors(&self, path: &str) -> Vec<(String, String)> {
        self.workspace_index(path)
            .theme_colors
            .into_iter()
            .collect()
    }

    /// The innermost component at a cursor position, for syncing the tree with the editor.
    pub fn design_node_at(&self, path: &str, position: Position) -> Result<Option<String>> {
        let byte = self.offset(path, position)?;
        let tree = self.design_tree(path)?;
        Ok(tree.at(byte).map(|n| n.id.clone()))
    }
}
