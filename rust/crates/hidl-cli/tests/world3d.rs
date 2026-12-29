//! What `hidl check` and the editor say about a 3D project. `fixtures/world3d` holds the character controller,
//! its prefab and the hall of the engine's plan as they are printed there.
use hidl_services::{Analysis, analysis::Position};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/world3d");
const SCRIPT: &str = "scripts/CharacterController3D.hor";
const PREFAB: &str = "prefabs/character_controller_3d.prefab.hor";
const HALL: &str = "scenes/Hall.scene.hor";

/// Runs `hidl`, and gives the exit code and everything it printed.
fn hidl(folder: &Path, args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_hidl")).current_dir(folder).args(args).output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code().unwrap(), String::from_utf8(text).unwrap().replace("\r\n", "\n"))
}

/// What is said of the fixture.
const CLEAN: &str = "Checked 6 files, no problems found\n";

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::write(target, fs::read(entry.path()).unwrap()).unwrap();
        }
    }
}

/// A copy of the fixture to break. It is made anew for each test.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("world3d_{name}"));
        let _ = fs::remove_dir_all(&root);
        copy(Path::new(ROOT), &root);
        Self(root)
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }

    /// Checks it with `old` replaced by `new` in a file, and puts the file back.
    fn with(&self, file: &str, old: &str, new: &str) -> (i32, String) {
        self.with_args(file, old, new, &["check", "."])
    }

    fn with_args(&self, file: &str, old: &str, new: &str, args: &[&str]) -> (i32, String) {
        let path = self.0.join(file);
        let before = fs::read_to_string(&path).unwrap();
        assert!(before.contains(old), "{file} has no {old:?}");
        fs::write(&path, before.replacen(old, new, 1)).unwrap();
        let result = hidl(&self.0, args);
        fs::write(&path, before).unwrap();
        result
    }

    /// That this is a mistake, and that the message has each of `parts`.
    fn refuses(&self, file: &str, old: &str, new: &str, parts: &[&str]) {
        let (code, text) = self.with(file, old, new);
        assert_eq!(code, 1, "{new:?} is accepted: {text}");
        for part in parts.iter().chain([&file]) {
            assert!(text.contains(part), "{new:?} doesn't report {part:?}: {text}");
        }
        assert_eq!(text.matches(": error[").count(), 1, "{new:?} reports more than itself: {text}");
    }

    fn accepts(&self, file: &str, old: &str, new: &str) {
        let (code, text) = self.with(file, old, new);
        assert_eq!(code, 0, "{new:?} is refused: {text}");
    }
}

#[test]
fn default_controller_checks_clean() {
    assert_eq!(hidl(Path::new(ROOT), &["check", "."]), (0, CLEAN.into()));
    assert_eq!(hidl(Path::new(ROOT), &["check", "--message-format", "json", "."]), (0, String::new()));
}

/// A project can refuse arithmetic on values whose type nobody knows, in code that runs every tick. The fields
/// of a behaviour, its `dt` and the members of the engine all have a type.
#[test]
fn default_controller_is_fast_enough_for_a_project_that_asks() {
    let project = Project::new("strict");
    let settings = fs::read_to_string(project.0.join("project.hor")).unwrap();
    project.write("project.hor", &settings.replace("typing: checked", "typing: strict, lints: { S001: deny }"));
    assert_eq!(hidl(&project.0, &["check", "."]), (0, CLEAN.into()));
    let (code, text) =
        project.with(SCRIPT, "let velocity = me.body.velocity;", "let velocity: dynamic = me.body.velocity;");
    assert!(code == 1 && text.contains("error[S001]"), "{text}");
}

#[test]
fn misspelled_3d_member_is_an_error() {
    let project = Project::new("misspelled");
    let check = |old, new, parts: &[&str]| project.refuses(SCRIPT, old, new, parts);
    // A field of a component, a sibling, a node, and a function of the engine.
    check("me.hull.offset", "me.hull.ofset", &["T019", "Did you mean 'offset'"]);
    check("me.body.on_floor()", "me.bdy.on_floor()", &["T019", "Did you mean 'body'"]);
    check("nodes.Pivot.arm", "nodes.Pivt.arm", &["T019", "Did you mean 'Pivot'"]);
    check("nodes.Pivot.arm.length", "nodes.Pivot.arm.lenght", &["T019", "Did you mean 'length'"]);
    check("physics3d.raycast", "physics3d.raycst", &["T019", "Did you mean 'raycast'"]);
    check("me.transform.position", "me.transform.att", &["T019", "Available: forward,"]);
    check("input.capture_mouse", "input.capture_mous", &["T019", "Did you mean 'capture_mouse'"]);
    // What may be `null`.
    let instead = |hit| project.with(SCRIPT, "if hit != null { wanted = true; }", hit);
    // An entity that a call has found has what the documents of the project know.
    let (code, text) = instead("if hit != null { wanted = hit.entity.hul.enabled; }");
    assert!(code == 1 && text.contains("T019") && text.contains("Did you mean 'hull'"), "{text}");
    let guarded = instead("if hit != null { wanted = hit.distance > 0.1; }");
    assert_eq!(guarded, (0, CLEAN.into()));
    let (code, text) = instead("wanted = hit.distance > 0.1;");
    assert!(code == 1 && text.contains("T016") && text.contains("'hit'"), "{text}");
    // Calls, values and names.
    check(", world)", ", wrld)", &["T019", "Did you mean 'world'"]);
    check(", world)", ", \"world\")", &["P007", "`world`"]);
    check(", this.stand_height - this.crouch_height, world)", ")", &["T010", "'distance'"]);
    check("me.hull.height = height", "me.hull.height = vec3(1, 1, 1)", &["T010", "'height' must be float, got vec3"]);
    check("this.yaw = me.transform.rotation.y", "me.transform.forward = vec3(1, 0, 0)", &["T010", "read-only"]);
    check("this.show_view();", "me.body.slope_limit = 50;", &["T010", "'slope_limit' must be an angle", "Use `50deg`"]);
    check("this.show_view();", "if me.body.slope_limit > 50 { this.show_view(); }", &["T010", "Use `50deg`"]);
    project.accepts(SCRIPT, "this.show_view();", "me.body.slope_limit = 50deg;");
    check("this.show_view();", "me.rotation = atan2(1, 2);", &["T010", "`transform.orientation = "]);
    check("me.body.on_floor()", "me.body.on_floor", &["T010", "Call it"]);
    check("this.show_view();", "environment.gi.mode = probe;", &["T010", "Did you mean 'probes'"]);
    project.accepts(SCRIPT, "this.show_view();", "environment.gi.mode = probes;");
    project.accepts(SCRIPT, "this.show_view();", "if environment.sky.mode == color { environment.quality = cinematic; }");
    project.accepts(SCRIPT, "this.show_view();", "let gi = environment.gi; gi.mode = probes;");
    // Two groups have a `mode`, and each takes its own words.
    check("this.show_view();", "environment.sky.mode = probes;", &["T010", "'probes' not found"]);
    check("this.show_view();", "environment.sky.mode = colr;", &["T010", "Did you mean 'color'"]);
    check("this.show_view();", "let gi = environment.gi; gi.mode = probe;", &["T010", "Did you mean 'probes'"]);
    check("this.show_view();", "let gi = environment.gi; gi.mode = color;", &["T010", "'color' not found"]);
    check("this.show_view();", "pipeline3d.gi = probes;", &["`environment.gi.mode = probes;`"]);

    let json = hidl(&project.0, &["check", "--message-format", "json", "."]);
    assert_eq!(json, (0, String::new()));
}

#[test]
fn documents_are_checked() {
    let project = Project::new("documents");
    let check = |old, new, parts: &[&str]| project.refuses(PREFAB, old, new, parts);
    check("slope_limit: 46deg", "slope_limt: 46deg", &["T003", "Did you mean 'slope_limit'"]);
    check("slope_limit: 46deg", "slope_limit: 46", &["T010", "'slope_limit' must be an angle", "Use `46deg`"]);
    check("slope_limit: 46deg", "slope_limit: 46s", &["T010", "found a duration"]);
    check("slope_limit: 46deg", "slope_limit: true", &["T010", "such as `90deg`"]);
    check("walk_speed: 4.5", "walk_speed: 4.5deg", &["T010", "'walk_speed' must be a number, found an angle"]);
    check("walk_speed: 4.5", "walk_sped: 4.5", &["T003", "Did you mean 'walk_speed'"]);
    check("Camera3D camera", "Camra3D camera", &["R001", "Did you mean 'Camera3D'"]);
    check("camera_mode: third_person", "camera_mode: thrd_person", &["T010", "Did you mean 'third_person'"]);
    check("size: (0.26, 0.3, 0.26)", "size: 0.3", &["T010", "three numbers"]);
    check("tags: [player]", "tags: [playr]", &["T019", "Did you mean 'player'"]);
    check("tags: [player]", "tag: player", &["P007", "Use 'tags' instead of 'tag'"]);
    check("tags: [player]", "tags: player", &["T010", "'tags' must be a list of names, for example `[player]`"]);
    check("layer: actors", "layer: actor", &["T019", "Did you mean 'actors'"]);
    let blockers = "layer: camera_blockers";
    check(blockers, "layer: \"camera_blockers\"", &["P007", "`camera_blockers`"]);
    check(blockers, "layer: camera_blocker", &["T019", "Did you mean 'camera_blockers'"]);
    check(blockers, "layer: [world, actor]", &["T019", "Did you mean 'actors'"]);
    check(blockers, "layer: [33]", &["T010", "33"]);
    check(blockers, "layer: [world, all]", &["T010", "'all' isn't valid"]);
    check(blockers, "layer: true", &["T010", "' must be `all` or layers of the project, by name or number"]);
    check("position: (0, 1.65, 0)", "size: (0, 1.65, 0)", &["T003", "has no 'size'"]);
    // Things HIDL has in other places, and Horizon can't read here.
    check("position: (0, 1.65, 0)", "position (0, 1.65, 0)", &["P004", "name: value"]);
    check("position: (0, 1.65, 0)", "position: vec3(0, 1.65, 0)", &["P004", "plain values"]);
    check("length: 4", "length: 2 + 2", &["P004", "plain values"]);
    check("length: 4", "length => 4", &["P004", "name: value"]);
    check("length: 4", "length: 4, length: 5", &["T003", "Duplicate 'length'"]);
    check("AudioListener3D ears", "AudioListener3D", &["P004", "requires a name"]);
    project.accepts(PREFAB, "position: (0, 1.65, 0)", "position: (0, 1.65, 0)");
    let check = |old, new, parts: &[&str]| project.refuses(HALL, old, new, parts);
    check("controller.sprint_speed", "controller.sprint_sped", &["T003", "Did you mean 'sprint_speed'"]);
    check("controller.sprint_speed: 8", "Pivot.arm.lenght: 8", &["T003", "Did you mean 'length'"]);
    check("controller.sprint_speed: 8", "remove hul", &["T019", "'hul'"]);
    check("refresh: once", "refresh: onse", &["T010", "Did you mean 'once'"]);
    check("prefabs.character_controller_3d", "prefabs.charactr", &["T023"]);
    project.accepts(HALL, "controller.sprint_speed: 8", "Pivot.arm.length: 8,\n  remove Mannequin");
    project.refuses(HALL, "controller.sprint_speed: 8", "remove hull", &["T022", "`Collider3D hull {},`"]);
    for layers in ["all", "[3]", "camera_blockers", "[world, actors, 3]", "5"] {
        project.accepts(PREFAB, blockers, &format!("layer: {layers}"));
    }
}

/// What other engines have, and what an entity could have, is answered with how it is done here.
#[test]
fn habits_of_other_engines_are_answered_in_3d() {
    let project = Project::new("habits");
    let check = |new, parts: &[&str]| project.refuses(SCRIPT, "this.show_view();", new, parts);
    check("println(vec3.up * 2.0);", &["T010", "`vec3` has no member 'up'", "`vec3(0, 1, 0)`"]);
    check("println(vec3.lerp(me.position, me.position, 0.5));", &["P007", "Use `lerp(…)` without `vec3.`"]);
    check("println(vec3(0, 1));", &["T010", "`vec3` takes three numbers"]);
    check("println(time.delta);", &["R001", "`time` has no function 'delta'", ". Use `await 2s` to wait, or `dt` in `on fixed_tick(dt)` to"]);
    check("println(me.forward);", &["T019", "Use `me.transform.forward`"]);
    check("me.animator.play(\"run\");", &["T019", "`Animator3D animator {}` to its entity"]);
    check("me.audio.play();", &["T019", "'audio'. Add `AudioSource3D audio {}` to its entity"]);
    check("me.collider.enabled = false;", &["T019", "Its `Collider3D` is available as `me.hull`"]);
    check("println(me.get_component(CharacterBody3D));", &["R001", "is a component", "for example `me.body`"]);
    check("println(me.get_node(\"Pivot\"));", &["T019", "Use the scene name of a component or child entity, for example"]);
    check("println(me.get(\"body\"));", &["T019", "Use the scene name of a component or child entity, for example"]);
    check("println(me.CharacterBody3D.velocity);", &["T019", "Its `CharacterBody3D` is available as `me.body`"]);
    check("println(me.Lantern.power);", &["T019", "Use the scene name of a component or child entity, for example"]);
    check("play(\"assets/coin.wav\");", &["R001", "`play_sound("]);
    check("if key_pressed(\"space\") { }", &["R001", "`input.pressed(jump)`"]);
    check("emit(\"died\");", &["R001", "`this.died();`"]);
    check("await seconds(2);", &["R001", "`await 2s;`"]);
    check("me.set_active(false);", &["T019", "`enabled` is false while it is turned off."]);
    check("me.body.add_force(vec3(0, 1, 0));", &["T019", "It moves at its `velocity`. Only a rigid body takes forces."]);
    check("me.body.move_and_slide();", &["T019", "Set its `velocity`"]);
    check("physics3d.AddExplosionForce(me.position);", &["T019", "`physics3d.explode(place, radius: 6, impulse: 6000)`"]);
    check("every(1s);", &["R001", "`while true { await 1s; … }`"]);
    check("println(input.is_action_pressed(\"jump\"));", &["T019", "`input.held(jump)`"]);
    check("println(input.get_axis(\"move_x\"));", &["T019", "`input.axis(move_x)`"]);
}

/// The names from before release 14 are told with the ones they have now.
#[test]
fn the_names_of_before_are_answered_in_3d() {
    let project = Project::new("before");
    let check = |file, old, new, parts: &[&str]| project.refuses(file, old, new, parts);
    check(HALL, "Mesh3D mesh {", "NaniteMesh3D mesh {", &["Unknown component 'NaniteMesh3D'", "Use `Mesh3D`"]);
    check(HALL, "Environment3D environment {", "WorldEnvironment3D environment {", &["Use `Environment3D`"]);
    check(HALL, "Environment3D environment {", "Timeline environment {", &["Unknown component 'Timeline'", "`cutscene.play(this.arrival())`"]);
    check(PREFAB, "position: (0, 1.65, 0)", "at: (0, 1.65, 0)", &["P007", "Use 'position' instead of 'at'"]);
    check(PREFAB, "collision: false", "collide: false", &["P007", "Use 'collision' instead of 'collide'"]);
    let check = |new, parts: &[&str]| project.refuses(SCRIPT, "this.show_view();", new, parts);
    check("println(input.down(jump));", &["P007", "Use 'held'"]);
    check("me.transform.at = vec3(0, 1, 0);", &["P007", "Use 'position'"]);
    let guard = Project::new("before_guard");
    let script = "scripts/Guard.hor";
    guard.write(GUARD, GUARD_PREFAB);
    guard.write(script, GUARD_SCRIPT);
    fs::create_dir_all(guard.0.join("models")).unwrap();
    fs::write(guard.0.join("models/guard.glb"), MODEL).unwrap();
    let check = |old, new, parts: &[&str]| guard.refuses(script, old, new, parts);
    check("animator.play_layer(", "animator.play_on(", &["P007", "Use 'play_layer'"]);
    check("200ms, sync: true)", "200ms, in_step: true)", &["P007", "Use 'sync' instead of 'in_step'"]);
    check("animator.ik_to(", "animator.reach(", &["P007", "Use 'ik_to'"]);
}

/// A prefab that nobody can read is no reason to be silent about it.
#[test]
fn unreadable_documents_are_reported() {
    let project = Project::new("unreadable");
    let (code, text) = project.with(PREFAB, "tags: [player]", "tags: ");
    assert!(code == 1 && text.contains(&format!("{PREFAB}:4:11: error[P003]")), "{text}");
    assert!(!text.contains("error[T"), "{text}");
    fs::write(project.0.join("prefabs/broken.prefab.hor"), b"prefab 3d\nentity A { tags: [\"\xff\"] }").unwrap();
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("prefabs/broken.prefab.hor") && text.contains("utf-8"), "{text}");
}

/// The fixture as an editor has it open.
fn editor() -> Analysis {
    let mut analysis = Analysis::new();
    for path in ["project.hor", SCRIPT, "scripts/Game.hor", PREFAB, HALL, "layouts/hud.layout.hor"] {
        analysis.set_file(path, fs::read_to_string(Path::new(ROOT).join(path)).unwrap()).unwrap();
    }
    analysis.set_package_roots(&[""]).unwrap();
    analysis
}

/// Puts `new` in the place of `old`, and gives where `|` was in it.
fn edit(analysis: &mut Analysis, file: &str, old: &str, new: &str) -> Position {
    let text = fs::read_to_string(Path::new(ROOT).join(file)).unwrap();
    let byte = text.find(old).unwrap() + new.find('|').unwrap();
    analysis.set_file(file, text.replacen(old, &new.replace('|', ""), 1)).unwrap();
    analysis.position(file, byte).unwrap()
}

#[test]
fn completes_and_hovers_3d_members() {
    let mut analysis = editor();
    for path in [SCRIPT, PREFAB, HALL] {
        assert_eq!(analysis.diagnostics(path).unwrap(), [], "{path}");
    }
    let line = "this.show_view();";
    let complete = |analysis: &mut Analysis, file, old, new: &str, expected: &[&str], absent: &[&str]| {
        let at = edit(analysis, file, old, new);
        let found = analysis.completions(file, at).unwrap();
        let labels: Vec<_> = found.iter().map(|item| item.candidate.label.as_str()).collect();
        for label in expected {
            assert!(labels.contains(label), "{new:?} has no {label} in {labels:?}");
        }
        for label in absent {
            assert!(!labels.contains(label), "{new:?} has {label}");
        }
        found
    };
    let mut script = |new, expected: &[&str]| complete(&mut analysis, SCRIPT, line, new, expected, &["Sprite2D"]);
    script("me.|;", &["body", "hull", "transform", "position"]);
    script("me.body.|;", &["on_floor", "leave_floor", "velocity", "slope_limit"]);
    script("me.transform.|;", &["position", "rotation", "orientation", "forward"]);
    script("nodes.|;", &["Pivot", "Mannequin", "Eye"]);
    script("nodes.Pivot.arm.|;", &["length", "return_speed"]);
    script("input.|;", &["axis", "held", "capture_mouse"]);
    script("pipeline3d.|;", &["soft_flashes", "set_preset"]);
    script("environment.|;", &["fog", "wind", "grading", "quality"]);
    script("environment.fog.|;", &["density", "height", "color"]);
    let calls = script("physics3d.|;", &["raycast", "sweep_capsule", "overlap"]);
    let raycast = calls.iter().find(|item| item.candidate.label == "raycast").unwrap();
    let detail = raycast.candidate.detail.as_deref().unwrap();
    assert!(detail.starts_with("(from: vec3, direction: vec3, distance: float") && detail.ends_with("Hit3D?"));
    assert!(raycast.candidate.documentation.is_some());
    let mut prefab =
        |old, new, expected: &[&str], absent: &[&str]| complete(&mut analysis, PREFAB, old, new, expected, absent);
    prefab("slope_limit: 46deg", "|", &["slope_limit", "skin_width"], &["length", "on_floor", "push_force"]);
    prefab("shape: capsule", "shape: |", &["capsule", "box", "mesh"], &["radius"]);
    prefab("camera_mode: third_person", "camera_mode: |", &["third_person", "first_person"], &[]);

    let mut hover = |new: &str, declaration: &str, says: &str| {
        let at = edit(&mut analysis, SCRIPT, line, new);
        let hover = analysis.hover(SCRIPT, at).unwrap().unwrap_or_else(|| panic!("nothing about {new}"));
        assert!(hover.declaration.starts_with(declaration), "{}", hover.declaration);
        assert!(hover.documentation.unwrap_or_default().contains(says), "{new}");
    };
    hover("me.body.on_fl|oor();", "func on_floor(): bool", "Whether it was on a floor after the last step.");
    hover("me.transform.forw|ard;", "forward: vec3", "Read-only.");
    hover("physics3d.ray|cast();", "func raycast(from: vec3", "Returns the first hit of a ray, based on the last physics step.");
    hover("nodes.Pivot.arm.len|gth;", "length: float", "Default: `4`");

    // The editor finds what `hidl check` finds.
    edit(&mut analysis, SCRIPT, line, "me.bdy|;");
    let found = analysis.diagnostics(SCRIPT).unwrap();
    assert_eq!(found.iter().map(|d| (d.code, d.suggestion.as_deref())).collect::<Vec<_>>(), [("T019", Some("body"))]);
}

const GUARD: &str = "prefabs/guard.prefab.hor";
const GUARD_PREFAB: &str = r#"prefab 3d
entity Guard {
    Guard guard {},
    entity Model {
        Mesh3D mesh { asset: "models/guard.glb" },
        Animator3D animator { clip: "Idle", speed: 1, loop: true, playing: true, blend: "Run", blend_weight: 0.5, root_motion: true },
        FootPlacement3D feet { left: "LeftFoot", max_offset: 0.3, speed: 12, slope_weight: 0.5, layer: all },
        entity Hat { BoneAttachment3D grip { bone: "Head" } },
    },
}
"#;
const GUARD_SCRIPT: &str = r#"namespace SolsticeCitadel;

behaviour Guard for prefabs.guard {
    var done: text = "";

    on ready {
        let animator = nodes.Model.animator;
        animator.play("Walk", 200ms);
        animator.play("Walk");
        animator.play("Run", 200ms, sync: true);
        animator.stop();
        animator.speed = 1.5;
        animator.loop = false;
        animator.playing = true;
        animator.clip = "Run";
        animator.time = animator.time + 0.5;
        animator.blend_weight = 0.3;
        animator.play_layer("Spine", "Wave", 200ms, loop: true);
        animator.stop_layer("Spine");
        animator.rotate_bone("Spine", quat.axis_angle(vec3(1, 0, 0), 20deg));
        animator.look_at("Head", me.position + animator.root_motion_delta, 0.5);
        animator.ik_to("Hand", vec3(0, 1, 0));
        animator.release_bone("Hand");
        nodes.Model.feet.enabled = false;
        nodes.Model.Hat.grip.bone = "Hand";
    }

    func on_finished(clip: text) {
        this.done = clip;
    }
}
"#;

/// `me` has the way down to everything below an entity, `nodes` what is there once.
#[test]
fn a_name_that_several_entities_have_is_refused_with_the_ways_to_them() {
    const PREFAB: &str = r#"prefab 3d

entity Guard {
    Guard guard {},
    entity Left { entity Hat { Camera3D eye { fov: 40deg } } },
    entity Right { entity Hat {}, entity Belt { entity Gem {} } },
}
"#;
    const GUARD_SCRIPT: &str = r#"namespace SolsticeCitadel;

behaviour Guard for prefabs.guard {
    on ready {
        nodes.Gem.enabled = false;
        me.Left.Hat.eye.fov = 50deg;
        nodes.Right.Hat.enabled = false;
    }
}
"#;
    let project = Project::new("ways");
    let script = "scripts/Guard.hor";
    project.write(GUARD, PREFAB);
    project.write(script, GUARD_SCRIPT);
    project.accepts(script, "ready", "ready");
    let ways = &["2 child entities are named 'Hat'. Use `me.Left.Hat` or `me.Right.Hat`."];
    project.refuses(script, "nodes.Gem", "nodes.Hat", ways);
    project.refuses(script, "me.Left.Hat.eye.fov", "me.Left.Hat.eye.fovv", &["fov"]);
    project.refuses(script, "me.Left.Hat.eye", "me.Left.Cap.eye", &["Cap"]);
    // What an entity has itself is what a script gets, so nothing below it may hide behind the same name.
    let scene = "scenes/Guards.scene.hor";
    let two = "scene 3d\n\nentity One : prefabs.guard { entity Boot {} }\nentity Two : prefabs.guard {}\n";
    project.write(scene, two);
    project.accepts(scene, "Boot", "Boot");
    project.refuses(scene, "Boot", "guard", &["P004", "the component Guard", "Scripts only find the component Guard with `guard`"]);
    project.refuses(scene, "Boot", "transform", &["P004", "a member of every entity"]);
    project.refuses(GUARD, "entity Gem {}", "entity Gem {}, entity Gem {}", &["P004"]);
    fs::remove_file(project.0.join(scene)).unwrap();

    let mut analysis = editor();
    analysis.set_file(GUARD, PREFAB).unwrap();
    let text = GUARD_SCRIPT.replace("nodes.Gem.enabled = false;", "nodes.;");
    analysis.set_file(script, &text).unwrap();
    let at = analysis.position(script, text.find("nodes.").unwrap() + 6).unwrap();
    let found = analysis.completions(script, at).unwrap();
    let found: Vec<_> = found.iter().map(|item| item.candidate.label.as_str()).collect();
    assert_eq!(found, ["Left", "Right", "Belt", "Gem"]);
}

#[test]
fn an_animator_is_checked_and_has_help() {
    let project = Project::new("animator");
    let script = "scripts/Guard.hor";
    fs::create_dir_all(project.0.join("models")).unwrap();
    fs::write(project.0.join("models/guard.glb"), MODEL).unwrap();
    project.write(GUARD, GUARD_PREFAB);
    project.write(script, GUARD_SCRIPT);
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert_eq!(code, 0, "{text}");
    project.refuses(GUARD, "speed: 1", "sped: 1", &["speed"]);
    project.refuses(GUARD, "loop: true", "loop: 1", &["loop"]);
    project.refuses(script, "animator.stop();", "animator.stopp();", &["stop"]);
    project.refuses(script, "animator.speed = 1.5;", "animator.speeed = 1.5;", &["speed"]);

    let mut analysis = editor();
    analysis.set_file(GUARD, GUARD_PREFAB).unwrap();
    analysis.set_file(script, GUARD_SCRIPT).unwrap();
    assert_eq!(analysis.diagnostics(script).unwrap(), []);
    assert_eq!(analysis.diagnostics(GUARD).unwrap(), []);
    let mut at = |file: &str, text: &str, old: &str, new: &str| {
        let byte = text.find(old).unwrap() + new.find('|').unwrap();
        analysis.set_file(file, text.replacen(old, &new.replace('|', ""), 1)).unwrap();
        let at = analysis.position(file, byte).unwrap();
        let hover = analysis.hover(file, at).unwrap();
        let hover = hover.map(|hover| hover.declaration + "\n" + &hover.documentation.unwrap_or_default());
        let found = analysis.completions(file, at).unwrap();
        let found: Vec<_> = found.into_iter().map(|item| item.candidate).collect();
        analysis.set_file(file, text).unwrap();
        (found, hover.unwrap_or_default())
    };
    let labels = |found: &[hidl_services::analysis::Candidate]| found.iter().map(|c| c.label.clone()).collect::<Vec<_>>();
    let (found, _) = at(script, GUARD_SCRIPT, "animator.stop();", "animator.|;");
    for name in ["clip", "speed", "loop", "playing", "time", "play", "stop"] {
        let item = found.iter().find(|item| item.label == name);
        let item = item.unwrap_or_else(|| panic!("no {name} in {:?}", labels(&found)));
        assert!(item.documentation.is_some(), "{name}");
    }
    let play = found.iter().find(|item| item.label == "play").unwrap();
    assert_eq!(play.detail.as_deref(), Some("(clip: text, fade?: duration, sync?: bool)"));
    let (found, _) = at(GUARD, GUARD_PREFAB, "speed: 1,", "|");
    let found = labels(&found);
    assert!(found.contains(&"speed".to_owned()) && !found.contains(&"time".to_owned()), "{found:?}");
    let (found, _) = at(script, GUARD_SCRIPT, "    func on_finished", "    |\n    func on_finished");
    let call = found.iter().find(|item| item.label == "func on_finished").expect("the function");
    assert!(call.documentation.as_deref().unwrap_or_default().contains("with `loop` off ends"));
    let says = |old: &str, new: &str, wanted: &str, at: &mut dyn FnMut(&str, &str, &str, &str) -> (Vec<_>, String)| {
        let (_, said) = at(script, GUARD_SCRIPT, old, new);
        assert!(said.contains(wanted), "{new}: {said}");
    };
    says("animator.play(\"Walk\", 200ms)", "animator.pl|ay(\"Walk\", 200ms)", "within `fade`", &mut at);
    says("func on_finished", "func on_fin|ished", "with `loop` off ends", &mut at);
    says("animator.speed", "animator.sp|eed", "twice as fast", &mut at);
}

/// The names a state can have stand for themselves, where the engine hands one over just as where it is read.
#[test]
fn the_state_of_a_limp_figure_is_one_of_its_names() {
    let project = Project::new("limp");
    let script = "scripts/Guard.hor";
    fs::create_dir_all(project.0.join("models")).unwrap();
    fs::write(project.0.join("models/guard.glb"), MODEL).unwrap();
    project.write(GUARD, &GUARD_PREFAB.replacen("        Animator3D ", "        Ragdoll3D ragdoll {},\n        Animator3D ", 1));
    let falls = "\n    func on_ragdoll(now) {\n        if now == up { this.done = \"up\"; }\n        let ragdoll = nodes.Model.ragdoll;\n        \
                 if ragdoll.state != lying && now != ragdoll.state { ragdoll.active = false; }\n    }\n}\n";
    project.write(script, &(GUARD_SCRIPT.trim_end().trim_end_matches('}').to_owned() + falls));
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert_eq!(code, 0, "{text}");
    project.refuses(script, "now == up", "now == risng", &["risng", "rising"]);
    project.refuses(script, "!= lying", "!= lyin", &["lyin", "lying"]);
    project.refuses(script, "ragdoll.active = false", "ragdoll.state = up", &["state"]);
    project.accepts(script, "now == up", "up == now");
    // What the script makes itself is not handed over, whatever it is called.
    project.accepts(script, "if now == up { this.done = \"up\"; }", "if true { let now = 1; let up = 1; if now == up { this.done = \"up\"; } }");
}

#[test]
fn asset_annotation_finds_a_missing_file() {
    let project = Project::new("assets");
    fs::create_dir_all(project.0.join("assets")).unwrap();
    fs::write(project.0.join("assets/guard.glb"), MODEL).unwrap();
    let field = "coyote_ticks: int = 6,";
    let accepts = |new: &str| project.accepts(SCRIPT, field, &format!("{field}\n    {new},"));
    let refuses = |new: &str, parts: &[&str]| project.refuses(SCRIPT, field, &format!("{field}\n    {new},"), parts);
    accepts("@asset(\"model\") mesh: text = \"assets/guard.glb\"");
    accepts("@asset(\"model\") mesh: text = \"\"");
    accepts("@asset(\"model\") mesh: text = \"assets/guard.glb#Left hand\"");
    accepts("@asset(\"prefab\") other: text = \"prefabs/character_controller_3d.prefab.hor\"");
    accepts("@color tint: vec3 = vec3(1.0, 1.0, 1.0)");
    refuses("@asset(\"model\") mesh: text = \"assets/gard.glb\"", &["T019", "File 'assets/gard.glb' not found"]);
    refuses("@asset(\"sound\") mesh: text = \"assets/guard.glb\"", &["T010", "' isn't a sound. Supported extensions:"]);
    refuses("@asset(\"modle\") mesh: text = \"\"", &["T010", "Did you mean 'model'"]);
    refuses("@asset(\"model\") mesh: int = 1", &["T010", "@asset requires text"]);
    refuses("@color tint: f32 = 1.0", &["T010", "@color requires a vec3 or vec4, but '"]);
    accepts("leap: f32 in 240 to 1_000 = 420.5");
    accepts("lean: f32 in -5 to 5 = -5");
    refuses("leap: f32 in 240 to 1_000 = 4560", &["T010", "'leap' must be from 240 to 1_000, found 4560"]);
}

/// The smallest model there is.
const MODEL: &[u8] = b"glTF\x02\0\0\0\x18\0\0\0\x04\0\0\0JSON{}  ";

/// Files that a full disk or a stopped download has left, which the game can't use.
#[test]
fn damaged_files_are_told() {
    let project = Project::new("damaged");
    let model = project.0.join("assets/models/guardian.glb");
    fs::write(&model, MODEL).unwrap();
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert!(code == 0 && text.contains(", no problems found"), "{text}");
    for (bytes, why) in [(&MODEL[..22], "this model is truncated"), (&[], "this model is empty or truncated"), (&[0; 64], "not a glTF model")] {
        fs::write(&model, bytes).unwrap();
        let (code, text) = hidl(&project.0, &["check", "."]);
        assert!(code == 1 && text.contains("assets/models/guardian.glb: ") && text.contains(why), "{text}");
    }
    fs::write(&model, MODEL).unwrap();

    let scene = project.0.join(HALL);
    let whole = fs::read_to_string(&scene).unwrap();
    fs::write(&scene, "").unwrap();
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert!(code == 1 && text.contains("Hall.scene.hor") && text.contains("A document must start with 'scene 2d', 'scene 3d', 'prefab 2d'"), "{text}");
    fs::write(&scene, whole.trim_end().strip_suffix('}').unwrap()).unwrap();
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert!(code == 1 && text.matches("Expected '}'").count() == 1, "{text}");
    fs::write(&scene, format!("{whole}\nentity Far {{\n    position: (1e39, 1.5, 0),\n}}\n")).unwrap();
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert!(code == 1 && text.contains("1e39 is out of range"), "{text}");
    // The game reads the turns of an entity as plain numbers.
    for (turn, good) in [("(0, -90, 0.5)", true), ("(0deg, -90deg, 0deg)", false)] {
        fs::write(&scene, format!("{whole}\nentity Far {{\n    rotation: {turn},\n}}\n")).unwrap();
        let (code, text) = hidl(&project.0, &["check", "."]);
        assert!((code == 0) == good && text.contains("without `deg`") != good, "{text}");
    }
    fs::write(&scene, format!("{whole}\nentity Far {{\n    position: (8px, 0, 0),\n}}\n")).unwrap();
    let (code, text) = hidl(&project.0, &["check", "."]);
    assert!(code == 1 && text.contains("must contain plain numbers, found a length"), "{text}");
    // Two more digits, as a layout has them, are no color for the game.
    for (color, good) in [("0x404040", true), ("(0.25, 0.25, 0.25, 0.5)", true), ("0x40404080", false)] {
        let smoke = format!("{whole}\nentity Smoke {{\n    ParticleEmitter3D smoke {{ start_color: {color} }},\n}}\n");
        fs::write(&scene, smoke).unwrap();
        let (code, text) = hidl(&project.0, &["check", "."]);
        assert!((code == 0) == good && text.contains("must have 6 digits") != good, "{color}: {text}");
    }
}

/// A model with many meshes stands in a scene as one entity for each, which names its mesh behind a `#`.
#[test]
fn a_scene_takes_one_mesh_out_of_a_model() {
    let project = Project::new("parts");
    fs::create_dir_all(project.0.join("assets/set #2")).unwrap();
    project.write("assets/set #2/room.gltf", "");
    let model = "asset: \"assets/models/guardian.glb\"";
    project.accepts(HALL, model, "asset: \"assets/set #2/room.gltf\"");
    project.accepts(HALL, model, "asset: \"assets/set #2/room.gltf#Chair (2)\"");
    let gone = "asset: \"assets/set #2/rom.gltf#Chair (2)\"";
    project.refuses(HALL, model, gone, &["T019", "File 'assets/set #2/rom.gltf' not found", "Did you mean"]);
}

/// The names of the 3D engine are there in a 3D project only, and never in place of a script's own.
#[test]
fn only_a_3d_project_has_the_3d_names() {
    let project = Project::new("names");
    for folder in ["prefabs", "scenes", "scripts"] {
        fs::remove_dir_all(project.0.join(folder)).unwrap();
        fs::create_dir(project.0.join(folder)).unwrap();
    }
    let settings = fs::read_to_string(project.0.join("project.hor")).unwrap();
    project.write("project.hor", &settings.replace("entry_scene: \"scenes/Hall.scene.hor\",", ""));
    let script = |body: &str| project.write("scripts/Game.hor", &format!("namespace SolsticeCitadel.Game;\n{body}\n"));
    let check = || hidl(&project.0, &["check", "."]);
    let used = "func f() { physics3d.overlap(vec3(0.0, 0.0, 0.0), 1.0); }\nfunc main(args: list<text>): int => 0;";

    script(used);
    let (code, text) = check();
    assert!(code == 1 && text.contains("Unknown name 'physics3d'"), "{text}");
    project.write("scenes/Flat.scene.hor", "scene 2d\nentity A { Sprte2D b { colr: 1 } }");
    assert!(check().1.contains("Unknown name 'physics3d'"));
    script("func f(hull: Collider3D) {}\nfunc main(args: list<text>): int => 0;");
    assert_eq!(check().0, 1);
    script("func main(args: list<text>): int => 0;");
    let (code, text) = check();
    assert!(code == 1 && text.contains("Did you mean 'Sprite2D'"), "{text}");
    project.write("scenes/Flat.scene.hor", "scene 2d\nentity A { Light2D b {} }");
    assert_eq!(check().0, 0);

    // An empty scene is enough, and every command agrees.
    project.write("scenes/New.scene.hor", "scene 3d");
    script(used);
    for command in ["check", "build", "run"] {
        let (code, text) = hidl(&project.0, &[command, "."]);
        assert_eq!(code, 0, "{command}: {text}");
    }
    script("func f(hull: Collider3D, hit: Hit3D) {}\nfunc main(args: list<text>): int => 0;");
    assert_eq!(check(), (0, "Checked 5 files, no problems found\n".into()));

    let own = "let physics3d = { raycst: 7 };\nfunc pipeline3d(): int => 1;\n\
               func main(args: list<text>): int => physics3d.raycst + pipeline3d();";
    script(own);
    for scene in ["scene 3d", "scene 2d"] {
        project.write("scenes/New.scene.hor", scene);
        assert_eq!(check().0, 0, "{scene}: {}", check().1);
        assert_eq!(hidl(&project.0, &["run", "."]).0, 8, "{scene}");
    }
}

/// A bundled program is compiled again when it starts, without the project's documents.
#[test]
fn a_bundle_of_a_3d_project_still_knows_the_names() {
    let project = Project::new("bundle");
    let game = "func f() { physics3d.overlap(vec3(0.0, 0.0, 0.0), 1.0); }\nfunc main(args: list<text>): int => 5;";
    project.write("scripts/Game.hor", &format!("namespace SolsticeCitadel.Game;\n{game}\n"));
    let exe = project.0.join(format!("game{}", std::env::consts::EXE_SUFFIX));
    let (code, text) = hidl(&project.0, &["build", "-o", exe.to_str().unwrap(), "."]);
    assert_eq!(code, 0, "{text}");
    let output = Command::new(&exe).output().unwrap();
    assert_eq!(output.status.code(), Some(5), "{}", String::from_utf8_lossy(&output.stderr));
}

/// The scene as Hex can write it as well: prefabs by their file, and names in quotes.
fn quoted(scene: &str) -> String {
    let line = |line: &str| {
        let Some(rest) = line.trim_start().strip_prefix("entity ") else {
            return line.to_owned();
        };
        let (head, body) = rest.split_once('{').unwrap();
        let (name, base) = head.split_once(':').unwrap_or((head, ""));
        let base = match base.trim().strip_prefix("prefabs.") {
            Some(name) => format!(" : \"prefabs/{name}.prefab.hor\""),
            None => String::new(),
        };
        format!("entity \"{}\"{base} {{{body}", name.trim())
    };
    scene.lines().map(line).collect::<Vec<_>>().join("\n")
}

#[test]
fn entities_can_have_quoted_names_and_the_file_of_their_prefab() {
    let project = Project::new("quoted");
    let hall = fs::read_to_string(project.0.join(HALL)).unwrap();
    let written = quoted(&hall);
    assert!(written.contains("entity \"Hero\" : \"prefabs/character_controller_3d.prefab.hor\" {"), "{written}");
    project.write(HALL, &written);
    assert_eq!(hidl(&project.0, &["check", "."]), (0, CLEAN.into()));

    let hero = "\"prefabs/character_controller_3d.prefab.hor\"";
    // Beside the scene first, then from the project.
    project.accepts(HALL, hero, "\"../prefabs/character_controller_3d.prefab.hor\"");
    project.accepts(HALL, "entity \"Hero\"", "entity \"My Hero\"");
    project.accepts(HALL, "entity \"Lantern\" {", "entity \"Old Lantern\" {");
    project.refuses(HALL, "controller.sprint_speed", "controller.sprint_sped", &["T003", "sprint_speed"]);
    project.refuses(HALL, hero, "\"prefabs/gone.prefab.hor\"", &["T023", "prefabs/gone.prefab.hor"]);
    project.refuses(HALL, hero, "\"scenes/Hall.scene.hor\"", &["T023"]);
    project.refuses(HALL, "entity \"Crate\"", "entity \"Statue\"", &["P004"]);
}

/// The games in `fixtures/games`. Their images aren't there, so each that they name is made as an empty file.
#[test]
fn nothing_is_said_about_a_whole_2d_game() {
    for name in ["rad_horizon_racer", "solstice_dungeon", "super_solstice"] {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("game_{name}"));
        let _ = fs::remove_dir_all(&root);
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/games").join(name), &root);
        let mut folders = vec![root.clone()];
        let mut scenes = vec![];
        while let Some(folder) = folders.pop() {
            for path in fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let text = fs::read_to_string(&path).unwrap();
                for asset in text.split('"').filter(|text| text.starts_with("assets/")).map(|asset| root.join(asset)) {
                    fs::create_dir_all(asset.parent().unwrap()).unwrap();
                    fs::write(asset, "").unwrap();
                }
                if path.to_str().unwrap().ends_with(".scene.hor") {
                    scenes.push((path, text));
                }
            }
            folders.retain(|folder| !folder.ends_with("assets"));
        }
        let says_nothing = |args: &[&str], how: &str| {
            let (code, text) = hidl(&root, args);
            assert!(code == 0 && text.contains(", no problems found\n") && text.lines().count() == 1, "{name} {how}: {text}");
        };
        says_nothing(&["check", "."], "as it is");
        says_nothing(&["check", "--typing", "strict", "."], "strict");
        for (path, text) in scenes {
            fs::write(path, quoted(&text)).unwrap();
        }
        says_nothing(&["check", "."], "with quotes");
    }
}

#[test]
fn mesh_cast_shadows_takes_on_off_only_and_fixes_booleans() {
    let project = Project::new("cast_shadows");
    for value in ["on", "off", "only"] {
        project.accepts("scenes/Hall.scene.hor", "cast_shadows: on,", &format!("cast_shadows: {value},"));
        project.accepts(
            SCRIPT,
            "this.show_view();",
            &format!("let m = scene.Statue.mesh; m.cast_shadows = {value}; if m.cast_shadows == {value} {{ this.show_view(); }}"),
        );
    }
    for (bad, fix) in [("true", "on"), ("false", "off")] {
        let (code, text) = project.with("scenes/Hall.scene.hor", "cast_shadows: on,", &format!("cast_shadows: {bad},"));
        assert_eq!(code, 1, "scene {bad}: {text}");
        assert!(
            text.contains("T010") && text.contains("on, off, only") && text.contains(&format!("Use `{fix}`")),
            "scene {bad}: {text}"
        );
        let (code, text) = project.with(
            SCRIPT,
            "this.show_view();",
            &format!("scene.Statue.mesh.cast_shadows = {bad}; this.show_view();"),
        );
        assert_eq!(code, 1, "script {bad}: {text}");
        assert!(
            text.contains("T010") && text.contains("on, off, only") && text.contains(&format!("Use `{fix}`")),
            "script {bad}: {text}"
        );
    }
}
