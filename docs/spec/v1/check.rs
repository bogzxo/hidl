//! Structural lint for WP-1.1. Source examples are opaque UTF-8 files.
//! No HIDL tokenization, parsing, resolution or execution takes place here.
#![forbid(unsafe_code)]
mod recovery;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

fn read(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn rows<'a, const N: usize>(text: &'a str, header: &str) -> impl Iterator<Item = [&'a str; N]> {
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(header));
    lines.enumerate().map(|(i, line)| {
        let fields: Vec<_> = line.split('\t').collect();
        assert!(
            fields.iter().all(|s| !s.trim().is_empty()),
            "empty cell at line {}",
            i + 2
        );
        fields
            .try_into()
            .unwrap_or_else(|_| panic!("expected {N} columns at line {}", i + 2))
    })
}

fn corpus() {
    let manifest = read("cases.tsv");
    let diagnostics = read("diagnostics.md");
    let docs = read("README.md");
    let mut sources = BTreeMap::new();
    let mut coverage = BTreeSet::new();
    let phases = BTreeMap::from([
        ("lex", "L"),
        ("parse", "P"),
        ("resolve", "R"),
        ("check", "T"),
        ("warn", "W"),
        ("comptime", "C"),
        ("trap", "V"),
    ]);
    let mut positive = 0;
    let mut parse_clean = 0;
    for [id, context, phase, code, anchor, decisions, _] in rows(
        &manifest,
        "id\tcontext\tphase\tcode\tanchor\tdecisions\texpectation",
    ) {
        assert!(
            id.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'),
            "{id}"
        );
        let path = format!("examples/{id}.hor");
        let src = read(&path);
        assert!(!src.trim().is_empty(), "{path}");
        assert!(
            docs.contains(&format!("| {context} |")),
            "{id}: undocumented context"
        );
        if phase == "pass" {
            assert_eq!((code, anchor), ("-", "-"), "{id}");
            coverage.extend(decisions.split_whitespace());
            positive += 1;
        } else {
            assert!(
                code.starts_with(phases[phase]),
                "{id}: wrong phase for {code}"
            );
            assert!(
                diagnostics.contains(&format!("| {code} |")),
                "{id}: unknown {code}"
            );
            assert_ne!(anchor, "-", "{id}");
            assert_eq!(src.matches(anchor).count(), 1, "{id}: anchor {anchor:?}");
        }
        parse_clean += usize::from(!matches!(phase, "lex" | "parse"));
        for decision in decisions.split_whitespace() {
            let (prefix, number) =
                decision.split_at(decision.find(|c: char| c.is_ascii_digit()).unwrap());
            let max = match prefix {
                "SD" => 46,
                "D" => 16,
                "I" => 13,
                "F" => 41,
                "Q" => 9,
                _ => panic!("{id}: unknown decision {decision}"),
            };
            assert!(
                (1..=max).contains(&number.parse::<u32>().unwrap()),
                "{id}: {decision}"
            );
        }
        assert!(sources.insert(id, (phase, src)).is_none(), "duplicate {id}");
    }
    for id in (1..=46)
        .map(|n| format!("SD{n}"))
        .chain([1, 4, 8, 9, 10, 12, 19, 24, 32, 34].map(|n| format!("F{n}")))
    {
        assert!(
            coverage.contains(id.as_str()),
            "missing positive case for {id}"
        );
    }
    let files: BTreeSet<_> = fs::read_dir("examples")
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        files,
        sources.keys().map(|id| format!("{id}.hor")).collect(),
        "orphan source"
    );
    let numbers = read("numeric.tsv");
    let mut bindings = BTreeSet::new();
    for [id, binding, ty, value, basis] in rows(&numbers, "case\tbinding\ttype\tvalue\tbasis") {
        let (phase, src) = &sources[id];
        assert_eq!(*phase, "pass");
        assert!(bindings.insert((id, binding)), "duplicate {id}.{binding}");
        assert!(
            src.contains(&format!("let {binding} ")) || src.contains(&format!("let {binding}:")),
            "{id}.{binding}"
        );
        assert!(matches!(basis, "draft" | "I8" | "Q6"));
        match ty {
            "int" => {
                value.parse::<i64>().unwrap();
            }
            "float" => {
                value.parse::<f64>().unwrap();
            }
            "f32" => {
                value.parse::<f32>().unwrap();
            }
            _ => panic!("{id}.{binding}: unknown numeric type"),
        }
    }
    for name in [
        "whole",
        "fraction",
        "exponent",
        "small",
        "mixed",
        "whole_div",
        "real_div",
    ] {
        assert!(
            bindings.contains(&("numbers", name)),
            "missing Q6 witness for {name}"
        );
    }
    println!(
        "{} files, {positive} positive, {parse_clean} expected to parse cleanly, {} numeric expectations",
        sources.len(),
        bindings.len()
    );
}

// Check the EBNF document itself, skipping quoted terminals and comments.
// This cannot detect ambiguity or prove that a HIDL file belongs to the grammar.
fn grammar() {
    let text = read("grammar.ebnf");
    let mut rest = text.as_str();
    let mut rules: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut active = None;
    let mut stack = Vec::new();
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        if let Some(s) = rest.strip_prefix("(*") {
            rest = s.split_once("*)").expect("unclosed EBNF comment").1;
        } else if let Some(s) = rest.strip_prefix('\'') {
            rest = s.split_once('\'').expect("unclosed EBNF terminal").1;
        } else if rest.as_bytes()[0].is_ascii_alphabetic() {
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            let word = &rest[..end];
            rest = &rest[end..];
            if let Some(rule) = active {
                rules.get_mut(rule).unwrap().push(word);
            } else {
                rest = rest
                    .trim_start()
                    .strip_prefix('=')
                    .expect("missing EBNF equals");
                assert!(rules.insert(word, vec![]).is_none(), "duplicate {word}");
                active = Some(word);
            }
        } else {
            let c = rest.as_bytes()[0];
            rest = &rest[1..];
            match c {
                b'(' => stack.push(b')'),
                b'[' => stack.push(b']'),
                b'{' => stack.push(b'}'),
                b')' | b']' | b'}' => assert_eq!(stack.pop(), Some(c), "{active:?}"),
                b'|' => assert!(active.is_some()),
                b';' => assert!(
                    stack.is_empty() && active.take().is_some(),
                    "invalid rule end"
                ),
                _ => panic!("unexpected EBNF character {} in {active:?}", char::from(c)),
            }
        }
    }
    assert!(active.is_none() && stack.is_empty());
    let mut pending = vec!["file"];
    let mut seen = BTreeSet::new();
    while let Some(rule) = pending.pop() {
        if !seen.insert(rule) {
            continue;
        }
        for &word in rules
            .get(rule)
            .unwrap_or_else(|| panic!("undefined production {rule}"))
        {
            if !matches!(
                word,
                "EOF" | "START" | "CONTINUE" | "DIGIT" | "HEXDIGIT" | "STRING_CHAR" | "INTERP_CHAR"
            ) {
                pending.push(word);
            }
        }
    }
    for name in rules.keys() {
        assert!(seen.contains(name), "unreachable production {name}");
    }
    println!("{} reachable EBNF productions", rules.len());
}

fn links() {
    let mut docs = vec![
        Path::new("../../agent/language/v1.md").to_owned(),
        Path::new("../../agent/language/syntax.md").to_owned(),
        Path::new("../../agent/language/format.md").to_owned(),
        Path::new("../../agent/language/resolution.md").to_owned(),
        Path::new("../../agent/language/packages.md").to_owned(),
        Path::new("../../agent/language/migration.md").to_owned(),
        Path::new("../../agent/language/analysis.md").to_owned(),
        Path::new("../../agent/language/shapes.md").to_owned(),
        Path::new("../../agent/language/mir.md").to_owned(),
        Path::new("../../agent/language/conformance.md").to_owned(),
        Path::new("../../agent/runtime/vm.md").to_owned(),
        Path::new("../../agent/runtime/fighter.md").to_owned(),
        Path::new("../../agent/runtime/collection.md").to_owned(),
        Path::new("../../agent/runtime/bindings.md").to_owned(),
    ];
    docs.extend(
        fs::read_dir(".")
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "md")),
    );
    let mut count = 0;
    for doc in docs {
        let content = fs::read_to_string(&doc).unwrap();
        assert!(
            !content.contains("```hidl"),
            "put source examples in the corpus"
        );
        for link in content.split("](").skip(1) {
            let (target, _) = link.split_once(')').expect("unclosed link");
            let path = doc
                .parent()
                .unwrap()
                .join(target.split('#').next().unwrap());
            assert!(path.exists(), "{} links to {target}", doc.display());
            count += 1;
        }
    }
    println!("{count} local documentation link targets exist");
}

fn main() {
    grammar();
    corpus();
    let appendix = recovery::cases();
    let mut codes = BTreeSet::new();
    let mut errors = 0;
    let mut survivors = 0;
    for c in &appendix {
        survivors += c.survivors.len();
        assert!(include_str!("recovery.md").contains(c.id));
        for o in &c.observations {
            assert!(!o.detail.is_empty());
            assert!(o.opener.is_none_or(|i| i < o.span.start));
            if c.mode != "clean" {
                codes.insert(o.code);
                errors += 1;
            }
        }
    }
    assert_eq!(
        codes,
        BTreeSet::from([
            "L001", "L002", "L003", "P001", "P002", "P003", "P004", "P005", "P006"
        ])
    );
    println!(
        "{} supplemental inputs, {errors} diagnostics, {survivors} required surviving declarations",
        appendix.len()
    );
    links();
}
