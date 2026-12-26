//! T024 for a component with `@fixed` whose entity something moves all the same. Beside each fault stands what is close to
//! it but right.
use hidl_services::Analysis;

const SCENE: &str = "scenes/Main.scene.hor";
const SCRIPT: &str = "scripts/Swing.hor";
const LAMP: &str = "enum Kind { post, chain }\n\n@fixed(is_wired && kind == post)\ncomponent PostLamp { is_wired: bool = true, kind: Kind = post }\n";

fn game(lamp: &str, scene: &str, body: &str) -> Analysis {
    let mut app = Analysis::new();
    app.set_file("scripts/PostLamp.hor", lamp.to_owned()).unwrap();
    app.set_file(SCENE, format!("scene 3d\n{scene}\n")).unwrap();
    app.set_file(SCRIPT, format!("/// S.\nbehaviour Swing() {{\n    on tick(dt) {{\n        {body}\n    }}\n}}\n")).unwrap();
    for path in ["scripts/PostLamp.hor", SCENE, SCRIPT] {
        let found = app.diagnostics(path).unwrap();
        assert!(found.iter().all(|one| !one.severity.is_error() || one.code == "T024"), "{path}: {found:?}");
    }
    app
}

/// Each T024 with the line it is on, counted from 0.
fn told(app: &Analysis, path: &str) -> Vec<(usize, String)> {
    let found = app.diagnostics(path).unwrap().iter().filter(|one| one.code == "T024");
    found.map(|one| (one.location.range.start.line, one.message.clone())).collect()
}

const YARD: &str = "entity Yard {\n    entity Lamp { PostLamp lamp {}, Swing swing {} }\n}";

#[test]
fn a_script_that_moves_something_fixed_is_told() {
    let app = game(LAMP, YARD, "me.position.x += dt;");
    let says = "`PostLamp` keeps 'Yard/Lamp' where it is while `is_wired && kind == post`, but a script sets its `position`.";
    assert_eq!(told(&app, SCRIPT), [(3, says.to_owned())]);
    let one = app.diagnostics(SCRIPT).unwrap().iter().find(|one| one.code == "T024").unwrap();
    assert_eq!(one.related.iter().map(|place| place.path.as_str()).collect::<Vec<_>>(), [SCENE]);

    let always = game("@fixed\ncomponent PostLamp { wires: int = 2 }\n", YARD, "me.position.x += dt;");
    assert_eq!(told(&always, SCRIPT), [(3, "`PostLamp` keeps 'Yard/Lamp' where it is, but a script sets its `position`.".to_owned())]);
}

#[test]
fn what_moves_an_entity_above_it_or_is_beside_it_is_told() {
    let above = "entity Yard {\n    Swing swing {},\n    entity Lamp { position: (1, 0, 0), PostLamp lamp {} }\n}";
    let app = game(LAMP, above, "me.position.x += dt;");
    let found = told(&app, SCRIPT);
    assert!(found.len() == 1 && found[0].1.ends_with("but a script sets the `position` of `Yard`, on which it hangs."), "{found:?}");

    let body = "entity Lamp { PostLamp lamp {}, RigidBody3D body {}, Collider3D hull {} }";
    let app = game(LAMP, body, "print(dt);");
    let found = told(&app, SCENE);
    assert!(found.len() == 1 && found[0].1.ends_with("but its `RigidBody3D` moves it."), "{found:?}");
}

#[test]
fn nothing_is_told_where_it_is_right_or_not_sure() {
    for (scene, body) in [
        ("entity Lamp { PostLamp lamp { is_wired: false }, Swing swing {} }", "me.position.x += dt;"),
        ("entity Lamp { PostLamp lamp { kind: chain }, Swing swing {} }", "me.position.x += dt;"),
        // A script sets what the condition asks for, so nobody knows when it is so.
        ("entity Lamp { PostLamp lamp {}, Swing swing {} }", "me.lamp.is_wired = false; me.position.x += dt;"),
        ("entity Lamp { PostLamp lamp {}, Swing swing {} }", "if me.position.x > dt { print(1); }"),
        ("entity Lamp { PostLamp lamp {} }\nentity Other { Swing swing {} }", "me.position.x += dt;"),
        ("entity Lamp { PostLamp lamp {}, RigidBody3D body { kind: kinematic }, Collider3D hull {} }", "print(dt);"),
    ] {
        let app = game(LAMP, scene, body);
        assert_eq!([told(&app, SCRIPT), told(&app, SCENE)], [vec![], vec![]], "{scene} {body}");
    }
}

#[test]
fn a_condition_that_asks_for_nothing_it_has_is_told() {
    for (note, says) in [
        ("@fixed(is_wierd)", "There is no value 'is_wierd' here."),
        ("@fixed(wires)", "Compare it, as in `@fixed(wires == …)`."),
        ("@fixed(wires + 1 == 2)", "`@fixed` stands alone, or asks for the values of the component"),
        ("@fixed(wires == 2, wires == 3)", "`@fixed` stands alone, or asks for the values of the component"),
    ] {
        let mut app = Analysis::new();
        app.set_file("scripts/PostLamp.hor", format!("{note}\ncomponent PostLamp {{ is_wired: bool = true, wires: int = 2 }}\n")).unwrap();
        let found = app.diagnostics("scripts/PostLamp.hor").unwrap();
        assert!(found.len() == 1 && found[0].code == "T010" && found[0].message.contains(says), "{note}: {found:?}");
    }
    let mut app = Analysis::new();
    app.set_file(SCRIPT, "/// S.\n@fixed\nbehaviour Swing() {\n}\n".to_owned()).unwrap();
    let found = app.diagnostics(SCRIPT).unwrap();
    assert!(found.iter().any(|one| one.code == "P004" && one.message == "`@fixed` stands in front of a component, and does nothing here."), "{found:?}");
}
