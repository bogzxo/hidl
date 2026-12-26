//! SC1/SC2/SC4: structural diff, value blame and three-way merge.
use hidl_git::{
    CommitSnapshot, Provenance, ValueChange, blame_history, diff_sources, extract_values,
    merge_three_way,
};

const BASE: &str = "struct Jab {\n    damage: Int = 10,\n    range: Int = 2\n}\n\nstruct Kick {\n    damage: Int = 20\n}\n\nlet speed = 3 + 4;\n";

#[test]
fn reformatting_and_comments_are_not_changes() {
    let reformatted = "struct Jab {\n    damage: Int = 10, // tuned\n    range: Int =   2\n}\n\nstruct Kick { damage: Int = 20 }\n\nlet speed = 3+4;\n";
    assert_eq!(diff_sources(BASE, reformatted), Vec::new());
    let split = "struct Jab {\n    damage: Int = 10,\n    range: Int = 2\n}\n\nstruct Kick {\n    damage: Int = 20\n}\n\nlet speed = 3 +\n    // still seven\n    4;\n";
    assert_eq!(diff_sources(BASE, split), Vec::new());
}

#[test]
fn value_changes_report_the_exact_path() {
    let values = extract_values(BASE);
    assert_eq!(values.get("Jab.damage").map(String::as_str), Some("10"));
    assert_eq!(values.get("Kick.damage").map(String::as_str), Some("20"));
    let edited = BASE.replace("damage: Int = 20", "damage: Int = 25");
    assert_eq!(
        diff_sources(BASE, &edited),
        vec![ValueChange::Changed {
            path: "Kick.damage".into(),
            old: "20".into(),
            new: "25".into(),
        }]
    );
}

#[test]
fn renames_keep_the_value() {
    let renamed = BASE.replace("range: Int = 2", "reach: Int = 2");
    let changes = diff_sources(BASE, &renamed);
    assert!(
        changes.contains(&ValueChange::Renamed {
            from: "Jab.range".into(),
            to: "Jab.reach".into(),
            value: "2".into(),
        }),
        "{changes:?}"
    );
}

fn snapshot(commit: &str, source: &str) -> CommitSnapshot {
    CommitSnapshot {
        commit: commit.into(),
        author: format!("author-{commit}"),
        timestamp: 0,
        summary: format!("commit {commit}"),
        source: source.into(),
    }
}

#[test]
fn blame_finds_the_commit_that_set_the_value_and_ignores_reformatting() {
    let first = BASE;
    let second = BASE.replace("damage: Int = 10", "damage: Int = 12");
    let third = second.replace("let speed = 3 + 4;", "let speed = 3+4;");
    let history = [
        snapshot("c3", &third),
        snapshot("c2", &second),
        snapshot("c1", first),
    ];
    let damage = blame_history(&history, "Jab.damage").expect("blame");
    assert_eq!(
        (damage.commit.as_str(), damage.value.as_str()),
        ("c2", "12")
    );
    assert_eq!(damage.provenance, Provenance::Direct);
    let speed = blame_history(&history, "speed").expect("blame");
    assert_eq!(speed.commit, "c1", "a reformat is not a change");
    assert!(blame_history(&history, "Nope.value").is_none());
}

#[test]
fn provenance_is_scoped_to_the_value() {
    let source = "let base = 1;\nlet shared = merge(a, b);\nlet own = 5;\n";
    let history = [snapshot("c1", source)];
    assert_eq!(
        blame_history(&history, "shared").map(|b| b.provenance),
        Some(Provenance::Merge(vec!["a".into(), "b".into()]))
    );
    assert_eq!(
        blame_history(&history, "own").map(|b| b.provenance),
        Some(Provenance::Direct),
        "a merge() in another declaration is not this value's provenance"
    );
}

#[test]
fn merge_applies_disjoint_edits_by_exact_path() {
    let ours = BASE.replace("range: Int = 2", "range: Int = 3 // ours");
    let theirs = BASE.replace("damage: Int = 20", "damage: Int = 30");
    let out = merge_three_way(BASE, &ours, &theirs);
    assert!(out.is_clean(), "{:?}", out.conflicts);
    assert!(
        out.merged.contains("damage: Int = 10"),
        "Jab.damage untouched:\n{}",
        out.merged
    );
    assert!(out.merged.contains("damage: Int = 30"), "{}", out.merged);
    assert!(
        out.merged.contains("range: Int = 3 // ours"),
        "{}",
        out.merged
    );
}

#[test]
fn merge_reports_true_conflicts_and_ignores_reformat_only_sides() {
    let ours = BASE.replace("damage: Int = 20", "damage: Int = 21");
    let theirs = BASE.replace("damage: Int = 20", "damage: Int = 22");
    let out = merge_three_way(BASE, &ours, &theirs);
    assert_eq!(out.conflicts.len(), 1);
    assert_eq!(out.conflicts[0].path, "Kick.damage");

    let reformatted = BASE.replace("3 + 4", "3+4");
    let theirs = BASE.replace("damage: Int = 10", "damage: Int = 11");
    let out = merge_three_way(BASE, &reformatted, &theirs);
    assert!(out.is_clean(), "{:?}", out.conflicts);
    assert!(
        out.merged.contains("3+4") && out.merged.contains("damage: Int = 11"),
        "{}",
        out.merged
    );
}

#[test]
fn scene_merge_preserves_named_siblings_and_applies_structural_additions() {
    let base =
        "scene 2d\nentity Root { Sprite sprite { z: 1 }, sprite.visible: true, entity Old {} }";
    let ours = base.replace("z: 1", "z: 2 /* keep */");
    let theirs = base.replace(
        "sprite.visible: true, entity Old {}",
        "sprite.visible: false, Transform pose { x: 17 }, entity New { Sprite sprite { z: 22 } }",
    );
    let outcome = merge_three_way(base, &ours, &theirs);
    assert!(outcome.is_clean(), "{:?}", outcome.conflicts);
    assert!(outcome.merged.contains("z: 2 /* keep */"));
    assert!(!outcome.merged.contains("entity Old"));
    let reparsed = hidl_syntax::parse(&outcome.merged, Default::default());
    assert!(
        reparsed.errors.is_empty(),
        "{:?}\n{}",
        reparsed.errors,
        outcome.merged
    );
    let merged = extract_values(&outcome.merged);
    assert_eq!(merged["Root.sprite.z"], "2");
    assert_eq!(merged["Root.sprite.visible"], "false");
    assert_eq!(merged["Root.pose.x"], "17");
    assert_eq!(merged["Root.New.sprite.z"], "22");
}

#[test]
fn what_is_added_to_a_scene_has_the_commas_of_its_neighbours() {
    let base = "scene 2d\nentity Hero {\n    position: (0, 0),\n    Body body {},\n}\n";
    let ours = base.replace("(0, 0)", "(1, 0)");
    let theirs = base.replace("body {}", "body {\n        mass: 2,\n    },\n    tag: player");
    let merged = merge_three_way(base, &ours, &theirs).merged;
    assert!(merged.contains("(1, 0)") && merged.contains("tag: player"));
    let parsed = hidl_syntax::parse(&merged, Default::default());
    assert!(parsed.errors.is_empty(), "{merged}");
}

#[test]
fn quotes_do_not_make_another_entity() {
    let base = "scene 2d\nentity Hero { position: (0, 0) }\nentity \"My Thing\" { position: (0, 0), tag: a }";
    // Hex writes a name with quotes only if it needs them.
    let ours = base.replace("Hero", "\"Hero\"");
    let theirs = base.replace("Hero { position: (0, 0)", "Hero { position: (3, 0)");
    let theirs = theirs.replace("tag: a", "tag: b");
    let outcome = merge_three_way(base, &ours, &theirs);
    let values = extract_values(&outcome.merged);
    assert_eq!(outcome.merged.matches("Hero").count(), 1, "{}", outcome.merged);
    assert_eq!(values["\"My Thing\".tag"], "b");
}

const CODE: &str = "func area(r: float): float { r * r * 3.14 }\nfunc main(): int => 0;\n\nclass Hero {\n    func fire(n: int): int { n + 1 }\n}\n\nbehaviour Walker {\n    on tick(dt) { let step = dt * 2.0; }\n    var health: int = 3;\n    on change health(old) { print(old - 1); }\n}\n";

fn body(path: &str) -> ValueChange {
    ValueChange::BodyChanged { path: path.into() }
}

#[test]
fn a_changed_function_body_is_reported_by_name() {
    assert!(hidl_syntax::parse(CODE, Default::default()).errors.is_empty());
    for (from, to, path) in [
        ("3.14", "3.14159", "func area"),
        ("=> 0", "=> 1", "func main"),
        ("n + 1", "n + 2", "func Hero.fire"),
        ("dt * 2.0", "dt * 3.0", "on Walker.tick"),
        ("old - 1", "old - 2", "on change Walker.health"),
    ] {
        assert_eq!(diff_sources(CODE, &CODE.replace(from, to)), [body(path)]);
    }
    let reformatted = CODE
        .replace("{ r * r * 3.14 }", "{\n    // the circle\n    r*r * 3.14\n}")
        .replace("func main(): int =>", "func main() : int  =>");
    assert_eq!(diff_sources(CODE, &reformatted), []);
}

#[test]
fn signatures_additions_removals_and_renames_of_functions_are_reported() {
    assert_eq!(
        diff_sources(CODE, &CODE.replace("area(r: float)", "area(r: int)")),
        [ValueChange::Changed {
            path: "func area".into(),
            old: "(r: float): float".into(),
            new: "(r: int): float".into(),
        }]
    );
    let longer = format!("{CODE}func helper(a: int): int {{ a }}\n");
    let helper = ("func helper".to_owned(), "(a: int): int".to_owned());
    assert_eq!(
        diff_sources(CODE, &longer),
        [ValueChange::Added {
            path: helper.0.clone(),
            value: helper.1.clone(),
        }]
    );
    assert_eq!(
        diff_sources(&longer, CODE),
        [ValueChange::Removed {
            path: helper.0,
            value: helper.1,
        }]
    );
    assert_eq!(
        diff_sources(CODE, &CODE.replace("func area", "func disc")),
        [ValueChange::Renamed {
            from: "func area".into(),
            to: "func disc".into(),
            value: "(r: float): float".into(),
        }]
    );
}

#[test]
fn project_settings_and_anything_else_never_diff_as_nothing() {
    let project = "project {\n    name: \"Game\",\n    tick_rate: 60,\n}\n";
    assert_eq!(
        diff_sources(project, &project.replace("60", "30")),
        [ValueChange::Changed {
            path: "project.tick_rate".into(),
            old: "60".into(),
            new: "30".into(),
        }]
    );
    let using = "using hor.{save};\nfunc main(): int => 0\n";
    assert_eq!(
        diff_sources(using, &using.replace("save", "load")),
        [body("source")]
    );
}
