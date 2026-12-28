//! Suggestions in what is worked out while a project is built.
use hidl_services::{
    Analysis,
    analysis::{Position, Severity},
};

const PROJECT: &str = "project {\n    name: \"Try\",\n    options: {\n        /// Report each step.\n        trace: false,\n        \
                       level: 3,\n    },\n}\n";

fn labels(text: &str) -> Vec<String> {
    let caret = text.find('|').expect("a caret");
    let mut analysis = Analysis::new();
    analysis
        .set_file("project.hor", PROJECT.to_owned())
        .unwrap();
    analysis
        .set_file("scripts/a.hor", text.replacen('|', "", 1))
        .unwrap();
    let items = analysis
        .completions("scripts/a.hor", Position::new(0, caret))
        .unwrap();
    for item in &items {
        if item.candidate.label == "trace" {
            assert_eq!(
                item.candidate.documentation.as_deref(),
                Some("Report each step.\n\nDefault: `false`")
            );
        }
    }
    items.into_iter().map(|item| item.candidate.label).collect()
}

#[test]
fn a_guard_offers_what_is_known_while_building() {
    assert_eq!(
        labels("@if(|) func f() { }"),
        ["target", "config", "profile"]
    );
    assert_eq!(labels("@if(pro|) func f() { }")[0], "profile");
    assert_eq!(labels("@if(profile.|) func f() { }"), ["debug"]);
    assert_eq!(labels("@if(target.|) func f() { }"), ["os", "arch"]);
    assert_eq!(
        labels("@if(target.os == |) func f() { }")[..2],
        ["windows", "macos"]
    );
    assert_eq!(labels("@if(target.arch == |) func f() { }")[0], "x86_64");
    assert_eq!(
        labels("@if(profile.debug && config.|) func f() { }"),
        ["trace", "level"]
    );
}

#[test]
fn the_same_names_in_a_script_are_its_own() {
    // Here `target` is a variable like any other.
    let own = labels("func f(target: text) { let a = target.|; }");
    assert!(!own.iter().any(|label| label == "arch"), "{own:?}");
}

/// The codes of what is reported, in a script alone and in one of a project.
fn codes(source: &str) -> [Vec<&'static str>; 2] {
    [false, true].map(|in_project| {
        let mut analysis = Analysis::new();
        if in_project {
            analysis
                .set_file("project.hor", PROJECT.to_owned())
                .unwrap();
        }
        analysis.set_file("a.hor", source.to_owned()).unwrap();
        let found = analysis.diagnostics("a.hor").unwrap();
        found.iter().map(|found| found.code).collect()
    })
}

#[test]
fn both_sides_of_a_condition_are_there() {
    let none: [Vec<&str>; 2] = Default::default();
    let twice = "@if(target.os == \"web\") func a(): int => 1;\n@if(target.os != \"web\") func a(): int => 2;\n\
                 func b(): int => a();";
    assert_eq!(codes(twice), none);
    let members = "class A { public: @if(profile.debug) func a(): int => 1; @if(!profile.debug) func a(): int => 2; }";
    assert_eq!(codes(members), none);
    let wrong = "@if(target.os == \"window\") func a(): int => 1;";
    assert_eq!(codes(wrong), [["C005"], ["C005"]]);
    let twice = "func a(): int => 1; func a(): int => 2;";
    assert_eq!(codes(twice), [["R003"], ["R003"]]);
}

/// What the check of types says about a project with these options. It compiles the scripts as the command line does.
fn types(options: &str, source: &str) -> Vec<(&'static str, String)> {
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&[""]).unwrap();
    let project = format!("project {{ name: \"Try\", namespace: Try, version: 1.0.0, options: {{ {options} }} }}");
    analysis.set_file("project.hor", project).unwrap();
    analysis.set_file("a.hor", source.to_owned()).unwrap();
    analysis.check_types();
    let found = analysis.type_mistakes("a.hor").into_iter();
    found.map(|found| (found.code, found.message)).collect()
}

#[test]
fn the_types_are_looked_at_with_the_options_of_the_project() {
    let script = "namespace Try;
@if(target.os == \"web\") const PLAYERS: int = 2;
@if(target.os != \"web\") const PLAYERS: int = 1;
@if(config.trace) func told(): text => 1;
func main(): int { var sum = PLAYERS; @if(!config.trace) sum += 1; @if(config.trace) sum += 2; sum }";
    assert_eq!(types("trace: false", script), []);
    // What isn't left out is looked at.
    let found = types("trace: true", script);
    assert_eq!(found.iter().map(|(code, _)| *code).collect::<Vec<_>>(), ["T010"], "{found:?}");
    // Without the option only that is told, once for each condition.
    let found = types("other: true", script);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found.iter().all(|(code, said)| *code == "C005" && said.contains("no option 'trace'")), "{found:?}");
}

/// A project gets its own `run` when it is worked on, and another one that uses it gets the plain values.
#[test]
fn a_used_project_has_its_options_without_its_run() {
    let script = "namespace Lib.Items;\n@if(config.trace) func told(): text => 1;\nlet visible = 2;";
    let library = "project { name: \"lib\", namespace: Lib, version: 1.0.0, options: { trace: false }, run: { options: { trace: true } } }";
    let found = |uses: &str| {
        let mut analysis = Analysis::new();
        analysis.set_package_roots(&["tool", "lib"]).unwrap();
        let tool = format!("project {{ name: \"tool\", namespace: Tool, version: 1.0.0{uses} }}");
        analysis.set_file("tool/project.hor", tool).unwrap();
        analysis.set_file("tool/a.hor", "namespace Tool;\nlet size = 1;".to_owned()).unwrap();
        analysis.set_file("lib/project.hor", library.to_owned()).unwrap();
        analysis.set_file("lib/items.hor", script.to_owned()).unwrap();
        analysis.check_types();
        analysis.type_mistakes("lib/items.hor").into_iter().map(|found| found.code).collect::<Vec<_>>()
    };
    assert_eq!(found(""), ["T010"]);
    assert_eq!(found(", dependencies: { lib: 1.0.0 }"), Vec::<&str>::new());
}

/// The editor goes by the project that uses the others, as `hidl check` does.
#[test]
fn a_used_project_has_no_say_in_the_typing() {
    let found = |own: &str, other: &str| {
        let mut analysis = Analysis::new();
        analysis.set_package_roots(&["tool", "lib"]).unwrap();
        let tool = format!("project {{ {own} dependencies: {{ lib: 1.0.0 }} }}");
        analysis.set_file("tool/project.hor", tool).unwrap();
        analysis.set_file("tool/a.hor", "namespace Tool;\nfunc f() { let xs = [1, 2]; xs.push(0.5); }".to_owned()).unwrap();
        analysis.set_file("lib/project.hor", format!("project {{ name: \"lib\", namespace: Lib, version: 1.0.0, {other} }}")).unwrap();
        analysis.set_file("lib/items.hor", "namespace Lib;\npublic let size = 2;".to_owned()).unwrap();
        analysis.check_types();
        analysis.type_mistakes("tool/a.hor").into_iter().map(|found| found.code).collect::<Vec<_>>()
    };
    assert_eq!(found("typing: loose,", "typing: checked,"), Vec::<&str>::new());
    assert_eq!(found("", "typing: loose,"), ["T009"]);
}

/// The editor has them together, and yet each one is as `hidl check` has it by itself, whatever the other one says.
#[test]
fn two_projects_that_are_open_together_are_checked_as_each_one_says() {
    let script = "namespace Game;\nfunc f() { let xs = [1, 2]; xs.push(0.5); }";
    let library = "project { name: \"lib\", namespace: Lib, version: 1.0.0 }";
    for own in ["", "namespace: Game,", "dependencies: { lib: 1.0.0 },"] {
        // Those that use the same library are linked together, so there they need words of their own.
        let space = |dir: &str| if own.contains("lib") { format!("Game{dir}") } else { "Game".into() };
        let mut analysis = Analysis::new();
        analysis.set_package_roots(&["one", "two", "lib"]).unwrap();
        analysis.set_file("lib/project.hor", library.to_owned()).unwrap();
        for (dir, typing) in [("one", ""), ("two", "typing: loose")] {
            analysis.set_file(&format!("{dir}/project.hor"), format!("project {{ name: \"{dir}\", {own} {typing} }}")).unwrap();
            analysis.set_file(&format!("{dir}/a.hor"), script.replace("Game", &space(dir))).unwrap();
        }
        analysis.check_types();
        let found = |path: &str| analysis.type_mistakes(path).into_iter().map(|found| found.code).collect::<Vec<_>>();
        assert_eq!(found("one/a.hor"), ["T009"], "{own}");
        assert_eq!(found("two/a.hor"), Vec::<&str>::new(), "{own}");
        for path in ["one/a.hor", "two/a.hor"] {
            let names: Vec<_> = analysis.diagnostics(path).unwrap().iter().filter(|d| d.code.starts_with('R')).collect();
            assert!(names.is_empty(), "{own} {path} {names:?}");
        }
    }
}

/// Two copies of an extension both use the library of Hex, and two projects without a name are two all the same.
#[test]
fn what_two_projects_have_in_common_does_not_join_them() {
    for own in ["name: \"todo\", namespace: Todo, version: 1.0.0, extension: { about: \"All.\" }", ""] {
        let mut analysis = Analysis::new();
        analysis.set_package_roots(&["one", "two"]).unwrap();
        for dir in ["one", "two"] {
            analysis.set_file(&format!("{dir}/project.hor"), format!("project {{ {own} }}")).unwrap();
            let script = "namespace Todo;\nfunc f() { let xs = [1, 2]; xs.push(0.5); }";
            analysis.set_file(&format!("{dir}/a.hor"), script.to_owned()).unwrap();
        }
        analysis.check_types();
        for path in ["one/a.hor", "two/a.hor"] {
            let found: Vec<_> = analysis.type_mistakes(path).into_iter().map(|found| found.code).collect();
            assert_eq!(found, ["T009"], "{own} {path}");
            let names: Vec<_> = analysis.diagnostics(path).unwrap().iter().filter(|d| d.code.starts_with('R')).collect();
            assert!(names.is_empty(), "{own} {path} {names:?}");
        }
    }
}

/// While a name is missing in one project, what was found in the others goes on being new.
#[test]
fn a_missing_name_holds_up_only_its_own_project() {
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&["one", "two"]).unwrap();
    let bad = "namespace Game;\nfunc f() { let xs = [1, 2]; xs.push(0.5); }";
    for dir in ["one", "two"] {
        analysis.set_file(&format!("{dir}/project.hor"), format!("project {{ name: \"{dir}\" }}")).unwrap();
        analysis.set_file(&format!("{dir}/a.hor"), bad.to_owned()).unwrap();
    }
    analysis.set_file("two/b.hor", "namespace Game;\nlet n = 1;".to_owned()).unwrap();
    analysis.check_types();
    analysis.set_file("one/a.hor", bad.replace("0.5", "3")).unwrap();
    analysis.set_file("two/b.hor", "namespace Game;\nlet n = missing;".to_owned()).unwrap();
    analysis.check_types();
    let found = |path: &str| analysis.type_mistakes(path).into_iter().map(|found| found.code).collect::<Vec<_>>();
    assert_eq!(found("one/a.hor"), Vec::<&str>::new());
    assert_eq!(found("two/a.hor"), ["T009"]);
}

/// One script without its `;` hid the wrong types of all others, and nothing said that they weren't checked.
#[test]
fn a_script_that_was_not_checked_says_which_one_is_in_the_way() {
    let bad = "namespace Game;\nfunc f() { let xs = [1, 2]; xs.push(0.5); }";
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&[""]).unwrap();
    analysis.set_file("project.hor", "project { name: \"game\" }".to_owned()).unwrap();
    analysis.set_file("scripts/a.hor", "namespace Game;\nfunc g() {}".to_owned()).unwrap();
    analysis.set_file("scripts/b.hor", "namespace Game;\nlet n = 1".to_owned()).unwrap();
    let found = |analysis: &mut Analysis, path: &str| {
        analysis.check_types();
        analysis.type_mistakes(path).into_iter().map(|found| (found.code, found.severity, found.message)).collect::<Vec<_>>()
    };
    let says = ("T026", Severity::Info, "Types aren't checked until scripts/b.hor can be read".to_owned());
    assert_eq!(found(&mut analysis, "scripts/a.hor"), [says.clone()]);
    // The one in the way has a message of its own already.
    assert_eq!(found(&mut analysis, "scripts/b.hor"), []);
    assert!(analysis.diagnostics("scripts/b.hor").unwrap().iter().any(|found| found.code == "P002"));

    // It goes with the first check that reads all of them, and what that has found stays when one can't be read again.
    analysis.set_file("scripts/a.hor", bad.to_owned()).unwrap();
    analysis.set_file("scripts/b.hor", "namespace Game;\nlet n = 1;".to_owned()).unwrap();
    let codes = |found: Vec<(&'static str, Severity, String)>| found.into_iter().map(|(code, ..)| code).collect::<Vec<_>>();
    assert_eq!(codes(found(&mut analysis, "scripts/a.hor")), ["T009"]);
    analysis.set_file("scripts/b.hor", "namespace Game;\nlet n = 1".to_owned()).unwrap();
    assert_eq!(codes(found(&mut analysis, "scripts/a.hor")), ["T009", "T026"]);
    analysis.set_file("scripts/c.hor", "namespace Game;\nlet m = ".to_owned()).unwrap();
    assert!(found(&mut analysis, "scripts/a.hor")[1].2.contains("scripts/b.hor and one more file"));
}
