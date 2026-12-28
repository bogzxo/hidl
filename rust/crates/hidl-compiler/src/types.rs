#![doc = include_str!("../../../../docs/agent/language/types.md")]
use crate::{
    Diagnostic, Resolution,
    gameplay::schema,
    mir::{self, Binary as B, Type as T},
};
use hidl_syntax::NodeKind as N;

/// How much a script has to say about its types. A script on its own and a project that says nothing are `checked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TypingMode {
    Loose,
    #[default]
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

/// Where names stand whose declaration says `dynamic`, by the file and the byte.
fn dynamic(res: &Resolution<'_>) -> std::collections::HashSet<(usize, usize)> {
    let is_dynamic = |reference: &&crate::Reference| {
        let Some(slot) = res.target(reference) else { return false };
        let binding = res.binding(slot);
        let Some(file) = res.files.get(binding.site.file) else { return false };
        let nodes = &file.ast.nodes;
        let Some(node) = nodes.get(binding.node) else { return false };
        let ty = node.children.iter().map(|&child| &nodes[child]).find(|child| child.kind == N::Type);
        let ty = ty.map(|ty| file.type_text(ty.span).trim().trim_end_matches('?'));
        ty == Some("dynamic") && node.kind != N::Function
    };
    res.references.iter().filter(is_dynamic).map(|reference| (reference.site.file, reference.site.span.start)).collect()
}

/// The parameters that need no type, because whoever calls the function says what it hands over: the engine, or what a function is
/// given to, as in `list.map((at, item) => …)`. Nobody says that for something `dynamic`.
fn handed(f: &crate::File<'_>, is_dynamic: impl Fn(usize) -> bool) -> std::collections::HashSet<hidl_syntax::NodeId> {
    let nodes = &f.ast.nodes;
    let word = |span: Option<hidl_syntax::Span>| span.and_then(|span| span.text(f.source));
    let calls = |name: &str| schema::D2.calls.iter().chain(schema::D3.calls).any(|call| call.name == name);
    let mut found = std::collections::HashSet::new();
    for n in nodes {
        match n.kind {
            N::Function if word(n.operator) == Some("on") || word(n.name).is_some_and(calls) => found.extend(&n.children),
            N::Call => {
                let mut root = n.children.first();
                while let Some(&id) = root
                    && matches!(nodes[id].kind, N::Member | N::Index | N::Call)
                {
                    root = nodes[id].children.first();
                }
                if root.is_some_and(|&id| nodes[id].kind == N::Name && is_dynamic(nodes[id].span.start)) {
                    continue;
                }
                let given = n.children.iter().skip(1).map(|&given| match nodes[given].kind {
                    N::Argument => nodes[given].children.last().copied().unwrap_or(given),
                    _ => given,
                });
                let functions = given.filter(|&given| nodes[given].kind == N::Lambda);
                found.extend(functions.flat_map(|function| &nodes[function].children));
            }
            _ => {}
        }
    }
    found
}

/// Run typing-mode checks (`loose`, `checked`, `strict`) across a resolved graph.
///
/// - `loose`: no extra diagnostics.
/// - `checked`: warns on implicit `dynamic` bindings/parameters without annotations.
/// - `strict`: errors on implicit `dynamic` and requires known target shapes on object
///   literals. What may be `null` where it has to be something is found with the types,
///   see `fits`.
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
    let dynamic = dynamic(res);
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
        let handed = handed(f, |byte| dynamic.contains(&(file_idx, byte)));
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
                        && f.type_text(ty_node.span).trim() == "dynamic"
                    {
                        // Explicit `dynamic` escape hatch is always allowed.
                        continue;
                    }
                    if !has_ty && matches!(n.kind, N::Parameter) {
                        if handed.contains(&id) {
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
                                        "'{name}' has no type annotation, so its values aren't checked. Add one, for example `{name}: int`."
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
                                "Can't infer the struct type. Write its name before the `{`.",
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
            // What is left of it after the other went into it as often as it can.
            (T::Measure(a), T::Measure(b)) if a.compatible(b) && op == B::Rem => Some(l),
            // How many times the one goes into the other.
            (T::Measure(a), T::Measure(b)) if a.compatible(b) && op == B::Div => Some(T::F64),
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
/// Everything about types that is wrong in scripts, where compiling them says the first of it. `mode` is the one of
/// their project if nothing is given. If some names aren't known, it is what can be said without them.
pub fn all_errors(res: &Resolution<'_>, mode: Option<TypingMode>) -> Vec<Diagnostic> {
    let is_error = |d: &&Diagnostic| d.severity.is_error();
    let mut early = res.errors.iter().filter(is_error).peekable();
    if early.peek().is_some() {
        // What the parser made of something it couldn't read would give mistakes that aren't there.
        if early.clone().any(|d| d.code.starts_with(['L', 'P'])) {
            return vec![];
        }
        let mut found = crate::fits::check(res);
        found.retain(|d| !early.clone().any(|known| overlap(d, known)));
        return crate::perf::apply_lint_controls(res, found);
    }
    let mode = crate::bytecode::effective_typing_mode(res, mode);
    let mut result: Vec<_> = check_with_mode(res, mode, &[])
        .into_iter()
        .map(|report| report.diagnostic)
        .collect();
    let shapes = crate::shapes::analyze(res);
    if !shapes.errors.iter().any(|d| d.severity.is_error()) {
        for error in mir::all_errors(res, &shapes, mode) {
            if let CheckError::Diagnostics(errors) = classify(res, error, &[]) {
                result.extend(errors);
            }
        }
        result = with_unfit(res, result);
    }
    // A number that is written out is told of once, with what is wrong about the number.
    let numbers: Vec<_> = result.iter().filter(|d| d.code == "T009").map(|d| d.site).collect();
    result.retain(|d| d.code != "T010" || !numbers.contains(&d.site));
    let mut seen = std::collections::BTreeSet::new();
    result.retain(|d| seen.insert((d.site.file, d.site.span.start, d.site.span.end, d.code)));
    crate::perf::apply_lint_controls(res, result)
}

fn overlap(a: &Diagnostic, b: &Diagnostic) -> bool {
    let (a, b) = (a.site, b.site);
    a.file == b.file && a.span.start < b.span.end && b.span.start < a.span.end
}

/// What lowering found, and what [`crate::fits`] knows besides. Where both say something, lowering has more to say
/// about it, except about how many values a call gives, which cases there are, what a class is made with, what may be
/// `null` and which function gives nothing.
pub(crate) fn with_unfit(res: &Resolution<'_>, mut found: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut unfit = crate::fits::check(res);
    let counts = |known: &Diagnostic| known.message.starts_with("Wrong number of ") || known.message.starts_with("Unknown case");
    // Lowering doesn't know that `null` would fit too.
    let or_null = |d: &Diagnostic| d.message.strip_prefix("Expected ").is_some_and(|rest| rest.split(',').next().is_some_and(|ty| ty.ends_with('?')));
    let is_nothing = |d: &Diagnostic| d.message.contains(" returns nothing. To return a value,");
    // Lowering only knows that there is no value for a parameter of a test.
    let is_made_up = |d: &Diagnostic| d.message.starts_with("`hidl test` ");
    // Lowering only knows that the units differ, or that a number isn't one of frames, and not what is wanted there.
    let is_unit = |known: &Diagnostic, d: &Diagnostic| {
        let is_vague = known.message.starts_with("Incompatible units") || known.message.starts_with("Frames must be a whole number");
        is_vague && d.message.starts_with("Expected ")
    };
    // Both say the same, and one of them says what to do about it.
    let goes_on = |known: &Diagnostic, d: &Diagnostic| d.message.len() > known.message.len() && d.message.starts_with(&known.message);
    let says_more = |d: &Diagnostic| d.message.contains(" constructor parameter of ") || or_null(d) || is_nothing(d) || is_made_up(d);
    // Whoever gives something back in a hook or in a test doesn't have to do it on every way through it.
    let in_same_hook = |d: &Diagnostic, known: &Diagnostic| {
        let gives_nothing = d.message.contains(" can't return a value. Use `return;`") || d.message.starts_with("Tests have no return value.");
        let is_it = known.message.starts_with("Not all paths return a value") && gives_nothing;
        let has = |hook: &hidl_syntax::Node, of: &Diagnostic| hook.span.start <= of.site.span.start && of.site.span.end <= hook.span.end;
        let mut hooks = res.files[known.site.file].ast.nodes.iter().filter(|node| node.kind == N::Function);
        is_it && d.site.file == known.site.file && hooks.any(|hook| has(hook, d) && has(hook, known))
    };
    found.retain(|known| !unfit.iter().any(|d| overlap(d, known) && (counts(known) || says_more(d) || is_unit(known, d) || goes_on(known, d)) || in_same_hook(d, known)));
    unfit.retain(|d| {
        !found
            .iter()
            .any(|known| known.severity.is_error() && overlap(d, known))
    });
    found.extend(unfit);
    found
}

pub(crate) fn classify(res: &Resolution<'_>, err: mir::LowerError, buttons: &[&str]) -> CheckError {
    if let mir::LowerError::Element(site, message, suggestion, code) = err {
        let mut diagnostic = site.error(code, message);
        match suggestion {
            Some(new) if new.contains(' ') => diagnostic = diagnostic.instead(new),
            suggestion => diagnostic.suggestion = suggestion,
        }
        return CheckError::Diagnostics(vec![diagnostic]);
    }
    let mir::LowerError::Unsupported(site, reason) = err else {
        return CheckError::Lower(err);
    };
    CheckError::Diagnostics(vec![explained(res, site, reason, buttons)])
}
/// What a `reason` of the compiler means for the one who wrote the script.
pub fn explained(
    res: &Resolution<'_>,
    site: crate::Site,
    reason: &str,
    buttons: &[&str],
) -> Diagnostic {
    if reason == "missing result"
        && let Some(ended) = ended_by_a_sign(res, site)
    {
        return ended;
    }
    let text = site.span.text(res.files[site.file].source).unwrap_or("");
    if matches!(reason, "vec2 takes two numbers" | "vec3 takes three numbers" | "vec4 takes four numbers")
        && let Some(diagnostic) = part_of_vector(site, text)
    {
        return diagnostic;
    }
    let first = text.lines().next().unwrap_or("").trim_end();
    let line = match first.char_indices().nth(60) {
        Some((at, _)) => format!("{}…", &first[..at]),
        None => first.to_owned(),
    };
    let code = match reason {
        "integer out of range"
        | "float out of range"
        | "f32 out of range"
        | "fraction cannot initialize int"
        | "frames require integer" => "T009",
        "incompatible units" | "invalid unit product" => "T004",
        "invalid motion" | "motion requires constant text" => "T005",
        _ => "T010",
    };
    let message = match code {
        "T005" if reason == "motion requires constant text" => {
            format!("A motion is checked at compile time and must be a constant text such as \"236P\": {line}")
        }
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
                "Invalid '{bad}' in the motion. Use the directions 1 to 9, followed by buttons, each at most once. Buttons: {}.",
                crate::bases::listed(&buttons.iter().copied().collect())
            )
        }
        _ => match said(reason, text) {
            Some((what, true)) => format!("{what}: {line}"),
            Some((what, false)) => format!("{what}."),
            None => format!("Not supported here, {reason}: {line}"),
        },
    };
    site.error(code, message)
}
/// `vec3.up` and `vec3.lerp(a, b, 0.5)`. The type of a vector has nothing behind a `.`.
fn part_of_vector(site: crate::Site, text: &str) -> Option<Diagnostic> {
    let (of, rest) = text.split_once('.')?;
    if let Some(new) = crate::names::named_vector(text) {
        let name = rest.split('.').next().unwrap_or(rest);
        let mut site = site;
        site.span.end = site.span.start + of.len() + 1 + name.len();
        return Some(site.error("T010", format!("`{of}` has no member '{name}'")).instead(new.into()));
    }
    let name = rest.split('(').next().filter(|name| rest.len() > name.len())?.to_ascii_lowercase();
    crate::walk::BUILTINS.contains(&name.as_str()).then(|| site.error("P007", format!("Use `{name}(…)` without `{of}.`")))
}
/// The function that ends at `site` has a value in its last line, and a `;` behind it that takes the value away.
fn ended_by_a_sign(res: &Resolution<'_>, site: crate::Site) -> Option<Diagnostic> {
    let file = &res.files[site.file];
    let blocks = file.ast.nodes.iter().filter(|node| node.kind == N::Block && node.span.end == site.span.end);
    // The one of the function is around those that end with it.
    let body = blocks.min_by_key(|node| node.span.start)?;
    let last = &file.ast.nodes[*body.children.last()?];
    let &[value] = &last.children[..] else { return None };
    let shown = last.span.text(file.source)?.trim();
    if last.kind != N::Statement || !shown.ends_with(';') {
        return None;
    }
    let site = crate::Site { span: last.span, ..site };
    let without = shown.trim_end_matches(';').trim_end();
    Some(match file.ast.nodes[value].kind {
        N::Call => site.error("T010", "The function ends without a result. If this call returns it, remove the `;`."),
        _ => site
            .error("T010", "The function ends without a result because the `;` discards the value. Remove the `;`.")
            .instead(without.to_owned()),
    })
}
/// Whether `text` has a `(1, 2)` that isn't what a function takes.
fn has_pair(text: &str) -> bool {
    text.match_indices('(').any(|(at, _)| {
        let is_call = text[..at].ends_with(|before: char| before.is_alphanumeric() || before == '_' || before == '>');
        let inside = text[at + 1..].split([')', '(']).next().unwrap_or("");
        !is_call && inside.contains(',')
    })
}
/// A sentence for a reason, and whether the code it is about follows it.
fn said(reason: &str, text: &str) -> Option<(&'static str, bool)> {
    Some(match reason {
        "integer out of range" | "float out of range" | "f32 out of range" => {
            ("The number is out of range for its type", true)
        }
        "fraction cannot initialize int" => ("An int can't have a fraction", true),
        "frames require integer" => ("Frames must be a whole number", true),
        "unsupported arithmetic types" if text.contains('"') => (
            "Only text can be added to text. Use $\"{value}\" to convert a value",
            true,
        ),
        "incompatible units" => (
            "Incompatible units. Both must be of the same kind, for example `5px + 3px`",
            true,
        ),
        "invalid unit product" => (
            "A value with a unit can only be multiplied or divided by a plain number, or divided by a value with the same kind of unit",
            true,
        ),
        "arithmetic with a list" => (
            "Operators don't support lists. Use `core.list.concat(a, b)` to join two lists and `push(item)` to add an item",
            true,
        ),
        "unsupported arithmetic types" if has_pair(text) => {
            ("Numbers in parentheses are a tuple, and operators don't support tuples. Use `vec2(1, 2)` for a vector", true)
        }
        "unsupported arithmetic types" => ("Incompatible types", true),
        "incompatible types" => ("Type mismatch", true),
        "incompatible comparison" => ("These values can't be compared", true),
        "unsupported prefix operation" => ("This operator can't be applied to this value", true),
        "wrong argument count" => ("Wrong number of arguments", true),
        "wrong tuple length" | "tuple arity" => {
            ("The two sides have different numbers of values", true)
        }
        "immutable target" => ("Only a `var` can be changed", true),
        "missing result" => (
            "Not all paths return a value. End with a value without `;` or with `return` and a value",
            false,
        ),
        "return without a value" => ("The function has a return type, so `return` requires a value", false),
        "non-callable value" => ("This isn't a function", true),
        "nested pattern" => (
            "Nested patterns aren't supported. Destructure the outer value first, then the inner one",
            false,
        ),
        "capture before binding" | "capture before binding or recursive closure" => (
            "A nested function can't call itself or use names declared after it. Move it outside",
            false,
        ),
        "conditional requires compatible branch types" => {
            ("Both branches must have the same type", true)
        }
        "conditional requires values" => ("Both branches must have a value", true),
        "only dynamic guard casts supported" => (
            "`as` converts between numbers and casts values of unknown type. Use $\"{value}\" for text, and core.text.int to read a number from text",
            false,
        ),
        "call needs a result annotation before inference" => (
            "The return type isn't known here yet. Add a return type after the parentheses",
            true,
        ),
        "with requires a record" => ("`with` requires a struct", true),
        "suspending initializer" => (
            "`await` isn't allowed outside of a function",
            false,
        ),
        "only single-binding integer range iteration is supported" => (
            "A `for` over a range takes one name, for example `for i in 0..10`",
            false,
        ),
        "iteration arity" => ("A `for` takes one or two names, for example `for i, x in xs`", false),
        "coalescing needs dynamic or null" => (
            "`??` requires a value that can be `null`",
            true,
        ),
        "member and index access require dynamic receiver" => (
            "This value has no members. Use `$\"{value}\"` to convert it to text",
            true,
        ),
        "unsupported expression" if text.contains("..") || text.contains(" to ") => (
            "A range is only allowed after `in` of a `for`, or in brackets after a list or text",
            false,
        ),
        "unsupported expression" => ("Not allowed here", true),
        "unknown overlay key" => ("The struct has no such field", true),
        "duplicate overlay key" => ("Duplicate field", true),
        "unsupported overlay property" | "qualified field" => (
            "`with` takes fields of the struct, for example `with { place: 3 }`",
            true,
        ),
        "binding requires a value" => ("This expression has no value to bind", true),
        "unsupported destructuring pattern" => (
            "Destructuring requires parentheses, for example `let (a, b) = pair`",
            true,
        ),
        "nonlocal assignment target" => ("Can't assign to this. Only variables, members and items can be assigned", true),
        "Buffer<T>(len) requires a length" | "missing buffer length" => (
            "A `Buffer` requires a length, for example `Buffer<f32>(100)`",
            true,
        ),
        "unsupported Buffer element type" => (
            "A `Buffer` can only hold `u8`, `int`, `f32` or `float`. Use a `list` for other types",
            true,
        ),
        "ivec2 requires two lanes" => ("`ivec2` takes two integers", true),
        "vec2 takes two numbers" => ("`vec2` takes two numbers", true),
        "vec3 takes three numbers" => ("`vec3` takes three numbers", true),
        "vec4 takes four numbers" => ("`vec4` takes four numbers", true),
        "expected a numeric lane" => (
            "Vector components are positional and have no names",
            true,
        ),
        "cyclic or deeply nested struct default" => (
            "The default values of this struct are circular, or nested more than 8 levels deep",
            true,
        ),
        "struct nesting limit" => ("Structs are nested more than 16 levels deep", true),
        "struct expansion limit" => (
            "The structs of the project exceed the limit of 65536 fields in total",
            false,
        ),
        "uninitialized receiver field" => (
            "This field has no value yet. Struct fields are initialized from top to bottom",
            true,
        ),
        "plural requires a count and at least one form" | "missing plural count" => (
            "`plural` takes a number, the singular form and the plural form",
            true,
        ),
        "par map requires (list, func)" => (
            "`par map` takes a list and a function, for example `par map(xs, x => x * 2)`",
            true,
        ),
        "object property required" => ("Expected names with values, for example `{ hp: 3 }`", true),
        "unsupported statement or declaration" => ("Not allowed in a function", true),
        "destructuring or annotations" => ("Annotations aren't supported on local variables", true),
        "layer requires compatible records"
        | "layer requires at least two records"
        | "expected a record argument" => (
            "`layer` takes two or more structs of the same type",
            true,
        ),
        "wrong constructor argument count" | "missing required constructor argument" => {
            ("Wrong number of arguments for the constructor", true)
        }
        "wrong variant payload arity" | "wrong variant pattern arity" => {
            ("Wrong number of values for this case", true)
        }
        "missing variant payload" => ("This case requires its values in parentheses", true),
        "nothing gets here, the loop before it never ends" => ("Unreachable code: the loop before it never ends", true),
        "unknown variant in pattern" => ("Unknown case", true),
        "variant payload arguments must be positional" => (
            "The values of a case are positional and have no names",
            true,
        ),
        "list operation expects one positional argument" => {
            ("List operations take a positional argument, for example `names.push(\"Ann\")`", true)
        }
        "list callback expects one parameter" => {
            ("`map` and `filter` take a function with one parameter", true)
        }
        "freeze requires one argument" => ("`freeze` takes one value", true),
        _ => return None,
    })
}
