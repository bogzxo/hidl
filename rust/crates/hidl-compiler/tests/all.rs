//! All tests of this crate in one program. One for each file took longer to link and to be looked through than to run.
//! The name of a file stands in front of those of its tests, as in `cargo test --test all absent::`.

mod absent;
mod aliases;
mod asserts;
mod all_errors;
mod bases;
mod bytecode;
mod change;
mod computed;
mod concurrency_isolation;
mod endless;
mod extensions;
mod fits;
mod flags;
mod given;
mod limits;
mod lists;
mod lost;
mod made_up;
mod members;
mod membership;
mod mir;
mod mir_invalid;
mod modules;
mod once;
mod packages;
mod parts;
mod promises;
mod ranges;
mod recovery;
mod resolution;
mod shapes;
mod sockets;
mod spatial;
mod started;
mod static_members;
mod together;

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
