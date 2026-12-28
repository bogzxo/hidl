//! Extensions of Hex: what their `project.hor` says, and the functions they have under `hex`.
use hidl_compiler::{
    Module,
    bytecode::compile_resolved,
    Profile,
    packages::{
        Package,
        extension::{self, SettingKind},
        parse_manifest, resolve_packages,
    },
};

fn manifest(extension: &str) -> String {
    format!("project {{\n    name: \"todo\",\n    namespace: Todo,\n    version: 1.0.0,\n    typing: strict,\n    extension: {extension},\n}}\n")
}

/// What is wrong in a script of an extension, or its program.
fn errors(script: &str) -> Vec<String> {
    let manifest = manifest(
        "{ about: \"Finds them.\", settings: { tags: { default: \"TODO\" }, most: { default: 5, least: 1, most: 9 } } }",
    );
    let settings = extension::settings_script(&manifest).expect("it has settings");
    let other = "namespace Todo;\n@command(\"Taken\")\nfunc taken() {}\n";
    let modules = [
        Module { path: "a.hor", source: other },
        Module { path: "main.hor", source: script },
        Module { path: extension::SETTINGS_FILE, source: &settings },
    ];
    let packages = [Package { manifest: Module { path: "project.hor", source: &manifest }, modules: &modules }];
    let resolution = resolve_packages(&packages).unwrap();
    if resolution.errors.is_empty() {
        return compile_resolved(&resolution, Profile::Dev).err().map(|error| error.lines(&resolution)).unwrap_or_default();
    }
    let with_hint = |error: &hidl_compiler::Diagnostic| match &error.suggestion {
        Some(name) => format!("{} Did you mean '{name}'?", error.message),
        None => error.message.clone(),
    };
    resolution.errors.iter().map(with_hint).collect()
}

#[test]
fn the_word_extension_may_stand_in_quotes() {
    let quoted = manifest("{ about: \"Finds them.\" }").replace("extension:", "\"extension\":");
    assert!(extension::is_one(&quoted) && !extension::is_one("project { name: \"extension\" }"));
    let modules = [Module { path: "main.hor", source: "namespace Todo;\nfunc main() { hex.say(\"Here.\"); }\n" }];
    let packages = [Package { manifest: Module { path: "project.hor", source: &quoted }, modules: &modules }];
    let resolution = resolve_packages(&packages).unwrap();
    assert!(resolution.errors.is_empty(), "{:?}", resolution.errors);
    let program = compile_resolved(&resolution, Profile::Dev).unwrap();
    assert!(program.error().is_none(), "{:?}", program.error());
}

#[test]
fn an_extension_has_the_functions_of_hex() {
    let script = "namespace Todo;

func keep_up(file: text) {
    let found: list<hex.Problem> = [];
    for at, line in hex.lines() ?? [] {
        if core.text.starts_with(line, \"TODO\") { found.push({ message: line, line: at + 1, severity: hex.Severity.warning }); }
    }
    hex.problems(file, found);
}

@command(\"Go to TODO\", shortcut: \"Ctrl+Alt+T\")
func pick() {
    let picked = await hex.menu([\"One\", \"Two\"], about: [\"first\", hex.indent()]);
    if picked == null { return; }
    hex.select({ line: picked + 1, column: 1 });
}

func main() {
    hex.on_save(keep_up);
    hex.on_change((file) => { keep_up(file); });
    hex.on_tab(() => hex.selection() != null);
    hex.every(60s, () => { hex.title_note(hex.version() + hex.kept_folder()); });
    let most: int = settings.most;
    if settings.tags.length > most { hex.set_setting(\"tags\", \"\"); }
}
";
    assert_eq!(errors(script), [""; 0]);
}

#[test]
fn what_is_wrong_with_a_call_of_hex_is_told() {
    let of = |line: &str| {
        let found = errors(&format!("namespace Todo;\nfunc main() {{ {line} }}\n"));
        assert_eq!(found.len(), 1, "{line} {found:?}");
        found[0].clone()
    };
    assert!(of("hex.sya(\"a\");").ends_with("Did you mean 'say'?"));
    assert!(of("hex.say(5);").contains("text"));
    assert!(of("hex.set_setting(\"tasg\", 5);").contains("Setting 'tasg' not found"));
    assert!(of("hex.set_setting(\"tasg\", 5);").contains("'tags'"));
    assert!(of("println(settings.tasg);").contains("tasg"));
    assert!(of("let most: text = settings.most;").contains("text"));
}

#[test]
fn a_project_that_is_no_extension_has_nothing_of_hex() {
    let modules = [Module { path: "main.hor", source: "namespace Game;\nfunc main() { hex.say(\"a\"); }\n" }];
    let manifest = Module { path: "project.hor", source: "project { name: \"game\", namespace: Game, version: 1.0.0 }" };
    let resolution = resolve_packages(&[Package { manifest, modules: &modules }]).unwrap();
    assert_eq!(resolution.files.len(), 1);
    assert_eq!(resolution.errors.len(), 1);
    assert!(resolution.errors[0].message.contains("'hex'"));
}

#[test]
fn settings_are_read_with_their_kinds() {
    let text = manifest(
        "{
        about: \"All of them.\",
        settings: {
            check_on_save: { title: \"Check\", about: \"Always.\", default: true },
            trailing_commas: { default: false },
            file: { kind: path, default: \"\" },
            indent: { default: 4, least: 0, most: 8, step: 1 },
            effort: { default: \"\", choices: { \"\": { title: \"Default\" }, low: {}, high: { about: \"Slow.\" } } },
        },
    }",
    );
    let read = extension::read(Module { path: "project.hor", source: &text }).unwrap().expect("an extension");
    let titles: Vec<_> = read.settings.iter().map(|setting| (setting.name.as_str(), setting.title.as_str())).collect();
    let wanted = [("check_on_save", "Check"), ("trailing_commas", "Trailing commas"), ("file", "File"), ("indent", "Indent"), ("effort", "Effort")];
    assert_eq!(titles, wanted);
    assert_eq!(read.settings[0].kind, SettingKind::Flag(true));
    assert_eq!(read.settings[2].kind, SettingKind::Path(String::new()));
    let number = SettingKind::Number { default: 4.0, least: Some(0.0), most: Some(8.0), step: Some(1.0), is_whole: true };
    assert_eq!(read.settings[3].kind, number);
    let SettingKind::Choice { default, choices } = &read.settings[4].kind else { panic!() };
    let choices: Vec<_> = choices.iter().map(|choice| (&*choice.value, &*choice.title, &*choice.about)).collect();
    assert_eq!((default.as_str(), &choices[..]), ("", &[("", "Default", ""), ("low", "Low", ""), ("high", "High", "Slow.")][..]));
}

#[test]
fn a_wrong_setting_is_told_at_its_place() {
    for (extension, place, says) in [
        ("{ }", "{ }", "requires 'about'"),
        ("5", "5", "must be a block"),
        ("{ about: 5 }", "5", "must be text"),
        ("{ about: \"\", setings: {} }", "setings", "Did you mean 'settings'?"),
        ("{ about: \"\", settings: { a: 5 } }", "5", "A setting must be a block: `"),
        ("{ about: \"\", settings: { a: { title: \"A\" } } }", "{ title: \"A\" }", "requires 'default'"),
        ("{ about: \"\", settings: { a: { default: null } } }", "null", "must be text, a number"),
        ("{ about: \"\", settings: { \"a b\": { default: 9 } } }", "\"a b\"", "The name of a setting must be a single word such as"),
        ("{ about: \"\", settings: { a: { default: 9, most: 8 } } }", "9", "'default' must be between 'least' and 'most'"),
        ("{ about: \"\", settings: { a: { default: true, most: 8 } } }", "8", "has no effect"),
        ("{ about: \"\", settings: { a: { default: \"\", kind: flag } } }", "flag", "`path`"),
        ("{ about: \"\", settings: { a: { default: \"x\", choices: { y: {} } } } }", "\"x\"", "'x' isn't in 'choices'"),
    ] {
        let text = manifest(extension);
        let wrong = parse_manifest(Module { path: "project.hor", source: &text }).expect_err(extension);
        assert_eq!(&text[wrong.start..wrong.end], place, "{extension} {}", wrong.message);
        assert!(wrong.message.contains(says), "{extension} {}", wrong.message);
    }
}

#[test]
fn commands_are_known_without_running_anything() {
    let first = "namespace Todo;

@command(\"Go to one\", shortcut: \"Ctrl+Alt+T\")
func go() {}

@command(\"Count\")
func count() { println(1); }
";
    let more = Module { path: "more.hor", source: "namespace Todo.More;\n@command(\"More\")\nfunc more() {}\n" };
    let found = extension::commands("Todo", &[Module { path: "main.hor", source: first }, more]).unwrap();
    let found: Vec<_> = found.iter().map(|one| (&*one.title, one.shortcut.as_deref(), &*one.function)).collect();
    assert_eq!(found, [("Go to one", Some("Ctrl+Alt+T"), "Todo.go"), ("Count", None, "Todo.count"), ("More", None, "Todo.More.more")]);
    assert_eq!(errors(first), [""; 0]);

    let twice = extension::commands("Todo", &[more, Module { path: "again.hor", ..more }]).unwrap_err();
    assert_eq!((&*twice.path, &*twice.message), ("again.hor", "Duplicate command 'More'"));
}

#[test]
fn a_command_that_cant_work_is_told() {
    let form = "`@command` requires a title and an optional shortcut:";
    for (script, says) in [
        ("@command(\"A\") func a(file: text) {}", "'a' is a command and can't have parameters or a return value"),
        ("@command(\"A\") func a(): int => 5;", "'a' is a command and can't have parameters or a return value"),
        ("@command func a() {}", form),
        ("@command(\"\") func a() {}", form),
        ("@command(\"A\", keys: \"Ctrl+A\") func a() {}", form),
        ("@command(\"A\") let a = 5;", "must be before a function"),
        ("@command(\"A\") func a() {}\n@command(\"A\") func b() {}", "Duplicate command 'A'"),
        ("@command(\"Taken\") func a() {}", "Duplicate command 'Taken'"),
        ("class B { @command(\"A\") func a() {} }", "A command must be a top-level function"),
    ] {
        let found = errors(&format!("namespace Todo;\n{script}\n"));
        assert!(found.len() == 1 && found[0].contains(says), "{script} {found:?}");
    }
    let modules = [Module { path: "main.hor", source: "namespace Game;\n@command(\"A\") func a() {}\n" }];
    let manifest = Module { path: "project.hor", source: "project { name: \"game\", namespace: Game, version: 1.0.0 }" };
    let errors = resolve_packages(&[Package { manifest, modules: &modules }]).unwrap().errors;
    assert!(errors.len() == 1 && errors[0].message.contains("`@command` requires a Hex extension (`extension` in project.hor)"), "{errors:?}");
}
