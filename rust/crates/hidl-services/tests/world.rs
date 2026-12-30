use hidl_services::{
    Analysis,
    analysis::{Candidate, Position, Range, SEMANTIC_TOKEN_MODIFIERS, SEMANTIC_TOKEN_TYPES},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const PREFAB: &str = "prefabs/player.prefab.hor";
const SCENE: &str = "scenes/arena.scene.hor";
const SCRIPT: &str = "PlayerController.hor";

const PLAYER: &str = "prefab 2d
entity Player {
    Sprite2D sprite { tint: 0xa99bff },
    CharacterBody2D body {},
    PlayerController controller {},
    entity Muzzle { Camera2D pose {} },
    entity HealthBar { Sprite2D art {} }
}";
const ARENA: &str = "scene 2d
entity Hero: prefabs.player {
    Muzzle.pose.lookahead: (3, 5),
    sprite.tint: 0xff00ff,
}";
const CONTROLLER: &str = "behaviour PlayerController for prefabs.player {
    on ready {
        let first = me.sprite.tint;
        let second = nodes.Muzzle.pose.lookahead;
        let third = nodes.HealthBar.art.texture;
    }
}";

fn project() -> Analysis {
    let mut app = Analysis::new();
    for (path, text) in [(PREFAB, PLAYER), (SCENE, ARENA), (SCRIPT, CONTROLLER)] {
        app.set_file(path, text).unwrap();
    }
    app
}

fn pos(app: &Analysis, path: &str, fragment: &str, offset: usize) -> Position {
    let source = app.text(path).unwrap();
    app.position(
        path,
        source
            .find(fragment)
            .unwrap_or_else(|| panic!("missing {fragment}"))
            + offset,
    )
    .unwrap()
}

fn completes(app: &Analysis, path: &str, fragment: &str) -> BTreeMap<String, String> {
    app.completions(path, pos(app, path, fragment, fragment.len()))
        .unwrap()
        .into_iter()
        .map(|c| (c.candidate.label, c.candidate.detail.unwrap_or_default()))
        .collect()
}

#[test]
fn explicit_prefab_scope_completes_and_navigates_each_receiver() {
    let app = project();
    assert_eq!(
        app.document_tree(PREFAB).unwrap().unwrap().entities[0]
            .children
            .len(),
        2
    );
    assert_eq!(
        app.prefab_schema(SCENE).unwrap().unwrap()["Hero"].components["sprite"].ty,
        "Sprite2D"
    );
    assert_eq!(
        app.binding_scope(SCRIPT, "PlayerController")
            .unwrap()
            .unwrap()
            .nodes["Muzzle"]
            .ty,
        "Entity"
    );
    assert_eq!(
        app.attachments(SCRIPT, "PlayerController").unwrap().len(),
        2
    );
    let expected = BTreeMap::from([
        ("body", "CharacterBody2D"),
        ("sprite", "Sprite2D"),
        ("position", "vec2"),
    ]);
    let completion = completes(&app, SCRIPT, "me.");
    for (name, ty) in expected {
        assert_eq!(
            completion.get(name).map(String::as_str),
            Some(ty),
            "{completion:?}"
        );
    }
    assert_eq!(completes(&app, SCRIPT, "me.sprite.")["tint"], "color");
    assert_eq!(
        completes(&app, SCRIPT, "nodes.Muzzle.")["pose"],
        "Camera2D"
    );
    assert_eq!(
        completes(&app, SCRIPT, "nodes.HealthBar.")["art"],
        "Sprite2D"
    );
    for (query, offset, expected) in [
        ("me.sprite", 5, Position::new(2, 13)),
        ("nodes.Muzzle", 8, Position::new(5, 11)),
    ] {
        let definition = app
            .goto(SCRIPT, pos(&app, SCRIPT, query, offset))
            .unwrap()
            .unwrap();
        assert_eq!(definition.path, PREFAB);
        assert_eq!(definition.range.start, expected);
    }
}

#[test]
fn expects_validate_attachments_and_offer_contract_members() {
    let mut app = project();
    app.set_file(SCRIPT, "behaviour PlayerController { expects { body: CharacterBody2D } on ready { let a = me.body.velocity; } }").unwrap();
    app.set_file(
        SCENE,
        "scene 2d\nentity Hero: prefabs.player { remove body }",
    )
    .unwrap();

    assert_eq!(completes(&app, SCRIPT, "me.")["body"], "CharacterBody2D");
    let issues = app.diagnostics(SCENE).unwrap();
    let issue = issues.iter().find(|d| d.code == "T022").unwrap();
    assert!(issue.message.contains("CharacterBody2D body"));
    assert_eq!(issue.related[0].path, SCRIPT);

    app.set_file(
        SCRIPT,
        "behaviour Missing for prefabs.player { on ready {} }",
    )
    .unwrap();
    let issue = app
        .diagnostics(SCRIPT)
        .unwrap()
        .iter()
        .find(|d| d.code == "T021")
        .unwrap();
    assert!(
        app.code_actions(SCRIPT, issue.location.range)
            .unwrap()
            .iter()
            .any(|fix| fix.edit.changes.contains_key(PREFAB))
    );
}

#[test]
fn unannotated_behaviour_marks_partial_fields_and_nodes() {
    let mut app = project();
    app.set_file(SCRIPT, CONTROLLER.replace(" for prefabs.player", ""))
        .unwrap();
    app.set_file(
        SCENE,
        "scene 2d\nentity Hero: prefabs.player { remove body, remove Muzzle }",
    )
    .unwrap();

    let members = completes(&app, SCRIPT, "me.");
    assert_eq!(members["sprite"], "Sprite2D");
    assert!(members["body"].contains("some attachment sites"));
    let binding = app
        .binding_scope(SCRIPT, "PlayerController")
        .unwrap()
        .unwrap();
    assert!(binding.nodes["Muzzle"].partial);
    assert!(!binding.nodes["HealthBar"].partial);
}

#[test]
fn namespaces_follow_workspace_files_and_project_values() {
    let mut app = project();
    app.set_file(
        "project.hor",
        "project { layers: [\"game\"], tags: [\"enemy\"], actions: { jump: 1 } }",
    )
    .unwrap();
    app.set_file(SCRIPT, "behaviour PlayerController for scenes.arena { on ready { let b = prefabs.player; let c = scene.Hero.sprite; let d = layers.game; let e = tags.enemy; let f = actions.jump; } }").unwrap();
    assert_eq!(completes(&app, SCRIPT, "prefabs.")["player"], "Prefab");
    assert_eq!(completes(&app, SCRIPT, "scene.Hero.")["sprite"], "Sprite2D");
    assert_eq!(completes(&app, SCRIPT, "layers.")["game"], "layers");
    assert_eq!(completes(&app, SCRIPT, "tags.")["enemy"], "tags");
    assert_eq!(completes(&app, SCRIPT, "actions.")["jump"], "actions");
}

#[test]
fn world_rename_updates_all_three_files_and_rejects_collisions() {
    let app = project();
    let script = pos(&app, SCRIPT, "nodes.Muzzle", 8);
    let authored = pos(&app, PREFAB, "entity Muzzle", 8);
    let override_at = pos(&app, SCENE, "Muzzle.pose", 2);
    for (path, position) in [(SCRIPT, script), (PREFAB, authored), (SCENE, override_at)] {
        let prepared = app.prepare_rename(path, position).unwrap().unwrap();
        assert_eq!(prepared.1, "Muzzle");
        let edit = app.rename(path, position, "Barrel").unwrap().unwrap();
        assert_eq!(
            edit.changes.keys().map(String::as_str).collect::<Vec<_>>(),
            [SCRIPT, PREFAB, SCENE]
        );
        assert!(
            edit.changes
                .values()
                .all(|edits| edits.len() == 1 && edits[0].new_text == "Barrel")
        );
        assert!(app.rename(path, position, "HealthBar").unwrap().is_none());
    }

    let edit = app
        .rename(SCRIPT, pos(&app, SCRIPT, "me.sprite", 5), "art")
        .unwrap()
        .unwrap();
    assert_eq!(edit.changes.len(), 3);
    let token = app
        .semantic_tokens(SCRIPT)
        .unwrap()
        .into_iter()
        .find(|token| token.line == script.line && token.start == script.character - 2)
        .unwrap();
    assert_eq!(SEMANTIC_TOKEN_TYPES[token.token_type as usize], "entity");
    let world_scope = SEMANTIC_TOKEN_MODIFIERS
        .iter()
        .position(|kind| *kind == "worldScope")
        .unwrap();
    assert!(
        app.semantic_tokens(SCRIPT)
            .unwrap()
            .iter()
            .any(|token| (token.modifiers >> world_scope) & 1 == 1)
    );
}

/// A tag of the project is one name, wherever it stands. A variable of a script by the same name is another.
#[test]
fn a_tag_is_renamed_in_the_project_in_documents_and_in_scripts() {
    const PROJECT: &str = "project {
    name: \"Arena\",
    namespace: Arena,
    version: 0.1.0,
    layers: [game],
    tags: [player, night],
}
";
    const LIT: &str = "scene 2d
entity Hero: prefabs.player { tags: [player, night] }
entity Lamp { tags: [night] }";
    const DARK: &str = "behaviour Dark {
    on ready {
        let all = world.query(night);
        let lit = night in me.tags;
    }
    func twice(night: int): int { return night + night; }
}";
    let mut app = project();
    for (path, text) in [("project.hor", PROJECT), (SCENE, LIT), ("scripts/Dark.hor", DARK)] {
        app.set_file(path, text).unwrap();
    }
    for (path, fragment, offset) in [
        ("project.hor", "player, night", 9),
        (SCENE, "player, night", 9),
        ("scripts/Dark.hor", "query(night", 7),
        ("scripts/Dark.hor", "= night in", 3),
    ] {
        let position = pos(&app, path, fragment, offset);
        assert_eq!(app.prepare_rename(path, position).unwrap().unwrap().1, "night", "{path}");
        let edit = app.rename(path, position, "dark").unwrap().unwrap();
        let counts: Vec<_> = edit.changes.iter().map(|(path, edits)| (path.as_str(), edits.len())).collect();
        assert_eq!(counts, [("project.hor", 1), (SCENE, 2), ("scripts/Dark.hor", 2)], "{path} {fragment}");
        assert!(app.rename(path, position, "player").unwrap().is_none(), "that tag is there already");
    }
    let own = pos(&app, "scripts/Dark.hor", "return night", 8);
    let edit = app.rename("scripts/Dark.hor", own, "dark").unwrap().unwrap();
    assert_eq!(edit.changes.len(), 1);
    assert_eq!(edit.changes["scripts/Dark.hor"].len(), 3, "the parameter and its two uses");
}

/// What `world.all` gives has the fields of the component it was asked for, and the entity that each of them is on.
#[test]
fn all_components_of_a_kind_are_known_by_their_fields() {
    let script = |line: &str| {
        format!(
            "component SpawnPoint {{ team: int = 0, wait: float = 2 }}
behaviour Game {{
    on ready {{
        for point in world.all(SpawnPoint) {{ {line} }}
    }}
}}"
        )
    };
    let path = "scripts/Game.hor";
    let mut app = project();
    app.set_file(path, script("point.").as_str()).unwrap();
    let offers = completes(&app, path, "{ point.");
    for own in ["team", "wait", "entity"] {
        assert!(offers.contains_key(own), "{own} {offers:?}");
    }
    for (line, says) in [
        ("point.wait = point.team + 1;", None),
        ("println(point.entity.position);", None),
        ("point.taem = 2;", Some("team")),
        ("point.entity = me;", Some("entity")),
    ] {
        app.set_file(path, script(line).as_str()).unwrap();
        let found = app.diagnostics(path).unwrap();
        let messages: Vec<_> = found.iter().map(|found| hidl_compiler::told(&found.message, found.suggestion.as_deref())).collect();
        match says {
            None => assert!(messages.is_empty(), "{line}: {messages:?}"),
            Some(says) => assert!(messages.len() == 1 && messages[0].contains(says), "{line}: {messages:?}"),
        }
    }
    app.set_file(SCENE, "scene 2d
entity Start { SpawnPoint point {  } }").unwrap();
    let offers = completes(&app, SCENE, "point { ");
    assert!(offers.contains_key("team") && !offers.contains_key("entity"), "{offers:?}");
}

/// The engine would lose a component that a script puts another one in place of.
#[test]
fn a_component_is_changed_by_its_fields() {
    let mut app = project();
    app.set_file("scenes/Hall.scene.hor", "scene 2d
entity Hero { Health health {}, Healing healing {} }").unwrap();
    let path = "scripts/Healing.hor";
    for (line, says) in [
        ("me.health.current = 3;", None),
        ("let health = me.health; health.current += 1;", None),
        ("me.health = Health { current: 3 };", Some("'health' is read-only. Set its fields, for example `me.health.current`.")),
        ("scene.Hero.health = Health { current: 3 };", Some("Set its fields, for example `scene.Hero.health.current`.")),
        ("for one in world.all(Health) { one.entity = me; }", Some("'entity' is read-only.")),
    ] {
        let script = format!(
            "component Health {{ current: int = 2, max: int = 3 }}
behaviour Healing {{
    expects {{ health: Health }}
    on ready {{ {line} }}
}}"
        );
        app.set_file(path, script.as_str()).unwrap();
        let found: Vec<_> = app.diagnostics(path).unwrap().iter().map(|found| found.message.clone()).collect();
        match says {
            None => assert!(found.is_empty(), "{line}: {found:?}"),
            Some(says) => assert!(found.len() == 1 && found[0].contains(says), "{line}: {found:?}"),
        }
    }
}

#[test]
fn a_materials_wear_effects_can_be_read_but_cannot_be_changed_in_a_script() {
    let mut app = Analysis::new();
    app.set_file("project.hor", "project { name: \"Wear\", namespace: Wear, layers: [world, actors] }").unwrap();
    app.set_file(
        "scenes/Main.scene.hor",
        "scene 3d\nentity Thing { Material3D coat { wear: { effects: [{ effect: scuffs, amount: 0.37 }] } }, Path3D path { widths: [1, 2] } }",
    ).unwrap();
    let path = "scripts/Probe.hor";
    let mut said = |line: &str| {
        app.set_file(path, &format!("behaviour Probe {{ on ready {{ {line} }} }}")).unwrap();
        app.findings_3d(path).unwrap()
    };
    for line in [
        "let effect = scene.Thing.coat.wear.effects[0].effect;",
        "scene.Thing.coat.wear.amount = 0.65;",
        "scene.Thing.path.widths.push(1.0);",
        "var worn = scene.Thing.coat.wear.effects; worn = worn.filter(effect => effect.enabled); worn.pop();",
    ] {
        let found = said(line);
        assert!(found.is_empty(), "{line}: {found:?}");
    }
    for line in [
        "scene.Thing.coat.wear.effects = [];",
        "scene.Thing.coat.wear.effects[0].amount = 0.9;",
        "scene.Thing.coat.wear.effects[0].amount += 0.1;",
        "scene.Thing.coat.wear.effects[0] = scene.Thing.coat.wear.effects[0];",
        "scene.Thing.coat.wear.effects.push(scene.Thing.coat.wear.effects[0]);",
        "scene.Thing.coat.wear.effects.remove(0);",
        "scene.Thing.coat.wear.effects.pop();",
        "scene.Thing.coat.wear.effects.clear();",
        "let effects = scene.Thing.coat.wear.effects; effects.pop();",
        "let effects: list<WearEffect3D> = scene.Thing.coat.wear.effects; effects[0].amount = 0.8;",
        "var worn = scene.Thing.coat.wear.effects.filter(effect => effect.enabled); worn = scene.Thing.coat.wear.effects; worn.pop();",
    ] {
        let found = said(line);
        assert!(matches!(&found[..], [one] if one.code == "T010" && one.message == "'effects' is read-only."), "{line}: {found:?}");
    }
    let found = said("let effect = scene.Thing.coat.wear.effects[0]; effect.amount = 0.9;");
    assert!(matches!(&found[..], [one] if one.code == "T010" && one.message == "'amount' is read-only."), "{found:?}");
}

/// `tags` is a list of names of the project, and what isn't one is said where it stands.
#[test]
fn what_is_wrong_with_tags_is_said() {
    const PROJECT: &str = "project {
    name: \"Arena\",
    namespace: Arena,
    version: 0.1.0,
    layers: [game],
    tags: [player, night],
}
";
    for (line, says) in [
        ("tags: [player, night]", None),
        ("tags: []", None),
        ("tags: [player, nigth]", Some("night")),
        ("tags: player", Some("[")),
        ("tags: [\"player\"]", Some("player")),
        ("tag: player", Some("tags")),
    ] {
        let mut app = project();
        app.set_file("project.hor", PROJECT).unwrap();
        app.set_file(SCENE, &format!("scene 2d\nentity Lamp {{ {line} }}")).unwrap();
        let found = app.diagnostics(SCENE).unwrap();
        let messages: Vec<_> = found.iter().map(|found| hidl_compiler::told(&found.message, found.suggestion.as_deref())).collect();
        match says {
            None => assert!(messages.is_empty(), "{line}: {messages:?}"),
            Some(says) => assert!(messages.len() == 1 && messages[0].contains(says), "{line}: {messages:?}"),
        }
    }
}

#[test]
fn cached_completion_p95_is_under_fifty_milliseconds() {
    let mut app = project();
    for i in 0..60 {
        app.set_file(&format!("scenes/arena_{i}.scene.hor"), ARENA)
            .unwrap();
    }
    let position = pos(&app, SCRIPT, "nodes.Muzzle.", "nodes.Muzzle.".len());
    assert!(!app.completions(SCRIPT, position).unwrap().is_empty());
    let mut timings = (0..80)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(app.completions(SCRIPT, position).unwrap());
            start.elapsed()
        })
        .collect::<Vec<_>>();
    timings.sort_unstable();
    let p95 = timings[75];
    assert!(p95 < Duration::from_millis(50), "p95: {p95:?}");
}

#[test]
fn project_ignores_cyclic_bases_and_resolves_nested_variant_removals() {
    let mut app = project();
    app.set_file("prefabs/variant.prefab.hor", "prefab 2d\nentity Variant: prefabs.player { remove body, entity Muzzle { Sprite2D flash {} } }").unwrap();
    app.set_file(
        "prefabs/loop.prefab.hor",
        "prefab 2d\nentity A: prefabs.loop {}",
    )
    .unwrap();
    let variant = &app
        .prefab_schema("prefabs/variant.prefab.hor")
        .unwrap()
        .unwrap()["Variant"];
    assert!(!variant.components.contains_key("body"));
    assert!(variant.children["Muzzle"].components.contains_key("pose"));
    assert!(variant.children["Muzzle"].components.contains_key("flash"));
    assert!(
        app.diagnostics("prefabs/loop.prefab.hor")
            .unwrap()
            .iter()
            .any(|issue| issue.code == "T023")
    );

    let counts = app.counts(PREFAB);
    let script = app.text(SCRIPT).unwrap().to_owned();
    app.set_file(SCRIPT, format!("{script}\n// unrelated text"))
        .unwrap();
    assert_eq!(
        app.prefab_schema(SCENE).unwrap().unwrap()["Hero"].components["sprite"].ty,
        "Sprite2D"
    );
    assert_eq!(app.counts(PREFAB).parse, counts.parse);

    let fixes = app
        .code_actions(
            SCRIPT,
            Range {
                start: Position::default(),
                end: Position::new(3, 0),
            },
        )
        .unwrap();
    assert!(
        !fixes
            .iter()
            .any(|fix| fix.title.contains("Attach behaviour"))
    );
}

#[test]
fn a_prefab_named_by_its_file_is_the_same_prefab() {
    let mut app = project();
    app.set_file(SCENE, ARENA.replace("prefabs.player", "\"prefabs/player.prefab.hor\"")).unwrap();
    assert_eq!(app.diagnostics(SCENE).unwrap(), []);
    assert_eq!(app.prefab_schema(SCENE).unwrap().unwrap()["Hero"].components["sprite"].ty, "Sprite2D");
    // Its overrides are found, and it opens the file wherever one clicks.
    assert_eq!(app.goto(SCENE, pos(&app, SCENE, "Muzzle", 1)).unwrap().unwrap().path, PREFAB);
    for offset in [0, 10, 27] {
        let found = app.goto(SCENE, pos(&app, SCENE, "\"prefabs/", offset)).unwrap().unwrap();
        assert_eq!(found.path, PREFAB);
    }
    let used = app.references(SCRIPT, pos(&app, SCRIPT, "prefabs.player", 10)).unwrap();
    assert!(used.iter().any(|place| place.path == SCENE), "{used:?}");
    // The entity is renamed in it as before, and the name of the file is not an entity.
    let edit = app.rename(SCRIPT, pos(&app, SCRIPT, "nodes.Muzzle", 8), "Barrel").unwrap().unwrap();
    assert_eq!(edit.changes.len(), 3);
    assert!(app.rename(SCENE, pos(&app, SCENE, "\"prefabs/", 4), "Barrel").unwrap().is_none());

    app.set_file("prefabs/old.prefab.hor", "let prefab = { name: \"Old\" };").unwrap();
    for (file, issues) in [("player", 1), ("prefabs.player", 0), ("prefabs/old.prefab.hor", 0), ("scenes/arena.scene.hor", 1), ("gone", 1)] {
        app.set_file("scenes/other.scene.hor", format!("scene 2d\nentity A : \"{file}\" {{}}")).unwrap();
        let found = app.diagnostics("scenes/other.scene.hor").unwrap();
        assert_eq!(found.len(), issues, "{file} {found:?}");
    }
    // Beside the document comes first.
    app.set_file("scenes/player.prefab.hor", "prefab 2d\nentity Player { Light2D glow {} }").unwrap();
    app.set_file("scenes/other.scene.hor", "scene 2d\nentity A : \"player.prefab.hor\" {}").unwrap();
    assert!(app.prefab_schema("scenes/other.scene.hor").unwrap().unwrap()["A"].components.contains_key("glow"));
}

#[test]
fn a_quoted_name_is_renamed_with_its_quotes() {
    let mut app = project();
    app.set_file(PREFAB, PLAYER.replace("entity HealthBar", "entity \"Health Bar\"")).unwrap();
    app.set_file(SCENE, ARENA.replace("Muzzle.pose", "\"Health Bar\".art.flip_x: true,\n Muzzle.pose")).unwrap();
    app.set_file(SCRIPT, CONTROLLER.replace("HealthBar.art.texture", "Muzzle.pose.lookahead")).unwrap();
    assert_eq!(app.diagnostics(SCENE).unwrap(), []);
    let at = pos(&app, SCENE, "\"Health Bar\"", 4);
    let (range, name) = app.prepare_rename(SCENE, at).unwrap().unwrap();
    assert_eq!((range.end.character - range.start.character, name.as_str()), (12, "Health Bar"));
    for (new, written) in [("Life", "Life"), ("Life Bar", "\"Life Bar\""), ("a \"b\"", "\"a \\\"b\\\"\"")] {
        let edit = app.rename(SCENE, at, new).unwrap().unwrap();
        assert_eq!(edit.changes.keys().collect::<Vec<_>>(), [PREFAB, SCENE]);
        assert!(edit.changes.values().flatten().all(|edit| edit.new_text == written && edit.range.end.character - edit.range.start.character == 12));
    }
    for refused in ["", " ", "a.b", "Muzzle", "a\nb"] {
        assert!(app.rename(SCENE, at, refused).unwrap().is_none(), "{refused:?}");
    }
    // A script could not name it any more.
    assert!(app.rename(SCRIPT, pos(&app, SCRIPT, "nodes.Muzzle", 8), "My Muzzle").unwrap().is_none());

    // A script isn't offered what it can't write, and a document gets the quotes.
    assert!(!completes(&app, SCRIPT, "nodes.").keys().any(|name| name.contains("Health")));
    let scene = ARENA.replace("    Muzzle.pose", "    \n    Muzzle.pose");
    app.set_file(SCENE, scene).unwrap();
    let offered = completes(&app, SCENE, "prefabs.player {\n    ");
    assert!(offered.contains_key("\"Health Bar\""), "{offered:?}");
}

/// A project whose only behaviour does `body` when its scene begins.
fn doing(body: &str) -> Analysis {
    let mut app = project();
    app.set_asset_file("assets/audio/coin.wav", true).unwrap();
    app.set_asset_file("assets/sprites/coin.png", true).unwrap();
    app.set_file(SCRIPT, format!("behaviour PlayerController for prefabs.player {{ on ready {{ {body} }} }}")).unwrap();
    app
}

fn said(body: &str) -> Vec<String> {
    let findings = doing(body).findings_3d(SCRIPT).unwrap();
    findings.into_iter().map(|finding| finding.message.clone()).collect()
}

#[test]
fn a_sound_is_looked_for_in_the_project() {
    assert_eq!(said("play_sound(\"assets/audio/coin.wav\", at: me.position, bus: effects);"), [""; 0]);
    assert_eq!(
        said("play_sound(\"assets/audio/coins.wav\");"),
        ["File 'assets/audio/coins.wav' not found in the project. Did you mean 'assets/audio/coin.wav'?"]
    );
    let image = said("play_sound(audio: \"assets/sprites/coin.png\");");
    assert!(image[0].starts_with("'assets/sprites/coin.png' isn't a sound."), "{image:?}");
    let bus = said("play_sound(\"assets/audio/coin.wav\", bus: loud);");
    assert!(bus[0].starts_with("'loud' not found."), "{bus:?}");
}

#[test]
fn a_document_names_a_file_by_its_path() {
    let mut app = project();
    let coin = |asset: &str| format!("prefab 2d\nentity Coin {{ Sprite2D sprite {{ asset: {asset} }} }}\n");
    app.set_asset_file("assets/sprites/coin.png", true).unwrap();
    let mut said = |asset: &str| {
        app.set_file("prefabs/coin.prefab.hor", coin(asset)).unwrap();
        let found = app.diagnostics("prefabs/coin.prefab.hor").unwrap();
        found.into_iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!(said("\"assets/sprites/coin.png\""), [""; 0]);
    let named = said("assets.sprites.coin");
    assert!(named.len() == 1 && named[0].starts_with("'asset' must be a file path in quotes"), "{named:?}");
    // The game looks nowhere else, so the check doesn't either.
    assert_eq!(said("\"sprites/coin.png\"").len(), 1);
}

/// Hex publishes from a copy of the project that has its scripts, scenes, prefabs and layouts, and nothing else.
#[test]
fn a_copy_without_assets_misses_none_of_them() {
    let sprite = |asset: &str| format!("prefab 2d\nentity Coin {{ Sprite2D sprite {{ asset: \"{asset}\" }} }}\n");
    let map = |asset: &str| format!("prefab 2d\nentity Cave {{ Tilemap2D map {{ asset: \"{asset}\" }} }}\n");
    let documents = [
        ("assets/coin.png", sprite("assets/coin.png")),
        ("assets/coin.sheet.hor", sprite("assets/coin.sheet.hor")),
        ("assets/cave.tmx", map("assets/cave.tmx")),
        ("assets/cave.tiles.hor", map("assets/cave.tiles.hor")),
    ];
    for (asset, document) in documents {
        let said = |others: &[&str]| {
            let mut app = project();
            for other in others {
                app.set_asset_file(other, true).unwrap();
            }
            app.set_file("prefabs/coin.prefab.hor", document.as_str()).unwrap();
            let found = app.diagnostics("prefabs/coin.prefab.hor").unwrap();
            found.into_iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
        };
        assert_eq!(said(&[]), [""; 0], "{asset}");
        assert_eq!(said(&["assets/other.png", asset]), [""; 0], "{asset}");
        assert_eq!(said(&["assets/other.png"]).len(), 1, "{asset}");
    }
}

#[test]
fn a_file_is_missing_also_where_there_are_none_at_all() {
    let mut app = project();
    app.set_file("prefabs/coin.prefab.hor", "prefab 2d\nentity Coin { Sprite2D sprite { asset: \"assets/coin.png\" } }").unwrap();
    assert!(app.diagnostics("prefabs/coin.prefab.hor").unwrap().is_empty());
    app.set_has_all_assets(true).unwrap();
    let found = app.diagnostics("prefabs/coin.prefab.hor").unwrap();
    assert!(found.len() == 1 && found[0].code == "T019", "{found:?}");
}

/// The game refuses each of these. `horizon-check-tests` of Horizon compares the two with many more.
#[test]
fn a_value_is_refused_that_the_game_can_not_take() {
    let mut app = Analysis::new();
    app.set_file("project.hor", "project { name: \"A\", version: 0.1.0, layers: [world], tags: [] }").unwrap();
    app.set_file("scripts/data.hor", "enum Way { up, nope }
        union Trip { stay, walk(steps: int) }
        struct Pack { a: int = 0 }
        component Data { way: Way = Way.up, trip: Trip = Trip.stay, ways: list<Way> = [], count: int = 0, small: u8 = 0, pack: Pack? = null,
            prices: map<text, float> = {}, stops: list<list<float>> = [], any: dynamic = null }").unwrap();
    app.set_asset_file("assets/cave.tmx", true).unwrap();
    app.set_package_roots(&[""]).unwrap();
    let mut said = |inside: &str| {
        app.set_file("scenes/a.scene.hor", format!("scene 2d\nentity A {{ {inside} }}\n")).unwrap();
        let found = app.diagnostics("scenes/a.scene.hor").unwrap();
        found.iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    for right in [
        "Data data { way: nope, trip: stay, ways: [up, nope], count: -3, small: 255, pack: null }",
        "Data data { prices: { bread: 2, wine: 2.5 }, stops: [[1, 2.5], []], any: { a: [1, up] } }",
        "RigidBody2D body { mask: [1, world], layer: 0xffffffff, collision_group: -1 }",
        "ParticleEmitter2D dust { max_particles: 1, seed: 5_000_000_000 }",
        "Tilemap2D map { asset: \"assets/cave.tmx\" }, inherit_parent: false",
    ] {
        assert_eq!(said(right), [""; 0], "{right}");
    }
    for (wrong, message) in [
        ("Data data { way: 1 }", "'way' must be a name of Way, found a number."),
        ("Data data { way: Way.nope }", "Enum cases are written without the type in a document: `nope`."),
        ("Data data { trip: walk }", "`walk` of Trip has values and can't be written in a document."),
        ("Data data { ways: [up, 3] }", "'ways[1]' must be a name of Way, found a number."),
        ("Data data { count: 1.5 }", "'count' must be an integer, found 1.5."),
        ("Data data { small: 256 }", "'small' must be from 0 to 255, found 256."),
        ("Data data { pack: { a: 1 } }", "Values of type `Pack` can't be written in a document. Set 'pack' in a script."),
        ("Data data { prices: [1, 2] }", "'prices' must be a map, for example `{ first: 1 }`, found a list."),
        ("Data data { prices: { bread: \"2\" } }", "'prices.bread' must be a number, found text."),
        ("Data data { stops: [1] }", "'stops[0]' must be a list of numbers, for example `[4, 2.5]`, found a number."),
        ("RigidBody2D body { mask: (1, 2) }", "'mask' must be a list of layers in `[ ]`, for example `[1, 3]`."),
        ("RigidBody2D body { collision_group: 0xff8800ff }", "'collision_group' must be from -2147483648 to 2147483647, found 4287103231."),
        ("ParticleEmitter2D dust { max_particles: 0 }", "'max_particles' must be from 1 to 1048576, found 0."),
        ("ParticleEmitter2D dust { asset: dust }", "'asset' must be a file path in quotes, for example `\"assets/sprites/coin.png\"`."),
        ("Tilemap2D map { opacity: 0.5 }", "Tilemap2D requires a value for `asset`."),
        ("Tilemap2D map { asset: \"\" }", "Tilemap2D requires a value for `asset`."),
        ("ParticleEmitter2D dust { sorting_layer: all }", "project.hor has no layer 'all'. Available: default, world."),
        ("Transform2D pose {}", "Unknown component 'Transform2D'. Position and rotation are fields of the entity: `entity Lamp { position: (0, 4), rotation: 90deg }`."),
    ] {
        assert_eq!(said(wrong), [message], "{wrong}");
    }
    let said = said("RigidBody2D body { layer: -1 }");
    assert!(said.len() == 1 && said[0].contains("an integer from 0 to 4294967295"), "{said:?}");
}

#[test]
fn a_map_without_its_file_is_told_where_it_is_placed() {
    let mut app = project();
    app.set_file("prefabs/cave.prefab.hor", "prefab 2d\nentity Cave { Tilemap2D map {} }").unwrap();
    let mut said = |scene: &str| {
        app.set_file(SCENE, format!("scene 2d\n{scene}")).unwrap();
        let found = app.diagnostics(SCENE).unwrap();
        found.iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!(said("entity A: prefabs.cave { }"), ["Tilemap2D requires a value for `asset`."]);
    assert_eq!(said("entity A { entity B: prefabs.cave { } }").len(), 1);
    assert_eq!(said("entity A: prefabs.cave { map.asset: \"assets/cave.tmx\" }"), [""; 0]);
    assert_eq!(said("entity A: prefabs.cave { remove map }"), [""; 0]);
}

#[test]
fn a_field_with_a_question_mark_takes_null() {
    let mut app = project();
    app.set_file(SCRIPT, "behaviour PlayerController(limit: float? = 3, reach: float = 3) for prefabs.player {}").unwrap();
    let mut said = |field: &str| {
        app.set_file(SCENE, format!("scene 2d\nentity Hero: prefabs.player {{ controller.{field} }}\n")).unwrap();
        let found = app.diagnostics(SCENE).unwrap();
        found.into_iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!(said("limit: null"), [""; 0]);
    assert_eq!(said("limit: 5"), [""; 0]);
    assert_eq!(said("limit: true"), ["'limit' must be a number, found a boolean."]);
    assert_eq!(said("reach: null"), ["'reach' must be a number, found null."]);
}

#[test]
fn a_scene_has_weather_water_and_weight() {
    let mut app = Analysis::new();
    let mut said = |inside: &str| {
        let scene = "scenes/Main.scene.hor";
        app.set_file(scene, format!("scene 3d\nentity Thing {{\n    {inside}\n}}\n")).unwrap();
        let found = app.diagnostics(scene).unwrap();
        found.into_iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    for fine in [
        "Environment3D world { wind: { strength: 0.4, direction: 30deg, gusts: 0 }, weather: { rain: 0.2, snow: 0, fog: 0.3, clouds: 0.3, temperature: -5, thunder: 1, dry_time: 60, volume: 0 } },",
        "Water3D water { size: (80, 6, 50), shape: disc, waves: 0, visibility: 2, color: (0.19, 0.44, 0.41), foam: 0 },",
        "Environment3D world { weather: { rain: 1, volume: 0.5 }, fog: {} },",
        "Path3D path { points: [(0, 0, 0), (12, -0.5, 3), (20, -1, 3)], widths: [4, 2.5], width: 3 }, River3D brook { depth: 0.6, speed: 1.5, turbulence: 2.5, rise: 0.4, visibility: 2, color: 0x305040, foam: 0, carves_terrain: false, bank_width: 3 },",
        "Path3D path { widths: [4, 2.5] },",
        "Path3D path {}, Road3D way { shoulder: 2, terrain_layer: \"earth\", shapes_terrain: true, follows_terrain: false, slope_limit: 8deg }, PathMesh3D posts { model: \"fence.glb\", side: both, edge_distance: 1, spacing: 4, ground_offset: -0.1, follow_slope: false, collision: false },",
        "TerrainHole3D cellar { shape: disc, size: (3, 5) },",
        "Path3D path { points: [(0, 0, 0), (4, 0, 0), (4, 0, 4)], closed: true }, PathMesh3D posts { model: \"fence.glb\" },",
        "Path3D path { widths: [], points: [(0, 0, 0), (4, 0, 0), (4, 0, 4)], closed: true, corners: sharp },",
        "RigidBody3D body { hollow: 0.8, wind: 0, friction: 0 }, Collider3D hull { surface: metal },",
        "RigidBody3D body { mass: null, friction: null }, Collider3D hull {},",
        "Environment3D world { lod_error: 1.5, triangle_budget: 2000000, lod_distance: null },",
        "PrototypeBlock3D block {}, Breakable3D breaks { chunks: 48, strength: 2.5, seed: 7, interior: \"assets/brick.png\" },",
        "PrototypeBlock3D block {}, Breakable3D breaks { pattern: point, center: (0, 1, 0), repair: true, thickness: 0.05, anchored: [(0, 0, 0)], lifetime: 20 },",
        "Environment3D world { grading: { tonemap: reinhard, lift: (0, 0, 0.1), lut: \"warm.cube\", lut_intensity: 0.5 }, exposure: { histogram_clip: 0.45 } },",
        "Camera3D eye { focal_length: 85, aperture: 1.4, focus_distance: 3.5, bokeh_blades: 7, vignette: 1, lens_dirt_intensity: 0.4 },",
        "Camera3D eye { fov: 55deg, aperture: null, bokeh_blades: 0 },",
        "Footsteps3D steps {}, FootstepSound3D sound { surface: gravel, audio: \"gravel.ogg\" }, FootstepSound3D rest { surface: any, audio: \"stone.ogg\" },",
    ] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    for (wrong, what) in [("chunks: 1", "'chunks' must be from 2 to 256"), ("pieces: 48", "Breakable3D has no field 'pieces'")] {
        let found = said(&format!("PrototypeBlock3D block {{}}, Breakable3D breaks {{ {wrong} }},"));
        assert!(found.len() == 1 && found[0].contains(what), "{wrong} {found:?}");
    }
    let above = |name: &str| vec![format!("'{name}' must be greater than 0, or omitted.")];
    assert_eq!(said("RigidBody3D body { mass: 0 }, Collider3D hull {},"), above("mass"));
    assert_eq!(said("RigidBody3D body { mass: -2 }, Collider3D hull {},"), above("mass"));
    assert_eq!(said("Environment3D world { lod_error: 0 },"), above("lod_error"));
    assert_eq!(said("Environment3D world { triangle_budget: 0 },"), above("triangle_budget"));
    for (wrong, what) in [
        ("aperture: 0", "'aperture' must be greater than 0, or omitted."),
        ("focal_length: -50", "'focal_length' must be greater than 0, or omitted."),
        ("fov: 60deg, focal_length: 50", "'fov' and 'focal_length' set the same value. Use only one of them."),
        ("focus_distance: 0", "'focus_distance' must be greater than 0."),
        ("bokeh_blades: 3", "'bokeh_blades' must be 0 (round aperture), or 5 or more."),
        ("bokeh_blades: 13", "'bokeh_blades' must be from 0 to 12, found 13."),
        ("vignette: 2", "'vignette' must be from 0 to 1, found 2."),
        ("motion_blur: -0.5", "'motion_blur' must be from 0 to 1, found -0.5."),
    ] {
        assert_eq!(said(&format!("Camera3D eye {{ {wrong} }},")), [what], "{wrong}");
    }
    let back = "'anisotropy' must be from -1 to 1, found -1.5.";
    assert_eq!(said("Environment3D world { fog: { anisotropy: -1.5 } },"), [back]);
    assert_eq!(said("Environment3D world { fog: { anisotropy: -1 }, grading: { white_tint: 1 } },"), [""; 0]);
    assert_eq!(said("Environment3D world { fog: { shafts: 3 } },"), ["'shafts' must be from 0 to 2, found 3."]);
    assert_eq!(said("FogVolume3D mist { shape: sphere, size: (4, 2, 4), density: 0.2, color: 0xd8e4f0, edge_fade: 1 },"), [""; 0]);
    assert_eq!(said("FogVolume3D mist { edge_fade: 1.5 },"), ["'edge_fade' must be from 0 to 1, found 1.5."]);
    for (variants, wrong) in [(1, None), (4, None), (2, Some("'variants' must be 1 or 4.")), (8, Some("'variants' must be from 1 to 4, found 8."))] {
        let layer = format!("PrototypeBlock3D block {{}}, Terrain3D ground {{}}, TerrainLayer3D floor {{ variants: {variants} }},");
        assert_eq!(said(&layer), Vec::from_iter(wrong), "{variants}");
    }
    let clip = "'histogram_clip' must be from 0 to 0.45, found 0.5.";
    assert_eq!(said("Environment3D world { exposure: { histogram_clip: 0.5 } },"), [clip]);
    for (wrong, what) in [
        ("points: [(0, 0, 0)]", "'points' requires at least 2 items, found 1."),
        ("points: (0, 0, 0)", "'points' must be a list of points, for example `[(0, 0, 0), (4, 0, 0)]`, found a vector."),
        ("points: [(0, 0, 0), (1, 2)]", "'points[1]' must be three numbers like (1, 2, 3), found a vector of 2."),
        ("points: [(0, 0, 0), 4]", "'points[1]' must be three numbers like (1, 2, 3), found a number."),
        ("widths: 4", "'widths' must be a list of numbers, for example `[4, 2.5]`, found a number."),
        ("widths: [4, 0]", "All values of 'widths' must be greater than 0."),
        ("widths: [4, 2, 1]", "'widths' has 3 items, but 'points' only has 2."),
        ("points: [(0, 0, 0), (1, 0, 0), (2, 0, 0)], widths: [4, 2, 1, 1]", "'widths' has 4 items, but 'points' only has 3."),
        ("width: 0", "'width' must be greater than 0."),
        ("points: [(4, 0, 0), (4.0, 0, 0)]", "A path requires at least two points in different places, found 1."),
        ("closed: true, points: [(0, 0, 0), (4, 0, 0)]", "A `closed` path requires at least three points in different places, found 2."),
        ("closed: true, points: [(0, 0, 0), (4, 0, 0), (0, 0, 0)]", "A `closed` path requires at least three points in different places, found 2."),
    ] {
        assert_eq!(said(&format!("Path3D path {{ {wrong} }},")), [what], "{wrong}");
    }
    assert_eq!(said("Path3D path {}, River3D brook { depth: -1 },"), ["'depth' must be greater than 0."]);
    let wild = "'turbulence' must be from 0 to 3, found 4.";
    assert_eq!(said("Path3D path {}, River3D brook { turbulence: 4 },"), [wild]);
    assert_eq!(said("River3D brook {},"), ["'Thing' has a `River3D` but no `Path3D`, so it can't flow anywhere. Add a `Path3D` to 'Thing'."]);
    assert_eq!(said("Path3D path {}, Path3D other {},"), ["An entity can only have one `Path3D`. This one already has 'path'."]);
    let round = "River3D brook {}, Path3D path { points: [(0, 0, 0), (4, 0, 0), (4, 0, 4)], closed: true },";
    assert_eq!(said(round), ["A river can't use a `closed` `Path3D`."]);
    // What nothing does anything with is not there.
    for (wrong, what) in [
        ("Weather weather { rain: 0.3 },", "Unknown component 'Weather'"),
        ("Environment3D world { weather: { storm: 1 } },", "Environment3D.weather has no field 'storm'"),
        ("Collider3D hull { surface: any },", "any"),
        ("Footsteps3D steps {}, FootstepSound3D sound { surface: \"old_planks\", audio: \"planks.ogg\" },", "old_planks"),
    ] {
        let found = said(wrong);
        assert!(found.len() == 1 && found[0].contains(what), "{wrong} {found:?}");
    }
}

#[test]
fn the_settings_of_a_scene_are_known() {
    let mut app = Analysis::new();
    let mut said = |inside: &str| {
        let scene = "scenes/Main.scene.hor";
        app.set_file(scene, format!("scene {inside} }}\nentity Thing {{}}\n")).unwrap();
        let found = app.diagnostics(scene).unwrap();
        found.into_iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    for fine in ["2d\nsettings { gravity: (0, -980), clear: 0x203040, tick_rate: 120", "3d\nsettings { gravity: (0, -9.81, 0)", "3d\nsettings {"] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    let clear = "'clear' must be an RGB color such as `0x203040`. Transparency isn't supported.";
    for (wrong, message) in [
        ("3d\nsettings { gravitty: (0, -9.81, 0)", "Unknown scene setting 'gravitty'."),
        ("2d\nsettings { friction: 1", "Unknown scene setting 'friction'. Available: clear, gravity, tick_rate."),
        ("3d\nsettings { gravity: (0, -980)", "'gravity' must be three numbers like (1, 2, 3), found a vector of 2."),
        ("2d\nsettings { gravity: -980", "'gravity' must be two numbers like (1, 2), found a number."),
        ("2d\nsettings { tick_rate: 0", "'tick_rate' must be from 1 to 1000, found 0."),
        ("2d\nsettings { tick_rate: 59.5", "'tick_rate' must be an integer, found 59.5."),
        ("2d\nsettings { clear: 0xff203040", clear),
        ("2d\nsettings { clear: (0.1, 0.2, 0.3)", clear),
    ] {
        assert_eq!(said(wrong), [message], "{wrong}");
    }
}

#[test]
fn a_list_of_points_is_offered_with_a_stop_at_each_number() {
    let mut app = Analysis::new();
    let scene = "scenes/Main.scene.hor";
    app.set_file(scene, "scene 3d\nentity Brook {\n    Path3D path { points: , widths:  }\n}\n").unwrap();
    for (after, label, snippet) in [
        ("points: ", "[(0, 0, 0), (4, 0, 0)]", "[(${1:0}, ${2:0}, ${3:0}), (${4:4}, ${5:0}, ${6:0})]"),
        ("widths: ", "[1]", "[${1:1}]"),
    ] {
        let offers = app.completions(scene, pos(&app, scene, after, after.len())).unwrap();
        let offer = offers.iter().find(|offer| offer.candidate.label == label).unwrap_or_else(|| panic!("{after}"));
        assert_eq!(offer.candidate.insert_text.as_deref(), Some(snippet));
    }
}

/// What the check says about a document in a project with the prefab `sky`, which has fog and weather.
fn said_beside_a_sky(document: &str) -> Vec<String> {
    let mut app = Analysis::new();
    let sky = "prefab 3d\nentity Sky {\n    Environment3D environment {\n        fog: { density: 0.02, height: 2 },\n        weather: { rain: 0.3 },\n    },\n}\n";
    app.set_file("prefabs/sky.prefab.hor", sky).unwrap();
    app.set_file("scenes/Main.scene.hor", document).unwrap();
    let found = app.diagnostics("scenes/Main.scene.hor").unwrap();
    found.into_iter().map(|finding| hidl_compiler::told(&finding.message, finding.suggestion.as_deref())).collect()
}

#[test]
fn fields_that_belong_together_stand_in_a_block() {
    let said = |inside: &str| said_beside_a_sky(&format!("scene 3d\nentity Sky {{\n    Environment3D world {{ {inside} }},\n}}\n"));
    for (wrong, what) in [
        ("fog.density: 0.4", "Fields of `fog` belong in its block, for example `fog: { density: 0.4 }`."),
        ("fog: 0.4", "'fog' is a group of fields and must be a block, for example `fog: { density: 0.4 }`."),
        ("sky: color", "'sky' is a group of fields and must be a block, for example `sky: { mode: color }`."),
        ("bloom: false", "'bloom' is a group of fields and must be a block, for example `bloom: { intensity: 0 }`."),
        ("fog_height: 4", "'fog_height' belongs in the block of `fog`, for example `fog: { height: 0 }`."),
        ("rain: 0.5", "'rain' belongs in the block of `weather`, for example `weather: { rain: 0 }`."),
        ("fog: { rain: 0.5 }", "'rain' belongs in the block of `weather`, for example `weather: { rain: 0 }`."),
        ("fog: { quality: cinematic }", "'quality' belongs next to `fog`, not in its block."),
        ("fog: { densty: 0.4 }", "Environment3D.fog has no field 'densty'. Did you mean 'density'?"),
        ("fog: { density: thick }", "'density' must be a number, found text."),
        ("wind: { direction: 30 }", "'direction' must be an angle, found a number. Use `30deg`."),
        ("sky: { mode: colour }", "'colour' not found. Did you mean 'color'?"),
        ("sky: { mode: colorful }", "'colorful' not found. Available: atmosphere, color, none."),
        ("fog: { density: 0.4, density: 0.2 }", "Duplicate 'density'."),
    ] {
        assert_eq!(said(wrong), [what], "{wrong}");
    }
}

#[test]
fn a_line_of_an_instance_changes_one_value_of_a_group() {
    let said = |line: &str| said_beside_a_sky(&format!("scene 3d\nentity Sky : prefabs.sky {{\n    {line},\n}}\n"));
    for fine in ["environment.fog.density: 0.4", "environment.weather.fog: 0.4", "environment.wind.strength: 1", "environment.quality: cinematic"] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    for (wrong, what) in [
        ("environment.fog: { density: 0.4 }", "An override sets one value of a group, for example `environment.fog.density: 0.4`."),
        ("environment.fog: 0.4", "An override sets one value of a group, for example `environment.fog.density: 0.4`."),
        ("environment.fog_density: 0.4", "Use 'fog.density' instead of 'fog_density'."),
        ("environment.fog.thickness: 0.4", "Environment3D.fog has no field 'thickness'. Available: anisotropy, color, density, falloff, height, shafts."),
        ("environment.fog.density: true", "'density' must be a number, found a boolean."),
        ("environment.fog.color.r: 1", "An override sets a whole field, `environment.fog.color: …`, not a part of it."),
    ] {
        assert_eq!(said(wrong), [what], "{wrong}");
    }
    // One in an entity further in, in the same way.
    let deep = "scene 3d\nentity World : prefabs.world {\n    Sky.environment.fog.density: 0.4,\n    Sky.environment.fog.densty: 0.4,\n}\n";
    let mut app = Analysis::new();
    let world = "prefab 3d\nentity World {\n    entity Sky {\n        Environment3D environment {},\n    }\n}\n";
    app.set_file("prefabs/world.prefab.hor", world).unwrap();
    app.set_file("scenes/Main.scene.hor", deep).unwrap();
    let found = app.diagnostics("scenes/Main.scene.hor").unwrap();
    assert_eq!((found.len(), &*found[0].message), (1, "Environment3D.fog has no field 'densty'."));
    assert_eq!(found[0].suggestion.as_deref(), Some("density"));
}

#[test]
fn a_script_sets_what_is_in_a_group() {
    let mut app = Analysis::new();
    let scene = "scene 3d\nentity Sky {\n    Environment3D environment {},\n    Asking asking {},\n}\n";
    app.set_file("scenes/Main.scene.hor", scene).unwrap();
    let mut said = |inside: &str| {
        app.set_file("scripts/Asking.hor", format!("behaviour Asking {{\n    {inside}\n}}\n")).unwrap();
        let found = app.findings_3d("scripts/Asking.hor").unwrap();
        found.into_iter().map(|finding| finding.full()).collect::<Vec<_>>()
    };
    for fine in [
        "on ready { environment.fog.density = 0.4; environment.gi.mode = probes; environment.quality = cinematic; }",
        "on ready { let fog = environment.fog; fog.density += 0.1; fog.color = 0xc0c8d0; }",
        "on ready { await tween(environment.fog.density, to: 0.4, time: 2s); }",
        "expects { sky: Environment3D } on ready { me.sky.bloom.intensity = 0; me.sky.wind.direction = 30deg; }",
        "on fixed_tick(dt) { if environment.weather.rain > 0.5 { environment.exposure.bias = -0.5; } }",
    ] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    for (wrong, what) in [
        ("on ready { environment.fog = null; }", "'fog' is a group of fields and can't be assigned. Set its fields, for example `environment.fog.density`."),
        ("expects { sky: Environment3D } on ready { me.sky.fog = environment.fog; }", "'fog' is a group of fields and can't be assigned. Set its fields, for example `me.sky.fog.density`."),
        ("on ready { environment.sky = color; }", "'sky' is a group of fields and can't be assigned. Set its fields, for example `environment.sky.mode`."),
        ("on ready { environment.fog_density = 0.4; }", "'environment' has no 'fog_density'. Use 'fog.density'."),
        ("on ready { environment.rain = 0.4; }", "'environment' has no 'rain'. Use 'weather.rain'."),
        ("on ready { environment.fog.densty = 0.4; }", "Did you mean 'density'?"),
        ("on ready { environment.fog.density = \"thick\"; }", "'density' must be float, got text."),
        ("on ready { environment.sky.mode = blue; }", "'blue'"),
        ("on ready { pipeline3d.set_fog(0.4); }", "Use `environment.fog`, for example `environment.fog.density = 0.02;`."),
        ("on ready { let fog = environment.fog; fog.thickness = 0.4; }", "thickness"),
    ] {
        let found = said(wrong);
        assert!(found.len() == 1 && found[0].contains(what), "{wrong} {found:?}");
    }
}

#[test]
fn a_script_goes_over_to_a_preset_by_its_name() {
    let mut app = Analysis::new();
    let scene = "scene 3d\nentity Sky {\n    Environment3D environment { time_of_day: 6.5, day_length: 600 },\n    Asking asking {},\n}\n";
    app.set_file("scenes/Main.scene.hor", scene).unwrap();
    app.set_file("environments/storm.environment.hor", "environment Storm { fog: { density: 0.05 } }\n").unwrap();
    app.set_file("environments/clear_morning.environment.hor", "environment ClearMorning { time_of_day: 7 }\n").unwrap();
    let script = |inside: &str| format!("behaviour Asking {{\n    {inside}\n}}\n");
    app.set_file("scripts/Asking.hor", script("")).unwrap();
    for path in ["scenes/Main.scene.hor", "environments/storm.environment.hor"] {
        let found = app.diagnostics(path).unwrap();
        assert!(found.is_empty(), "{path} {found:?}");
    }
    let mut said = |inside: &str| {
        app.set_file("scripts/Asking.hor", script(inside)).unwrap();
        let found = app.findings_3d("scripts/Asking.hor").unwrap();
        found.into_iter().map(|finding| finding.full()).collect::<Vec<_>>()
    };
    for fine in [
        "on ready { environment.blend_to(environments.clear_morning); }",
        "on ready { let there = await environment.blend_to(environments.storm, time: 20s); }",
        "expects { sky: Environment3D } on ready { me.sky.blend_to(environments.storm, 2s); me.sky.time_of_day = 18.5; }",
        "func on_day_phase(phase) { if phase == dusk { environment.day_length = 0; } }",
        "on fixed_tick(dt) { if environment.day_phase == night { environment.time_of_day = null; } }",
    ] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    for (wrong, what) in [
        ("on ready { environment.blend_to(environments.strom); }", "'environments' has no member 'strom'. Did you mean 'storm'?"),
        ("on ready { environment.blend_to(environment.storm); }", "Use `environment.blend_to(environments.storm, time: 2s)`."),
        ("on ready { environment.blend_to(3); }", "a file path"),
        ("on ready { environment.blend_to(environments.storm, time: 20); }", "Use `20s`"),
        ("on ready { environment.day_phase = night; }", "'day_phase' is read-only"),
        ("on fixed_tick(dt) { if environment.day_phase == evening { } }", "'evening'"),
    ] {
        let found = said(wrong);
        assert!(found.len() == 1 && found[0].contains(what), "{wrong} {found:?}");
    }

    let text = script("on ready { environment.blend_to(); }");
    app.set_file("scripts/Asking.hor", &text).unwrap();
    let at = app.position("scripts/Asking.hor", text.find("to(").unwrap() + 3).unwrap();
    let offers = app.completions("scripts/Asking.hor", at).unwrap();
    let first: Vec<_> = offers.iter().take(2).map(|offer| &*offer.candidate.label).collect();
    assert_eq!(first, ["environments.clear_morning", "environments.storm"]);
    let volume = "scene 3d\nentity Cave {\n    EnvironmentVolume3D volume { preset:  },\n}\n";
    app.set_file("scenes/Cave.scene.hor", volume).unwrap();
    let at = app.position("scenes/Cave.scene.hor", volume.find("preset: ").unwrap() + 8).unwrap();
    let offers = app.completions("scenes/Cave.scene.hor", at).unwrap();
    let files: Vec<_> = offers.iter().map(|offer| &*offer.candidate.label).collect();
    assert_eq!(files, ["environments/clear_morning.environment.hor", "environments/storm.environment.hor"]);
}

#[test]
fn a_script_is_held_to_what_a_field_takes() {
    let mut app = Analysis::new();
    let scene = "scene 3d\nentity Eye {\n    Camera3D camera {},\n    RigidBody3D body {},\n    Asking asking {},\n}\n";
    app.set_file("scenes/Main.scene.hor", scene).unwrap();
    let mut said = |inside: &str| {
        app.set_file("scripts/Asking.hor", format!("behaviour Asking {{\n    on ready {{ {inside} }}\n}}\n")).unwrap();
        let found = app.findings_3d("scripts/Asking.hor").unwrap();
        found.into_iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    for fine in [
        "me.camera.vignette = 1;",
        "me.camera.bokeh_blades = 0;",
        "me.body.mass = null;",
        "me.body.mass = 0.5;",
        "environment.fog.anisotropy = -1;",
        // What is worked out can only be told while the game runs.
        "let much = 3; me.camera.vignette = much;",
        "await tween(me.camera.vignette, to: 0.5, time: 1s);",
    ] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    for (wrong, what) in [
        ("me.camera.vignette = 2;", "'vignette' must be from 0 to 1, found 2."),
        ("me.camera.bokeh_blades = 13;", "'bokeh_blades' must be from 0 to 12, found 13."),
        ("me.body.mass = 0;", "'mass' must be greater than 0, or `null`."),
        ("me.camera.focus_distance = -2;", "'focus_distance' must be greater than 0."),
        ("environment.fog.anisotropy = -1.5;", "'anisotropy' must be from -1 to 1, found -1.5."),
        ("await tween(me.camera.vignette, to: 2, time: 1s);", "'vignette' must be from 0 to 1, found 2."),
    ] {
        assert_eq!(said(wrong), [what], "{wrong}");
    }
}

#[test]
fn an_editor_knows_what_is_in_a_group() {
    let mut app = Analysis::new();
    let mut offered = |inside: &str| {
        let text = format!("scene 3d\nentity Sky {{\n    Environment3D environment {{\n        {inside}\n    }},\n}}\n");
        let caret = text.find('|').unwrap();
        app.set_file("scenes/Main.scene.hor", text.replace('|', "")).unwrap();
        let at = app.position("scenes/Main.scene.hor", caret).unwrap();
        let offers = app.completions("scenes/Main.scene.hor", at).unwrap();
        offers.into_iter().map(|offer| offer.candidate).collect::<Vec<_>>()
    };
    let named = |offers: &[Candidate]| offers.iter().map(|offer| offer.label.clone()).collect::<Vec<_>>();
    let whole = offered("|");
    let fog = whole.iter().find(|offer| offer.label == "fog").unwrap();
    assert_eq!(fog.insert_text.as_deref(), Some("fog: {\n    $0\n},"));
    assert!(fog.documentation.as_deref().unwrap().ends_with("Contains: `density`, `height`, `falloff`, `anisotropy`, `color`, `shafts`"), "{fog:?}");
    assert_eq!(named(&offered("fog: { | },")), ["density", "height", "falloff", "anisotropy", "color", "shafts"]);
    assert_eq!(named(&offered("fog: { density: 0.4, | },")), ["height", "falloff", "anisotropy", "color", "shafts"]);
    assert_eq!(named(&offered("grading: { tonemap: | },")), ["none", "aces", "agx", "reinhard"]);
    assert_eq!(named(&offered("fog: |")), ["{ }"]);

    let mut hover = |document: &str, word: &str| {
        app.set_file("scenes/Main.scene.hor", document).unwrap();
        let at = app.position("scenes/Main.scene.hor", document.rfind(word).unwrap() + 1).unwrap();
        app.hover("scenes/Main.scene.hor", at).unwrap().unwrap().documentation.unwrap()
    };
    let scene = "scene 3d\nentity Sky {\n    Environment3D environment { fog: { density: 0.4 } },\n}\n";
    assert!(hover(scene, "density").contains("Density of the constant haze of the scene. 0 is off, 0.02 is light haze, 0.2 hides"));
    assert!(hover(scene, "fog").contains("Contains: `density`"));
}

#[test]
fn a_script_asks_the_weather_and_the_water() {
    let mut app = Analysis::new();
    app.set_file("scenes/Main.scene.hor", "scene 3d\nentity Thing {\n    Asking asking {},\n    PrototypeBlock3D block {},\n    Breakable3D breaks {},\n    Collider3D hull {},\n}\n").unwrap();
    let mut said = |inside: &str| {
        app.set_file("scripts/Asking.hor", format!("behaviour Asking {{\n    {inside}\n}}\n")).unwrap();
        let found = app.findings_3d("scripts/Asking.hor").unwrap();
        found.into_iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    for fine in [
        "on ready { let there = await weather.change(rain: 0.8, clouds: 1, time: 20s); if there { weather.wind = 0; } }",
        "on ready { weather.change(wind_direction: 90deg); weather.wind_direction = 30deg; }",
        "on fixed_tick(dt) { if weather.wetness > 0.5 && weather.reaches(me.position) { me.position += weather.wind_at(me.position) * dt; } }",
        "on fixed_tick(dt) { let water = water3d.at(me.position); if water != null && water.depth > 2 { destroy(me); } }",
        "on fixed_tick(dt) { me.position.y = water3d.surface_height(me.position) ?? me.position.y; }",
        "expects { path: Path3D, brook: River3D } on ready { me.path.points = [vec3(0, 0, 0), vec3(4, -1, 0)]; me.path.widths = [3.0, 2.0]; me.brook.speed *= 2; me.brook.turbulence = 2.5; }",
        "expects { path: Path3D } on fixed_tick(dt) { if me.path.length > 0 { me.position = me.path.position_at(4) ?? me.position; } }",
        "expects { path: Path3D } on ready { let along: float = me.path.distance_at(me.world_position) ?? 0; print(along); }",
        "func on_water(touch) { if touch.began && touch.speed > 1 { destroy(me); } }",
        "func on_contact(contact) { if contact.surface == metal { destroy(me); } }",
        "func on_break(impact) { if impact.impulse > 50 && impact.chunks > 3 && impact.entity != null { destroy(me); } }",
        "expects { breaks: Breakable3D } on ready { me.breaks.shatter(); me.breaks.shatter(me.position, 200); me.breaks.shatter(impulse: 200); }",
        "expects { breaks: Breakable3D } on fixed_tick(dt) { if me.breaks.broken > 0.5 { physics3d.explode(me.position, radius: 6, impulse: 6000); } }",
    ] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    for (wrong, what) in [
        ("on ready { weather.storm = 1; }", "storm"),
        ("expects { path: Path3D } on ready { me.path.length = 1; }", "length"),
        ("on ready { weather.wetness = 1; }", "wetness"),
        ("expects { breaks: Breakable3D } on ready { me.breaks.broken = 1; }", "broken"),
        ("on ready { physics3d.explode(me.position, 6); }", "impulse"),
        ("func on_break(impact) { impact.chunks = 1; }", "chunks"),
        ("on ready { weather.change(time: 20); }", "Use `20s`"),
        ("on ready { let water = water3d.at(me.position); print(water.flow); }", "flow"),
        ("func on_contact(contact) { if contact.surface == steel { destroy(me); } }", "steel"),
        ("func on_contact(contact) { if contact.surface == auto { destroy(me); } }", "auto"),
    ] {
        let found = said(wrong);
        assert!(found.iter().any(|found| found.contains(what)), "{wrong} {found:?}");
    }
    // The name is a script's own as soon as it says so.
    assert_eq!(said("on ready { let weather = 3; print(weather); }"), [""; 0]);
}

#[test]
fn a_path_that_is_put_together_is_not_published() {
    let warns = |head: &str, body: &str, keep: &str| {
        let mut app = doing("");
        let project = format!("project {{ name: \"a\", namespace: A, version: 0.1.0, typing: checked, layers: [], keep: [{keep}] }}");
        app.set_file("project.hor", project).unwrap();
        let script = format!("namespace A; {head} behaviour PlayerController for prefabs.player {{ on ready {{ {body} }} }}");
        app.set_file(SCRIPT, script).unwrap();
        let found = app.diagnostics(SCRIPT).unwrap();
        let found = found.iter().filter(|d| d.code == "W005");
        found.inspect(|d| assert_eq!(d.severity, hidl_services::analysis::Severity::Warning)).map(|d| d.message.clone()).collect::<Vec<_>>()
    };
    let step = "play_sound($\"assets/audio/step{2}.wav\");";
    let said = warns("", step, "");
    assert!(said.len() == 1 && said[0].contains("`keep: [\"assets/audio/**\"]`"), "{said:?}");
    assert_eq!(warns("", step, "\"assets/audio/*.wav\"").len(), 0);
    assert_eq!(warns("", step, "\"assets/sprites/**\"").len(), 1);
    for (head, body) in [
        ("", "let n = 2; let path = $\"assets/audio/{n}.wav\"; play_sound(path);"),
        ("func path(n: int): text => $\"assets/audio/{n}.wav\";", "play_sound(path(1));"),
        ("func path(n: int): text { if n > 1 { return $\"assets/audio/{n}.wav\"; } return \"assets/audio/coin.wav\"; }", "play_sound(path(1));"),
        ("", "play_sound(core.text.replace(\"assets/audio/a.wav\", \"a\", \"b\"));"),
        ("", "let n = 2; me.sprite.asset = $\"assets/sprites/{n}.png\";"),
    ] {
        assert_eq!(warns(head, body, "").len(), 1, "{head} {body}");
    }
    for (head, body) in [
        ("", "play_sound(\"assets/audio/coin.wav\");"),
        ("const COIN: text = \"assets/audio/coin.wav\";", "play_sound(COIN);"),
        ("func path(n: int): text => match n { 1 => \"assets/audio/coin.wav\", _ => \"assets/audio/coin.wav\" };", "play_sound(path(1));"),
        ("", "let sounds = { step1: \"assets/audio/coin.wav\" }; play_sound(sounds[$\"step{1}\"]);"),
        ("", "let label = $\"{1} coins\";"),
        // What an `if` asks for is no path.
        ("func file(n: text): text { if core.text.contains(n, \"a\") { return \"assets/audio/coin.wav\"; } return \"assets/audio/coin.wav\"; }", "play_sound(file(\"a\"));"),
    ] {
        assert_eq!(warns(head, body, "").len(), 0, "{head} {body}");
    }
}

#[test]
fn a_game_starts_with_a_scene_there_is() {
    let said = |scene: &str| -> Vec<String> {
        let mut app = project();
        let settings = format!("project {{ name: \"A\", namespace: A, version: 0.1.0, entry_scene: {scene} }}");
        app.set_file("project.hor", settings).unwrap();
        let found = app.diagnostics("project.hor").unwrap();
        found.iter().map(|finding| finding.message.clone()).collect()
    };
    for right in ["\"scenes/arena.scene.hor\"", "\"\""] {
        assert_eq!(said(right), [""; 0], "{right}");
    }
    for name in ["\"arena\"", "\"arenas\""] {
        assert_eq!(said(name), ["`entry_scene` must be a scene file, for example `\"scenes/arena.scene.hor\"`."], "{name}");
    }
    assert_eq!(
        said("\"scenes/arenas.scene.hor\""),
        ["File 'scenes/arenas.scene.hor' not found in the project. Did you mean 'scenes/arena.scene.hor'?"]
    );
}

#[test]
fn a_script_takes_a_prefab_as_a_parameter() {
    let says = |head: &str, takes: &str, body: &str, keep: &str| {
        let mut app = doing("");
        let project = format!("project {{ name: \"a\", namespace: A, version: 0.1.0, typing: checked, layers: [], keep: [{keep}] }}");
        app.set_file("project.hor", project).unwrap();
        app.set_package_roots(&[""]).unwrap();
        app.set_file("Loot.hor", "namespace A; component Loot { @asset(\"prefab\") drop: text = \"\", label: text = \"\" }").unwrap();
        let script = format!("namespace A; {head} behaviour PlayerController({takes}) for prefabs.player {{ on ready {{ {body} }} }}");
        app.set_file(SCRIPT, script).unwrap();
        let found = app.diagnostics(SCRIPT).unwrap();
        found.iter().map(|d| (d.code.to_string(), d.message.clone())).collect::<Vec<_>>()
    };
    for (takes, body) in [
        ("@asset(\"prefab\") what: text = \"\"", "spawn(this.what, at: me.position);"),
        ("@asset(\"prefab\") what: text = \"\"", "let next = this.what; spawn(next, at: me.position);"),
        ("loot: Loot = Loot {}", "spawn(this.loot.drop, at: me.position);"),
    ] {
        assert_eq!(says("", takes, body, ""), [], "{takes} {body}");
    }
    for (head, takes, body, code, why) in [
        ("", "", "spawn(\"prefabs/coin.prefab.hor\", at: me.position);", "T010", "`spawn` requires a prefab: `spawn(prefabs.coin, …)`"),
        ("", "", "spawn(\"Coin\", at: me.position);", "T010", "`spawn` requires a prefab: `spawn(prefabs.Coin, …)`"),
        ("", "@asset(\"sound\") what: text = \"\"", "spawn(this.what, at: me.position);", "T010", "'what' is a sound. `spawn` requires a prefab."),
        ("const COIN: text = \"assets/coin.png\";", "", "spawn(COIN, at: me.position);", "T010", "isn't a prefab"),
        ("", "what: text = \"\"", "spawn(this.what, at: me.position);", "W005", "`@asset(\"prefab\") what: text`"),
        ("", "n: int = 1", "spawn($\"prefabs/{this.n}.prefab.hor\", at: me.position);", "W005", "`@asset(\"prefab\") what: text`"),
    ] {
        let found = says(head, takes, body, "");
        assert!(matches!(&found[..], [(is, said)] if is == code && said.contains(why)), "{takes} {body} {found:?}");
    }
    let kept = says("", "n: int = 1", "spawn($\"prefabs/{this.n}.prefab.hor\", at: me.position);", "\"prefabs/**\"");
    assert_eq!(kept, []);
}

#[test]
fn what_is_drawn_for_the_author_is_a_line_of_its_own() {
    assert_eq!(said("debug.line(me.position, me.position + vec2(8, 0), color: 0x40ff40, time: 1s); debug.text(me.position, 12);"), [""; 0]);
    let used = said("let a = debug.circle(me.position, 4);");
    assert!(used[0].starts_with("`debug.circle(…)` returns nothing and must be a separate statement"), "{used:?}");
    let time = said("debug.circle(me.position, 4, time: 2);");
    assert!(time[0].contains("Use `2s`"), "{time:?}");
}

#[test]
fn a_player_changes_the_keys() {
    let right = "let button = await input.next_button(); input.rebind(move_x, button, way: minus); input.rebind(jump, null); \
                 let all = input.buttons_of(jump); input.reset(jump);";
    assert_eq!(said(right), [""; 0]);
    for call in ["await input.next_button() within 5s", "await race(input.next_button(), tween(me.position, to: me.position, time: 5s))"] {
        assert_eq!(said(&format!("let button = {call};")), [""; 0], "{call}");
    }
    assert_eq!(said("let done = await tween(me.position, to: me.position, time: 5s) within 2s;"), [""; 0]);
    let way = said("input.rebind(jump, \"K\", way: left);");
    assert!(way[0].starts_with("'left' not found."), "{way:?}");
    let ends = " Use the names of `actions` in `project.hor`, such as `E`, `Mouse.Left` or `Pad.A`.";
    for (button, says) in [("Spcae", "Unknown key 'Spcae'. Did you mean 'Space'?"), ("Pad.Q9", "Unknown gamepad button 'Q9'."), ("jump key", "Unknown key 'jump key'.")] {
        assert_eq!(said(&format!("input.rebind(jump, \"{button}\");")), [format!("{says}{ends}")], "{button}");
    }
    assert_eq!(said("input.rebind(jump, \"Pad.A\"); input.rebind(jump, \"Mouse.Left\");"), [""; 0]);
    // The engine stops a script that asks for one of these.
    let mouse = said("input.rebind(pointer_x, \"E\");");
    assert!(mouse.len() == 1 && mouse[0].starts_with("`pointer_x` is bound to mouse movement"), "{mouse:?}");
    assert_eq!(said("input.rebind(jump, \"E\", way: plus);"), [""; 0]);
}

/// What a project says of an action stands in place of the engine's.
#[test]
fn an_action_of_the_project_has_a_way_back_if_it_says_so() {
    let mut app = project();
    app.set_file("project.hor", "project {\n    actions: { zoom: { minus: [Q], plus: [E] }, jump: { minus: [Q], plus: [E] }, map: [M] },\n}\n").unwrap();
    let mut said = |action: &str, way: &str| {
        let text = format!("behaviour Menu {{\n    on ready {{\n        let other = \"fire\";\n        input.rebind({action}, \"K\", {way});\n    }}\n}}\n");
        app.set_file("scripts/Menu.hor", text.as_str()).unwrap();
        app.findings_3d_of(&["scripts/Menu.hor"]).unwrap().remove(0)
    };
    for (action, count) in [("zoom", 0), ("jump", 0), ("map", 1), ("fire", 1), ("move_x", 0), ("other", 0)] {
        for way in ["way: minus", "minus"] {
            let found = said(action, way);
            let told = format!("`{action}` has a single list of keys and no `minus`.");
            assert!(found.len() == count && found.iter().all(|one| one.message.starts_with(&told)), "{action}, {way}: {found:?}");
        }
        assert_eq!(said(action, "way: plus"), [], "{action}");
    }
}

/// `prefabs.lamp` as a type is looked for like anywhere else, also inside of a list.
#[test]
fn a_type_names_a_prefab_that_the_project_has() {
    let mut app = project();
    for (ty, says) in [
        ("prefabs.player", None),
        ("prefabs.player?", None),
        ("list<prefabs.player>", None),
        ("prefabs.plyer", Some("'prefabs' has no member 'plyer'. Did you mean 'player'?")),
        ("prefabs.plyer?", Some("'prefabs' has no member 'plyer'. Did you mean 'player'?")),
        ("list<prefabs.plyer>", Some("'prefabs' has no member 'plyer'. Did you mean 'player'?")),
    ] {
        let script = format!("behaviour PlayerController for prefabs.player {{\n    func push(what: {ty}) {{ print(what); }}\n}}\n");
        app.set_file(SCRIPT, script.as_str()).unwrap();
        let found = app.diagnostics(SCRIPT).unwrap().iter().filter(|one| one.code == "T019");
        let found: Vec<_> = found.map(|one| hidl_compiler::told(&one.message, one.suggestion.as_deref())).collect();
        assert_eq!(found, says.map(str::to_owned).into_iter().collect::<Vec<_>>(), "{ty}");
    }
}

#[test]
fn a_hint_for_the_inspector_asks_for_the_other_values() {
    let found = |parameters: &str| -> Vec<String> {
        let mut app = project();
        app.set_file("Kind.hor", "enum Kind { near, ranged }").unwrap();
        app.set_file(SCRIPT, format!("behaviour PlayerController({parameters}) for prefabs.player {{}}")).unwrap();
        app.findings_3d(SCRIPT).unwrap().into_iter().map(|finding| finding.message.clone()).collect()
    };
    let right = "kind: Kind = near, @group(\"Jump\") jumps: bool = false, \
                 @when(kind == ranged && (!jumps || n != 2)) speed: f32 in 0 to 9 = 3, n: int = 1";
    assert_eq!(found(right), [""; 0]);
    for (wrong, says) in [
        ("@group(Jump) a: int = 1", "`@group` requires text: `@group(\"Jump\")`."),
        ("@group(\"\") a: int = 1", "`@group` requires text: `@group(\"Jump\")`."),
        ("@when(jump) a: int = 1, jumps: bool = true", "'jump' not found here. Did you mean 'jumps'?"),
        ("@when(a) a: bool = true", "'a' can't depend on its own value"),
        ("@when(n) a: int = 1, n: int = 1", "Use a comparison: `@when(n == …)`"),
        ("@when(n == \"b\") a: int = 1, n: int = 1", "\"b\" isn't a valid value for 'n' (int)"),
        ("@when(kind == far) a: int = 1, kind: Kind = near", "'kind' is Kind. Available: near, ranged."),
        ("@when(n > 2) a: int = 1, n: int = 1", "Operators: `==`, `!=`"),
    ] {
        let found = found(wrong);
        assert!(found.len() == 1 && found[0].contains(says), "{wrong} {found:?}");
    }
}

/// The language knows a local variable, and only the check of the world knows a field of the engine.
#[test]
fn a_value_of_the_wrong_type_is_told_once() {
    for line in ["let n: text = 5;", "me.position = 5;", "me.sprite.visible = 5;", "me.body.velocity = vec3(0, 0, 0);"] {
        let app = doing(line);
        let found = app.diagnostics(SCRIPT).unwrap();
        let wrong: Vec<_> = found.iter().filter(|found| found.code == "T010").map(|found| &found.message).collect();
        assert_eq!(wrong.len(), 1, "{line} {wrong:?}");
    }
}

/// The game would do nothing in these lines, or stop at them.
#[test]
fn what_the_language_gives_a_game_takes_the_right_values() {
    let right = "save(\"best\", 3); let best = load(\"best\") ?? 0; save(name: \"best\", value: null); \
                 for one in world.query(enemy) { destroy(one); } let hit = physics2d.raycast(me.position, vec2(1, 0), 80); \
                 if hit != null { destroy(hit.entity); } destroy(nodes.Muzzle); destroy(me); quit();";
    assert_eq!(said(right), [""; 0]);
    for (wrong, says) in [
        ("save();", "`save` expects a name and a value: `save(\"best\", this.points);`."),
        ("save(\"best\");", "`save` expects a name and a value: `save(\"best\", this.points);`."),
        ("save(3, \"best\");", "The first argument must be the name as text."),
        ("let best = load();", "`load` expects the name of a saved value: `load(\"best\") ?? 0`."),
        ("let best = load(\"best\", 3);", "`load` expects the name of a saved value: `load(\"best\") ?? 0`."),
        ("quit(1);", "`quit` expects no arguments. Use `quit()`."),
        ("destroy();", "`destroy` expects an entity. Use `destroy(me)` for the own"),
        ("destroy(me, 1);", "`destroy` expects an entity. Use `destroy(me)` for the own"),
        ("destroy(this);", "`this` is the behaviour. Use `destroy(me)` for its entity."),
        ("destroy(me.sprite);", "`me.sprite` is a component"),
        ("destroy(prefabs.player);", "`prefabs.player` is a prefab."),
        ("destroy(\"Muzzle\");", "Use `scene.Muzzle`."),
        ("destroy(world.query(enemy));", "Use `for one in world.query(enemy) { destroy(one); }`"),
        ("destroy(3);", "`destroy` expects an entity. Use `destroy(me)` for the own entity. Got int."),
    ] {
        let found = said(wrong);
        assert!(found.len() == 1 && found[0].contains(says), "{wrong} {found:?}");
    }
}

#[test]
fn what_a_script_works_out_cannot_be_set_from_another_one() {
    let mut app = project();
    let script = |body: &str| {
        format!("behaviour PlayerController for prefabs.player {{ var hp: int = 3; dead: bool => hp <= 0; on ready {{ {body} }} }}")
    };
    app.set_file(SCRIPT, script("me.controller.hp = 0; let over = me.controller.dead;")).unwrap();
    assert_eq!(app.findings_3d(SCRIPT).unwrap().iter().map(|found| found.message.clone()).collect::<Vec<_>>(), [""; 0]);
    app.set_file(SCRIPT, script("me.controller.dead = true;")).unwrap();
    let found: Vec<_> = app.findings_3d(SCRIPT).unwrap().iter().map(|found| found.message.clone()).collect();
    assert_eq!(found, ["'dead' is computed on each read and can't be set. Change the values it depends on."]);
}

#[test]
fn a_tween_moves_a_field_to_a_value_of_its_type() {
    let right = "tween(me.position, to: me.position + vec2(0, 96), time: 600ms, ease: out_back); tween(me.sprite.tint, to: 0xff4040, time: 1s);";
    assert_eq!(said(right), [""; 0]);
    for (wrong, says) in [
        ("tween(me.position, to: 5, time: 1s);", "'to' must be vec2 like 'position', got int."),
        ("tween(me.sprite.tint, to: \"red\", time: 1s);", "'to' must be a color such as `0xff4040`."),
        ("tween(me.name, to: \"b\", time: 1s);", "'name' can't be interpolated"),
        ("tween(me.id, to: 5, time: 1s);", "'id' is read-only"),
        ("tween(me.position, to: me.position, time: 3);", "Use `3s`"),
        ("tween(me.position, to: me.position, time: 1s, ease: out_bak);", "'out_bak' not found"),
    ] {
        let found = said(wrong);
        assert!(found.len() == 1 && found[0].contains(says), "{wrong} {found:?}");
    }
    let curves = completes(&doing("tween(me.position, to: me.position, time: 1s, ease: );"), SCRIPT, "ease: ");
    assert!(curves.contains_key("in_out_back"), "{curves:?}");
}

const HOUND: &str = "prefab 3d\nentity Hound {\n    CharacterBody3D body {},\n    NavMeshAgent3D agent { speed: 4.5, avoidance: false },\n    Hound hound {},\n}\n";

#[test]
fn a_script_sends_a_figure_somewhere_and_asks_for_a_path() {
    let mut app = Analysis::new();
    app.set_file("prefabs/hound.prefab.hor", HOUND).unwrap();
    let ground = "entity Ground { NavMesh3D nav_mesh { size: (80, 12, 80), slope_limit: 40deg, wade_depth: 0, layer: all } }";
    app.set_file("scenes/Main.scene.hor", format!("scene 3d\n{ground}\nentity Round {{ Path3D path {{}} }}\nentity Rex: prefabs.hound {{}}\n")).unwrap();
    let mut said = |inside: &str| {
        app.set_file("scripts/Hound.hor", format!("behaviour Hound for prefabs.hound {{\n    {inside}\n}}\n")).unwrap();
        let found = app.findings_3d("scripts/Hound.hor").unwrap();
        let mut found: Vec<_> = found.into_iter().map(|finding| finding.message.clone()).collect();
        app.check_types();
        found.extend(app.type_mistakes("scripts/Hound.hor").iter().map(|d| d.message.clone()));
        found
    };
    for fine in [
        "on ready { let there: bool = await me.agent.move_to(vec3(4, 0, 4), within: 1.5); if !there && me.agent.state == stuck { destroy(me); } }",
        "on fixed_tick(dt) { me.agent.move_to(vec3(4, 0, 4)); me.agent.turn_speed = 90deg; }",
        "on ready { me.agent.follow(scene.Round.path, repeat: true); let end: bool = await me.agent.follow(scene.Round.path); print(end); }",
        "on ready { me.agent.stop(); if me.agent.goal == null { destroy(me); } }",
        "on ready { let path = await scene.Ground.nav_mesh.path(me.world_position, to: vec3(4, 0, 4)); if path != null { me.position = path[^1]; } }",
        "on ready { me.position = scene.Ground.nav_mesh.nearest(me.world_position, within: 2) ?? me.position; }",
        "func on_navigation(state) { if state == stuck { destroy(me); } }",
    ] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    for (wrong, what) in [
        ("on ready { me.agent.state = moving; }", "state"),
        ("on ready { if me.agent.state == walking { destroy(me); } }", "walking"),
        ("on ready { me.agent.follow(scene.Ground.nav_mesh); }", "Path3D"),
        ("func on_navigation(state) { if state == lost { destroy(me); } }", "lost"),
        ("on ready { let near = scene.Ground.nav_mesh.nearest(me.world_position); print(near); }", "within"),
        ("on ready { let path = await scene.Ground.nav_mesh.path(me.world_position, to: vec3(4, 0, 4)); me.position = path[0]; }", "null"),
    ] {
        let found = said(wrong);
        assert!(found.iter().any(|found| found.contains(what)), "{wrong} {found:?}");
    }
}

#[test]
fn a_figure_without_a_nav_mesh_is_told_to_find_no_path() {
    let mut app = Analysis::new();
    app.set_file("prefabs/hound.prefab.hor", HOUND.replace("    Hound hound {},\n", "")).unwrap();
    app.set_file("prefabs/ground.prefab.hor", "prefab 3d\nentity Ground { entity Mesh { NavMesh3D nav_mesh {} } }").unwrap();
    let mut told = |inside: &str| {
        let scene = "scenes/Main.scene.hor";
        app.set_file(scene, format!("scene 3d\n{inside}\n")).unwrap();
        let found = app.diagnostics(scene).unwrap();
        let shown = |d: &hidl_services::analysis::Diagnostic| {
            let name = d.message.split('\'').nth(1).unwrap_or("").to_owned();
            (d.code, d.severity == hidl_services::analysis::Severity::Warning, name)
        };
        found.iter().map(shown).collect::<Vec<_>>()
    };
    let lost = |name: &str| ("W010", true, name.to_owned());
    assert_eq!(told("entity Rex: prefabs.hound {}"), [lost("Rex")]);
    assert_eq!(told("entity Pack { entity Rex: prefabs.hound {}, entity Rover { NavMeshAgent3D agent {} } }"), [lost("Rex"), lost("Rover")]);
    assert_eq!(told("entity Rex: prefabs.hound { remove agent }"), []);
    assert_eq!(told("entity Rex: prefabs.hound {}\nentity Yard: prefabs.ground {}"), []);
    assert_eq!(told("entity Rex: prefabs.hound {}\nentity Yard { NavMesh3D nav_mesh {} }"), []);
    // A prefab can't know in which scene it will stand.
    assert_eq!(app.diagnostics("prefabs/hound.prefab.hor").unwrap(), []);
}

const GUARD: &str = "prefab 3d\nentity Guard {\n    CharacterBody3D body {},\n    Ragdoll3D ragdoll {},\n    Locomotion3D loco { walk_clip: \"Walk\", balance: 0.8, can_trip: true },\n    Guard guard {},\n}\n";

#[test]
fn a_script_orders_a_figure_to_a_place_or_to_somebody() {
    let mut app = Analysis::new();
    app.set_file("prefabs/guard.prefab.hor", GUARD).unwrap();
    app.set_file("scenes/Main.scene.hor", "scene 3d\nentity Door {}\nentity Hero { CharacterBody3D body {} }\nentity Bob: prefabs.guard {}\n").unwrap();
    let mut said = |inside: &str| {
        app.set_file("scripts/Guard.hor", format!("behaviour Guard for prefabs.guard {{\n    {inside}\n}}\n")).unwrap();
        let found = app.findings_3d("scripts/Guard.hor").unwrap();
        let mut found: Vec<_> = found.into_iter().map(|finding| finding.message.clone()).collect();
        app.check_types();
        found.extend(app.type_mistakes("scripts/Guard.hor").iter().map(|d| d.message.clone()));
        found
    };
    for fine in [
        "on ready { let there: bool = await me.loco.walk_to(vec3(4, 0, 4), facing: scene.Hero, within: 0.5); print(there); }",
        "on ready { await me.loco.run_to(scene.Door); await me.loco.turn_to(scene.Hero, time: 300ms); }",
        "on ready { let way = me.loco.walk_to(scene.Door); await 1s; if way.running { me.loco.stop(); } }",
        "on ready { me.loco.face(scene.Hero); me.loco.look_at(scene.Hero.world_position + vec3(0, 1.7, 0)); await 1s; me.loco.face(); }",
        "on ready { await me.loco.stumble(toward: scene.Door, strength: 0.8); await me.loco.trip(); await me.loco.fall(); await me.loco.get_up(); }",
        "on ready { me.loco.play(\"Wave\"); let up: bool = await me.loco.animation_event(\"arm_up\"); print(up); }",
        "on ready { await me.loco.play(\"Wave\", fade: 200ms); me.loco.apply_impulse(vec3(0, 0, -300), at: me.world_position); }",
        "on fixed_tick(dt) { me.loco.crouching = me.loco.state == stumbling; me.loco.walk_speed = 1.2; }",
    ] {
        assert_eq!(said(fine), [""; 0], "{fine}");
    }
    let place = "'place' must be a position or an entity, got";
    for (wrong, what) in [
        ("on ready { me.loco.walk_to(\"Door\"); }", format!("{place} text. Use `scene.Door` for an entity of the scene.")),
        ("on ready { me.loco.walk_to(scene.Hero.body); }", format!("{place} CharacterBody3D. Use `scene.Hero.body.entity` for its entity.")),
        ("on ready { me.loco.walk_to(prefabs.guard); }", format!("{place} Prefab.")),
        ("on ready { me.loco.walk_to(vec2(1, 2)); }", format!("{place} vec2.")),
        ("on ready { me.loco.walk_to(vec3(4, 0, 4), facing: 3); }", "'facing' must be a position or an entity, got int.".into()),
        ("on ready { me.loco.walk_to(null); }", "'place' is a position or an entity and can't be null.".into()),
        ("on ready { me.loco.state = moving; }", "state".into()),
        ("on ready { if me.loco.state == falling { destroy(me); } }", "falling".into()),
        ("on ready { me.loco.walk_clip(); }", "walk_clip".into()),
    ] {
        let found = said(wrong);
        assert!(found.iter().any(|found| found.contains(&what)), "{wrong} {found:?}");
    }
}

/// `cutscene.play` takes the task of an `async func`. Everything else would be found only when the scene is to begin.
#[test]
fn a_cutscene_is_a_task_and_a_camera_is_shown() {
    let mut app = Analysis::new();
    let project = "project { name: \"a\", namespace: A, version: 0.1.0, typing: checked, layers: [], actions: { confirm: [Space] } }";
    app.set_file("project.hor", project).unwrap();
    app.set_package_roots(&[""]).unwrap();
    for (scene, camera) in [
        ("scene 3d\nentity Door { Camera3D eye { active: false } }\nentity Hero { Film film {} }\n", true),
        ("scene 2d\nentity Door { Camera2D eye { active: false } }\nentity Hero { Film film {} }\n", false),
    ] {
        app.set_file("scenes/Main.scene.hor", scene).unwrap();
        let mut said = |inside: &str| -> Vec<String> {
            let whole = format!(
                "namespace A;\nbehaviour Film {{\n    {inside}\n    async func crossing(times: int = 1): bool {{ await (times * 1s); true }}\n    \
                 func walks() {{ await 1s; }}\n}}\n"
            );
            app.set_file("scripts/Film.hor", whole).unwrap();
            app.check_types();
            let mut found: Vec<_> = app.diagnostics("scripts/Film.hor").unwrap().iter().map(|d| d.message.clone()).collect();
            found.extend(app.type_mistakes("scripts/Film.hor").iter().map(|d| d.message.clone()));
            found
        };
        for fine in [
            "on ready { cutscene.play(this.crossing(), skip: confirm, letterbox: true); }",
            "on ready { let whole: bool = await cutscene.play(this.crossing(2), controls: true); print(whole); }",
            "on ready { let film = cutscene.play(this.crossing()); if cutscene.playing { film.stop(); } }",
            "on ready { scene.Door.eye.show(); await scene.Door.eye.show(fade: 800ms, ease: in_out_sine); }",
        ] {
            assert_eq!(said(fine), [""; 0], "{fine}");
        }
        for (wrong, what) in [
            ("on ready { cutscene.play(this.walks()); }", "Declare it as `async func walks`, which returns a task."),
            ("on ready { cutscene.play(this.crossing); }", "Use `this.crossing()`."),
            ("on ready { cutscene.play(3); }", "`cutscene.play` requires a task, such as the result of an `async func`."),
            ("on ready { cutscene.play(this.crossing(), skip: leave); }", "leave"),
            ("on ready { cutscene.playing = true; }", "playing"),
            ("on ready { scene.Door.eye.show(ease: sideways); }", "sideways"),
            ("on ready { scene.Door.eye.show(ease: in_sine); }", "(fade: 1s, ease: in_out_sine)`."),
            ("on ready { scene.Door.eye.make_current(); }", "`show()` cuts to it."),
        ] {
            let found = said(wrong);
            assert!(found.iter().any(|found| found.contains(what)), "{wrong} {found:?}");
        }
        if camera {
            let looks = "on ready { scene.Door.eye.look_at(me); scene.Door.eye.look_at(vec3(0, 1, 0)); scene.Door.eye.look_at(); }";
            assert_eq!(said(looks), [""; 0]);
        }
    }
}

/// A game refuses a scene with a component that the engine lacks, so the check does that first, in scenes and in scripts.
#[test]
fn what_the_engine_lacks_is_refused_and_never_offered() {
    let mut app = Analysis::new();
    app.set_file("project.hor", "project { name: \"a\", namespace: A, version: 0.1.0, typing: checked, layers: [] }").unwrap();
    app.set_package_roots(&[""]).unwrap();
    let (scene, script) = ("scenes/Main.scene.hor", "scripts/Guest.hor");
    let errors = |app: &Analysis, path: &str| -> Vec<_> {
        let errors = app.diagnostics(path).unwrap().iter().filter(|d| d.severity == hidl_services::analysis::Severity::Error);
        errors.map(|d| d.message.clone()).collect()
    };
    for &name in hidl_compiler::gameplay::schema::NOT_YET.iter().filter(|name| name.ends_with("3D")) {
        let says = [format!("`{name}` isn't supported by the engine yet.")];
        app.set_file(scene, format!("scene 3d\nentity Thing {{ {name} part {{}} }}\n")).unwrap();
        app.set_file(script, "namespace A;\nbehaviour Guest { on ready { me.position.x = 1; } }\n").unwrap();
        assert_eq!(errors(&app, scene), says);
        app.set_file(scene, "scene 3d\nentity Thing { Guest guest {} }\n").unwrap();
        app.set_file(script, format!("namespace A;\nbehaviour Guest {{ on ready {{ this.asks(null); }} func asks(part: {name}?) {{ print(part); }} }}\n")).unwrap();
        assert_eq!(errors(&app, script), says);
        // It isn't what somebody means who writes something like it.
        app.set_file(scene, format!("scene 3d\nentity Thing {{ {} part {{}} }}\n", name.replace("3D", "s3D"))).unwrap();
        let found = app.diagnostics(scene).unwrap();
        assert!(!found.is_empty() && found.iter().all(|d| !d.message.contains(name)), "{found:?}");
        // A component of the project with this name is one like any other.
        app.set_file(script, format!("namespace A;\ncomponent {name} {{ chunks: int = 1 }}\n")).unwrap();
        app.set_file(scene, format!("scene 3d\nentity Thing {{ {name} part {{ chunks: 2 }} }}\n")).unwrap();
        assert_eq!(app.diagnostics(scene).unwrap(), []);
    }
}

/// What `lints` says counts in the editor as it does for `hidl check`, for what the world is asked and for what the
/// compiler finds.
#[test]
fn a_project_sets_how_loud_its_warnings_are() {
    use hidl_services::analysis::Severity::{Error, Warning};
    let found = |lints: &str, beside: &str| {
        let mut app = doing("");
        let project = format!("project {{ name: \"a\", namespace: A, version: 0.1.0, typing: checked, layers: [], lints: {{ {lints} }} }}");
        app.set_file("project.hor", project).unwrap();
        app.set_package_roots(&[""]).unwrap();
        let script = format!("namespace A; behaviour PlayerController for prefabs.player {{ on ready {{\n{beside}\nplay_sound($\"assets/audio/step{{2}}.wav\"); let unused = 1;\n}} }}");
        app.set_file(SCRIPT, script).unwrap();
        app.check_types();
        let mut found: Vec<_> = app.diagnostics(SCRIPT).unwrap().iter().map(|d| (d.code, d.severity)).collect();
        found.extend(app.type_mistakes(SCRIPT).iter().map(|d| (d.code, d.severity)));
        found.sort_by_key(|(code, _)| *code);
        found
    };
    assert_eq!(found("", ""), [("W005", Warning), ("W008", Warning)]);
    assert_eq!(found("W005: deny, W008: deny", ""), [("W005", Error), ("W008", Error)]);
    assert_eq!(found("W005: allow", ""), [("W008", Warning)]);
    assert_eq!(found("W005: deny, W008: deny", "// hidl: allow(W005, W008)"), []);
}

#[test]
fn a_line_that_is_left_out_changes_no_game() {
    let hints = |script: &str| -> Vec<String> {
        let mut app = project();
        app.set_file(SCRIPT, format!("{script} behaviour PlayerController for prefabs.player {{ var n: int = 0; on ready {{ debug.text(me.position, next()); }} }}")).unwrap();
        let found = app.diagnostics(SCRIPT).unwrap();
        let found = found.iter().filter(|d| d.code == "W004");
        found.map(|d| { assert_eq!(d.severity, hidl_services::analysis::Severity::Hint); d.message.clone() }).collect()
    };
    assert_eq!(hints("func next(): int => 4;"), [""; 0]);
    assert_eq!(hints("func next(): int { var a = 1; a += 1; return a; }"), [""; 0]);
    let changing = hints("var n = 0; func more() { n += 1; } func next(): int { more(); return n; }");
    assert!(changing[0].contains("including `next(…)`, which changes the behavior of the game"), "{changing:?}");
}

#[test]
fn a_text_that_names_a_file_offers_those_of_its_kind() {
    let files = |body: &str, fragment: &str| -> Vec<String> { completes(&doing(body), SCRIPT, fragment).into_keys().collect() };
    assert_eq!(files("play_sound(\"\");", "play_sound(\""), ["assets/audio/coin.wav"]);
    assert_eq!(files("play_sound(\"assets/audio/co", "audio/co"), ["assets/audio/coin.wav"]);
    assert_eq!(files("me.sprite.asset = \"\";", "asset = \""), ["assets/sprites/coin.png"]);
}

#[test]
fn a_script_in_2d_asks_the_physics() {
    let ray = "let hit = physics2d.raycast(me.position, vec2(1, 0), 50); if hit != null { let there = hit.point; }";
    assert_eq!(said(ray), [""; 0]);
    let app = doing(ray);
    assert_eq!(completes(&app, SCRIPT, "hit.")["entity"], "Entity");
    assert_eq!(
        completes(&app, SCRIPT, "physics2d.")["overlap"],
        "(at: vec2, radius: float, layer?: layers): list<Entity>"
    );
    let wrong = said("let hit = physics2d.raycast(me.position, vec2(1, 0), 50); let who = hit.other;");
    assert_eq!(wrong, ["'hit' (Hit2D?) has no member 'other'. Use `hit.entity`."]);
}

#[test]
fn a_time_is_no_number() {
    assert_eq!(said("input.rumble(0.5, time: 200ms); input.rumble(1, 0.2s);"), [""; 0]);
    assert_eq!(
        said("input.rumble(0.5, 0.2);"),
        ["'time' must be a duration such as `300ms`. Use `0.2s`, or `300ms` for milliseconds."]
    );
}

/// The engine reads prefabs from the first line to the last and refuses a document that asks for something it can't do.
#[test]
fn what_the_game_refuses_in_a_document_is_a_mistake() {
    const COIN: &str = "prefab 2d\nentity Coin { Sprite2D look { tint: 0xffffff }, entity Shine { Sprite2D look {} } }";
    let found = |scene: &str, more: &[(&str, &str)]| -> Vec<String> {
        let mut app = Analysis::new();
        app.set_file("prefabs/coin.prefab.hor", COIN).unwrap();
        for (path, text) in more {
            app.set_file(path, *text).unwrap();
        }
        app.set_file(SCENE, scene).unwrap();
        let found = app.diagnostics(SCENE).unwrap();
        found.iter().map(|one| format!("{}:{} {} {}", one.location.range.start.line + 1, one.location.range.start.character + 1, one.code, one.message)).collect()
    };
    let coin = |inside: &str| found(&format!("scene 2d\nentity One: prefabs.coin {{ {inside} }}"), &[]);
    assert_eq!(coin("Shine.look.tint: 0xff00ff, remove look, entity Shine { position: (0, 1) }"), [""; 0]);
    assert_eq!(coin("remove look, Text2D look { text: \"1\" }"), [""; 0]);
    assert_eq!(
        coin("mind.text: \"3\", Text2D mind { }"),
        ["2:28 P004 'mind' is declared further down. Move this line after it or into it"]
    );
    assert_eq!(coin("remove loop"), ["2:35 T019 Component or entity 'loop' to remove not found."]);
    assert_eq!(
        coin("Text2D look { text: \"1\" }"),
        ["2:35 T010 'look' is a component Sprite2D in the prefab and a Text2D here. Rename this one, or add `remove look` before it."]
    );
    assert_eq!(coin("look.tint.r: 1"), ["2:38 T003 An override sets a whole field, `look.tint: …`, not a part of it."]);

    let base = |base: &str, more: &[(&str, &str)]| found(&format!("scene 2d\nentity One: {base} {{ }}"), more);
    assert_eq!(base("prefabs.gem", &[("prefabs/stones/gem.prefab.hor", COIN)]), [""; 0]);
    assert_eq!(base("coin", &[]), ["2:13 T023 Prefabs are identified by their file name only: `prefabs.coin`."]);
    assert_eq!(base("prefabs.stones.gem", &[]), ["2:13 T023 Prefabs are identified by their file name only: `prefabs.gem`."]);
    assert_eq!(base("prefabs.coin.Shine", &[]).len(), 1);
    assert_eq!(
        base("prefabs.coin", &[("props/coin.prefab.hor", COIN)]),
        ["2:13 T023 Duplicate name: 'prefabs/coin.prefab.hor' and 'props/coin.prefab.hor'. Rename one of them."]
    );
    assert_eq!(
        base("prefabs.gem", &[("prefabs/gem.prefab.hor", "prefab 3d\nentity Gem { }")]),
        ["2:13 T023 The prefab 'gem' is 3D and this document is 2D. Both must be the same."]
    );
    // What is wrong in the prefab is told there.
    let two = &[("prefabs/gem.prefab.hor", "prefab 2d\nentity Gem { }\nentity Shine { }")];
    assert_eq!(base("prefabs.gem", two), [""; 0]);
    let mut app = Analysis::new();
    app.set_file(two[0].0, two[0].1).unwrap();
    let found = app.diagnostics(two[0].0).unwrap();
    assert_eq!((found.len(), found[0].code, found[0].location.range.start.line), (1, "P004", 2));
}

/// A function of a behaviour that is reached through an entity gets what it takes, as one that is called by its name does.
#[test]
fn a_call_through_an_entity_is_checked_like_any_other() {
    const DOOR: &str = "namespace Doors;\nenum Way { inwards, outwards }\nbehaviour Door(needed: int = 3) for prefabs.player {\n    var open: bool = false;\n    \
                        func knock(lamps: int, loud: bool = false) { this.open = lamps >= this.needed && !loud; }\n    \
                        func left(): int => this.needed;\n    func turn(way: Way) { print(way); }\n    async func swing(): int { await 1s; return 1; }\n}\n";
    let mut app = project();
    app.set_package_roots(&[""]).unwrap();
    app.set_file("project.hor", "project {\n    name: \"doors\",\n    version: 1.0.0,\n}\n").unwrap();
    app.set_file("prefabs/player.prefab.hor", "prefab 3d\nentity Player {\n    Door door {}, PlayerController controller {},\n}\n").unwrap();
    app.set_file("scripts/Door.hor", DOOR).unwrap();
    let mut said = |body: &str| {
        let script = format!("namespace Doors;\nbehaviour PlayerController for prefabs.player {{\n    func push(what: prefabs.player, one: Entity) {{ {body} }}\n}}\n");
        app.set_file(SCRIPT, script.as_str()).unwrap();
        let found = app.diagnostics(SCRIPT).unwrap().iter().filter(|one| one.severity.is_error());
        found.map(|one| hidl_compiler::told(&one.message, one.suggestion.as_deref())).collect::<Vec<_>>()
    };
    let knock = "`knock(lamps: int, loud: bool = \u{2026})`";
    for (call, says) in [
        ("knock(1);", None),
        ("knock(1, loud: true);", None),
        ("knock(1, true);", None),
        ("knock(\"a\", loud: true);", Some("'lamps' must be int, got text.".into())),
        // The compiler refuses this one, and nobody says it twice.
        ("knock(1, load: true);", None),
        ("knock(1, true, 3);", Some(format!("{knock} expects 2 values, got 3."))),
        ("knock();", Some(format!("Missing argument for 'lamps' of 'knock'. Signature: {knock}."))),
        ("knock(\"a\");", Some("'lamps' must be int, got text.".into())),
        ("turn(Way.inwards);", None),
        ("turn(1);", Some("'way' must be Way, got int.".into())),
    ] {
        for of in ["me", "what", "one"] {
            assert_eq!(said(&format!("{of}.door.{call}")), says.clone().into_iter().collect::<Vec<_>>(), "{of}.door.{call}");
        }
    }
    let nothing = "`knock` returns nothing. To return a value, use `return` and declare the type: `func knock(): int`.";
    for (line, says) in [
        ("let a: int = one.door.left(); print(a);", None),
        ("let a: text = one.door.left(); print(a);", Some("'a' must be text, got int.")),
        ("let a = one.door.knock(1); print(a);", Some(nothing)),
        ("let a: text = await one.door.swing(); print(a);", Some("'a' must be text, got int.")),
        ("what.door.needed = \"a\";", Some("'needed' must be int, got text.")),
        ("for one in world.all(Door) { print(one); }", Some("'Door' is a behaviour. Queries only support a `component` or a tag. Add a tag to the entities and use `world.query(door)`.")),
        ("for one in world.all(Dor) { print(one); }", Some("Component 'Dor' isn't declared in any script.")),
    ] {
        assert_eq!(said(line), says.map(str::to_owned).into_iter().collect::<Vec<_>>(), "{line}");
    }
}

/// Until now it was found in a behaviour alone, and the others said it when they ran.
#[test]
fn a_member_that_no_entity_has_is_found_everywhere() {
    const PATH: &str = "scripts/Tools.hor";
    let found = |script: &str| -> Vec<String> {
        let mut app = project();
        app.set_file("project.hor", "project { name: \"Arena\", namespace: Arena, version: 0.1.0, tags: [player] }").unwrap();
        app.set_file(PATH, format!("namespace Arena;\n{script}\n")).unwrap();
        let found = app.diagnostics(PATH).unwrap();
        found.iter().filter(|one| one.severity.is_error()).map(|one| one.message.clone()).collect()
    };
    for script in [
        "func free(one: Entity) { print(one.nonsense); }",
        "func many(all: list<Entity>) { for one in all { print(one.nonsense); } }",
        "class Hold(one: Entity) { public: func a() { print(one.nonsense); } }",
        "behaviour Seer { func a() { print(world.query(player).map(one => one.nonsense)); } }",
        "behaviour Seer { func a() { print(world.query(player).filter(one => one.nonsense > 1).length); } }",
        "behaviour Seer { func a() { print(world.query(player).filter(one => one.enabled).map(one => one.nonsense)); } }",
        "behaviour Seer { func a() { print(world.query(player).min_by(one => one.nonsense)); } }",
    ] {
        let found = found(script);
        assert!(found.len() == 1 && found[0].contains("'nonsense'"), "{script}\n{found:?}");
    }
    for script in [
        "func free(one: Entity) { print(one.position); one.enabled = false; }",
        "func many(all: list<Entity>) { for one in all { print(one.position.x); } }",
        "class Hold(one: Entity) { public: func a() { print(one.position); } }",
        "behaviour Seer { func a() { print(world.query(player).filter(one => one.enabled).map(one => one.position.x)); } }",
        "behaviour Seer { func a() { print([\"a\"].map(one => one.length)); } }",
        "struct Row { nonsense: int } func sums(all: list<Row>) { print(all.map(one => one.nonsense)); }",
        // A name of its own isn't the entity.
        "func free(one: Entity, rows: list<text>) { print(rows.map(one => one.length)); print(one.position); }",
    ] {
        assert_eq!(found(script), [""; 0], "{script}");
    }
}

#[test]
fn mesh_cast_shadows_quick_fixes_booleans_to_on_and_off() {
    let mut app = project();
    app.set_package_roots(&[""]).unwrap();
    app.set_file("project.hor", "project { name: \"Arena\", namespace: Arena, version: 0.1.0 }").unwrap();
    for (bad, fix) in [("true", "on"), ("false", "off")] {
        app.set_file("scenes/Main.scene.hor", format!("scene 3d\nentity Hero {{ Mesh3D mesh {{ asset: \"a.glb\", cast_shadows: {bad} }} }}\n")).unwrap();
        let found = app.diagnostics("scenes/Main.scene.hor").unwrap();
        let [one] = &found[..] else { panic!("scene {bad}: {found:?}") };
        assert_eq!(one.code, "T010");
        assert!(one.message.contains("on, off, only"), "{one:?}");
        assert_eq!(one.suggestion.as_deref(), Some(fix), "{one:?}");
    }
    app.set_file(SCRIPT, "namespace Arena;\nbehaviour Hero {\n    on ready { me.mesh.cast_shadows = only; }\n}\n").unwrap();
    app.set_file("scenes/Main.scene.hor", "scene 3d\nentity Hero { Mesh3D mesh { asset: \"a.glb\", cast_shadows: only }, Hero hero {} }\n").unwrap();
    assert_eq!(app.diagnostics("scenes/Main.scene.hor").unwrap(), []);
    assert_eq!(app.diagnostics(SCRIPT).unwrap(), []);
    for (bad, fix) in [("true", "on"), ("false", "off")] {
        app.set_file(SCRIPT, format!("namespace Arena;\nbehaviour Hero {{\n    on ready {{ me.mesh.cast_shadows = {bad}; }}\n}}\n")).unwrap();
        let found = app.diagnostics(SCRIPT).unwrap();
        let [one] = &found[..] else { panic!("script {bad}: {found:?}") };
        assert_eq!(one.code, "T010");
        assert!(one.message.contains("on, off, only"), "{one:?}");
        assert_eq!(one.suggestion.as_deref(), Some(fix), "{one:?}");
    }
}
