use hidl_services::{
    Analysis,
    analysis::{Position, Range, SEMANTIC_TOKEN_MODIFIERS, SEMANTIC_TOKEN_TYPES},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const PREFAB: &str = "prefabs/player.prefab.hor";
const SCENE: &str = "scenes/arena.scene.hor";
const SCRIPT: &str = "PlayerController.hor";

const PLAYER: &str = "prefab Player {
    entity Player {
        Sprite2D sprite { tint: 0xa99bff }
        CharacterBody2D body {}
        PlayerController controller {}
        entity Muzzle { Transform2D pose {} }
        entity HealthBar { Sprite2D art {} }
    }
}";
const ARENA: &str = "scene 2d
entity Hero: prefabs.player {
    Muzzle.pose.at: vec(3, 5),
    sprite.tint: 0xff00ff,
}";
const CONTROLLER: &str = "behaviour PlayerController for prefabs.player {
    on ready {
        let first = me.sprite.tint;
        let second = nodes.Muzzle.pose.at;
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
    assert_eq!(completes(&app, SCRIPT, "me.sprite.")["tint"], "Color");
    assert_eq!(
        completes(&app, SCRIPT, "nodes.Muzzle.")["pose"],
        "Transform2D"
    );
    assert_eq!(
        completes(&app, SCRIPT, "nodes.HealthBar.")["art"],
        "Sprite2D"
    );
    for (query, offset, expected) in [
        ("me.sprite", 5, Position::new(2, 17)),
        ("nodes.Muzzle", 8, Position::new(5, 15)),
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
        "scene 2d { entity Hero: prefabs.player { remove body } }",
    )
    .unwrap();

    assert_eq!(completes(&app, SCRIPT, "me.")["body"], "CharacterBody2D");
    let issues = app.diagnostics(SCENE).unwrap();
    let issue = issues.iter().find(|d| d.code == "W002").unwrap();
    assert!(issue.message.contains("body: CharacterBody2D"));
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
        .find(|d| d.code == "W001")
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
        "scene 2d { entity Hero: prefabs.player { remove body remove Muzzle } }",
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
    app.set_asset_file("assets/sprites/hero.png", true).unwrap();
    app.set_file(
        "project.hor",
        "project { layers: [\"game\"], tags: [\"enemy\"], actions: { jump: 1 } }",
    )
    .unwrap();
    app.set_file(SCRIPT, "behaviour PlayerController for scenes.arena { on ready { let a = assets.sprites.hero; let b = prefabs.player; let c = scene.Hero.sprite; let d = layers.game; let e = tags.enemy; let f = actions.jump; } }").unwrap();
    assert_eq!(
        completes(&app, SCRIPT, "assets.sprites.")["hero"],
        "Texture"
    );
    assert_eq!(completes(&app, SCRIPT, "prefabs.")["player"], "Prefab");
    assert_eq!(completes(&app, SCRIPT, "scene.Hero.")["sprite"], "Sprite2D");
    assert_eq!(completes(&app, SCRIPT, "layers.")["game"], "layers");
    assert_eq!(completes(&app, SCRIPT, "tags.")["enemy"], "tags");
    assert_eq!(completes(&app, SCRIPT, "actions.")["jump"], "actions");
    assert_eq!(
        app.goto(SCRIPT, pos(&app, SCRIPT, "sprites.hero", 10))
            .unwrap()
            .unwrap()
            .path,
        "assets/sprites/hero.png"
    );

    app.set_asset_file("assets/sprites/hero.png", false)
        .unwrap();
    assert!(!completes(&app, SCRIPT, "assets.sprites.").contains_key("hero"));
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
    app.set_file("prefabs/variant.prefab.hor", "prefab { entity Variant: prefabs.player { remove body entity Muzzle { Sprite2D flash {} } } }").unwrap();
    app.set_file(
        "prefabs/loop.prefab.hor",
        "prefab { entity A: prefabs.loop {} }",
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
            .any(|issue| issue.code == "W003")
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
