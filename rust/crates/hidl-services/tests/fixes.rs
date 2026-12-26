//! What the menu of fixes offers.
use hidl_services::Analysis;

/// The titles offered for the first problem of `source`, the preferred one marked.
fn offered(source: &str) -> Vec<String> {
    let mut app = Analysis::default();
    app.set_file("main.hor", source).unwrap();
    let range = app.diagnostics("main.hor").unwrap()[0].location.range;
    let actions = app.code_actions("main.hor", range).unwrap();
    let mark = |preferred| if preferred { "*" } else { "" };
    actions
        .into_iter()
        .map(|action| format!("{}{}", mark(action.is_preferred), action.title))
        .collect()
}

#[test]
fn a_misspelled_name_is_changed_to_the_ones_next_to_it() {
    for (wrong, right) in [
        ("clmp(1.0, 0.0, 2.0)", "clamp"),
        ("prinln(\"a\")", "println"),
        ("pritnln(\"a\")", "println"),
    ] {
        let offered = offered(&format!("func go() {{ {wrong}; }}"));
        let first = offered.first().map(String::as_str);
        assert_eq!(
            first,
            Some(&*format!("*Change to `{right}`")),
            "{offered:?}"
        );
    }
    let offered = offered("func go() { zzyzx(1); }");
    assert!(offered.is_empty(), "{offered:?}");
}

#[test]
fn what_the_parser_can_put_right_is_a_fix() {
    for (path, source, expected) in [
        (
            "a.scene.hor",
            "scene 2d\nentity A {\n  position: (0, 1)\n  tags: [b]\n}\n",
            "scene 2d\nentity A {\n  position: (0, 1),\n  tags: [b]\n}\n",
        ),
        ("a.hor", "shape A { a: int }\n", "struct A { a: int }\n"),
        (
            "b.hor",
            "let a = 1\n\nlet b = 2;\n",
            "let a = 1;\n\nlet b = 2;\n",
        ),
    ] {
        let mut app = Analysis::default();
        app.set_file(path, source).unwrap();
        let found = app.diagnostics(path).unwrap();
        let actions = app.code_actions(path, found[0].location.range).unwrap();
        let edit = &actions[0].edit.changes[path][0];
        let mut lines: Vec<_> = source.lines().map(str::to_owned).collect();
        let (start, end) = (edit.range.start, edit.range.end);
        assert_eq!(start.line, end.line);
        lines[start.line].replace_range(start.character..end.character, &edit.new_text);
        assert_eq!(lines.join("\n") + "\n", expected);
    }
}

#[test]
fn a_private_member_is_made_public_where_it_stands() {
    let purse = "namespace Shop;

class Purse {
    var owner = \"Ada\";
    // How many there are.
    var coins = 0;
    var secret = 1;

public:
    func most(): int => 9;

internal:
    var last = 2;
}
";
    let with = |old: &str, new: &str| purse.replace(old, new);
    for (name, right) in [
        ("coins", with("    // How", "public:\n    // How").replace("    var secret", "private:\n    var secret")),
        ("secret", with("    var secret", "public:\n    var secret")),
    ] {
        let user = format!("namespace Shop;\nfunc f(purse: Purse) {{ println(purse.{name}); }}\n");
        let mut app = Analysis::default();
        app.set_file("project.hor", "project { name: \"Shop\", namespace: Shop, version: 1.0.0 }").unwrap();
        app.set_package_roots(&[""]).unwrap();
        app.set_file("purse.hor", purse).unwrap();
        app.set_file("user.hor", user.as_str()).unwrap();
        let found = app.diagnostics("user.hor").unwrap();
        assert!(found.len() == 1 && found[0].code == "R002", "{found:?}");
        let actions = app.code_actions("user.hor", found[0].location.range).unwrap();
        let action = actions.iter().find(|action| action.title == format!("Make '{name}' public")).unwrap();
        // It opens the class to everybody, so nobody gets it by asking for all fixes at once.
        assert!(!action.is_preferred);
        let mut edits = action.edit.changes["purse.hor"].clone();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start.line));
        let mut lines: Vec<_> = purse.lines().map(str::to_owned).collect();
        for edit in &edits {
            assert_eq!((edit.range.start, edit.range.start.character), (edit.range.end, 0));
            lines[edit.range.start.line].insert_str(0, &edit.new_text);
        }
        assert_eq!(lines.join("\n") + "\n", right);
        app.set_file("purse.hor", right).unwrap();
        assert!(app.diagnostics("user.hor").unwrap().is_empty());
    }
}

#[test]
fn a_field_that_a_project_does_not_know_gets_another_name_or_goes() {
    let project = "project {\n    name: \"Shop\",\n    namespace: Shop,\n    version: 1.0.0,\n    entyr: Shop.main,\n    workers: 4, // all\n    run: { sped: 3 },\n}\n";
    let mut app = Analysis::new();
    app.set_package_roots(&[""]).unwrap();
    app.set_file("project.hor", project).unwrap();
    app.set_file("a.hor", "namespace Shop;\nfunc main() { }\n").unwrap();
    let found = app.diagnostics("project.hor").unwrap();
    let said: Vec<_> = found.iter().map(|found| (found.code, found.message.as_str())).collect();
    assert_eq!(said, [
        ("C006", "A project has no field 'entyr'. Did you mean 'entry'?"),
        ("C006", "A project has no field 'workers'"),
        ("C006", "`run` has no field 'sped'"),
    ]);
    let after = |at: usize, title: &str| {
        let actions = app.code_actions("project.hor", found[at].location.range).unwrap();
        let titles: Vec<_> = actions.iter().map(|action| action.title.clone()).collect();
        let action = actions.into_iter().find(|action| action.title == title).unwrap_or_else(|| panic!("{titles:?}"));
        let edits = &action.edit.changes["project.hor"];
        assert_eq!(edits.len(), 1, "{edits:?}");
        let byte = |at: hidl_services::analysis::Position| {
            let line: usize = project.split_inclusive('\n').take(at.line).map(str::len).sum();
            line + at.character
        };
        let (start, end) = (byte(edits[0].range.start), byte(edits[0].range.end));
        format!("{}{}{}", &project[..start], edits[0].new_text, &project[end..])
    };
    assert_eq!(after(0, "Change to `entry`"), project.replace("entyr", "entry"));
    assert_eq!(after(0, "Remove this field"), project.replace("    entyr: Shop.main,\n", ""));
    assert_eq!(after(1, "Remove this field"), project.replace("    workers: 4, // all\n", ""));
    assert_eq!(after(2, "Remove this field"), project.replace("    run: { sped: 3 },\n", ""));
}
