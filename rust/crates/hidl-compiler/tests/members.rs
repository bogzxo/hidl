//! Members of values whose type is known. A name the type does not have is an
//! error under checked typing, because it would fault once the line runs.
use hidl_compiler::{Diagnostic, Module, Profile, compile_report, types::TypingMode};

const DECLARATIONS: &str = r#"
class Door(width: f32) {
public:
    var angle: f32 = 0.0;
    event opened(by: int);
    func open(): f32 { angle = 90.0; angle }
}
extend Door { func close(): f32 => 0.0; }
abstract class Machine { }
class Lift : Machine { public: var floor: int = 0; }
open class Vehicle { public: var speed: f32 = 0.0; func stop() { } }
class Van : Vehicle { public: var load: f32 = 0.0; }
behaviour Walker(speed: f32 = 1.0) { var steps: int = 0; event stepped(by: int); func walk() { this.steps += 1; } on fixed_tick(dt) { this.walk(); } }
enum Gear { idle, drive(speed: f32) }
struct Hit { at: vec3, force: f32 = 1.0 }
thread func work(): int => 1;
"#;

fn errors(body: &str, mode: TypingMode) -> (String, Vec<Diagnostic>) {
    let source = format!("{DECLARATIONS}\n{body}");
    let sources = [Module {
        path: "t.hor",
        source: &source,
    }];
    let output = compile_report(&sources, Profile::Release, mode);
    let errors = output.diagnostics.into_iter().filter(|d| d.severity.is_error());
    (source.clone(), errors.collect())
}

/// The message and suggestion of the only error, which is at `name`.
fn reject(ty: &str, name: &str, expression: &str) -> (String, Option<String>) {
    let body = format!("func test(it_is: {ty}) {{ {expression}; }}");
    let (source, found) = errors(&body, TypingMode::Checked);
    let [error] = &found[..] else {
        panic!("{body}\n{found:?}")
    };
    assert_eq!(error.code, "T010", "{body} {}", error.message);
    assert_eq!(error.site.span.text(&source), Some(name), "{body}");
    let loose = errors(&body, TypingMode::Loose).1;
    assert!(loose.len() <= 1, "{body} {loose:?}");
    let dynamic = body.replace(&format!("it_is: {ty}"), "it_is: dynamic");
    let dynamic = errors(&dynamic, TypingMode::Checked).1;
    // Nothing has a function `length`, so a call of it is refused for a value of any type.
    let told: &[&str] = match expression {
        "it_is.length()" => &["`length` is a number and no function. Write `it_is.length`."],
        _ => &[],
    };
    assert_eq!(dynamic.iter().map(|d| &*d.message).collect::<Vec<_>>(), told, "{body}");
    (error.message.clone(), error.suggestion.clone())
}

#[test]
fn an_unknown_member_names_the_type_and_what_to_write() {
    let cases = [
        ("list<int>", "remove_at", "it_is.remove_at(0)", Some("remove")),
        ("list<int>", "remove_at", "it_is?.remove_at(0)", Some("remove")),
        // Whatever the items are, a list has the members of a list.
        ("list<dynamic>", "remove_at", "it_is.remove_at(1)", Some("remove")),
        ("list<text>", "add", "it_is.add(\"a\")", Some("push")),
        ("list<Door>", "lenght", "it_is.lenght", Some("length")),
        ("list<int>", "contains", "it_is.contains(1)", None),
        ("list<int>", "first", "it_is.first = 1", None),
        ("text", "size", "it_is.size", Some("length")),
        ("list<int>", "len", "it_is.len", Some("length")),
        ("text", "len", "it_is.len", Some("length")),
        ("Buffer<f32>", "count", "it_is.count", Some("length")),
        ("vec3", "w", "it_is.w", None),
        ("vec2", "xz", "it_is.xz", None),
        ("vec3", "length", "it_is.length()", None),
        ("(int, text)", "z", "it_is.z", None),
        ("(int, text)", "lenght", "it_is.lenght", Some("length")),
        ("Task<int>", "cancle", "it_is.cancle()", Some("cancel")),
        ("Hit", "forse", "it_is.forse", Some("force")),
        ("Hit", "zz", "it_is.zz", None),
        ("Door", "opne", "it_is.opne()", Some("open")),
        ("Door", "angel", "it_is.angel = 4.0", Some("angle")),
        ("Gear", "speed", "it_is.speed", None),
        ("Walker", "stesp", "it_is.stesp += 1", Some("steps")),
        ("Walker", "stesp", "it_is.stesp = 1", Some("steps")),
        ("Walker", "spede", "it_is.spede", Some("speed")),
        ("Walker", "entity", "it_is.entity", None),
    ];
    for (ty, name, expression, suggestion) in cases {
        let (message, found) = reject(ty, name, expression);
        assert!(
            message.starts_with(&format!("{} has no member '{name}'.", ty.replace("Task<int>", "Task"))),
            "{message}"
        );
        assert_eq!(found.as_deref(), suggestion, "{expression}: {message}");
        if let Some(member) = suggestion {
            assert!(message.ends_with(&format!("Did you mean '{member}'?")), "{message}");
        }
    }
}

/// The game would only stop there once the line runs.
#[test]
fn what_a_value_works_out_itself_cannot_be_set() {
    for (ty, name, line, says) in [
        ("list<int>", "length", "it_is.length = 0", "'length' can only be read."),
        ("list<int>", "length", "it_is.length += 1", "'length' can only be read."),
        ("list<int>", "push", "it_is.push = 1", "'push' is a function and can't be set."),
        ("map<text, int>", "length", "it_is.length = 0", "'length' can only be read."),
        ("text", "length", "it_is.length = 3", "'length' can only be read."),
        ("Buffer<f32>", "length", "it_is.length = 3", "'length' can only be read."),
        ("int", "x", "it_is.x = 3", "int has no members, so there is no 'x' to set."),
        ("f32", "speed", "it_is.speed = 3", "f32 has no members, so there is no 'speed' to set."),
        ("bool", "x", "it_is.x += 3", "bool has no members, so there is no 'x' to set."),
    ] {
        assert_eq!(reject(ty, name, line), (says.into(), None), "{line}");
    }
}

/// What a class is made with has its name only in the class, and there without `this.`.
#[test]
fn what_a_class_is_made_with_is_no_member() {
    let (message, _) = reject("Door", "width", "it_is.width");
    let says = "Door is made with 'width' and keeps it for itself. A member with another name can show it, as in `public: let its_width = width;`.";
    assert_eq!(message, says);
    let (_, found) = errors("class Gate(width: f32) { public: func half(): f32 => this.width / 2 + width; }", TypingMode::Checked);
    let messages: Vec<_> = found.iter().map(|d| &*d.message).collect();
    assert_eq!(messages, ["Gate is made with 'width', which isn't a member of it. Write `width` without `this.`."]);
}

#[test]
fn the_message_says_what_there_is_instead() {
    for (ty, name, says) in [
        ("list<int>", "slices", "Write `core.list.slice(…)`, with the list as its first value."),
        ("list<int>", "zzz", "It has length, push, pop, insert, remove, clear, map, filter, find, any, all, sort_by, min_by, max_by and sum."),
        ("map<text, int>", "keys", "Write `core.map.keys(it_is)`."),
        ("map<text, int>", "is_empty", "Write `it_is.length == 0`."),
        ("map<text, int>", "size", "It is called 'length'."),
        ("list<int>", "contains", "`in` asks that, as in `2 in it_is`."),
        ("text", "contains", "`in` asks that, as in `\"a\" in it_is`."),
        ("list<int>", "is_empty", "Write `it_is.length == 0`."),
        ("list<int>", "first", "The first item is `it_is[0]`, and `it_is.find(x => …)` looks for one."),
        ("list<int>", "last", "The last item is `it_is[^1]`."),
        ("vec2", "z", "It has x and y."),
        ("Door", "zz", "It has angle, opened, open and close."),
        ("Van", "zz", "It has speed, stop and load."),
        ("Vehicle", "load", "It has speed and stop."),
        ("Walker", "zz", "It has speed, steps, stepped and walk."),
        ("Gear", "speed", "'match' reads what a case holds."),
    ] {
        let (message, _) = reject(ty, name, &format!("it_is.{name}"));
        assert_eq!(message, format!("{ty} has no member '{name}'. {says}"));
    }
}

/// The type also comes from a literal, a call, a field or `this`.
#[test]
fn an_inferred_type_counts() {
    for body in [
        "func test(i: int) { let open = [1, 2, 3]; open.remove_at(i); }",
        "func items(): list<int> => [1]; func test() { items().remove_at(0); }",
        "class Shelf { var open: list<int> = []; func test(i: int) { open.remove_at(i); } }",
        "class Shelf { var open: list<int> = []; func test(i: int) { this.open.remove_at(i); } }",
        "class Shelf { var open: int = 0; func test(): dynamic => this.remove_at; }",
        "func test(all: list<Hit>) { for (hit in all) { hit.remove_at; } }",
    ] {
        let (source, found) = errors(body, TypingMode::Checked);
        let [error] = &found[..] else {
            panic!("{body}\n{found:?}")
        };
        assert_eq!(error.site.span.text(&source), Some("remove_at"), "{body}");
        let strict = errors(body, TypingMode::Strict).1;
        assert!(strict.iter().any(|e| e.message == error.message), "{body}");
    }
}

/// There is one way to ask how many there are.
#[test]
fn length_has_no_brackets_and_no_function() {
    for ty in ["list<int>", "text", "Buffer<f32>", "dynamic"] {
        let found = errors(&format!("func test(it_is: {ty}) {{ let n = it_is.length(); }}"), TypingMode::Loose).1;
        assert!(found.iter().any(|e| e.message.contains("Write `it_is.length`")), "{ty} {found:?}");
    }
    let own = "class Rope { public: func length(): int => 3; }\nfunc test(it_is: dynamic): dynamic => it_is.length();";
    let found = errors(own, TypingMode::Loose).1;
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn members_that_exist_and_values_not_fully_known_are_accepted() {
    for (ty, expression) in [
        ("list<int>", "it_is.remove(0) + it_is.pop() + it_is.length"),
        ("list<int>", "it_is.clear()"),
        ("list<int>", "it_is.insert(0, 1); it_is.min_by(-it)"),
        ("map<text, int>", "it_is.length + (it_is.remove(\"a\") ?? 0)"),
        ("map<text, int>", "it_is.clear()"),
        ("list<int>", "it_is.push(1); it_is.map(it + 1).filter(it > 2)"),
        ("text", "it_is.length"),
        ("Buffer<f32>", "it_is.length"),
        ("vec4", "it_is.wzyx.xy.x + it_is.r + it_is.a"),
        ("(int, int)", "it_is.x + it_is.y + it_is.length"),
        ("Task<int>", "it_is.done; it_is.detach(); it_is.cancel(); it_is.deliver_after(2fr)"),
        ("Hit", "it_is.at.x + it_is.force"),
        ("Door", "it_is.open() + it_is.angle + it_is.close(); it_is.opened += (n: int) => {}"),
        ("Door", "it_is.angle = 1.0; it_is.angle += 2.0"),
        ("Walker", "it_is.steps += 1; it_is.walk(); it_is.speed; it_is.stepped += (n: int) => {}"),
        ("Van", "it_is.load + it_is.speed; it_is.stop()"),
        // Any key may be in an object
        ("dynamic", "it_is.anything.remove_at(1)"),
        ("list", "it_is.remove(1); it_is.push(\"a\"); it_is[0].anything"),
        ("frozen list<int>", "it_is.anything"),
    ] {
        let body = format!("func test(it_is: {ty}) {{ {expression}; }}");
        let found = errors(&body, TypingMode::Checked).1;
        assert!(found.is_empty(), "{body}\n{found:?}");
    }
    for body in [
        "func test() { let o = { a: 1 }; o.anything; let m = [1, \"a\"]; m.push(true); m[0].anything; }",
        "func test(o: dynamic) { let xs = o.items; xs.remove_at(0); xs?.first(); }",
    ] {
        let found = errors(body, TypingMode::Checked).1;
        assert!(found.is_empty(), "{body}\n{found:?}");
    }
}
