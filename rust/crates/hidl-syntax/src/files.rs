//! Which files of a project folder are its scripts. Whoever looks for them asks
//! here, so that a check, a game that runs, a published one and the editor never
//! disagree about what belongs to a project.

/// Whether a folder of this name is left out with all that is in it: hidden
/// ones, and those with what was built or published.
pub fn is_left_out(folder: &str) -> bool {
    folder.starts_with('.')
        || matches!(
            folder.to_ascii_lowercase().as_str(),
            "target" | "dist" | "publish" | "build" | "out" | "node_modules" | "bin" | "obj"
        )
}

/// Whether the file is of the kind that describes something for the engine or
/// an editor, where a script would have code.
pub fn is_document(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
    [".scene.hor", ".prefab.hor", ".layout.hor", ".sheet.hor", ".tiles.hor"]
        .iter()
        .any(|end| name.ends_with(end))
        || name == "settings.hor"
}

/// The scripts of the project whose files these are, by their paths from its
/// folder. A folder with a `project.hor` of its own is another project.
pub fn scripts<'a>(files: impl Iterator<Item = &'a str> + Clone) -> Vec<&'a str> {
    let inner = files
        .clone()
        .filter_map(|path| path.strip_suffix("/project.hor"));
    let inner: Vec<&str> = inner.collect();
    let belongs = |path: &&str| {
        let mut parts = path.split('/').rev();
        let name = parts.next().unwrap_or_default();
        name.ends_with(".hor")
            && !matches!(name, "project.hor" | "project.lock.hor")
            && !is_document(name)
            && !parts.any(is_left_out)
            && !inner.iter().any(|folder| {
                path.strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    };
    files.filter(belongs).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_code_of_the_project_itself_is_a_script() {
        let files = [
            "Main.hor",
            "project.hor",
            "project.lock.hor",
            "settings.hor",
            "scripts/Hero.hor",
            "src/deep/Items.hor",
            "scenes/Main.scene.hor",
            "assets/hero.sheet.hor",
            "maps/cave.tiles.hor",
            "assets/hero.png",
            "dist/windows/scripts/Hero.hor",
            "Target/debug/Gen.hor",
            ".hex/tasks.hor",
            "tools/maker/project.hor",
            "tools/maker/Maker.hor",
            "tools/makers.hor",
        ];
        let is = [
            "Main.hor",
            "scripts/Hero.hor",
            "src/deep/Items.hor",
            "tools/makers.hor",
        ];
        assert_eq!(super::scripts(files.into_iter()), is);
    }
}
