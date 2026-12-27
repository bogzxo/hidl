//! The names a file sees at its top.

use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The declarations of a namespace, as the files of one package see them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Names {
    pub visible: Scope,
    /// Private ones, and internal ones of another package.
    pub hidden: Scope,
}

/// The names a file sees at its top, after precedence, visibility and ambiguity checks.
///
/// The files of a namespace share what the namespace declares. With a copy for each, the time to link a
/// project grew with the square of the number of its files.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FileScope {
    /// What the file declares itself, private or not, and what a standalone script imports.
    pub(crate) own: Scope,
    pub(crate) namespace: Option<Arc<Names>>,
    /// The names in the braces of `using`.
    pub(crate) selected: BTreeMap<String, BTreeSet<Slot>>,
    /// The namespaces it uses as a whole.
    pub(crate) used: Vec<Arc<Names>>,
    /// The types that only stand behind a type alias here. The script can't write them.
    pub(crate) behind: Scope,
}

/// What a name means at the top of a file.
pub(crate) enum Found {
    One(Slot),
    Ambiguous(BTreeSet<Slot>),
    /// There is a declaration of this name, but not for this file.
    Hidden(Slot),
}

impl FileScope {
    /// The declaration that `name` means, if it is one and only one.
    pub fn get(&self, name: &str) -> Option<Slot> {
        match self.find(name) {
            Some(Found::One(slot)) => Some(slot),
            Some(Found::Ambiguous(_) | Found::Hidden(_)) | None => self.behind.get(name).copied(),
        }
    }

    pub(crate) fn find(&self, name: &str) -> Option<Found> {
        let visible = |names: &Arc<Names>| names.visible.get(name).copied();
        let near = self.own.get(name).copied();
        if let Some(slot) = near.or_else(|| self.namespace.as_ref().and_then(visible)) {
            return Some(Found::One(slot));
        }
        let slots = match self.selected.get(name) {
            Some(slots) => slots.clone(),
            None => self.used.iter().filter_map(visible).collect(),
        };
        if let Some(&slot) = slots.first() {
            return Some(if slots.len() == 1 { Found::One(slot) } else { Found::Ambiguous(slots) });
        }
        let mut hidden = self.used.iter().rev().chain(&self.namespace);
        hidden.find_map(|names| names.hidden.get(name)).map(|&slot| Found::Hidden(slot))
    }

    /// Every name with its declaration, in the order of the names. This goes through all of the namespace, so ask for
    /// one name with [`get`](Self::get) where that is enough.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Slot)> {
        let shared = self.namespace.iter().chain(&self.used).flat_map(|names| names.visible.keys());
        let names: BTreeSet<_> =
            self.own.keys().chain(self.selected.keys()).chain(self.behind.keys()).chain(shared).map(String::as_str).collect();
        names.into_iter().filter_map(|name| Some((name, self.get(name)?)))
    }
}

impl From<Scope> for FileScope {
    fn from(own: Scope) -> Self {
        Self { own, ..Self::default() }
    }
}
