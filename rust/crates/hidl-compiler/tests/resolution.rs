use hidl_compiler::{Access, Module, Resolution, Slot, resolve};

fn single(source: &str) -> Resolution<'_> {
    resolve(&[Module {
        path: "test.hor",
        source,
    }])
}
fn clean(source: &str) -> Resolution<'_> {
    let out = single(source);
    // Something that isn't there yet still resolves.
    assert!(
        out.errors.iter().all(|e| e.code == "T020"),
        "{:#?}",
        out.errors
    );
    out
}
fn names(out: &Resolution<'_>, frame: usize) -> Vec<String> {
    out.frames[frame]
        .slots
        .iter()
        .map(|b| b.name.clone())
        .collect()
}

#[test]
fn lexical_slot_and_capture_golden() {
    let src = "let g = 5; func f(p) { var n = p; let outer = () => () => n + p + g + n; let inc = () => { n += 1; }; (outer, inc) }";
    let out = clean(src);
    assert_eq!(out.frames.len(), 5);
    assert_eq!(names(&out, 0), ["g", "f"]);
    assert_eq!(names(&out, 1), ["p", "n", "outer", "inc"]);
    let p = Slot { frame: 1, index: 0 };
    let n = Slot { frame: 1, index: 1 };
    assert!(out.binding(p).captured && out.binding(n).captured);
    let captures = |i: usize| {
        out.frames[i]
            .captures
            .iter()
            .map(|c| (c.origin, c.source))
            .collect::<Vec<_>>()
    };
    assert_eq!(captures(2), [(n, Access::Local(1)), (p, Access::Local(0))]);
    assert_eq!(
        captures(3),
        [(n, Access::Capture(0)), (p, Access::Capture(1))]
    );
    assert_eq!(captures(4), [(n, Access::Local(1))]);
    let actual: Vec<_> = out
        .references
        .iter()
        .map(|r| (r.site.span.start, r.frame, r.access))
        .collect();
    use Access::*;
    assert_eq!(
        actual,
        [
            (31, 1, Local(0)),
            (58, 3, Capture(0)),
            (62, 3, Capture(1)),
            (66, 3, Global(Slot { frame: 0, index: 0 })),
            (70, 3, Capture(0)),
            (91, 4, Capture(0)),
            (103, 1, Local(2)),
            (110, 1, Local(3))
        ]
    );
    for r in &out.references {
        let binding = out.binding(out.target(r).unwrap());
        assert_eq!(r.site.span.text(src), Some(binding.name.as_str()));
    }
}

#[test]
fn shadowing_destructuring_and_fresh_iteration_cells() {
    let src = "let x = 8; func f(a, b = a) { let (x, [z]) = b; { let x = z; x; } for (key, v in x) { let read = () => (key, v, x); } x }";
    let out = clean(src);
    assert_eq!(
        names(&out, 1),
        ["a", "b", "x", "z", "x", "key", "v", "read"]
    );
    let locals = &out.frames[1].slots;
    assert!(locals[2].captured && !locals[2].per_iteration && !locals[4].captured);
    assert!(locals[5..7].iter().all(|b| b.per_iteration && b.captured));
    assert_eq!(out.references.last().unwrap().access, Access::Local(2));
    assert_eq!(out.references[0].access, Access::Local(0));
    assert_eq!(out.references[3].access, Access::Local(4));
    let out = single("let x = 0; if (true) let x = 1; x; for (v in [1]) { v; } v;");
    assert_eq!(names(&out, 0), ["x", "x", "v"]);
    assert_eq!(out.errors.len(), 1);
    assert_eq!(out.errors[0].site.span.text(out.files[0].source), Some("v"));
}

#[test]
fn unresolved_and_duplicate_golden() {
    let unknown = include_str!("../../../../docs/spec/v1/examples/unknown.hor");
    let out = single(unknown);
    assert_eq!(out.errors.len(), 1);
    let e = &out.errors[0];
    assert_eq!(
        (e.code, e.site.span.text(unknown), e.suggestion.as_deref()),
        ("R001", Some("movez"), Some("moves"))
    );
    let src = "\u{feff}let cat = \"雪\";\r\nlet bat = 2; let cat = 3; sat; do_not_guess;";
    let out = single(src);
    let actual: Vec<_> = out
        .errors
        .iter()
        .map(|e| {
            (
                e.code,
                e.site.span.start,
                e.site.span.end,
                e.suggestion.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("R003", 38, 41, None),
            ("R001", 47, 50, None),
            ("R001", 52, 64, None)
        ]
    );
    assert_eq!(out.errors[0].related[0].span.start, 7);
    assert!(out.errors[1].message.starts_with("Unknown name"));
    let out = single("func f() { let x = x; let z = later; let later = 1; let z = 3; }");
    assert_eq!(
        out.errors.iter().map(|e| e.code).collect::<Vec<_>>(),
        ["R004", "R004", "R003"]
    );
}

#[test]
fn nested_patterns_and_names() {
    clean(include_str!("../../../../docs/spec/v1/examples/match.hor"));
    clean(include_str!("../../../../docs/spec/v1/examples/paths.hor"));
    clean(include_str!("../../../../docs/spec/v1/examples/types.hor"));
    let out = single("func f(x = y, y = 1) { y }");
    let codes: Vec<_> = out.errors.iter().map(|e| e.code).collect();
    assert_eq!(codes, ["R001"]);
    let out = clean("let x = 1; let f = x => x; let z = new { x: x, on done => f(x) };");
    assert_eq!(out.references.len(), 4);
}

#[test]
fn contextual_names_need_receiver_or_expected_type() {
    let out = single("let invalid = this; let another = it;");
    assert_eq!(
        out.errors.iter().map(|e| e.code).collect::<Vec<_>>(),
        ["R001", "R001"]
    );
    let out = clean("func map(f) => f(1); let values = map(it + 1); func run(it) => map(it);");
    assert_eq!(out.deferred.len(), 1);
    assert_eq!(out.deferred[0].span.text(out.files[0].source), Some("it"));
    assert_eq!(out.references.last().unwrap().access, Access::Local(0));
}

#[test]
fn malformed_files_and_long_chains_terminate() {
    for src in [
        "let x = ; let ok = 1; ok;",
        "func f() { let a = ",
        "for ( in ) {}",
        "import { } from",
        "let f = $\"{",
        "let (,) = x;",
        "class X { func f( }",
        "let a = match x { => };",
    ] {
        let result = single(src);
        assert!(!result.errors.is_empty(), "{src}");
        for e in result.errors {
            assert!(e.site.span.text(src).is_some());
        }
    }
    let out = clean(&format!("let x = 1; let y = x{};", ".z".repeat(200))).deferred;
    assert_eq!(out.len(), 200);
    // Whatever walks through the tree needs room on the stack for every part, so a longer one is told to be split.
    let n = if cfg!(miri) { 300 } else { 20000 };
    for link in [".z", " + x", "[0]", ".z()", " as int"] {
        let source = format!("let x = 1; let y = x{};", link.repeat(n));
        let errors = single(&source).errors;
        let chains = errors.iter().filter(|e| e.code == "P003" && e.message.starts_with("The expression exceeds the limit of 100 chained parts."));
        assert_eq!(chains.count(), 1, "{link}");
    }
}

#[test]
fn a_loop_of_another_language_is_told_once() {
    let modules = [Module { path: "a.hor", source: "func f() { for (int i = 0; i < 3; i++) { println(i); } }" }];
    let codes: Vec<_> = resolve(&modules).errors.iter().map(|e| e.code).collect();
    assert_eq!(codes, ["P007"]);
}

#[test]
fn a_name_of_another_language_is_shown_what_it_is_here() {
    for (source, says) in [
        ("func f() { start_coroutine(f); }", "`await 2s;` waits"),
        ("let seen: set<int> = null;", "`seen[name] = true`"),
        ("let n = parseInt(\"3\");", "`core.text.int(word)`"),
        ("let n = sorted([3, 1]);", "`core.list.sort(numbers)`"),
        ("let n = exp(3.0);", "math.exp"),
        ("func f() { GetComponent(1); }", "` declares a component of the entity, available as `me.body`"),
    ] {
        let res = resolve(&[Module { path: "t.hor", source }]);
        let said = res.errors.iter().map(|d| d.told().to_string()).collect::<Vec<_>>();
        assert!(said.len() == 1 && said[0].contains(says), "{source}: {said:?}");
    }
}

#[test]
fn a_file_with_data_is_no_script() {
    let said = |source| single(source).errors.into_iter().map(|error| error.message).collect::<Vec<_>>();
    let keys = "// The keys.\nkeys {\n    new_tab: \"Ctrl+T\",\n    \"Go to File…\": \"Ctrl+P\",\n    base: ranged,\n}\n";
    assert_eq!(said(keys), [""; 0], "a name belongs to whoever reads it");
    let worked_out = said("keys {\n    size: 1 + 2,\n}\n");
    assert_eq!(worked_out, ["Expressions and calls aren't supported in data"]);
    let twice = said("keys {\n    a: 1,\n    a: 2,\n}\n");
    assert_eq!(twice, ["Duplicate entry 'a'"]);
}
