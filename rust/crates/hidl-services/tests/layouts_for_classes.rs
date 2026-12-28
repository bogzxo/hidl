//! A layout for a class in the editor: its names are the members of the class, with their types.
use hidl_services::{
    Analysis,
    analysis::{CompletionKind, Position},
};

const PROJECT: &str = "project { name: \"Notes\", namespace: Notes, version: 1.0.0, entry: Notes.main, typing: checked, }";
const SCRIPT: &str = "namespace Notes;
struct Note { title: text, stars: int = 0 }
class Notebook {
public:
    var notes: list<Note> = [];
    var query: text = \"\";
    func add() { }
    func open(at: int) { this.query = \"\"; }
private:
    var hidden: int = 0;
}
func main(): int => ui.run(Notebook(), layouts.main, title: \"Notes\");
";
const LAYOUT: &str = "layout for Notebook
stack main {
    textbox search { text: query },
    for i, note in notes {
        button { label: note.title, on_pressed: open(i) },
    },
    button add { label: \"New\", on_pressed: add() },
}
";
const SCRIPT_PATH: &str = "scripts/Main.hor";
const LAYOUT_PATH: &str = "layouts/main.layout.hor";

fn app(layout: &str) -> Analysis {
    let mut app = Analysis::new();
    for (path, text) in [("project.hor", PROJECT), (SCRIPT_PATH, SCRIPT), (LAYOUT_PATH, layout)] {
        app.set_file(path, text).unwrap();
    }
    app.set_package_roots(&[""]).unwrap();
    app
}

/// Where the first `|` of the text is, and the text without it.
fn caret(text: &str) -> (Position, String) {
    let at = text.find('|').expect("a caret");
    let line = text[..at].matches('\n').count();
    let column = text[..at].rsplit('\n').next().unwrap().chars().count();
    (Position::new(line, column), text.replacen('|', "", 1))
}

/// All that is said about the layout, with the words it is said of.
fn said(app: &mut Analysis) -> Vec<(String, String)> {
    app.check_types();
    let text = app.text(LAYOUT_PATH).unwrap().to_owned();
    let mut found = app.diagnostics(LAYOUT_PATH).unwrap().to_vec();
    for one in app.type_mistakes(LAYOUT_PATH) {
        if found.iter().all(|known| known.location.range != one.location.range) {
            found.push(one);
        }
    }
    let words = |found: &hidl_services::analysis::Diagnostic| {
        assert_eq!(found.location.path, LAYOUT_PATH);
        let range = found.location.range;
        let line = text.lines().nth(range.start.line).unwrap();
        line[range.start.character..range.end.character].to_owned()
    };
    found.iter().map(|one| (words(one), one.message.clone())).collect()
}

fn labels(layout: &str) -> Vec<(String, Option<String>, CompletionKind)> {
    let (at, text) = caret(layout);
    let mut app = app(LAYOUT);
    app.set_file(LAYOUT_PATH, text).unwrap();
    let rows = app.completions(LAYOUT_PATH, at).unwrap();
    rows.into_iter().map(|row| (row.candidate.label, row.candidate.insert_text, row.candidate.kind)).collect()
}

#[test]
fn what_is_right_is_right_in_both_files() {
    let mut app = app(LAYOUT);
    assert_eq!(said(&mut app), []);
    assert!(app.diagnostics(SCRIPT_PATH).unwrap().is_empty(), "{:?}", app.diagnostics(SCRIPT_PATH));
    assert!(app.type_mistakes(SCRIPT_PATH).is_empty(), "{:?}", app.type_mistakes(SCRIPT_PATH));
    // Nobody sees the script that the layout stands for.
    assert_eq!(app.file_paths(), [LAYOUT_PATH, "project.hor", SCRIPT_PATH]);
}

#[test]
fn a_name_or_a_type_that_is_wrong_is_marked_where_it_stands() {
    let mut app = app(&LAYOUT.replace("text: query", "text: quary"));
    let found = said(&mut app);
    assert!(matches!(&found[..], [(words, message)] if words == "quary" && message.contains("quary")), "{found:?}");
    app.set_file(LAYOUT_PATH, LAYOUT.replace("open(i)", "open(note.title)")).unwrap();
    let found = said(&mut app);
    assert!(matches!(&found[..], [(words, _)] if words == "note.title"), "{found:?}");
    // It is gone with the next letter, before anybody has compiled anything.
    app.set_file(LAYOUT_PATH, LAYOUT).unwrap();
    assert_eq!(app.diagnostics(LAYOUT_PATH).unwrap(), []);
}

#[test]
fn a_member_that_the_class_loses_is_missing_in_the_layout() {
    let mut app = app(LAYOUT);
    app.set_file(SCRIPT_PATH, SCRIPT.replace("func add()", "func plus()")).unwrap();
    let found = said(&mut app);
    assert!(matches!(&found[..], [(words, message)] if words == "add" && message.contains("add")), "{found:?}");
}

#[test]
fn a_layout_that_goes_away_takes_its_name_with_it() {
    let mut app = app(LAYOUT);
    app.remove_file(LAYOUT_PATH).unwrap();
    assert_eq!(app.file_paths(), ["project.hor", SCRIPT_PATH]);
    let found = app.diagnostics(SCRIPT_PATH).unwrap();
    assert!(found.iter().any(|one| one.message.contains("layouts")), "{found:?}");
}

#[test]
fn the_members_of_the_class_are_offered() {
    let rows = labels(&LAYOUT.replace("text: query", "text: q|"));
    assert!(rows.iter().any(|(label, ..)| label == "query"), "{rows:?}");
    let rows = labels(&LAYOUT.replace("on_pressed: add()", "on_pressed: |"));
    let named = |name: &str| rows.iter().find(|(label, ..)| label == name).unwrap_or_else(|| panic!("{name} in {rows:?}"));
    assert_eq!(named("add").1.as_deref(), Some("add()"));
    assert_eq!(named("open").1.as_deref(), Some("open($0)"));
    assert!(rows.iter().all(|(label, ..)| !matches!(&**label, "hidden" | "scene")), "{rows:?}");
}

#[test]
fn the_variable_of_a_loop_has_the_type_of_what_is_in_the_list() {
    let rows = labels(&LAYOUT.replace("label: note.title", "label: note.|"));
    let rows: Vec<_> = rows.iter().map(|(label, ..)| &**label).collect();
    assert!(rows.contains(&"title") && rows.contains(&"stars") && !rows.contains(&"query"), "{rows:?}");
    let rows = labels(&LAYOUT.replace("label: note.title", "label: n|"));
    assert!(rows.iter().any(|(label, ..)| label == "note"), "{rows:?}");
    // Outside of the loop nobody knows it.
    let rows = labels(&LAYOUT.replace("label: \"New\"", "label: n|"));
    assert!(!rows.is_empty() && rows.iter().all(|(label, ..)| label != "note"), "{rows:?}");
}

#[test]
fn a_word_leads_to_its_declaration_and_back() {
    let app = app(LAYOUT);
    let place = |text: &str| caret(text).0;
    let there = app.goto(LAYOUT_PATH, place(&LAYOUT.replace("text: query", "text: qu|ery"))).unwrap().unwrap();
    assert_eq!((&*there.path, there.range.start), (SCRIPT_PATH, place(&SCRIPT.replace("var query", "var |query"))));
    let hover = app.hover(LAYOUT_PATH, place(&LAYOUT.replace("open(i)", "op|en(i)"))).unwrap().unwrap();
    assert!(hover.declaration.contains("open(at: int)"), "{hover:?}");
    // `layouts.main` is the layout.
    let there = app.goto(SCRIPT_PATH, place(&SCRIPT.replace("layouts.main", "layouts.ma|in"))).unwrap().unwrap();
    assert_eq!(there.path, LAYOUT_PATH);
}

#[test]
fn a_new_name_is_new_in_the_layout_too() {
    let app = app(LAYOUT);
    let found = app.references(SCRIPT_PATH, caret(&SCRIPT.replace("func add", "func a|dd")).0).unwrap();
    let paths: Vec<_> = found.iter().map(|place| (&*place.path, place.range.start.line)).collect();
    assert_eq!(paths, [(LAYOUT_PATH, 6), (SCRIPT_PATH, 6)]);
    let found = app.references(LAYOUT_PATH, caret(&LAYOUT.replace("text: query", "text: qu|ery")).0).unwrap();
    let paths: Vec<_> = found.iter().map(|place| (&*place.path, place.range.start.line)).collect();
    assert_eq!(paths, [(LAYOUT_PATH, 2), (SCRIPT_PATH, 5), (SCRIPT_PATH, 7)]);
}
