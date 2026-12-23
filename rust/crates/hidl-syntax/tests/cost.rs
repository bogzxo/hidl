//! How long it takes to read large texts. `cargo test --release -p hidl-syntax --test cost -- --ignored --nocapture`

use hidl_syntax::{ParseOptions, format, lex, missing_commas, parse, parse_document};
use std::fmt::Write;
use std::time::{Duration, Instant};

/// A scene of this many entities, as Horizon writes them. With 10,000 it is 1.8 MB of text.
fn scene(entities: usize) -> String {
    let mut text = String::from("scene 3d\nsettings {\n  gravity: (0, -9.81, 0)\n}\n");
    for i in 0..entities {
        let (x, z) = (i % 100, i / 100);
        write!(
            text,
            "\nentity \"Block {i}\" {{\n  at: ({x}.25, 0, -{z}.5)\n  rotation: (0, {}, 0)\n  \
             PrototypeBlock3D block {{\n    shape: box\n    size: (2, 0.5, 1.25)\n    \
             material: \"slate\"\n    cast_shadows: true\n  }}\n}}\n",
            i % 360,
        )
        .unwrap();
    }
    text
}

/// A script with this many functions of ten lines.
fn script(functions: usize) -> String {
    let mut text = String::from("namespace Speed;\n");
    for i in 0..functions {
        write!(
            text,
            "\n/// What number {i} does.\nfunc work{i}(by: int, at: vec2): int {{\n    \
             var sum = by * {i} + 3;\n    for (item in [1, 2, 3]) {{\n        \
             if (item > by && at.x < 4.5) {{ sum += other(item, \"text {{sum}}\"); }}\n    \
             }}\n    return sum % 1000;\n}}\n",
        )
        .unwrap();
    }
    text
}

fn middle(mut work: impl FnMut()) -> Duration {
    let rounds = std::env::var("TIMES").map_or(15, |n| n.parse().unwrap());
    let mut times: Vec<_> = (0..rounds)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed()
        })
        .collect();
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore = "a measurement"]
fn what_reading_costs() {
    let compact = ParseOptions::default();
    // `ONLY=document` for a profiler.
    let only = std::env::var("ONLY").is_ok();
    let old = scene(10_000);
    let new = format(&parse(&old, compact).ast);
    println!(
        "fmt of the scene {:?}",
        middle(|| drop(format(&parse(&old, compact).ast)))
    );
    for (name, text) in [
        ("scene without commas", old),
        ("scene with commas", new),
        ("script", script(700)),
    ] {
        assert!(parse(&text, compact).errors.is_empty());
        let nodes = parse(&text, compact).ast.nodes.len();
        println!("{name}: {} KB, {nodes} nodes", text.len() / 1000);
        if only {
            println!("{:?}", middle(|| drop(parse_document(&text))));
            continue;
        }
        println!("  lex   {:?}", middle(|| drop(lex(&text, compact))));
        println!("  parse {:?}", middle(|| drop(parse(&text, compact))));
        let document = middle(|| assert!(parse_document(&text).is_ok()));
        println!("  parse_document {document:?}");
        let ast = parse(&text, compact).ast;
        let hint = middle(|| {
            std::hint::black_box(missing_commas(&ast).find(|(_, last)| !last));
        });
        println!("  whether to give the hint {hint:?}");
    }
}
