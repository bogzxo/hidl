//! What a letter costs in a project with many scripts: `letters [SCRIPTS] [alone|worker] [ROUNDS]`.
use hidl_services::analysis::Analysis;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let count: usize = args.next().map_or(3000, |n| n.parse().unwrap());
    let worker = args.next().is_some_and(|kind| kind == "worker");
    let rounds: usize = args.next().map_or(10, |n| n.parse().unwrap());
    let mut files = vec![("project.hor".to_owned(), "project { name: \"Many\", namespace: Many, version: 1.0.0, typing: checked }".to_owned())];
    for n in 0..count {
        let other = (n * 7 + 1) % count;
        files.push((
            format!("scripts/S{n}.hor"),
            format!(
                "class C{n} {{\n    var hp: int = {n};\n    func hit(by: int): int {{ this.hp -= by; return this.hp; }}\n}}\nshape P{n} {{ x: f32 = 1.0, y: f32 = 2.0 }}\nfunc use{n}(): int {{ let c = C{other}(); return c.hit(2); }}\n"
            ),
        ));
    }
    if worker {
        files.push(("scripts/Work.hor".into(), "thread func work(n: int): int { return n * 2; }\n".into()));
    }
    let edited = "scripts/S5.hor";
    let text = files.iter().find(|(path, _)| path == edited).unwrap().1.clone();
    let mut analysis = Analysis::new();
    analysis.add_files(files);
    analysis.set_package_roots(&[""]).unwrap();
    let start = Instant::now();
    let found = analysis.diagnostics(edited).unwrap().len();
    println!("first {:.1} ms, {found} found", start.elapsed().as_secs_f64() * 1e3);
    for (what, edits) in [
        ("inside a function", ["let c", "let cc", "let c", "let d"].map(|new| text.replace("let c", new))),
        ("a new declaration", [1, 2, 3, 4].map(|n| format!("{text}func more{n}(): int {{ return {n}; }}\n"))),
    ] {
        let mut times = vec![];
        for _ in 0..rounds {
            for edit in &edits {
                analysis.set_file(edited, edit.clone()).unwrap();
                let start = Instant::now();
                analysis.diagnostics(edited).unwrap();
                times.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        times.sort_by(f64::total_cmp);
        println!("{what}: median {:.2} ms, slowest {:.2} ms", times[times.len() / 2], times[times.len() - 1]);
    }
}
