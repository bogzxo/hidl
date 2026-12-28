//! Programs with a window, whose window is a list of what is in it here and whose user is a script of the test.
use hidl_runtime::vm::Vm;
use hidl_std::ui::{self, Asked, Drawn, Host, Part, Question, Shown, Window};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const PROGRAM: &str = r#"namespace Notes;

struct Note { id: int, title: text, done: bool = false, }

class Notebook {
public:
    var notes: list<Note> = [Note { id: 1, title: "Milk" }, Note { id: 2, title: "Bread" }];
    var query: text = "";
    shown: list<Note> => this.notes.filter(n => this.query in n.title);

    func add(title: text) { this.notes.push(Note { id: this.notes.length + 1, title: title }); }
    async func clear() {
        await 1ms;
        if await ui.confirm("Delete all?", danger: true) { this.notes = []; }
    }
    func fail(at: int) { println(this.notes[at].title); }
}

func main(): int {
    let app = Notebook();
    let code = ui.run(app, layouts.main, title: "Notes", size: (500, 400));
    code * 10 + app.notes.length
}
"#;

const LAYOUT: &str = r#"layout for Notebook
stack main {
    textbox search { text: query, on_submitted: add(value) },
    for i, note in notes {
        label { text: note.title },
        toggle { state: note.done },
    },
    label count { $"{shown.length} of {notes.length}" },
    button clear { label: "Delete all", on_pressed: clear() },
    button fail { label: "Fail", on_pressed: fail(notes.length + 1) },
    button end { label: "End", on_pressed: ui.close(notes.length) },
}
"#;

/// What somebody does before a window.
enum Step {
    Press(&'static str),
    /// Changes what a part holds, the first with this name or this kind.
    Set(&'static str, usize, Value),
    Enter(&'static str, &'static str),
    Agree(bool),
    /// Everything that is written there.
    Read(&'static str),
    /// The keys of all parts next to each other are different, and the same as the last time.
    Keys,
    /// The x in the corner.
    Close,
}

enum Value {
    Text(&'static str),
    Bool(bool),
}

struct Somebody {
    steps: std::vec::IntoIter<Step>,
    window: Option<Window>,
    question: Option<Question>,
    shown: Rc<RefCell<Vec<String>>>,
    keys: Vec<String>,
    rounds: usize,
}

fn all<'a>(part: &'a Part, found: &mut Vec<&'a Part>) {
    found.push(part);
    part.children.iter().for_each(|child| all(child, found));
}

fn property<'a>(part: &'a Part, name: &str) -> &'a Shown {
    part.properties.iter().find(|(own, _)| own == name).map_or(&Shown::Null, |(_, value)| value)
}

impl Somebody {
    fn step(&mut self, vm: &mut Vm, drawn: &Drawn, step: Step) {
        let mut parts = vec![];
        all(drawn.root.as_ref().unwrap(), &mut parts);
        let named = |name: &str, nth: usize| *parts.iter().filter(|part| part.name == name || part.kind == name).nth(nth).unwrap();
        let mut call = |calls: &[(String, usize)], name: &str, args: &[hidl_runtime::Value]| {
            let (_, at) = calls.iter().find(|(own, _)| own == name).unwrap();
            let begun = hidl_cli::begin(vm, name, drawn.calls[*at].handle(), args);
            self.shown.borrow_mut().extend(begun.err());
        };
        match step {
            Step::Press(name) => call(&named(name, 0).events, "on_pressed", &[]),
            Step::Enter(name, text) => call(&named(name, 0).events, "on_submitted", &[hidl_runtime::Value::Text(text.into())]),
            Step::Set(name, nth, value) => {
                let part = named(name, nth);
                let value = match value {
                    Value::Text(text) => hidl_runtime::Value::Text(text.into()),
                    Value::Bool(is) => hidl_runtime::Value::Bool(is),
                };
                call(&part.held, &part.held[0].0, &[value]);
            }
            Step::Agree(yes) => self.question.take().expect("something was asked").agreed(yes),
            Step::Read(what) => {
                let texts = parts.iter().filter(|part| part.kind == "label").filter_map(|part| property(part, "text").text());
                assert_eq!(texts.collect::<Vec<_>>().join(", "), what);
            }
            Step::Keys => {
                let mut keys: Vec<_> = parts[0].children.iter().map(|part| part.key.clone()).collect();
                if !self.keys.is_empty() {
                    assert!(self.keys.iter().all(|key| keys.contains(key)), "{keys:?} instead of {:?}", self.keys);
                }
                self.keys = keys.clone();
                let count = keys.len();
                keys.sort();
                keys.dedup();
                assert_eq!(keys.len(), count, "{keys:?}");
            }
            Step::Close => self.window.take().unwrap().close(0),
        }
        self.shown.borrow_mut().extend(vm.unheard_failures(true));
    }
}

impl Host for Somebody {
    fn rest(&mut self, vm: &mut Vm, _: Duration) {
        self.rounds += 1;
        assert!(self.rounds < 2_000, "the program goes on for ever");
        if let Some(window) = ui::wanted() {
            assert_eq!((window.title.as_str(), window.size), ("Notes", [500.0, 400.0]));
            self.window = Some(window);
        }
        if let Some(question) = ui::asked() {
            assert!(matches!(&question.kind, Asked::Confirm { question, danger: true, .. } if question == "Delete all?"));
            self.question = Some(question);
        }
        let Some(window) = &self.window else { return };
        if let Some(code) = ui::closing(window.world) {
            window.close(code);
            return;
        }
        let drawn = ui::draw(vm, window.layout.handle(), &[]).unwrap();
        if matches!(self.steps.as_slice().first(), Some(Step::Agree(_))) && self.question.is_none() {
            return;
        }
        if let Some(step) = self.steps.next() {
            self.step(vm, &drawn, step);
        }
    }
}

/// Runs the program with somebody before it, and gives its exit code and what went wrong.
fn run(name: &str, layout: &str, steps: Vec<Step>) -> (i32, Vec<String>) {
    let folder = tempfile::Builder::new().prefix(name).tempdir().unwrap();
    let write = |file: &str, text: &str| {
        let file: PathBuf = folder.path().join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write("project.hor", "project { name: \"Notes\", namespace: Notes, version: 1.0.0, entry: Notes.main, typing: checked, }");
    write("scripts/Main.hor", PROGRAM);
    write("layouts/main.layout.hor", layout);
    let shown = Rc::new(RefCell::new(vec![]));
    let steps = steps.into_iter();
    let host = Somebody { steps, window: None, question: None, shown: shown.clone(), keys: vec![], rounds: 0 };
    ui::set_host(Some(Box::new(host)));
    let code = hidl_cli::run_cli_args(["run".into(), folder.path().as_os_str().to_owned()]);
    ui::set_host(None);
    let shown = shown.take();
    (code, shown)
}

#[test]
fn what_somebody_does_changes_the_program_and_the_window() {
    let steps = vec![
        Step::Read("Milk, Bread, 2 of 2"),
        Step::Set("search", 0, Value::Text("Mi")),
        Step::Read("Milk, Bread, 1 of 2"),
        Step::Set("toggle", 1, Value::Bool(true)),
        Step::Enter("search", "Mint"),
        Step::Read("Milk, Bread, Mint, 2 of 3"),
        Step::Press("end"),
    ];
    assert_eq!(run("changes", LAYOUT, steps), (33, vec![]));
}

#[test]
fn a_question_is_answered_while_the_window_goes_on() {
    let steps = vec![
        Step::Press("clear"),
        Step::Agree(false),
        Step::Read("Milk, Bread, 2 of 2"),
        Step::Press("clear"),
        Step::Agree(true),
        Step::Read("0 of 0"),
        Step::Close,
    ];
    assert_eq!(run("question", LAYOUT, steps), (0, vec![]));
}

#[test]
fn parts_of_a_loop_keep_their_keys() {
    let steps = vec![Step::Keys, Step::Enter("search", "Eggs"), Step::Keys, Step::Close];
    assert_eq!(run("keys", LAYOUT, steps).0, 3);
}

#[test]
fn what_fails_in_an_event_ends_that_call_alone() {
    let (code, wrong) = run("fails", LAYOUT, vec![Step::Press("fail"), Step::Press("fail"), Step::Read("Milk, Bread, 2 of 2"), Step::Close]);
    assert_eq!(code, 2);
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(wrong.iter().all(|one| one.contains("Main.hor:16:34: error[V003]") && one.contains("3")), "{wrong:?}");
}

#[test]
fn a_mistake_in_a_layout_stops_the_program_before_it_starts() {
    let layout = LAYOUT.replace("note.title", "note.titel");
    assert_eq!(run("mistake", &layout, vec![]), (1, vec![]));
}
