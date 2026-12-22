use hidl_syntax::{Document, ParseOptions};
use std::{fmt::Write, hint::black_box, time::Instant};

fn main() {
    const LINES: usize = 6000;
    let mut src = String::from("\u{feff}");
    let mut positions = vec![];
    for i in 0..LINES {
        write!(src, "let item_{i} = ").unwrap();
        positions.push(src.len());
        write!(src, "10 + f({i}, $\"label {{x}}\") * 3; // value\r\n").unwrap();
    }
    let mut doc = Document::new(src);
    let opts = ParseOptions::default();
    let parsed = doc.parse(opts);
    assert!(parsed.errors.is_empty());
    println!(
        "{LINES} lines, {} bytes, {} compact tokens",
        doc.source().len(),
        parsed.ast.tokens.len()
    );
    drop(parsed);
    for (line, location) in [(1, "start"), (LINES / 2, "middle")] {
        let pos = positions[line];
        for (kind, replacement, parse, iterations) in [
            ("equal", "20", false, 400),
            ("shift", "200", false, 400),
            ("shift+parse", "200", true, 8),
        ] {
            let mut samples = vec![];
            for sample in 0..8 {
                let start = Instant::now();
                for i in 0..iterations {
                    let (from, to) = if i % 2 == 0 {
                        ("10", replacement)
                    } else {
                        (replacement, "10")
                    };
                    let stats = doc.edit(pos..pos + from.len(), black_box(to)).unwrap();
                    assert_eq!(stats.rescanned, 1);
                    if parse {
                        let out = black_box(doc.parse(opts));
                        assert!(out.errors.is_empty());
                    }
                }
                if sample != 0 {
                    samples.push(start.elapsed().as_nanos() / iterations);
                }
            }
            samples.sort_unstable();
            println!("{location} {kind}: {} ns/op", samples[3]);
        }
    }
}
