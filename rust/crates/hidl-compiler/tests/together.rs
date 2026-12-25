//! The files of a large project are looked at on all cores, those of a small one after each other. What is said about
//! them is the same.
use hidl_compiler::{Module, packages, resolve_with_effects};

const EFFECTS: &[&str] = &["spawn", "input.pressed", "pipeline"];

/// What a file of a game may have, with names from the file before it, a closure, a static member, a class that builds
/// on another one, and a few mistakes.
fn source(at: usize) -> String {
    let before = at.saturating_sub(1);
    format!(
        "namespace Big.M{at};
using Big.M{before};
public struct Item{at} {{ name: text, price: int = {at}, }}
public enum Mood{at} {{ calm, angry }}
public open class Shop{at}(owner: text) {{
    let items: list<Item{at}> = [];
public:
    static let most = {at};
    var sold: int = 0;
    func dear(limit: int): list<Item{at}> => items.filter(item => item.price > limit + sold + most);
}}
public class Market{at}(owner: text): Shop{before}(owner) {{
    secret: int = 1;
}}
public func all{at}(shop: Shop{before}): int {{
    var sum = Shop{before}.most;
    for n in 0..3 {{ let add = (by: int) => sum + by * n; sum = add(n); }}
    if input.pressed(jump) {{ spawn(nobody{at}); }}
    let hidden = shop.items;
    let m = Mood{before}.calm;
    sum + Big.M{before}.Shop{before}.most + missing
}}
let first{at} = later{at} + 1;
let later{at} = 2;
"
    )
}

/// The same with a comment behind each file, which moves nothing and makes the project a large one.
fn padded(texts: &[String]) -> Vec<String> {
    let comment = format!("// {}\n", "x".repeat(4096));
    texts.iter().map(|text| format!("{text}{comment}")).collect()
}

#[test]
fn a_large_package_is_understood_as_a_small_one() {
    let texts: Vec<String> = (0..12).map(source).collect();
    let more = padded(&texts);
    let paths: Vec<String> = (0..12).map(|at| format!("m{at}.hor")).collect();
    let resolved = |texts: &[String]| {
        let modules: Vec<_> = paths.iter().zip(texts).map(|(path, source)| Module { path, source }).collect();
        let manifest = "project { name: \"Big\", namespace: Big, version: 0.1.0, }";
        let manifest = Module { path: "big/project.hor", source: manifest };
        let input = packages::Package { manifest, modules: &modules };
        let r = packages::resolve_packages_with_effects(&[input], EFFECTS).unwrap();
        (r.errors, r.frames, r.references, r.imports, r.deferred, r.groups)
    };
    let (small, large) = (resolved(&texts), resolved(&more));
    assert!(small.0.len() > texts.len(), "{:#?}", small.0);
    assert_eq!(small, large);
}

#[test]
fn many_scripts_are_understood_as_a_few() {
    let texts: Vec<String> = (0..12).map(source).collect();
    let more = padded(&texts);
    let paths: Vec<String> = (0..12).map(|at| format!("scripts/m{at}.hor")).collect();
    let small: Vec<_> = paths.iter().zip(&texts).map(|(path, source)| Module { path, source }).collect();
    let large: Vec<_> = paths.iter().zip(&more).map(|(path, source)| Module { path, source }).collect();
    let (small, large) = (resolve_with_effects(&small, EFFECTS), resolve_with_effects(&large, EFFECTS));
    assert!(small.errors.len() > texts.len(), "{:#?}", small.errors);
    assert_eq!(small.errors, large.errors);
    assert_eq!(small.frames, large.frames);
    assert_eq!(small.references, large.references);
    assert_eq!(small.imports, large.imports);
    assert_eq!(small.deferred, large.deferred);
    assert_eq!(small.groups, large.groups);
}
