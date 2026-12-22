use hidl_syntax::{ParseOptions, parse};
use std::fmt::Write;

fn dump(src: &str, retain_trivia: bool) -> String {
    let parsed = parse(src, ParseOptions { retain_trivia });
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let ast = parsed.ast;
    let mut out = String::new();
    for (i, node) in ast.nodes.iter().enumerate() {
        write!(
            out,
            "{i} {:?} {}..{}",
            node.kind, node.span.start, node.span.end
        )
        .unwrap();
        if let Some(n) = node.name {
            write!(out, " {}@{}", n.text(src).unwrap(), n.start).unwrap();
        }
        for op in ast.operators(i) {
            write!(out, " {}@{}", op.text(src).unwrap(), op.start).unwrap();
        }
        writeln!(out, " {:?}", node.children).unwrap();
    }
    out
}

#[test]
fn shapes_spans_and_operator_order() {
    let mut actual = String::new();
    for src in [
        "let z = a.b?.c(2)[i] + x * y < q /*a*/ <= r > s ?? t;",
        "/// Title\r\nlayout\npanel root { bold, (x), a: b, label h: red { $. }, on tap => go() }",
        "let x = $\"雪 {f($\"{a + 2}\")}\";",
        "let q = quote { let \x60id = \x60(f(x)); \x60id };",
    ] {
        let full = dump(src, true);
        assert_eq!(full, dump(src, false));
        actual.push_str(&full);
    }
    assert_eq!(actual, include_str!("trees.txt").replace("\r\n", "\n"));
}
