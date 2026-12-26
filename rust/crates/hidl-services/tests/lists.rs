//! The whole list of every kind of place, in the order it is shown, so that a list that got worse is noticed.
//!
//! The lists are in `tests/lists`. `HIDL_WRITE_LISTS=1 cargo test --test lists` writes them again; then read what
//! changed before you commit it. A name with a `?` behind it has nothing that explains it.
use hidl_services::{Analysis, analysis::Position};
use std::{fmt::Write as _, fs, path::PathBuf};

const PROJECT: &str = "project {
    name: \"Try\",
    namespace: Try,
    layers: [sky, ground, actors],
    tags: [player, enemy],
    actions: { jump: [J], left: [Q] },
    options: {
        /// Report each step.
        trace: false,
    },
}
";
const WALKER: &str = "namespace Try.Game;
enum Mood { Calm, Angry }
behaviour Walker for prefabs.player {
    /// How fast it walks.
    var speed: float = 2;
    var mood: Mood = Mood.Calm;
    /// Up again.
    func wake() { }
}
";
const PLAYER: &str = "prefab 2d
entity Player {
  size: (16, 16),
  Sprite2D sprite { },
  CharacterBody2D body { max_speed: 90 },
  entity Hat { }
}
";
const CAR: &str = "prefab 3d\nentity Car {\n  RigidBody3D body {\n  }\n}\n";
/// What stands before a script's place. `$` is the place.
const GAME: &str = "/// How it feels.
enum Mood {
    /// Nothing happens.
    Calm,
    Angry
}
/// A thing to carry.
struct Item {
    /// What it is called.
    title: text,
    worth: int = 1,
    mood: Mood = Mood.Calm,
}
/// Something alive.
class Being {
public:
    /// In years.
    var age: int = 1;
}
/// The one who plays.
class Hero : Being {
public:
    /// How much is left.
    var health: int = 3;
    var place: vec3 = vec3(1.0, 2.0, 3.0);
    var friends: list<Hero> = [];
    /// Takes some away.
    func hurt(by: int, mood: Mood = Mood.Calm): bool { $member }
}
/// Adds them up.
func total(items: list<Item>, extra: int = 0): int { extra }
func play(hero: Hero, items: list<Item>) {
    let count = 1;
    $
}
$top
";
const BEHAVIOUR: &str = "component Stats { coins: int = 0 }
behaviour Runner(speed: f32 = 290) for prefabs.player {
    expects { body: CharacterBody2D, stats: Stats }
    /// Which way.
    var facing: f32 = 1.0;
    on fixed_tick(dt) { $ }
    $member
}
";

/// The place of a script `file` in which `typed` stands at `mark`.
fn put(file: &str, mark: &str, typed: &str) -> String {
    let text = file.replacen(&format!("{mark}\n"), &format!("{typed}\n"), 1);
    let text = text.replacen(&format!("{mark} "), &format!("{typed} "), 1);
    assert_ne!(text, file, "no {mark}");
    ["$member", "$top", "$"]
        .iter()
        .fold(text, |text, mark| text.replace(mark, ""))
}

fn workspace() -> Analysis {
    let mut analysis = Analysis::new();
    for (path, text) in [
        ("project.hor", PROJECT),
        ("scripts/walker.hor", WALKER),
        ("prefabs/player.prefab.hor", PLAYER),
        ("prefabs/car.prefab.hor", CAR),
        ("scenes/first.scene.hor", "scene 2d\n"),
        ("layouts/hud.layout.hor", "layout\nstack hud { }\n"),
    ] {
        analysis.set_file(path, text.to_owned()).unwrap();
    }
    for path in ["assets/sprites/coin.png", "assets/audio/jump.wav"] {
        analysis.set_asset_file(path, true).unwrap();
    }
    analysis
}

/// The list at the `|` of `text`, a line for each entry.
fn list(path: &str, text: &str) -> String {
    let caret = text.find('|').expect("a caret");
    let line = text[..caret].matches('\n').count();
    let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
    let column = text[start..caret].encode_utf16().count();
    let mut analysis = workspace();
    analysis.set_file(path, text.replacen('|', "", 1)).unwrap();
    let mut out = String::new();
    for item in analysis
        .completions(path, Position::new(line, column))
        .unwrap()
    {
        let detail = analysis.resolve_completion(&item).unwrap();
        let known = detail.documentation.is_some_and(|text| !text.is_empty());
        let declared = detail.declaration.lines().next().unwrap_or_default();
        let candidate = item.candidate;
        let _ = write!(out, "  {}", candidate.label.replace('\n', "\\n"));
        out.push_str(if known { "" } else { " ?" });
        let _ = write!(out, "  [{:?}]", candidate.kind);
        if !declared.is_empty() && declared != candidate.label {
            let _ = write!(out, "  {declared}");
        }
        out.push('\n');
    }
    if out.is_empty() {
        out.push_str("  nothing\n");
    }
    out
}

/// Compares the lists of `places`, each a name, a file and its text, with those written down.
fn check(name: &str, places: &[(&str, String)], path: &str) {
    let mut now = String::new();
    for (title, text) in places {
        let _ = writeln!(now, "{title}\n{}", list(path, text));
    }
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/lists/{name}.txt"));
    if std::env::var_os("HIDL_WRITE_LISTS").is_some() {
        fs::write(&file, now).unwrap();
        return;
    }
    let before = fs::read_to_string(&file).unwrap_or_default();
    let mut place = "";
    let (mut old, mut new) = (before.lines(), now.lines());
    loop {
        let (old, new) = (old.next(), new.next());
        if old.is_none() && new.is_none() {
            break;
        }
        if new.is_some_and(|line| !line.is_empty() && !line.starts_with(' ')) {
            place = new.unwrap();
        }
        assert_eq!(
            old, new,
            "\nthe list of `{place}` in tests/lists/{name}.txt changed. If it is better now, write it again with \
             HIDL_WRITE_LISTS=1"
        );
    }
}

#[test]
fn lists_in_a_script() {
    let body = |typed: &str| (typed.to_owned(), put(GAME, "$", typed));
    let mut places = vec![
        ("a class".to_owned(), "class A {\n    |\n}\n".to_owned()),
        ("a struct".to_owned(), "struct A {\n    |\n}\n".to_owned()),
        (
            "a struct behind a field".to_owned(),
            "struct A {\n    x: int = 1,\n    |\n}\n".to_owned(),
        ),
        (
            "a function of a struct".to_owned(),
            "struct A {\n    x: int = 1,\n    func twice(): int { return this.| }\n}\n".to_owned(),
        ),
        ("func f(|".to_owned(), "func f(|) { }\n".to_owned()),
        ("a new file".to_owned(), "|".to_owned()),
        ("between declarations".to_owned(), put(GAME, "$top", "|")),
        (
            "@| before a function".to_owned(),
            put(GAME, "$top", "@|\nfunc f() { }"),
        ),
    ];
    places.extend(
        [
            "|",
            "let a = |;",
            "let a: |",
            "let a: Mood = |;",
            "le|",
            "retu|",
            "total(|)",
            "total(items, |)",
            "hero.hurt(|)",
            "let a = Item { | };",
            "let a = Item { mood: | };",
            "let a = Mood.|;",
            "if (hero.health == 1 && |) { }",
            "for (item in |) { }",
            "match items[0].mood { | }",
            "match items[0].mood { | }",
            "let a = count |",
            "let |",
            "for (|",
            "if (count == 1) { } |",
            "return |",
            "match items[0].mood { Calm => 1, | }",
            "for (item |",
            "await |",
            "math.|",
            "input.|",
            "audio.|",
        ]
        .map(body),
    );
    let places: Vec<_> = places
        .iter()
        .map(|(a, b)| (a.as_str(), b.clone()))
        .collect();
    check("script", &places, "scripts/a.hor");
}

#[test]
fn lists_after_a_dot() {
    let mut places: Vec<_> = [
        "hero.|",
        "hero.place.|",
        "hero.friends.|",
        "hero.friends[0].|",
        "items.filter(it.|);",
        "items[0].|",
        "\"abc\".|",
        "count.|",
        "vec2(1, 2).|",
        "quat.|",
    ]
    .map(|typed| (typed, put(GAME, "$", typed)))
    .into();
    places.push(("this.| in a class", put(GAME, "$member", "this.|")));
    check("members", &places, "scripts/a.hor");
}

#[test]
fn lists_in_a_behaviour() {
    let mut places: Vec<_> = [
        "|",
        "this.|",
        "me.|",
        "me.sprite.|",
        "me.body.|",
        "nodes.|",
        "nodes.Hat.|",
        "input.pressed(|)",
        "world.query(|)",
        "me.sprite.blend_mode = |",
        "prefabs.|",
        "spawn(|)",
        "destroy(|)",
        "scenes.|",
        "change_scene(|)",
        "await |",
        "let a = await wait(1fr) |",
    ]
    .map(|typed| (typed, put(BEHAVIOUR, "$", typed)))
    .into();
    places.push((
        "on | with one further down",
        "behaviour A for prefabs.player {\n    on |\n\n    on ready { }\n}\n".to_owned(),
    ));
    places.push(("on |", put(BEHAVIOUR, "$member", "on |")));
    places.push((
        "change_scene(scenes.first, |)",
        "behaviour First(/** Where from. */ door: text = \"a\", level: int = 1) for scenes.first { }\nfunc go() { \
         change_scene(scenes.first, |); }\n"
            .to_owned(),
    ));
    places.push((
        "scenes.| in a function of a file",
        "func go() { change_scene(scenes.|); }\n".to_owned(),
    ));
    places.push(("in the body of it", put(BEHAVIOUR, "$member", "|")));
    places.push((
        "expects { | }",
        "behaviour A for prefabs.player {\n    expects { | }\n}\n".to_owned(),
    ));
    check("behaviour", &places, "scripts/a.hor");
}

#[test]
fn lists_in_what_is_known_while_building() {
    let places = [
        "@if(|) func f() { }",
        "@if(target.|) func f() { }",
        "@if(target.os == |) func f() { }",
        "@if(config.|) func f() { }",
        "@if(profile.|) func f() { }",
    ]
    .map(|text| (text, text.to_owned()));
    check("building", &places, "scripts/a.hor");
}

#[test]
fn lists_in_a_scene() {
    let mut places: Vec<_> = ["|", "scene 2d\n|"]
        .map(|text| (text, text.to_owned()))
        .into();
    places[1].0 = "after the kind of the scene";
    places.extend(
        [
            "settings {\n  |\n}",
            "entity Hero: |",
            "entity Hero: prefabs.player {\n  |\n}",
        ]
        .map(|text| (text.trim_end_matches("\n}"), format!("scene 2d\n{text}"))),
    );
    for kind in ["2d", "3d"] {
        let title = if kind == "2d" {
            "an entity in 2d"
        } else {
            "an entity in 3d"
        };
        places.push((title, format!("scene {kind}\nentity Hero {{\n  |\n}}")));
    }
    places.extend(
        [
            "layer: |",
            "tags: [|]",
            "enabled: |",
            "origin: |",
            "position: |",
            "remove |",
        ]
        .map(|line| (line, format!("scene 2d\nentity Hero {{\n  {line}\n}}"))),
    );
    places.push((
        "Sprite2D asset",
        "scene 2d\nentity Hero {\n  Sprite2D a {\n    asset: \"|\"\n  }\n}".to_owned(),
    ));
    check("scene", &places, "scenes/a.scene.hor");
}

/// The fields of every component there is, those of a script too.
#[test]
fn lists_in_a_component() {
    use hidl_compiler::gameplay::schema::{D2, D3};
    let mut places = vec![("Walker (a script)", component("2d", "Walker"))];
    for (kind, table) in [("2d", &D2), ("3d", &D3)] {
        places.extend(
            table
                .components
                .iter()
                .map(|part| (part.name, component(kind, part.name))),
        );
    }
    check("components", &places, "scenes/a.scene.hor");
}
fn component(kind: &str, name: &str) -> String {
    format!("scene {kind}\nentity Hero {{\n  {name} part {{\n    |\n  }}\n}}")
}

#[test]
fn lists_in_a_project_file() {
    let places = [
        "|",
        "project {\n    |\n}",
        "project {\n    entry: |\n}",
        "project {\n    run: { | }\n}",
        "project {\n    run: { history: 10s, code: | }\n}",
        "project {\n    build: {\n        debug: true,\n        |\n    },\n}",
        "project {\n    options: { cheats: false, level: 1 },\n    run: { options: { level: 2, | } },\n}",
        "project {\n    window: { run: { | } },\n}",
    ];
    let places = places.map(|text| (text.trim_end_matches("\n}"), text.to_owned()));
    check("project", &places, "project.hor");
}

#[test]
fn lists_in_a_layout() {
    let mut places = vec![
        ("|", "|".to_owned()),
        ("layout |", "layout\n|".to_owned()),
        ("style |", "layout\nstyle quiet { | }".to_owned()),
    ];
    places.extend(
        [
            "stack", "button", "label", "textbox", "grid", "image", "include",
        ]
        .map(|part| (part, format!("layout\n{part} a {{ | }}"))),
    );
    places.extend(
        [
            "fill: |",
            "direction: |",
            "align: |",
            "visible: |",
            "color: |",
            "padding: |",
            "tooltip: |",
            "tooltip: scene.|",
        ]
        .map(|line| (line, format!("layout\nstack a {{ {line} }}"))),
    );
    check("layout", &places, "layouts/a.layout.hor");
}
