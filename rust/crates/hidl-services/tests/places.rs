//! What a script is offered where only certain things fit: a type, a case of an enum, a class to build on, the names of
//! another file.
use hidl_services::{Analysis, analysis::Position};

const HEAD: &str = "namespace Try;
enum Mood { Calm, Angry }
interface Loud { func shout(): text; }
struct Item { title: text, mood: Mood = Calm }
class Bag { public: var mood: Mood = Calm; }
func feel(mood: Mood, times: int = 1): Mood { return mood; }
";

/// The labels at the `|` of `line`, which stands behind [`HEAD`].
fn offers(line: &str) -> Vec<String> {
    let mut app = Analysis::new();
    app.set_file("tools/shapes.hor", "/// Round.\nclass Ball { }\nprivate func secret() { }\nfunc roll(ball: Ball) { }\n").unwrap();
    let whole = format!("{HEAD}{line}\n");
    let caret = whole.find('|').unwrap();
    let row = whole[..caret].matches('\n').count();
    let column = caret - whole[..caret].rfind('\n').unwrap() - 1;
    app.set_file("main.hor", whole.replacen('|', "", 1)).unwrap();
    let found = app.completions("main.hor", Position::new(row, column)).unwrap();
    found.into_iter().map(|item| item.candidate.label).collect()
}

#[test]
fn the_cases_of_an_enum_come_first_wherever_one_is_wanted() {
    for line in [
        "func main() { let mood: Mood = |; }",
        "func main() { let mood = Mood.Calm; if (mood == |) { } }",
        "func main() { let bag = Bag(); if (bag.mood != |) { } }",
        "func main() { var mood: Mood = Calm; mood = |; }",
        "func main() { let bag = Bag(); bag.mood = |; }",
        "func main() { let moods: list<Mood> = [|]; }",
        "func main() { let item = Item { title: \"a\", mood: | }; }",
        "func now(): Mood { return |; }",
    ] {
        let found = offers(line);
        assert!(found[..3].contains(&"Calm".to_owned()) && found[..3].contains(&"Angry".to_owned()), "{line}: {found:?}");
    }
    // The name of the parameter may stand before them.
    let found = offers("func main() { feel(|); }");
    assert!(found[..4].contains(&"Calm".to_owned()), "{found:?}");
    assert!(!offers("func main() { feel(Calm, |); }").contains(&"Calm".to_owned()));
}

/// An editor puts the first one in for a dot, so `at: red.` must find `red` there and not `ReflectionProbe3D`.
#[test]
fn behind_the_name_of_an_argument_stands_a_value() {
    let first = |line: &str| offers(line).into_iter().next().unwrap_or_default();
    assert_eq!(first("func main() { let red = Calm; feel(mood: red|); }"), "red");
    assert_eq!(first("func main() { let red = Calm; feel(\n    mood: red|\n); }"), "red");
    assert_eq!(first("func main() { let bag = Bag(); let red = Calm; bag.keep(times: 1, mood: red|); }"), "red");
    let found = offers("func main() { feel(mood: |); }");
    assert!(found[..3].contains(&"Calm".to_owned()), "{found:?}");
    assert!(!found.contains(&"times:".to_owned()), "{found:?}");
    // The parameters of what is declared have types, and those of a lambda too.
    for line in [
        "func other(mood: Moo|) { }",
        "func other(mood: Mood, times: Moo|) { }",
        "class Box { public: func put(mood: Moo|) { } }",
        "class Box(mood: Moo|) { }",
        "class Box { event changed(mood: Moo|); }",
        "union Step { rest, feel(mood: Moo|) }",
        "func main() { let of = (mood: Moo|) => 1; }",
        "func main() { feel((mood: Moo|) => 1); }",
    ] {
        assert_eq!(first(line), "Mood", "{line}");
        assert!(!offers(line).contains(&"Calm".to_owned()), "{line}");
    }
}

/// An editor shows this list by itself, so the Enter key must not take what nobody asked for.
#[test]
fn a_bracket_shows_names_only_where_nothing_else_fits() {
    let mut app = hidl_services::Analysis::new();
    let project = "project { name: \"Try\", namespace: Try, version: 1.0.0, tags: [enemy], actions: { hop: [J] } }";
    for (path, text) in [
        ("project.hor", project),
        ("prefabs/bolt.prefab.hor", "prefab 2d\nentity Bolt { }\n"),
        ("scenes/cave.scene.hor", "scene 2d\n"),
    ] {
        app.set_file(path, text.to_owned()).unwrap();
    }
    let mut shown = |line: &str| {
        let whole = format!(
            "enum Mood {{ Calm, Angry }}\nfunc feel(mood: Mood, times: int = 1) {{ }}\n\
             behaviour A for prefabs.bolt {{\n    var mood: Mood = Mood.Calm;\n    on fixed_tick(dt) {{\n{line}\n    }}\n}}\n"
        );
        let column = line.find('|').unwrap();
        app.set_file("a.hor", whole.replacen('|', "", 1)).unwrap();
        let found = app.names_that_fit("a.hor", Position::new(5, column)).unwrap();
        found.into_iter().map(|item| item.candidate.label).collect::<Vec<_>>()
    };
    assert_eq!(shown("input.pressed(|);")[0], "hop");
    assert_eq!(shown("world.query(|);")[0], "enemy");
    assert_eq!(shown("spawn(|);"), ["prefabs.bolt"]);
    assert_eq!(shown("change_scene(|);"), ["scenes.cave"]);
    // `Calm` stands in this script already.
    assert_eq!(shown("feel(|);"), ["Calm", "Angry"]);
    assert_eq!(shown("mood = |;"), ["Calm", "Angry"]);
    for line in ["feel(Calm, |);", "abs(|);", "let a = (|);", "if (|) { }"] {
        assert_eq!(shown(line), Vec::<String>::new(), "{line}");
    }
}

#[test]
fn what_a_try_goes_on_with_is_offered_behind_its_first_side() {
    let has = |line: &str, words: [&str; 2]| {
        let found = offers(line);
        words.map(|word| found.iter().any(|label| label == word))
    };
    let both = ["else", "catch"];
    assert_eq!(has("func main() { try { feel(Calm); } | }", both), [true, true]);
    assert_eq!(has("func main() { let mood = try feel(Calm) |; }", both), [true, true]);
    assert_eq!(has("func main() { if true { } | }", both), [true, false]);
    assert_eq!(has("func main() { if (true) { } | }", both), [true, false]);
    assert_eq!(has("func main() { if true { } else if feel(Calm) == Calm { } | }", both), [true, false]);
    assert_eq!(has("func main() { try { feel(Calm); } catch (error) { feel(Calm); } | }", both), [false, false]);
    assert_eq!(has("func main() { for mood in [Calm] { } | }", both), [false, false]);
    assert_eq!(has("func main() { try | }", both), [false, false]);
    assert_eq!(has("func main() { | }", ["try", "throw"]), [true, true]);
    assert_eq!(has("func main() { try { | } }", ["let", "throw"]), [true, true]);
    assert_eq!(offers("func main() { try { feel(Calm); } catch (|) { } }"), [""; 0]);
    assert_eq!(offers("func main() { try { feel(Calm); } catch (error) { error.| } }"), ["code", "file", "line", "message"]);
    // The name is there in what stands behind it, and nowhere else.
    for (line, is_there) in [
        ("func main() { try { feel(Calm); } catch (error) { println(|); } }", true),
        ("func main() { println(try feel(Calm) catch (error) |); }", true),
        ("func main() { try { feel(|); } catch (error) { feel(Calm); } }", false),
        ("func main() { try { feel(Calm); } catch (error) { feel(Calm); } println(|); }", false),
    ] {
        assert_eq!(has(line, ["error", "main"]), [is_there, true], "{line}");
    }
    // Both sides have the type that is wanted.
    let found = offers("func main() { let mood: Mood = try feel(Calm) catch (error) |; }");
    assert!(found[..3].contains(&"Calm".to_owned()), "{found:?}");
}

#[test]
fn a_type_is_offered_where_one_stands_and_nothing_else() {
    for line in ["func main() { let a = 3 as |; }", "func go(a: |) { }", "func main() { let a: |; }", "func go(): | { }"] {
        let found = offers(line);
        for ty in ["int", "float", "vec2", "vec3", "duration", "angle", "color", "Mood", "Item", "Bag"] {
            assert!(found.iter().any(|name| name == ty), "no {ty} at {line}: {found:?}");
        }
        for other in ["abs", "feel", "if", "a:", "s", "px", "Sprite2D"] {
            assert!(!found.iter().any(|name| name == other), "{other} at {line}");
        }
    }
    // Ball stands in another file, and choosing it brings it in.
    assert_eq!(offers("func go(x: dynamic): bool { return x is |; }"), ["Bag", "Ball"]);
    for line in ["class Sack : | { }", "class Sack(big: bool = false) : | { }", "class Sack : Bag, | { }"] {
        let mut found = offers(line);
        found.retain(|name| name != "Sack");
        found.sort();
        assert_eq!(found, ["Bag", "Ball", "Loud"], "{line}");
    }
}

#[test]
fn an_import_offers_the_files_and_what_they_have() {
    let import = |line: &str| {
        let mut app = Analysis::new();
        app.set_file("tools/shapes.hor", "/// Round.\nclass Ball { }\nprivate func secret() { }\nfunc roll(ball: Ball) { }\n").unwrap();
        app.set_file("game/other.hor", "let speed = 1;\n").unwrap();
        app.set_file("game/a.scene.hor", "scene 2d\n").unwrap();
        let column = line.find('|').unwrap();
        app.set_file("game/main.hor", line.replacen('|', "", 1)).unwrap();
        let found = app.completions("game/main.hor", Position::new(0, column)).unwrap();
        found.into_iter().map(|item| item.candidate.label).collect::<Vec<_>>()
    };
    assert_eq!(import("import { | } from \"../tools/shapes.hor\";"), ["Ball", "roll"]);
    assert_eq!(import("import { Ball, | } from \"../tools/shapes.hor\";"), ["roll"]);
    assert_eq!(import("import { Ball } from \"|\";"), ["other.hor", "../tools/shapes.hor"]);
}

#[test]
fn an_annotation_that_is_offered_is_one_the_check_knows() {
    let found = offers("@|\nfunc go() { }");
    assert!(found.iter().any(|name| name == "range") && found.iter().any(|name| name == "if"), "{found:?}");
    for name in found {
        let ast = hidl_syntax::parse(&format!("@{name}\nfunc go() {{ }}"), Default::default()).ast;
        let said = hidl_compiler::inspector::check(&ast, &Default::default());
        assert!(!said.iter().any(|finding| finding.message.starts_with("There is no")), "{name}: {said:?}");
    }
}
