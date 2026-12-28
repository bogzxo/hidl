//! What every Markdown file of a repository is asked. The tests of Horizon and of Hex take this file as well.
#![allow(dead_code, reason = "each of them needs a part")]

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Page {
    /// Its path in the repository, with `/`.
    pub name: String,
    pub path: PathBuf,
    pub text: String,
}

pub struct Block {
    /// What stands behind the three quotes.
    pub kind: String,
    pub line: usize,
}

/// The Markdown files that Git knows or would take.
pub fn all(root: &Path) -> Vec<Page> {
    let listed = Command::new("git")
        .args(["-c", "core.quotePath=false", "ls-files", "-co", "--exclude-standard", "--", "*.md"])
        .current_dir(root)
        .output()
        .expect("git lists the files");
    assert!(listed.status.success(), "{}", String::from_utf8_lossy(&listed.stderr));
    let names = String::from_utf8(listed.stdout).unwrap();
    let pages = names.lines().filter_map(|name| {
        let path = root.join(name);
        let text = fs::read_to_string(&path).ok()?.replace("\r\n", "\n");
        Some(Page { name: name.to_owned(), path, text })
    });
    let pages: Vec<_> = pages.collect();
    assert!(!pages.is_empty(), "{} has no documents", root.display());
    pages
}

pub fn is_change_log(name: &str) -> bool {
    name.to_lowercase().contains("changelog")
}

/// The lines with their numbers and with the block that each is in.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str, Option<&str>)> {
    let mut open: Option<&str> = None;
    text.lines().enumerate().filter_map(move |(index, line)| {
        if let Some(kind) = line.trim_start().strip_prefix("```") {
            open = if open.is_some() { None } else { Some(kind.trim()) };
            return None;
        }
        Some((index + 1, line, open))
    })
}

/// The lines that are not in a block of code.
pub fn prose(text: &str) -> impl Iterator<Item = &str> {
    lines(text).filter(|(_, _, block)| block.is_none()).map(|(_, line, _)| line)
}

/// The headings as they stand there.
pub fn headings(text: &str) -> impl Iterator<Item = &str> {
    prose(text).filter(|line| line.starts_with('#')).map(|line| line.trim_start_matches('#').trim())
}

/// What a link writes behind `#` for each heading. GitHub counts those that are there more than once.
fn anchors(text: &str) -> Vec<String> {
    let mut seen = BTreeMap::new();
    let anchor = |heading: &str| -> String {
        let kept = heading.to_lowercase();
        let kept = kept.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
        kept.map(|c| if c == ' ' { '-' } else { c }).collect()
    };
    let numbered = headings(text).map(anchor).map(|anchor| {
        let before = seen.entry(anchor.clone()).and_modify(|count| *count += 1).or_insert(0);
        if *before == 0 { anchor } else { format!("{anchor}-{before}") }
    });
    numbered.collect()
}

/// The blocks of HIDL. What stands behind `hor` says how a test checks one.
pub fn blocks(text: &str) -> Vec<Block> {
    let (mut blocks, mut is_open) = (Vec::new(), false);
    for (index, line) in text.lines().enumerate() {
        let Some(kind) = line.trim_start().strip_prefix("```") else { continue };
        is_open = !is_open;
        if is_open && matches!(kind.split_whitespace().next(), Some("hor" | "hidl")) {
            blocks.push(Block { kind: kind.trim().to_owned(), line: index + 1 });
        }
    }
    blocks
}

/// How many links into the repository there are, and those that lead nowhere.
pub fn links(pages: &[Page]) -> (usize, Vec<String>) {
    let (mut count, mut wrong) = (0, Vec::new());
    for page in pages {
        let joined = prose(&page.text).collect::<Vec<_>>().join("\n");
        for (link, _) in joined.split("](").skip(1).filter_map(|rest| rest.split_once(')')) {
            if link.contains("://") || link.starts_with("mailto:") {
                continue;
            }
            count += 1;
            let (file, heading) = link.split_once('#').unwrap_or((link, ""));
            let target = if file.is_empty() { page.path.clone() } else { page.path.parent().unwrap().join(file) };
            let has_heading = || fs::read_to_string(&target).is_ok_and(|text| anchors(&text).iter().any(|anchor| anchor == heading));
            if !target.exists() || !(heading.is_empty() || has_heading()) {
                wrong.push(format!("{}: {link}", page.name));
            }
        }
    }
    (count, wrong)
}

/// Where a line has a form, as a whole word. Rust has some of them for something else.
fn has(line: &str, form: &str) -> bool {
    let (form, any_name) = form.strip_suffix(" A").map_or((form, false), |form| (form, true));
    let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    line.match_indices(form).any(|(at, _)| {
        let (before, behind) = (line[..at].chars().next_back(), &line[at + form.len()..]);
        let ends = !(is_word(form.chars().next_back()) && is_word(behind.chars().next())) || form.ends_with('_');
        let named = !any_name || behind.strip_prefix(' ').is_some_and(|name| name.starts_with(|c: char| c.is_ascii_uppercase()));
        !(is_word(form.chars().next()) && is_word(before)) && ends && named
    })
}

/// The lines that show a form of `old_forms.txt`. Change logs have to.
pub fn old_forms(pages: &[Page]) -> Vec<String> {
    let forms = include_str!("old_forms.txt").lines().filter(|line| !line.starts_with('#'));
    let forms: Vec<_> = forms.filter_map(|line| line.split_once(" | ")).collect();
    assert!(forms.len() > 30);
    let mut found = Vec::new();
    for page in pages.iter().filter(|page| !is_change_log(&page.name)) {
        for (number, line, _) in lines(&page.text).filter(|(_, _, block)| !block.is_some_and(|kind| kind.starts_with("rust"))) {
            for (old, new) in forms.iter().filter(|(old, _)| has(line, old)) {
                found.push(format!("{}:{number}: {old} is gone, now: {new}", page.name));
            }
        }
    }
    found
}

#[test]
fn an_old_form_is_found_as_a_word() {
    for (line, form) in [("@range(0, 1) x: int", "@range"), ("func test_sum()", "func test_"), ("for i in 0..=5", "..="), ("shape Door {", "shape A"), ("a.recv(5)", "recv(")] {
        assert!(has(line, form), "{line}");
    }
    for (line, form) in [("recv_from(5)", "recv("), ("shape is a word", "shape A"), ("Ground3DView", "Ground3D"), ("core.uid", "core.ui")] {
        assert!(!has(line, form), "{line}");
    }
}
