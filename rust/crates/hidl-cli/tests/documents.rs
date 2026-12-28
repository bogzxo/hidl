//! All documents of this repository, wherever they lie. What their examples do is tested in `guide.rs`.
use std::path::{Path, PathBuf};

pub mod pages;

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[test]
#[cfg_attr(miri, ignore = "it reads the documents")]
fn every_link_leads_somewhere() {
    let (count, wrong) = pages::links(&pages::all(&root()));
    assert!(count > 200 && wrong.is_empty(), "{count} {wrong:#?}");
}

#[test]
#[cfg_attr(miri, ignore = "it reads the documents")]
fn no_document_shows_a_form_that_is_gone() {
    let found = pages::old_forms(&pages::all(&root()));
    assert!(found.is_empty(), "{found:#?}");
}
