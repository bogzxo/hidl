//! What holds `docs/spec/v1` together: its grammar, its links, its headings and its codes. The examples in it are
//! run in `guide.rs`, and the rows of `cases.tsv` in `hidl-conformance`.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every production by its name, with the names in it.
fn productions(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['(', '\'']) {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("(*") {
            rest = comment.split_once("*)").expect("a comment without an end").1;
        } else if let Some(sign) = rest.strip_prefix('\'') {
            rest = sign.split_once('\'').expect("a sign without an end").1;
        } else {
            plain.push('(');
            rest = &rest[1..];
        }
    }
    plain.push_str(rest);
    let mut found = BTreeMap::new();
    for rule in plain.split(';').map(str::trim).filter(|rule| !rule.is_empty()) {
        let (name, body) = rule.split_once('=').unwrap_or_else(|| panic!("no `=` in {rule}"));
        let mut open = vec![];
        for sign in body.chars() {
            match sign {
                '(' => open.push(')'),
                '[' => open.push(']'),
                '{' => open.push('}'),
                ')' | ']' | '}' => assert_eq!(open.pop(), Some(sign), "{rule}"),
                _ => {}
            }
        }
        assert!(open.is_empty(), "{rule}");
        let words = body.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|word| !word.is_empty());
        let words = words.map(str::to_owned).collect();
        assert!(found.insert(name.trim().to_owned(), words).is_none(), "{name} is there twice");
    }
    found
}

#[test]
fn every_production_is_there_and_used() {
    let rules = productions(&read(&root().join("docs/spec/v1/grammar.ebnf")));
    let mut open = vec!["file"];
    let mut seen = BTreeSet::new();
    while let Some(name) = open.pop() {
        if seen.insert(name) {
            let words = rules.get(name).unwrap_or_else(|| panic!("nothing says what `{name}` is"));
            // Words in capitals are signs of the text that syntax.md describes.
            open.extend(words.iter().map(String::as_str).filter(|word| word.contains(|c: char| c.is_ascii_lowercase())));
        }
    }
    let unused: Vec<_> = rules.keys().filter(|name| !seen.contains(name.as_str())).collect();
    assert!(unused.is_empty(), "{unused:?}");
}

/// What stands in quotes in the productions, without those that say how a number, a text or a hook is written.
fn words_of_the_language(text: &str) -> BTreeSet<&str> {
    let is_left_out = |rule: &str| ["hook ", "changed ", "measure ", "string ", "escape ", "interpolation "].iter().any(|name| rule.trim_start().starts_with(name));
    let rules = text.split(" ;\n").filter(|rule| !is_left_out(rule.rsplit("*)").next().unwrap()));
    let quoted = rules.flat_map(|rule| rule.split('\'').skip(1).step_by(2));
    quoted.filter(|word| word.len() > 1 && word.bytes().all(|c| c.is_ascii_alphabetic())).collect()
}

/// An editor that isn't Hex reads scripts with the grammar for Tree-sitter, which nothing else here looks at.
#[test]
fn the_grammar_for_editors_has_every_word() {
    let grammar = read(&root().join("docs/spec/v1/grammar.ebnf"));
    let words = words_of_the_language(&grammar);
    assert!(words.len() > 60 && words.contains("behaviour") && words.contains("once"), "{words:?}");
    let known = read(&root().join("editors/tree-sitter-hidl/grammar.js"));
    let missing: Vec<_> = words.into_iter().filter(|word| !known.contains(&format!("\"{word}\""))).collect();
    assert!(missing.is_empty(), "grammar.js doesn't know {missing:?}");
}

/// The lines of a chapter that are not in an example.
fn prose(text: &str) -> impl Iterator<Item = &str> {
    let mut example = false;
    text.lines().filter(move |line| {
        let fence = line.starts_with("```");
        example ^= fence;
        !example && !fence
    })
}

/// The headings of a chapter, as they stand there.
fn headings(text: &str) -> impl Iterator<Item = &str> {
    prose(text).filter(|line| line.starts_with('#')).map(|line| line.trim_start_matches('#').trim())
}

/// What a link writes behind `#` for a heading.
fn anchor(heading: &str) -> String {
    let heading = heading.to_lowercase();
    let kept = heading.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    kept.map(|c| if c == ' ' { '-' } else { c }).collect()
}

#[test]
fn every_link_leads_somewhere() {
    let mut wrong = vec![];
    let mut links = 0;
    let folders = ["docs/spec/v1", "docs/guide", "docs/agent/language", "docs/agent/runtime", ".agents/skills/hidl"];
    for folder in folders.into_iter().chain([".agents/skills/hidl/references", "rust"]) {
        for entry in fs::read_dir(root().join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|kind| kind != "md") {
                continue;
            }
            let text = read(&path);
            let joined = prose(&text).collect::<Vec<_>>().join("\n");
            for link in joined.split("](").skip(1).filter_map(|rest| rest.split_once(')')).map(|(link, _)| link) {
                if link.starts_with("http") {
                    continue;
                }
                links += 1;
                let (file, heading) = link.split_once('#').unwrap_or((link, ""));
                let target = if file.is_empty() { path.clone() } else { path.parent().unwrap().join(file) };
                let there = target.exists()
                    && (heading.is_empty() || headings(&read(&target)).any(|title| anchor(title) == heading));
                if !there {
                    wrong.push(format!("{}: {link}", path.file_name().unwrap().display()));
                }
            }
        }
    }
    assert!(links > 30 && wrong.is_empty(), "{links} {wrong:#?}");
}

#[test]
fn every_case_is_about_a_heading() {
    let folder = root().join("docs/spec/v1");
    for row in read(&folder.join("cases.tsv")).lines().skip(1) {
        let cells: Vec<_> = row.split('\t').collect();
        let there = headings(&read(&folder.join(cells[0]))).any(|title| title == cells[1]);
        assert!(there, "{} has no heading '{}'", cells[0], cells[1]);
    }
}

/// Every code in quotes or square brackets in the sources, without their tests.
fn codes(folder: &Path, into: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            codes(&path, into);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            let text = read(&path);
            let text = text.split("#[cfg(test)]\nmod").next().unwrap();
            into.extend(text.split(['"', '[', ']']).filter(|word| is_code(word)).map(str::to_owned));
        }
    }
}

fn is_code(word: &str) -> bool {
    word.len() == 4 && word.starts_with(['L', 'P', 'R', 'T', 'C', 'W', 'V']) && word[1..].bytes().all(|c| c.is_ascii_digit())
}

#[test]
fn every_code_is_explained() {
    let mut used = BTreeSet::new();
    for name in ["syntax", "compiler", "runtime", "services", "cli"] {
        codes(&root().join(format!("rust/crates/hidl-{name}/src")), &mut used);
    }
    let table = read(&root().join("docs/spec/v1/diagnostics.md"));
    let told = table.lines().filter_map(|line| line.strip_prefix("| ")?.get(..4)).filter(|word| is_code(word));
    let told: BTreeSet<_> = told.map(str::to_owned).collect();
    assert_eq!(used, told);
}
