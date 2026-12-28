//! The parts of the library that are written in HIDL: [web sockets](super::sockets) and [windows](super::windows). A program that
//! names one of them has its file as one more of its own, as a package that nobody has to ask for.
use super::extension::Library;
use super::{sockets, windows};
use crate::File;

pub struct Written {
    pub library: Library,
    /// Where the file is among scripts that belong to no project. It stands behind all of them, so theirs keep their numbers.
    pub beside: &'static str,
    /// Where the file is for an editor. No folder of a project is called that.
    pub folder: &'static str,
    /// What scripts can name without the name of the library in front, and what it is.
    pub types: &'static [(&'static str, &'static str)],
    /// Whether a script may have to do with it. That it names something like it is enough.
    pub is_in: fn(&str) -> bool,
}

pub const ALL: [&Written; 2] = [&windows::WRITTEN, &sockets::WRITTEN];

impl Written {
    pub fn name(&self) -> &'static str {
        self.library.name
    }

    /// Where its script is for an editor.
    pub fn place(&self) -> String {
        format!("{}/{}", self.folder, self.library.script.path)
    }

    /// Whether somebody who has these files needs this one, and has none in its place.
    pub(crate) fn is_wanted<'a>(&self, sources: impl IntoIterator<Item = &'a str>) -> bool {
        let mut wanted = false;
        for source in sources {
            if source == self.library.script.source {
                return false;
            }
            wanted |= (self.is_in)(source);
        }
        wanted
    }
}

/// The one with this name.
pub fn named(name: &str) -> Option<&'static Written> {
    ALL.into_iter().find(|written| written.name() == name)
}

/// The one that has this file.
pub fn of(file: &File<'_>) -> Option<&'static Written> {
    ALL.into_iter().find(|written| written.library.script.source == file.source)
}

/// Whether nobody of the program has written the file.
pub fn is_ours(file: &File<'_>) -> bool {
    of(file).is_some()
}

/// Whether `name` stands in the source as a module does, `ws.connect` but not `news.connect`.
pub(super) fn calls(source: &str, name: &str) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
    source.match_indices(name).any(|(at, _)| !source[..at].ends_with(is_name))
}
