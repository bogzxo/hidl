//! What `hidl check` says about the scripts of a 2D project: only what they do with the components of the engine.
use std::{fs, path::Path, process::Command};

const SCENE: &str = "scene 2d
entity Sign { at: (0, 0) Sprite2D look { tint: 0xffffff } Sign sign {} entity Lamp { Light2D glow {} } }
entity Player { CharacterBody2D body {} RenderPipeline2D pipeline {} }";

/// The exit code and the output of `hidl check` for this line in a behaviour on `Sign`.
fn check(name: &str, line: &str) -> (i32, String) {
    check_scene(name, line, SCENE)
}

fn check_scene(name: &str, line: &str, scene: &str) -> (i32, String) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("world2d_{name}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("scenes")).unwrap();
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::write(root.join("project.hor"), "project { name: \"Flat\", namespace: Flat, version: 1.0.0 }").unwrap();
    fs::write(root.join("scenes/Main.scene.hor"), scene).unwrap();
    let script = format!("behaviour Sign {{ var seen: dynamic = null; on fixed_tick(dt: f32) {{ {line} }} }}");
    fs::write(root.join("scripts/Sign.hor"), script).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(&root).args(["check", "."]).output().unwrap();
    (output.status.code().unwrap(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
}

#[test]
fn a_member_that_a_2d_component_does_not_have_is_an_error() {
    for (line, parts) in [
        ("me.look.order = 3;", ["'me.look' (Sprite2D) has no member 'order'", "suggestion order_in_layer"]),
        ("me.look.flip_z = true;", ["no member 'flip_z'", "error[T019]"]),
        ("this.seen = me.look.asset_pth;", ["no member 'asset_pth'", "suggestion asset_path"]),
        ("nodes.Lamp.glow.radus = 2.0;", ["(Light2D) has no member 'radus'", "suggestion radius"]),
        ("let player = scene.Player; player.body.velocty = (0.0, 0.0);", ["no member 'velocty'", "suggestion velocity"]),
        ("me.look.smooth = true;", ["'smooth' can only be read", "error[T010]"]),
    ] {
        let (code, text) = check("refused", line);
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{line} {text}");
        assert!(parts.iter().all(|part| text.contains(part)), "{line} {text}");
    }
}

#[test]
fn everything_else_in_2d_is_left_alone() {
    for line in [
        // Old names, and the names of documents.
        "me.look.sorting_order = 3; me.look.layer = 1; me.look.color = 0xff00ff; me.look.OrderInLayer = 4;",
        "scene.Player.pipeline.set_bloom(true, 0.5, 0.8); scene.Player.body.velocity.x = 2.0;",
        "me.look.asset_path = \"a.png\"; me.look.tint = 0x101010; me.look.nine_slice_border = null;",
        "me.pose.at.x += 1.0; me.score = 2; for (one in world.query(\"sign\")) { one.look.order = 3; }",
    ] {
        let (code, text) = check("accepted", line);
        assert_eq!(code, 0, "{line} {text}");
    }
}

#[test]
fn a_scene_without_commas_is_read_with_one_hint_about_all_of_it() {
    let old = "scene 2d\nsettings {\n  gravity: (0, -980)\n  clear: 0x101018\n}\nentity Sign {\n  at: (0, 0)\n  Sprite2D look { tint: 0xffffff order_in_layer: 2 }\n  Sign sign {}\n  entity Lamp { Light2D glow {} }\n}";
    let (code, text) = check_scene("commas_old", "", old);
    assert_eq!((code, text.matches("hint[P002]").count()), (0, 1), "{text}");
    assert!(text.contains("hidl fmt"), "{text}");
    let scene = hidl_syntax::format(&hidl_syntax::parse(old, Default::default()).ast);
    let (code, text) = check_scene("commas_new", "", &scene);
    assert_eq!((code, text.contains("P002")), (0, false), "{text}");
}
