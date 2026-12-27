//! Ranges of the components and behaviours in scenes and prefabs, also together with what isn't written there.
use hidl_services::Analysis;

const SCENE: &str = "scenes/Main.scene.hor";
const PREFAB: &str = "prefabs/hero.prefab.hor";
const HEALTH: &str = "const HIGHEST = 30;
component Health { max: int in 1 to HIGHEST = 6, current: int in 0 to max = max, armor: int? in 0 to 3 = null }
behaviour Door(speed: f32 in 0.5 to 20 = 3) { }
";

fn game(declared: &str, scene: &str) -> Analysis {
    let mut app = Analysis::new();
    app.set_file("scripts/Health.hor", declared.to_owned()).unwrap();
    app.set_file(PREFAB, "prefab 3d\nentity Hero { Health health { max: 9 } }\n").unwrap();
    app.set_file(SCENE, format!("scene 3d\n{scene}\n")).unwrap();
    app
}

/// What is wrong in the scene, each with the text it is at.
fn told(app: &Analysis) -> Vec<(String, String)> {
    let text = app.text(SCENE).unwrap();
    let found = app.diagnostics(SCENE).unwrap().iter().filter(|one| one.severity.is_error());
    let at = |one: &hidl_services::analysis::Diagnostic| {
        let range = &one.location.range;
        let line = text.lines().nth(range.start.line).unwrap();
        line[range.start.character..range.end.character].to_owned()
    };
    found.map(|one| (at(one), one.message.clone())).collect()
}

#[test]
fn a_value_in_a_scene_lies_in_its_range() {
    for fine in [
        "entity A { Health health {} }",
        "entity A { Health health { max: 30 } }",
        "entity A { Health health { max: 3, current: 0, armor: 2 } }",
        "entity A { Door door { speed: 0.5 } }",
        "entity Hero: prefabs.hero { health.current: 9 }",
    ] {
        assert_eq!(told(&game(HEALTH, fine)), [], "{fine}");
    }
    for (scene, at, says) in [
        ("entity A { Health health { max: 31 } }", "max", "'max' goes from 1 to HIGHEST, which is 30, and 31 is outside of that."),
        ("entity A { Health health { current: 7 } }", "current", "'current' goes from 0 to max, which is 6, and 7 is outside of that."),
        ("entity A { Health health { max: 3, current: 4 } }", "current", "'current' goes from 0 to max, which is 3, and 4 is outside of that."),
        ("entity A { Health health { armor: 4 } }", "armor", "'armor' goes from 0 to 3, and 4 is outside of that."),
        ("entity A { Door door { speed: 0.2 } }", "speed", "'speed' goes from 0.5 to 20, and 0.2 is outside of that."),
        ("entity Hero: prefabs.hero { health.current: 10 }", "current", "'current' goes from 0 to max, which is 9, and 10 is outside of that."),
    ] {
        assert_eq!(told(&game(HEALTH, scene)), [(at.to_owned(), says.to_owned())], "{scene}");
    }
}

/// Where the end is another field that nobody wrote, what is written is what doesn't fit.
#[test]
fn a_value_that_makes_another_one_wrong_is_told() {
    let declared = "component Health { max: int in 1 to 30 = 6, current: int in 0 to max = 6 }\nbehaviour Door(speed: f32 in 0.5 to 20 = 3) { }\n";
    let says = "'current' goes from 0 to max, which is 3, and 6 is outside of that.";
    let app = game(declared, "entity A { Health health { max: 3 } }");
    assert_eq!(told(&app), [("max".to_owned(), says.to_owned())]);
}
