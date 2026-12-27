use hidl_compiler::{Module, Profile, mir, resolve, shapes, try_compile};

#[test]
fn row_plans_preserve_nominal_collection_contracts() {
    let source = "struct P{x:int,y:int=this.x+1} let rows:list<P> = table{|x| |1| |5|};";
    let a = analyze(source);
    assert!(a.errors.is_empty());
    assert_eq!(a.constructions.len(), 2);
    for p in a.constructions.values() {
        assert_eq!(p.evaluation, [0, 1]);
    }
    let p = try_compile(
        &[Module {
            path: "main.hor",
            source,
        }],
        Profile::Debug,
    )
    .unwrap();
    assert_eq!(
        p.mir().globals[mir::Global(0)].ty,
        mir::Type::List(mir::Element::Record(0))
    );
    let text = mir::print(p.mir()).unwrap();
    assert_eq!(mir::parse(&text).unwrap(), *p.mir());
    assert!(mir::parse(&text.replace("list.r0", "list.r9")).is_err());
    assert!(mir::parse(&text.replace("record:0", "record:9")).is_err());
    let recursive = "struct P{x:dynamic=P{}} let p=P{};";
    assert!(
        try_compile(
            &[Module {
                path: "main.hor",
                source: recursive
            }],
            Profile::Debug
        )
        .is_err()
    );
}

fn analyze(source: &str) -> shapes::Analysis {
    let res = resolve(&[Module {
        path: "main.hor",
        source,
    }]);
    assert!(res.errors.is_empty(), "{source}: {:?}", res.errors);
    shapes::analyze(&res)
}

#[test]
fn documentation_layout_and_default_order() {
    let src = "/// A move\nstruct Move {\n/// Frames\ncancel: int in 0 to 100 = this.commit, commit:int = 2, @primary name:text, ... } let p=Move { \"jab\", bonus:1 };";
    let a = analyze(src);
    assert!(a.errors.is_empty(), "{:?}", a.errors);
    let shape = &a.shapes[0];
    assert!(shape.open);
    assert_eq!(shape.documentation.as_deref(), Some("A move"));
    let field = shape.field("cancel").unwrap();
    assert_eq!(field.documentation.as_deref(), Some("Frames"));
    let range = field.range.unwrap();
    assert_eq!((range.first.unwrap().number, range.last.unwrap().number, range.takes_last), (0., 100., true));
    assert_eq!(shape.offset("commit"), Some(1));
    assert!(shape.field("name").unwrap().primary);
    let p = a.constructions.values().next().unwrap();
    assert_eq!(
        p.fields.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["name", "bonus", "cancel", "commit"]
    );
    assert_eq!(p.evaluation, [0, 1, 3, 2]);
    let program = try_compile(
        &[Module {
            path: "main.hor",
            source: src,
        }],
        Profile::Debug,
    )
    .unwrap();
    assert_eq!(program.shapes()[0].identity(), "main.hor::Move");
    let text = mir::print(program.mir()).unwrap();
    assert_eq!(&mir::parse(&text).unwrap(), program.mir());
}

#[test]
fn diagnostics_keep_source_keys_and_constraints() {
    for (src, code) in [
        ("struct P{x:int} let p=P{};", "T003"),
        ("struct P{x:int} let p=P{x:1,x:2};", "T003"),
        ("struct P{@primary x:int,@primary y:int}", "T003"),
        ("struct P{x:int} let p=P{x:true};", "T010"),
        ("struct P{x:int=\"wrong\"}", "T010"),
        ("struct P{x:int} let p:int=P{x:1};", "T010"),
        ("struct P{x:int} struct Q{x:int} let p:Q=P{x:1};", "T010"),
        (
            "struct P{x:int} let p:list<P> = table { | x | x | | 1 | 2 | };",
            "T008",
        ),
    ] {
        let a = analyze(src);
        assert!(
            a.errors.iter().any(|d| d.code == code),
            "{src}: {:?}",
            a.errors
        );
        assert!(
            try_compile(
                &[Module {
                    path: "main.hor",
                    source: src
                }],
                Profile::Debug
            )
            .is_err()
        );
    }
    // The check of types looks at ranges.
    for source in [
        "struct P{x:int in 0 to 2} let p=P{x:3};",
        "struct P{x:int in 2 to 0}",
        "struct P{x:f32 in 0 to 2} let p=P{x:2.5};",
        "struct P{x:text in 0 to 2}",
        "struct P{x:f32 in 0 to 0.5} let p=P{x:0.7};",
        "struct P{x:int in 0.5 to 2.5} let p=P{x:3};",
    ] {
        let modules = [Module { path: "main.hor", source }];
        let found = hidl_compiler::compile_report(&modules, Profile::Debug, hidl_compiler::TypingMode::Checked).diagnostics;
        assert!(found.iter().any(|d| d.code == "T010" && d.severity.is_error()), "{source}: {found:?}");
    }
    let src = "struct Phase{cancel:int=0} let jab=Phase{cancle:1};";
    let a = analyze(src);
    let e = &a.errors[0];
    assert_eq!(
        (e.code, e.site.span.text(src), e.suggestion.as_deref()),
        ("T003", Some("cancle"), Some("cancel"))
    );
}

#[test]
fn dependencies_are_per_instance_and_overrides_can_break_cycles() {
    let decl = "struct P{x:int=this.y,y:int=this.z,z:int=this.x}";
    let a = analyze(&format!("{decl} let p=P{{}};"));
    assert_eq!(a.errors.len(), 1);
    assert_eq!(a.errors[0].code, "R004");
    assert!(a.errors[0].message.contains("x -> y -> z -> x"));
    let a = analyze(&format!("{decl} let p=P{{z:1}};"));
    assert!(a.errors.is_empty());
    assert_eq!(
        a.constructions.values().next().unwrap().evaluation,
        [0, 2, 1]
    );
    // `this` is the thing around the braces there, and here nothing is.
    for (source, code) in [
        ("struct P{x:int,y:int} let p=P{x:this.y,y:2};", "R001"),
        ("struct P{x:int,x:int}", "R003"),
        ("struct P{x:int,func x():int=>1;}", "R003"),
    ] {
        let path = "main.hor";
        let found = resolve(&[Module { path, source }]).errors;
        assert_eq!(
            found.iter().map(|d| d.code).collect::<Vec<_>>(),
            [code],
            "{source}"
        );
    }
}
