#![doc = include_str!("../../../../docs/agent/language/types.md")]
use crate::{
    Diagnostic, Resolution,
    mir::{self, Binary as B, Type as T},
};
use hidl_syntax::NodeKind as N;

/// Project or file typing strictness (WP-6.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TypingMode {
    #[default]
    Loose,
    Checked,
    Strict,
}

impl TypingMode {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "loose" => Some(Self::Loose),
            "checked" => Some(Self::Checked),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

/// Severity for [`check_with_mode`] findings (`checked` warns, `strict` errors).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeSeverity {
    Warning,
    Error,
}

/// Diagnostic produced by [`check_with_mode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeReport {
    pub severity: TypeSeverity,
    pub diagnostic: Diagnostic,
}

/// Returns true if a file starts with a `loose;` header opting out of strict checking.
pub fn has_loose_header(source: &str) -> bool {
    source
        .lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty()
                && !["//", "version "]
                    .iter()
                    .any(|start| line.starts_with(start))
        })
        .is_some_and(|line| line.starts_with("loose;"))
}

/// Run typing-mode checks (`loose`, `checked`, `strict`) across a resolved graph.
///
/// - `loose`: no extra diagnostics.
/// - `checked`: warns on implicit `dynamic` bindings/parameters without annotations.
/// - `strict`: errors on implicit `dynamic`, requires known target shapes on object
///   literals, and flags unguarded nullable (`T?`) member/call uses unless narrowed by
///   flow typing (`if (x != null)` / `if (x == null) return;`).
pub fn check_with_mode(
    res: &Resolution<'_>,
    mode: TypingMode,
    allow_loose: &[String],
) -> Vec<TypeReport> {
    if mode == TypingMode::Loose {
        return Vec::new();
    }
    let severity = match mode {
        TypingMode::Checked => TypeSeverity::Warning,
        TypingMode::Strict => TypeSeverity::Error,
        TypingMode::Loose => return Vec::new(),
    };
    let mut reports = Vec::new();
    for (file_idx, f) in res.files.iter().enumerate() {
        if has_loose_header(f.source) {
            continue;
        }
        if let Some(proj) = &res.project
            && let Some(ns) = proj.namespaces.get(file_idx)
            && allow_loose.iter().any(|allowed| allowed == ns)
        {
            continue;
        }
        let nodes = &f.ast.nodes;
        let mut nullable_bindings = std::collections::BTreeSet::<String>::new();
        for (id, n) in nodes.iter().enumerate() {
            let site = crate::Site {
                file: file_idx,
                span: n.span,
            };
            match n.kind {
                N::Parameter | N::Let | N::Var => {
                    let has_ty = n.children.iter().any(|&c| nodes[c].kind == N::Type);
                    if let Some(ty_node) = n
                        .children
                        .iter()
                        .find(|&&c| nodes[c].kind == N::Type)
                        .map(|&c| &nodes[c])
                        && let Some(text) = ty_node.span.text(f.source)
                    {
                        if text.trim_end().ends_with('?')
                            && let Some(name) = n.name.and_then(|s| s.text(f.source))
                        {
                            nullable_bindings.insert(name.to_owned());
                        }
                        if text.trim() == "dynamic" {
                            // Explicit `dynamic` escape hatch is always allowed.
                            continue;
                        }
                    }
                    if !has_ty && matches!(n.kind, N::Parameter) {
                        let is_lifecycle_tick_param = nodes.iter().any(|owner| {
                            owner.kind == N::Function
                                && owner.children.contains(&id)
                                && owner.operator.and_then(|s| s.text(f.source)) == Some("on")
                                && matches!(
                                    owner.name.and_then(|s| s.text(f.source)),
                                    Some("fixed_tick" | "frame_tick")
                                )
                        });
                        if is_lifecycle_tick_param {
                            continue;
                        }
                        let name = n.name.and_then(|s| s.text(f.source)).unwrap_or("_");
                        let diag_severity = match severity {
                            TypeSeverity::Warning => crate::Severity::Warning,
                            TypeSeverity::Error => crate::Severity::Error,
                        };
                        reports.push(TypeReport {
                            severity,
                            diagnostic: site
                                .error(
                                    "T014",
                                    format!(
                                        "Parameter '{name}' is implicitly dynamic in {mode:?} mode"
                                    ),
                                )
                                .with_severity(diag_severity),
                        });
                    }
                    if mode == TypingMode::Strict
                        && !has_ty
                        && let Some(&rhs) = n.children.last()
                        && nodes[rhs].kind == N::Object
                    {
                        reports.push(TypeReport {
                            severity: TypeSeverity::Error,
                            diagnostic: site.error(
                                "T015",
                                "Object literal requires a target struct annotation in strict mode",
                            ),
                        });
                    }
                }
                N::Member if mode == TypingMode::Strict => {
                    if let Some(&recv) = n.children.first()
                        && nodes[recv].kind == N::Name
                        && let Some(name) = nodes[recv].span.text(f.source)
                        && nullable_bindings.contains(name)
                        && !is_null_checked_ancestor(nodes, id, name, f.source)
                    {
                        reports.push(TypeReport {
                            severity: TypeSeverity::Error,
                            diagnostic: site.error(
                                "T016",
                                format!("Nullable value '{name}' must be null-checked before member access"),
                            ),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    reports
}

fn is_null_checked_ancestor(
    nodes: &[hidl_syntax::Node],
    target: hidl_syntax::NodeId,
    name: &str,
    source: &str,
) -> bool {
    nodes.iter().any(|n| {
        n.kind == N::If
            && n.children.first().is_some_and(|&cond| {
                nodes[cond]
                    .span
                    .text(source)
                    .is_some_and(|t| t.contains(name) && t.contains("null") && t.contains("!="))
            })
            && n.children[1..].iter().any(|&branch| {
                nodes[branch].span.start <= nodes[target].span.start
                    && nodes[target].span.end <= nodes[branch].span.end
            })
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Contextual length annotation with px as its default literal unit.
    Length,
    Px,
    Pt,
    Em,
    Percent,
    Deg,
    Frames,
    Ms,
    Seconds,
}

impl Unit {
    pub const ALL: [Self; 8] = [
        Self::Px,
        Self::Pt,
        Self::Em,
        Self::Percent,
        Self::Deg,
        Self::Frames,
        Self::Ms,
        Self::Seconds,
    ];
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Px => "px",
            Self::Pt => "pt",
            Self::Em => "em",
            Self::Percent => "%",
            Self::Deg => "deg",
            Self::Frames => "fr",
            Self::Ms => "ms",
            Self::Seconds => "s",
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "length" => Some(Self::Length),
            "percent" => Some(Self::Percent),
            "angle" => Some(Self::Deg),
            "frames" => Some(Self::Frames),
            "duration" => Some(Self::Ms),
            _ => Self::ALL.into_iter().find(|u| u.suffix() == name),
        }
    }
    pub fn length(self) -> bool {
        matches!(
            self,
            Self::Length | Self::Px | Self::Pt | Self::Em | Self::Percent
        )
    }
    pub fn time(self) -> bool {
        matches!(self, Self::Ms | Self::Seconds)
    }
    pub fn compatible(self, other: Self) -> bool {
        self == other || self.length() && other.length() || self.time() && other.time()
    }
    pub(crate) fn result(op: B, l: T, r: T) -> Option<T> {
        match (l, r) {
            (T::Measure(a), T::Measure(b)) if a.compatible(b) && op.comparison() => Some(T::Bool),
            (T::Measure(a), T::Measure(b)) if a.compatible(b) && matches!(op, B::Add | B::Sub) => {
                Some(l)
            }
            (T::Measure(u), n)
                if n.number()
                    && (u != Self::Frames || n == T::Int)
                    && matches!(op, B::Mul | B::Div) =>
            {
                Some(l)
            }
            (n, T::Measure(u))
                if n.number() && (u != Self::Frames || n == T::Int) && op == B::Mul =>
            {
                Some(r)
            }
            _ => None,
        }
    }
}

/// Returns the first invalid segment. The button alphabet comes from the host.
pub fn invalid_motion<'a>(text: &'a str, buttons: &[impl AsRef<str>]) -> Option<&'a str> {
    let directions = text
        .bytes()
        .take_while(|b| matches!(b, b'1'..=b'9'))
        .count();
    if directions == 0 {
        return Some(
            text.get(..text.chars().next().map_or(0, char::len_utf8))
                .unwrap_or(""),
        );
    }
    let mut seen = std::collections::BTreeSet::new();
    text[directions..].split('+').find(|&button| {
        button.is_empty()
            || !button.bytes().all(|b| b.is_ascii_uppercase())
            || !buttons.iter().any(|name| name.as_ref() == button)
            || !seen.insert(button)
    })
}

/// Type-check a resolved module and return the same verified MIR consumed by the emitter.
/// Source features awaiting later passes retain their explicit lowering error.
pub fn check(res: &Resolution<'_>) -> Result<mir::Module, CheckError> {
    check_with_buttons(res, &[])
}
/// Override the standalone motion alphabet. The emitted MIR owns the names.
pub fn check_with_buttons(
    res: &Resolution<'_>,
    buttons: &[&str],
) -> Result<mir::Module, CheckError> {
    let shapes = crate::shapes::analyze(res);
    if !res.errors.is_empty() {
        return Err(CheckError::Diagnostics(res.errors.clone()));
    }
    if !shapes.errors.is_empty() {
        return Err(CheckError::Diagnostics(shapes.errors));
    }
    mir::lower_with_buttons(res, &shapes, buttons).map_err(|err| classify(res, err, buttons))
}
#[derive(Debug)]
pub enum CheckError {
    Diagnostics(Vec<Diagnostic>),
    Lower(mir::LowerError),
}
pub(crate) fn classify(res: &Resolution<'_>, err: mir::LowerError, buttons: &[&str]) -> CheckError {
    if let mir::LowerError::Element(site, message, suggestion) = err {
        let mut diagnostic = site.error("T010", message);
        match suggestion {
            Some(new) if new.contains(' ') => diagnostic = diagnostic.instead(new),
            suggestion => diagnostic.suggestion = suggestion,
        }
        return CheckError::Diagnostics(vec![diagnostic]);
    }
    let mir::LowerError::Unsupported(site, reason) = err else {
        return CheckError::Lower(err);
    };
    let text = site.span.text(res.files[site.file].source).unwrap_or("");
    let code = match reason {
        "integer out of range"
        | "float out of range"
        | "f32 out of range"
        | "fraction cannot initialize int"
        | "frames require integer" => "T009",
        "incompatible units" | "invalid unit product" => "T004",
        "invalid motion" | "motion requires constant text" => "T005",
        "incompatible types"
        | "unsupported arithmetic types"
        | "incompatible comparison"
        | "unsupported prefix operation"
        | "wrong argument count"
        | "wrong tuple length"
        | "immutable target"
        | "missing result"
        | "non-callable value" => "T010",
        _ => return CheckError::Lower(err),
    };
    let message = match code {
        "T004" => format!(
            "Incompatible dimensions in '{text}'. Use compatible units or an explicit conversion with layout context or a frame rate."
        ),
        "T005" => {
            let buttons = if buttons.is_empty() {
                &["P", "K"]
            } else {
                buttons
            };
            let token = crate::graph::decode(text);
            let bad = token
                .as_deref()
                .and_then(|t| invalid_motion(t, buttons))
                .unwrap_or(text);
            format!(
                "Invalid segment '{bad}'. Expected constant text with directions 1-9 followed by distinct buttons from {}.",
                buttons.join(", ")
            )
        }
        _ => format!("{reason}: {text}"),
    };
    CheckError::Diagnostics(vec![site.error(code, message)])
}
