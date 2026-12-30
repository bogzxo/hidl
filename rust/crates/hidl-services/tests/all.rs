//! All tests of this crate in one program. One for each file took longer to link and to be looked through than to run.
//! The name of a file stands in front of those of its tests, as in `cargo test --test all analysis::`.

mod aliases;
mod analysis;
mod designer;
mod documents;
mod effects;
mod engine_calls;
mod environments;
mod extensions;
mod fixed;
mod fixes;
mod games;
mod garments;
mod layouts;
mod layouts_for_classes;
mod lists;
mod lsp_order;
mod members;
mod namespaces;
mod perf_diagnostics;
mod places;
mod promises;
mod ranges;
mod samples_lsp;
mod scene_tests;
mod scenes;
mod semantic_highlighting;
mod sockets;
mod staged;
mod std_catalog;
mod throws;
mod tiles;
mod world;
mod world_samples;

/// A file that isn't named above would be left out without a word.
#[test]
#[cfg_attr(miri, ignore = "it reads a folder")]
fn every_file_is_part_of_this_program() {
    let named = include_str!("all.rs");
    for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests")).unwrap() {
        let file = file.unwrap().file_name().into_string().unwrap();
        if let Some(name) = file.strip_suffix(".rs").filter(|name| *name != "all") {
            assert!(named.contains(&format!("\nmod {name};")), "tests/all.rs doesn't name {file}");
        }
    }
}
