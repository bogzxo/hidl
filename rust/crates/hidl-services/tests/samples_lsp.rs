//! Whole games of which nothing is wrong, so everything that is said about them is a false alarm.
use crate::games;
use hidl_services::{Analysis, analysis::Position, lsp::uri::WorkspacePaths};
use std::{fs, path::Path};

fn pos_of(analysis: &Analysis, path: &str, needle: &str, offset: usize) -> Position {
    let text = analysis.text(path).expect("indexed text");
    let byte = text
        .find(needle)
        .unwrap_or_else(|| panic!("missing '{needle}' in {path}"))
        + offset;
    analysis.position(path, byte).expect("position")
}

/// Everything that is said about a file.
fn said(analysis: &Analysis, path: &str) -> Vec<hidl_services::analysis::Diagnostic> {
    let mut said = analysis.diagnostics(path).expect("diagnostics").to_vec();
    said.extend(analysis.type_mistakes(path));
    said
}

#[test]
fn rad_horizon_racer_has_zero_lsp_errors_and_links_functions_between_files() {
    let analysis = games::open("rad_horizon_racer");

    let files = analysis.file_paths();
    assert!(
        files.iter().any(|p| p == "scripts/RadCarController.hor"),
        "expected RadCarController.hor in {files:?}"
    );
    assert!(
        files.iter().any(|p| p == "scripts/RoadProjector.hor"),
        "expected RoadProjector.hor in {files:?}"
    );
    assert!(
        files.iter().any(|p| p == "layouts/hud.layout.hor"),
        "expected layouts/hud.layout.hor in {files:?}"
    );

    for path in &files {
        let diags = said(&analysis, path);
        assert!(
            diags.is_empty(),
            "expected 0 diagnostics in {path}, got: {diags:#?}"
        );
    }

    // `road_curve_at` stands in RoadProjector.hor, and the car uses it too.
    let decl_pos = pos_of(
        &analysis,
        "scripts/RoadProjector.hor",
        "road_curve_at",
        2,
    );
    let refs = analysis
        .references("scripts/RoadProjector.hor", decl_pos)
        .expect("references");
    assert!(
        refs.iter().any(|r| r.path == "scripts/RadCarController.hor") && refs.len() == 4,
        "expected the declaration and three calls of road_curve_at, got: {refs:#?}"
    );

    let call_pos = pos_of(
        &analysis,
        "scripts/RadCarController.hor",
        "road_curve_at",
        2,
    );
    let goto = analysis
        .goto("scripts/RadCarController.hor", call_pos)
        .expect("goto")
        .expect("definition");
    assert_eq!(goto.path, "scripts/RoadProjector.hor");

    let lenses = analysis
        .code_lenses("scripts/RoadProjector.hor")
        .expect("code_lenses");
    assert!(
        lenses.iter().any(|l| l.title == "3 references"),
        "expected '3 references' CodeLens on road_curve_at, got: {lenses:#?}"
    );

    // The HUD goes on with what the scene that shows it has.
    let position = pos_of(&analysis, "layouts/hud.layout.hor", "scene.PlayerCar.", 16);
    let items = analysis
        .completions("layouts/hud.layout.hor", position)
        .expect("completions");
    let items: Vec<String> = items.into_iter().map(|c| c.candidate.label).collect();
    assert!(items.iter().any(|l| l == "telemetry"), "items: {items:?}");
}

#[test]
fn nothing_is_said_about_a_whole_game() {
    for slug in games::NAMES {
        let mut analysis = games::open(slug);
        let start = std::time::Instant::now();
        analysis.check_types();
        println!("{slug}: {:?} for all types", start.elapsed());
        for path in analysis.file_paths() {
            let diags = said(&analysis, &path);
            assert!(
                diags.is_empty(),
                "sample {slug}: expected 0 diagnostics in {path}, got: {diags:#?}"
            );
        }
        // The types were looked at, and nothing else kept them from it.
        let wrong = "scripts/Wrong.hor";
        analysis
            .set_file(wrong, "func wrong(): int { let a: text = 1; print(a); return true; }")
            .unwrap();
        analysis.check_types();
        assert_eq!(analysis.type_mistakes(wrong).len(), 2, "sample {slug}");
    }
}

/// Hex keeps its own files in `.hex`, and they are no part of the game.
#[test]
fn a_hidden_folder_is_left_out() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hidden_folder");
    fs::create_dir_all(root.join(".hex")).unwrap();
    fs::write(root.join(".hex/settings.hor"), "// Settings of Hex\n#define dusk\n").unwrap();
    fs::write(root.join("project.hor"), "project { name: \"Hidden\" }\n").unwrap();
    let (mut analysis, mut paths) = (Analysis::new(), WorkspacePaths::default());
    paths.add_root_path(root);
    paths.index_workspace(&mut analysis);
    assert_eq!(analysis.file_paths(), ["project.hor"]);
}

#[test]
fn block_mesh_files_in_shapes_folder_are_indexed_without_t019() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("block_mesh_shapes");
    let _ = fs::remove_dir_all(&root);
    let shapes = root.join("scenes/Yard.scene.hor.shapes");
    fs::create_dir_all(&shapes).unwrap();
    fs::write(root.join("project.hor"), "project { name: \"Shapes\" }\n").unwrap();
    fs::write(shapes.join("piece.block.json"), "{}").unwrap();
    fs::write(
        root.join("scenes/Yard.scene.hor"),
        "scene 3d\nentity Block {\n    BlockMesh3D shape { mesh: \"scenes/Yard.scene.hor.shapes/piece.block.json\" },\n}\n",
    )
    .unwrap();
    let (mut analysis, mut paths) = (Analysis::new(), WorkspacePaths::default());
    paths.add_root_path(root.clone());
    paths.index_workspace(&mut analysis);
    let diags = said(&analysis, "scenes/Yard.scene.hor");
    assert!(diags.is_empty(), "expected no T019 for indexed block mesh, got: {diags:#?}");
    let _ = fs::remove_dir_all(&root);
}
