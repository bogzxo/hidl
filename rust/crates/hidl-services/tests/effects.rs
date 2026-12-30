//! W020 for what has no effect where it stands. Each fault is beside something that is close to it but right, since a
//! warning that is wrong makes people stop reading the others.
use hidl_services::Analysis;

const SCENE: &str = "scenes/Main.scene.hor";
const SCRIPT: &str = "scripts/Probe.hor";

/// What W020 says of a file.
fn told(app: &Analysis, path: &str) -> Vec<String> {
    let found = app.diagnostics(path).unwrap().iter();
    assert!(found.clone().all(|one| one.code != "P001"), "{:?}", app.diagnostics(path).unwrap());
    found.filter(|one| one.code == "W020").map(|one| one.message.clone()).collect()
}

fn scene(app: &mut Analysis, inside: &str) {
    app.set_file(SCENE, format!("scene 3d\nentity Thing {{\n    position: (0, 0, 0),\n    {inside}\n}}\n")).unwrap();
}

/// Each component of the engine that is nothing alone, and what it needs.
#[test]
fn a_component_that_can_do_nothing_is_told() {
    let mut app = Analysis::new();
    for (wrong, says, right) in [
        ("Animator3D anim {}", "has an `Animator3D` but no `Mesh3D`, so it has nothing to animate.", "Mesh3D mesh { asset: \"a.glb\" }"),
        ("Ragdoll3D limp {}", "has a `Ragdoll3D` but no `Mesh3D`", "Mesh3D mesh { asset: \"a.glb\" }, Animator3D anim {}"),
        ("Ragdoll3D limp {}, Mesh3D mesh { asset: \"a.glb\" }", "but no `Animator3D`, so it never becomes limp.", "Animator3D anim {}"),
        ("Hair3D hair { groom: \"a.groom\" }", "has a `Hair3D` but no `Mesh3D`", "Mesh3D mesh { asset: \"a.glb\" }, Animator3D anim {}"),
        ("Garment3D coat { garment: \"a.garment.hor\" }", "has a `Garment3D` but no `Mesh3D`", "Mesh3D mesh { asset: \"a.glb\" }, Animator3D anim {}"),
        ("Outfit3D outfit {}, Mesh3D mesh { asset: \"a.glb\" }", "but no `Animator3D`, so it has no effect.", "Animator3D anim {}"),
        ("FootPlacement3D feet {}", "has a `FootPlacement3D` but no `Mesh3D`", "Mesh3D mesh { asset: \"a.glb\" }, Animator3D anim {}"),
        ("Material3D paint {}", "has a `Material3D` but no `Mesh3D` or `PrototypeBlock3D`", "PrototypeBlock3D block {}"),
        ("Terrain3D ground {}", "but no `Mesh3D` or `PrototypeBlock3D`, so it has no ground", "Mesh3D mesh { asset: \"a.glb\" }"),
        ("TerrainLayer3D sand {}", "but no `Terrain3D`, so it has no surface to lie on.", "Terrain3D ground {}, PrototypeBlock3D block {}"),
        ("PlantKind3D fern { asset: \"a.glb\" }", "but no `PlantField3D`, so it grows nowhere.", "PlantField3D field {}"),
        ("PlantField3D field { blades: 0 }", "but no `PlantKind3D`, so nothing grows in it.", "PlantKind3D fern { asset: \"a.glb\" }"),
        ("GroundCover3D daisy { kind: flower }", "but no `Mesh3D`, so it has no model.", "Mesh3D mesh { asset: \"a.glb\" }"),
        ("River3D brook {}", "but no `Path3D`, so it can't flow anywhere.", "Path3D path {}"),
        ("Road3D way {}", "but no `Path3D`, so it leads nowhere.", "Path3D path {}"),
        ("PathMesh3D posts { model: \"a.glb\" }", "but no `Path3D`, so it has no line to follow.", "Path3D path {}"),
        ("EnvironmentVolume3D cave { preset: \"cave.environment.hor\" }", "but no `Collider3D`, so it has no area.", "Collider3D room { sensor: true }"),
        ("Breakable3D breaks {}", "so it has nothing to break.", "PrototypeBlock3D block {}"),
        ("Joint3D hinge {}", "but no `RigidBody3D`, so it has no body to hold.", "RigidBody3D body {}"),
        ("RigidBody3D body {}", "but no `Collider3D` or `PrototypeBlock3D`, so it falls through everything.", "Collider3D hull {}"),
        ("Collider3D hull { shape: mesh }", "but no `Mesh3D`, so it has no shape", "Mesh3D mesh { asset: \"a.glb\" }"),
        ("FootstepSound3D wood { audio: \"a.ogg\" }", "but no `Footsteps3D`, so it is never heard.", "Footsteps3D steps {}"),
    ] {
        scene(&mut app, &format!("{wrong},"));
        let found = told(&app, SCENE);
        assert!(found.len() == 1 && found[0].starts_with("'Thing' has") && found[0].contains(says), "{wrong}: {found:?}");
        scene(&mut app, &format!("{wrong}, {right},"));
        assert_eq!(told(&app, SCENE), [""; 0], "{wrong}, {right}");
    }
    for fine in [
        "RigidBody3D body { kind: kinematic },",
        "RigidBody3D body { gravity_scale: 0 },",
        "PlantField3D field {},",
        "Material3D look { surface: metal }, Collider3D hull {},",
        "Collider3D hull { shape: sphere },",
        // It is ground of its own, sculpted in Hex.
        "Terrain3D ground { heights: \"terrain/Island\" },",
        // Whoever switches it off knows that it does nothing.
        "Animator3D anim { enabled: false },",
    ] {
        scene(&mut app, fine);
        assert_eq!(told(&app, SCENE), [""; 0], "{fine}");
    }
}

/// A number that counts only with another one.
#[test]
fn a_value_that_counts_for_nothing_is_told() {
    let mut app = Analysis::new();
    let dust = "ParticleEmitter3D dust";
    for (inside, says) in [
        (format!("{dust} {{ wind: 1 }},"), "`wind` has no effect on these particles because `drag` is 0."),
        (format!("{dust} {{ turbulence: 0.5, drag: 0 }},"), "`turbulence` has no effect on these particles because `drag` is"),
        ("RigidBody3D body { hollow: 0.5, mass: 3 }, Collider3D hull {},".into(), "`hollow` has no effect because `mass` is set. Remove one of"),
        ("AudioSource3D horn {},".into(), "This `AudioSource3D` has no sound"),
        ("Mesh3D mesh {},".into(), "This `Mesh3D` has no model"),
        ("Sprite2D look {},".into(), "This `Sprite2D` has no image"),
        ("EnvironmentVolume3D cave {}, Collider3D room { sensor: true },".into(), "This `EnvironmentVolume3D` has no preset"),
        ("Scatter3D rocks { shape: along },".into(), "This `Scatter3D` has no path to follow"),
    ] {
        scene(&mut app, &inside);
        let found = told(&app, SCENE);
        assert!(found.len() == 1 && found[0].starts_with(says), "{inside}: {found:?}");
    }
    for fine in [
        format!("{dust} {{ wind: 1, drag: 0.5 }},"),
        format!("{dust} {{ wind: 0 }},"),
        format!("{dust} {{}},"),
        "RigidBody3D body { hollow: 0.5 }, Collider3D hull {},".into(),
        "RigidBody3D body { hollow: 0.5, mass: null }, Collider3D hull {},".into(),
        "AudioSource3D horn { audio: \"a.ogg\" },".into(),
        "Sprite2D look { asset: \"a.png\" },".into(),
    ] {
        scene(&mut app, &fine);
        assert_eq!(told(&app, SCENE), [""; 0], "{fine}");
    }
    // It is told where the value stands, and a comment beside it says that it is meant.
    scene(&mut app, &format!("{dust} {{ wind: 1 }},"));
    let found = app.diagnostics(SCENE).unwrap().iter().find(|one| one.code == "W020").unwrap();
    assert_eq!((found.location.range.start.line, found.location.range.start.character), (3, 29), "{found:?}");
    scene(&mut app, &format!("{dust} {{ wind: 1 }}, // hidl: allow(W020)"));
    assert_eq!(told(&app, SCENE), [""; 0]);
    // A script may give it some later.
    scene(&mut app, &format!("{dust} {{ wind: 1 }}, Probe probe {{}},"));
    for line in ["me.dust.drag = 1;", "tween(me.dust.drag, to: 1, time: 2s);", "let dust = me.dust; dust.drag += 1;"] {
        app.set_file(SCRIPT, format!("/// P.\nbehaviour Probe() {{\n    on ready {{ {line} }}\n}}\n")).unwrap();
        assert_eq!(told(&app, SCENE), [""; 0], "{line}");
    }
    app.set_file(SCRIPT, "/// P.\nbehaviour Probe() {\n    on ready { me.dust.wind = 1; }\n}\n").unwrap();
    assert_eq!(told(&app, SCENE), [""; 0], "it says `wind` itself, and nobody knows what");
}

/// The time of the day has a sun of its own.
#[test]
fn a_sun_beside_the_time_of_the_day_is_told() {
    let mut app = Analysis::new();
    let mut of = |sky: &str, sun: &str| {
        let sky = format!("entity Sky {{ Environment3D environment {{ {sky} }} }}");
        app.set_file(SCENE, format!("scene 3d\n{sky}\nentity Sun {{ DirectionalLight3D light {{ {sun} }} }}\n")).unwrap();
        told(&app, SCENE)
    };
    let found = of("time_of_day: 9.5", "");
    assert!(found.len() == 1 && found[0].starts_with("'Sun' has a `DirectionalLight3D` that has no effect"), "{found:?}");
    assert_eq!(of("", ""), [""; 0]);
    assert_eq!(of("time_of_day: null", ""), [""; 0]);
    assert_eq!(of("time_of_day: 9.5", "enabled: false"), [""; 0]);
    // A script can take the time away again.
    app.set_file(SCRIPT, "/// P.\nbehaviour Probe() {\n    on ready { environment.time_of_day = null; }\n}\n").unwrap();
    assert_eq!(told(&app, SCENE), [""; 0]);
}

/// A model below the entity is another entity, which is how it goes wrong most often.
#[test]
fn a_part_below_does_not_count() {
    let mut app = Analysis::new();
    scene(&mut app, "Animator3D anim {},\n    entity Body { Mesh3D mesh { asset: \"a.glb\" } },");
    assert_eq!(
        told(&app, SCENE),
        ["'Thing' has an `Animator3D` but no `Mesh3D`, so it has nothing to animate. The `Mesh3D` of 'Body' below it isn't used. Put both on the same entity."]
    );
}

/// A prefab may be there to be completed, and then only the place that doesn't is told.
#[test]
fn a_prefab_that_others_complete_is_right() {
    const PREFAB: &str = "prefabs/figure.prefab.hor";
    let mut app = Analysis::new();
    app.set_file(PREFAB, "prefab 3d\nentity Figure {\n    Animator3D anim {},\n}\n").unwrap();
    let mut places = |inside: &str| {
        app.set_file(SCENE, format!("scene 3d\n{inside}\n")).unwrap();
        (told(&app, PREFAB).len(), told(&app, SCENE))
    };
    // Nobody completes it, and it is told once however many there are.
    let (prefab, scene) = places("entity A: prefabs.figure { }\nentity B: prefabs.figure { }");
    assert_eq!((prefab, scene.len()), (1, 0));
    let mesh = "Mesh3D mesh { asset: \"a.glb\" }";
    let (prefab, scene) = places(&format!("entity A: prefabs.figure {{ {mesh} }}"));
    assert_eq!((prefab, scene.len()), (0, 0));
    let (prefab, scene) = places(&format!("entity A: prefabs.figure {{ {mesh} }}\nentity B: prefabs.figure {{ }}"));
    assert_eq!(prefab, 0);
    assert!(scene.len() == 1 && scene[0].starts_with("'B' has an `Animator3D` but no `Mesh3D`"), "{scene:?}");

    // Whoever takes away what it needs is told there.
    app.set_file(PREFAB, format!("prefab 3d\nentity Figure {{\n    {mesh},\n    Animator3D anim {{}},\n}}\n")).unwrap();
    app.set_file(SCENE, "scene 3d\nentity A: prefabs.figure { }\nentity B: prefabs.figure { remove mesh }\n").unwrap();
    assert_eq!(told(&app, PREFAB), [""; 0]);
    let scene = told(&app, SCENE);
    assert!(scene.len() == 1 && scene[0].starts_with("'B' has"), "{scene:?}");
}

/// A value that the inspector of Hex hides, because a component of the game says so with `@when`.
#[test]
fn a_value_that_its_condition_hides_is_told() {
    let mut app = Analysis::new();
    let gun = "/// A gun.\nenum Kind { near, far }\n\n/// Shoots.\nbehaviour Gun(kind: Kind = near, @when(kind == far) reach: f32 = 2) {\n    on ready { print(reach); }\n}\n";
    app.set_file(SCRIPT, gun).unwrap();
    scene(&mut app, "Gun gun { reach: 5 },");
    assert_eq!(told(&app, SCENE), ["`reach` has no effect here because it requires `kind == far`. Remove it or change `kind`."]);
    for fine in ["Gun gun { kind: far, reach: 5 },", "Gun gun { reach: 5, kind: far },", "Gun gun {},", "Gun gun { kind: near },"] {
        scene(&mut app, fine);
        assert_eq!(told(&app, SCENE), [""; 0], "{fine}");
    }
    // A script that changes the kind makes it count later.
    app.set_file("scripts/Other.hor", "/// O.\nbehaviour Other() {\n    on ready { me.gun.kind = Kind.far; }\n}\n").unwrap();
    scene(&mut app, "Gun gun { reach: 5 }, Other other {},");
    assert_eq!(told(&app, SCENE), [""; 0]);
}

/// What a script does that has no effect on any entity it is on.
#[test]
fn a_script_that_does_nothing_there_is_told() {
    let mut app = Analysis::new();
    let probe = |body: &str| format!("/// P.\nbehaviour Probe() {{\n    {body}\n}}\n");
    let contact = probe("func on_contact(contact) { destroy(me); }");
    let impulse = probe("on ready { me.body.apply_impulse(vec3(0, 1, 0)); }");
    let motion = probe("on fixed_tick(dt) { me.position += me.anim.root_motion_delta; }");
    let model = "Mesh3D mesh { asset: \"a.glb\" }, Animator3D anim";
    for (script, wrong, says, right) in [
        (&contact, "Mesh3D mesh { asset: \"a.glb\" },".to_owned(), "'Thing' uses `on_contact` in its script but no `Collider3D` or", "Collider3D hull {},".to_owned()),
        (&impulse, "RigidBody3D body { kind: kinematic },".into(), "Forces have no effect on a `kinematic` body. Set its", "RigidBody3D body {}, Collider3D hull {},".into()),
        (&motion, format!("{model} {{}},"), "Always 0 because `root_motion` of the `Animator3D` is off. Add", format!("{model} {{ root_motion: true }},")),
    ] {
        app.set_file(SCRIPT, script.clone()).unwrap();
        scene(&mut app, &format!("{wrong} Probe probe {{}},"));
        let found = told(&app, SCRIPT);
        assert!(found.len() == 1 && found[0].starts_with(says), "{wrong}: {found:?}");
        scene(&mut app, &format!("{right} Probe probe {{}},"));
        assert_eq!(told(&app, SCRIPT), [""; 0], "{right}");
        // On one entity it does something, so it isn't in vain.
        let both = format!("scene 3d\nentity A {{ {wrong} Probe probe {{}} }}\nentity B {{ {right} Probe probe {{}} }}\n");
        app.set_file(SCENE, both).unwrap();
        assert_eq!(told(&app, SCRIPT), [""; 0], "{right} on one of them");
        // On none nobody knows.
        app.set_file(SCENE, "scene 3d\nentity A { }\n").unwrap();
        assert_eq!(told(&app, SCRIPT), [""; 0]);
    }
}

/// `destroy(me)` lets the tick go on to its end, and nothing after that.
#[test]
fn a_line_that_the_behaviour_does_not_live_to_see_is_told() {
    let mut app = Analysis::new();
    scene(&mut app, "Probe probe {},");
    let mut told = |body: &str| {
        app.set_file(SCRIPT, format!("/// P.\nbehaviour Probe() {{\n    on ready {{\n        {body}\n    }}\n}}\n")).unwrap();
        let found = app.diagnostics(SCRIPT).unwrap().iter().filter(|one| one.code == "W009");
        found.map(|one| (one.location.range.start.line, one.message.contains("`destroy(me)` ends the behaviour"))).collect::<Vec<_>>()
    };
    assert_eq!(told("destroy(me);\n        await 1s;\n        print(1);\n        print(2);"), [(5, true)]);
    assert_eq!(told("destroy(me);\n        print(0);\n        await 3fr;\n        print(1);"), [(6, true)]);
    for fine in [
        "destroy(me); print(1);",
        "await 1s; destroy(me);",
        "destroy(me); await 1s;",
        "if me.position.x > 1 { destroy(me); } await 1s; print(1);",
        "destroy(scene.Thing); await 1s; print(1);",
        "destroy(me); let _later = async () => { await 1s; print(1); }; print(2);",
    ] {
        assert_eq!(told(fine), [], "{fine}");
    }
}
