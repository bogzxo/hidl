//! What `hidl check` says about the scripts of a 2D project: only what they do with the components of the engine.
use std::{fs, path::Path, process::Command};

const SCENE: &str = "scene 2d
entity Sign { position: (0, 0), Sprite2D look { tint: 0xffffff }, Sign sign {}, entity Lamp { Light2D glow {} } }
entity Player { CharacterBody2D body {}, RenderPipeline2D pipeline {} }";

/// The exit code and the output of `hidl check` for this line in a behaviour on `Sign`.
fn check(name: &str, line: &str) -> (i32, String) {
    check_scene(name, line, SCENE)
}

fn check_scene(name: &str, line: &str, scene: &str) -> (i32, String) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("world2d_{name}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("scenes")).unwrap();
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::write(root.join("project.hor"), "project { name: \"Flat\", namespace: Flat, version: 1.0.0, tags: [sign], layers: [back, front] }").unwrap();
    fs::write(root.join("scenes/Main.scene.hor"), scene).unwrap();
    // A file that a scene names has to be there.
    fs::write(root.join("a.png"), "").unwrap();
    let script = format!("behaviour Sign {{ var seen: dynamic = null; on fixed_tick(dt: f32) {{ {line} }} }}");
    fs::write(root.join("scripts/Sign.hor"), script).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(&root).args(["check", "."]).output().unwrap();
    (output.status.code().unwrap(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
}

#[test]
fn a_member_that_a_2d_component_does_not_have_is_an_error() {
    for (line, parts) in [
        ("me.look.order = 3;", ["'me.look' (Sprite2D) has no member 'order'", "Did you mean 'order_in_layer'"]),
        ("me.look.flip_z = true;", ["no member 'flip_z'", "error[T019]"]),
        ("this.seen = me.look.asse;", ["no member 'asse'", "Did you mean 'asset'"]),
        ("nodes.Lamp.glow.rnge = 2.0;", ["(Light2D) has no member 'rnge'", "Did you mean 'range'"]),
        ("let player = scene.Player; player.body.velocty = (0.0, 0.0);", ["no member 'velocty'", "Did you mean 'velocity'"]),
        ("for one in world.query(sign) { one.look.order = 3; }", ["has no member 'order'", "Did you mean 'order_in_layer'"]),
        ("for one in world.query(sign) { one.lok.visible = true; }", ["has no member 'lok'", "Did you mean 'look'"]),
        ("me.look.nine_slice_border = null;", ["can't be null", "error[T010]"]),
        ("me.score = 2;", ["'me' has no member 'score'", "error[T019]"]),
        ("println(world.query(sign).first());", ["list<Entity> has no member 'first'", "error[T019]"]),
        ("println(world.query(sign).lenght);", ["Did you mean 'length'?", "error[T019]"]),
        ("me.layer = 1;", ["'me' has no member 'layer'", "error[T019]"]),
        ("this.seen = me.tag;", ["'me' has no 'tag'. Use 'tags'", "error[P007]"]),
        ("for (one in world.query(sign)) { this.seen = one.tag; }", ["'one' has no 'tag'. Use 'tags'", "error[P007]"]),
        ("me.look.smooth = true;", ["'smooth' is read-only", "error[T010]"]),
        ("} } component Hop { speed: int in 240 to 620 = 4_560 } behaviour Rest { on ready {", ["'speed' must be from 240 to 620", "error[T010]"]),
    ] {
        let (code, text) = check("refused", line);
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{line} {text}");
        assert!(parts.iter().all(|part| text.contains(part)), "{line} {text}");
    }
}

#[test]
fn everything_else_in_2d_is_left_alone() {
    for line in [
        "me.look.sorting_layer = front; me.look.blend_mode = additive; me.position += (1, 0); let on = input.held(jump);",
        "let seen = world.query(sign); let jump = input.pressed(jump); this.seen = jump;",
        "scene.Player.pipeline.set_bloom(true, 0.5, 0.8); scene.Player.body.velocity.x = 2.0;",
        "me.look.asset = \"a.png\"; me.look.tint = 0x101010; me.look.nine_slice_border = (4, 4, 4, 4);",
        "me.pose.position.x += 1.0; for (one in world.query(sign)) { one.look.order_in_layer = 3; }",
    ] {
        let (code, text) = check("accepted", line);
        assert_eq!(code, 0, "{line} {text}");
    }
}

/// Fields of a component of the script's own and of the engine's, over `me`, the scene and a query.
#[test]
fn a_value_that_does_not_fit_a_field_is_an_error() {
    let scene = "scene 2d
entity Sign { position: (0, 0), Sprite2D look { tint: 0xffffff }, CharacterBody2D body {}, Jar jar {}, Sign sign {} }
entity Fly { position: (0, 0), tags: [sign], Fly fly {} }";
    let around = |line: &str| {
        format!("{line} }} }} component Jar {{ flies: int = 0, name: text = \"\" }} component Fly {{ speed: f32 = 1 }} behaviour Rest {{ on ready {{")
    };
    for (line, message) in [
        ("me.jar.flies = \"one\";", "'flies' must be int, got text."),
        ("me.jar.flies = true;", "'flies' must be int, got bool."),
        ("me.jar.flies += 0.5;", "'flies' must be int, got float. Convert it with `as int`."),
        ("me.jar.flies = me.jar.flies * 0.5;", "'flies' must be int, got float."),
        ("me.jar.name = 4;", "'name' must be text, got int."),
        ("me.body.velocity = 3;", "'velocity' must be vec2, got int."),
        ("me.body.velocity = vec3(0, 0, 0);", "'velocity' must be vec2, got vec3."),
        ("me.position = 5;", "'position' must be vec2, got int."),
        ("me.scale = 2;", "'scale' must be vec2, got int."),
        ("me.look.visible = 1;", "'visible' must be bool, got int."),
        ("me.look.tint = \"red\";", "'tint' must be a color such as `0xff4040`, got text."),
        ("me.enabled = \"no\";", "'enabled' must be bool, got text."),
        ("let n: text = me.jar.flies;", "'n' must be text, got int."),
        ("let n: text = scene.Sign.jar.flies;", "'n' must be text, got int."),
        ("scene.Sign.jar.flies = true;", "'flies' must be int, got bool."),
        ("for one in world.query(sign) { one.fly.speed = \"x\"; }", "'speed' must be f32, got text."),
        ("for one in world.query(sign) { one.flyy.speed = 1; }", "has no member 'flyy'"),
    ] {
        let (code, text) = check_scene("wrong_values", &around(line), scene);
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{line} {text}");
        assert!(text.contains(message), "{line} {text}");
    }
    for line in [
        "me.jar.flies += 1; me.jar.flies = 7 / 2; me.jar.flies = 2.5 as int; me.jar.flies = max(me.jar.flies - 2, 0);",
        "me.jar.name = $\"{me.jar.flies}\"; me.jar.name += \"x\"; me.jar.name += 1;",
        "me.body.velocity = vec2(1, 2) * dt; me.body.velocity = (1, 2); me.body.velocity *= 0.5; me.position += vec2(1, 0) * 3.0;",
        "me.look.tint = 0xff4040; me.scale = (2, 2); me.enabled = !me.look.visible;",
        "for one in world.query(sign) { one.fly.speed = 2; one.fly.speed *= 1.5; one.position.x = 4; }",
        "let any: dynamic = 5; me.jar.name = any; let n: f32 = me.jar.flies; me.position.x = me.jar.flies;",
    ] {
        let (code, text) = check_scene("right_values", &around(line), scene);
        assert_eq!(code, 0, "{line} {text}");
    }
}

/// There is no player among these tests. A copy of this program under its name says that it was asked.
#[test]
fn a_game_that_the_check_refuses_does_not_start() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("world2d_starts");
    let _ = fs::remove_dir_all(&root);
    for folder in ["game/scenes", "game/scripts", "bin"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    // The player beside a program comes first, and beside the one that is built here there may be one.
    let own = root.join(format!("hidl{}", std::env::consts::EXE_SUFFIX));
    // Linux doesn't start a copy while a program that another test starts still holds it open for writing. A link was never open.
    if fs::hard_link(env!("CARGO_BIN_EXE_hidl"), &own).is_err() {
        fs::copy(env!("CARGO_BIN_EXE_hidl"), &own).unwrap();
    }
    fs::copy(&own, root.join(format!("bin/horizon-player{}", std::env::consts::EXE_SUFFIX))).unwrap();
    // On one line, as the specification writes it.
    let project = "project { name: \"Flat\", namespace: Flat, version: 1.0.0, entry_scene: \"scenes/Main.scene.hor\" }";
    fs::write(root.join("game/project.hor"), project).unwrap();
    fs::write(root.join("game/scenes/Main.scene.hor"), "scene 2d\nentity Sign { Sprite2D look {}, Sign sign {} }\n").unwrap();
    let run = |line: &str| {
        fs::write(root.join("game/scripts/Sign.hor"), format!("behaviour Sign {{ on ready {{ {line} }} }}")).unwrap();
        let done = Command::new(&own).args(["run", "game"]).current_dir(&root).env("PATH", root.join("bin")).output().unwrap();
        (done.status.code(), String::from_utf8([done.stdout, done.stderr].concat()).unwrap())
    };
    let (right, wrong) = (run("me.look.visible = false;"), run("me.jar.x = 1;"));
    assert!(right.1.contains("--project"), "{right:?}");
    assert!(wrong.0 == Some(1) && wrong.1.contains("error[T019]") && !wrong.1.contains("--project"), "{wrong:?}");
}

/// A script needs no `expects` for a call, and then only its name and what it gives say whose it is.
#[test]
fn an_animation_and_a_sound_beside_each_other_both_play() {
    let scene = "scene 2d
entity Sign { position: (0, 0), Sprite2D look { tint: 0xffffff }, Animator2D anim {}, AudioSource2D horn {}, Sign sign {} }";
    for line in [
        "me.horn.play();",
        "me.horn.stop();",
        "scene.Sign.horn.play();",
        "let horn = me.horn; horn.play();",
        "me.anim.play(\"run\");",
        "me.anim.play(clip: \"run\"); me.anim.stop();",
    ] {
        let (code, text) = check_scene("both_play", line, scene);
        assert_eq!(code, 0, "{line} {text}");
    }
    let (code, text) = check_scene("both_play", "me.anim.play(loop: true);", scene);
    assert_eq!(code, 1, "{text}");
}

/// Words such as `play` and `show` are in the engine too, and nothing in a script says what a neighbour is.
#[test]
fn a_behaviour_can_name_its_functions_as_the_engine_does() {
    let scene = "scene 2d
entity Sign { Animator2D anim {}, AudioSource2D horn {}, Door door {}, Sign sign {}, entity Eye { Camera2D camera { active: false } } }";
    let around = |line: &str| {
        format!(
            "{line} }} }} behaviour Door {{ var said: text = \"\"; func play() {{ this.said = \"\"; }} \
             func show(name: text, loud: bool = false, times: int = 1): int {{ this.said = name; times }} }} behaviour Rest {{ on ready {{"
        )
    };
    for line in [
        "me.door.play(); me.anim.play(\"run\"); me.anim.play(clip: \"run\"); me.horn.play();",
        "me.door.show(\"a\"); me.door.show(\"a\", loud: true); me.door.show(\"a\", times: 2); scene.Sign.door.show(loud: true, name: \"a\");",
        "let door = scene.Sign.door; let n: int = door.show(\"a\", times: 2); me.door.show(\"a\", true, 2);",
        "me.Eye.camera.show(fade: 1s); me.Eye.camera.show(); scene.Sign.Eye.camera.show(fade: 1s, ease: in_out_sine);",
    ] {
        let (code, text) = check_scene("own_names", &around(line), scene);
        assert_eq!(code, 0, "{line} {text}");
    }
    for (line, message) in [
        ("me.door.show(\"a\", quiet: true);", "'quiet'"),
        ("me.Eye.camera.show(times: 2);", "times"),
        ("me.anim.play(loud: true);", "loud"),
    ] {
        let (code, text) = check_scene("own_names", &around(line), scene);
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{line} {text}");
        assert!(text.contains(message), "{line} {text}");
    }
}

#[test]
fn a_neighbour_or_a_prefab_that_is_missing_is_an_error() {
    let script = "} } component Purse { coins: int = 0 } behaviour Shop { expects { purse: Purse } on ready {";
    for (entity, parts) in [
        ("entity A { Shop shop {} }", ["error[T022]", "Purse purse"]),
        ("entity A : prefabs.gone {}", ["error[T023]", "Unknown prefab 'gone'"]),
    ] {
        let (code, text) = check_scene("missing", script, &format!("{SCENE}\n{entity}"));
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{entity} {text}");
        assert!(parts.iter().all(|part| text.contains(part)), "{entity} {text}");
    }
    let (code, text) = check_scene("missing", script, &format!("{SCENE}\nentity A {{ Purse purse {{}}, Shop shop {{}} }}"));
    assert_eq!(code, 0, "{text}");
}

#[test]
fn a_hook_that_does_not_exist_names_the_ones_that_do() {
    for (hook, said) in [
        ("on start {", "Unknown hook `on start`. Use `on ready`"),
        ("on ready(dt) {", "`on ready` takes no parameters"),
        ("on tick {", "`on tick` takes one parameter, for example `on tick(dt)`"),
    ] {
        let (code, text) = check("hooks", &format!("}} {hook}"));
        assert!(code == 1 && text.contains(said), "{hook} {text}");
    }
}

/// Runs a line of a script and a scene, and gives what is written instead for each old name.
#[test]
fn old_names_say_the_new_one() {
    for (line, new) in [
        ("me.at = (1.0, 2.0);", "position"),
        ("this.seen = me.look.asset_path;", "asset"),
        ("me.look.casts_shadows = true;", "cast_shadows"),
        ("me.look.layer = 1;", "sorting_layer"),
        ("me.look.color = 0xff00ff;", "tint"),
        ("me.look.blend_mode = \"additive\";", "additive"),
        ("me.look.blend_mode = \"Additive\";", "additive"),
        ("for one in world.query(\"sign\") { one.enabled = false; }", "sign"),
        ("for one in world.query(sign) { this.seen = one.at; }", "position"),
        ("this.seen = input.pressed(\"jump\");", "jump"),
        ("this.seen = \"sign\" in me.tags;", "sign"),
        ("scene.Player.pipeline.set_preset(\"pbr\");", "pbr"),
        ("this.seen = input.down(jump);", "held"),
        ("this.seen = scene.Sign.Lamp.glow.radius;", "range"),
    ] {
        let (code, text) = check("old_script", line);
        assert_eq!((code, text.matches(": error[P007]").count()), (1, 1), "{line} {text}");
        assert!((text.contains(&format!("'{new}'")) || text.contains(&format!("`{new}`"))), "{line} {text}");
    }
    for (field, new) in [
        ("tags: [\"sign\"]", "sign"),
        ("layer: \"front\"", "front"),
        ("at: (0, 0)", "position"),
        ("Sprite2D look { asset_path: \"a.png\" }", "asset"),
        ("Sprite2D look { blend_mode: Additive }", "additive"),
        ("RigidBody2D body { linear_drag: 1 }", "linear_damping"),
        ("RigidBody2D body { simulation_type: static }", "kind"),
        ("RigidBody2D body { mask: [\"front\"] }", "front"),
        ("RigidBody2D body { continuous_collision: true }", "continuous"),
        ("Collider2D body { shape: \"Aabb\" }", "box"),
        ("AudioSource2D sound { sound_path: \"a.wav\" }", "audio"),
        ("RigidBody2D body { stops_flush: true }", "character_contacts"),
        ("Light2D lamp { radius: 80 }", "range"),
        ("Light2D lamp { aperture: 90deg }", "outer_angle"),
        ("ParticleEmitter2D dust { maximum: 8 }", "max_particles"),
    ] {
        let (code, text) = check_scene("old_scene", "", &format!("scene 2d\nentity A {{ {field} }}"));
        assert_eq!((code, text.matches(": error[P007]").count()), (1, 1), "{field} {text}");
        assert!((text.contains(&format!("'{new}'")) || text.contains(&format!("`{new}`"))), "{field} {text}");
    }
    // The number of this one means something else now, so the name alone isn't enough.
    let (_, text) = check_scene("old_scene", "", "scene 2d\nentity A { Light2D lamp { aperture: 90deg } }");
    assert!(text.contains("so halve the old value"), "{text}");
}

/// A name of the script's own wins where a known name can stand, but only if it can be one.
#[test]
fn a_variable_in_place_of_a_known_name_has_to_be_a_text() {
    for line in [
        "let jump = \"fire\"; this.seen = input.pressed(jump);",
        "let sign: text = me.name; for one in world.query(sign) { one.enabled = false; }",
        "let front = 2; me.look.sorting_layer = front;",
        "let jump = true; this.seen = input.pressed(actions.jump);",
    ] {
        let (code, text) = check("own_fits", line);
        assert_eq!(code, 0, "{line} {text}");
    }
    for (line, says) in [
        ("let jump = true; this.seen = input.pressed(jump);", "`actions.jump`"),
        ("let sign = 3; for one in world.query(sign) { one.enabled = false; }", "`tags.sign`"),
        ("let front = 2.5; me.look.sorting_layer = front;", "`layers.front`"),
        ("let additive = true; me.look.blend_mode = additive;", "Rename the variable."),
        ("this.seen = input.pressed(jmup);", "Did you mean 'jump'"),
        ("me.look.blend_mode = aditive;", "Did you mean 'additive'"),
        ("me.look.sorting_layer = frnt;", "Did you mean 'front'"),
    ] {
        let (code, text) = check("own_does_not_fit", line);
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{line} {text}");
        assert!(text.contains(says), "{line} {text}");
    }
}

/// `kind` and `shape` are fields of the engine's components too, with names of their own.
#[test]
fn a_field_of_the_scripts_own_holds_what_the_script_says() {
    let with = |body: &str| {
        format!(
            "{body} }} }} enum Mood {{ calm, angry }} const CHASING = 1;
            struct Spot {{ shape: Mood, kind: int }}
            class Enemy {{ public: var kind: int = 0; var shape: Mood = calm; }}
            class Wave {{ public: var first: Enemy = Enemy(); var all: list<Enemy> = [];
                func angry_ones(): int {{ var n = 0; for one in this.all {{ if one.shape == angry {{ n += 1; }} }} return n; }}
                func begins(): bool {{ return this.first.kind == CHASING && this.first.shape != angry && this.all[0].kind == CHASING;"
        )
    };
    for body in [
        "let enemy = Enemy(); if enemy.kind == CHASING { enemy.kind = 2; }",
        "let enemy = Enemy(); let calmer = 3; enemy.shape = angry; if enemy.kind != calmer { enemy.kind = calmer; }",
        "let enemy: Enemy = Wave().first; if enemy.shape == angry { enemy.shape = calm; }",
        "let at = Spot { shape: angry, kind: 1 }; if at.shape == calm || at.kind == CHASING { this.seen = at.kind; }",
        "for one in Wave().all { if one.kind == CHASING { one.shape = angry; } }",
        "for one in Wave().all { if one.shape in [calm, angry] { one.shape = angry; } }",
        "me.look.blend_mode = additive; if Enemy().kind == CHASING { this.seen = 1; }",
    ] {
        let (code, text) = check("own_fields", &with(body));
        assert_eq!(code, 0, "{body} {text}");
    }
    for (body, says) in [
        ("let enemy = Enemy(); enemy.shape = angri;", "'angri' not found. Did you mean 'angry'?"),
        ("let enemy: Enemy = Enemy(); this.seen = enemy.kind == chasin;", "'chasin' not found"),
        ("let amount = 3; me.look.blend_mode = amount; let additive = 1; me.look.blend_mode = additive;", "'additive' is an int of this script"),
    ] {
        let (code, text) = check("own_fields_wrong", &with(body));
        assert_eq!(code, 1, "{body} {text}");
        assert!(text.contains(says), "{body} {text}");
    }
}

#[test]
fn a_2d_document_is_checked() {
    for (field, says) in [
        ("Sprite2D look { emissive: 2 }", "must be a color like 0xffb46b"),
        ("Sprite2D look { asset: 3 }", "'asset' must be text"),
        ("Sprite2D look { flip_z: true }", "has no field 'flip_z'"),
        ("Mesh3D look {}", "' is only available in 3D, but this document is 2D."),
        ("position: (0, 0, 0)", "two numbers"),
        ("origin: middle", "'middle' not found."),
        ("layer: sky", "no layer 'sky'"),
        ("size: 3", "two numbers"),
        ("rotation: 90", "'rotation' must be an angle, found a number. Use `90deg`."),
        ("rotation: -12.5", "Use `-12.5deg`."),
        ("rotation: (0, 90, 0)", "an angle such as `90deg`"),
        ("Light2D lamp { outer_angle: 22.5 }", "Use `22.5deg`."),
        ("Light2D lamp { range: 45deg }", "'range' must be a number, found an angle."),
        ("Light2D lamp { color: (255, 180, 107) }", "Color components of 'color' must be from 0 to 1. Use `0xffb46b`."),
        ("sprite2d look {}", "Use 'Sprite2D' instead of 'sprite2d'"),
        ("Sprite2D look { SortingLayer: back }", "Use 'sorting_layer' instead of 'SortingLayer'"),
        ("Position: (0, 0)", "Use 'position' instead of 'Position'"),
    ] {
        let (code, text) = check_scene("bad_scene", "", &format!("scene 2d\nentity A {{ {field} }}"));
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{field} {text}");
        assert!(text.contains(says), "{field} {text}");
    }
    let fine = "scene 2d
settings { clear: 0x203040 }
entity A {
    position: (0, 1), origin: top_left, rotation: -12.5deg, size: (2, 2), z_offset: 1, layer: front, tags: [sign], locked: true,
    Sprite2D look { asset: \"a.png\", sorting_layer: back, emissive: 0xffffff, emissive_strength: 0.5 },
    RigidBody2D body { kind: static, layer: [front, 2], mask: all },
    Light2D lamp { type: spot, direction: -90deg, outer_angle: 22.5deg, color: (4, 0.5, 0.2) },
}";
    let (code, text) = check_scene("good_scene", "", fine);
    assert_eq!(code, 0, "{text}");
}

#[test]
fn a_scene_without_commas_is_refused() {
    let old = "scene 2d\nentity Sign {\n  position: (0, 0)\n  Sprite2D look { tint: 0xffffff }\n}";
    let (code, text) = check_scene("commas", "", old);
    assert_eq!((code, text.matches("error[P002]").count()), (1, 1), "{text}");
}

/// What the player presses and whether a body stands has a type, so a strict project may count with it.
#[test]
fn what_the_functions_of_the_engine_give_has_a_type() {
    for (line, code) in [
        ("let walk = input.axis(move_x) * dt; this.seen = walk;", 0),
        ("let walk = this.seen * dt; this.seen = walk;", 1),
    ] {
        let (found, text) = check("typed", line);
        assert_eq!(found, 0, "{text}");
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("world2d_typed");
        let project = fs::read_to_string(root.join("project.hor")).unwrap();
        fs::write(root.join("project.hor"), project.replace("name:", "typing: strict, lints: { S001: deny }, name:")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(&root).args(["check", "."]).output().unwrap();
        let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        assert_eq!((output.status.code(), text.contains("error[S001]")), (Some(code), code == 1), "{line} {text}");
    }
}

/// A setting that nothing reads would only look as if it did something.
#[test]
fn a_field_of_the_project_that_nothing_reads_is_refused() {
    for field in ["tick_rate: 60", "workers: 4"] {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("world2d_field");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("scripts")).unwrap();
        fs::write(root.join("project.hor"), format!("project {{ name: \"Flat\", namespace: Flat, version: 1.0.0, {field} }}")).unwrap();
        fs::write(root.join("scripts/Sign.hor"), "behaviour Sign { }").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(&root).args(["check", "."]).output().unwrap();
        let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        let name = field.split(':').next().unwrap();
        assert!(!output.status.success() && said.contains(&format!("A project has no field '{name}'")), "{said}");
        assert!(said.contains("project.hor:1"), "{said}");
    }
}

/// What `hidl check` says to a game with these `actions` whose behaviour does `line`.
fn check_actions(actions: &str, line: &str) -> (bool, String) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("world2d_actions");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::create_dir_all(root.join("scenes")).unwrap();
    fs::write(root.join("scenes/Main.scene.hor"), "scene 2d\nentity A { position: (0, 0) }\n").unwrap();
    let project = format!("project {{ name: \"Flat\", namespace: Flat, version: 1.0.0,\n{actions} }}");
    fs::write(root.join("project.hor"), project).unwrap();
    fs::write(root.join("scripts/Sign.hor"), format!("behaviour Sign {{ on ready {{ {line} }} }}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(&root).args(["check", "."]).output().unwrap();
    (output.status.success(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
}

#[test]
fn a_game_has_keys_of_its_own() {
    let own = "actions: { open_map: [M, Mouse.Middle, Pad.Y], jump: [J], move_x: { minus: [Q], plus: [E, Pad.LeftStickRight] } }";
    let line = "print(input.pressed(open_map)); print(input.held(jump)); print(input.axis(move_x)); print(input.pressed(fire)); print(input.axis(pointer_x)); print(input.pointer());";
    assert_eq!(check_actions(own, line).0, true, "{}", check_actions(own, line).1);
    for (line, wanted) in [
        ("print(input.pressed(open_mpa));", "error[T019]: project.hor has no action 'open_mpa'. Did you mean 'open_map'?"),
        ("print(input.pressed(\"accept\"));", "error[T019]: project.hor has no action 'accept'"),
    ] {
        let (fine, said) = check_actions(own, line);
        assert!(!fine && said.contains(wanted), "{said}");
    }
    for (actions, wanted) in [
        ("actions: [move_x, jump]", "2:10: error[R001]: Actions require a list of keys: `actions: { map: [M, Tab] }`"),
        ("actions: { map: [M, Spcae] }", "2:21: error[R001]: Unknown key 'Spcae'. Did you mean 'Space'?"),
        ("actions: { map: [Mouse.Lft] }", "2:18: error[R001]: Unknown mouse button 'Lft'. Did you mean 'Mouse.Left'?"),
        ("actions: { map: [Pad.Strat] }", "2:18: error[R001]: Unknown gamepad button 'Strat'. Did you mean 'Pad.Start'?"),
        ("actions: { map: M }", "2:17: error[R001]: The keys of `map` must be a list: `[M, Pad.Y]`"),
        ("actions: { move_x: [A, D] }", "2:20: error[R001]: `move_x` requires keys for both directions"),
        ("actions: { zoom: { minus: [A] } }", "2:18: error[R001]: `zoom` requires keys for both directions"),
        ("actions: { throw: [A] }", "2:19: error[R001]: `throw` is a keyword, so scripts can't use this action. Rename it, for example `throw_it`"),
        ("actions: { look_x: [A] }", "2:20: error[R001]: `look_x` is the mouse movement and can't have keys"),
        ("actions: { pointer_y: [A] }", "2:23: error[R001]: `pointer_y` is the pointer position and can't have keys"),
        ("actions: { map: [M], map: [N] }", "error[R001]: Duplicate project property 'map'"),
    ] {
        let (fine, said) = check_actions(actions, "");
        assert!(!fine && said.contains(wanted), "{actions}\n{said}");
    }
}

#[test]
fn what_goes_along_to_another_scene_is_checked() {
    let sent = |line: &str| {
        let script = format!(
            "}} }} behaviour Cave(door: text = \"start\", level: int = 1) for scenes.Main {{ on ready {{ {line} }} }} behaviour Other {{ on ready {{"
        );
        check_scene("scenes", &script, &format!("{SCENE}\nentity Hole {{ Cave cave {{}} }}"))
    };
    for line in [
        "change_scene(scenes.Main);",
        "change_scene(scenes.Main, door: \"west\", level: 3, fade: 0s);",
        "let all = [scenes.Main]; change_scene(all[0], fade: 500ms);",
    ] {
        let (code, text) = sent(line);
        assert_eq!(code, 0, "{line} {text}");
    }
    for (line, said) in [
        ("change_scene(scenes.Mian);", "Scene 'Mian' not found in the project."),
        ("change_scene(scenes.Main, dor: \"west\");", "has no parameter `dor`. Available: door, level."),
        ("change_scene(scenes.Main, level: \"x\");", "Expected int, found text."),
        ("change_scene(scenes.Main, 3);", "The value requires a name: `"),
        ("change_scene();", "The scene must come first: `change_scene(scenes.cave)`."),
        ("change_scene(\"Main\");", "Not a scene. Use `scenes."),
        ("change_scene(scenes.Main, fade: 3);", "`fade` must be a time, for example `0.5s`, or `0s` for no fade."),
        ("let all = [scenes.Main]; change_scene(all[0], level: 2);", "Values can only be passed to a scene that is named here:"),
    ] {
        let (code, text) = sent(line);
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{line} {text}");
        assert!(text.contains(said), "{line} {text}");
    }
}

#[test]
fn what_a_game_keeps_is_checked() {
    for line in [
        "save(\"place\", me.position); save(\"list\", [1, 2]); save(\"gone\", null);",
        "let best: int = load(\"best\") ?? 0; let place: vec2? = load(\"place\"); save(\"best\", best + 1);",
    ] {
        let (code, text) = check("kept", line);
        assert_eq!(code, 0, "{line} {text}");
    }
    for (line, said) in [
        ("save(\"a\", me);", "`save` can't store entities or components. Store the required"),
        ("save(\"a\", me.look);", "`save` can't store entities or components. Store the required"),
        ("save(\"a\", scene.Player);", "`save` can't store entities or components. Store the required"),
        ("save(\"a\", this);", "`save` can't store an object of a class"),
        ("save(\"a\", (x: int) => x);", "`save` can't store a function"),
        ("let best: int = load(\"best\");", "`load` returns `null` if nothing was saved. Use the type `int?`"),
    ] {
        let (code, text) = check("kept", line);
        assert_eq!((code, text.matches(": error[").count()), (1, 1), "{line} {text}");
        assert!(text.contains(said), "{line} {text}");
    }
}

/// Compiling ends with the first mistake about a type. Whoever asks what is wrong hears about each of them.
#[test]
fn every_mistake_about_a_type_is_said() {
    let (code, text) = check("types", "let a: int = \"a\"; let b: text = 5; let c: int = a; let d: bool = b; } on ready { let e: int = 1.5;");
    assert_eq!((code, text.matches(": error[T0").count()), (1, 4), "{text}");
}

#[test]
fn the_folder_for_saves_is_one_that_every_system_takes() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("world2d_save_folder");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.hor"), "namespace A;\nfunc main(args: list<text>): int { return 0; }").unwrap();
    for (folder, right) in [
        ("\"Coin Run (Ann Lee)\"", true),
        ("\"münzen.2\"", true),
        ("\"\"", false),
        ("\"a/b\"", false),
        ("\"..\"", false),
        ("\"Con.old\"", false),
        ("\"lpt1\"", false),
        ("coins", false),
        ("[\"a\"]", false),
    ] {
        let manifest = format!("project {{ name: \"A\", namespace: A, version: 1.0.0, save_folder: {folder} }}");
        fs::write(root.join("project.hor"), manifest).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(&root).args(["check", "."]).output().unwrap();
        let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        assert_eq!((output.status.success(), said.contains("Expected a folder name that is valid on all systems, such as")), (right, !right), "{folder} {said}");
    }
}
