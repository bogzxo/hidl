//! `hidl new`, a project to begin with.
use crate::terminal;
use hidl_services::templates::{GAME_2D, PROGRAM};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn command(args: impl Iterator<Item = OsString>) -> Result<u8, String> {
    let mut folder = None;
    let mut template = PROGRAM;
    for arg in args {
        match arg.to_str() {
            Some("--2d") => template = GAME_2D,
            Some("--3d") => {
                return Err("A 3D game needs a figure and its steps. Hex makes one with New Project and 3D Game".into());
            }
            Some(option) if option.starts_with('-') => {
                return Err(terminal::wrong("new", &format!("`hidl new` has no option '{option}'")));
            }
            _ if folder.is_none() => folder = Some(PathBuf::from(arg)),
            _ => return Err(terminal::wrong("new", "A project has one name. Put one with spaces in quotes")),
        }
    }
    let folder = folder.ok_or_else(|| terminal::wrong("new", "How is it called?"))?;
    let whole = std::path::absolute(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let name = whole.file_name().and_then(|name| name.to_str()).ok_or("This folder has no name to take")?;
    if let Some(wrong) = name.chars().find(|c| c.is_control() || r#"/\:*?"<>|"#.contains(*c)) {
        return Err(format!("The name of a project can't have {wrong:?} in it"));
    }
    // What is there is somebody's work.
    if whole.is_file() || fs::read_dir(&whole).is_ok_and(|mut inside| inside.next().is_some()) {
        return Err(format!("There is something in '{name}' already. Take another name or an empty folder"));
    }
    for (path, bytes) in template.files(name) {
        write(&whole.join(path), &bytes)?;
    }
    println!("Made {}, {}. Next:\n", name, template.what);
    if folder != Path::new(".") {
        let folder = terminal::shown(&folder.to_string_lossy());
        println!("  cd {}", if folder.contains(' ') { format!("\"{folder}\"") } else { folder });
    }
    println!("  hidl run\n  hidl {}", if template.what == PROGRAM.what { "test" } else { "check" });
    Ok(0)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let folder = path.parent().unwrap_or(path);
    fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}
