//! What a new project begins with. `hidl new` writes these files, and an editor can do the same.

/// The files of a project that can be checked and run as it stands here, under the name `Starter`.
pub struct Template {
    /// What it is, as in "a terminal program".
    pub what: &'static str,
    files: &'static [(&'static str, &'static [u8])],
}

macro_rules! template {
    ($folder:literal, $what:literal, [$($file:literal),* $(,)?]) => {
        Template { what: $what, files: &[$(($file, include_bytes!(concat!("../templates/", $folder, "/", $file)))),*] }
    };
}

pub const PROGRAM: Template =
    template!("program", "a terminal program", ["project.hor", "scripts/Main.hor", "scripts/Tests.hor"]);

/// A list of tasks in a window, which is kept in a file.
pub const APP: Template = template!(
    "app",
    "a program with a window",
    ["project.hor", "scripts/Main.hor", "scripts/Tests.hor", "layouts/main.layout.hor"]
);

/// A hero who walks and jumps, ground and three coins.
pub const GAME_2D: Template = template!(
    "game2d",
    "a 2D game",
    [
        "project.hor",
        "scenes/Main.scene.hor",
        "prefabs/player.prefab.hor",
        "prefabs/coin.prefab.hor",
        "scripts/PlayerController.hor",
        "scripts/Coin.hor",
        "scripts/Tests.hor",
        "assets/sprites/player_idle.png",
        "assets/sprites/coin.png",
        "assets/sprites/tiles.png",
    ]
);

/// What `hidl build` and a plugin's `cargo` leave in the folder.
const IGNORED: &str = "# Programs that `hidl build` makes, and what plugins are built from\n*.exe\n/{name}\ntarget/\n";

impl Template {
    /// The files of a project called `name`, each with its path from the project's folder.
    pub fn files(&self, name: &str) -> Vec<(&'static str, Vec<u8>)> {
        self.files_in(name, &namespace(name))
    }

    /// The same with a namespace that somebody chose.
    pub fn files_in(&self, name: &str, namespace: &str) -> Vec<(&'static str, Vec<u8>)> {
        let own = |bytes: &[u8]| match std::str::from_utf8(bytes) {
            Ok(text) => text
                .replace("\"Starter\"", &format!("\"{name}\""))
                .replace("Starter", namespace)
                .into_bytes(),
            Err(_) => bytes.to_vec(),
        };
        let files = self.files.iter().map(|&(path, bytes)| (path, own(bytes)));
        files.chain([(".gitignore", IGNORED.replace("{name}", name).into_bytes())]).collect()
    }
}

/// The namespace of a project called `name`, `CoinRun` for `coin-run`.
pub fn namespace(name: &str) -> String {
    let words = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let words = words.map(|word| word[..1].to_ascii_uppercase() + &word[1..]).collect::<String>();
    match words.chars().next() {
        Some(first) if first.is_ascii_alphabetic() => words,
        _ => format!("App{words}"),
    }
}
