use super::*;

/// The lights of `scenes/Yard.scene.hor` with what `script` says, a line for each: `Lamp still`.
fn told(scene: &str, script: &str, others: &[(&str, &str)]) -> String {
    let scene = format!("scene 3d\n{scene}\n");
    let mut project = Project::default();
    project.read("scenes/Yard.scene.hor", &scene);
    project.read("scripts/all.hor", script);
    others.iter().for_each(|(path, text)| project.read(path, text));
    assert!(!project.is_unclear, "a file of the test can't be read");
    let line = |light: Subject| match light.answer {
        Answer::Still => format!("{} still", light.entity),
        Answer::Moves { by, what } => format!("{} {}:{} {what}", light.entity, by.file.rsplit('/').next().unwrap(), by.line),
        Answer::Unsure { by, what } => {
            let place = by.map_or(String::new(), |by| format!("{}:{} ", by.file.rsplit('/').next().unwrap(), by.line));
            format!("{} {place}{what}", light.entity)
        }
    };
    of_scene(&project, "scenes/Yard.scene.hor", &LIGHTS).into_iter().map(line).collect::<Vec<_>>().join("\n")
}

const LAMP: &str = "entity Lamp { OmniLight3D lamp {}, Play play {} }";

/// What a behaviour on the lamp does with it.
fn by(body: &str) -> String {
    told(LAMP, &format!("behaviour Play {{\n{body}\n}}"), &[])
}

#[test]
fn a_lamp_that_nobody_touches_stands_still() {
    assert_eq!(told("entity Lamp { OmniLight3D lamp {} }", "", &[]), "Lamp still");
    // Its color, its brightness and its range are no movement, and neither is a switch.
    let shine = "on fixed_tick(dt) { me.lamp.color = 0xffaa00; me.lamp.energy = 2; me.lamp.enabled = false; me.enabled = true; }";
    assert_eq!(by(shine), "Lamp still");
    assert_eq!(by("var place: vec3 = vec3(0, 0, 0);\non tick(dt) { this.place = me.position + vec3(0, 1, 0); }"), "Lamp still");
}

#[test]
fn a_script_on_the_lamp_moves_it() {
    assert_eq!(by("on fixed_tick(dt) {\n    me.position.y += dt;\n}"), "Lamp all.hor:3 a script sets its `position`");
    assert_eq!(by("on ready { me.transform.position = vec3(1, 2, 3); }"), "Lamp all.hor:2 a script sets its `position`");
    assert_eq!(by("on ready { me.world_position = vec3(1, 2, 3); }"), "Lamp all.hor:2 a script sets its `world_position`");
    let tween = "on ready { await tween(me.position, to: vec3(0, 1, 0), time: 1s); }";
    assert_eq!(by(tween), "Lamp all.hor:2 a script moves it with `tween`");
    // It shines in every direction, so it can turn.
    assert_eq!(by("on fixed_tick(dt) { me.rotation = vec3(0, 90, 0); me.scale = vec3(2, 2, 2); }"), "Lamp still");
    // A key says when it happens and not whether.
    let key = "on fixed_tick(dt) { if input.pressed(jump) { me.position.y += 1; } }";
    assert_eq!(by(key), "Lamp all.hor:2 a script sets its `position`");
    // Nobody calls it.
    assert_eq!(by("func lift() { me.position.y += 1; }"), "Lamp still");
    assert_eq!(by("func lift() { me.position.y += 1; }\non ready { this.lift(); }"), "Lamp all.hor:2 a script sets its `position`");
}

#[test]
fn what_turns_counts_by_the_kind_of_the_light() {
    let scene = "entity Arm {
    Play play {},
    entity Mid { OmniLight3D lamp {} },
    entity End { position: (0, 0, 2), OmniLight3D lamp {}, entity Tip { OmniLight3D lamp {} } },
    entity Beam { SpotLight3D lamp {} },
    entity Sun { DirectionalLight3D lamp {} },
}";
    let turned = told(scene, "behaviour Play { on fixed_tick(dt) { me.rotation.y += dt; } }", &[]);
    let by = "all.hor:1 a script sets the `rotation` of `Arm`, on which it hangs";
    assert_eq!(turned, format!("Arm/Mid still\nArm/End {by}\nArm/End/Tip {by}\nArm/Beam {by}\nArm/Sun {by}"));
    let moved = told(scene, "behaviour Play { on fixed_tick(dt) { me.position.y += dt; } }", &[]);
    assert_eq!(moved.matches("sets the `position` of `Arm`").count(), 4, "{moved}");
    assert!(moved.contains("Arm/Sun still"), "it is the same sun everywhere: {moved}");
}

#[test]
fn a_script_elsewhere_reaches_it_by_name_by_tag_and_through_functions() {
    let scene = "entity Lamp { tags: [lit], OmniLight3D lamp {}, Door door {} }\nentity Game { Play play {}, entity Low { OmniLight3D lamp {} } }";
    let all = |script: &str| told(scene, &format!("behaviour Door {{ func lift(by: float) {{ me.position.y += by; }} }}\n{script}"), &[]);
    let own = "a script sets its `position`";
    for (script, line) in [
        ("behaviour Play { on ready { scene.Lamp.position = vec3(0, 1, 0); } }", 2),
        ("behaviour Play { on ready { for one in world.query(lit) { one.position = vec3(0, 1, 0); } } }", 2),
        ("behaviour Play { on ready { for one in world.all(Door) { one.lift(2); } } }", 1),
        ("behaviour Play { on ready { scene.Lamp.door.lift(by: 2); } }", 1),
        ("behaviour Play { on ready { lift(scene.Lamp, 2); } }\nfunc lift(what: Entity, by: float) { what.position.y += by; }", 3),
        ("behaviour Play {\n var goal: Entity? = null;\n on ready { this.goal = scene.Lamp; }\n on tick(dt) { this.goal?.position = vec3(0, 1, 0); } }", 5),
        ("behaviour Play { on ready { let all = [scene.Lamp]; all[0].position = vec3(0, 1, 0); } }", 2),
        ("behaviour Play { on ready { let raise = (what: Entity) => { what.position = vec3(0, 1, 0); }; raise(scene.Lamp); } }", 2),
        ("behaviour Play { on ready { scene.Lamp.raise(); } }\nextend Entity { func raise() { this.position = vec3(0, 1, 0); } }", 3),
        ("class Lift(what: Entity) { func go() { this.what.position = vec3(0, 1, 0); } }\nbehaviour Play { on ready { let lift = Lift { what: scene.Lamp }; lift.go(); } }", 2),
        ("behaviour Play { chosen: Entity => scene.Lamp;\n on ready { this.chosen.position = vec3(0, 1, 0); } }", 3),
    ] {
        assert_eq!(all(script), format!("Lamp all.hor:{line} {own}\nGame/Low still"), "{script}");
    }
    let below = all("behaviour Play { on ready { nodes.Low.position = vec3(0, 1, 0); } }");
    assert_eq!(below, format!("Lamp still\nGame/Low all.hor:2 {own}"));
    let child = all("behaviour Play { on ready { me.Low.position = vec3(0, 1, 0); } }");
    assert_eq!(child, below);
}

#[test]
fn what_may_be_another_entity_is_not_sure() {
    let scene = "entity Lamp { tags: [lit], OmniLight3D lamp {}, Collider3D shape {} }\nentity Other { tags: [lit], OmniLight3D lamp {} }\nentity Game { Play play {} }";
    let all = |body: &str| told(scene, &format!("behaviour Play {{ {body} }}"), &[]);
    let maybe = "all.hor:1 maybe a script sets its `position`";
    let two = format!("Lamp {maybe}\nOther {maybe}");
    for body in [
        "on ready { world.query(lit)[2].position = vec3(0, 1, 0); }",
        "on ready { for one in world.query(lit) { if distance(one.position, me.position) < 2 { one.position = vec3(0, 1, 0); } } }",
        "on ready { for one in world.query(lit).filter(one => one.enabled) { one.position = vec3(0, 1, 0); } }",
        "var goal: Entity? = null; on ready { this.goal = scene.Lamp; this.goal = scene.Other; this.goal.position = vec3(0, 1, 0); }",
        "on ready { var goal = scene.Lamp; if input.pressed(jump) { goal = scene.Other; } goal.position = vec3(0, 1, 0); }",
    ] {
        assert_eq!(all(body), two, "{body}");
    }
    // Only what has a collider can be touched.
    let touched = format!("Lamp {maybe}\nOther still");
    assert_eq!(all("func on_contact(contact) { contact.entity.position.y += 1; }"), touched);
    assert_eq!(all("on ready { let hit = physics3d.raycast(me.position, vec3(0, -1, 0), 9); if hit != null { hit.entity.position.y += 1; } }"), touched);
    // One after the other they are both sure.
    let sure = "all.hor:1 a script sets its `position`";
    let both = all("on ready { var goal = scene.Lamp; goal.position = vec3(0, 1, 0); goal = scene.Other; goal.position = vec3(0, 1, 0); }");
    assert_eq!(both, format!("Lamp {sure}\nOther {sure}"));
}

#[test]
fn what_the_scene_gives_a_behaviour_decides() {
    let scene = "entity A { OmniLight3D lamp {}, Swing swing { swings: false } }
entity B { OmniLight3D lamp {}, Swing swing { swings: true } }
entity C { OmniLight3D lamp {}, Swing swing {} }";
    let sure = "all.hor:2 a script sets its `position`";
    let script = "behaviour Swing(swings: bool = true) {\n    on fixed_tick(dt) { if this.swings { me.position.y += dt; } }\n}";
    assert_eq!(told(scene, script, &[]), format!("A still\nB {sure}\nC {sure}"));
    let script = "behaviour Swing(swings: bool = true) {\n    on fixed_tick(dt) { if !this.swings { return; } me.position.y += dt; }\n}";
    assert_eq!(told(scene, script, &[]), format!("A still\nB {sure}\nC {sure}"));
    // Another script changes it, so nobody knows.
    let script = "behaviour Swing(swings: bool = true) {\n    on fixed_tick(dt) { if this.swings { me.position.y += dt; } }\n    on ready { this.swings = !this.swings; }\n}";
    assert_eq!(told(scene, script, &[]), format!("A {sure}\nB {sure}\nC {sure}"));
    let scene = "entity A { OmniLight3D lamp {}, Swing swing { kind: hangs } }\nentity B { OmniLight3D lamp {}, Swing swing {} }";
    let script = "enum Kind { hangs, floats }\nbehaviour Swing(kind: Kind = floats) { on fixed_tick(dt) { match this.kind {\nhangs => {},\nfloats => { me.position.y += dt; },\n} } }";
    assert_eq!(told(scene, script, &[]), "A still\nB all.hor:4 a script sets its `position`");
    let script = "enum Kind { hangs, floats }\nbehaviour Swing(kind: Kind = floats) { on fixed_tick(dt) {\nif this.kind == Kind.floats { me.position.y += dt; } } }";
    assert_eq!(told(scene, script, &[]), "A still\nB all.hor:3 a script sets its `position`");
    // A time that runs against a length that the scene gives comes to an end everywhere.
    let scene = "entity A { OmniLight3D lamp {}, Swing swing { after: 3 } }";
    let script = "behaviour Swing(after: float = 1) { var time: float = 0;\non fixed_tick(dt) { this.time += dt; if this.time > this.after { me.position.y += dt; } } }";
    assert_eq!(told(scene, script, &[]), format!("A {sure}"));
    // By its name only one of them is meant, and which one isn't worked out.
    let script = "behaviour Swing(after: float = 1) {\non fixed_tick(dt) { if me.name == \"B\" { me.position.y += dt; } } }";
    assert_eq!(told(scene, script, &[]), "A all.hor:2 maybe a script sets its `position`");
    // One that is switched off does nothing.
    let scene = "entity A { OmniLight3D lamp {}, Swing swing { enabled: false } }";
    assert_eq!(told(scene, "behaviour Swing { on fixed_tick(dt) { me.position.y += dt; } }", &[]), "A still");
}

#[test]
fn physics_and_bones_move_what_hangs_on_them() {
    let scene = |parts: &str| format!("entity Cart {{ {parts}, entity Lamp {{ OmniLight3D lamp {{}} }} }}");
    let of = |parts: &str, script: &str| told(&scene(parts), script, &[]);
    let by = |kind: &str| format!("Cart/Lamp Yard.scene.hor:2 the `{kind}` of `Cart`, on which it hangs, moves it");
    assert_eq!(of("RigidBody3D body {}, Collider3D shape {}", ""), by("RigidBody3D"));
    assert_eq!(of("RigidBody3D body { kind: kinematic }, Collider3D shape {}", ""), "Cart/Lamp still");
    assert_eq!(of("Collider3D shape {}, Mesh3D look {}", ""), "Cart/Lamp still");
    // It moves only when somebody tells it to, but a platform can take it along.
    let maybe = "Cart/Lamp Yard.scene.hor:2 maybe the `CharacterBody3D` of `Cart`, on which it hangs, moves it";
    assert_eq!(of("CharacterBody3D body {}", ""), maybe);
    let walks = of("CharacterBody3D body {}, Play play {}", "behaviour Play { on fixed_tick(dt) { me.body.velocity = vec3(1, 0, 0); } }");
    assert_eq!(walks, "Cart/Lamp all.hor:1 a script sets the `velocity` of `Cart`, on which it hangs");
    let goes = of("NavMeshAgent3D agent {}, Play play {}", "behaviour Play { on ready { await me.agent.move_to(vec3(1, 0, 0)); } }");
    assert_eq!(goes, "Cart/Lamp all.hor:1 a script moves `Cart`, on which it hangs, with `move_to`");
    let hat = "entity Hero { Mesh3D look {}, Animator3D moves {}, entity Hat { BoneAttachment3D at { bone: \"Head\" }, OmniLight3D lamp {} } }";
    assert_eq!(told(hat, "", &[]), "Hero/Hat Yard.scene.hor:2 its `BoneAttachment3D` moves it");
    assert_eq!(told(&hat.replace("Animator3D moves {}, ", ""), "", &[]), "Hero/Hat still");
}

#[test]
fn prefabs_bring_their_lights_and_their_scripts() {
    let post = "prefab 3d\nentity Post {\n    Mesh3D look {},\n    entity Head { position: (0, 3, 0), OmniLight3D lamp {} },\n}";
    let ghost = "prefab 3d\nentity Ghost { Haunt haunt {} }";
    let files = [("prefabs/post.prefab.hor", post), ("prefabs/ghost.prefab.hor", ghost)];
    let scene = "entity One: prefabs.post { position: (4, 0, 0) }\nentity Two: prefabs.post { Turn turn {} }\nentity Game { Play play {} }";
    let script = "behaviour Turn { on fixed_tick(dt) { me.rotation.y += dt; } }\nbehaviour Play { }\nbehaviour Haunt { on ready { scene.One.Head.position.y = 1; } }";
    let two = "Two/Head all.hor:1 a script sets the `rotation` of `Two`, on which it hangs";
    assert_eq!(told(scene, script, &files), format!("One/Head still\n{two}"));
    // The ghost is there only if a script makes one.
    let script = script.replace("Play { }", "Play { on ready { spawn(prefabs.ghost, at: me.position); } }");
    assert_eq!(told(scene, &script, &files), format!("One/Head all.hor:3 a script sets its `position`\n{two}"));
    // An entity is taken away, and another gets what was in the center before away from it.
    let scene = "entity One: prefabs.post { remove Head }\nentity Two: prefabs.post { Turn turn {}, Head.position: (0, 0, 0) }";
    assert_eq!(told(scene, &script, &files), "Two/Head still");
    let scene = "entity One: prefabs.of_the_engine { entity Lamp { OmniLight3D lamp {} } }";
    assert_eq!(told(scene, "", &[]), "One/Lamp Yard.scene.hor:2 the prefab of `One` can't be read here");
}

#[test]
fn a_function_that_calls_itself_and_a_scene_with_much_in_it_come_to_an_end() {
    let script = "behaviour Play {\n    func down(what: Entity, left: int) { if left > 0 { this.down(what, left - 1); } what.position.y -= 1; }\n    on ready { this.down(me, 9); }\n}";
    assert_eq!(told(LAMP, script, &[]), "Lamp all.hor:2 a script sets its `position`");
    let many: String = (0..600).map(|n| format!("entity L{n} {{ tags: [lit], OmniLight3D lamp {{}}, Play play {{}} }}\n")).collect();
    let script = "behaviour Play { on tick(dt) { for one in world.query(lit) { for other in world.query(lit) { one.lamp.energy = other.position.x; } } } }";
    let start = std::time::Instant::now();
    let found = told(&many, script, &[]);
    assert_eq!(found.lines().count(), 600);
    assert!(found.lines().all(|line| line.ends_with(" still")), "{}", &found[..200]);
    // The same script on all of them is gone through once, and one that asks where it is itself comes to an end too.
    let script = "behaviour Play { on tick(dt) { for one in world.query(lit) { if distance(one.position, me.position) < 2 { one.lamp.energy = 0; one.position.y += dt; } } } }";
    let found = told(&many, script, &[]);
    assert!(found.lines().all(|line| line.ends_with(" maybe a script sets its `position`")), "{}", &found[..200]);
    // Without optimization, and a script runs through all of them for each of them.
    assert!(start.elapsed().as_secs() < 10, "it took {:?}", start.elapsed());
}

/// A function that asks nothing of the entity it runs on is gone through once for all of them, and one that does, or calls
/// one that does, for each.
#[test]
fn scripts_that_are_on_several_entities_are_told_apart_where_they_ask() {
    let scene = "entity A { OmniLight3D lamp {}, Play play {} }\nentity B { OmniLight3D lamp {}, Play play {} }\nentity C { OmniLight3D lamp {} }";
    let of = |script: &str| told(scene, script, &[]);
    let moved = |all: &str, line: usize| {
        let says = |name: &str| if all.contains(name) { format!("{name} all.hor:{line} a script sets its `position`") } else { format!("{name} still") };
        ["A", "B", "C"].map(says).join("\n")
    };
    assert_eq!(of("behaviour Play { on ready { scene.C.position.y = 1; } }"), moved("C", 1));
    assert_eq!(of("behaviour Play { on ready { me.position.y = 1; } }"), moved("AB", 1));
    assert_eq!(of("behaviour Play { on ready { this.up(); }\nfunc up() { up_all(); lift(me); } }\nfunc up_all() { scene.C.position.y = 1; }\nfunc lift(what: Entity) { print(what); }"), moved("C", 3));
    assert_eq!(of("behaviour Play { on ready { up(); up(); }\nfunc up() { me.position.y = 1; } }"), moved("AB", 2));
    assert_eq!(of("behaviour Play { var own = me; on ready { own.position.y = 1; } }"), moved("AB", 1));
    assert_eq!(of("behaviour Play { let mine = nodes.Lamp;\non ready { if mine != null { print(1); } scene.C.position.y = 1; } }"), moved("C", 2));
}

/// A storm has the sun of the scene, unless it brings an hour of its own or builds on a preset that does.
#[test]
fn a_preset_moves_the_sun_only_with_an_hour() {
    let scene = "entity Sky { Environment3D environment { time_of_day: 12 } }\nentity Sun { DirectionalLight3D sun {} }\nentity Game { Play play {} }";
    let rain = ("environments/rain.environment.hor", "environment Rain { fog: { density: 0.1 } }");
    let night = ("environments/night.environment.hor", "environment Night: environments.rain { time_of_day: 23 }");
    let storm = ("environments/storm.environment.hor", "environment Storm: environments.night { fog: { density: 0.3 } }");
    let of = |body: &str, files: &[(&str, &str)]| told(scene, &format!("behaviour Play {{ on ready {{ {body} }} }}"), files);
    let moves = "Sun all.hor:1 the `time_of_day` of the environment moves the sun";
    assert_eq!(of("environment.blend_to(environments.rain, time: 9s);", &[rain, night, storm]), "Sun still");
    assert_eq!(of("environment.blend_to(environments.night, time: 9s);", &[rain, night, storm]), moves);
    assert_eq!(of("environment.blend_to(environments.storm, time: 9s);", &[rain, night, storm]), moves);
    // Who can't be found, or is one of several, may bring one.
    let maybe = "Sun all.hor:1 maybe the `time_of_day` of the environment moves the sun";
    assert_eq!(of("environment.blend_to(environments.storm, time: 9s);", &[storm]), maybe);
    assert_eq!(of("let next = environments.rain; environment.blend_to(next, time: 9s);", &[rain]), maybe);
}
