//! Garments: what is wrong in a file, and where scripts and scenes find them.
use hidl_services::Analysis;

const FILE: &str = "clothes/jacket.garment.hor";
const JACKET: &str = "let garment = {
    slot: \"outer\",
    model: \"clothes/jacket.glb\",
    fabric: \"materials/leather.material.hor\",
    covers: [\"torso\", \"arms\"],
    support: { chest: 0.15 },
};
";

fn with(jacket: &str) -> Analysis {
    let mut app = Analysis::new();
    app.set_file("project.hor", "project { name: \"game\", namespace: Game, version: 1.0.0 }").unwrap();
    app.set_asset_file("clothes/jacket.glb", true).unwrap();
    app.set_asset_file("models/figure.glb", true).unwrap();
    app.set_file("materials/leather.material.hor", "material Leather { roughness: 0.6 }\n").unwrap();
    app.set_file(FILE, jacket).unwrap();
    app.set_package_roots(&[""]).unwrap();
    app
}

fn wrong(app: &Analysis, path: &str) -> Vec<(String, String)> {
    app.diagnostics(path).unwrap().iter().map(|one| (one.code.to_string(), one.message.clone())).collect()
}

#[test]
fn what_is_wrong_in_a_garment_is_told() {
    assert_eq!(wrong(&with(JACKET), FILE), []);
    for (old, new, code, says) in [
        ("\"outer\"", "\"outside\"", "T010", "Unknown slot. Available: `\"hat\"`"),
        ("    slot: \"outer\",\n", "", "T003", "requires `slot`"),
        ("clothes/jacket.glb", "clothes/jaket.glb", "T019", "clothes/jaket.glb"),
        ("leather.material.hor", "leather.png", "T010", "'fabric' must be a material file"),
        ("covers", "cover", "T003", "has no field 'cover'"),
        ("\"arms\"", "\"wings\"", "T010", "Unknown part of the body"),
        ("0.15", "15", "T010", "'chest' must be a number from 0 to 1."),
        ("chest", "breast", "T003", "'support' has no field 'breast'"),
    ] {
        assert!(JACKET.contains(old), "{old}");
        let found = wrong(&with(&JACKET.replacen(old, new, 1)), FILE);
        assert!(found.len() == 1 && found[0].0 == code && found[0].1.contains(says), "{new}: {found:?}");
    }
}

#[test]
fn scripts_change_what_a_figure_wears() {
    let mut app = with(JACKET);
    let scene = "scene 3d\nentity Ada {\n    position: (0, 0, 0),\n    Mesh3D mesh { asset: \"models/figure.glb\" },\n    Animator3D animator {},\n    \
                 Garment3D jacket { garment: \"clothes/jacket.garment.hor\", tint: 0x885522 },\n    Outfit3D outfit {},\n    Dresser dresser {},\n}\n";
    app.set_file("scenes/Main.scene.hor", scene).unwrap();
    let script = |line: &str| format!("/// D.\nbehaviour Dresser() {{\n    on ready {{ {line} }}\n}}\n");
    for (line, code) in [
        ("me.outfit.wear(garments.jacket);", None),
        ("me.outfit.wear(garments.jacket, tint: 0x202020, denier: 20);", None),
        ("me.outfit.take_off(outer);", None),
        ("me.jacket.tint = 0x202020;", None),
        ("me.jacket.wear = 0.25;", None),
        ("me.outfit.wear(garments.coat);", Some("T019")),
        ("me.outfit.take_off(outside);", Some("T010")),
    ] {
        app.set_file("scripts/Dresser.hor", script(line)).unwrap();
        assert_eq!(wrong(&app, "scenes/Main.scene.hor"), [], "{line}");
        let found = wrong(&app, "scripts/Dresser.hor");
        assert_eq!(found.is_empty(), code.is_none(), "{line}: {found:?}");
        assert!(code.is_none_or(|code| found.iter().all(|one| one.0 == code)), "{line}: {found:?}");
    }
}
