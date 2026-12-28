//! The warnings and the hints about speed, and how loud a project or a comment beside a line makes them.
use super::manifest::{UNKNOWN_FIELD, UnknownField, error, fields};
use super::*;
use crate::Severity;
use hidl_syntax::Span;

/// All codes that `lints` can set with what they say, as `docs/spec/v1/diagnostics.md` lists them. Every other code is a
/// mistake, and nobody can turn that off.
pub const LINTS: [(&str, &str); 28] = [
    ("S001", "Arithmetic with a value of unknown type."),
    ("S002", "Untyped parameter that always receives the same type."),
    ("S003", "`freeze` in a loop."),
    ("S004", "List, object or function created in a loop."),
    ("S005", "`f32` and `f64` mixed in an expression."),
    ("S006", "Buffer index with a bounds check in each iteration."),
    ("S007", "Function without native code in the built program, with the reason."),
    ("W004", "A statement skipped in published games changes the behavior of the game."),
    ("W005", "Composed file path. The file may be missing in the published game."),
    ("W006", "Name in braces in a printed text without `$`."),
    ("W007", "Unused value. The statement has no effect."),
    ("W008", "Unused `let` or `var` in a function."),
    ("W009", "Unreachable code."),
    ("W010", "Navigation agent in a scene without a `NavMesh3D`."),
    ("W011", "Marker required by `@needs` missing in a scene."),
    ("W012", "Name in a layout that no script uses, for example a button without effect."),
    ("W013", "Waiting function started in every tick while earlier calls are still running."),
    ("W014", "`once` or `when` in a loop. All iterations share one state."),
    ("W015", "`on change` that sets its own variable after an `await` and triggers itself again."),
    ("W016", "`on change` for a list or map that is modified, but never assigned."),
    ("W017", "Field that duplicates the state of `once` or `when`."),
    ("W018", "`while true` in a behaviour without an exit or a wait."),
    ("W019", "`x += …` with an `await`. Changes to `x` during the wait are lost."),
    ("W020", "Component, value or call without effect."),
    ("W021", "`for` with `to` up to the length of a list. Exceeds the last index by one."),
    ("W022", "Range that ends with `+ 1`. Use `to`."),
    ("W023", "Function named like a test that is never run."),
    ("W024", "Test without anything that can fail."),
];

/// What `lints` says.
pub type Lints = BTreeMap<String, LintLevel>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LintLevel {
    Allow,
    Warn,
    Deny,
}

impl LintLevel {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "allow" => Some(Self::Allow),
            "warn" => Some(Self::Warn),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

/// How loud the message `code` is at the byte `at` of a script, or `None` if it isn't told there. `usual` is how loud it
/// is if nobody says anything.
pub fn severity(code: &str, usual: Severity, source: &str, at: usize, lints: Option<&Lints>) -> Option<Severity> {
    if !LINTS.iter().any(|(known, _)| *known == code) {
        return Some(usual);
    }
    if is_allowed_beside(source, at, code) {
        return None;
    }
    match lints.and_then(|lints| lints.get(code)) {
        Some(LintLevel::Allow) => None,
        Some(LintLevel::Warn) => Some(Severity::Warning),
        Some(LintLevel::Deny) => Some(Severity::Error),
        None => Some(usual),
    }
}

/// Whether `// hidl: allow(S004, W008)` stands in the line of this byte or in the one above it.
fn is_allowed_beside(source: &str, at: usize, code: &str) -> bool {
    let bytes = source.as_bytes();
    let at = at.min(bytes.len());
    let start = bytes[..at].iter().rposition(|&b| b == b'\n').map_or(0, |line| line + 1);
    let end = bytes[at..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |line| at + line);
    let above = start.checked_sub(1).map(|end| (bytes[..end].iter().rposition(|&b| b == b'\n').map_or(0, |line| line + 1), end));
    [Some((start, end)), above].into_iter().flatten().any(|(start, end)| allows(&source[start..end], code))
}

fn allows(line: &str, code: &str) -> bool {
    let listed = || {
        let comment = line.split_once("//")?.1.trim_start();
        let list = comment.strip_prefix("hidl:")?.trim_start().strip_prefix("allow(")?;
        Some(list.split_once(')')?.0)
    };
    listed().is_some_and(|list| list.split(',').any(|one| one.trim() == code))
}

/// Reads `lints: { … }`.
pub(super) fn read(f: &File<'_>, id: NodeId) -> Result<Lints, ManifestError> {
    let node = &f.ast.nodes[id];
    let Some(&body) = node.children.last().filter(|_| node.kind == N::Object) else {
        return Err(error(&f.path, node.span, "R001", "`lints` requires codes in braces: `lints: { W008: deny }`"));
    };
    let entries = fields(f, body)?;
    let mut unknown = unknown(f, body);
    if unknown.len() > 1 {
        // All of them are told at once, or somebody takes one out and hears of the next.
        let names: Vec<_> = unknown.iter().map(|one| format!("'{}'", one.path[1])).collect();
        let (last, rest) = names.split_last().unwrap();
        unknown[0].error.message = format!("Unknown codes in `lints`: {} and {last}. {}", rest.join(", "), all_codes());
    }
    if let Some(first) = unknown.into_iter().next() {
        return Err(first.error);
    }
    let level = |(code, id): (String, NodeId)| {
        let span = f.ast.nodes[id].span;
        let raw = span.text(f.source).unwrap_or("");
        let word = graph::decode(raw).unwrap_or_else(|| raw.trim().to_owned());
        match LintLevel::parse(&word) {
            Some(level) => Ok((code, level)),
            None => Err(error(&f.path, span, "R001", format!("'{code}' must be allow, warn or deny, not '{word}'"))),
        }
    };
    entries.into_iter().map(level).collect()
}

/// The codes in the braces of `lints` that aren't any.
pub(super) fn unknown(f: &File<'_>, body: NodeId) -> Vec<UnknownField> {
    let fields = f.ast.nodes[body].children.iter().map(|&id| &f.ast.nodes[id]);
    let unknown = fields.filter_map(|field| {
        let span: Span = field.name?;
        let code = manifest::name_of(f, field);
        if LINTS.iter().any(|(known, _)| *known == code) {
            return None;
        }
        // The code of a mistake isn't meant for one of a warning that looks like it.
        let is_mistake = code.len() == 4 && code.starts_with(['A', 'C', 'L', 'P', 'R', 'T', 'V']) && code[1..].bytes().all(|b| b.is_ascii_digit());
        let near = if is_mistake { vec![] } else { nearest(&code) };
        let message = match near[..] {
            [] => format!("Unknown code '{code}' in `lints`. {}", all_codes()),
            [one] => format!("Unknown code '{code}' in `lints`. Did you mean '{one}'?"),
            [one, other, ..] => format!("Unknown code '{code}' in `lints`. Did you mean '{one}' or '{other}'?"),
        };
        let only = near.first().copied().filter(|_| near.len() == 1);
        let error = error(&f.path, span, UNKNOWN_FIELD, message);
        Some(UnknownField { path: vec!["lints".into(), code], near: only, error })
    });
    unknown.collect()
}

/// The codes that have one letter other than this one, or only a capital. If there are more than two, none of them is a
/// good guess.
fn nearest(code: &str) -> Vec<&'static str> {
    let wrong = |known: &str| known.bytes().zip(code.bytes()).filter(|(a, b)| !a.eq_ignore_ascii_case(b)).count();
    let codes = LINTS.iter().map(|&(known, _)| known).filter(|known| known.len() == code.len());
    let fewest = codes.clone().map(wrong).min().filter(|&fewest| fewest <= 1);
    let near: Vec<_> = codes.filter(|known| Some(wrong(known)) == fewest).collect();
    if near.len() > 2 { vec![] } else { near }
}

/// "It sets the hints S001 to S007 and the warnings W004 to W022, and a mistake stays one."
fn all_codes() -> String {
    let range = |letter: char| {
        let mut codes = LINTS.iter().map(|&(code, _)| code).filter(|code| code.starts_with(letter));
        let first = codes.next().unwrap_or_default();
        format!("{first} to {}", codes.next_back().unwrap_or(first))
    };
    format!("Configurable: hints {} and warnings {}. Errors can't be changed", range('S'), range('W'))
}
