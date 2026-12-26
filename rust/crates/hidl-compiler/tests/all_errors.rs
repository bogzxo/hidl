//! All mistakes about types at once, as an editor shows them.
use hidl_compiler::{
    Diagnostic, Module, Profile, TypingMode, compile_report_resolved, gameplay::schema, isolation,
    resolve, resolve_with_effects, shapes, types::all_errors,
};
use std::path::Path;

/// The code of each error and the source it is about.
fn found(source: &str) -> Vec<(&str, &'static str)> {
    let modules = [Module {
        path: "t.hor",
        source,
    }];
    let res = resolve(&modules);
    assert_eq!(res.errors, [], "{source}");
    let errors = all_errors(&res, Some(TypingMode::Checked));
    let errors = errors.iter().filter(|d| d.severity.is_error());
    errors
        .map(|d| (d.site.span.text(source).unwrap(), d.code))
        .collect()
}

/// Whoever has a name wrong hears of the wrong types elsewhere as well, and nothing twice.
#[test]
fn a_name_that_nobody_knows_hides_no_other_mistake() {
    let source = "func add(a: int, b: int): int => a + b;
        func f() { let n = missing(1); let t: text = add(1, 2); add(n, missing, 3); let s: text = n; }";
    let modules = [Module {
        path: "t.hor",
        source,
    }];
    let res = resolve(&modules);
    assert_eq!(res.errors.len(), 2, "{:?}", res.errors);
    let errors = all_errors(&res, Some(TypingMode::Checked));
    let mistakes = errors.iter().filter(|d| d.severity.is_error());
    let places: Vec<_> = mistakes.map(|d| d.site.span.text(source).unwrap()).collect();
    assert_eq!(places, ["add(1, 2)", "3"], "{errors:?}");
    // The parser knows best what is wrong here.
    let source = "func f() { let t: text = 1; let a = ; }";
    let modules = [Module {
        path: "t.hor",
        source,
    }];
    assert_eq!(all_errors(&resolve(&modules), None), []);
}

/// Whoever writes a wrong value for names in brackets hears of that alone, and not of each name.
#[test]
fn names_in_brackets_with_a_mistake_hide_no_other_and_make_none() {
    let source = "func f() { let (a, b): (int, text) = 5; let c: text = b; let d: int = a; let e: int = \"e\"; }";
    let places: Vec<_> = found(source).iter().map(|(place, _)| *place).collect();
    assert_eq!(places, ["5", "\"e\""]);
}

/// A number that doesn't fit has one mistake, wherever it stands.
#[test]
fn a_fraction_for_an_int_is_told_once() {
    for source in ["func f(): int => 0.5;", "func f(): int { return 0.5; }", "let x: int = 0.5;"] {
        assert_eq!(found(source), [("0.5", "T009")], "{source}");
    }
}

/// An editor sees what stands behind an `@if` as well, whatever it is for.
#[test]
fn a_statement_behind_a_condition_is_looked_at_as_any_other() {
    let source = r#"
func main(): int {
    var sum = 1;
    @if(target.os == "web") sum += 1;
    @if(target.os == "web") sum = "a";
    @if(target.os == "web") for (i in 0..3) { let b: int = "b"; }
    @if(target.os == "web") return "c";
    return sum;
}
"#;
    let found = found(source);
    let places: Vec<_> = found.iter().map(|(place, _)| *place).collect();
    assert_eq!(places, ["\"a\"", "\"b\"", "\"c\""], "{found:?}");
}

/// The same for a statement that has a condition of its own, which counts for its body.
#[test]
fn a_question_behind_a_condition_counts() {
    let source = "func find(): int? => null;
        func f(): int { let n: int? = find(); @if(target.os == \"web\") if (n != null) { return n + 1; }
        @if(target.os == \"web\") while (n != null) { return n + 2; } return n + 3; }";
    let modules = [Module { path: "t.hor", source }];
    let errors = all_errors(&resolve(&modules), Some(TypingMode::Strict));
    let places: Vec<_> = errors.iter().map(|d| (d.code, d.site.span.start)).collect();
    assert_eq!(places, [("T016", source.find("n + 3").unwrap())], "{errors:?}");
}

#[test]
fn each_statement_with_a_mistake_is_reported() {
    let source = r#"
const START: int = "start";
let speed: int = 1.5;

class Hero {
public:
    var hp: int = "many";
    var name: text = "Ann";
    func hit(by: int) {
        let left: int = "left";
        this.hp = left - by;
        this.name = true;
    }
    func said(): text { return 5; }
}

struct Step {
    length: float = 1.0,
    func twice(): int { return "two"; }
}

func main() {
    let hero = Hero();
    hero.hp = "none";
    if (hero.hp > 1) {
        let a: bool = "yes";
    }
    for (i in 0..3) {
        let b: int = "no";
    }
    let same = () => { let c: int = "c"; };
}
"#;
    let mut found = found(source);
    found.sort();
    let mut places: Vec<_> = found.iter().map(|(place, _)| *place).collect();
    places.sort();
    let wanted = [
        "\"c\"",
        "\"left\"",
        "\"many\"",
        "\"no\"",
        "\"none\"",
        "\"start\"",
        "\"two\"",
        "\"yes\"",
        "1.5",
        "5",
        "true",
    ];
    assert_eq!(places, wanted, "{found:?}");
}

/// What only fails because something else did would hide the mistake itself.
#[test]
fn nothing_is_reported_that_only_follows_from_a_mistake() {
    let source = r#"
let limit = 1 - "a";
func size() { return limit * 2; }
func half(): int { let x: int = "b"; return x; }
func main() {
    let all: int = size();
    let some: int = half();
    let more: int = limit;
    let last: text = some;
}
"#;
    let found = found(source);
    let places: Vec<_> = found.iter().map(|(place, _)| *place).collect();
    assert_eq!(places.len(), 3, "{found:?}");
    assert!(
        places.contains(&"\"b\"") && places.contains(&"some"),
        "{found:?}"
    );
}

fn scripts(folder: &Path, into: &mut Vec<String>) {
    let mut entries: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            if name != "target" && !name.starts_with('.') {
                scripts(&path, into);
            }
        } else if name.ends_with(".hor") && name.matches('.').count() == 1 {
            into.extend(std::fs::read_to_string(&path));
        }
    }
}

/// Whether nothing is wrong but maybe a type. Mistakes in names, structs and what a thread may touch are no part
/// of what is tested here.
fn resolves(source: &str, names: &[&'static str]) -> bool {
    let modules = [Module {
        path: "t.hor",
        source,
    }];
    let res = resolve_with_effects(&modules, names);
    let mut errors = res
        .errors
        .iter()
        .chain(&shapes::analyze(&res).errors)
        .cloned()
        .collect::<Vec<_>>();
    errors.extend(isolation::check(&res));
    !res.files[0].ast.tokens.is_empty() && !errors.iter().any(|d| d.severity.is_error())
}

/// Changes some words at a time in the scripts of this repository. What the compiler says first is always among all
/// mistakes, and where it says nothing there are none.
#[test]
fn the_first_mistake_is_among_all_of_them() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap();
    let mut sources = vec![];
    scripts(root, &mut sources);
    // A build chooses what stands behind an `@if` before anything is compiled.
    let target = hidl_compiler::build::Target::default();
    let chosen = sources.into_iter().filter_map(|source| {
        let chosen = hidl_compiler::build::choose(&source, &target).ok()?;
        Some(chosen.unwrap_or(source))
    });
    let sources: Vec<_> = chosen.collect();
    let rounds: usize = std::env::var("HIDL_ROUNDS").map_or(400, |rounds| rounds.parse().unwrap());
    let mut seed = 7u64;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize % below
    };
    let words = [
        "\"a\"", "1", "1.5", "true", "null", "[1]", "x", "this", "2s", "", "return", "int", "text",
        "+", "-",
    ];
    let all_names = [false, true].map(schema::host_names);
    let starts = sources.iter().filter_map(|source| {
        let names = all_names.iter().find(|names| resolves(source, names))?;
        Some((source.clone(), *names))
    });
    let starts: Vec<_> = starts.collect();
    let (mut wrong, mut more) = (0, 0);
    for _ in 0..rounds {
        let (text, names) = &starts[random(starts.len())];
        let mut source = text.clone();
        for _ in 0..12 {
            let parsed = hidl_syntax::parse(&source, Default::default());
            let span = parsed.ast.tokens[random(parsed.ast.tokens.len())].span;
            let mut changed = source.clone();
            changed.replace_range(span.start..span.end, words[random(words.len())]);
            if resolves(&changed, names) {
                source = changed;
            }
        }
        let modules = [Module {
            path: "t.hor",
            source: &source,
        }];
        let res = resolve_with_effects(&modules, names);
        let is_error = |d: &Diagnostic| d.severity.is_error();
        let one = compile_report_resolved(&res, Profile::Debug, TypingMode::Checked).diagnostics;
        let all = all_errors(&res, Some(TypingMode::Checked));
        let all: Vec<_> = all.into_iter().filter(is_error).collect();
        match one.into_iter().find(is_error) {
            None => assert!(
                all.iter().all(|d| ["T015", "T016"].contains(&d.code)),
                "{all:#?}\n{source}"
            ),
            Some(first) => {
                wrong += 1;
                more += usize::from(all.len() > 1);
                let same = |d: &Diagnostic| (d.site, d.code) == (first.site, first.code);
                assert!(all.iter().any(same), "{first:#?}\n{all:#?}\n{source}");
            }
        }
    }
    println!(
        "{} scripts, {wrong} with a mistake, {more} with more than one",
        starts.len()
    );
    assert!(more > rounds / 20);
}
