//! The warnings and the hints about speed, and how loud a project or a comment beside a line makes them.
use super::manifest::{UNKNOWN_FIELD, UnknownField, error, fields};
use super::*;
use crate::Severity;
use hidl_syntax::Span;

/// All codes that `lints` can set with what they say, as `docs/spec/v1/diagnostics.md` lists them. Every other code is a
/// mistake, and nobody can turn that off.
pub const LINTS: [(&str, &str); 28] = [
    ("S001", "Calculating with a value whose type isn't known."),
    ("S002", "A parameter without a type, although all calls give the same one."),
    ("S003", "`freeze` in a loop."),
    ("S004", "A list, an object or a function is made in a loop."),
    ("S005", "`f32` and `f64` in one calculation."),
    ("S006", "An index of a buffer that is checked each time."),
    ("S007", "A function that a built program doesn't have as machine code, and why."),
    ("W004", "A line that a published game leaves out changes the game."),
    ("W005", "A script puts the path of a file together, so a published game may lack that file."),
    ("W006", "A printed text holds the name of a value in braces and has no `$` in front of it."),
    ("W007", "A value that nothing takes, so the line does nothing."),
    ("W008", "A `let` or a `var` in a function that nothing reads."),
    ("W009", "A line that is never reached."),
    ("W010", "A figure of a scene is to find its path, and the scene has no `NavMesh3D`."),
    ("W011", "A scene lacks a marker that the `@needs` of its kind asks for."),
    ("W012", "A name in a layout that no script asks for, so a button does nothing."),
    ("W013", "A function that waits is begun again in every tick, while the ones before still run."),
    ("W014", "A `once` or a `when` in a loop, which has one memory for all rounds of it."),
    ("W015", "A hook `on change` that sets its own variable behind an `await`, so it calls itself again."),
    ("W016", "A hook `on change` for a list or a map that only changes inside and is never set."),
    ("W017", "A field that only remembers what `once` or `when` remembers by itself."),
    ("W018", "A `while true` of a behaviour that nothing ends and in which nothing waits."),
    ("W019", "`x += …` with an `await` in it, which loses what others add to `x` meanwhile."),
    ("W020", "A component, a value or a call that has no effect where it stands."),
    ("W021", "A `for` up to the length of a list with `to`, which goes one place too far."),
    ("W022", "A range that ends with `+ 1`, which `to` says without it."),
    ("W023", "A function with the name of a test, which nothing runs."),
    ("W024", "A test in which nothing can fail."),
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
        return Err(error(&f.path, node.span, "R001", "`lints` has codes in braces, such as `lints: { W008: deny }`"));
    };
    let entries = fields(f, body)?;
    let mut unknown = unknown(f, body);
    if unknown.len() > 1 {
        // All of them are told at once, or somebody takes one out and hears of the next.
        let names: Vec<_> = unknown.iter().map(|one| format!("'{}'", one.path[1])).collect();
        let (last, rest) = names.split_last().unwrap();
        unknown[0].error.message = format!("`lints` has no codes {} and {last}. {}", rest.join(", "), all_codes());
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
            None => Err(error(&f.path, span, "R001", format!("'{code}' is allow, warn or deny, and not '{word}'"))),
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
            [] => format!("`lints` has no code '{code}'. {}", all_codes()),
            [one] => format!("`lints` has no code '{code}'. Did you mean '{one}'?"),
            [one, other, ..] => format!("`lints` has no code '{code}'. Did you mean '{one}' or '{other}'?"),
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
    format!("It sets the hints {} and the warnings {}, and a mistake stays one", range('S'), range('W'))
}
