//! Which files of a project folder are its scripts. Whoever looks for them asks
//! here, so that a check, a game that runs, a published one and the editor never
//! disagree about what belongs to a project, or about which file a text names.

/// Whether a folder of this name is left out with all that is in it: hidden
/// ones, and those with what was built or published.
pub fn is_left_out(folder: &str) -> bool {
    folder.starts_with('.')
        || matches!(
            folder.to_ascii_lowercase().as_str(),
            "target" | "dist" | "publish" | "build" | "out" | "node_modules" | "bin" | "obj"
        )
}

/// Where an editor keeps what is set for one project, by its path from the project's folder. Only this file is no
/// script. Any other one called `settings.hor` or `Settings.hor` is one like the rest.
const SETTINGS: &str = ".hex/settings.hor";

fn is_settings(path: &str) -> bool {
    let path = path.replace('\\', "/");
    path.strip_suffix(SETTINGS).is_some_and(|folder| folder.is_empty() || folder.ends_with('/'))
}

/// Whether the file is of the kind that describes something for the engine or
/// an editor, where a script would have code.
pub fn is_document(path: &str) -> bool {
    if is_settings(path) {
        return true;
    }
    let path = path.to_ascii_lowercase();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
    [".scene.hor", ".prefab.hor", ".layout.hor"]
        .iter()
        .any(|end| name.ends_with(end))
        || is_data(name)
}

/// Whether the file is text that the engine uses as it does an image or a model: a sprite sheet, a painted map,
/// the list of the clips that a model takes from other files, what somebody changed about the rig of one, a garment, a preset
/// for the environment or a material.
pub fn is_data(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    [".sheet.hor", ".tiles.hor", ".clips.hor", ".rig.hor", ".garment.hor", ".outfit.hor"].iter().any(|end| path.ends_with(end)) || crate::presets::is_preset(&path)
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

/// The file that `asset` lies in. The engine takes one mesh of a model by its name
/// behind a `#`, as in `room.gltf#Chair`. Any other `#` belongs to the name of a file
/// or a folder.
pub fn file_of(asset: &str) -> &str {
    let is_model = |file: &str| {
        let file = file.to_ascii_lowercase();
        [".glb", ".gltf", ".obj"]
            .iter()
            .any(|ending| file.ends_with(ending))
    };
    let mut hashes = asset.match_indices('#').map(|(at, _)| at);
    hashes
        .find(|at| is_model(&asset[..*at]))
        .map_or(asset, |at| &asset[..at])
}

/// Where the file lies that `text` in the file `owner` names, both by their paths from
/// the folder of the project. The first of these places that has a file is meant.
///
/// A script, a scene and a prefab name every file from the folder of the project. Only a
/// prefab that stands in a scene or in another prefab may lie beside it. What other
/// programs have written, such as a map or a model, names its files from its own folder
/// first, and so does a layout that includes another.
pub fn places(owner: &str, text: &str) -> Vec<String> {
    let text = file_of(text.trim()).replace('\\', "/");
    let name = owner.to_ascii_lowercase();
    let is_ours = name.ends_with(".hor")
        && !name.ends_with(".layout.hor")
        && !name.ends_with(".sheet.hor")
        && !(is_document(&name) && text.ends_with(".prefab.hor"));
    let folder = owner.rsplit_once('/').map(|(folder, _)| folder);
    let beside = folder.filter(|_| !is_ours);
    let beside = beside.and_then(|folder| inside(&format!("{folder}/{text}")));
    let mut places: Vec<String> = beside.into_iter().chain(inside(&text)).collect();
    places.dedup();
    places
}

/// `a/b/../c` as `a/c`, or nothing if that is outside of the project.
fn inside(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = vec![];
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_is_named_from_the_project_or_from_beside_what_names_it() {
        use super::places;
        for owner in [
            "scripts/Hero.hor",
            "scenes/Main.scene.hor",
            "prefabs/Hero.prefab.hor",
            "project.hor",
        ] {
            assert_eq!(places(owner, "./audio/a.wav"), ["audio/a.wav"], "{owner}");
        }
        assert_eq!(places("maps/deep/a.tmx", "../b.png"), ["maps/b.png"]);
        assert_eq!(places("maps/a.tmx", "b.png"), ["maps/b.png", "b.png"]);
        assert_eq!(
            places("layouts/hud.layout.hor", "bar.layout.hor"),
            ["layouts/bar.layout.hor", "bar.layout.hor"]
        );
        assert_eq!(places("a.tmx", "b.png"), ["b.png"]);
        let hero = "Hero.prefab.hor";
        assert_eq!(
            places("scenes/Main.scene.hor", hero),
            ["scenes/Hero.prefab.hor", hero]
        );
        assert_eq!(
            places("Main.scene.hor", "models\\room.gltf#Chair"),
            ["models/room.gltf"]
        );
        assert_eq!(places("Main.scene.hor", "../secret.png"), [""; 0]);
        assert_eq!(places("Main.scene.hor", ""), [""; 0]);
    }

    #[test]
    fn only_code_of_the_project_itself_is_a_script() {
        let files = [
            "Main.hor",
            "project.hor",
            "project.lock.hor",
            "settings.hor",
            "Settings.hor",
            "scripts/settings.hor",
            "scripts/Settings.hor",
            "scripts/Hero.hor",
            "src/deep/Items.hor",
            "scenes/Main.scene.hor",
            "assets/hero.sheet.hor",
            "maps/cave.tiles.hor",
            "models/figure.clips.hor",
            "models/figure.rig.hor",
            "clothes/jacket.garment.hor",
            "clothes/winter.outfit.hor",
            "environments/storm.environment.hor",
            "materials/brick.material.hor",
            "assets/hero.png",
            "dist/windows/scripts/Hero.hor",
            "Target/debug/Gen.hor",
            ".hex/tasks.hor",
            ".hex/settings.hor",
            "tools/maker/project.hor",
            "tools/maker/Maker.hor",
            "tools/makers.hor",
        ];
        let is = [
            "Main.hor",
            "settings.hor",
            "Settings.hor",
            "scripts/settings.hor",
            "scripts/Settings.hor",
            "scripts/Hero.hor",
            "src/deep/Items.hor",
            "tools/makers.hor",
        ];
        assert_eq!(super::scripts(files.into_iter()), is);
    }

    /// A script of that name was left out in every folder, and all that stood in it was an unknown name elsewhere.
    #[test]
    fn only_the_settings_of_the_project_itself_are_no_script() {
        for path in [".hex/settings.hor", "D:/games/star/.hex/settings.hor", "D:\\games\\star\\.hex\\settings.hor"] {
            assert!(super::is_document(path), "{path}");
        }
        for path in ["settings.hor", "Settings.hor", "scripts/settings.hor", "scripts\\Settings.hor", "a.hex/settings.hor"] {
            assert!(!super::is_document(path), "{path}");
        }
    }
}
