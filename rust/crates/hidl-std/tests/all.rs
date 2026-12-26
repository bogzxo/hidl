//! All tests of this crate in one program. One for each file took longer to link and to be looked through than to run.
//! The name of a file stands in front of those of its tests, as in `cargo test --test all core::`.

mod core;
mod extensions;
mod first_steps;
mod lists;
#[cfg(feature = "system")]
mod made;
mod pure_library;
mod spatial_values;
#[cfg(feature = "system")]
mod std_archive;
mod std_hor;
#[cfg(feature = "system")]
mod std_http;
mod std_json;
#[cfg(feature = "system")]
mod std_methods;
#[cfg(feature = "system")]
mod std_net;
#[cfg(feature = "system")]
mod std_system;
mod std_tabular;
mod std_text;
#[cfg(feature = "system")]
mod std_ws;
mod sys;
mod vector_values;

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
