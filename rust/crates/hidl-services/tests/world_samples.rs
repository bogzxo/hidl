//! Scope-aware world IntelliSense over Hex's bundled sample games.

use hidl_services::{Analysis, analysis::Position, lsp::uri::WorkspacePaths};
use std::{collections::BTreeSet, path::Path};

const PROBE: &str = "scripts/Probe.hor";

fn sample(name: &str) -> Option<Analysis> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../hex/samples")
        .join(name);
    if !root.join("project.hor").is_file() {
        return None;
    }
    let mut analysis = Analysis::new();
    let mut paths = WorkspacePaths::default();
    paths.add_root_path(root);
    paths.index_workspace(&mut analysis);
    Some(analysis)
}

/// Writes a behaviour whose body holds `expression` and returns the position of `|` in it.
fn probe(analysis: &mut Analysis, header: &str, expression: &str) -> Position {
    let cursor = expression.find('|').expect("cursor marker");
    let expression = expression.replace('|', "");
    let text = format!(
        "namespace Probe;\n\n{header} {{\n    on ready {{\n        let probe = {expression}\n    }}\n}}\n"
    );
    let byte = text.find(&expression).unwrap() + cursor;
    analysis.set_file(PROBE, text).unwrap();
    analysis.position(PROBE, byte).unwrap()
}

fn labels(analysis: &mut Analysis, header: &str, expression: &str) -> BTreeSet<String> {
    let position = probe(analysis, header, expression);
    analysis
        .completions(PROBE, position)
        .unwrap()
        .into_iter()
        .map(|item| item.candidate.label)
        .collect()
}

fn assert_has(found: &BTreeSet<String>, expected: &[&str]) {
    for name in expected {
        assert!(found.contains(*name), "missing `{name}` in {found:?}");
    }
}

/// The file and source line that "Go to Definition" lands on.
fn definition(analysis: &mut Analysis, header: &str, expression: &str) -> (String, String) {
    let position = probe(analysis, header, expression);
    let location = analysis
        .goto(PROBE, position)
        .unwrap()
        .unwrap_or_else(|| panic!("no definition for {expression}"));
    let line = analysis
        .text(&location.path)
        .unwrap()
        .lines()
        .nth(location.range.start.line)
        .unwrap()
        .trim()
        .to_owned();
    (location.path, line)
}

const MARIO: &str = "behaviour MarioProbe() for prefabs.player";

#[test]
fn super_solstice_members_follow_the_attached_prefab() {
    let Some(mut app) = sample("super_solstice") else {
        return;
    };
    assert_has(
        &labels(&mut app, MARIO, "me.|"),
        &[
            "pose",
            "position",
            "world_position",
            "rotation",
            "scale",
            "enabled",
            "tags",
            "sprite",
            "body",
            "feet",
            "stats",
            "controller",
        ],
    );
    assert_has(
        &labels(&mut app, MARIO, "me.sprite.|"),
        &["asset", "flip_x", "tint", "normal_map"],
    );
    assert_has(
        &labels(&mut app, MARIO, "me.body.|"),
        &["velocity", "on_floor", "on_wall", "gravity_scale"],
    );
    assert_has(
        &labels(&mut app, MARIO, "me.stats.|"),
        &["coins", "score", "lives", "fire_power"],
    );
    assert_has(&labels(&mut app, MARIO, "me.pose.|"), &["position", "scale"]);
    assert_has(
        &labels(&mut app, MARIO, "nodes.|"),
        &["Muzzle", "GroundProbe"],
    );
    assert_has(
        &labels(&mut app, MARIO, "prefabs.|"),
        &["player", "coin", "fireball", "stomper"],
    );
    assert_has(&labels(&mut app, MARIO, "scene.|"), &["Hero", "Camera"]);
    assert_has(&labels(&mut app, MARIO, "actions.|"), &["jump", "fire"]);
    assert_has(&labels(&mut app, MARIO, "tags.|"), &["player", "enemy"]);
    assert_has(&labels(&mut app, MARIO, "layers.|"), &["actors", "ground"]);
}

#[test]
fn super_solstice_definitions_jump_into_documents() {
    let Some(mut app) = sample("super_solstice") else {
        return;
    };
    let player = "prefabs/player.prefab.hor";
    for (expression, path, line) in [
        ("prefabs.play|er", player, "entity Player {"),
        ("me.spri|te", player, "Sprite2D sprite {"),
        ("nodes.Muz|zle", player, "entity Muzzle {"),
    ] {
        let (found, text) = definition(&mut app, MARIO, expression);
        assert_eq!(
            (found.as_str(), text.as_str()),
            (path, line),
            "{expression}"
        );
    }
    let (path, line) = definition(&mut app, MARIO, "scene.He|ro");
    assert_eq!(path, "scenes/World1_1.scene.hor");
    assert!(line.starts_with("entity Hero"), "{line}");
    // The game leaves the keys to the engine. One it gives itself has a place to jump to.
    let project = app.text("project.hor").unwrap().replace(
        "    tags:",
        "    actions: {\n        jump: [J],\n    },\n    tags:",
    );
    app.set_file("project.hor", project).unwrap();
    let (path, line) = definition(&mut app, MARIO, "actions.ju|mp");
    assert_eq!(path, "project.hor");
    assert!(line.starts_with("jump:"), "{line}");

    let position = probe(&mut app, MARIO, "me.world_posi|tion");
    let hover = app.hover(PROBE, position).unwrap().unwrap();
    assert_eq!(hover.declaration, "world_position: vec2");
    let position = probe(&mut app, MARIO, "me.body.on_flo|or()");
    let hover = app.hover(PROBE, position).unwrap().unwrap();
    assert_eq!(hover.declaration, "func on_floor(): bool");
}

#[test]
fn rad_horizon_racer_infers_scope_from_attachments() {
    let Some(mut app) = sample("rad_horizon_racer") else {
        return;
    };
    // No `for` clause: the schema comes from every entity that attaches the behaviour.
    let header = "behaviour RadCarController()";
    assert_has(
        &labels(&mut app, header, "me.|"),
        &["sprite", "headlights", "hull", "tire_smoke", "telemetry"],
    );
    assert_has(
        &labels(&mut app, header, "me.telemetry.|"),
        &["speed_kmh", "night_mode"],
    );
    assert_has(
        &labels(&mut app, header, "nodes.|"),
        &["TailLeft", "TailRight", "ExhaustLeft", "ExhaustRight"],
    );
    assert_has(
        &labels(&mut app, header, "nodes.TailLeft.glow.|"),
        &["enabled", "radius", "color"],
    );
    assert_has(&labels(&mut app, header, "scene.|"), &["PlayerCar"]);
}
