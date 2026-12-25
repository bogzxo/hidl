//! What the list has behind the name of a namespace, of the own package and of one that it uses.
use hidl_services::{
    Analysis,
    analysis::{Completion, CompletionKind, Position},
};

const TOOLS: &str = "namespace Tools;
/// A place in a text.
public struct Spot { line: int, column: int }
/// Says a text at the bottom.
public func say(message: text, loud: bool = false) { }
public func caret(): Spot? { return null; }
internal func inside() { }
private func alone() { }
";

/// The list where `|` stands in a script of a package that uses `Tools` and has a namespace of its own besides.
fn list(script: &str) -> (Analysis, Vec<Completion>, Position) {
    let caret = script.find('|').expect("a caret");
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&["tools", "game", "other"]).unwrap();
    for (path, text) in [
        ("tools/project.hor", "project { name: \"tools\", namespace: Tools, version: 1.0.0 }"),
        ("tools/main.hor", TOOLS),
        ("tools/deep.hor", "namespace Tools.Deep;\npublic let depth = 3;\n"),
        ("other/project.hor", "project { name: \"other\", namespace: Other, version: 1.0.0 }"),
        ("other/main.hor", "namespace Other;\npublic func far() { }\n"),
        (
            "game/project.hor",
            "project { name: \"game\", namespace: Game, version: 1.0.0, dependencies: { tools: 1.0.0 } }",
        ),
        ("game/items.hor", "namespace Game.Items;\ninternal func count(): int { return 1; }\nprivate let own = 1;\n"),
        ("game/main.hor", &script.replacen('|', "", 1)),
    ] {
        analysis.set_file(path, text.to_owned()).unwrap();
    }
    let before = &script[..caret];
    let line = before.matches('\n').count();
    let place = Position::new(line, caret - before.rfind('\n').map_or(0, |at| at + 1));
    let items = analysis.completions("game/main.hor", place).unwrap();
    (analysis, items, place)
}

fn labels(script: &str) -> Vec<String> {
    let mut labels: Vec<_> = list(script).1.into_iter().map(|item| item.candidate.label).collect();
    labels.sort();
    labels
}

#[test]
fn a_namespace_has_what_its_files_declare_for_others() {
    assert_eq!(labels("namespace Game;\nfunc f() { Tools.| }\n"), ["Deep", "Spot", "caret", "say"]);
    assert_eq!(labels("namespace Game;\nfunc f() { Tools.Deep.| }\n"), ["depth"]);
    // Without a comma or a semicolon after it, and in front of more.
    assert_eq!(labels("namespace Game;\nfunc f() {\n    Tools.sa|\n    let a = 1;\n}\n"), ["say"]);
    // Its own package shows what is `internal`, and nobody shows what is `private` in another file.
    assert_eq!(labels("namespace Game;\nfunc f() { Game.Items.| }\n"), ["count"]);
    assert_eq!(labels("namespace Game;\nfunc f() { Game.| }\n"), ["Items", "f"]);
    // `dependencies` doesn't name it.
    assert_eq!(labels("namespace Game;\nfunc f() { Other.| }\n"), [""; 0]);
}

#[test]
fn what_comes_out_of_a_namespace_has_its_members() {
    assert_eq!(labels("namespace Game;\nfunc f() { Tools.caret()?.| }\n"), ["column", "line"]);
    assert_eq!(labels("namespace Game;\nfunc f() { let at = Tools.caret(); if at != null { at.| } }\n"), ["column", "line"]);
}

/// Each of these names the next ones through its namespace, so to look at all of them for each would never end.
#[test]
fn constants_that_name_each_other_are_quick() {
    let many: String = (0..60).map(|at| format!("const N{at}: int = Game.N{} + Game.N{};\n", (at + 1) % 60, (at + 2) % 60)).collect();
    let many = many.replace(": int", "");
    let time = |constants: &str, members: &[&str]| {
        let begun = std::time::Instant::now();
        assert_eq!(labels(&format!("namespace Game;\n{constants}func f() {{ Game.N7.| }}\n")), members);
        begun.elapsed()
    };
    // Beside other work everything takes longer. Looking at every name again in each step would take millions.
    let few = time("const N7 = 1 + 1;\n", &["fixed"]);
    let all = time(&many, &[]);
    assert!(all < few * 3 + std::time::Duration::from_secs(1), "{all:?} where one of them takes {few:?}");
}

#[test]
fn a_namespace_is_in_the_list_itself() {
    let (_, items, _) = list("namespace Game;\nfunc f() { Too| }\n");
    let tools = items.iter().find(|item| item.candidate.label == "Tools").expect("the namespace");
    assert_eq!(tools.candidate.kind, CompletionKind::Module);
    assert!(!labels("namespace Game;\nfunc f() { Oth| }\n").contains(&"Other".to_owned()));
}

#[test]
fn a_type_and_a_using_take_their_part_of_it() {
    assert_eq!(labels("namespace Game;\nfunc f(at: Tools.|) { }\n"), ["Deep", "Spot"]);
    assert_eq!(labels("namespace Game;\nlet all: list<Tools.|> = [];\n"), ["Deep", "Spot"]);
    assert_eq!(labels("namespace Game;\nusing |;\n"), ["Game", "Tools"]);
    assert_eq!(labels("namespace Game;\nusing Tools.|;\n"), ["Deep"]);
    assert_eq!(labels("namespace Game;\nusing Tools.{sp|};\n"), ["Spot"]);
}

#[test]
fn a_function_of_a_namespace_says_what_it_takes() {
    let (analysis, items, place) = list("namespace Game;\nfunc f() { Tools.say(|\"\") }\n");
    let help = analysis.signature_help("game/main.hor", place).unwrap().expect("what it takes");
    assert!(help.signatures[0].label.contains("message: text, loud: bool = false"), "{:?}", help.signatures[0].label);
    assert_eq!(help.signatures[0].documentation.as_deref(), Some("Says a text at the bottom."));
    drop(items);
}

#[test]
fn a_function_that_is_given_knows_what_it_gets() {
    let script = |given: &str| {
        let declared = "func each(run: func(Tools.Spot, text)) { }\nfunc once(run: func(Tools.Spot)) { }";
        format!("namespace Game;\n{declared}\nfunc f() {{ {given} }}\n")
    };
    assert_eq!(labels(&script("each((at, name) => { at.| });")), ["column", "line"]);
    assert_eq!(labels(&script("once(at => at.|);")), ["column", "line"]);
    assert!(labels(&script("each((at, name) => { name.| });")).contains(&"length".to_owned()));
}

/// A check of a whole project asks about every script. It gets the same answers when all of them are found out together,
/// and none of the scripts is linked with all others for itself then.
#[test]
fn all_scripts_at_once_are_told_the_same() {
    all_at_once(None);
    // With a worker every script is linked with all others.
    all_at_once(Some(("game/scripts/Worker.hor", "namespace Game.Work;\nthread func work(n: int): int { return n; }\n")));
}

fn all_at_once(worker: Option<(&str, &str)>) {
    let files = [
        ("tools/project.hor", "project { name: \"tools\", namespace: Tools, version: 1.0.0 }"),
        ("tools/sounds.hor", "namespace Tools;\npublic func play_sound(path: text) { println(path); }\n"),
        (
            "game/project.hor",
            "project { name: \"game\", namespace: Game, version: 1.0.0, typing: strict, dependencies: { tools: 1.0.0 } }",
        ),
        ("game/scenes/Main.scene.hor", "scene 2d\nentity Hero { Walker walker {}, Talker talker {}, Singer singer {} }\n"),
        // Its own function, the one of another package, and the one of the engine, which looks for the file.
        ("game/scripts/Walker.hor", "namespace Game;\nusing Game.Steps;\nbehaviour Walker { on ready { play_sound(\"no.wav\"); } }\n"),
        ("game/scripts/Steps.hor", "namespace Game.Steps;\ninternal func play_sound(path: text) { println(path); }\n"),
        ("game/scripts/Talker.hor", "namespace Game.Talk;\nusing Tools;\nbehaviour Talker { on ready { play_sound(\"no.wav\"); } }\n"),
        ("game/scripts/Singer.hor", "namespace Game;\nbehaviour Singer { on ready { play_sound(\"no.wav\"); unknown(); } }\n"),
    ];
    let files: Vec<_> = files.into_iter().chain(worker).collect();
    let mut analysis = Analysis::new();
    analysis.set_package_roots(&["tools", "game"]).unwrap();
    for &(path, text) in &files {
        analysis.set_file(path, text).unwrap();
    }
    // Whoever has told of no asset yet hears of none that is missing.
    analysis.set_asset_file("game/assets/other.wav", true).unwrap();
    let told = |analysis: &Analysis| {
        let told = files.iter().map(|&(path, _)| {
            let findings = analysis.findings_3d(path, true).unwrap();
            (path, format!("{findings:?}"), format!("{:?}", analysis.diagnostics(path).unwrap()))
        });
        told.collect::<Vec<_>>()
    };
    let one_by_one = told(&analysis);
    let (_, findings, diagnostics) = &one_by_one[7];
    assert!(findings.contains("no.wav") && diagnostics.contains("unknown"), "{findings} {diagnostics}");
    assert!([4, 6].iter().all(|&at| one_by_one[at].1 == "[]"), "{one_by_one:?}");

    let scripts = || files.iter().map(|(path, _)| *path).filter(|path| path.contains("/scripts/") || path.ends_with("sounds.hor"));
    let linked = |analysis: &Analysis| scripts().map(|path| analysis.counts(path).resolve).sum::<u64>();
    let before = linked(&analysis);
    assert!(before >= 5);
    analysis.set_all_at_once(true);
    let at_once = told(&analysis);
    for (at_once, one) in at_once.iter().zip(&one_by_one) {
        assert_eq!(at_once.1, one.1, "{}", one.0);
        // A mistake anywhere in what was linked together silences some of the other checks.
        assert!(worker.is_some() || at_once.2 == one.2, "{}: {} {}", one.0, at_once.2, one.2);
    }
    assert_eq!(linked(&analysis), before);

    // The same on several threads, in the order they were asked for. Enough files for more than one thread.
    let asked: Vec<_> = files.iter().cycle().take(files.len() * 8).map(|(path, _)| (*path, true)).collect();
    let together = analysis.findings_3d_of(&asked).unwrap();
    assert_eq!(together.len(), asked.len());
    for (found, one) in together.iter().zip(one_by_one.iter().cycle()) {
        assert_eq!(format!("{found:?}"), one.1, "{}", one.0);
    }
}
