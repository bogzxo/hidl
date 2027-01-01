//! Presets for the environment, `environments/storm.environment.hor`: what is told in one, and what can be written.
use hidl_services::Analysis;
use hidl_services::analysis::{Position, Range};

const STORM: &str = "environments/storm.environment.hor";

fn project() -> Analysis {
    let mut app = Analysis::new();
    app.set_file("scenes/Main.scene.hor", "scene 3d\nentity Sky { Environment3D environment {}, }\n").unwrap();
    app.set_file("environments/rain.environment.hor", "environment Rain { weather: { rain: 0.4 } }\n").unwrap();
    // As soon as one file of this kind is known, one that is missing is told.
    app.set_asset_file("grades/cold.cube", true).unwrap();
    app
}

fn told(app: &mut Analysis, text: &str) -> Vec<String> {
    app.set_file(STORM, text.to_owned()).unwrap();
    let found = app.diagnostics(STORM).unwrap().iter();
    found.map(|one| format!("{}:{} {} {}", one.location.range.start.line + 1, one.location.range.start.character + 1, one.code, one.message)).collect()
}

#[test]
fn a_preset_is_checked_like_the_environment_of_a_scene() {
    let mut app = project();
    for fine in [
        "environment Storm: environments.rain {\n    fog: { density: 0.05 },\n    time_of_day: 18.5,\n}\n",
        "// Dark.\nenvironment Storm {\n    sky: { mode: color, color: 0x203040 },\n    grading: { tonemap: agx },\n}\n",
        "environment Storm { }\n",
    ] {
        assert_eq!(told(&mut app, fine), [""; 0], "{fine}");
    }
    for (wrong, says) in [
        ("environment Storm {\n    fog: { densty: 1 },\n}", "2:12 T003 "),
        ("environment Storm {\n    fog: 0.4,\n}", "2:10 T010 'fog' is a group of fields"),
        ("environment Storm {\n    lod_error: 2,\n}", "2:5 T003 'lod_error' isn't allowed in a preset."),
        ("environment Storm {\n    fog: { density: 1 }\n    time_of_day: 7,\n}", "2:24 P002 "),
        ("environment Storm: environments.rian { }", "1:33 T019 Unknown preset 'rian'."),
        ("environment Storm: rain { }", "1:20 P004 Expected the base preset after `:`"),
        ("environment Storm {\n    grading: { lut: \"warm.cube\" },\n}", "2:21 T019 "),
        ("fog: { density: 1 }", "1:1 "),
    ] {
        let found = told(&mut app, wrong);
        assert!(found.len() == 1 && found[0].starts_with(says), "{wrong}: {found:?}");
    }
}

#[test]
fn presets_that_build_on_each_other_in_a_circle_are_told() {
    let mut app = project();
    let itself = told(&mut app, "environment Storm: environments.storm { }");
    assert_eq!(itself, ["1:33 T023 This preset is based on itself, through `environments.storm`."]);
    app.set_file("environments/rain.environment.hor", "environment Rain: environments.storm { }\n").unwrap();
    let round = told(&mut app, "environment Storm: environments.rain { }");
    assert_eq!(round, ["1:33 T023 This preset is based on itself, through `environments.rain`, which builds on `environments.storm`."]);
    // One that builds on a circle isn't a part of it.
    app.set_file("environments/dusk.environment.hor", "environment Dusk: environments.rain { }\n").unwrap();
    assert!(app.diagnostics("environments/dusk.environment.hor").unwrap().is_empty());
}

/// What is offered at the `|`, with what it puts there.
fn offered(app: &mut Analysis, marked: &str) -> Vec<(String, String)> {
    let at = marked.find('|').unwrap();
    app.set_file(STORM, marked.replacen('|', "", 1)).unwrap();
    let found = app.completions(STORM, app.position(STORM, at).unwrap()).unwrap();
    found.into_iter().map(|one| (one.candidate.label.clone(), one.candidate.insert_text.clone().unwrap_or(one.candidate.label))).collect()
}

fn labels(app: &mut Analysis, marked: &str) -> Vec<String> {
    offered(app, marked).into_iter().map(|(label, _)| label).collect()
}

#[test]
fn what_a_preset_can_have_is_offered() {
    let mut app = project();
    let whole = offered(&mut app, "|");
    assert!(whole.len() == 1 && whole[0].1.starts_with("environment ${1:Storm} {\n    fog: {"), "{whole:?}");
    assert_eq!(offered(&mut app, "environment Storm: | { }"), [("rain".to_owned(), "environments.rain".to_owned())]);
    assert_eq!(labels(&mut app, "environment Storm: environments.r| { }"), ["rain"]);
    let fields = labels(&mut app, "environment Storm: environments.rain {\n    fog: { density: 1 },\n    |\n}");
    let has = |name: &str| fields.iter().any(|field| field == name);
    assert!(has("weather") && has("time_of_day") && !has("fog") && !has("enabled") && !has("lod_error"), "{fields:?}");
    assert_eq!(labels(&mut app, "environment Storm {\n    fog: { density: 1, | },\n}"), ["height", "falloff", "anisotropy", "color", "shafts"]);
    assert_eq!(labels(&mut app, "environment Storm {\n    grading: { tonemap: | },\n}"), ["none", "aces", "agx", "reinhard"]);
}

#[test]
fn a_field_of_a_preset_is_explained_and_its_base_is_found() {
    let mut app = project();
    let text = "environment Storm: environments.rain {\n    fog: { density: 0.4 },\n}\n";
    app.set_file(STORM, text.to_owned()).unwrap();
    let at = |word: &str| app.position(STORM, text.find(word).unwrap() + 1).unwrap();
    let hover = app.hover(STORM, at("density")).unwrap().unwrap();
    assert!(hover.declaration == "density: float" && hover.documentation.unwrap().contains("Density of the constant haze of the scene. 0 is off, 0.02 is light haze, 0.2 hides"), "{:?}", hover.declaration);
    assert!(app.hover(STORM, at("fog")).unwrap().unwrap().documentation.unwrap().contains("Contains: `density`"));
    let base = app.goto(STORM, at("rain")).unwrap().unwrap();
    assert_eq!(base.path, "environments/rain.environment.hor");
}

/// It is written as Hex writes it, and stays so.
#[test]
fn a_preset_is_formatted() {
    let source = "environment Storm:environments.rain{\n  fog:{density:0.4},\ntime_of_day:7 }\n";
    let new = "environment Storm: environments.rain {\n    fog: { density: 0.4 },\n    time_of_day: 7,\n}\n";
    let format = |text: &str| hidl_syntax::format(&hidl_syntax::parse(text, hidl_syntax::ParseOptions { retain_trivia: true }).ast);
    assert_eq!(format(source), new);
    assert_eq!(format(new), new);
}

/// `hidl check` asks for everything in a file at once. A file that nobody can read was fine for it, as no other check reads it.
#[test]
fn a_file_with_data_that_nobody_can_read_is_told_with_the_project() {
    let mut app = project();
    for (path, text) in [
        (STORM, "environment Storm {\n    fog: { density: 1\n}\n"),
        (STORM, "fog: { density: 1 }\n"),
        ("maps/cave.tiles.hor", "tiles {\n    size: 2\n    a: (\n}\n"),
        ("sprites/hero.sheet.hor", "sheet {\n    size: (16, 16\n}\n"),
        ("models/hero.clips.hor", "clips {\n    clips: [{ name: \"walk\", file: \"walk.glb\" }\n}\n"),
        ("models/hero.rig.hor", "rig {\n    bones: [\n}\n"),
    ] {
        app.set_file(path, text).unwrap();
        let found = app.findings_3d_of(&[path]).unwrap().remove(0);
        assert!(found.iter().any(|one| one.code.starts_with('P')), "{text}: {found:?}");
    }
    // Lists of clips from before are read as well, and what one says is none of the names of a script.
    for text in ["clips {\n    clips: [{ name: \"walk\", file: \"walk.glb\", way: \"root\" }],\n}\n", "let clips = { clips: [{ name: \"walk\", file: \"walk.glb\" }] };\n"] {
        app.set_file("models/hero.clips.hor", text).unwrap();
        assert_eq!(app.findings_3d_of(&["models/hero.clips.hor"]).unwrap(), [vec![]], "{text}");
    }
}

/// A material file is told of and helped with in the same way.
#[test]
fn a_material_file_is_checked_and_completed_like_a_preset() {
    const WET: &str = "materials/wet.material.hor";
    let mut app = project();
    app.set_file("materials/brick.material.hor", "material Brick { roughness: 0.9 }\n").unwrap();
    app.set_file("materials/snow.material.hor", "material Snow: materials.brick { layer: { material: \"materials/brick.material.hor\" } }\n").unwrap();
    app.set_asset_file("textures/wet.png", true).unwrap();
    let mut told = |text: &str| {
        app.set_file(WET, text.to_owned()).unwrap();
        app.diagnostics(WET).unwrap().iter().map(|one| format!("{} {}", one.code, one.message)).collect::<Vec<_>>()
    };
    let fine = "material Wet: materials.brick {\n    roughness: 0.2,\n    maps: { base_color: \"textures/wet.png\" },\n    \
                layer: { material: \"materials/brick.material.hor\", from: below },\n}\n";
    assert_eq!(told(fine), [""; 0]);
    for (wrong, says) in [
        ("material Wet: materials.brik { }", "T019 Unknown material 'brik'."),
        ("material Wet: materials.wet { }", "T023 This material is based on itself, through `materials.wet`."),
        ("material Wet { maps: { normal: \"textures/wat.png\" } }", "T019 "),
        ("material Wet { layer: { material: \"materials/snow.material.hor\" } }", "T010 The material 'materials/snow.material.hor' has a layer of its own"),
        ("material Wet { layer: { from: under } }", "T"),
    ] {
        let found = told(wrong);
        assert!(found.len() == 1 && found[0].starts_with(says), "{wrong}: {found:?}");
    }
    let mut offered = |marked: &str| {
        let at = marked.find('|').unwrap();
        app.set_file(WET, marked.replacen('|', "", 1)).unwrap();
        let found = app.completions(WET, app.position(WET, at).unwrap()).unwrap();
        found.into_iter().map(|one| one.candidate.insert_text.unwrap_or(one.candidate.label)).collect::<Vec<_>>()
    };
    assert_eq!(offered("|"), ["material ${1:Wet} {\n    roughness: ${2:0.9},\n    $0\n}"]);
    assert_eq!(offered("material Wet: | { }"), ["materials.brick", "materials.snow"]);
    assert_eq!(offered("material Wet { layer: { from: | } }"), ["above", "below", "edges", "mask"]);
    assert!(offered("material Wet { layer: { material: \"|\" } }").iter().any(|file| file.contains("materials/brick.material.hor")));
    assert!(offered("material Wet { wear: { effects: | } }").iter().any(|text| text.contains("{ effect:")));
    let fields = offered("material Wet { wear: { effects: [{ | }] } }");
    assert!(fields.iter().any(|field| field.starts_with("effect")), "{fields:?}");
    let effects = offered("material Wet { wear: { effects: [{ effect: | }] } }");
    assert!(effects.iter().any(|effect| effect == "scratches"), "{effects:?}");
    let fields = offered("material Wet { | }");
    let has = |name: &str| fields.iter().any(|field| field.starts_with(name));
    assert!(has("roughness") && has("fabric") && !has("slot") && !has("model_maps") && !has("material"), "{fields:?}");
}

#[test]
fn a_material_of_5_1_is_rewritten_with_one_fix() {
    let mut app = Analysis::new();
    const SCENE: &str = "scenes/Main.scene.hor";
    app.set_file("project.hor", "project { name: \"Shop\", namespace: Shop, version: 1.0.0 }").unwrap();
    app.set_package_roots(&[""]).unwrap();
    let scene = |look: &str| format!("scene 3d\nentity Wall {{\n    PrototypeBlock3D block {{}},\n    Material3D look {{ {look} }},\n}}\n");
    let old = "triplanar: true, uv_scale: (0.5, 0.5), emissive: 0xff8000, emissive_strength: 3, roughness: 0.4";
    app.set_file(SCENE, scene(old)).unwrap();
    let found = app.diagnostics(SCENE).unwrap();
    assert_eq!(found.iter().map(|one| one.code).collect::<Vec<_>>(), ["P007"; 3], "{found:?}");
    assert!(found[0].message.contains("tile_size"), "{found:?}");
    let actions = app.code_actions(SCENE, found[0].location.range).unwrap();
    let action = actions.iter().find(|action| action.title.contains("Material3D")).unwrap();
    assert!(action.is_preferred);
    let mut edits = action.edit.changes[SCENE].clone();
    edits.sort_by_key(|edit| std::cmp::Reverse((edit.range.start.line, edit.range.start.character)));
    let mut lines: Vec<_> = scene(old).lines().map(str::to_owned).collect();
    for edit in &edits {
        assert_eq!(edit.range.start.line, edit.range.end.line);
        lines[edit.range.start.line].replace_range(edit.range.start.character..edit.range.end.character, &edit.new_text);
    }
    let new = lines.join("\n") + "\n";
    assert_eq!(new, scene("tile_size: 2, emission: { color: 0xff8000, strength: 3 }, roughness: 0.4"));
    app.set_file(SCENE, new).unwrap();
    assert_eq!(app.diagnostics(SCENE).unwrap(), []);
}

#[test]
fn all_materials_of_a_5_1_project_are_converted_at_once() {
    let mut app = Analysis::new();
    app.set_file("shop/project.hor", "project { name: \"Shop\", namespace: Shop, version: 1.0.0 }").unwrap();
    app.set_file("other/project.hor", "project { name: \"Other\", namespace: Other, version: 1.0.0 }").unwrap();
    app.set_package_roots(&["shop", "other"]).unwrap();
    let scene = |look: &str| format!("scene 3d\nentity Wall {{\n    PrototypeBlock3D block {{}},\n    Material3D look {{ {look} }},\n    Glow glow {{}},\n}}\nentity Lamp {{\n    PrototypeBlock3D block {{}},\n    Material3D look {{ {look} }},\n}}\n");
    let prefab = |look: &str| format!("prefab 3d\n// Of iron.\nentity Post {{ PrototypeBlock3D block {{}}, Material3D look {{ {look} }} }}\n");
    let script = |color: &str, strength: &str| {
        format!("namespace Shop;\n\nbehaviour Glow() {{\n    on ready {{\n        me.look.{color} = 0xff8000;\n        me.look.{strength} = 2;\n    }}\n}}\n")
    };
    let (old, new) = ("triplanar: true, emissive: 0xff8000, emissive_strength: 3", "tile_size: 1, emission: { color: 0xff8000, strength: 3 },");
    let was = [
        ("shop/scenes/Main.scene.hor", scene(old)),
        ("shop/scenes/New.scene.hor", scene("roughness: 0.4")),
        ("shop/prefabs/Post.prefab.hor", prefab(old)),
        ("shop/scripts/Glow.hor", script("emissive", "emissive_strength")),
        ("other/scenes/Main.scene.hor", scene(old).replace("    Glow glow {},\n", "")),
    ];
    for (path, text) in &was {
        app.set_file(path, text.as_str()).unwrap();
    }
    let all = |app: &Analysis, path: &str, line| {
        app.code_actions(path, line_of(line)).unwrap().into_iter().find(|action| action.title == "Convert All in Project")
    };
    // The same whichever file it is asked in, and nothing of another project in the same folder.
    let action = all(&app, "shop/scenes/Main.scene.hor", 3).unwrap();
    assert_eq!(Some(&action), all(&app, "shop/scripts/Glow.hor", 4).as_ref());
    assert_eq!(action.edit.changes.keys().collect::<Vec<_>>(), ["shop/prefabs/Post.prefab.hor", "shop/scenes/Main.scene.hor", "shop/scripts/Glow.hor"]);
    for (path, edits) in &action.edit.changes {
        let mut lines: Vec<_> = was.iter().find(|(one, _)| one == path).unwrap().1.lines().map(str::to_owned).collect();
        for edit in edits.iter().rev() {
            assert_eq!(edit.range.start.line, edit.range.end.line);
            lines[edit.range.start.line].replace_range(edit.range.start.character..edit.range.end.character, &edit.new_text);
        }
        app.set_file(path, lines.join("\n") + "\n").unwrap();
        assert_eq!(app.diagnostics(path).unwrap(), [], "{path}: {lines:#?}");
    }
    assert_eq!(app.text("shop/prefabs/Post.prefab.hor").unwrap(), prefab(new));
    assert_eq!(app.text("shop/scripts/Glow.hor").unwrap(), script("emission.color", "emission.strength"));
    for (path, line) in [("shop/scenes/New.scene.hor", 3), ("shop/scenes/Main.scene.hor", 3), ("shop/scripts/Glow.hor", 4)] {
        assert_eq!(all(&app, path, line), None);
    }
}

fn line_of(line: usize) -> Range {
    Range { start: Position::new(line, 0), end: Position::new(line, 40) }
}

#[test]
fn ray_tracing_and_reconstruction_belong_to_the_scene_not_weather_presets() {
    let mut app = project();
    let fields = "contact_shadows: on, ray_shadows: off, ray_local_shadows: on, ray_occlusion: on, ray_reflections: on, rtxgi: on,
        upscaling: dlss_quality, ray_reconstruction: on, ray_model: f, dlss_model: k, ray_distance: 96, ray_geometry_mib: 192, ray_cache_mib: 40,
        ray_history: 16, ray_scene_scale: 32, nis_sharpness: 0.25, dynamic_vibrance: 0.6, saturation_boost: 0.25";
    let denied = told(&mut app, "environment Storm { ray_shadows: off }\n");
    assert_eq!(denied.len(), 1);
    assert!(denied[0].contains("isn't allowed in a preset"), "{denied:?}");
    let scene = "scenes/Main.scene.hor";
    app.set_file(scene, format!("scene 3d\nentity Sky {{ Environment3D environment {{ {fields} }}, }}\n")).unwrap();
    assert!(app.diagnostics(scene).unwrap().iter().next().is_none());
    for mode in [
        "nis_sharpen", "nis_quality", "nis_performance",
        "metalfx_quality", "metalfx_performance", "metalfx_spatial", "metalfx_spatial_performance",
        "metalfx_denoised", "metalfx_denoised_performance",
    ] {
        let settings = fields.replace("dlss_quality", mode);
        app.set_file(scene, format!("scene 3d\nentity Sky {{ Environment3D environment {{ {settings} }}, }}\n")).unwrap();
        assert!(app.diagnostics(scene).unwrap().is_empty(), "{mode}");
    }
    for bad in ["contact_shadows: yes", "upscaling: unknown", "ray_history: -4"] {
        app.set_file(scene, format!("scene 3d\nentity Sky {{ Environment3D environment {{ {bad} }}, }}\n")).unwrap();
        assert!(app.diagnostics(scene).unwrap().iter().next().is_some(), "{bad}");
    }
}
