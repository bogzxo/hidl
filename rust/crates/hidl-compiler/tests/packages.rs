use hidl_compiler::{Module, Profile, Resolution, compile_resolved, packages::*, types::TypingMode};
const APP: &str =
    r#"project { name: "game", namespace: Game, version: 1.0.0, dependencies: { lib: 1.2.3 } }"#;
const LIB: &str = r#"project { name: "lib", namespace: Core, version: 1.2.3 }"#;
const FIGHTER: &str = r#"project { name: "fighter", namespace: Fighter, version: 1.0.0 }"#;
fn file<'a>(path: &'a str, source: &'a str) -> Module<'a> {
    Module { path, source }
}
fn package<'m, 'a>(path: &'a str, source: &'a str, modules: &'m [Module<'a>]) -> Package<'m, 'a> {
    Package {
        manifest: file(path, source),
        modules,
    }
}
fn pair<'a>(app: &[Module<'a>], lib: &[Module<'a>]) -> Resolution<'a> {
    resolve_packages(&[
        package("game/project.hor", APP, app),
        package("lib/project.hor", LIB, lib),
    ])
    .unwrap()
}
fn good(r: &Resolution<'_>) {
    assert!(r.errors.is_empty(), "{:#?}", r.errors);
}
fn codes(r: &Resolution<'_>) -> Vec<&'static str> {
    r.errors.iter().map(|e| e.code).collect()
}

/// A project with these fields behind the ones that every project has.
fn with(fields: &str) -> String {
    format!("project {{ name: \"a\", namespace: A, version: 1.0.0, {fields} }}")
}

#[test]
fn a_project_says_how_it_is_run_and_how_it_is_given_away() {
    let read = |fields: &str| parse_manifest(file("project.hor", &with(fields))).map_err(|e| (e.code, e.message));
    let usual = read("").unwrap();
    assert_eq!((usual.run.history.as_secs(), usual.build.history.as_secs()), (30, 0));
    assert_eq!((usual.run.debug, usual.build.debug, usual.run.snapshots, usual.build.snapshots), (true, false, true, false));
    assert_eq!((usual.run.history_memory, usual.run.code), (256, Code::Machine));
    assert_eq!((usual.run.test_limit.as_secs(), read("run: { test_limit: 90s }").unwrap().run.test_limit.as_secs()), (60, 90));

    let own = read(
        "options: { cheats: false, level: 1, speed: 2.0, name: \"x\" },
        run: { history: 1500ms, history_memory: 64, code: interpreted, options: { cheats: true, speed: 3, name: \"y z\" } },
        build: { debug: true, deny_warnings: true }",
    );
    let own = own.unwrap();
    assert_eq!((own.run.history.as_millis(), own.run.history_memory, own.run.code), (1500, 64, Code::Interpreted));
    assert_eq!(own.run.options, ["cheats=true", "name=y z", "speed=3"]);
    assert_eq!(own.settings(Purpose::Build).code, Code::Machine);
    assert!(own.build.debug && own.build.deny_warnings && !own.build.snapshots && own.build.options.is_empty());

    for (fields, said) in [
        ("run: { history: 30 }", "`history` must be a duration such as `30s`"),
        ("run: { history: -5s }", "`history` must be a duration such as `30s`"),
        ("run: { history: 20000s }", "`history` can be at most 600s"),
        ("run: { history_memory: 0 }", "`history_memory` must be a number of megabytes from 1 to 65536, for example 256"),
        ("run: { debug: true }", "`debug` is only available in `build`. Local runs always include debug information"),
        ("run: { deny_warnings: true }", "`deny_warnings` is only available in `build`. Warnings don't prevent local runs"),
        ("run: { test_limit: 3 }", "`test_limit` must be a duration such as `60s`"),
        ("run: { test_limit: 0s }", "`test_limit` must be more than 0s and at most 3600s"),
        ("build: { test_limit: 5s }", "`test_limit` is only available in `run`"),
        ("build: { history: 5s }", "`history` is only available in `run`. A published game only records for a debugger"),
        ("build: { history_memory: 64 }", "`history_memory` is only available in `run`. A published game only records for a debugger"),
        ("build: { snapshots: true }", "`snapshots` is only available in `run`. A published game only records for a debugger"),
        ("run: { code: vm }", "`code` must be machine or interpreted, not 'vm'"),
        ("build: { debug: yes }", "`debug` must be true or false, not 'yes'"),
        ("build: true", "`build` requires fields in braces, for example `build: { debug: true }`"),
        ("options: { cheats: false }, run: { options: { cheets: true } }", "Unknown project option 'cheets'. Did you mean 'cheats'?"),
        ("options: { cheats: false }, run: { options: { cheats: 1 } }", "Option 'cheats' has the type bool, but '1' doesn't match"),
        ("run: { options: { cheats: true } }", "Unknown project option 'cheats'"),
    ] {
        assert_eq!(read(fields).unwrap_err(), ("C005", said.to_owned()), "{fields}");
    }
}

#[test]
fn a_project_file_without_a_project_says_what_stands_there() {
    let read = |source: &str| parse_manifest(file("project.hor", source)).map_err(|e| (e.code, source[e.start..e.end].to_owned(), e.message));
    for (source, first) in [("let a = 1;", "let a = 1"), ("", "")] {
        let (code, there, message) = read(source).unwrap_err();
        assert_eq!(code, "R001");
        assert!(there.starts_with(first), "{there}");
        assert_eq!(message, "project.hor must contain one block: 'project { name: \"Game\", namespace: Game, version: 0.1.0 }'");
    }
}

#[test]
fn all_fields_that_a_project_does_not_know_are_told_at_once_and_can_be_taken_out() {
    let read = |source: &str| parse_manifest(file("project.hor", source)).map_err(|e| (e.code, source[e.start..e.end].to_owned(), e.message));
    let said = |name: &str, message: &str| (UNKNOWN_FIELD, name.to_owned(), message.to_owned());
    let one = with("run: { histroy: 30s }");
    assert_eq!(read(&one).unwrap_err(), said("histroy", "`run` has no field 'histroy'. Did you mean 'history'?"));
    assert_eq!(read(&with("entyr: A.main")).unwrap_err(), said("entyr", "A project has no field 'entyr'. Did you mean 'entry'?"));
    let old = with("run: { states: true }");
    assert_eq!(read(&old).unwrap_err(), said("states", "`run` has no field 'states'. Use 'snapshots'"));

    let twice = with("entry: A.main, entyr: A.other");
    assert_eq!(read(&twice).unwrap_err(), said("entyr", "A project has no field 'entyr'"));
    assert_eq!(unknown_fields(file("project.hor", &twice))[0].near, None);

    let several = with("workers: 4, tick_rate: 1.2.3, run: { history: 10s, debug: true, sped: 3 }, \"a b\": [1 + 2]");
    assert_eq!(read(&several).unwrap_err(), said("workers", "Unknown project fields 'workers', 'tick_rate' and 'a b'"));
    let unknown = unknown_fields(file("project.hor", &several));
    let paths: Vec<_> = unknown.iter().map(|one| one.path.join(".")).collect();
    assert_eq!(paths, ["workers", "tick_rate", "run.sped", "a b"]);
    assert!(blocks(file("project.hor", &several)).is_ok());
    let mut source = several.clone();
    for one in &unknown {
        let path: Vec<_> = one.path.iter().map(String::as_str).collect();
        source = hidl_syntax::data::without_project_entry(&source, &path).unwrap();
    }
    assert_eq!(source, with("run: { history: 10s, debug: true }"));
    assert!(unknown_fields(file("project.hor", "project { a: }")).is_empty());
}

#[test]
fn a_code_that_lints_does_not_know_is_told_with_the_nearest_one() {
    let read = |lints: &str| parse_manifest(file("project.hor", &with(&format!("lints: {lints}")))).map(|manifest| manifest.lints).map_err(|e| (e.code, e.message));
    let both = read("{ S004: deny, \"W008\": allow }").unwrap();
    assert_eq!(both.into_iter().collect::<Vec<_>>(), [("S004".into(), LintLevel::Deny), ("W008".into(), LintLevel::Allow)]);
    let all = "Configurable: hints S001 to S007 and warnings W004 to W024. Errors can't be changed";
    for (lints, message) in [
        ("{ X007: deny }", "Unknown code 'X007' in `lints`. Did you mean 'S007' or 'W007'?".to_owned()),
        ("{ P007: deny }", format!("Unknown code 'P007' in `lints`. {all}")),
        ("{ w004: deny }", "Unknown code 'w004' in `lints`. Did you mean 'W004'?".into()),
        ("{ S017: deny }", "Unknown code 'S017' in `lints`. Did you mean 'S007' or 'W017'?".into()),
        // A mistake can't be turned off, and nor can the ones of a scene.
        ("{ T010: allow }", format!("Unknown code 'T010' in `lints`. {all}")),
        ("{ W002: allow }", format!("Unknown code 'W002' in `lints`. {all}")),
        ("{ speed: deny }", format!("Unknown code 'speed' in `lints`. {all}")),
        ("{ P001: deny, S001: deny, T010: warn }", format!("Unknown codes in `lints`: 'P001' and 'T010'. {all}")),
    ] {
        assert_eq!(read(lints).unwrap_err(), (UNKNOWN_FIELD, message), "{lints}");
    }
    assert_eq!(read("{ S004: loud }").unwrap_err(), ("R001", "'S004' must be allow, warn or deny, not 'loud'".to_owned()));
    assert_eq!(read("deny").unwrap_err().0, "R001");

    let source = with("lints: { P007: deny, w004: deny, S001: warn }");
    let unknown = unknown_fields(file("project.hor", &source));
    let found: Vec<_> = unknown.iter().map(|one| (one.path.join("."), one.near)).collect();
    assert_eq!(found, [("lints.P007".to_owned(), None), ("lints.w004".to_owned(), Some("W004"))]);
}

#[test]
fn an_editor_shows_both_blocks_also_if_a_value_means_nothing() {
    let source = with(
        "options: {
            /// Coins for free.
            cheats: false, level: 1 },
        run: { history: 30, snapshots: false, options: { cheats: true, level: \"x\" } }",
    );
    let ([run, build], options) = blocks(file("project.hor", &source)).unwrap();
    assert_eq!((run.settings.snapshots, run.settings.history.as_secs(), &run.settings.options[..]), (false, 30, &["cheats=true".to_owned()][..]));
    let written: Vec<_> = run.written.keys().map(String::as_str).collect();
    assert_eq!(written, ["history", "options", "options.cheats", "options.level", "snapshots"]);
    let wrong: Vec<_> = run.wrong.iter().map(|(field, wrong)| (field.as_str(), &source[wrong.start..wrong.end])).collect();
    assert_eq!(wrong, [("history", "30"), ("options.level", "\"x\"")]);
    assert_eq!(run.wrong[0].1.message, "`history` must be a duration such as `30s`");
    assert_eq!(build, Block { settings: Settings::usual(Purpose::Build), written: Default::default(), wrong: vec![] });
    let options: Vec<_> = options.iter().map(|(name, option)| (name.as_str(), option.default.ty(), option.doc.as_str())).collect();
    assert_eq!(options, [("cheats", "bool", "Coins for free."), ("level", "int", "")]);

    // Neither a project without a name nor a wrong block keeps the rest from being shown.
    let ([run, _], _) = blocks(file("project.hor", "project { run: true }")).unwrap();
    assert_eq!((run.settings, run.wrong[0].0.as_str()), (Settings::usual(Purpose::Run), ""));
    assert!(blocks(file("project.hor", "project { run: }")).is_err() && blocks(file("project.hor", "let a = 1;")).is_err());
}

#[test]
fn static_manifest() {
    let m = parse_manifest(file(
        "project.hor",
        include_str!("../../../../docs/spec/v1/examples/project.hor"),
    ))
    .unwrap();
    assert_eq!(
        (&*m.name, &*m.namespace, m.version),
        ("arena", "Arena", [0, 4, 0])
    );
    assert_eq!(m.dependencies["hidl_std"], [1, 0, 0]);
    assert!(["name", "namespace", "version"].iter().all(|what| m.missing(what).is_none()));
    for source in [
        r#"project {name: "bad", name: "ok", namespace: Bad, version: 1.0.0}"#,
        r#"project {name: get(), namespace: Bad, version: 1.0.0}"#,
        r#"project {name: "../bad", namespace: Bad, version: 1.0.0}"#,
        r#"project {name: "a", namespace: Bad, version: 1.0.0, dependencies: { a: 1.0.0 }}"#,
    ] {
        assert!(
            parse_manifest(file("bad/project.hor", source)).is_err(),
            "{source}"
        );
    }
}

/// A name is for people. What files and code get is made in one place, for `hidl new` and for an editor.
#[test]
fn a_project_has_any_name_and_a_plain_word_is_made_from_it() {
    let read = |source: &str| parse_manifest(file("project.hor", source)).map_err(|e| (e.code, e.message));
    for (name, word, namespace) in [
        ("Ada's Yard", "AdasYard", "AdasYard"),
        ("Ada\u{2019}s Yard", "AdasYard", "AdasYard"),
        ("My First Game", "MyFirstGame", "MyFirstGame"),
        ("Café Solstice", "CafeSolstice", "CafeSolstice"),
        ("Cafe\u{301} Solstice", "CafeSolstice", "CafeSolstice"),
        ("日本の庭", "MyProject", "MyProject"),
        ("日本 Garden", "Garden", "Garden"),
        ("Straße & Øresund", "StrasseOresund", "StrasseOresund"),
        ("بازی\u{200c}ها", "MyProject", "MyProject"),
        ("coin-run", "coin-run", "CoinRun"),
        ("my_project", "my_project", "MyProject"),
        ("TideTable", "TideTable", "TideTable"),
        ("2048", "2048", "My2048"),
        // Windows keeps these for itself, or takes away what stands at the end.
        ("con", "MyCon", "MyCon"),
        ("COM1", "MyCom1", "MyCom1"),
        ("shop.", "Shop", "Shop"),
        ("...", "MyProject", "MyProject"),
        ("{Shop}", "Shop", "Shop"),
    ] {
        assert_eq!(naming::wrong_name(name), None, "{name}");
        assert_eq!((&*naming::word_of(name), &*naming::namespace_of(name)), (word, namespace), "{name}");
        assert_eq!(naming::namespace_of(word), namespace, "the word of {name}");
        // As it is, and as the lock and a built program write it.
        for name_in_quotes in [format!("\"{name}\""), format!("{name:?}")] {
            let manifest = read(&format!("project {{ name: {name_in_quotes}, namespace: {namespace}, version: 1.0.0 }}")).unwrap();
            assert_eq!((&*manifest.name, &*manifest.namespace), (name, namespace));
        }
    }
    for (name, why) in [
        ("", "Project name is empty"),
        ("  \u{200d}", "Project name is empty"),
        ("a\tb", "Project names can't contain invisible characters"),
        ("a\u{200b}b", "Project names can't contain invisible characters"),
        ("Yard\u{202e}exe", "Project names can't contain invisible characters"),
        ("a/b", "Project names can't contain '/'"),
        ("a\\b", "Project names can't contain '\\'"),
        ("Back \"Yard\"", "Project names can't contain '\"'"),
        ("What?", "Project names can't contain '?'"),
    ] {
        assert_eq!(naming::wrong_name(name).as_deref(), Some(why), "{name:?}");
        assert_eq!(read(&format!("project {{ name: {name:?} }}")).unwrap_err(), ("R001", why.to_owned()));
    }
    let no_text = "Expected a string literal, such as `\"Ada's Yard\"`";
    assert_eq!(read("project { name: Yard }").unwrap_err(), ("R001", no_text.to_owned()));

    // Others write the name of a package behind `dependencies`, so that is a plain one.
    let needs = |package: &str| read(&with(&format!("dependencies: {{ {package}: 1.0.0 }}"))).map(|m| m.dependencies.len());
    assert_eq!((needs("tools"), needs("\"my tools\"")), (Ok(1), Ok(1)));
    let why = "Invalid package name 'Café'. Package names start with a letter or digit and contain only a-z, A-Z, 0-9, spaces, - and _";
    assert_eq!(needs("\"Café\"").unwrap_err(), ("R001", why.to_owned()));
    assert_eq!(needs("a").unwrap_err(), ("R001", "A project can't depend on itself".to_owned()));
}

/// The scripts of a project stand behind its name, which is a path to nobody.
#[test]
fn a_name_of_any_kind_holds_the_scripts_of_a_project_together() {
    for name in ["Ada's Yard", "日本の庭", "..", "."] {
        let project = format!("project {{ name: \"{name}\", namespace: Yard, version: 1.0.0, dependencies: {{ lib: 1.2.3 }} }}");
        let own = [
            file("scripts/Main.hor", "namespace Yard;\nusing Core;\nfunc main(): int => add(one(), 2);"),
            file("scripts/more/One.hor", "namespace Yard;\nfunc one(): int => 1;"),
        ];
        let lib = [file("add.hor", "namespace Core;\npublic func add(a: int, b: int): int => a + b;")];
        let packages = [package("game/project.hor", &project, &own), package("lib/project.hor", LIB, &lib)];
        let resolution = resolve_packages(&packages).unwrap();
        good(&resolution);
        let main = format!("{name}/scripts/Main.hor");
        assert!(resolution.files.iter().any(|file| *file.path == *main), "{name}");
        assert!(compile_resolved(&resolution, Profile::Release).is_ok(), "{name}");
    }
}
#[test]
fn a_project_names_its_first_scene() {
    let read = |source: &str| parse_manifest(file("project.hor", source)).map(|m| m.entry_scene).map_err(|e| (e.code, e.message));
    let scene = Ok(Some("scenes/Main.scene.hor".to_owned()));
    assert_eq!(read("project { name: \"A\", entry_scene: \"scenes/Main.scene.hor\" }"), scene);
    assert_eq!(read("project {\n    entry_scene: \"scenes/Main.scene.hor\", // the first\n    name: \"A\",\n}\n"), scene);
    assert_eq!(read("project { entry_scene: \"\" }"), Ok(Some(String::new())));
    assert_eq!(read("project { name: \"A\" }"), Ok(None));
    let (code, message) = read("project { entry_scene: Main }").unwrap_err();
    assert!(code == "R001" && message.starts_with("Expected a scene path in quotes, such as \"scenes/Main.scene.hor\""), "{code} {message}");
}

#[test]
fn a_project_says_what_a_game_shows_while_it_loads() {
    let read = |fields: &str| {
        let source = format!("project {{ name: \"A\", {fields} }}");
        parse_manifest(file("project.hor", &source)).map(|m| (m.loading.is_shown, m.loading.image, m.loading.color)).map_err(|e| (e.code, e.message))
    };
    assert_eq!(read(""), Ok((true, None, None)));
    assert_eq!(read("loading_screen: false"), Ok((false, None, None)));
    let own = "loading_screen: true, loading_image: \"assets/loading.png\", loading_color: \"#10ff0a\"";
    assert_eq!(read(own), Ok((true, Some("assets/loading.png".into()), Some([16, 255, 10]))));
    for (wrong, says) in [
        ("loading_screen: none", "true or false"),
        ("loading_image: \"assets/loading.gif\"", "PNG, JPEG or Aseprite"),
        ("loading_image: \"\"", "PNG, JPEG or Aseprite"),
        ("loading_color: \"10ff0a\"", "\"#101014\""),
        ("loading_color: \"#+1ff0a\"", "\"#101014\""),
    ] {
        let (code, message) = read(wrong).unwrap_err();
        assert!(code == "R001" && message.contains(says), "{wrong}: {message}");
    }
}

#[test]
fn a_project_says_whether_a_game_simulates_ahead() {
    let read = |fields: &str| {
        let source = format!("project {{ name: \"A\", {fields} }}");
        parse_manifest(file("project.hor", &source)).map(|m| m.simulate_ahead).map_err(|e| (e.code, e.message))
    };
    assert_eq!(read(""), Ok(false));
    assert_eq!(read("simulate_ahead: true"), Ok(true));
    assert_eq!(read("simulate_ahead: false"), Ok(false));
    assert_eq!(read("simulate_ahead: 1"), Err(("R001", "Expected true or false".into())));
}

#[test]
fn a_project_says_whether_a_game_starts_in_full_screen() {
    let read = |fields: &str| {
        let source = format!("project {{ name: \"A\", {fields} }}");
        parse_manifest(file("project.hor", &source)).map(|m| m.fullscreen).map_err(|e| (e.code, e.message))
    };
    assert_eq!([read(""), read("fullscreen: true"), read("fullscreen: false")], [Ok(false), Ok(true), Ok(false)]);
    assert_eq!(read("fullscreen: \"yes\""), Err(("R001", "Expected true or false".into())));
}

#[test]
fn a_project_says_whether_characters_start_with_soft_motion() {
    let read = |fields: &str| {
        let source = format!("project {{ name: \"A\", {fields} }}");
        parse_manifest(file("project.hor", &source)).map(|m| m.soft_body_motion).map_err(|e| (e.code, e.message))
    };
    assert_eq!([read(""), read("soft_body_motion: true"), read("soft_body_motion: false")], [Ok(true), Ok(true), Ok(false)]);
    assert_eq!(read("soft_body_motion: 1"), Err(("R001", "Expected true or false".into())));
}

#[test]
fn fixed_update_budget_accepts_a_share_and_zero() {
    let read = |field: &str| {
        let source = format!("project {{ {field} }}");
        parse_manifest(file("project.hor", &source)).map(|m| m.fixed_update_budget_share())
    };
    assert_eq!(read("").unwrap(), None);
    assert_eq!(read("fixed_update_budget_share: 0.5").unwrap(), Some(0.5));
    assert_eq!(read("fixed_update_budget_share: 0").unwrap(), Some(0.0));
    assert!(read("fixed_update_budget_share: -1").is_err());
    assert!(read("fixed_update_budget_share: 1.01").is_err());
}

/// A game that is checked and played needs neither. Whoever can't do without one of them asks for it.
#[test]
fn a_project_need_not_say_what_it_is_called() {
    let read = |source: &str| parse_manifest(file("project.hor", source));
    let m = read("project { typing: strict }").unwrap();
    assert_eq!((&*m.name, &*m.namespace, m.version, m.typing), ("", "", [0, 0, 0], Some(TypingMode::Strict)));
    for what in ["name", "namespace", "version"] {
        let said = m.missing(what).unwrap();
        assert_eq!((said.start, said.end), (0, 7));
        assert!(said.message.starts_with(&format!("The project requires a {what}: `{what}: ")), "{}", said.message);
    }
    let half = read("project { name: \"Shop\", version: 0.0.0 }").unwrap();
    assert_eq!(["name", "namespace", "version"].map(|what| half.missing(what).is_some()), [false, true, false]);
    for wrong in ["project { name: 3 }", "project { namespace: \"Shop\" }", "project { version: 1.0 }"] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
    // Its scripts see those of a project it uses, and each other where they say a namespace.
    let game = "project { dependencies: { lib: 1.2.3 } }";
    let files = [
        file("main.hor", "namespace Game;\nusing Core;\nfunc main(): int => answer() + more();"),
        file("more.hor", "namespace Game;\nfunc more(): int => 1;"),
        file("alone.hor", "func own(): int => 2;"),
    ];
    let library = [file("lib.hor", "namespace Core;\npublic func answer(): int => 41;")];
    let packages = [package("a/project.hor", game, &files), package("b/project.hor", LIB, &library)];
    let res = resolve_packages(&packages).unwrap();
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert!(compile_resolved(&res, Profile::Debug).is_ok());
    // Only one can go without, or nobody could tell them apart.
    let errors = resolve_packages(&[package("a", "project { }", &[]), package("b", "project { }", &[])]).err().unwrap();
    assert!(errors.len() == 1 && errors[0].path == "b" && errors[0].message.contains("requires a name"), "{errors:?}");
}
#[test]
fn package_graph() {
    for source in [
        r#"project {name: "lib", namespace: Game.Child, version: 1.2.3}"#,
        r#"project {name: "lib", namespace: Core, version: 1.0.0}"#,
        APP,
    ] {
        assert!(resolve_packages(&[package("a", APP, &[]), package("b", source, &[])]).is_err());
    }
    assert!(resolve_packages(&[package("game", APP, &[])]).is_err());
    for source in [
        "namespace Other;",
        "namespace Game; namespace Game;",
        "import {x} from \"a.hor\";",
    ] {
        assert!(!pair(&[file("main", source)], &[]).errors.is_empty());
    }
    assert_eq!(codes(&pair(&[file("../x.hor", "")], &[])), ["R001"]);
    assert_eq!(
        codes(&pair(&[file("a/x.hor", ""), file("a/./x.hor", "")], &[])),
        ["R003"]
    );
}

/// Without a namespace of its own a project may take any, but none that belongs to another one.
#[test]
fn a_project_without_a_namespace_stays_out_of_those_of_others() {
    let app = r#"project { name: "app", version: 1.0.0, dependencies: { lib: 1.2.3 } }"#;
    let lib = [file("lib.hor", "namespace Core;\npublic let most = 3;"), file("more.hor", "namespace Core.More;\nusing Core;\nlet x = most;")];
    let linked = |space: &str| {
        let text = format!("namespace {space};\npublic let own = 1;").leak();
        let app_scripts = [file("main.hor", text)];
        let packages = [package("a/project.hor", app, &app_scripts), package("b/project.hor", LIB, &lib)];
        let r = resolve_packages(&packages).unwrap();
        r.errors.iter().map(|e| (e.code, r.files[e.site.file].path.clone(), e.message.clone())).collect::<Vec<_>>()
    };
    for space in ["Core", "Core.More", "Core.Mine"] {
        assert_eq!(linked(space), [("R003", "app/main.hor".into(), "Namespace overlaps package 'lib'".into())], "{space}");
    }
    assert_eq!(linked("Corelike"), []);
    // Of two that say nothing the first one has it.
    let other = r#"project { name: "other", version: 1.0.0 }"#;
    let scripts = [file("main.hor", "namespace Tools;\nlet a = 1;")];
    let packages = [package("a/project.hor", r#"project { name: "app" }"#, &scripts), package("b/project.hor", other, &scripts)];
    let r = resolve_packages(&packages).unwrap();
    assert_eq!(codes(&r), ["R003"], "{:?}", r.errors);
    assert_eq!(r.files[r.errors[0].site.file].path, "other/main.hor");
}

#[test]
fn direct_dependency_only() {
    let lib = LIB.replace("1.2.3", "1.2.3, dependencies: { fighter: 1.0.0 }");
    let r = resolve_packages(&[
        package(
            "a",
            APP,
            &[file("main", "using Fighter; let x = Fighter.secret;")],
        ),
        package("b", &lib, &[file("lib", "using Fighter; let y = secret;")]),
        package("c", FIGHTER, &[file("secret", "let secret = 1;")]),
    ])
    .unwrap();
    assert_eq!(codes(&r), ["R001", "R001"], "{:?}", r.errors);
    assert!(
        r.errors
            .iter()
            .all(|e| r.files[e.site.file].path == "game/main")
    );
}

#[test]
fn fixture_imports_and_visibility() {
    let moves = file(
        "moves.hor",
        "namespace Fighter.Moves; struct Move { loop_while: Loop } enum Loop { always, never }",
    );
    let support = file(
        "support.hor",
        "namespace Fighter.Support; let moves = { jab_2: 1 }; private func secret(): int => 0;",
    );
    let imports = file(
        "imports.hor",
        include_str!("../../../../docs/spec/v1/examples/imports.hor"),
    );
    let hidden = file(
        "visibility.hor",
        include_str!("../../../../docs/spec/v1/examples/visibility.hor"),
    );
    let files = [moves, support, imports, hidden];
    let r = resolve_packages(&[package("fighter", FIGHTER, &files)]).unwrap();
    assert_eq!(codes(&r), ["R002"], "{:#?}", r.errors);
    let e = &r.errors[0];
    let site = |s: hidl_compiler::Site| {
        (
            &*r.files[s.file].path,
            s.span.text(r.files[s.file].source).unwrap(),
        )
    };
    assert_eq!(site(e.site), ("fighter/visibility.hor", "secret"));
    assert_eq!(site(e.related[0]), ("fighter/support.hor", "secret"));
    let refs: Vec<_> = r
        .references
        .iter()
        .filter_map(|a| r.target(a))
        .filter(|s| s.frame != 0)
        .map(|s| r.binding(s).name.as_str())
        .collect();
    for name in ["Move", "Loop", "moves"] {
        assert!(refs.contains(&name), "{refs:?}");
    }
}

#[test]
fn canonical_order_and_linked_lowering() {
    let app = [file(
        "main.hor",
        "namespace Game.Tools; using Core.{twice}; func main(): int => twice(Core.value);",
    )];
    let lib = [
        file("z.hor", "func twice(n: int): int => n * 2;"),
        file("a.hor", "let value: int = 21;"),
    ];
    let r = pair(&app, &lib);
    good(&r);
    assert_eq!(r.groups, [vec![1], vec![2], vec![0]]);
    let other = [lib[1], lib[0]];
    assert_eq!(
        r,
        resolve_packages(&[
            package("lib/project.hor", LIB, &other),
            package("game/project.hor", APP, &app)
        ])
        .unwrap()
    );
    let program = compile_resolved(&r, Profile::Release).unwrap();
    assert!(program.lookup("game/main.hor", "main").is_some());
}
#[test]
fn precedence_ties_and_no_reexports() {
    let lib = [
        file("a", "namespace Core.A; let x = 1;"),
        file("b", "namespace Core.B; let x = 2;"),
        file("c", "namespace Core.C; using Core.A; let y = x;"),
    ];
    let bad = pair(&[file("m", "using Core.A; using Core.B; let y = x;")], &lib);
    assert_eq!(codes(&bad), ["R001"]);
    assert_eq!(bad.errors[0].related.len(), 2);
    for bad in [
        "using Core; let z = x;",
        "using Core.C; let z = x;",
        "using Core.A.{x}; using Core.B.{x}; let z = x;",
    ] {
        assert!(codes(&pair(&[file("m", bad)], &lib)).contains(&"R001"));
    }
    let files = [file(
        "m",
        "using Core.A; using Core.B.{x}; let y = x; func f(Core: int): int => Core;",
    )];
    let r = pair(&files, &lib);
    good(&r);
    let s = r.target(&r.references[0]).unwrap();
    assert_eq!(r.files[s.frame].path, "lib/b");
}

#[test]
fn access_control() {
    let lib = [
        file(
            "a",
            "private let secret = 1; internal let hidden = 2; class Hero { let hp = 0; internal: let tag = 0; public: let score = 0; }",
        ),
        file("b", "let good = hidden; let bad = secret;"),
    ];
    let app = [file(
        "m",
        "using Core; let a = hidden; let b = Core.secret; func f(h: Hero): int => h.hp + h.tag + h.score;",
    )];
    let r = pair(&app, &lib);
    assert_eq!(codes(&r), ["R002"; 5], "{:?}", r.errors);
    assert!(r.errors.iter().all(|e| e.related.len() == 1));
    let bad = pair(
        &[file(
            "m",
            "internal struct Secret { id: int } func expose(arg: list<Secret>): Secret => arg[0];",
        )],
        &[],
    );
    assert_eq!(codes(&bad), ["R002", "R002"], "{:?}", bad.errors);
}
#[test]
fn partial_and_cycles() {
    let a = file("a", "partial class Hero { let hp = 1; }");
    let b = file(
        "b",
        "partial class Hero { public: func score(): int => this.hp + hp; }",
    );
    let files = [b, a];
    let r = pair(&files, &[]);
    good(&r);
    let p = r.project.as_ref().unwrap();
    assert_eq!(p.parts.values().next().unwrap().len(), 2);
    assert_eq!(p.members.values().next().unwrap().len(), 2);
    for src in [
        "class Hero {}",
        "partial class Hero<T> {}",
        "partial class Hero { let hp = 2; }",
    ] {
        assert!(codes(&pair(&[a, file("b", src)], &[])).contains(&"R003"));
    }
    let files = [file("a", "let a = b;"), file("b", "let b = a;")];
    let r = pair(&files, &[]);
    assert_eq!(r.groups, [vec![0, 1]]);
    assert_eq!(codes(&r), ["R004"]);
    assert_eq!(r.errors[0].related.len(), 3);
}

#[test]
fn nothing_in_a_struct_is_private() {
    let lib = [file(
        "actor",
        "struct Actor { private: hp: int = 0, internal score: int = 1 }",
    )];
    let r = pair(&[], &lib);
    assert_eq!(codes(&r), ["P004"; 2], "{:?}", r.errors);
    for (e, word) in r.errors.iter().zip(["private", "internal"]) {
        assert_eq!(e.site.span.text(lib[0].source), Some(word));
    }
}
#[test]
fn real_class_and_access_labels() {
    let modules = [file(
        "behavior.hor",
        include_str!("../../../../docs/spec/v1/examples/behavior.hor"),
    )];
    let r = resolve_packages(&[package(
        "arena",
        r#"project { name: "arena", namespace: Arena, version: 0.4.0 }"#,
        &modules,
    )])
    .unwrap();
    good(&r);
    let p = r.project.unwrap();
    let m = p.members.values().find(|m| m.contains_key("hp")).unwrap();
    assert_eq!(m["hp"].visibility, Visibility::Private);
    assert_eq!(m["reset"].visibility, Visibility::Internal);
    assert_eq!(m["health"].visibility, Visibility::Public);
    assert!(!m.contains_key("max_health"));
}

#[test]
fn no_crash_on_recovered_sources() {
    let source = include_str!("../../../../docs/spec/v1/examples/project.hor");
    let step = if cfg!(miri) { 50 } else { 1 };
    for i in (0..source.len()).step_by(step) {
        let _ = parse_manifest(file("project", &source[..i]));
    }
    let source = include_str!("../../../../docs/spec/v1/examples/imports.hor");
    for i in (0..source.len()).step_by(step) {
        let _ = pair(&[file("m", &source[..i])], &[]);
    }
}

/// What an editor asks for after each letter, in a made game with thousands of scripts.
#[test]
#[ignore = "a measurement"]
fn what_a_letter_costs() {
    use std::{collections::BTreeMap, time::Instant};
    let count: usize = std::env::var("FILES").map_or(3000, |n| n.parse().unwrap());
    let paths: Vec<_> = (0..count)
        .map(|i| format!("scripts/area_{}/thing_{i}.hor", i / 50))
        .collect();
    let texts: Vec<_> = (0..count)
        .map(|i| {
            let ways: String = (0..12)
                .map(|w| format!("    func way{w}(by: int): int {{\n        let a = by * {w};\n        if (a > 3) {{ return a; }}\n        return this.health;\n    }}\n"))
                .collect();
            let next = (i + 1) % count;
            format!("namespace Speed;\n\nclass Thing{i} {{\npublic:\n    /// Left.\n    var health: int = 3;\n    func meet(other: Thing{next}): int {{\n        return other.health + this.health;\n    }}\n{ways}}}\n\n/// What it is given.\nshape Gift{i} {{\n    /// How many.\n    count: int = {i},\n    next: Gift{next}? = null,\n}}\n")
        })
        .collect();
    let modules: Vec<_> = paths
        .iter()
        .zip(&texts)
        .map(|(path, source)| Module { path, source })
        .collect();
    let manifest = Module {
        path: "project.hor",
        source: "project {\n    name: \"Speed\",\n    namespace: Speed,\n    version: 0.1.0,\n}\n",
    };
    let parsed: BTreeMap<_, _> = modules
        .iter()
        .map(|m| {
            (
                format!("Speed/{}", m.path),
                hidl_syntax::parse(m.source, Default::default()),
            )
        })
        .collect();
    let package = [Package {
        manifest,
        modules: &modules,
    }];
    let lookup = |path: &str| parsed.get(path);
    let mut times = [const { Vec::new() }; 7];
    for _ in 0..std::env::var("TIMES").map_or(7, |n| n.parse().unwrap()) {
        let mut time = |i: usize, start: Instant| times[i].push(start.elapsed());
        let start = Instant::now();
        let res = resolve_packages_cached(&package, lookup).unwrap();
        time(0, start);
        assert!(res.errors.is_empty(), "{:?}", res.errors[0]);
        let start = Instant::now();
        let checked = hidl_compiler::shapes::analyze(&res);
        time(1, start);
        assert!(checked.errors.is_empty());
        let start = Instant::now();
        assert!(hidl_compiler::isolation::check(&res).is_empty());
        time(2, start);
        let start = Instant::now();
        drop((checked, res));
        time(3, start);
        let start = Instant::now();
        let mut linked = Linked::for_editor(&package, lookup, &[]).unwrap();
        time(4, start);
        let start = Instant::now();
        let one = linked.file(modules.len() / 2);
        assert!(hidl_compiler::shapes::analyze(one).errors.is_empty());
        time(5, start);
        let start = Instant::now();
        let references: usize = (0..modules.len())
            .map(|i| linked.file(i).references.len())
            .sum();
        time(6, start);
        assert!(references > modules.len());
    }
    let names = [
        "resolve",
        "shapes",
        "isolation",
        "drop",
        "link",
        "one file",
        "each file",
    ];
    for (name, times) in names.into_iter().zip(&mut times) {
        times.sort();
        println!("{name:10} {:?}", times[times.len() / 2]);
    }
}

/// What is known about one file, without the places of the bindings in the resolution.
fn known(res: &Resolution<'_>, file: usize) -> (Vec<String>, Vec<hidl_compiler::Diagnostic>) {
    let place = |slot| {
        let binding = res.binding(slot);
        format!("{} {:?}", binding.name, binding.site)
    };
    let mut names: Vec<_> = res.file_scopes[file]
        .iter()
        .map(|(name, slot)| format!("{name} is {}", place(slot)))
        .collect();
    for r in res.references.iter().filter(|r| r.site.file == file) {
        names.push(format!("{:?} is {:?}", r.site, res.target(r).map(place)));
    }
    let shapes = hidl_compiler::shapes::analyze(res).errors;
    let workers = hidl_compiler::isolation::check(res);
    let all = res.errors.iter().chain(&shapes).chain(&workers);
    let mut errors: Vec<_> = all.filter(|e| e.site.file == file).cloned().collect();
    errors.sort_by_key(|e| (e.site.span.start, e.code));
    errors.dedup();
    (names, errors)
}

fn alone_as_together(files: &[Module<'_>]) -> Vec<&'static str> {
    let package = [package("fighter", FIGHTER, files)];
    let all = resolve_packages_cached(&package, |_| None).unwrap();
    let syntax = all.errors.iter().find(|e| e.code.starts_with('P'));
    assert_eq!(syntax, None);
    let mut linked = Linked::for_editor(&package, |_| None, &[]).unwrap();
    // Twice, so that nothing of one file is left over for the next.
    for i in (0..files.len()).chain(0..files.len()) {
        assert_eq!(
            known(&all, i),
            known(linked.file(i), i),
            "{}",
            files[i].path
        );
    }
    let found = (0..files.len()).flat_map(|i| known(&all, i).1);
    found.map(|e| e.code).collect()
}

#[test]
fn a_file_alone_is_what_the_project_says_about_it() {
    // A chain of members and of bindings through files that `a` does not name.
    let chain = [
        file(
            "a.hor",
            "func look(x: Hero): int { return x.bag.first.secret; }\nlet same = second;\nfunc also(): int { return same.bag.first.secret; }",
        ),
        file("b.hor", "let second = third;"),
        file("c.hor", "class Hero { public: var bag: Bag = null; }"),
        file("d.hor", "let third: Hero = null;"),
        file("e.hor", "class Bag { public: var first: Coin = null; }"),
        file("f.hor", "class Coin { private: var secret: int = 1; }"),
    ];
    let found = alone_as_together(&chain);
    assert_eq!(found, ["R002", "R002"]);

    // A shape in a shape in a shape, where only the innermost is wrong.
    let shapes = [
        file(
            "a.hor",
            "func make() { let x: Outer = { mid: { inner: { count: \"no\" } } }; }",
        ),
        file("b.hor", "struct Outer { mid: Mid }"),
        file("c.hor", "struct Mid { inner: Inner }"),
        file("d.hor", "struct Inner { count: int }"),
    ];
    assert_eq!(alone_as_together(&shapes), ["T010"]);

    // A type in two files, and a circle of values at the top.
    let parts = [
        file(
            "a.hor",
            "partial class Hero { public: var life: int = 3; }\nlet one = two;",
        ),
        file(
            "b.hor",
            "partial class Hero { public: func hit(): int { return life; } }\nlet two = three;",
        ),
        file(
            "c.hor",
            "let three = one;\nfunc strike(h: Hero): int { return h.hit() + h.life; }",
        ),
    ];
    assert!(alone_as_together(&parts).contains(&"R004"));

    // Type aliases, one through a file that `a` doesn't name, one with a type that only its own file knows, and a circle.
    let aliases = [
        file("a.hor", "func first(all: Bag): int { return all[0].count; }\nlet p: Share = 3;\nlet q: Around = 1;"),
        file("b.hor", "type Bag = Entries;\ntype Share = Percent;\ntype Around = Again;"),
        file("c.hor", "private struct Entry { count: int }\ntype Entries = list<Entry>;"),
        file("d.hor", "type Percent = int in 0 to 100;\ntype Again = Around;\nlet other: list<Percent> = [];"),
    ];
    assert_eq!(alone_as_together(&aliases), ["R004", "T010"]);

    // Whoever calls a worker counts for the file of the worker.
    let workers = [
        file("a.hor", "var hits: int = 0;\nfunc count() { hits += 1; }"),
        file("b.hor", "thread func work() { count(); }"),
    ];
    assert!(!alone_as_together(&workers).is_empty());
}

/// Scripts of a game have no package. Those that say the same namespace see
/// each other all the same, in whatever order they come, with the rules of a
/// package.
#[test]
fn scripts_without_a_package_share_their_namespace() {
    let has = file(
        "z/WorldGen.hor",
        "namespace Game;\nstruct Spec { width: int = 16 }\nenum Kind { cave, hill }\nvar LEVELS = 3;\n\
         class Tally { var n: int = 1; public: func next(): int { n += 1; return n; } }\n\
         func wide(s: Spec): int => s.width;\nprivate func mine(): int => 1;",
    );
    let uses = file(
        "Player.hor",
        "namespace Game;\nfunc main(): int {\n    let kind: Kind = Kind.hill;\n\
         wide(Spec { width: 4 }) + LEVELS + Tally().next()\n}",
    );
    let deeper = file(
        "a/Deeper.hor",
        "namespace Game.Caves;\nusing Game;\nfunc cave(): Spec => Spec { width: LEVELS };",
    );
    for files in [[has, uses, deeper], [deeper, uses, has]] {
        let r = hidl_compiler::resolve(&files);
        good(&r);
        assert!(
            compile_resolved(&r, Profile::Dev)
                .unwrap()
                .error()
                .is_none()
        );
    }

    let wrong = |source| codes(&hidl_compiler::resolve(&[has, file("b.hor", source)]));
    assert_eq!(wrong("namespace Game;\nfunc f(): int => mine();"), ["R002"]);
    assert_eq!(
        wrong("namespace Game;\nfunc f(): int => Tally().n;"),
        ["R002"]
    );
    assert_eq!(
        wrong("namespace Game;\nfunc f() { let s = Speck { width: 1 }; }"),
        ["R001"]
    );
    assert_eq!(
        wrong("namespace Other;\nfunc f() { let s = Spec { width: 1 }; }"),
        ["R001"]
    );
    // One without a namespace is on its own.
    assert_eq!(wrong("func f() { let s = Spec { width: 1 }; }"), ["R001"]);
}
