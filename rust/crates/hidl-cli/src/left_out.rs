//! What a check of a project doesn't read, on purpose. It is said, so that nobody looks for a mistake in a file that
//! no script can see.

use crate::SourceTree;
use std::{collections::VecDeque, fs, path::{Path, PathBuf}};

/// How many entries of one folder are looked at. What was built can be a hundred thousand files, and a script that
/// somebody wrote lies near the top.
const MOST_ENTRIES: usize = 2_000;
/// How many are named.
const MOST_NAMED: usize = 10;

#[derive(Clone)]
pub struct LeftOut {
    pub path: PathBuf,
    pub why: Why,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Why {
    /// One with what was built, or a hidden one.
    Folder,
    /// A folder with a project of its own.
    Project,
    Link,
    /// `Hero.HOR`
    Ending,
}

/// Prints a line for each. It goes to the errors, as the other output of a check can be for a program.
pub fn say(trees: &[SourceTree]) {
    let roots: Vec<PathBuf> = trees.iter().filter_map(|tree| root(tree).canonicalize().ok()).collect();
    // What is checked as well, as a package of the same command, isn't left out.
    let is_checked = |path: &Path| path.canonicalize().is_ok_and(|path| roots.contains(&path));
    let mut lines = vec![];
    for tree in trees {
        for one in tree.left_out.iter().filter(|one| one.has_scripts() && !is_checked(&one.path)) {
            let path = one.path.strip_prefix(root(tree)).unwrap_or(&one.path);
            lines.push(format!("{} is left out, {}", path.to_string_lossy().replace('\\', "/"), one.because()));
        }
    }
    lines.sort();
    for line in lines.iter().take(MOST_NAMED) {
        eprintln!("{line}");
    }
    if lines.len() > MOST_NAMED {
        eprintln!("{} more are left out", lines.len() - MOST_NAMED);
    }
}

fn root(tree: &SourceTree) -> &Path {
    Path::new(&tree.manifest.path).parent().unwrap_or(Path::new(""))
}

impl LeftOut {
    fn is_hidden(&self) -> bool {
        self.path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'))
    }

    fn because(&self) -> &'static str {
        match self.why {
            Why::Folder if self.is_hidden() => "since its name begins with a dot",
            Why::Folder => "since a folder of this name holds what was built. Scripts of the project need another folder",
            Why::Project => "since it has a project.hor of its own",
            Why::Link => "since it is a link to another place",
            Why::Ending => "since a script ends with .hor in small letters",
        }
    }

    /// Whether anything is missing without it.
    fn has_scripts(&self) -> bool {
        let is_script = |path: &Path| path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("hor"));
        match self.why {
            // The folders of Git and Hex are theirs.
            Why::Folder if self.path.ends_with(".git") || self.path.ends_with(".hex") => false,
            Why::Project | Why::Ending => true,
            Why::Link if !self.path.is_dir() => is_script(&self.path),
            Why::Folder | Why::Link => {
                let mut todo = VecDeque::from([self.path.clone()]);
                let mut left = MOST_ENTRIES;
                while let Some(folder) = todo.pop_front() {
                    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                        if left == 0 {
                            return false;
                        }
                        left -= 1;
                        match entry.file_type() {
                            Ok(kind) if kind.is_dir() => todo.push_back(entry.path()),
                            Ok(kind) if kind.is_file() && is_script(&entry.path()) => return true,
                            _ => {}
                        }
                    }
                }
                false
            }
        }
    }
}
