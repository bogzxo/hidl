//! C2 owns query identity, expansion and diagnostics. C3 provides execution.
use crate::{Module, Profile, Program};
use hidl_syntax::{Ast, NodeId, NodeKind as N, ParseOptions, Span, parse};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};
mod expand;

/// Immutable, serializable compile-time results. Floats compare by bits.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum Data {
    Unit,
    Null,
    Bool(bool),
    Int(i64),
    F32(u32),
    F64(u64),
    Text(String),
    List(Vec<Data>),
    Tuple(Vec<Data>),
    Object(Vec<(String, Data)>),
}
impl Data {
    pub fn literal(&self) -> String {
        match self {
            Self::Unit | Self::Null => "null".into(),
            Self::Bool(v) => v.to_string(),
            Self::Int(v) => v.to_string(),
            Self::F32(v) => format!("{:?}", f32::from_bits(*v)),
            Self::F64(v) => format!("{:?}", f64::from_bits(*v)),
            Self::Text(v) => format!("{v:?}"),
            Self::List(v) => format!(
                "[{}]",
                v.iter().map(Self::literal).collect::<Vec<_>>().join(",")
            ),
            Self::Tuple(v) => format!(
                "({})",
                v.iter().map(Self::literal).collect::<Vec<_>>().join(",")
            ),
            Self::Object(v) => format!(
                "new {{{}}}",
                v.iter()
                    .map(|(k, v)| format!("{k}:{}", v.literal()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
    pub fn spelling(&self) -> Option<&'static str> {
        match self {
            Self::Bool(_) => Some("bool"),
            Self::Int(_) => Some("int"),
            Self::F32(_) => Some("f32"),
            Self::F64(_) => Some("float"),
            Self::Text(_) => Some("text"),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Context {
    pub version: String,
    pub values: BTreeMap<String, Data>,
    pub resources: BTreeMap<String, Vec<u8>>,
    pub dependency_lock: Vec<u8>,
    pub semantics: BTreeMap<String, Vec<u8>>,
}
impl Default for Context {
    fn default() -> Self {
        let mut values = BTreeMap::new();
        values.insert(
            "config".into(),
            Data::Object(vec![("trace".into(), Data::Bool(false))]),
        );
        values.insert(
            "target".into(),
            Data::Object(vec![
                ("os".into(), Data::Text(std::env::consts::OS.into())),
                ("arch".into(), Data::Text(std::env::consts::ARCH.into())),
                ("has_jit".into(), Data::Bool(true)),
            ]),
        );
        values.insert(
            "profile".into(),
            Data::Object(vec![("name".into(), Data::Text("debug".into()))]),
        );
        Self {
            version: concat!("hidl-v1/", env!("CARGO_PKG_VERSION")).into(),
            values,
            resources: BTreeMap::new(),
            dependency_lock: vec![],
            semantics: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Budget {
    pub steps: u64,
    pub bytes: usize,
    pub depth: usize,
    pub nodes: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            steps: 100_000,
            bytes: 8 << 20,
            depth: 64,
            nodes: 65_536,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct Cost {
    pub steps: u64,
    pub bytes: usize,
    pub nodes: usize,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Error {
    pub code: &'static str,
    pub path: String,
    pub span: Span,
    pub message: String,
    pub trace: Vec<String>,
    pub steps: u64,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}..{} {} {} [{}]",
            self.path,
            self.span.start,
            self.span.end,
            self.code,
            self.message,
            self.trace.join(" -> ")
        )
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Debug)]
pub struct Outcome {
    pub value: Data,
    pub cost: Cost,
}
/// Implementations receive only verified Debug code. Never reuse a runtime
/// world, host registry, or ambient system capabilities in this sandbox.
pub trait Evaluator {
    fn evaluate(&mut self, program: Program, limits: Budget) -> Result<Outcome>;
}
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
struct Key {
    path: String,
    source: String,
    context: Rc<Context>,
    limits: Budget,
}
#[derive(Default)]
pub struct Cache {
    entries: HashMap<Key, Outcome>,
    pub evaluations: u64,
    pub hits: u64,
}
#[derive(Debug, Clone)]
pub struct Origin {
    pub generated: Span,
    pub source: Span,
}
#[derive(Debug, Clone)]
pub struct Output {
    pub source: String,
    pub constants: BTreeMap<String, Data>,
    pub origins: Vec<Origin>,
    pub cost: Cost,
    pub dependencies: Vec<String>,
}
impl Output {
    /// Map a generated byte range back to its invoking source, including
    /// untouched regions shifted by expansion.
    pub fn original(&self, span: Span) -> Span {
        let map = |pos: usize, end: bool| {
            let mut delta = 0isize;
            for o in &self.origins {
                if pos < o.generated.start {
                    break;
                }
                if pos < o.generated.end || end && pos == o.generated.end {
                    return if end { o.source.end } else { o.source.start };
                }
                delta = o.source.end as isize - o.generated.end as isize;
            }
            pos.saturating_add_signed(delta)
        };
        Span {
            start: map(span.start, false),
            end: map(span.end, true),
        }
    }
}
impl Cache {
    pub fn expand(
        &mut self,
        evaluator: &mut impl Evaluator,
        input: Module<'_>,
        context: &Context,
        limits: Budget,
    ) -> Result<Output> {
        expand::expand(self, evaluator, input, context, limits)
    }
    pub fn clear(&mut self) {
        self.entries.clear()
    }
}
/// Detect syntax that requires a staged pass without evaluating it.
pub fn required(source: &str) -> bool {
    hidl_syntax::lex(source, ParseOptions::default())
        .tokens
        .iter()
        .any(|t| {
            t.kind == hidl_syntax::TokenKind::Word
                && matches!(
                    t.span.text(source),
                    Some("comptime" | "const" | "compile_error")
                )
        })
}
