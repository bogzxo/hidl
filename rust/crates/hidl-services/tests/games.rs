//! The three 2D games in `hidl-cli/tests/fixtures/games`. They began as copies of the samples of Hex, and belong to the tests
//! here, so no test depends on another repository.
use hidl_services::{Analysis, lsp::uri::WorkspacePaths};
use std::path::{Path, PathBuf};

pub const NAMES: [&str; 3] = ["super_solstice", "rad_horizon_racer", "solstice_dungeon"];

pub fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../hidl-cli/tests/fixtures/games").join(name)
}

/// A game as an editor has it that opens the folder. Its images aren't copied, so each that it names counts as there.
pub fn open(name: &str) -> Analysis {
    let mut analysis = Analysis::new();
    let mut paths = WorkspacePaths::default();
    paths.add_root_path(folder(name));
    paths.index_workspace(&mut analysis);
    let files = analysis.file_paths();
    assert!(files.len() > 10, "{name} has only {files:?}");
    for file in files {
        let text = analysis.text(&file).unwrap().to_owned();
        for asset in text.split('"').filter(|text| text.starts_with("assets/")) {
            analysis.set_asset_file(asset, true).unwrap();
        }
    }
    analysis
}
