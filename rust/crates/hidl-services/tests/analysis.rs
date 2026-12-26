use hidl_services::analysis::*;
#[test]
fn comments_strings_shadowed_objects_and_aliases() {
    let mut a = Analysis::new();
    a.set_file("m","let v = new { visible: 1 }; func f() { let v = new { local: 2 }; let alias = v; return alias.lo; } let out = v.vi; // comment").unwrap();
    assert_eq!(labels(&a, "m", "alias.lo"), ["local"]);
    assert_eq!(labels(&a, "m", "v.vi"), ["visible"]);
    assert!(labels(&a, "m", "// ").is_empty());
    a.set_file("m", "let hidden = 1; let t = \"hi\";").unwrap();
    assert!(labels(&a, "m", "\"hi").is_empty());
}

#[test]
fn references_are_source_specific_and_docs_refresh() {
    let mut a = Analysis::new();
    a.set_file("a", "/// Old\nlet value = 1;").unwrap();
    a.set_file("b", "import {value} from \"a\"; let result = value;")
        .unwrap();
    a.set_file("c", "let value = 1; let x = value;").unwrap();
    let at = pos(&a, "b", "= value");
    assert_eq!(
        a.hover("b", at).unwrap().unwrap().documentation.as_deref(),
        Some("Old")
    );
    assert_eq!(
        a.references("b", at)
            .unwrap()
            .iter()
            .map(|r| r.path.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "b"]
    );
    a.set_file("a", "/// New\nlet value = 1;").unwrap();
    assert_eq!(
        a.hover("b", at).unwrap().unwrap().documentation.as_deref(),
        Some("New")
    );
    a.set_file("a", "/// New\nlet other = 1;").unwrap();
    assert_eq!(a.goto("b", at), Ok(None));
    assert!(a.references("b", at).unwrap().is_empty());
}
#[test]
fn ranked_candidates_use_expected_type_frequency_and_runtime() {
    let mut a = Analysis::new();
    a.set_file(
        "m",
        "let often = 1; let other = true; let z = often + often; let target: bool = o;",
    )
    .unwrap();
    let hits = labels(&a, "m", "= o");
    assert_eq!(hits[0], "other");
    a.set_file(
        "m",
        "let often = 1; let other = true; let z = often + often; let target = o;",
    )
    .unwrap();
    assert_eq!(labels(&a, "m", "= o")[0], "often");
    a.set_runtime_evidence([("other".into(), 50)].into_iter().collect());
    assert_eq!(labels(&a, "m", "= o")[0], "other");
}
#[test]
fn incremental_recovery_across_package_prefixes() {
    let mut a = Analysis::new();
    a.set_package_roots(&["app"]).unwrap();
    a.set_file(
        "app/project.hor",
        r#"project { name: "app", namespace: Game, version: 1.0.0 }"#,
    )
    .unwrap();
    a.set_file(
        "app/types",
        "namespace Game.Data; struct Item { name: text }",
    )
    .unwrap();
    let source = "namespace Game.Client; using Game.Data.{Item}; let a = Item { name: \"x\" }; let b = a.name;";
    for end in (0..=source.len()).step_by(if cfg!(miri) { 32 } else { 1 }) {
        a.set_file("app/m", &source[..end]).unwrap();
        let p = a.position("app/m", end).unwrap();
        a.completions("app/m", p).unwrap();
        a.diagnostics("app/m").unwrap();
    }
    a.set_file(
        "app/m",
        "let p: Game.Data.Item = { name: \"x\" }; let t = p.na;",
    )
    .unwrap();
    assert_eq!(labels(&a, "app/m", "p.na"), ["name"]);
}
fn pos(a: &Analysis, path: &str, needle: &str) -> Position {
    a.position(
        path,
        a.text(path).unwrap().rfind(needle).unwrap() + needle.len(),
    )
    .unwrap()
}
/// The name in `catch (error)` is shown with its type, and leads to where it stands.
#[test]
fn the_name_of_what_was_caught_is_shown_and_found() {
    let mut a = Analysis::new();
    a.set_file("src/m", "func load(): int => 1;\nfunc f(): int {\n    let n = try load() catch (why) why.line;\n    n\n}\n").unwrap();
    assert_eq!(a.diagnostics("src/m").unwrap(), []);
    let name = Position::new(2, 30);
    for place in [name, pos(&a, "src/m", ") why")] {
        let hover = a.hover("src/m", place).unwrap().unwrap_or_else(|| panic!("nothing at {place:?}"));
        assert_eq!(hover.declaration, "why: Error");
        assert_eq!(hover.definition.range.start, name);
        assert_eq!(a.goto("src/m", place).unwrap(), Some(hover.definition));
    }
}

fn labels(a: &Analysis, path: &str, needle: &str) -> Vec<String> {
    a.completions(path, pos(a, path, needle))
        .unwrap()
        .into_iter()
        .map(|c| c.candidate.label)
        .collect()
}
#[test]
fn utf16_edits_are_checked_and_atomic() {
    let mut a = Analysis::new();
    let v = a.set_file("x", "// 🦆é\r\nlet x = 1;\r").unwrap();
    let p = Position::new;
    assert_eq!(a.offset("x", p(0, 4)), Err(Error::InvalidPosition));
    assert_eq!(a.position("x", 4), Err(Error::InvalidPosition));
    assert_eq!(a.offset("x", p(0, 5)), Ok(7));
    assert_eq!(a.position("x", 10), Err(Error::InvalidPosition));
    assert_eq!(a.position("x", 11), Ok(p(1, 0)));
    assert_eq!(a.offset("x", p(2, 0)), Ok(a.text("x").unwrap().len()));
    let mut doc = a.document("x").unwrap();
    let edit = |start, end| Edit {
        version: v,
        range: Range {
            start: p(0, start),
            end: p(0, end),
        },
        replacement: "字",
    };
    assert_eq!(doc.update(edit(4, 5)), Err(Error::InvalidPosition));
    assert_eq!(doc.update(edit(5, 3)), Err(Error::InvalidRange));
    assert_eq!(doc.version(), v);
    doc.update(edit(3, 5)).unwrap();
    assert_eq!(doc.text(), "// 字é\r\nlet x = 1;\r");
    assert_eq!(doc.update(edit(3, 5)), Err(Error::Stale));
}
#[test]
fn symbols_recover_while_typing() {
    let mut a = Analysis::new();
    a.set_file(
        "m",
        "let outer = 1; func f(arg: int) { let inner = 2; return in",
    )
    .unwrap();
    assert!(!a.diagnostics("m").unwrap().is_empty());
    assert!(labels(&a, "m", "return in").contains(&"inner".to_owned()));
    a.set_file(
        "m",
        "let outer = 1; func f(arg: int) { let inner = 2; return arg; } let use_it = ou;",
    )
    .unwrap();
    let x = labels(&a, "m", "= ou");
    // The other one is a function of the language.
    assert_eq!(x, ["outer", "round"]);
    assert_eq!(
        a.goto("m", pos(&a, "m", "return arg"))
            .unwrap()
            .unwrap()
            .range
            .start
            .character,
        22
    );
    a.set_file("m", "let v = 1; func f(v: int): int => v;")
        .unwrap();
    assert_eq!(
        a.goto("m", pos(&a, "m", "=> v"))
            .unwrap()
            .unwrap()
            .range
            .start
            .character,
        18
    );
}

const LIB: &str =
    "/// A point.\nstruct Point {\n    /// Horizontal axis.\n    x: int, y: int = 4, tag: text?\n}";
#[test]
fn shapes_defaults_fields_docs_and_navigation() {
    let mut a = Analysis::new();
    a.set_file("lib.hor", LIB).unwrap();
    a.set_file(
        "src/m",
        "import {Point} from \"../lib.hor\"; let p = Point { y: 1,  };",
    )
    .unwrap();
    let point = pos(&a, "src/m", "y: 1, ");
    let items = a.completions("src/m", point).unwrap();
    assert_eq!(
        items
            .iter()
            .map(|i| i.candidate.label.as_str())
            .collect::<Vec<_>>(),
        ["x", "tag"]
    );
    let detail = a.resolve_completion(&items[0]).unwrap();
    assert_eq!(detail.documentation.as_deref(), Some("Horizontal axis."));
    assert_eq!(detail.definition.unwrap().path, "lib.hor");
    assert!(items[0].candidate.required);
    assert!(
        a.diagnostics("src/m")
            .unwrap()
            .iter()
            .any(|d| d.code.starts_with('T'))
    );
    a.set_file(
        "src/m",
        "import {Point} from \"../lib.hor\"; let p: Point = { x: 2 }; let result = p.x;",
    )
    .unwrap();
    assert_eq!(a.resolve_completion(&items[0]), Err(Error::Stale));
    let h = a.hover("src/m", pos(&a, "src/m", "p.x")).unwrap().unwrap();
    assert_eq!(h.documentation, detail.documentation);
    assert_eq!(h.definition.range.start, Position::new(3, 4));
    assert_eq!(
        a.goto("src/m", pos(&a, "src/m", "{ x")).unwrap(),
        Some(h.definition)
    );
    a.set_file(
        "src/m",
        "import {Point} from \"../lib.hor\"; let p: Point = { x: 2 }; let result = p.",
    )
    .unwrap();
    let mut members = labels(&a, "src/m", "p.");
    members.sort();
    assert_eq!(members, ["tag", "x", "y"], "only members stand after a dot");
    a.set_file(
        "src/m",
        "import {Point} from \"../lib.hor\"; let p = Point { ",
    )
    .unwrap();
    assert_eq!(labels(&a, "src/m", "Point { ").len(), 3);
}
#[test]
fn dependency_invalidation_and_removal() {
    let mut a = Analysis::new();
    let code = "import {fee} from \"lib\"; let total = fee;";
    a.set_file("m", code).unwrap();
    a.set_file("lib", "let fee = 1;").unwrap();
    a.set_file("other", "let z = 3;").unwrap();
    let query = |a: &Analysis| {
        let _ = a.diagnostics("m").unwrap();
        let _ = labels(a, "m", "= fee");
    };
    query(&a);
    let m = a.counts("m");
    let lib = a.counts("lib");
    assert_eq!(
        (m.parse, m.resolve, m.diagnostics, m.shapes, m.types),
        (1, 1, 1, 1, 1)
    );
    query(&a);
    assert_eq!(a.counts("m"), m);
    a.set_file("other", "let z = 4;").unwrap();
    query(&a);
    assert_eq!(a.counts("m"), m);
    assert_eq!(a.counts("lib"), lib);
    a.set_file("lib", "private let fee = 2;").unwrap();
    query(&a);
    assert_eq!(a.counts("m").parse, 1);
    assert_eq!(a.counts("m").resolve, 2);
    assert_eq!(a.counts("lib").parse, 2);
    let e = &a.diagnostics("m").unwrap()[0];
    assert_eq!(e.code, "R002");
    assert_eq!(e.related[0].path, "lib");
    assert!(a.goto("m", pos(&a, "m", "= fee")).unwrap().is_none());
    a.remove_file("lib").unwrap();
    assert_eq!(a.diagnostics("m").unwrap()[0].code, "R001");
    a.set_file("lib", "let fee = 7;").unwrap();
    assert!(a.diagnostics("m").unwrap().is_empty());
}
#[test]
fn packages_follow_manifest_changes_and_recovery() {
    let mut a = Analysis::new();
    a.set_package_roots(&["vendor", "game"]).unwrap();
    let manifest = r#"project { name: "lib", version: 1.0.0, namespace: Library }"#;
    a.set_file("vendor/project.hor", manifest).unwrap();
    a.set_file(
        "game/project.hor",
        r#"project { name: "app", version: 1.0.0, namespace: App, dependencies: { lib: 1.0.0 } }"#,
    )
    .unwrap();
    a.set_file("vendor/data", LIB).unwrap();
    a.set_file(
        "vendor/unrelated",
        "namespace Library.Other; let sentinel = 0;",
    )
    .unwrap();
    a.set_file(
        "game/main",
        "using Library; let p = Point { x: 3 }; let v = p.x;",
    )
    .unwrap();
    let target = pos(&a, "game/main", "p.x");
    assert_eq!(
        a.goto("game/main", target).unwrap().unwrap().path,
        "vendor/data"
    );
    assert!(a.diagnostics("game/main").unwrap().is_empty());
    let before = a.counts("game/main");
    a.set_file(
        "vendor/unrelated",
        "namespace Library.Other; let sentinel = 1;",
    )
    .unwrap();
    assert!(a.diagnostics("game/main").unwrap().is_empty());
    assert_eq!(a.counts("game/main"), before);
    a.set_file("game/main", "using Library; let p = Point { ")
        .unwrap();
    assert_eq!(labels(&a, "game/main", "Point { ").len(), 3);
    a.set_file("vendor/data", "internal struct Point { hidden: bool }")
        .unwrap();
    assert!(!labels(&a, "game/main", "Point { ").contains(&"hidden".into()));
    assert!(
        a.diagnostics("game/main")
            .unwrap()
            .iter()
            .any(|e| e.code == "R002")
    );
    a.set_file("vendor/project.hor", manifest.replace("1.0.0", "1.1.0"))
        .unwrap();
    assert!(
        a.diagnostics("game/main")
            .unwrap()
            .iter()
            .any(|e| e.message.contains("Missing dependency"))
    );
    a.remove_file("vendor/project.hor").unwrap();
    assert!(
        a.diagnostics("game/main").unwrap()[0]
            .message
            .contains("project.hor")
    );
}
#[test]
fn registered_providers_are_lazy_fuzzy_ranked_and_versioned() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct Custom(Arc<AtomicUsize>);
    impl Provider for Custom {
        fn supports(&self, c: Context) -> bool {
            c == Context::Member
        }
        fn complete(&self, r: &Request<'_>, out: &mut Vec<Candidate>) {
            if r.receiver == Some("host") {
                out.extend(["do_work", "draw_widget"].map(Candidate::new));
            }
        }
        fn detail(&self, c: &Candidate) -> Option<String> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Some(format!("engine {}", c.label))
        }
    }
    let mut a = Analysis::new();
    let calls = Arc::new(AtomicUsize::new(0));
    a.register_provider(Custom(calls.clone()));
    a.set_file("m", "host.dw").unwrap();
    let at = pos(&a, "m", "dw");
    let hits = a.completions("m", at).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_eq!(hits[0].replacement.start.character, 5);
    a.accepted(&hits[1]).unwrap();
    assert_eq!(labels(&a, "m", "dw")[0], hits[1].candidate.label);
    a.resolve_completion(&hits[0]).unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(
        Analysis::new().resolve_completion(&hits[0]),
        Err(Error::Stale)
    );
    a.remove_file("m").unwrap();
    assert_eq!(a.accepted(&hits[0]), Err(Error::Stale));
}

#[test]
fn the_value_of_a_key_is_not_a_type() {
    let labels = |text: &str| {
        let caret = text.find('|').unwrap();
        let mut analysis = Analysis::new();
        analysis
            .set_file("a.hor", text.replacen('|', "", 1))
            .unwrap();
        let items = analysis
            .completions("a.hor", Position::new(0, caret))
            .unwrap();
        items
            .into_iter()
            .map(|item| item.candidate.label)
            .collect::<Vec<_>>()
    };
    let has = |text: &str, wanted: &str| labels(text).iter().any(|label| label == wanted);
    assert!(has("let gap = 4; let a = { spacing: | };", "gap"));
    assert!(has("let gap = 4; draw({ spacing: | });", "gap"));
    assert!(has("let gap = 4; let a = { b: { c: 1, d: | } };", "gap"));
    // Behind the name of a field, a parameter or a variable a type follows.
    assert!(has("class A { var b: | }", "int") && !has("let gap = 4; class A { var b: | }", "gap"));
    assert!(has("let a: |", "int"));
}

#[test]
fn units_are_offered_only_where_the_type_has_some() {
    let labels = |text: &str| {
        let caret = text.find('|').unwrap();
        let mut analysis = Analysis::new();
        analysis.set_file("a.hor", text.replacen('|', "", 1)).unwrap();
        let items = analysis.completions("a.hor", Position::new(0, caret)).unwrap();
        items.into_iter().map(|item| item.candidate.label).collect::<Vec<_>>()
    };
    for plain in ["behaviour Hero(jump: f32 = 560|) {}", "let a: int = 4|;", "component Health { max: int = 3|, }"] {
        assert_eq!(labels(plain), [""; 0], "{plain}");
    }
    assert_eq!(labels("behaviour Door(open: angle = 90|) {}"), ["deg"]);
    assert!(labels("let a: length = 4|;").contains(&"px".to_owned()));
}

#[test]
fn callers_are_found_wherever_a_call_stands() {
    let mut a = Analysis::new();
    a.set_file(
        "door.hor",
        "behaviour Door() {
    var open: bool = false;
    on ready {
        this.swing();
        this.swing();
    }
    func swing() {
        this.open = creak(2) > 1;
    }
}
func creak(times: int) => times;
let first = creak(1);
",
    )
    .unwrap();
    let said = |calls: Vec<CallHierarchyCall>| {
        calls
            .into_iter()
            .map(|call| {
                let of = call.item.detail.unwrap_or_default();
                format!("{of}.{} {}", call.item.name, call.from_ranges.len())
            })
            .collect::<Vec<_>>()
    };
    let item = |needle: &str| {
        a.prepare_call_hierarchy("door.hor", pos(&a, "door.hor", needle))
            .unwrap()
            .expect("a function")
    };
    let creak = item("func cre");
    assert_eq!(creak.name, "creak");
    assert_eq!(
        said(a.incoming_calls(&creak).unwrap()),
        ["Door.swing 1", ".first 1"]
    );
    let swing = item("func swi");
    assert_eq!(said(a.incoming_calls(&swing).unwrap()), ["Door.on ready 2"]);
    assert_eq!(said(a.outgoing_calls(&swing).unwrap()), [".creak 1"]);
    let lamp = "class Lamp {\n    var light: int = 1;\n    on change light { tell(1); }\n}\nfunc tell(n: int) { println(n); }\nfunc g() { Lamp(); }\n";
    let mut b = Analysis::new();
    b.set_file("lamp.hor", lamp).unwrap();
    let tell = b.prepare_call_hierarchy("lamp.hor", pos(&b, "lamp.hor", "func te")).unwrap().unwrap();
    assert_eq!(said(b.incoming_calls(&tell).unwrap()), ["Lamp.on change light 1"]);
    // Between the names it is the function the caret is in.
    let ready = item("on ready {");
    assert_eq!(ready.name, "on ready");
    assert_eq!(said(a.outgoing_calls(&ready).unwrap()), ["Door.swing 2"]);
}
