//! Windows of a program, `ui.run` and what belongs to it.
use super::extension::Library;
use super::written::{Written, calls};
use crate::Module;

pub const WRITTEN: Written = Written {
    library: Library {
        name: "ui",
        version: [1, 0, 0],
        manifest: Module { path: "ui/project.hor", source: include_str!("windows/project.hor") },
        script: Module { path: "ui.hor", source: include_str!("windows/ui.hor") },
    },
    beside: "~ui/ui.hor",
    folder: "<ui>",
    types: &[],
    is_in: are_in,
};

/// What `ui.hor` has. Many a program calls something of its own `ui`, so the name alone says little.
const FUNCTIONS: [&str; 5] = ["ui.run", "ui.close", "ui.confirm", "ui.open_file", "ui.save_file"];

fn are_in(source: &str) -> bool {
    FUNCTIONS.iter().any(|name| calls(source, name))
}

/// Whether a program shows a window, so that somebody has to run it who has some.
pub fn shows_one(source: &str) -> bool {
    calls(source, "ui.run")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_there_for_whoever_calls_it() {
        assert!(are_in("func main(): int => ui.run(Notebook(), layouts.main);"));
        assert!(!are_in("me.ui.run(1); let ui = 3; gui.run();"));
        // All that is public is in the list.
        let names = WRITTEN.library.script.source.lines().filter_map(|line| line.strip_prefix("public "));
        let names = names.filter_map(|line| line.split_once("func ")?.1.split(['(', '<']).next());
        assert_eq!(names.map(|name| format!("ui.{name}")).collect::<Vec<_>>(), FUNCTIONS);
    }
}
