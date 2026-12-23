use hidl_syntax::Span;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub(crate) struct Case<'a> {
    pub section: &'a str,
    pub id: &'a str,
    pub context: &'a str,
    pub phase: &'a str,
    pub code: &'a str,
    pub span: Option<Span>,
    pub floor: &'a str,
    pub needs: &'a str,
    pub facts: Vec<(&'a str, String)>,
    pub source: &'a str,
}

impl Case<'_> {
    pub fn fact(&self, name: &str) -> Option<&str> {
        self.facts
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, v)| v.as_str())
    }
}

pub(crate) fn anchor(src: &str, token: &str) -> Span {
    let (text, start) = if let Some((text, offset)) = token.rsplit_once('@') {
        (text, offset.parse().unwrap())
    } else {
        let mut matches = src.match_indices(token);
        let start = matches
            .next()
            .unwrap_or_else(|| panic!("missing {token} in {src}"))
            .0;
        assert!(matches.next().is_none(), "ambiguous {token} in {src}");
        (token, start)
    };
    let span = Span {
        start,
        end: start + text.len(),
    };
    assert_eq!(span.text(src), Some(text), "{src}");
    span
}

pub(crate) type Inputs = BTreeMap<String, String>;

/// Hash normalized text, retain the original bytes for scanning and source locations.
pub(crate) fn inputs() -> Inputs {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let spec = root.join("../../../docs/spec/v1");
    let mut files = Inputs::new();
    for (prefix, path) in [
        ("spec", spec.clone()),
        ("examples", spec.join("examples")),
        ("sections", root.join("sections")),
        ("support", root.join("support")),
    ] {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if prefix == "spec"
                && !matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("tsv" | "md" | "ebnf")
                )
            {
                continue;
            }
            let name = path.file_name().unwrap().to_str().unwrap();
            files.insert(
                format!("{prefix}/{name}"),
                fs::read_to_string(path).unwrap(),
            );
        }
    }
    verify_hashes(&files);
    files
}

pub(crate) fn verify_hashes(files: &Inputs) {
    let mut hashes = BTreeMap::new();
    for line in include_str!("../baseline.sha256").lines() {
        let (hash, path) = line.split_once("  ").unwrap();
        assert!(hashes.insert(path, hash).is_none());
    }
    for (name, text) in files {
        let hash = format!(
            "{:x}",
            Sha256::digest(text.replace("\r\n", "\n").as_bytes())
        );
        assert_eq!(
            hashes.remove(name.as_str()),
            Some(hash.as_str()),
            "draft input changed: {name}"
        );
    }
    assert!(hashes.is_empty(), "missing inputs {hashes:?}");
}

fn fields<const N: usize>(line: &str) -> [&str; N] {
    line.split('\t')
        .collect::<Vec<_>>()
        .try_into()
        .unwrap_or_else(|_| panic!("expected {N} fields: {line}"))
}

pub(crate) fn cases(files: &Inputs) -> Vec<Case<'_>> {
    let mut sections = BTreeSet::new();
    for doc in [
        "syntax.md",
        "evaluation.md",
        "types.md",
        "authoring.md",
        "build.md",
        "diagnostics.md",
    ] {
        let level = if doc == "diagnostics.md" { "# " } else { "## " };
        for title in files[&format!("spec/{doc}")]
            .lines()
            .filter_map(|s| s.strip_prefix(level))
        {
            assert!(sections.insert(format!("{doc}\t{title}")));
        }
    }
    let mut originals = BTreeMap::new();
    for row in files["spec/cases.tsv"].lines().skip(1) {
        let [id, env, phase, code, location, _, _] = fields(row);
        assert!(
            originals
                .insert(id, (env, [phase, code, location]))
                .is_none()
        );
    }
    assert_eq!(originals.len(), 52);
    assert_eq!(
        files.keys().filter(|p| p.starts_with("examples/")).count(),
        52
    );
    let mut numeric = BTreeMap::new();
    let mut q6 = vec![];
    for row in files["spec/numeric.tsv"].lines().skip(1) {
        let [id, name, ty, value, basis] = fields(row);
        if basis == "Q6" {
            q6.push((id, name, ty, value));
        }
        numeric
            .entry(id)
            .or_insert_with(Vec::new)
            .push((name, format!("{ty}:{value}")));
    }
    assert_eq!(
        q6,
        [
            ("numbers", "whole", "int", "1"),
            ("numbers", "fraction", "float", "1.0"),
            ("numbers", "small", "f32", "0.25")
        ]
    );
    let mut ids = BTreeSet::new();
    let mut cases = vec![];
    for (path, text) in files.iter().filter(|(p, _)| p.starts_with("sections/")) {
        let mut lines = text.lines();
        assert!(
            sections.remove(lines.next().unwrap()),
            "unexpected or duplicate section: {path}"
        );
        assert_eq!(
            lines.next(),
            Some("id\tphase\tcode\tanchor\tfloor\tneeds\tobservations\tsource")
        );
        let before = cases.len();
        for row in lines {
            let [id, phase, code, location, floor, needs, observations, input] = fields(row);
            assert!(ids.insert(id), "duplicate {id}");
            let (context, source) = if input == "@" {
                let (env, expected) = originals.remove(id).unwrap();
                assert_eq!(expected, [phase, code, location], "{id}");
                (env, files[&format!("examples/{id}.hor")].as_str())
            } else {
                ("script", input)
            };
            let expected = match phase {
                "lex" => "L",
                "parse" => "P",
                "resolve" => "R",
                "check" => "T",
                "warn" => "W",
                "trap" => "V",
                "comptime" => "C",
                "pass" => "-",
                _ => panic!("unknown phase: {row}"),
            };
            assert!(code.starts_with(expected), "{id}");
            assert_eq!(phase == "pass", location == "-", "{id}");
            let span = (location != "-").then(|| {
                let mut s = anchor(source, location);
                if code == "P002" {
                    // Behind what the separator ends.
                    s.start = source[..s.start].trim_end().len();
                }
                if matches!(code, "P001" | "P002") {
                    s.end = s.start;
                }
                s
            });
            let mut facts = vec![];
            for item in observations.split('|') {
                match item {
                    "-" => {}
                    "@numeric" => facts.extend(numeric.remove(id).unwrap()),
                    _ => {
                        let (name, value) = item.split_once('=').unwrap();
                        facts.push((name, value.to_string()));
                    }
                }
            }
            let mut keys = BTreeSet::new();
            for (name, value) in &facts {
                assert!(
                    keys.insert(name) && !name.is_empty() && !value.is_empty(),
                    "{id}"
                );
                if phase == "pass" {
                    let (ty, _) = value.split_once(':').unwrap();
                    assert!(
                        matches!(
                            ty,
                            "int"
                                | "float"
                                | "f32"
                                | "bool"
                                | "text"
                                | "sequence"
                                | "ref"
                                | "event"
                                | "frames"
                                | "version"
                        ),
                        "{id}"
                    );
                }
            }
            if phase == "pass" {
                assert!(!facts.is_empty(), "{id}");
            }
            if phase == "trap" {
                assert!(keys.contains(&"entry"), "{id}");
            }
            cases.push(Case {
                section: path,
                context,
                id,
                source,
                phase,
                code,
                span,
                floor,
                needs,
                facts,
            });
        }
        assert!(cases.len() > before, "empty {path}");
    }
    assert!(
        sections.is_empty() && originals.is_empty() && numeric.is_empty(),
        "incomplete coverage: {sections:?} {originals:?} {numeric:?}"
    );
    cases
}

#[test]
fn anchors_use_raw_utf8_even_when_pins_ignore_line_endings() {
    assert_eq!(anchor("雪\r\nx", "x"), Span { start: 5, end: 6 });
    assert_eq!(anchor("雪\nx", "x"), Span { start: 4, end: 5 });
    assert_eq!(anchor("x x", "x@2"), Span { start: 2, end: 3 });
}
