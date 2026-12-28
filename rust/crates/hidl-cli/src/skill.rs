//! `hidl skill`: the skills for agents that ship with this program, in the folder `skills` beside it.
use crate::terminal;
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

/// Prints the folder with the skills, or the text of the one that is named.
pub(crate) fn command(mut args: impl Iterator<Item = OsString>) -> Result<u8, String> {
    let (name, more) = (args.next(), args.next());
    if more.is_some() {
        return Err(terminal::wrong("skill", "`hidl skill` expects one name"));
    }
    let own = std::env::current_exe().map_err(|e| format!("Can't determine the folder of this program: {e}"))?;
    let folder = own.with_file_name("skills");
    let names = names(&folder);
    if names.is_empty() {
        return Err(format!("No skills found in '{}'. Reinstall Hex to restore them", folder.display()));
    }
    let Some(name) = name else {
        println!("{}", folder.display());
        return Ok(0);
    };
    let name = name.to_string_lossy();
    if !names.iter().any(|known| *known == name) {
        let hint = hidl_syntax::layouts::hint(&name, names.iter().map(String::as_str));
        return Err(format!("Unknown skill '{name}'{hint}\nAvailable: {}", names.join(", ")));
    }
    print!("{}", read(&file_of(&folder, &name))?);
    Ok(0)
}

fn file_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(name).join("SKILL.md")
}

fn read(file: &Path) -> Result<String, String> {
    fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))
}

/// The folders in there that hold a skill.
fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| file_of(folder, name).is_file())
        .collect();
    names.sort();
    names
}
