//! WP-1.6 standalone conformance. A completed stage is distinct from a completed case.
mod effects;
mod fixtures;
mod namespace;
mod project;
pub mod vm;

use fixtures::{Case, Inputs, anchor};
use hidl_compiler::{Module, Site, mir, resolve};
use hidl_syntax::{NodeKind as N, ParseOptions, Span, TokenKind, lex, parse};

pub struct Report {
    pub rows: Vec<Row>,
    /// Only cases with a checked, executable MIR contract and no missing static stage.
    pub plans: Vec<vm::Plan>,
    pub executions: Vec<vm::Run>,
}

pub struct Row {
    pub id: String,
    pub section: String,
    pub context: String,
    pub goal: String,
    pub reached: &'static str,
    pub pending: Option<String>,
    pub needs: String,
    /// First outstanding owner, or the package that discharged this row.
    pub owner: &'static str,
}

fn owner(id: &str, reached: &str) -> &'static str {
    match reached {
        "vm" => "2.5",
        "lex" => "1.2",
        _ => match id {
            "properties" | "comma" | "semicolon" | "unclosed" | "bad_splice" | "same_name"
            | "empty_name" | "one_line" => "1.2",
            "unknown" | "outside_3d" | "duplicate" | "uninitialized" | "private_import" => "1.4",
            "moves" | "settings" | "misspelled" | "table_width" | "theme" => "1.5",
            "imports" | "visibility" => "1.8",
            "denied" | "await" => "2.4",
            "pipeline" => "2.6",
            "budget" | "arithmetic" | "legacy_path" => "2.8",
            "project" | "staged" => "2.9",
            "layout" => "4.1",
            "integer_range" | "fraction_int" | "unit_mix" | "units" | "bad_motion" => "6.1",
            "panel" | "match" | "behavior" | "types" | "missing_case" => "6.5",
            "nullable" | "unchecked" | "untyped" | "null_read" => "6.6",
            "macros" => "6.7",
            "locales" => "F5",
            "references" | "bad_ref" => "F10",
            "versioned" => "F19",
            _ => panic!("missing conformance owner for {id}"),
        },
    }
}

impl Report {
    pub fn pending(&self) -> usize {
        self.rows.iter().filter(|r| r.pending.is_some()).count()
    }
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

fn check(
    c: &Case<'_>,
    inputs: &Inputs,
    deferred: Option<&str>,
    plans: &mut Vec<vm::Plan>,
) -> (&'static str, Option<String>) {
    syntax(c);
    if matches!(c.id, "denied" | "await") {
        return effects::check(c);
    }
    if matches!(c.id, "imports" | "visibility") {
        return namespace::check(c, inputs);
    }
    if matches!(c.id, "project" | "staged") {
        return project::check(c, inputs, plans);
    }
    match c.phase {
        "lex" => return ("lex", None),
        "parse" => return ("parse", None),
        _ => {}
    }
    let path = format!("{}.hor", c.id);
    let mut files = vec![Module {
        path: &path,
        source: c.source,
    }];
    match c.id {
        "legacy_path" => files.push(Module {
            path: "arithmetic.hor",
            source: &inputs["examples/arithmetic.hor"],
        }),
        "private_import" | "file_call" => files.push(Module {
            path: "library.hor",
            source: &inputs["support/library.hor"],
        }),
        _ => {}
    }
    use hidl_compiler::stage::{Budget, Cache, Context, required};
    let mut cache = Cache::default();
    let mut evaluator = hidl_std::evaluator();
    let context = Context::default();
    if c.id == "budget" {
        let steps = c.fact("steps").unwrap().parse().unwrap();
        let e = cache
            .expand(
                &mut evaluator,
                files[0],
                &context,
                Budget {
                    steps,
                    ..Budget::default()
                },
            )
            .unwrap_err();
        assert_eq!((e.code, Some(e.span), e.steps), (c.code, c.span, steps));
        assert!(e.trace.iter().any(|f| Some(f.as_str()) == c.fact("trace")));
        return ("comptime", None);
    }
    let staged = files
        .iter()
        .map(|f| {
            (matches!(c.id, "legacy_path" | "arithmetic") && required(f.source)).then(|| {
                cache
                    .expand(&mut evaluator, *f, &context, Budget::default())
                    .unwrap()
            })
        })
        .collect::<Vec<_>>();
    for (file, expanded) in files.iter_mut().zip(&staged) {
        if let Some(out) = expanded {
            file.source = &out.source;
        }
    }
    let res = resolve(&files);
    let file = res.files.iter().position(|f| f.path == path).unwrap();
    if checked_type(c.id) {
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        let Err(hidl_compiler::types::CheckError::Diagnostics(errors)) =
            hidl_compiler::types::check(&res)
        else {
            panic!("{} did not produce a type diagnostic", c.id)
        };
        assert_eq!(errors.len(), 1);
        let e = &errors[0];
        assert_eq!(
            (e.code, e.site),
            (
                c.code,
                Site {
                    file,
                    span: c.span.unwrap()
                }
            ),
            "{}",
            c.id
        );
        if let Some(segment) = c.fact("invalid") {
            assert!(e.message.contains(&format!("segment '{segment}'")), "{e:?}");
        }
        return ("check", None);
    }
    if c.phase == "resolve" && c.needs == "-" {
        assert_eq!(res.errors.len(), 1, "{} {:?}", c.id, res.errors);
        let e = &res.errors[0];
        assert_eq!(
            (e.code, e.site, e.suggestion.as_deref()),
            (
                c.code,
                Site {
                    file,
                    span: c.span.unwrap()
                },
                c.fact("suggest")
            ),
            "{}",
            c.id
        );
        let related = c.fact("related").map(|name| {
            let index = if c.id == "private_import" {
                res.files
                    .iter()
                    .position(|f| f.path == "library.hor")
                    .unwrap()
            } else {
                file
            };
            Site {
                file: index,
                span: anchor(res.files[index].source, name),
            }
        });
        assert_eq!(e.related, related.as_slice(), "{}", c.id);
        return ("resolve", None);
    }
    if let Some(e) = res.errors.first() {
        let names = res
            .errors
            .iter()
            .map(|e| e.site.span.text(res.files[e.site.file].source).unwrap())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            deferred,
            Some(names.as_str()),
            "{}: unexpected unresolved names",
            c.id
        );
        assert!(
            res.errors.iter().all(|e| e.code == "R001"),
            "{} {:?}",
            c.id,
            res.errors
        );
        return (
            "parse",
            Some(format!(
                "unavailable context: {} ({} unresolved)",
                e.message,
                res.errors.len()
            )),
        );
    }
    if matches!(c.id, "misspelled" | "table_width") {
        assert_eq!(deferred, Some("unsupported statement or declaration"));
        let Err(hidl_compiler::bytecode::CompileError::Shape(errors)) =
            hidl_compiler::compile_resolved(&res, hidl_compiler::Profile::Debug)
        else {
            panic!("{} must fail in the shape checker", c.id)
        };
        assert_eq!(errors.len(), 1, "{} {:?}", c.id, errors);
        let e = &errors[0];
        assert_eq!(
            (e.code, e.site, e.suggestion.as_deref()),
            (
                c.code,
                Site {
                    file,
                    span: c.span.unwrap()
                },
                c.fact("suggest")
            ),
            "{}",
            c.id
        );
        if let Some(columns) = c.fact("columns") {
            assert!(
                e.message
                    .starts_with(&format!("Expected {columns} columns,"))
            );
        }
        return ("check", None);
    }
    let module = match mir::lower(&res) {
        Ok(module) => module,
        Err(mir::LowerError::Unsupported(site, reason)) => {
            assert_eq!(
                deferred,
                Some(reason),
                "{}: unexpected lowering limit",
                c.id
            );
            if c.phase == "resolve" {
                assert!(!res.deferred.is_empty(), "{}: package lookup lost", c.id);
                return (
                    "resolve",
                    Some("package lookup deferred, R002 still required".into()),
                );
            }
            return (
                "resolve",
                Some(format!(
                    "MIR: {reason} at {}:{}..{}",
                    res.files[site.file].path, site.span.start, site.span.end
                )),
            );
        }
        Err(other) => panic!("{}: {other:?}", c.id),
    };
    mir::verify(&module).unwrap();
    let text = mir::print(&module).unwrap();
    assert_eq!(mir::parse(&text).unwrap(), module, "{}", c.id);
    // Fixtures whose observations need adapters this harness does not have
    // yet: the program lowers and verifies, but its values cannot be read.
    let observation_gap = match c.id {
        "match" => Some("union-valued call arguments need a VM observation adapter"),
        "behavior" => Some("class reflection facts (visibility, owner) need an adapter"),
        "missing_case" => Some("T006 non-exhaustive switch diagnostic pending"),
        _ => None,
    };
    if let Some(reason) = observation_gap {
        assert_eq!(deferred.is_some(), true, "{}: gap vanished", c.id);
        return ("resolve", Some(format!("MIR verified; {reason}")));
    }
    if c.id == "null_read" {
        // The checker still lacks T002 for member access on a nullable value.
        assert_eq!(deferred, Some("complex type annotation"));
        return (
            "resolve",
            Some("MIR verified; T002 nullable-member diagnostic pending".into()),
        );
    }
    if c.id == "versioned" {
        // `migrate` blocks lower as declarations only, so the module verifies
        // but no `migrated` global exists to observe yet.
        assert_eq!(deferred, Some("unsupported statement or declaration"));
        return (
            "resolve",
            Some("MIR verified; migrate execution not lowered".into()),
        );
    }
    if matches!(c.phase, "pass" | "trap") {
        plans.push(vm::plan(c, module, &res, file));
        ("vm", None)
    } else {
        ("mir", Some(format!("{} diagnostic required", c.phase)))
    }
}

/// Panics on invalid fixtures, a compiler regression, or inconsistent observations.
/// Missing features are returned as explicit pending rows.
pub fn suite() -> Report {
    let inputs = fixtures::inputs();
    run(&inputs)
}
fn checked_type(id: &str) -> bool {
    matches!(
        id,
        "integer_range" | "fraction_int" | "unit_mix" | "bad_motion"
    )
}

fn run(inputs: &Inputs) -> Report {
    let mut deferred = std::collections::BTreeMap::new();
    for row in inputs["support/deferred.tsv"].lines().skip(1) {
        let (name, reason) = row.split_once('\t').unwrap();
        assert!(deferred.insert(name, reason).is_none());
    }
    let mut report = Report {
        plans: vec![],
        executions: vec![],
        rows: vec![],
    };
    for c in fixtures::cases(inputs) {
        let mut gap = deferred.remove(c.id);
        if c.id == "theme" {
            assert_eq!(gap, Some("color,color,oklch,gradient,vec"));
            // The prelude now resolves the colour constructors; lowering stops
            // at the first named/positioned constructor argument instead.
            gap = Some("named or positioned argument");
        }
        if c.id == "macros" {
            assert_eq!(gap, Some("Syntax,Syntax,Syntax,Syntax,path,Syntax,ident"));
            // Prelude resolves the macro vocabulary; lowering is the next limit.
            gap = Some("unsupported statement or declaration");
        }
        if c.id == "references" {
            assert_eq!(
                gap,
                Some("assets,Hex,Themes,tasks,at,git,moves,moves,preview,goldens")
            );
            gap = Some("assets,Hex,Themes,tasks,git,moves,moves,preview,goldens");
        }
        if c.id == "bad_ref" {
            assert_eq!(gap, Some("at,moves"));
            gap = Some("moves");
        }
        if c.id == "layout" {
            assert_eq!(
                gap,
                Some(
                    "label,textbox,horizontal,stack,label,textbox,state,button,actions,rows,label,debug,label,hovered,window"
                ),
            );
            gap = Some("state,actions,debug,hovered");
        }
        if c.id == "locales" {
            assert_eq!(gap, Some("plural,n"));
            gap = Some("qualified field");
        }
        if c.id == "moves" {
            assert_eq!(gap, Some("frames,frames,never,motion,held"));
            // Enum cases and frame units now resolve, lower and execute.
            gap = None;
        }
        // The pinned WP-1.6 snapshot predates scalar collection lowering.
        if c.id == "nullable" {
            assert_eq!(gap, Some("complex type annotation"));
            gap = None;
        }
        if c.id == "types" {
            assert_eq!(gap, Some("annotations or generics"));
            gap = None;
        }
        if c.id == "pipeline" {
            assert_eq!(gap, Some("complex type annotation"));
            gap = None;
        }
        if matches!(c.id, "arithmetic" | "legacy_path" | "budget") {
            assert_eq!(
                gap,
                Some(if c.id == "budget" {
                    "staged function"
                } else {
                    "unsupported statement or declaration"
                })
            );
            gap = None;
        }
        if matches!(c.id, "project" | "staged") {
            assert_eq!(
                gap,
                Some(if c.id == "project" {
                    "Build,target,ios,Arena,config,nameof,trace_level"
                } else {
                    "checked"
                })
            );
            gap = None;
        }
        if c.id == "settings" {
            assert_eq!(gap, Some("layer"));
            gap = None;
        }
        if c.id == "imports" {
            assert_eq!(gap, Some("Move,Loop,moves"));
        }
        if c.id == "visibility" {
            assert_eq!(gap, Some("unsupported statement or declaration"));
            gap = None;
        }
        if c.id == "denied" {
            assert_eq!(gap, Some("clock"));
            gap = None;
        }
        if c.id == "await" {
            assert_eq!(gap, Some("wait,fetch_text"));
        }
        let (reached, pending) = check(&c, inputs, gap, &mut report.plans);
        let static_done = checked_type(c.id)
            || matches!(
                c.id,
                "misspelled" | "table_width" | "budget" | "project" | "visibility" | "denied"
            );
        let promoted = matches!(
            c.id,
            "bounds"
                | "pipeline"
                | "arithmetic"
                | "legacy_path"
                | "staged"
                | "settings"
                | "cast"
                | "records"
                | "numbers"
                | "moves"
                | "nullable"
                | "types"
                | "paths"
                | "map_order"
                | "object_order"
                | "units"
        );
        let owned = promoted || (c.floor == "mir" && matches!(c.phase, "pass" | "trap"));
        if owned {
            assert_eq!(reached, "vm", "{}", c.id);
            let plan = report.plans.last().unwrap();
            for profile in vm::PROFILES {
                report.executions.push(plan.execute(profile));
            }
        }
        assert_eq!(
            gap.is_some() && !promoted && !static_done,
            pending.is_some() && reached != "mir",
            "{}: stale gap",
            c.id
        );
        assert_eq!(
            reached,
            if owned {
                "vm"
            } else if matches!(c.id, "locales" | "theme" | "macros" | "behavior") {
                "resolve"
            } else if c.id == "imports" {
                "package"
            } else if c.id == "await" {
                "suspend"
            } else if matches!(c.id, "budget" | "denied") {
                "comptime"
            } else if c.id == "project" {
                "build"
            } else if matches!(c.id, "misspelled" | "table_width") || checked_type(c.id) {
                "check"
            } else {
                c.floor
            },
            "{}: {pending:?}. Review stage change and update baseline.",
            c.id
        );
        assert_eq!(
            pending.is_none(),
            owned || static_done || c.needs == "-",
            "{}",
            c.id
        );
        let goal = if let Some(s) = c.span {
            format!("{} {} {}..{}", c.phase, c.code, s.start, s.end)
        } else {
            c.phase.into()
        };
        report.rows.push(Row {
            owner: owner(c.id, reached),
            id: c.id.into(),
            section: c.section.into(),
            context: c.context.into(),
            goal,
            reached,
            pending,
            needs: if owned || static_done { "-" } else { c.needs }.into(),
        });
    }
    assert!(deferred.is_empty(), "orphaned gaps {deferred:?}");
    report
}

#[test]
fn all_stage_checks_survive_checkout_line_endings() {
    let mut files = fixtures::inputs();
    for eol in ["\n", "\r\n"] {
        for text in files.values_mut() {
            *text = text.replace("\r\n", "\n").replace('\n', eol);
        }
        fixtures::verify_hashes(&files);
        let report = run(&files);
        assert_eq!(
            (report.rows.len(), report.pending(), report.plans.len()),
            (85, 16, 43)
        );
    }
}
