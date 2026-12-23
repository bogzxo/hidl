#[path = "../../../../docs/spec/v1/recovery.rs"]
mod recovery;

use hidl_syntax::{
    Ast, NodeKind as N, ParseOptions, ParseResult, Span, TokenKind as K, parse_bytes,
    parse_document,
};
use std::{collections::BTreeSet, fs, path::Path};

fn both(bytes: &[u8], id: &str) -> ParseResult {
    let compact = parse_bytes(bytes, ParseOptions::default());
    let full = parse_bytes(
        bytes,
        ParseOptions {
            retain_trivia: true,
        },
    );
    assert_eq!(compact.ast.nodes, full.ast.nodes, "{id}");
    assert_eq!(compact.errors, full.errors, "{id}");
    assert_eq!(
        compact.ast.tokens,
        full.ast
            .tokens
            .iter()
            .copied()
            .filter(|t| !t.kind.is_trivia())
            .collect::<Vec<_>>(),
        "{id}"
    );
    for result in [&compact, &full] {
        let last = result.ast.tokens.last().unwrap();
        assert_eq!(last.kind, K::Eof);
        assert_eq!(
            last.span,
            Span {
                start: bytes.len(),
                end: bytes.len()
            }
        );
        assert_eq!(
            result.ast.nodes[result.ast.root].span,
            Span {
                start: 0,
                end: bytes.len()
            }
        );
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        same_document(text, &compact, id);
        let mut cursor = 0;
        for token in &full.ast.tokens {
            assert_eq!(token.span.start, cursor, "{id}");
            cursor = token.span.end;
        }
    }
    compact
}

/// The small tree says what the large one says.
fn same_document(text: &str, large: &ParseResult, id: &str) {
    let small = match parse_document(text) {
        Ok(small) => small,
        Err(errors) => return assert_eq!(errors, large.errors, "{id}"),
    };
    assert!(large.errors.is_empty(), "{id}");
    assert_eq!(small.root(), large.ast.root, "{id}");
    for (i, node) in large.ast.nodes.iter().enumerate() {
        assert_eq!(
            (small.kind(i), small.span(i)),
            (node.kind, node.span),
            "{id}"
        );
        assert_eq!(
            small.name(i),
            node.name.and_then(|name| name.text(text)),
            "{id}"
        );
        assert_eq!(small.text(i), node.span.text(text).unwrap(), "{id}");
        assert!(small.children(i).eq(node.children.iter().copied()), "{id}");
    }
}

fn declarations(ast: &Ast, src: &str) -> Vec<(String, usize)> {
    let mut result = vec![];
    let mut pending = vec![(ast.root, String::new())];
    while let Some((id, mut scope)) = pending.pop() {
        let n = &ast.nodes[id];
        if matches!(
            n.kind,
            N::Let
                | N::Var
                | N::Const
                | N::Function
                | N::Shape
                | N::Field
                | N::Class
                | N::Enum
                | N::Interface
                | N::Union
                | N::Macro
                | N::Generator
        ) && let Some(name) = n.name
        {
            scope.push_str(name.text(src).unwrap());
            result.push((scope.clone(), name.start));
            scope.push('.');
        }
        pending.extend(n.children.iter().rev().map(|&child| (child, scope.clone())));
    }
    result
}

#[test]
fn original_files() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/spec/v1");
    let mut failures = vec![];
    let mut seen = BTreeSet::new();
    for row in include_str!("../../../../docs/spec/v1/cases.tsv")
        .lines()
        .skip(1)
    {
        let fields: Vec<_> = row.split('\t').collect();
        let (id, phase, code, anchor) = (fields[2], fields[4], fields[5], fields[6]);
        if fields[8] != "@" {
            continue;
        }
        assert!(seen.insert(format!("{id}.hor")));
        let src = fs::read_to_string(dir.join(format!("examples/{id}.hor"))).unwrap();
        let result = both(src.as_bytes(), id);
        if matches!(phase, "lex" | "parse") {
            let mut start = src.find(anchor).unwrap();
            if code == "P002" {
                // Behind what the separator ends.
                start = src[..start].trim_end().len();
            }
            let end = if matches!(code, "P001" | "P002") {
                start
            } else {
                start + anchor.len()
            };
            if result.errors.len() != 1
                || result.errors[0].code != code
                || result.errors[0].span != (Span { start, end })
            {
                failures.push(format!(
                    "{id}: expected {code} [{start},{end}), got {:?}",
                    result.errors
                ));
            }
            if matches!(id, "comma" | "unclosed" | "semicolon") {
                let declarations = declarations(&result.ast, &src);
                let name = if id == "semicolon" { "y" } else { "next" };
                assert!(declarations.iter().any(|(n, _)| n == name), "{id}");
            }
        } else if !result.errors.is_empty() {
            failures.push(format!("{id}: {:?}", result.errors));
        }
    }
    let files = fs::read_dir(dir.join("examples")).unwrap();
    let files: BTreeSet<_> = files
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(files, seen, "every example is a case");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn recovery_appendix() {
    use recovery::Observation;
    for case in recovery::cases() {
        let id = case.id;
        let result = both(&case.source, id);
        let src = std::str::from_utf8(&case.source).unwrap_or_default();
        let actual = declarations(&result.ast, src);
        let mut remaining = actual.iter();
        for (name, start) in &case.survivors {
            assert!(
                remaining.any(|(n, offset)| n == name && offset == start),
                "{id}: missing {name}@{start} in {actual:?}"
            );
        }
        if case.mode != "clean" {
            assert_eq!(
                result.errors.len(),
                case.observations.len(),
                "{id}: {:?}",
                result.errors
            );
            for (d, o) in result.errors.iter().zip(&case.observations) {
                assert_eq!(
                    (d.code, d.span.start..d.span.end, d.opener.map(|s| s.start)),
                    (o.code, o.span.clone(), o.opener),
                    "{id}"
                );
                if matches!(o.code, "P001" | "P002") {
                    assert_eq!(d.insert, Some(o.detail));
                }
            }
        } else {
            assert!(result.errors.is_empty(), "{id}: {:?}", result.errors);
            for Observation { span, code, .. } in case.observations {
                let eq = |s: Span| s.start == span.start && s.end == span.end;
                let found = match code {
                    "interpolation" | "tuple" | "location" => result.ast.nodes.iter().any(|n| {
                        eq(n.span)
                            && n.kind
                                == match code {
                                    "interpolation" => N::Interpolation,
                                    "tuple" => N::Tuple,
                                    "location" => N::Location,
                                    _ => unreachable!(),
                                }
                    }),
                    "range" | "remainder" => result.ast.nodes.iter().any(|n| {
                        n.operator.is_some_and(eq)
                            && n.kind == if code == "range" { N::Range } else { N::Binary }
                    }),
                    _ => result.ast.tokens.iter().any(|t| {
                        eq(t.span)
                            && t.kind
                                == match code {
                                    "decimal" => K::Decimal,
                                    "measure" => K::Measure,
                                    "real" => K::Real,
                                    "spread" => K::Punctuation,
                                    "version_number" => K::Version,
                                    "hex" => K::Hex,
                                    "size" => K::Size,
                                    _ => panic!("{id}: unknown witness {code}"),
                                }
                    }),
                };
                assert!(found, "{id}: missing {code} at {span:?}");
            }
        }
    }
}
