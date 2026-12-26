//! Suggestions in scenes, prefabs and `project.hor`: every place of a document has what can be written there, and
//! nothing that can't.
use hidl_compiler::gameplay::schema::{D2, D3};
use hidl_services::{
    Analysis,
    analysis::{Completion, Position},
};

const PROJECT: &str = "project {\n    name: \"Try\",\n    namespace: Try,\n    layers: [sky, ground, actors],\n    \
                       tags: [player, enemy],\n    actions: { open_map: [M] },\n}\n";
const SCRIPT: &str = "namespace Try.Game;\nenum Mood { Calm, Angry }\nbehaviour Walker for prefabs.player {\n    \
                      /// How fast it walks.\n    var speed: float = 2;\n    var mood: Mood = Mood.Calm;\n    var home: vec2 = (0, 0);\n    \
                      var asleep: bool = false;\n    func wake() { asleep = false; }\n}\nfunc main() { }\n";
const PLAYER: &str = "prefab 2d\nentity Player {\n  size: (16, 16),\n  CharacterBody2D body {\n    max_speed: 90\n  },\n  \
                      entity Hat {\n  }\n}\n";
const CAR: &str = "prefab 3d\nentity Car {\n  RigidBody3D body {\n  }\n}\n";

fn workspace() -> Analysis {
    let mut analysis = Analysis::new();
    for (path, text) in [
        ("project.hor", PROJECT),
        ("scripts/walker.hor", SCRIPT),
        ("prefabs/player.prefab.hor", PLAYER),
        ("prefabs/car.prefab.hor", CAR),
        ("scenes/first.scene.hor", "scene 2d\n"),
        ("layouts/hud.layout.hor", "layout\nstack hud { }\n"),
    ] {
        analysis.set_file(path, text.to_owned()).unwrap();
    }
    for path in [
        "assets/sprites/coin.png",
        "assets/sprites/coin_n.png",
        "assets/audio/jump.wav",
        "assets/maps/level.tmx",
    ] {
        analysis.set_asset_file(path, true).unwrap();
    }
    analysis
}

/// What is suggested at the `|` of `text`.
fn at(path: &str, text: &str) -> Vec<Completion> {
    let mut analysis = workspace();
    let caret = text.find('|').expect("a caret");
    let line = text[..caret].matches('\n').count();
    let column = text[..caret]
        .rsplit('\n')
        .next()
        .unwrap()
        .encode_utf16()
        .count();
    analysis.set_file(path, text.replacen('|', "", 1)).unwrap();
    analysis
        .completions(path, Position::new(line, column))
        .unwrap()
}

fn labels(path: &str, text: &str) -> Vec<String> {
    at(path, text)
        .into_iter()
        .map(|item| item.candidate.label)
        .collect()
}

fn scene(text: &str) -> Vec<String> {
    labels("scenes/a.scene.hor", text)
}

fn inserted(path: &str, text: &str, label: &str) -> String {
    let items = at(path, text);
    let item = items
        .iter()
        .find(|item| item.candidate.label == label)
        .unwrap_or_else(|| {
            panic!(
                "no {label} among {:?}",
                items
                    .iter()
                    .map(|item| &item.candidate.label)
                    .collect::<Vec<_>>()
            )
        });
    item.candidate
        .insert_text
        .clone()
        .unwrap_or_else(|| item.candidate.label.clone())
}

#[test]
fn an_empty_file_starts_as_what_it_is() {
    assert_eq!(scene("|"), ["scene 2d", "scene 3d"]);
    assert_eq!(scene("sc|"), ["scene 2d", "scene 3d"]);
    assert_eq!(scene("scene |"), ["2d", "3d"]);
    assert_eq!(
        labels("prefabs/a.prefab.hor", "|"),
        ["prefab 2d", "prefab 3d"]
    );
    assert_eq!(
        scene("scene 2d\n|"),
        ["entity", "entity from a prefab", "settings"]
    );
    assert_eq!(
        scene("scene 2d\nsettings {\n}\n|"),
        ["entity", "entity from a prefab"]
    );
}

#[test]
fn settings_have_their_three_keys_and_the_gravity_of_their_dimension() {
    assert_eq!(
        scene("scene 2d\nsettings {\n  |\n}"),
        ["gravity", "clear", "tick_rate"]
    );
    assert_eq!(
        scene("scene 2d\nsettings {\n  clear: 0x0\n  |\n}"),
        ["gravity", "tick_rate"]
    );
    assert_eq!(
        scene("scene 2d\nsettings {\n  gravity: |\n}"),
        ["(0, -980)"]
    );
    assert_eq!(
        scene("scene 3d\nsettings {\n  gravity: |\n}"),
        ["(0, -9.81, 0)"]
    );
    let gravity = "scene 2d\nsettings {\n  gravity: |\n}";
    assert_eq!(
        inserted("scenes/a.scene.hor", gravity, "(0, -980)"),
        "(${1:0}, ${2:-980})"
    );
}

#[test]
fn an_entity_is_a_copy_of_a_prefab_of_its_own_dimension() {
    assert_eq!(scene("scene 2d\nentity Hero: |"), ["player"]);
    assert_eq!(
        scene("scene 3d\nentity Hero: |"),
        ["car", "character_controller_3d"]
    );
    assert_eq!(scene("scene 2d\nentity Hero: pl|"), ["player"]);
    assert_eq!(
        inserted("scenes/a.scene.hor", "scene 2d\nentity Hero: |", "player"),
        "prefabs.player"
    );
    assert_eq!(
        scene("scene 2d\nentity Hero: \"|\""),
        ["prefabs/player.prefab.hor"]
    );
    // The card says what a copy of it has, by its name and by its file.
    for text in ["entity Hero: |", "entity Hero: \"|\""] {
        let items = at("scenes/a.scene.hor", &format!("scene 2d\n{text}"));
        assert_eq!(
            items[0].candidate.documentation.as_deref(),
            Some("- `CharacterBody2D` body\n\nInside it: `Hat`.")
        );
    }
    // The name of an entity is up to whoever writes it.
    assert!(scene("scene 2d\nentity |").is_empty());
}

#[test]
fn an_entity_has_its_own_fields_and_the_components_of_its_dimension() {
    let flat = scene("scene 2d\nentity Hero {\n  |\n}");
    assert_eq!(flat[..3], ["at", "size", "rotation"]);
    for wanted in ["Sprite2D", "Walker", "CanvasLayer", "layer", "entity"] {
        assert!(
            flat.iter().any(|label| label == wanted),
            "{wanted} in {flat:?}"
        );
    }
    assert!(!flat.iter().any(|label| label.ends_with("3D")), "{flat:?}");
    let deep = scene("scene 3d\nentity Hero {\n  |\n}");
    assert!(
        deep.iter().any(|label| label == "Collider3D")
            && !deep.iter().any(|label| label.ends_with("2D"))
    );
    assert!(!deep.iter().any(|label| label == "size"), "{deep:?}");
    let some = scene("scene 2d\nentity Hero {\n  at: (0, 0)\n  |\n  tag: player\n}");
    assert!(
        !some.iter().any(|label| label == "at" || label == "tag"),
        "{some:?}"
    );
    let before_comma = "scene 2d\nentity Hero {\n  Spr|,\n}";
    assert_eq!(
        inserted("scenes/a.scene.hor", before_comma, "Sprite2D"),
        "Sprite2D ${1:sprite} {\n    $0\n}"
    );
    let sprite = "scene 2d\nentity Hero {\n  Spr|\n}";
    assert_eq!(scene(sprite)[0], "Sprite2D");
    assert_eq!(
        inserted("scenes/a.scene.hor", sprite, "Sprite2D"),
        "Sprite2D ${1:sprite} {\n    $0\n},"
    );
}

#[test]
fn a_copy_offers_what_its_prefab_has() {
    let copy = scene("scene 2d\nentity Hero: prefabs.player {\n  |\n}");
    for wanted in ["body", "Hat", "remove"] {
        assert!(
            copy.iter().any(|label| label == wanted),
            "{wanted} in {copy:?}"
        );
    }
    assert_eq!(
        scene("scene 2d\nentity Hero: prefabs.player {\n  remove |\n}"),
        ["body", "Hat"]
    );
    assert!(
        scene("scene 2d\nentity Hero: prefabs.player {\n  body.|\n}")
            .iter()
            .any(|label| label == "max_speed")
    );
}

#[test]
fn the_fields_of_an_entity_have_the_names_of_the_project() {
    assert_eq!(
        scene("scene 2d\nentity Hero {\n  layer: |\n}"),
        ["actors", "ground", "sky", "default"]
    );
    assert_eq!(
        scene("scene 2d\nentity Hero {\n  tag: |\n}"),
        ["enemy", "player", "untagged"]
    );
    assert_eq!(
        scene("scene 2d\nentity Hero {\n  enabled: |\n}"),
        ["false", "true"]
    );
    assert_eq!(scene("scene 2d\nentity Hero {\n  spatial: |\n}"), ["none"]);
    assert_eq!(
        scene("scene 2d\nentity Hero {\n  origin: |\n}")[..2],
        ["center", "bottom"]
    );
    assert_eq!(scene("scene 2d\nentity Hero {\n  at: |\n}"), ["(0, 0)"]);
    assert!(scene("scene 2d\nentity Hero {\n  at: (|)\n}").is_empty());
}

fn part(line: &str) -> String {
    format!("scene 2d\nentity Hero {{\n  {line}\n}}")
}

#[test]
fn a_component_offers_the_fields_it_does_not_have_yet() {
    let sprite = scene(&part(
        "Sprite2D sprite {\n    tint: 0xff0000\n    |\n    order_in_layer: 2\n  }",
    ));
    assert_eq!(sprite[0], "asset");
    assert!(
        sprite.iter().any(|label| label == "cast_shadows"),
        "{sprite:?}"
    );
    for unwanted in ["tint", "order_in_layer", "let", "Sprite2D"] {
        assert!(
            !sprite.iter().any(|label| label == unwanted),
            "{unwanted} in {sprite:?}"
        );
    }
    // Two fields on one line.
    assert!(scene(&part("Collider2D hull { sensor: true si| }")).starts_with(&["size".to_owned()]));
    // The fields of a script in its own order, and none of its functions.
    assert_eq!(
        scene(&part("Walker walker {\n    |\n  }")),
        ["speed", "mood", "home", "asleep"]
    );
}

#[test]
fn the_field_of_a_script_says_what_its_comment_says() {
    let items = at("scenes/a.scene.hor", &part("Walker walker {\n    |\n  }"));
    let said = |label: &str| {
        let item = items
            .iter()
            .find(|item| item.candidate.label == label)
            .unwrap();
        item.candidate.documentation.clone().unwrap_or_default()
    };
    assert_eq!(said("speed"), "How fast it walks.\n\nDefault: `2`");
    assert_eq!(said("mood"), "Default: `Mood.Calm`");
}

#[test]
fn a_field_offers_its_values() {
    assert_eq!(
        scene(&part("Sprite2D s {\n    cast_shadows: |\n  }")),
        ["true", "false"]
    );
    assert_eq!(
        scene(&part("Sprite2D s {\n    visible: |\n  }")),
        ["false", "true"]
    );
    assert_eq!(
        scene(&part("Light2D l {\n    type: |\n  }")),
        ["point", "spot", "directional"]
    );
    assert_eq!(
        inserted(
            "scenes/a.scene.hor",
            &part("Light2D l {\n    type: |\n  }"),
            "spot"
        ),
        "spot"
    );
    // The known names have no quotes.
    assert!(scene(&part("Light2D l {\n    type: \"|\"\n  }")).is_empty());
    assert_eq!(scene(&part("Sprite2D s {\n    tint: |\n  }")), ["0xffffff"]);
    assert_eq!(
        scene(&part("Sprite2D s {\n    sorting_layer: |\n  }"))[..1],
        ["actors"]
    );
    assert_eq!(
        scene(&part("RigidBody2D b {\n    mask: [sky, |]\n  }")),
        ["actors", "ground", "default", "all"]
    );
    assert_eq!(
        scene(&part("Walker w {\n    mood: |\n  }")),
        ["Calm", "Angry"]
    );
    assert_eq!(scene(&part("Walker w {\n    home: |\n  }")), ["(0, 0)"]);
    assert_eq!(
        scene("scene 3d\nentity A {\n  Collider3D c {\n    shape: |\n  }\n}")[0],
        "box"
    );
    let masks = scene("scene 3d\nentity A {\n  Collider3D c {\n    mask: |\n  }\n}");
    assert!(masks.iter().any(|label| label == "all"), "{masks:?}");
    // A number is up to whoever writes it.
    assert!(scene(&part("Camera2D c {\n    zoom: |\n  }")).is_empty());
}

/// It is a list for the engine and no script, so nobody asks it for types.
#[test]
fn the_clips_beside_a_model_are_no_script() {
    let mut analysis = workspace();
    let project = "project { name: \"Shop\", namespace: Shop, version: 0.1.0, typing: strict, }";
    analysis.set_file("project.hor", project).unwrap();
    let list = "let clips = {\n    clips: [{ name: \"up\", file: \"models/burpee.glb\", part: [3.29, 2.21] }],\n    \n};\n";
    analysis.set_file("models/figure.clips.hor", list).unwrap();
    assert_eq!(analysis.diagnostics("models/figure.clips.hor").unwrap().len(), 0);
    let rows = analysis.completions("models/figure.clips.hor", Position::new(2, 4)).unwrap();
    assert!(rows.is_empty(), "{:?}", rows.into_iter().map(|row| row.candidate.label).collect::<Vec<_>>());
}

/// The clip editor of Hex writes one.
#[test]
fn a_sprite_can_show_a_sheet() {
    let mut analysis = workspace();
    let sheet = "assets/sprites/coin.sheet.hor";
    analysis.set_file(sheet, "let sheet = {};\n").unwrap();
    let mut offered = |field: &str| -> Vec<String> {
        let text =
            format!("scene 2d\nentity Hero {{\n  Sprite2D s {{\n    {field}: \"\"\n  }}\n}}\n");
        analysis.set_file("scenes/a.scene.hor", text).unwrap();
        let caret = Position::new(3, field.len() + 7);
        let rows = analysis.completions("scenes/a.scene.hor", caret).unwrap();
        rows.into_iter().map(|row| row.candidate.label).collect()
    };
    assert!(offered("asset").iter().any(|label| label == sheet));
    assert!(offered("normal_map").iter().all(|label| label != sheet));
}

#[test]
fn a_path_is_one_of_the_files_of_its_kind() {
    let coin = "assets/sprites/coin.png";
    let normal = "assets/sprites/coin_n.png";
    assert_eq!(
        scene(&part("Sprite2D s {\n    asset: \"|\"\n  }")),
        [coin, normal]
    );
    assert_eq!(
        scene(&part("Sprite2D s {\n    normal_map: \"|\"\n  }")),
        [normal, coin]
    );
    assert_eq!(
        scene(&part("AudioSource2D a {\n    audio: \"|\"\n  }")),
        ["assets/audio/jump.wav"]
    );
    assert_eq!(
        scene(&part("Tilemap2D t {\n    asset: \"|\"\n  }")),
        ["assets/maps/level.tmx"]
    );
    assert_eq!(
        scene(&part("CanvasLayer c {\n    layout: \"|\"\n  }")),
        ["layouts/hud.layout.hor"]
    );
    let bare = part("Sprite2D s {\n    asset: |\n  }");
    assert_eq!(
        inserted("scenes/a.scene.hor", &bare, coin),
        format!("\"{coin}\"")
    );
    // The name of the file is enough, and all of the old path goes.
    let text = part("Sprite2D s {\n    asset: \"coin|/old.png\"\n  }");
    let first = &at("scenes/a.scene.hor", &text)[0];
    assert_eq!(first.candidate.label, coin);
    assert_eq!(
        (
            first.replacement.start.character,
            first.replacement.end.character
        ),
        (12, 24)
    );
}

#[test]
fn a_project_file_offers_its_keys_and_their_values() {
    let project = |line: &str| {
        labels(
            "project.hor",
            &format!("project {{\n    name: \"Try\",\n    {line}\n}}"),
        )
    };
    let keys = project("|");
    assert_eq!(keys[..2], ["namespace", "version"]);
    assert!(
        !keys.iter().any(|key| key == "name") && keys.iter().any(|key| key == "entry_scene"),
        "{keys:?}"
    );
    assert_eq!(project("typing: |"), ["checked", "strict", "loose"]);
    assert_eq!(project("entry_scene: \"|\""), ["scenes/first.scene.hor"]);
    assert_eq!(project("entry: |"), ["Try.Game.main"]);
    let has = |names: &[String], name: &str| names.iter().any(|known| known == name);
    let actions = project("actions: { jump: [Space], | }");
    assert!(
        has(&actions, "move_x") && !has(&actions, "jump") && !has(&actions, "look_x"),
        "{actions:?}"
    );
    let keys = project("actions: { map: [M, |] }");
    assert!(
        has(&keys, "Tab") && has(&keys, "Mouse.Left") && has(&keys, "Pad.A") && !has(&keys, "M"),
        "{keys:?}"
    );
    assert_eq!(project("actions: { map: [Pad.|] }")[..2], ["A", "B"]);
    assert_eq!(project("actions: { zoom: { minus: [Q], | } }"), ["plus"]);
    assert!(project("version: |").is_empty());
    for block in ["window: { | }", "icon: { | }", "colours: { | }", "colours { | }", "window: { run: { | } }"] {
        assert!(project(block).is_empty(), "{block}");
    }
}

#[test]
fn a_project_offers_the_packages_beside_it_and_the_warnings_it_can_set() {
    let offers = |line: &str| {
        let mut analysis = Analysis::new();
        analysis.set_file("tools/project.hor", "project { name: \"tools\", namespace: Tools, version: 1.2.0 }").unwrap();
        analysis.set_file("ui/project.hor", "project { name: \"small-ui\", namespace: Ui, version: 0.3.1 }").unwrap();
        let text = format!("project {{\n    name: \"game\", namespace: Game, version: 1.0.0,\n    {line}\n}}");
        let column = text.rsplit('\n').nth(1).unwrap().find('|').unwrap();
        analysis.set_file("game/project.hor", text.replacen('|', "", 1)).unwrap();
        analysis.set_package_roots(&["game", "tools", "ui"]).unwrap();
        let offers = analysis.completions("game/project.hor", Position::new(2, column)).unwrap().into_iter().map(|item| item.candidate);
        offers.map(|offer| offer.insert_text.unwrap_or(offer.label)).collect::<Vec<_>>()
    };
    let mut all = offers("dependencies: { | },");
    all.sort();
    assert_eq!(all, ["\"small-ui\": 0.3.1", "tools: 1.2.0"]);
    assert_eq!(offers("dependencies: { tools: 1.2.0, | },"), ["\"small-ui\": 0.3.1"]);
    assert!(offers("dependencies: { tools: | },").is_empty());
    assert_eq!(offers("lints: { S001: | },"), ["allow", "warn", "deny"]);
    let lints = offers("lints: { S001: deny, | },");
    let codes = include_str!("../../../../docs/spec/v1/diagnostics.md").lines().filter_map(|line| line.strip_prefix("| ")?.split_once(' '));
    // W001 to W003 are mistakes, and a game doesn't start with one.
    let codes: Vec<_> = codes.map(|(code, _)| code).filter(|code| code.len() == 4 && (code.starts_with('S') || *code > "W003" && code.starts_with('W'))).collect();
    assert_eq!(codes.len(), lints.len() + 1, "{codes:?} {lints:?}");
    for code in codes {
        assert_eq!(lints.iter().any(|text| text.starts_with(code)), code != "S001", "{code} in {lints:?}");
    }
}

/// Nothing of the language itself can stand in a document.
#[test]
fn no_place_of_a_document_offers_the_language() {
    let whole = "scene 2d\nsettings {\n  gravity: (0, -980)\n}\nentity Hero: prefabs.player {\n  at: (1, 2),\n  \
                 layer: actors,\n  Sprite2D sprite {\n    asset: \"assets/sprites/coin.png\",\n    tint: 0xffffff\n  \
                 },\n  body.max_speed: 3\n}\n";
    for caret in 0..=whole.len() {
        let mut text = whole.to_owned();
        text.insert(caret, '|');
        for label in scene(&text) {
            assert!(
                !["let", "var", "func", "while", "return", "null", "Buffer"].contains(&&*label),
                "{label} at {text}"
            );
        }
    }
}

/// Everything the engine's tables have for documents says what it is.
#[test]
fn what_a_document_can_set_is_explained() {
    let mut silent = Vec::new();
    for component in D2.components.iter().chain(D3.components) {
        if component.doc.is_empty() {
            silent.push(component.name.to_owned());
        }
    }
    assert!(silent.is_empty(), "without a text: {silent:?}");
}
