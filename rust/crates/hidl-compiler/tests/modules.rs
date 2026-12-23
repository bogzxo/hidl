use hidl_compiler::{Access, Module, Slot, resolve};

fn module<'a>(path: &'a str, source: &'a str) -> Module<'a> {
    Module { path, source }
}

#[test]
fn canonical_import_and_order_golden() {
    let app = module(
        "app/./main.hor",
        r#"import { high } from "../lib/\u{61}rithmetic.hor"; let limit = high;"#,
    );
    let lib = module(
        "lib\\arithmetic.hor",
        "let high = 9; private let secret = 1;",
    );
    let standalone = module("other.hor", "let other = 1;");
    let a = resolve(&[app, lib, standalone]);
    assert_eq!(a, resolve(&[standalone, lib, app]));
    assert!(a.errors.is_empty(), "{:?}", a.errors);
    assert_eq!(a.groups, [vec![1], vec![0], vec![2]]);
    let edge = &a.imports[0];
    assert_eq!((edge.site.file, edge.target), (0, 1));
    assert_eq!(
        edge.site.span.text(app.source),
        Some(r#""../lib/\u{61}rithmetic.hor""#)
    );
    let (span, slot) = edge.selections[0];
    assert_eq!(span.text(app.source), Some("high"));
    assert_eq!(slot, Slot { frame: 1, index: 0 });
    assert_eq!(a.references[0].access, Access::Global(slot));
    assert_eq!(a.binding(slot).name, "high");
    assert!(!a.frames[1].slots[1].exported);
    let fixture = module(
        "lib/client.hor",
        include_str!("../../../../docs/spec/v1/examples/legacy_path.hor"),
    );
    assert!(resolve(&[lib, fixture]).errors.is_empty());
}

#[test]
fn cycle_signatures_and_early_reads() {
    let a = module("a", r#"import { b } from "b"; func a(x) => b(x);"#);
    let b = module("b", r#"import { a } from "a"; func b(y) => a(y);"#);
    let c = module("c", r#"import { b } from "b"; let value = b(1);"#);
    let r = resolve(&[c, b, a]);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.groups, [vec![0, 1], vec![2]]);
    assert_eq!(r, resolve(&[a, c, b]));
    let a = module("a", r#"import { b } from "b"; let a = b;"#);
    let b = module("b", r#"import { a } from "a"; let b = a;"#);
    let r = resolve(&[b, a]);
    assert_eq!(r.errors.len(), 1);
    let e = &r.errors[0];
    assert_eq!(
        (e.code, e.site.file, e.site.span.start, e.site.span.end),
        ("R004", 0, 31, 32)
    );
    assert_eq!(e.related[0], r.imports[0].site);
    assert_eq!(e.related[1], r.frames[1].slots[0].site);
}

#[test]
fn private_ambiguous_missing_and_no_reexport() {
    let lib = module("lib", "@reflect private let secret = 3; let count = 4;");
    let other = module("other", "let count = 5;");
    let user = module(
        "app",
        r#"import { count, secret, cont } from "lib"; import { count } from "other";"#,
    );
    let client = module("client", r#"import { count } from "app";"#);
    let out = resolve(&[other, client, user, lib]);
    let summary: Vec<_> = out
        .errors
        .iter()
        .map(|e| {
            (
                e.code,
                e.site.file,
                e.site.span.text(out.files[e.site.file].source),
                e.suggestion.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("R002", 0, Some("secret"), None),
            ("R001", 0, Some("cont"), Some("count")),
            ("R001", 0, Some("count"), None),
            ("R001", 1, Some("count"), None)
        ]
    );
    assert_eq!(
        out.errors[0].related[0].span.text(lib.source),
        Some("secret")
    );
    assert_eq!(
        out.errors[2].related[0].span.text(user.source),
        Some("count")
    );
    let shadow = module(
        "app",
        r#"import { count } from "lib"; let count = 2; let value = count;"#,
    );
    let r = resolve(&[lib, shadow]);
    assert!(r.errors.is_empty());
    assert_eq!(
        r.references[0].access,
        Access::Global(Slot { frame: 0, index: 0 })
    );
}

#[test]
fn only_supplied_modules_are_addressable() {
    for path in [
        "/absolute",
        "C:/bad.hor",
        "../escape",
        r"\u{2e}./escape",
        "missing.hor",
    ] {
        let text = format!("import {{ x }} from \"{path}\";");
        let r = resolve(&[module("app", &text)]);
        assert!(r.imports.is_empty());
        assert_eq!(r.errors[0].code, "R001");
        assert_eq!(
            r.errors[0].site.span.text(&text),
            Some(&text[18..text.len() - 1])
        );
    }
    let dup = resolve(&[module("app", ""), module("dir/../app", "")]);
    assert_eq!(dup.errors[0].code, "R003");
    assert_eq!(dup.errors[0].related[0].file, 0);
    let project = resolve(&[module(
        "project.hor",
        "project { entry: broken } func build(b) { b.do_something(); }",
    )]);
    assert!(project.errors.is_empty());
    assert_eq!(project.deferred.len(), 2);
}

#[test]
fn no_candidate_is_bound_for_failed_imports() {
    let a = module("a", "let name = 1; private let secret = 2;");
    let b = module("b", "let name = 2;");
    let app = module(
        "app",
        r#"import { name, secret } from "a"; import { name } from "b"; let bad = name + secret; func f(name) => name;"#,
    );
    let r = resolve(&[app, b, a]);
    assert_eq!(
        r.errors.iter().map(|e| e.code).collect::<Vec<_>>(),
        ["R002", "R001"]
    );
    assert_eq!(r.references.len(), 1);
    assert_eq!(r.references[0].access, Access::Local(0));
}

#[test]
fn long_dependency_chain() {
    let n = if cfg!(miri) { 6 } else { 4000 };
    let files: Vec<_> = (0..n)
        .map(|i| {
            let src = if i + 1 == n {
                "let item = 0;".to_owned()
            } else {
                format!("import {{ item }} from \"{:04}\"; let item = 1;", i + 1)
            };
            (format!("{i:04}"), src)
        })
        .collect();
    let modules: Vec<_> = files.iter().map(|(p, s)| module(p, s)).collect();
    let r = resolve(&modules);
    assert!(r.errors.is_empty());
    assert_eq!(
        r.groups.into_iter().flatten().collect::<Vec<_>>(),
        (0..n).rev().collect::<Vec<_>>()
    );
}

#[test]
fn an_old_vector_is_reported_once() {
    let module = Module {
        path: "a.hor",
        source: "func f(): vec2 => vec(1.0, 2.0);",
    };
    let codes: Vec<_> = resolve(&[module]).errors.iter().map(|e| e.code).collect();
    assert_eq!(codes, ["P007"]);
}
