//! The original package environment includes the full moves example.
use super::*;
use hidl_compiler::packages::{Package, resolve_packages};
pub fn check(c: &Case<'_>, inputs: &Inputs) -> (&'static str, Option<String>) {
    let path = format!("{}.hor", c.id);
    let support = "namespace Fighter.Support; using Fighter.Moves; let moves = new { jab_2: Move { startup: 2fr } }; private func secret(): int => 0;";
    let files = [
        Module {
            path: "moves.hor",
            source: &inputs["examples/moves.hor"],
        },
        Module {
            path: "support.hor",
            source: support,
        },
        Module {
            path: &path,
            source: c.source,
        },
    ];
    let res = resolve_packages(&[Package {
        manifest: Module {
            path: "project.hor",
            source: r#"project { name:"fighter",namespace:Fighter,version:1.0.0 }"#,
        },
        modules: &files,
    }])
    .unwrap();
    let index = |path: &str| {
        res.files
            .iter()
            .position(|f| f.path == format!("fighter/{path}"))
            .unwrap()
    };
    let file = index(&path);
    let moves = index("moves.hor");
    let support_file = index("support.hor");
    let (prereq, other): (Vec<_>, Vec<_>) = res.errors.iter().partition(|e| e.site.file == moves);
    // Enum cases resolve, so the prerequisite moves example is error-free.
    assert!(
        prereq.is_empty(),
        "moves.hor must resolve cleanly: {:?}",
        res.errors
    );
    if c.id == "visibility" {
        assert_eq!(other.len(), 1, "{:?}", res.errors);
        let e = other[0];
        assert_eq!(
            (e.code, e.site),
            (
                c.code,
                Site {
                    file,
                    span: c.span.unwrap()
                }
            )
        );
        assert_eq!(
            e.related,
            [Site {
                file: support_file,
                span: anchor(support, c.fact("related").unwrap())
            }]
        );
        assert!(!res.file_scopes[file].get("secret").is_some());
        return ("resolve", None);
    }
    assert!(other.is_empty(), "{other:?}");
    let expected = c
        .fact("using")
        .unwrap()
        .strip_prefix("sequence:")
        .unwrap()
        .split(',')
        .collect::<Vec<_>>();
    let project = res.project.as_ref().unwrap();
    assert_eq!(project.namespaces[support_file], expected[2]);
    let root = c
        .fact("next")
        .unwrap()
        .strip_prefix("ref:")
        .unwrap()
        .split_once('.')
        .unwrap()
        .0;
    for (name, source) in [
        (expected[0], moves),
        (expected[1], moves),
        (root, support_file),
    ] {
        let slot = res.file_scopes[file].get(name).unwrap();
        assert_eq!(res.binding(slot).site.file, source);
        assert!(
            res.references
                .iter()
                .any(|r| r.site.file == file && res.target(r) == Some(slot)),
            "{name}"
        );
    }
    (
        "package",
        Some("imports linked, moves enum cases and checked member reference still required".into()),
    )
}
