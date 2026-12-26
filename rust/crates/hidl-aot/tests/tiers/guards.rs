//! What large projects cost, counted in allocations. Those are the same on every machine and in every profile,
//! and each time one of these paths was slow, it was slow because of them.

use crate::allocations::ALLOCATIONS;
use hidl_compiler::packages::{Linked, Package};
use hidl_compiler::{Module, shapes};
use std::collections::BTreeMap;
use std::fmt::Write;

fn allocations<T>(work: impl FnOnce() -> T) -> (u64, T) {
    let before = ALLOCATIONS.get();
    let result = work();
    (ALLOCATIONS.get() - before, result)
}

/// The Bistro has 2,660 entities. One allocation for each of them took a third of the time to open it.
#[test]
fn a_scene_is_read_into_a_few_lists() {
    let mut text = String::from("scene 3d\n");
    for i in 0..2660 {
        write!(
            text,
            "entity \"Block {i}\" {{\n  at: ({i}, 0, 3),\n  PrototypeBlock3D block {{\n    \
             size: (2, 0.5, 1),\n    material: \"slate\"\n  }}\n}}\n"
        )
        .unwrap();
    }
    let (small, tree) = allocations(|| hidl_syntax::parse_document(&text));
    let tree = tree.unwrap();
    let scene = tree.children(tree.root()).next().unwrap();
    assert_eq!(tree.children(scene).len(), 2660);
    assert!(small < 100, "{small} allocations");
    // With tokens and nodes of their own, for an editor. Only a node with more than two children has a list.
    let (large, parsed) = allocations(|| hidl_syntax::parse(&text, Default::default()));
    let nodes = parsed.ast.nodes.len() as u64;
    assert!(large < nodes / 6, "{large} allocations for {nodes} nodes");
}

/// The allocations to link a project of `count` scripts, to resolve and check one of them, and to do that for all.
fn letters(count: usize) -> [u64; 3] {
    let paths: Vec<_> = (0..count).map(|i| format!("thing_{i}.hor")).collect();
    let source = |i| {
        let next = (i + 1) % count;
        format!(
            "class Thing{i} {{\npublic:\n    var health: int = 3;\n    func meet(other: Thing{next}): int {{\n        \
             return other.health + this.health;\n    }}\n}}\nstruct Gift{i} {{\n    count: int = {i},\n    \
             next: Gift{next}? = null,\n}}\nfunc give{i}() {{ let gift: Gift{next} = {{ count: 3 }}; }}\n"
        )
    };
    let texts: Vec<_> = (0..count).map(source).collect();
    let module = |(path, source): (&'static str, &'static str)| Module { path, source };
    let manifest = module((
        "project.hor",
        "project { name: \"game\", namespace: Game, version: 1.0.0 }",
    ));
    let files = paths.iter().zip(&texts);
    let modules: Vec<_> = files.map(|(path, source)| Module { path, source }).collect();
    let parsed: BTreeMap<_, _> = modules
        .iter()
        .map(|m| (format!("game/{}", m.path), hidl_syntax::parse(m.source, Default::default())))
        .collect();
    let package = [Package { manifest, modules: &modules }];
    let (link, linked) = allocations(|| Linked::for_editor(&package, |path| parsed.get(path), &[]));
    let mut linked = linked.unwrap();
    // The first one makes what all share.
    linked.file(0);
    let mut resolve = |i| {
        let errors = shapes::analyze(linked.file(i)).errors;
        assert!(errors.is_empty(), "{errors:?}");
    };
    let one = allocations(|| resolve(count / 2)).0;
    let all = allocations(|| (0..count).for_each(&mut resolve)).0;
    [link, one, all]
}

/// With a copy of all names for each script the time after a letter grew with the square of their number.
#[test]
fn a_letter_costs_the_same_in_a_large_project() {
    let (small, large) = (letters(50), letters(400));
    assert!(large[0] < small[0] * 9, "to link {small:?}, eight times the scripts {large:?}");
    assert!(large[1] <= small[1] + 8, "for one script {small:?}, eight times the scripts {large:?}");
    assert!(large[2] < small[2] * 9, "for all {small:?}, eight times the scripts {large:?}");
}
