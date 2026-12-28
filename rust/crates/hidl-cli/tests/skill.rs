//! The skill `hidl` in `.agents/skills`: its lists are those of the library, its pages have the size that Hex ships, and its
//! links lead somewhere. Its examples are run in `guide.rs`.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// The most characters of a page that isn't the first one.
const MOST: usize = 20_000;

/// The lists with their titles and the parts of `docs/spec/v1/library.md` on them.
const LISTS: &[(&str, &str, &[&str])] = &[
    (
        "lib-values",
        "Library: numbers, text, lists, maps and colors",
        &[
            "Without a module", "Numbers, vectors and rotations", "math", "random", "value", "format", "text", "list", "map", "color",
            "hidl",
        ],
    ),
    (
        "lib-data",
        "Library: files and data",
        &["json", "hor", "toml", "csv", "regex", "crypto", "compress", "archive", "path", "fs", "time", "log"],
    ),
    ("lib-system", "Library: network, other programs, windows", &["process", "env", "http", "ws", "net", "ffi", "ui"]),
    ("lib-types", "Library: types and their members", &["Lists, maps, texts and tasks", "Types of the library"]),
];

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.agents/skills/hidl")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).replace("\r\n", "\n")
}

/// The lists by the names of their files.
fn lists(library: &str) -> BTreeMap<String, String> {
    let mut parts: BTreeMap<&str, String> = BTreeMap::new();
    for part in library.split("\n## ").skip(1) {
        let (title, text) = part.split_once('\n').expect("a title and its text");
        // Two parts have the name `text`.
        parts.entry(title).or_default().push_str(&format!("{}\n", text.trim_end()));
    }
    let mut lists = BTreeMap::new();
    for (file, title, names) in LISTS {
        let mut page = format!("# {title}\n");
        for name in *names {
            let text = parts.remove(name).unwrap_or_else(|| panic!("the library has no `{name}` for {file}.md"));
            page += &format!("\n## {name}\n{text}");
        }
        assert!(!page.contains("](#"), "{file}.md has a link that may lead to another page");
        lists.insert(format!("{file}.md"), page);
    }
    assert!(parts.is_empty(), "tests/skill.rs has to say on which page these belong: {:?}", parts.keys());
    lists
}

/// The pages by their names in the skill, `SKILL.md` and `references/web.md`.
fn pages() -> BTreeMap<String, String> {
    let mut pages = BTreeMap::from([("SKILL.md".to_owned(), read(&folder().join("SKILL.md")))]);
    for entry in fs::read_dir(folder().join("references")).unwrap() {
        let entry = entry.unwrap();
        pages.insert(format!("references/{}", entry.file_name().into_string().unwrap()), read(&entry.path()));
    }
    pages
}

/// `HIDL_WRITE_LISTS=1` writes them anew.
#[test]
#[cfg_attr(miri, ignore = "it reads a folder")]
fn the_lists_are_those_of_the_library() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/spec/v1/library.md");
    let wanted = lists(&read(&library));
    let references = folder().join("references");
    if std::env::var_os("HIDL_WRITE_LISTS").is_some() {
        for (file, text) in &wanted {
            fs::write(references.join(file), text).unwrap();
        }
        return;
    }
    for (file, text) in &wanted {
        assert!(read(&references.join(file)) == *text, "run this test with HIDL_WRITE_LISTS=1, {file} is old");
    }
}

/// What Hex takes: at most 16,000 characters and fewer than 200 lines for the first page, 20,000 characters for each other one.
#[test]
#[cfg_attr(miri, ignore = "it reads a folder")]
fn a_page_can_be_read_at_once() {
    for (page, text) in pages() {
        let (most, size) = (if page == "SKILL.md" { 16_000 } else { MOST }, text.chars().count());
        assert!(size <= most, "{page} has {size} characters, and {most} are the most");
    }
    let first = &pages()["SKILL.md"];
    assert!(first.lines().count() < 200, "SKILL.md has {} lines", first.lines().count());
    let description = first.lines().find_map(|line| line.strip_prefix("description: ")).expect("a description on one line");
    assert!(description.starts_with("Load ") && description.chars().count() < 250, "{description}");
}

#[test]
#[cfg_attr(miri, ignore = "it reads a folder")]
fn every_link_leads_to_a_page() {
    let pages = pages();
    let first = &pages["SKILL.md"];
    for (page, text) in &pages {
        for part in text.split("](").skip(1) {
            let to = part.split(')').next().unwrap().split('#').next().unwrap();
            if to.is_empty() || to.starts_with("https://") {
                continue;
            }
            let to = match (page.as_str(), to.strip_prefix("../")) {
                ("SKILL.md", _) => to.to_owned(),
                (_, Some(up)) => up.to_owned(),
                _ => format!("references/{to}"),
            };
            assert!(pages.contains_key(&to), "{page} has a link to {to}");
        }
        let name = page.trim_start_matches("references/").trim_end_matches(".md");
        assert!(page == "SKILL.md" || first.contains(name), "SKILL.md doesn't say when to read {page}");
    }
}
