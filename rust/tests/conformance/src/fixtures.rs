//! The cases of the specification, `docs/spec/v1/cases.tsv`.
use hidl_syntax::Span;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub(crate) struct Case<'a> {
    pub chapter: &'a str,
    pub section: &'a str,
    pub id: &'a str,
    /// What is around the file: the typing mode, or something the harness supplies.
    pub context: &'a str,
    pub phase: &'a str,
    pub code: &'a str,
    pub span: Option<Span>,
    pub facts: Vec<(&'a str, &'a str)>,
    pub source: &'a str,
}

impl Case<'_> {
    pub fn fact(&self, name: &str) -> Option<&str> {
        self.facts
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    }
}

/// The place of `token` in `src`, which has it once, or `token@byte` for one of several.
pub(crate) fn anchor(src: &str, token: &str) -> Span {
    let placed = token
        .rsplit_once('@')
        .and_then(|(text, at)| Some((text, at.parse().ok()?)));
    let (text, start) = if let Some(placed) = placed {
        placed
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

/// The folder of the specification.
pub fn spec() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/spec/v1")
}

/// `cases.tsv`, the files next to it in `examples` and the library some of them import, by name.
pub(crate) type Inputs = BTreeMap<String, String>;

pub(crate) fn inputs() -> Inputs {
    let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("support/library.hor");
    let mut paths = vec![spec().join("cases.tsv"), library];
    paths.extend(
        fs::read_dir(spec().join("examples"))
            .unwrap()
            .map(|entry| entry.unwrap().path()),
    );
    let named = |path: PathBuf| {
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        (name, fs::read_to_string(path).unwrap())
    };
    paths.into_iter().map(named).collect()
}

pub(crate) fn cases(files: &Inputs) -> Vec<Case<'_>> {
    let mut lines = files["cases.tsv"].lines();
    let header = "chapter\tsection\tid\tcontext\tphase\tcode\tanchor\texpected\tsource";
    assert_eq!(lines.next(), Some(header));
    let mut ids = BTreeSet::new();
    let case = |row| {
        let cells: Vec<&str> = str::split(row, '\t').collect();
        let [
            chapter,
            section,
            id,
            context,
            phase,
            code,
            location,
            expected,
            input,
        ] = cells[..]
        else {
            panic!("expected 9 cells: {row}")
        };
        assert!(ids.insert(id), "duplicate {id}");
        let source = match input {
            "@" => files[&format!("{id}.hor")].as_str(),
            _ => input,
        };
        let letter = match phase {
            "lex" => "L",
            "parse" => "P",
            "resolve" => "R",
            "check" | "warn" => "T",
            "trap" => "V",
            "pass" => "-",
            _ => panic!("unknown phase: {row}"),
        };
        assert!(
            code.starts_with(letter)
                || matches!(code, "C001" | "C003" | "C004" | "C005" | "P007") && phase == "check",
            "{id}"
        );
        assert_eq!(phase == "pass", location == "-", "{id}");
        let span = (location != "-").then(|| {
            let mut span = anchor(source, location);
            if code == "P002" {
                // Behind what the separator ends.
                span.start = source[..span.start].trim_end().len();
            }
            if matches!(code, "P001" | "P002") {
                span.end = span.start;
            }
            span
        });
        let facts = expected.split('|').filter(|fact| *fact != "-");
        let facts: Vec<_> = facts.map(|fact| fact.split_once('=').unwrap()).collect();
        assert!(
            phase != "pass" || !facts.is_empty(),
            "{id} says nothing about what it does"
        );
        Case {
            chapter,
            section,
            id,
            context,
            phase,
            code,
            span,
            facts,
            source,
        }
    };
    lines.map(case).collect()
}

#[test]
fn anchors_count_bytes() {
    assert_eq!(anchor("雪\r\nx", "x"), Span { start: 5, end: 6 });
    assert_eq!(anchor("雪\nx", "x"), Span { start: 4, end: 5 });
    assert_eq!(anchor("x x", "x@2"), Span { start: 2, end: 3 });
}
