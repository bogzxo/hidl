//! All tests of this crate in one program. One for each file took longer to link and to be looked through than to run.
//! The name of a file stands in front of those of its tests, as in `cargo test --test all absent::`.

#[cfg(feature = "vm")]
mod absent;
#[cfg(feature = "vm")]
mod boundaries;
mod collection;
#[cfg(feature = "vm")]
mod concurrency;
#[cfg(feature = "vm")]
mod counters;
#[cfg(feature = "vm")]
mod differential;
#[cfg(feature = "vm")]
mod effects;
#[cfg(feature = "vm")]
mod engine;
#[cfg(feature = "vm")]
mod gameplay;
#[cfg(feature = "vm")]
mod mixed_replay;
#[cfg(feature = "vm")]
mod reload_class_capture;
#[cfg(feature = "vm")]
mod round_trip;
#[cfg(feature = "vm")]
mod shapes;
#[cfg(feature = "vm")]
mod slices;
#[cfg(feature = "vm")]
mod try_else;
#[cfg(feature = "vm")]
mod types;
#[cfg(feature = "vm")]
mod vm;
#[cfg(feature = "vm")]
mod waiting;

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
