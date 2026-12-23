//! Runs the cases of the specification. Each one ends where it says, with what it says.
mod effects;
mod fixtures;
mod namespace;
mod project;
pub mod vm;

pub use fixtures::spec;
use fixtures::{Case, Inputs, anchor};
use hidl_compiler::{
    Diagnostic, Module, Profile, Severity, Site, TypingMode, compile_report_resolved, mir, resolve,
};
use hidl_syntax::{NodeKind as N, ParseOptions, Span, TokenKind, lex, parse};

pub struct Report {
    pub rows: Vec<Row>,
    /// The cases that ran.
    pub plans: Vec<vm::Plan>,
    pub executions: Vec<vm::Run>,
}

pub struct Row {
    pub chapter: String,
    pub section: String,
    pub id: String,
    pub goal: String,
}

fn syntax(c: &Case<'_>) {
    let src = c.source;
    let mut previous = None;
    for retain_trivia in [false, true] {
        let opts = ParseOptions { retain_trivia };
        let scan = lex(src, opts);
        let parsed = parse(src, opts);
        let last = parsed.ast.tokens.last().unwrap();
        assert_eq!(last.kind, TokenKind::Eof);
        assert_eq!(
            last.span,
            Span {
                start: src.len(),
                end: src.len()
            }
        );
        assert_eq!(scan.tokens, parsed.ast.tokens, "{}", c.id);
        if c.phase == "lex" {
            assert_eq!(scan.errors.len(), 1, "{}", c.id);
            assert_eq!(scan.errors, parsed.errors, "{}", c.id);
        } else {
            assert!(scan.errors.is_empty(), "{} {:?}", c.id, scan.errors);
        }
        if matches!(c.phase, "lex" | "parse") {
            assert_eq!(parsed.errors.len(), 1, "{}", c.id);
            let e = &parsed.errors[0];
            assert_eq!(
                (e.code, Some(e.span), e.insert),
                (c.code, c.span, c.fact("insert")),
                "{}",
                c.id
            );
            if let Some(keep) = c.fact("keep") {
                assert!(
                    parsed.ast.nodes[parsed.ast.root]
                        .children
                        .iter()
                        .any(|&id| {
                            let n = &parsed.ast.nodes[id];
                            matches!(n.kind, N::Let | N::Var | N::Function)
                                && n.name.and_then(|s| s.text(src)) == Some(keep)
                        }),
                    "{}: lost {keep}",
                    c.id
                );
            }
        } else {
            assert!(parsed.errors.is_empty(), "{} {:?}", c.id, parsed.errors);
        }
        let tree = (parsed.ast.nodes.clone(), parsed.errors);
        if let Some(prev) = previous {
            assert_eq!(prev, tree, "{}", c.id);
        }
        previous = Some(tree);
    }
}

/// The diagnostic of a case, in `file`.
fn expect(c: &Case<'_>, file: usize, found: &[Diagnostic]) {
    let [e] = found else {
        panic!("{}: {found:?}", c.id)
    };
    let severity = if c.phase == "warn" {
        Severity::Warning
    } else {
        Severity::Error
    };
    let site = Site {
        file,
        span: c.span.unwrap(),
    };
    assert_eq!(
        (e.code, e.site, e.severity),
        (c.code, site, severity),
        "{} {}",
        c.id,
        e.message
    );
    assert_eq!(e.suggestion.as_deref(), c.fact("suggest"), "{}", c.id);
    let says = c.fact("says").unwrap_or("");
    assert!(e.message.contains(says), "{}: {}", c.id, e.message);
}

fn check(c: &Case<'_>, inputs: &Inputs, plans: &mut Vec<vm::Plan>) {
    syntax(c);
    match (c.phase, c.context) {
        ("lex" | "parse", _) => return,
        (_, "effects") => return effects::check(c),
        (_, "package") => return namespace::check(c, inputs),
        (_, "project") => return project::check(c, inputs, plans),
        _ => {}
    }
    let path = format!("{}.hor", c.id);
    let mut files = vec![Module {
        path: &path,
        source: c.source,
    }];
    for library in ["arithmetic.hor", "library.hor"] {
        if c.source.contains(&format!("from \"{library}\"")) {
            files.push(Module {
                path: library,
                source: &inputs[library],
            });
        }
    }
    use hidl_compiler::stage::{Budget, Cache, Context, required};
    let mut cache = Cache::default();
    let mut evaluator = hidl_std::evaluator();
    let context = Context::default();
    if c.phase == "comptime" {
        let steps = c.fact("steps").unwrap().parse().unwrap();
        let budget = Budget {
            steps,
            ..Budget::default()
        };
        let e = cache
            .expand(&mut evaluator, files[0], &context, budget)
            .unwrap_err();
        assert_eq!((e.code, Some(e.span), e.steps), (c.code, c.span, steps));
        assert!(e.trace.iter().any(|f| Some(f.as_str()) == c.fact("trace")));
        return;
    }
    let mut expand = |file: &Module<'_>| {
        let budget = Budget::default();
        required(file.source).then(|| {
            cache
                .expand(&mut evaluator, *file, &context, budget)
                .unwrap()
        })
    };
    let staged: Vec<_> = files.iter().map(&mut expand).collect();
    for (file, expanded) in files.iter_mut().zip(&staged) {
        if let Some(out) = expanded {
            file.source = &out.source;
        }
    }
    let res = resolve(&files);
    let file = res.files.iter().position(|f| f.path == path).unwrap();
    let mode = match c.context {
        "strict" => TypingMode::Strict,
        "checked" => TypingMode::Checked,
        _ => TypingMode::Loose,
    };
    let output = compile_report_resolved(&res, Profile::Debug, mode);
    // Hints about speed are not what a case is about.
    let is_said = |d: &Diagnostic| {
        d.code.starts_with(['L', 'P', 'R', 'T']) && d.severity.is_error() || d.code == "T014"
    };
    let found: Vec<_> = output.diagnostics.into_iter().filter(is_said).collect();
    if matches!(c.phase, "resolve" | "check" | "warn") {
        expect(c, file, &found);
        if let Some(name) = c.fact("related") {
            let place = |f: &hidl_compiler::File<'_>| f.source.contains(name) || name.contains('@');
            let declared = res
                .files
                .iter()
                .position(|f| f.path == "library.hor" && place(f))
                .unwrap_or(file);
            let span = anchor(res.files[declared].source, name);
            assert_eq!(
                found[0].related,
                [Site {
                    file: declared,
                    span
                }],
                "{}",
                c.id
            );
        }
        return;
    }
    assert!(found.is_empty(), "{}: {found:?}", c.id);
    let module = mir::lower(&res).unwrap_or_else(|e| panic!("{}: {e:?}", c.id));
    mir::verify(&module).unwrap();
    let text = mir::print(&module).unwrap();
    assert_eq!(mir::parse(&text).unwrap(), module, "{}", c.id);
    plans.push(vm::plan(c, module, &res, file));
}

/// Runs everything, and panics at the first case that ends otherwise than it says.
pub fn suite() -> Report {
    run(&fixtures::inputs())
}

fn run(inputs: &Inputs) -> Report {
    let mut report = Report {
        plans: vec![],
        executions: vec![],
        rows: vec![],
    };
    for c in fixtures::cases(inputs) {
        let before = report.plans.len();
        check(&c, inputs, &mut report.plans);
        for plan in &report.plans[before..] {
            report
                .executions
                .extend(vm::PROFILES.map(|profile| plan.execute(profile)));
        }
        let goal = match c.span {
            Some(at) => format!("{} {} {}..{}", c.phase, c.code, at.start, at.end),
            None => c.phase.into(),
        };
        report.rows.push(Row {
            chapter: c.chapter.into(),
            section: c.section.into(),
            id: c.id.into(),
            goal,
        });
    }
    report
}

#[test]
fn line_ends_do_not_matter() {
    let mut files = fixtures::inputs();
    for eol in ["\n", "\r\n"] {
        for (name, text) in &mut files {
            if name.ends_with(".hor") {
                *text = text.replace("\r\n", "\n").replace('\n', eol);
            }
        }
        run(&files);
    }
}
