//! Integration tests verifying zero false LSP diagnostics and cross-file symbol resolution
//! across Hex's bundled HIDL v1 sample game projects (including root-level `project.hor`,
//! `.layout.hor` and the scene it is shown over, `.scene.hor`/`.prefab.hor`, and `.hex/settings.hor`).

use hidl_services::{Analysis, analysis::Position, lsp::uri::WorkspacePaths};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

struct TempCopy(PathBuf);

impl TempCopy {
    fn from_sample(src: &Path, label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dst = std::env::temp_dir().join(format!(
            "hidl_lsp_sample_{label}_{nanos}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dst);
        copy_dir(src, &dst);
        // Simulate Hex writing `.hex/settings.hor` containing `#define dusk`.
        let hex_dir = dst.join(".hex");
        fs::create_dir_all(&hex_dir).expect("create .hex dir");
        fs::write(
            hex_dir.join("settings.hor"),
            "// Hex workspace settings\n#define dusk\n",
        )
        .expect("write .hex/settings.hor");
        Self(dst)
    }
}

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create dir");
    for entry in fs::read_dir(src).expect("read dir").flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir(&from, &to);
        } else if from.is_file() {
            fs::copy(&from, &to).expect("copy file");
        }
    }
}

fn index_sample(root: &Path) -> Analysis {
    let mut analysis = Analysis::new();
    let mut paths = WorkspacePaths::default();
    paths.add_root_path(root.to_path_buf());
    paths.index_workspace(&mut analysis);
    analysis
}

fn pos_of(analysis: &Analysis, path: &str, needle: &str, offset: usize) -> Position {
    let text = analysis.text(path).expect("indexed text");
    let byte = text
        .find(needle)
        .unwrap_or_else(|| panic!("missing '{needle}' in {path}"))
        + offset;
    analysis.position(path, byte).expect("position")
}

/// What is said about a file, but for the hint that a scene has no commas yet. The games are read without them too.
fn said(analysis: &Analysis, path: &str) -> Vec<hidl_services::analysis::Diagnostic> {
    let mut said = analysis.diagnostics(path).expect("diagnostics").to_vec();
    said.extend(analysis.type_mistakes(path));
    said.retain(|d| (d.code, d.severity) != ("P002", hidl_services::analysis::Severity::Hint));
    said
}

#[test]
fn rad_horizon_racer_has_zero_lsp_errors_and_links_thread_func_cross_file() {
    let sample = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../hex/samples/rad_horizon_racer"
    ));
    if !sample.join("project.hor").is_file() {
        return;
    }
    let temp = TempCopy::from_sample(sample, "rad_horizon_racer");
    let analysis = index_sample(&temp.0);

    let files = analysis.file_paths();
    assert!(
        !files.iter().any(|p| p.contains(".hex/")),
        "hidden .hex directory must be skipped by index_workspace: {files:?}"
    );
    assert!(
        files.iter().any(|p| p == "scripts/TrackBuilder.hor"),
        "expected TrackBuilder.hor in {files:?}"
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

    // `generate_highway_course` declared in TrackBuilder.hor must resolve from RoadProjector.hor.
    let decl_pos = pos_of(
        &analysis,
        "scripts/TrackBuilder.hor",
        "generate_highway_course",
        2,
    );
    let refs = analysis
        .references("scripts/TrackBuilder.hor", decl_pos)
        .expect("references");
    assert!(
        refs.len() >= 2,
        "expected declaration + call site references for generate_highway_course, got: {refs:#?}"
    );

    let call_pos = pos_of(
        &analysis,
        "scripts/RoadProjector.hor",
        "generate_highway_course",
        2,
    );
    let goto = analysis
        .goto("scripts/RoadProjector.hor", call_pos)
        .expect("goto")
        .expect("definition");
    assert_eq!(goto.path, "scripts/TrackBuilder.hor");

    let lenses = analysis
        .code_lenses("scripts/TrackBuilder.hor")
        .expect("code_lenses");
    assert!(
        lenses.iter().any(|l| l.title == "1 reference"),
        "expected '1 reference' CodeLens on generate_highway_course, got: {lenses:#?}"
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
fn all_bundled_samples_have_zero_lsp_diagnostics() {
    for slug in ["super_solstice", "rad_horizon_racer", "solstice_dungeon"] {
        let sample = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../../hex/samples"
        ))
        .join(slug);
        if !sample.join("project.hor").is_file() {
            continue;
        }
        let temp = TempCopy::from_sample(&sample, slug);
        let mut analysis = index_sample(&temp.0);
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
            .set_file(wrong, "func wrong(): int { let a: text = 1; return true; }")
            .unwrap();
        analysis.check_types();
        assert_eq!(analysis.type_mistakes(wrong).len(), 2, "sample {slug}");
    }
}
