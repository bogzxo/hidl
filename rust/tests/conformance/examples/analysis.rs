//! Exercise the frozen R9 corpus. Default and --audit modes never read the clock.
use hidl_services::analysis::{Analysis, Edit, Position, QueryCounts, Range};
use hidl_syntax::{ParseOptions, TokenKind, lex};
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf, time::Instant};

fn sync(message: &str, expected: &str) {
    println!("{message}");
    let mut reply = String::new();
    std::io::stdin().read_line(&mut reply).unwrap();
    assert_eq!(reply.trim(), expected);
}

struct Observation<'a> {
    group: &'static str,
    path: &'a str,
    round: usize,
    pos: Position,
    version: u64,
    candidates: usize,
    ns: Option<u128>,
    counts: QueryCounts,
}
fn report(rows: &[Observation<'_>], measure: bool) {
    println!(
        "group\tindex\tpath\tround\tline\tcolumn\tversion\tcandidates\tns\tparse\titems\tresolve\tshapes\ttypes\tdiagnostics\tusage"
    );
    for (group, n) in [
        ("cold", 74),
        ("warm", 2960),
        ("edit", 370),
        ("restore", 370),
    ] {
        let mut times = Vec::new();
        let mut count = 0;
        for row in rows.iter().filter(|r| r.group == group) {
            let c = row.counts;
            let pos = row.pos;
            let ns = row.ns.map_or_else(
                || "-".to_string(),
                |ns| {
                    times.push(ns);
                    ns.to_string()
                },
            );
            println!(
                "{group}\t{count}\t{}\t{}\t{}\t{}\t{}\t{}\t{ns}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                row.path,
                row.round,
                pos.line,
                pos.character,
                row.version,
                row.candidates,
                c.parse,
                c.items,
                c.resolve,
                c.shapes,
                c.types,
                c.diagnostics,
                c.usage
            );
            count += 1;
        }
        assert_eq!(count, n);
        if measure && group != "restore" {
            assert_eq!(times.len(), n);
            times.sort_unstable();
            println!(
                "{group} {n} samples p95 {} ns",
                times[(n * 95).div_ceil(100) - 1]
            );
        } else {
            assert!(times.is_empty());
        }
    }
}
fn main() {
    let mut args = env::args().skip(1);
    let root = PathBuf::from(args.next().expect("isolated R9 output directory"));
    let mode = args.next();
    let (measure, detailed) = match mode.as_deref() {
        None | Some("--vectors") => (false, false),
        Some("--measure") => (true, false),
        Some("--controlled") => (true, true),
        Some("--audit") => (false, true),
        _ => panic!("expected --vectors, --measure, --controlled or --audit"),
    };
    assert!(args.next().is_none());
    if measure && cfg!(debug_assertions) {
        panic!("Use a release build");
    }
    let mut a = Analysis::new();
    let mut files = vec![];
    let mut hex = 0;
    // Keep historical inputs pinned. The follow-up changes only the sign
    // of a vector lane in Cammy and advances resolver expectations.
    let current = include_str!("../results/migration-vectors-windows-x64.tsv");
    let snapshot = if mode.as_deref() == Some("--vectors") {
        current
    } else {
        include_str!("../results/migration-windows-x64.tsv")
    };
    for (line, expected) in snapshot.lines().zip(current.lines()).skip(1) {
        let cols: Vec<_> = line.split('\t').collect();
        let reference: Vec<_> = expected.split('\t').collect();
        assert_eq!((cols[0], cols[3]), (reference[0], reference[3]));
        let path = cols[0];
        if (measure || detailed) && !path.starts_with("hex/") {
            continue;
        }
        let text = fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(text.as_bytes())),
            cols[4],
            "{path}"
        );
        let tokens = lex(&text, ParseOptions::default())
            .tokens
            .into_iter()
            .filter(|t| t.kind == TokenKind::Word)
            .collect::<Vec<_>>();
        assert!(!tokens.is_empty());
        a.set_file(path, text).unwrap();
        let mut positions = vec![];
        for i in 0..8 {
            let token = tokens[(i * 2 + 1) * tokens.len() / 16];
            let pos = a.position(path, token.span.start + 1).unwrap();
            assert_eq!(a.offset(path, pos).unwrap(), token.span.start + 1);
            positions.push(pos);
        }
        hex += usize::from(path.starts_with("hex/"));
        files.push((path, positions, reference[1]));
    }
    assert_eq!(hex, 74);
    assert_eq!(files.len(), if measure || detailed { 74 } else { 117 });
    let mut rows = Vec::with_capacity(3774);
    if detailed {
        // Ranking consults workspace-wide usage counts. Use a fresh analysis
        // for every cold request so earlier requests cannot prime other files.
        let sources = files
            .iter()
            .map(|(path, _, _)| (*path, a.document(path).unwrap().text().to_owned()))
            .collect::<Vec<_>>();
        if measure {
            sync("ready", "go");
        }
        for (path, positions, _) in &files {
            let mut a = Analysis::new();
            for (name, source) in &sources {
                a.set_file(name, source.clone()).unwrap();
            }
            assert_eq!(a.counts(path), QueryCounts::default());
            let pos = positions[0];
            let start = measure.then(Instant::now);
            let hits = std::hint::black_box(a.completions(path, pos).unwrap());
            let ns = start.map(|s| s.elapsed().as_nanos());
            let counts = a.counts(path);
            assert_eq!((counts.parse, counts.resolve), (1, 1));
            rows.push(Observation {
                group: "cold",
                path,
                round: 0,
                pos,
                version: a.document(path).unwrap().version(),
                candidates: hits.len(),
                ns,
                counts,
            });
        }
    }
    let mut clean = 0;
    let mut diagnostics = 0;
    let mut completions = 0;
    let mut definitions = 0;
    for (path, positions, stage) in &files {
        let errors = a.diagnostics(path).unwrap();
        if errors.is_empty() {
            clean += 1;
        }
        assert_eq!(
            errors.is_empty(),
            matches!(*stage, "matched" | "compiled"),
            "{path}"
        );
        diagnostics += errors.len();
        for &pos in positions {
            let hits = a.completions(path, pos).unwrap();
            completions += hits.len();
            if let Some(top) = hits.first() {
                a.resolve_completion(top).unwrap();
            }
            let h = a.hover(path, pos).unwrap();
            let go = a.goto(path, pos).unwrap();
            assert_eq!(h.as_ref().map(|h| &h.definition), go.as_ref());
            definitions += usize::from(go.is_some());
        }
    }
    let summary = format!(
        "{} files, {clean} clean, {diagnostics} diagnostics, {} positions, {completions} candidates, {definitions} definitions",
        files.len(),
        files.len() * 8
    );
    let mut warm = vec![];
    let mut edits = vec![];
    for round in 0..if measure || detailed { 5 } else { 1 } {
        for (path, positions, _) in &files {
            for &pos in positions {
                let start = measure.then(Instant::now);
                let hits = std::hint::black_box(a.completions(path, pos).unwrap());
                let ns = start.map(|s| s.elapsed().as_nanos());
                if detailed {
                    let counts = a.counts(path);
                    assert_eq!(
                        (counts.parse, counts.resolve),
                        (round as u64 * 2 + 1, round as u64 * 2 + 1)
                    );
                    rows.push(Observation {
                        group: "warm",
                        path,
                        round,
                        pos,
                        version: a.document(path).unwrap().version(),
                        candidates: hits.len(),
                        ns,
                        counts,
                    });
                } else if let Some(ns) = ns {
                    warm.push(ns);
                }
            }
            let pos = positions[round % positions.len()];
            let mut doc = a.document(path).unwrap();
            let original = detailed.then(|| doc.text().to_owned());
            let version = doc.version();
            let start = measure.then(Instant::now);
            doc.update(Edit {
                version,
                range: Range {
                    start: pos,
                    end: pos,
                },
                replacement: "x",
            })
            .unwrap();
            let next = hidl_services::analysis::Position::new(pos.line, pos.character + 1);
            let hits = std::hint::black_box(a.completions(path, next).unwrap());
            let ns = start.map(|s| s.elapsed().as_nanos());
            if detailed {
                let counts = a.counts(path);
                let expected = round as u64 * 2 + 2;
                assert_eq!((counts.parse, counts.resolve), (expected, expected));
                rows.push(Observation {
                    group: "edit",
                    path,
                    round,
                    pos: next,
                    version: a.document(path).unwrap().version(),
                    candidates: hits.len(),
                    ns,
                    counts,
                });
            } else if let Some(ns) = ns {
                edits.push(ns);
            }
            let mut doc = a.document(path).unwrap();
            doc.update(Edit {
                version: doc.version(),
                range: Range {
                    start: pos,
                    end: next,
                },
                replacement: "",
            })
            .unwrap();
            if let Some(txt) = original {
                assert_eq!(doc.text(), txt);
            }
            a.diagnostics(path).unwrap();
            let restored = a.completions(path, pos).unwrap();
            if detailed {
                let counts = a.counts(path);
                let expected = round as u64 * 2 + 3;
                assert_eq!((counts.parse, counts.resolve), (expected, expected));
                rows.push(Observation {
                    group: "restore",
                    path,
                    round,
                    pos,
                    version: a.document(path).unwrap().version(),
                    candidates: restored.len(),
                    ns: None,
                    counts,
                });
            }
        }
    }
    for (path, _, _) in &files {
        let counts = a.counts(path);
        let expected = if measure || detailed { 11 } else { 3 };
        assert_eq!(counts.parse, expected, "{path} {counts:?}");
        assert_eq!(counts.resolve, expected, "{path} {counts:?}");
    }
    if detailed && measure {
        sync("done", "export");
    }
    println!("{summary}");
    if detailed {
        report(&rows, measure);
    } else if measure {
        for (group, mut times) in [("warm", warm), ("edit", edits)] {
            for (i, nanos) in times.iter().enumerate() {
                println!("{group}\t{i}\t{nanos}");
            }
            times.sort_unstable();
            let p95 = times[(times.len() * 95).div_ceil(100) - 1];
            println!("{group} {} samples p95 {p95} ns", times.len());
        }
    } else {
        println!("All edits restored. Timing disabled.");
    }
}
