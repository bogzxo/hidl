//! Reads the files with mistakes that `docs/spec/v1/recovery.md` describes.
use std::ops::Range;

pub struct Case {
    pub id: &'static str,
    pub mode: &'static str,
    pub source: Vec<u8>,
    pub survivors: Vec<(&'static str, usize)>,
    pub observations: Vec<Observation>,
}

pub struct Observation {
    pub code: &'static str,
    pub span: Range<usize>,
    pub detail: &'static str,
    pub opener: Option<usize>,
}

fn decode(s: &str) -> Vec<u8> {
    let mut bytes = s.bytes();
    let mut out = vec![];
    while let Some(b) = bytes.next() {
        out.push(if b == b'\\' {
            match bytes.next().unwrap() {
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'\\' => b'\\',
                b'x' => {
                    let mut digit =
                        || char::from(bytes.next().unwrap()).to_digit(16).unwrap() as u8;
                    digit() * 16 + digit()
                }
                _ => panic!("unknown fixture escape in {s}"),
            }
        } else {
            b
        });
    }
    out
}

fn rows<const N: usize>(s: &'static str, header: &str) -> impl Iterator<Item = [&'static str; N]> {
    let mut lines = s.lines();
    assert_eq!(lines.next(), Some(header));
    lines.map(|line| {
        let cells: Vec<_> = line.split('\t').collect();
        assert!(cells.iter().all(|s| !s.is_empty()));
        cells.try_into().unwrap()
    })
}

pub fn cases() -> Vec<Case> {
    let mut cases: Vec<Case> = vec![];
    let mut counts = vec![];
    for [id, mode, size, count, names, src] in rows(
        include_str!("../../../../../docs/spec/v1/recovery.tsv"),
        "id\tmode\tbytes\tdiagnostics\tsurvivors\tsource",
    ) {
        assert!(matches!(mode, "recover" | "bytes" | "clean") && !cases.iter().any(|c| c.id == id));
        let source = decode(src);
        assert_eq!(source.len(), size.parse::<usize>().unwrap(), "{id}");
        assert_eq!(
            mode == "bytes",
            std::str::from_utf8(&source).is_err(),
            "{id}"
        );
        let mut survivors = vec![];
        for field in names.split_whitespace().filter(|s| *s != "-") {
            let (path, pos) = field.split_once('@').unwrap();
            let start = pos.parse::<usize>().unwrap();
            let name = path.rsplit('.').next().unwrap();
            assert_eq!(&source[start..start + name.len()], name.as_bytes(), "{id}");
            if let Some((parent, _)) = path.rsplit_once('.') {
                assert!(
                    survivors.iter().any(|&(p, _)| p == parent),
                    "{id}: missing parent {parent}"
                );
            }
            assert!(survivors.last().is_none_or(|&(_, prev)| prev < start));
            survivors.push((path, start));
        }
        assert_eq!(mode == "bytes", survivors.is_empty());
        counts.push(count.parse::<usize>().unwrap());
        cases.push(Case {
            id,
            mode,
            source,
            survivors,
            observations: vec![],
        });
    }
    for [id, code, lo, hi, anchor, detail, opener] in rows(
        include_str!("../../../../../docs/spec/v1/recovery-spans.tsv"),
        "id\tcode\tstart\tend\tanchor\tdetail\topener",
    ) {
        let c = cases.iter_mut().find(|c| c.id == id).unwrap();
        let span = lo.parse::<usize>().unwrap()..hi.parse::<usize>().unwrap();
        assert!(
            c.observations
                .last()
                .is_none_or(|o| (o.span.start, o.code) < (span.start, code))
        );
        if anchor == "EOF" {
            assert_eq!(span, c.source.len()..c.source.len());
            assert!(matches!(code, "P001" | "P002" | "P003"));
        } else {
            let bytes = decode(anchor);
            let blanks = c.source[span.start..]
                .iter()
                .take_while(|b| code == "P002" && b.is_ascii_whitespace())
                .count();
            assert!(
                c.source[span.start + blanks..].starts_with(&bytes),
                "{id}: {anchor}"
            );
            let width = if matches!(code, "P001" | "P002") {
                0
            } else {
                bytes.len()
            };
            assert_eq!(span.end, span.start + width, "{id}");
        }
        let opener = (opener != "-").then(|| opener.parse::<usize>().unwrap());
        if let Some(i) = opener {
            assert!(i < span.start);
            assert!(matches!(
                (c.source[i], detail),
                (b'(', ")") | (b'{', "}") | (b'[', "]") | (b'"', "invalid_escape")
            ));
        }
        if code == "P001" {
            assert!(opener.is_some());
        }
        if c.mode == "bytes" {
            let err = std::str::from_utf8(&c.source).unwrap_err();
            assert_eq!(code, "L001");
            assert_eq!(span.start, err.valid_up_to());
            assert_eq!(span.len(), err.error_len().unwrap());
        }
        c.observations.push(Observation {
            code,
            span,
            detail,
            opener,
        });
    }
    for (c, n) in cases.iter().zip(counts) {
        assert!(!c.observations.is_empty());
        assert_eq!(
            n,
            if c.mode == "clean" {
                0
            } else {
                c.observations.len()
            },
            "{}",
            c.id
        );
    }
    cases
}
