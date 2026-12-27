//! Type aliases in an editor: they are offered where a type stands, lead to where they are written, and what is declared with
//! one has the members and the range of what it stands for.
use hidl_services::{
    Analysis,
    analysis::{CompletionKind, Position, SEMANTIC_TOKEN_TYPES, Severity},
};

const TYPES: &str = "namespace Game;
/// How much of it is there.
type Percent = int in 0 to 100;
type Foe = Enemy;
type Foes = list<Foe>;
class Enemy {
public:
    var life: int = 3;
    func hurt(by: Percent) { this.life -= by; }
}
component Battery { charge: Percent = 100, spare: Percent = charge }
";
const USES: &str = "namespace Game;
func fight(foe: Foe, all: Foes, by: Percent) {
    foe.hurt(by);
    for one in all { one.life = 2; }
}
";
const SCENE: &str = "scenes/Main.scene.hor";

fn project(uses: &str) -> Analysis {
    let mut app = Analysis::new();
    app.set_file("project.hor", "project { name: \"Game\", namespace: Game, version: 1.0.0 }\n").unwrap();
    app.set_package_roots(&[""]).unwrap();
    app.set_file("scripts/Types.hor", TYPES).unwrap();
    app.set_file("scripts/Uses.hor", uses).unwrap();
    app
}

fn at(app: &Analysis, path: &str, text: &str) -> Position {
    app.position(path, app.text(path).unwrap().find(text).unwrap() + 1).unwrap()
}

/// What is offered behind `typed`, which stands in a function of the second file.
fn offered(typed: &str) -> Vec<(String, CompletionKind)> {
    let uses = USES.replace("    foe.hurt(by);", &format!("    {typed}"));
    let app = project(&uses);
    let caret = uses.find(typed).unwrap() + typed.len();
    let all = app.completions("scripts/Uses.hor", app.position("scripts/Uses.hor", caret).unwrap()).unwrap();
    all.into_iter().map(|item| (item.candidate.label, item.candidate.kind)).collect()
}

#[test]
fn nothing_is_wrong_with_an_alias_of_another_file() {
    let app = project(USES);
    for path in ["scripts/Types.hor", "scripts/Uses.hor"] {
        let wrong: Vec<_> = app.diagnostics(path).unwrap().iter().filter(|one| one.severity != Severity::Hint).collect();
        assert!(wrong.is_empty(), "{path}: {wrong:?}");
    }
}

#[test]
fn an_alias_is_offered_where_a_type_stands() {
    for typed in ["let a: Per", "let a: list<Fo"] {
        let all = offered(typed);
        let is_there = all.iter().any(|(label, kind)| ["Percent", "Foe"].contains(&&**label) && *kind == CompletionKind::Struct);
        assert!(is_there, "{typed}: {all:?}");
    }
}

#[test]
fn what_is_declared_with_an_alias_has_the_members_of_its_type() {
    for (typed, member) in [("foe.", "life"), ("foe.", "hurt"), ("all[0].", "life"), ("all.", "push")] {
        let all = offered(typed);
        assert!(all.iter().any(|(label, _)| label == member), "{typed}: {all:?}");
    }
}

#[test]
fn an_alias_is_found_shown_and_renamed_everywhere() {
    let app = project(USES);
    let (types, uses) = ("scripts/Types.hor", "scripts/Uses.hor");
    for (path, text) in [(types, "Percent ="), (types, "Percent)"), (uses, "Percent)")] {
        let place = at(&app, path, text);
        let goto = app.goto(path, place).unwrap().expect("a declaration");
        assert_eq!((goto.path.as_str(), goto.range.start.line), (types, 2), "{path} {text}");
        let hover = app.hover(path, place).unwrap().expect("a text");
        assert_eq!(hover.declaration, "type Percent = int in 0 to 100;", "{path} {text}");
        assert_eq!(hover.documentation.as_deref(), Some("How much of it is there."));
        let edit = app.rename(path, place, "Share").unwrap().expect("an edit");
        let counts: Vec<_> = edit.changes.iter().map(|(path, edits)| (path.as_str(), edits.len())).collect();
        assert_eq!(counts, [(types, 4), (uses, 1)], "{path} {text}");
    }
    // What stands behind an alias is reached through it.
    let life = app.goto(uses, at(&app, uses, "life")).unwrap().expect("a declaration");
    assert_eq!((life.path.as_str(), life.range.start.line), (types, 7));
}

#[test]
fn an_alias_has_the_color_of_a_type() {
    let app = project(USES);
    for path in ["scripts/Types.hor", "scripts/Uses.hor"] {
        let tokens = app.semantic_tokens(path).unwrap();
        let place = at(&app, path, "Percent");
        let token = tokens.iter().find(|token| token.line == place.line && token.start + 1 == place.character);
        assert_eq!(token.map(|token| SEMANTIC_TOKEN_TYPES[token.token_type as usize]), Some("type"), "{path}");
    }
}

/// A scene has the range of an alias, whichever file it is in.
#[test]
fn a_scene_knows_what_an_alias_stands_for() {
    let mut app = project("namespace Game;\ncomponent Lamp { light: Percent = 10, kind: Look = warm }\nenum Tone { warm, cold }\ntype Look = Tone;\n");
    let mut told = |values: &str| {
        app.set_file(SCENE, format!("scene 3d\nentity A {{ {values} }}\n")).unwrap();
        let found = app.diagnostics(SCENE).unwrap().iter().filter(|one| one.severity.is_error());
        found.map(|one| one.message.clone()).collect::<Vec<_>>()
    };
    for fine in ["Lamp lamp { light: 100, kind: cold }", "Battery battery { charge: 50, spare: 0 }"] {
        assert_eq!(told(fine), [] as [String; 0], "{fine}");
    }
    assert_eq!(told("Lamp lamp { light: 101 }"), ["'light' goes from 0 to 100, and 101 is outside of that."]);
    assert_eq!(told("Battery battery { charge: 50, spare: -1 }"), ["'spare' goes from 0 to 100, and -1 is outside of that."]);
    let wrong = told("Lamp lamp { kind: warn }");
    assert!(wrong.len() == 1 && wrong[0].contains("'warn'"), "{wrong:?}");
    let wrong = told("Lamp lamp { light: \"a\" }");
    assert_eq!(wrong.len(), 1, "{wrong:?}");
}
