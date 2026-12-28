//! What stands behind a type with parts, `Stack<int>`, `list<list<int>>`, `func(int): int` or `int?`, is checked before
//! the program runs.
use hidl_compiler::{Diagnostic, Module, Profile, TypingMode, compile_report};

const TYPES: &str = "
struct Pair<A, B> { a: A, b: B }
struct Sale { item: text, price: float }
struct Holds { one: int? = null, all: list<list<int>> = [], work: func(int): int = as_it_is }
open class Stack<T> { public: var items: list<T> = []; func push(item: T) { items.push(item); } func pop(): T { return items.pop(); } }
class Counted<T>: Stack<T> { public: var count: int = 0; }
class Box<T>(start: T) { public: var value: T = start; }
enum Color { red, green }
union Opt<T> { some(value: T), none }
open class Dog { public: var name: text = \"x\"; }
class Pug: Dog { }
class Cat { public: var name: text = \"x\"; }
func first<T>(xs: list<T>): T { return xs[0]; }
func each<T, U>(xs: list<T>, f: func(T): U): list<U> { let out: list<U> = []; for (x in xs) { out.push(f(x)); } return out; }
func larger<T>(a: T, b: T): T { return a; }
func as_it_is(x: int): int { return x; }
func twice(f: func(int): int): int { return f(f(1)); }
thread func work(): int { return 1; }
struct Answer { status: int }
func take_int(x: int) { println(x); }
";

fn errors(rest: &str) -> Vec<(String, String)> {
    errors_in(rest, TypingMode::Loose)
}

fn errors_in(rest: &str, mode: TypingMode) -> Vec<(String, String)> {
    let source = format!("{TYPES}{rest}");
    let output = compile_report(
        &[Module {
            path: "t.hor",
            source: &source,
        }],
        Profile::Debug,
        mode,
    );
    let errors = output
        .diagnostics
        .into_iter()
        .filter(|d| d.severity.is_error());
    let all = errors.map(|d| {
        (
            d.site.span.text(&source).unwrap().to_owned(),
            format!("{} {}", d.code, d.message),
        )
    });
    all.collect()
}

/// The only mistake in a function is at `place` and says `says`.
fn refuses(body: &str, place: &str, says: &str) {
    let found = errors(&format!("func f() {{ {body} }}"));
    let [(at, message)] = &found[..] else {
        panic!("{body}\n{found:?}")
    };
    assert_eq!(at, place, "{body} {message}");
    assert!(message.contains(says), "{body} {message}");
}

fn takes(body: &str) {
    assert_eq!(errors(&format!("func f() {{ {body} }}")), [], "{body}");
}

const NOT_INT: &str = "T010 Expected int, found text.";
const NOT_TEXT: &str = "T010 Expected text, found int.";

#[test]
fn the_type_parameters_of_a_class() {
    refuses(
        "let s: Stack<int> = Stack(); s.push(\"three\");",
        "\"three\"",
        NOT_INT,
    );
    refuses(
        "let s: Stack<int> = Stack(); let t: text = s.pop();",
        "s.pop()",
        NOT_TEXT,
    );
    refuses(
        "let s: Counted<int> = Counted(); s.push(\"three\");",
        "\"three\"",
        NOT_INT,
    );
    refuses(
        "let s: Stack<int> = Stack(); s.items = [\"a\"];",
        "\"a\"",
        NOT_INT,
    );
    refuses(
        "let s: Stack<int> = Stack(); for (x in s.items) { let t: text = x; }",
        "x",
        NOT_TEXT,
    );
    refuses(
        "let q: Stack<int> = Stack(); let s: Stack<text> = q;",
        "q",
        "T010 Expected Stack<text>, found Stack<int>.",
    );
    refuses("let b: Box<int> = Box(\"a\");", "\"a\"", NOT_INT);
    refuses(
        "let b = Box(1); let t: text = b.value;",
        "b.value",
        NOT_TEXT,
    );
    refuses(
        "let b: Box<int> = Box(1); b.value = \"a\";",
        "\"a\"",
        NOT_INT,
    );
    takes("let s = Stack(); s.push(1); s.push(\"a\"); let t: Stack<int> = s;");
    takes("let s: Stack<dynamic> = Stack(); s.push(1); s.push(\"a\"); let b: Box<float> = Box(1);");
}

const MAY_BE_NULL: &str = "
struct Bag { items: list<int> = [], inner: Bag? = null, name: text? = null, marks: list<int>? = null, works: list<func(int): int> = [] }
class Hero { public: var bag: Bag? = null; func full(): bool { return this.bag != null && this.bag.items.length > 3; } }
func find(): int? => null;
func bag(): Bag? => null;
func add(a: int, b: int = 1): int => a + b;
";

/// Where a script uses something that may be `null` as if it were there, whatever it has to say about its types.
fn missing(body: &str) -> Vec<String> {
    let source = format!("{MAY_BE_NULL}func f() {{ {body} }}");
    let [found, checked, loose] = [TypingMode::Strict, TypingMode::Checked, TypingMode::Loose].map(|mode| errors_in(&source, mode));
    assert!(found == checked && found == loose, "{body}\n{found:?}\n{checked:?}\n{loose:?}");
    assert!(found.iter().all(|(_, message)| message.starts_with("T016 ")), "{body}\n{found:?}");
    found.into_iter().map(|(at, _)| at).collect()
}

#[test]
fn null_has_to_be_asked_for_wherever_a_value_has_to_be_there() {
    let n = "let n = find(); ";
    for (use_, at) in [
        ("let x = n + 1;", "n"),
        ("let x = 1 - n;", "n"),
        ("let p: (int, int)? = null; let (a, b) = p;", "p"),
        ("let p: list<int>? = null; let [a, b] = p;", "p"),
        ("let {items} = bag();", "bag()"),
        ("let x = -n;", "n"),
        ("let x = n < 3;", "n"),
        ("let x = 0 < n < 3;", "n"),
        ("let x: int = n;", "n"),
        ("let x = add(n);", "n"),
        ("let x = add(1, b: n);", "n"),
        ("let x = [1][n];", "n"),
        ("let x: list<int> = [1, n];", "n"),
        ("for (i in 0..n) { print(i); }", "n"),
        ("let x = sqrt(n);", "n"),
        ("let x = math.pow(n, 2);", "n"),
        ("let x = vec2(1, n);", "n"),
        ("let x: int = n ?? find();", "find()"),
        ("let x: int = 3 > 2 ? n : 1;", "n"),
        ("var x: int = 1; x = n;", "n"),
        ("var x = 1; x = n; let y = x + 1;", "x"),
        ("var x = null; let f = () => { x = 2; }; let y = x + 1;", "x"),
        ("var x = 1; x += n;", "n"),
        ("let x = Bag { items: [1] } with { items: [n] };", "n"),
        ("let b: bool? = null; if (b) { print(1); }", "b"),
        ("let b: bool? = null; while (b) { print(1); }", "b"),
        ("let b: bool? = null; let x = !b;", "b"),
        ("let b: bool? = null; let x = b && true;", "b"),
        ("let t: text? = null; let x = \"a\" + t;", "t"),
        ("let xs: list<int>? = null; let x = xs[0];", "xs"),
        ("let xs: list<int>? = null; let x = xs[0..1];", "xs"),
        ("let xs: list<int>? = null; for (x in xs) { print(x); }", "xs"),
        ("let b = bag(); let x = b.items;", "b.items"),
        ("let x = bag().items;", "bag().items"),
        ("let b = bag(); let c = b with { items: [] };", "b"),
        ("let h = Hero(); let x = h.bag.items;", "h.bag.items"),
        // What isn't there can't be taken out or found.
        ("let m: map<text, int> = {}; let x: int = m.remove(\"a\");", "m.remove(\"a\")"),
        ("let m: map<text, int> = {}; let x = m.remove(\"a\") + 1;", "m.remove(\"a\")"),
        ("let xs = [1]; let x: int = xs.find(y => y > 1);", "xs.find(y => y > 1)"),
        // A map may have nothing for a key.
        ("let m: map<text, int> = {}; let x: int = m[\"a\"];", "m[\"a\"]"),
        ("let m: map<text, int> = {}; let x = m[\"a\"] + 1;", "m[\"a\"]"),
        ("let m: map<text, int> = {}; m[\"a\"] += 1;", "m[\"a\"]"),
        ("let m: map<text, Bag> = {}; let x = m[\"a\"].items;", "m[\"a\"].items"),
        ("let m: map<text, list<int>> = {}; let x = m[\"a\"][0];", "m[\"a\"]"),
        ("let m: map<text, map<text, int>> = {}; m[\"a\"][\"b\"] = 1;", "m[\"a\"]"),
        ("let m: map<text, list<int>> = {}; for x in m[\"a\"] { print(x); }", "m[\"a\"]"),
        ("let m: map<text, int> = {}; let k = \"a\"; let x = add(m[k]);", "m[k]"),
    ] {
        assert_eq!(missing(&format!("{n}{use_}")), [at], "{use_}");
    }
    let results = |function: &str| errors_in(&format!("{MAY_BE_NULL}{function}"), TypingMode::Strict);
    let [(at, message)] = &results("func g(): int { let n = find(); return n; }")[..] else { panic!() };
    assert_eq!(at, "n");
    assert_eq!(message, "T016 'n' can be null. Check `if n != null` first, or use `n ?? 0`.");
    assert_eq!(results("func g(): int => find();").len(), 1);
    assert_eq!(results("func g(): int? => find();"), []);
}

#[test]
fn a_value_behind_an_arrow_has_its_type_without_a_word_for_it() {
    let types = "struct Field { width: int = 2, area => 3; name => \"field\"; }
        class Shop { public: var items: list<int> = []; count => items.length; }
        func half(n: int) => n / 2;
        func found(n: int) => n > 3 ? n : null;
        open class Shape { public: open sides => 3; }
        class Round: Shape { public: override sides => \"none\"; } ";
    let said = |body: &str| errors(&format!("{types} func f() {{ {body} }}"));
    for (wrong, at, message) in [
        ("let t: text = Field { }.area;", "Field { }.area", NOT_TEXT),
        ("let n: int = Field { }.name;", "Field { }.name", NOT_INT),
        ("let t: text = Shop().count;", "Shop().count", NOT_TEXT),
        ("let t: text = half(3);", "half(3)", NOT_TEXT),
        ("let n = found(1) + 1;", "found(1)", "T016 This value can be null."),
    ] {
        let found = said(wrong);
        assert!(matches!(&found[..], [(place, text)] if place == at && text.contains(message)), "{wrong} {found:?}");
    }
    for fine in ["let n: float = half(3);", "let n: int = found(1) ?? 0;", "let s: Shape = Round(); let t: text = s.sides;"] {
        assert_eq!(said(fine), [], "{fine}");
    }
}

/// Each of these was only told when it ran.
#[test]
fn a_loop_goes_over_something_with_items_and_a_place_is_not_below_0() {
    let start = "let items: list<int> = [1, 2]; let name = \"Ada\"; let count = 3; let any: dynamic = 3;";
    let said = |body: &str| errors(&format!("func f() {{ {start} {body} }}"));
    let loops = |ty: &str, more: &str| format!("T010 A loop requires a list, a map, text or a range, got {ty}.{more}");
    let back = |n: u32| format!("T010 An index can't be negative. Use `[^{n}]` to count from the end.");
    for (wrong, at, message) in [
        ("for i in count { }", "count", loops("int", " Use `for i in 0..count` to count.")),
        ("for i in items.length { }", "items.length", loops("int", " Use `for i in 0..items.length` to count.")),
        ("for i in 3.5 { }", "3.5", loops("float", "")),
        ("for i in true { }", "true", loops("bool", "")),
        ("for i in vec3(1, 2, 3) { }", "vec3(1, 2, 3)", loops("vec3", "")),
        ("println(items[-1]);", "-1", back(1)),
        ("println(name[-2]);", "-2", back(2)),
        ("items[-1] = 4;", "-1", back(1)),
        ("items[-1] += 4;", "-1", back(1)),
        ("println(items[-2..]);", "-2", back(2)),
        ("println(items[0..-1]);", "-1", back(1)),
    ] {
        assert_eq!(said(wrong), [(at.to_owned(), message)], "{wrong}");
    }
    for fine in [
        "for i in 0..count { }",
        "for i in items { } for k, v in { a: 1 } { } for c in name { } for i in any { }",
        "println(items[^1]); println(items[^2..]); println(name[..^1]); items[^1] = 3;",
        "println(items[count - 1]); println(items[-0]); println(any[-1]);",
    ] {
        assert_eq!(said(fine), [], "{fine}");
    }
}

#[test]
fn a_condition_that_is_a_list_or_a_number_says_how_to_ask() {
    let said = |body: &str| errors_in(&format!("func f(items: list<int>, name: text, count: int) {{ {body} }}"), TypingMode::Checked);
    for (wrong, message) in [
        ("if items { }", "Expected bool, found list<int>. Use `items.length > 0` to check that it isn't empty."),
        ("if !name { }", "Expected bool, found text. Use `name.length > 0` to check that it isn't empty."),
        ("while count { }", "Expected bool, found int. Use `count != 0` to check for a number other than 0."),
        ("if count + 1 { }", "Expected bool, found int."),
    ] {
        let found = said(wrong);
        assert!(matches!(&found[..], [(_, text)] if *text == format!("T010 {message}")), "{wrong} {found:?}");
    }
}

#[test]
fn the_struct_in_front_of_with_is_known_where_it_may_be_missing() {
    let types = "struct Row { n: int = 0 } func found(rows: list<Row>): Row? => rows.find(row => row.n > 0);";
    let said = |body: &str| errors(&format!("{types} func f() {{ {body} }}"));
    for fine in [
        "let rows: map<text, Row> = {}; let old = rows[\"x\"] ?? Row { n: 1 }; let x: Row = old with { n: 2 };",
        "let rows: map<text, Row> = {}; let x = (rows[\"x\"] ?? Row { n: 1 }) with { n: 2 };",
        "let x = (found([]) ?? Row { }) with { n: 2 };",
        "let x = [Row { }].pop() with { n: 2 };",
    ] {
        assert_eq!(said(fine), [], "{fine}");
    }
    let unknown = said("let old: dynamic = Row { }; let x = old with { n: 2 };");
    let message = "T010 The struct before `with` must have a known type. Use `(old as Row) with { … }`.";
    assert_eq!(unknown, [("old".to_owned(), message.to_owned())]);
}

#[test]
fn what_was_asked_for_can_be_used() {
    for fine in [
        "let n = find(); if (n != null) { let x: int = n + 1; }",
        "let n = find(); if (n == null) return; let x: int = n;",
        "let p: (int, text)? = null; if p != null { let (a, b) = p; let x: int = a; let y: text = b; }",
        "let b = bag(); if b == null { return; } let {items} = b; let x: list<int> = items;",
        "let n = find(); let x = n != null ? n + 1 : 0;",
        "let n = find(); let x = n != null && n > 3;",
        "let n = find() ?? 0; let x: int = n + 1;",
        "let n: int? = 3; let x = n + 1;",
        "var n = find(); if (n == null) { n = 3; } let x: int = n;",
        "var n: int? = null; n = add(1); let x = n + 1;",
        "var n = null; n = add(1); let x = n + 1;",
        "var n: dynamic = 1; n = \"a\"; n = 2; let x = n + 1;",
        "var best = null; for (x in [1, 2]) { if (best == null || x > best) { best = x; } }",
        "var n = find(); while (n != null) { print(n + 1); n = find(); }",
        "let n = find(); print(n); let x = $\"{n}\"; let y = n == 3; let z: int? = n; let l = [n];",
        "let n = find(); let x = match n { null => 0, _ => n + 1 };",
        "let n = find(); let x: int = match n { 1, 2 => n + 1, _ => 0 };",
        "let xs: list<int?> = [1, null]; for (x in xs) { if (x == null) continue; print(x + 1); }",
        "let b = bag(); if (b?.inner != null) { print(b.inner.items); }",
        "let h = Hero(); if (h.bag != null) { print(h.bag.items[0]); }",
        "let h = Hero(); h.bag = Bag { }; print(h.bag.items);",
        "let b = bag(); let x = b?.items.length; let y = b?.items[0]; let z = b?.items[0..1]; print(x);",
        "let b = bag(); let x: int = b?.items.length ?? 0; let y: list<int> = b?.items[0..1] ?? [];",
        "let d: dynamic = null; let x: int = d; let y = d + 1;",
        "var n: int? = null; let d: dynamic = 1; n = d; let x = n + 1;",
        "let b = bag(); let x: int = b?.works[0](1) ?? 0; if (b != null) { let y: int = b.works[0](1); }",
        "let b = bag(); print(b?.inner?.items); print(b?.marks?.length);",
        "let b = bag(); if (b?.inner != null) { print(b?.inner.items); }",
        "let n = find(); let k = 1; let x: int = match k { 1 when n != null => n + 1, _ => 0 };",
        "let m: map<text, int> = {}; let x: int = m[\"a\"] ?? 0; let y: int? = m[\"a\"]; print(m[\"a\"]);",
        "let m: map<text, int> = {}; m[\"a\"] = 1; let x = m[\"a\"] + 1; m[\"a\"] += 1;",
        "let m: map<text, int> = {}; if m[\"a\"] != null { let x: int = m[\"a\"]; }",
        "let m: map<text, int> = {}; for k in [\"a\", \"b\"] { m[k] = (m[k] ?? 0) + 1; print(m[k] + 1); }",
        "let m: map<text, int> = {}; for k in [\"a\", \"b\"] { if k in m { m[k] += 1; } else { m[k] = 1; } }",
        "let m: map<text, int> = {}; if !(\"a\" in m) { return; } let x: int = m[\"a\"];",
        "let m: map<text, Bag> = {}; if m[\"a\"] == null { m[\"a\"] = Bag { }; } m[\"a\"].items.push(1);",
        "let m: map<text, Bag> = {}; let x = m[\"a\"]?.items.length ?? 0; for k, bag in m { print(bag.items); }",
        "let xs: list<int?> = [1, null]; let i = 0; if xs[i] != null { print(xs[i] + 1); }",
    ] {
        assert_eq!(missing(fine), [""; 0], "{fine}");
    }
    for (gone, at) in [
        ("var n = find(); if (n != null) { n = find(); print(n + 1); }", "n"),
        ("let h = Hero(); if (h.bag != null) { h.bag = null; print(h.bag.items); }", "h.bag.items"),
        ("var h = Hero(); if (h.bag != null) { h = Hero(); print(h.bag.items); }", "h.bag.items"),
        ("var n: int? = 3; for (i in 0..2) { print(n + 1); n = find(); }", "n"),
        ("let n = find(); if (n != null) { let n = find(); print(n + 1); }", "n"),
        ("let b = bag(); print((b?.items).length);", "(b?.items).length"),
        ("let n = find(); let x: int = match n { 1 => 0, null, 2 => n + 1, _ => 0 };", "n"),
        ("let n = find(); let x: int = match n { 1 => 0, _ => n + 1 };", "n"),
        ("let n = find(); let k = 1; let x: int = match k { 1 when n != null => 1, _ => n + 1 };", "n"),
        ("let b = bag(); print(b?.inner.items);", "b?.inner.items"),
        ("let b = bag(); if (b != null) { print(b?.inner.items); }", "b?.inner.items"),
        ("let b = bag(); let x: int = b?.works[0](1);", "b?.works[0](1)"),
        ("let b = bag(); print(b?.marks[0]);", "b?.marks"),
        ("let b = bag(); print(b?.marks[0..1]);", "b?.marks"),
        // The key means another item, or the item is gone.
        ("let m: map<text, int> = {}; var k = \"a\"; if k in m { k = \"b\"; print(m[k] + 1); }", "m[k]"),
        ("let xs: list<int?> = [1, null]; var i = 0; if xs[i] != null { i += 1; print(xs[i] + 1); }", "xs[i]"),
        ("let xs: list<int?> = [1, null]; var i = 0; if xs[i] == null { return; } while i < 2 { print(xs[i] + 1); i += 1; }", "xs[i]"),
        ("let m: map<text, int> = {}; m[\"a\"] = 1; m.remove(\"a\"); print(m[\"a\"] + 1);", "m[\"a\"]"),
        ("let m: map<text, int> = {}; m[\"a\"] = 1; for i in 0..2 { print(m[\"a\"] + 1); m.clear(); }", "m[\"a\"]"),
        ("let m: map<text, int?> = {}; let (j, k) = (\"a\", \"b\"); m[k] = 1; m[j] = null; print(m[k] + 1);", "m[k]"),
        ("let m: map<text, int?> = {}; if \"a\" in m { print(m[\"a\"] + 1); }", "m[\"a\"]"),
        ("var m: map<text, int> = {}; m[\"a\"] = 1; m = {}; print(m[\"a\"] + 1);", "m[\"a\"]"),
        ("let m: map<text, int> = {}; if \"a\" in m { print(m[\"b\"] + 1); }", "m[\"b\"]"),
    ] {
        assert_eq!(missing(gone), [at], "{gone}");
    }
}

#[test]
fn a_match_has_an_arm_for_null() {
    let said = |body: &str| errors(&format!("{MAY_BE_NULL}func f() {{ {body} }}"));
    let left_out = "T006 No arm for `null`. It must return int. Add `null => …`.";
    for lacks in [
        "let w: Color? = null; let x: int = match w { red => 1, green => 2 };",
        "let b: bool? = null; let x: int = match b { true => 1, false => 2 };",
    ] {
        assert_eq!(said(lacks), [("match".to_owned(), left_out.to_owned())], "{lacks}");
    }
    for fine in [
        "let w: Color? = null; let x: int = match w { red => 1, green => 2, null => 3 };",
        "let w: Color? = null; let x: int = match w { red => 1, _ => 2 };",
        "let w: Color? = null; if (w == null) return; let x: int = match w { red => 1, green => 2 };",
        "let w: Color? = null; let x: int? = match w { red => 1, green => 2 };",
        "let w: Color = Color.red; let x: int = match w { red => 1, green => 2 };",
        "let w: Color? = null; match w { red => print(1), green => print(2) };",
    ] {
        assert_eq!(said(fine), [], "{fine}");
    }
}

#[test]
fn what_stands_in_square_brackets() {
    refuses("let xs = [1]; let x = xs[\"a\"];", "\"a\"", NOT_INT);
    refuses("let xs = [1]; xs[Color.red] = 2;", "Color.red", "T010 Expected int, found Color.");
    refuses("let m: map<text, int> = {}; let x = m[1];", "1", NOT_TEXT);
    refuses("let m: map<text, int> = {}; m[1] = 2;", "1", NOT_TEXT);
    refuses("let t = \"abc\"; let x = t[\"a\"];", "\"a\"", NOT_INT);
    refuses("var t = \"abc\"; t[0] = \"x\";", "t[0]", "T010 Texts are immutable. Assign a new text.");
    refuses("var v = vec2(1, 2); v[1] = 3;", "v[1]", "T010 The components of a vec2 have names: `v.y`.");
    refuses("let v = vec2(1, 2); let i = 1; let x = v[i];", "v[i]", "T010 The components of a vec2 have names: x, y.");
    refuses("let q = quat(0, 0, 0, 1); let x = q[3];", "q[3]", "T010 The components of a quat have names: `q.w`.");
    refuses("let q = mat4.identity; f2(q); } func f2(m: mat4) { let x = m[0];", "m[0]", "T010 A mat4 has no accessible components. Use `transform_point`");
    takes("let q = quat(0, 0, 0, 1); let w = q * q; let p: vec3 = q * vec3(1, 0, 0); let x: float = q.x; let e = q.euler;");
    takes("var v = vec2(1, 2); v.x = 3; v.y += 1; let w = v + vec2(1, 1); let same = v == w; let xs = [v, w];");
    takes("var v = vec2(1, 2); v = v * 2; v = (3, 4);");
    takes("let xs = [1]; xs[0] = xs[0] + 1; let m: map<text, int> = {}; m[\"a\"] = 1; let x = m[\"a\"];");
    takes("let t = \"abc\"; let x = t[0]; let d: dynamic = 1; let xs = [1]; let y = xs[d];");
    takes("let o: dynamic = 1; let x = o[0]; let y = o[\"a\"]; let q = (1, 2); let z = q[1];");
}

#[test]
fn the_type_parameters_of_structs_unions_and_functions() {
    refuses(
        "let p: Pair<int, text> = { a: \"x\", b: \"y\" };",
        "\"x\"",
        NOT_INT,
    );
    refuses(
        "let p: Pair<int, text> = Pair { a: 1, b: 2 };",
        "2",
        NOT_TEXT,
    );
    refuses(
        "let p: Pair<int, text> = { a: 1, b: \"y\" }; let q = p with { a: \"n\" };",
        "\"n\"",
        NOT_INT,
    );
    refuses(
        "let p: Pair<int, text> = { a: 1, b: \"y\" }; let t: text = p.a;",
        "p.a",
        NOT_TEXT,
    );
    refuses("let o: Opt<int> = Opt.some(\"a\");", "\"a\"", NOT_INT);
    refuses("let t: text = first([1, 2]);", "first([1, 2])", NOT_TEXT);
    refuses(
        "let t: int = first(3);",
        "3",
        "T010 Expected list<dynamic>, found int.",
    );
    refuses(
        "let t: list<text> = each([1], x => x + 1);",
        "each([1], x => x + 1)",
        "T010 Expected list<text>, found list<int>.",
    );
    takes(
        "let t: list<text> = each([1], x => $\"{x}\"); let a: float = larger(1, 2.5); let b = larger(1, \"a\");",
    );
    takes(
        "let p = Pair { a: 1, b: null }; let q: Pair<int, text?> = p; let o: Opt<int> = Opt.none;",
    );
}

#[test]
fn lists_and_maps_in_one_another() {
    refuses("let xs: list<list<int>> = [[\"a\"]];", "\"a\"", NOT_INT);
    refuses(
        "let xs: list<list<int>> = []; xs.push([\"a\"]);",
        "\"a\"",
        NOT_INT,
    );
    refuses(
        "let xs: list<list<int>> = []; xs.push(\"a\");",
        "\"a\"",
        "T010 Expected list<int>, found text.",
    );
    refuses(
        "let xs: list<list<int>> = [[1]]; let t: text = xs[0][0];",
        "xs[0][0]",
        NOT_TEXT,
    );
    refuses(
        "let xs: list<list<int>> = [[1]]; xs[0][0] = \"a\";",
        "\"a\"",
        NOT_INT,
    );
    refuses(
        "let m: map<text, list<int>> = {}; m[\"a\"] = \"b\";",
        "\"b\"",
        "T010 Expected list<int>, found text.",
    );
    refuses(
        "let m: map<text, int> = { \"a\": 1 }; for (k, v in m) { let t: text = v; }",
        "v",
        NOT_TEXT,
    );
    refuses(
        "let m: list<(int, text)> = []; m.push((1, 2));",
        "2",
        NOT_TEXT,
    );
    refuses(
        "let m: list<Dog> = []; m.push(Cat());",
        "Cat()",
        "T010 Expected Dog, found Cat.",
    );
    refuses(
        "let m: list<Color> = []; m.push(3);",
        "3",
        "T010 Expected Color, found int.",
    );
    refuses(
        "let m: list<vec2> = []; m.push(3);",
        "3",
        "T010 Expected vec2, found int.",
    );
    takes(
        "let m: list<Dog> = []; m.push(Pug()); let v: list<vec2> = []; v.push((1, 2)); let xs = []; xs.push(1); xs.push(\"a\");",
    );
}

#[test]
fn the_names_of_a_loop() {
    refuses("for i in 0..3 { let t: text = i; }", "i", NOT_TEXT);
    refuses(
        "let xs = [\"a\"]; for i, x in xs { let t: text = i; }",
        "i",
        NOT_TEXT,
    );
    refuses(
        "let xs: list<(text, int)> = []; for (a, b) in xs { let t: text = b; }",
        "b",
        NOT_TEXT,
    );
    refuses(
        "let xs: list<(text, int)> = []; for i, (a, b) in xs { let n: int = a; }",
        "a",
        NOT_INT,
    );
    refuses(
        "let xs: list<(text, int)> = []; for (a, b, c) in xs { }",
        "(a, b, c)",
        "T010 3 names in parentheses, but each item has 2 parts.",
    );
    refuses(
        "let xs: list<int> = []; for i, (a, b) in xs { }",
        "i, (a, b)",
        "T010 2 names in parentheses, but each item is a single int.",
    );
    takes("let xs: list<(text, int)> = []; for (a, b) in xs { let t: text = a; let n: int = b; }");
    takes(
        "let xs: list<vec2> = []; for (x, y) in xs { } let all: dynamic = []; for (x, y) in all { }",
    );
}

#[test]
fn what_a_list_finds_and_sorts() {
    refuses(
        "let xs = [1, 2]; let t: text = xs.any(x => x > 1);",
        "xs.any(x => x > 1)",
        "T010 Expected text, found bool.",
    );
    refuses(
        "let xs: list<Sale> = []; let n: int = xs.sort_by(x => x.price)[0].item;",
        "xs.sort_by(x => x.price)[0].item",
        NOT_INT,
    );
    refuses(
        "let xs: list<int> = []; let t: text = xs.find(x => x > 1) ?? \"\";",
        "xs.find(x => x > 1)",
        "T010 Expected text, found int?.",
    );
    takes(
        "let xs: list<Sale> = []; let one: Sale? = xs.find(x => x.price > 1); let all: list<Sale> = xs.sort_by(x => x.item);",
    );
}

#[test]
fn how_many_values_a_call_gives() {
    for (body, place, says) in [
        (
            "println(1, 2);",
            "2",
            "`println` expects 1 value, got 2. To print several values, use `$\"{a} {b}\"`.",
        ),
        (
            "println();",
            "println()",
            "`println` expects 1 value, got 0.",
        ),
        (
            "let s = core.text.split(\"a\");",
            "core.text.split(\"a\")",
            "`core.text.split` expects 2 values, got 1.",
        ),
        (
            "let s = core.text.pad_end(\"a\");",
            "core.text.pad_end(\"a\")",
            "expects 2 to 3 values, got 1.",
        ),
        (
            "let s = Opt.some();",
            "Opt.some()",
            "Missing argument for 'value' of 'some'. Signature: `some(value: T)`.",
        ),
        (
            "let b = Box();",
            "Box()",
            "Missing argument for 'start' of 'Box'. Signature: `Box(start: T)`.",
        ),
        (
            "let b: Box<int> = Box(1, 2);",
            "2",
            "`Box(start: T)` expects 1 value, got 2.",
        ),
        (
            "let s: Stack<int> = Stack(); s.push();",
            "s.push()",
            "Missing argument for 'item' of 'push'. Signature: `push(item: T)`.",
        ),
        (
            "let s: Stack<int> = Stack(); s.pop(1);",
            "1",
            "`pop()` expects no value, got 1.",
        ),
        (
            "let s: list<int> = []; s.push(1, 2);",
            "2",
            "`push` expects 1 value, got 2.",
        ),
        (
            "let s: list<int> = []; s.pop(1);",
            "1",
            "`pop` expects no value, got 1.",
        ),
        (
            "let s: list<int> = []; s.push();",
            "s.push()",
            "`push` expects 1 value, got 0.",
        ),
        (
            "let s: list<int> = []; s.clear(1);",
            "1",
            "`clear` expects no value, got 1.",
        ),
        (
            "let s: map<text, int> = {}; s.clear(1);",
            "1",
            "`clear` expects no value, got 1.",
        ),
        (
            "let s: list<int> = []; s.insert(0);",
            "s.insert(0)",
            "`insert` expects 2 values, got 1.",
        ),
        (
            "let s: list<int> = []; s.insert(0, \"a\");",
            "\"a\"",
            "Expected int, found text.",
        ),
        (
            "let s: map<text, int> = {}; s.remove(1);",
            "1",
            "Expected text, found int.",
        ),
        (
            "let s: list<int> = []; let same = s == [1, 2];",
            "[1, 2]",
            "`==` compares a list by identity and this one is new, so the result is always false. Use `core.list.equal(s, [1, 2])`.",
        ),
        (
            "let s: map<text, int> = {}; let same = s != { \"a\": 1 };",
            "{ \"a\": 1 }",
            "so the result is always true. Use `!core.map.equal(s, { \"a\": 1 })`.",
        ),
        (
            "let s: list<int> = []; let some = s != [];",
            "[]",
            "Use `s.length > 0`.",
        ),
        (
            "let s: list<int> = []; s.remove();",
            "s.remove()",
            "`remove` expects 1 value, got 0.",
        ),
        (
            "let s: list<int> = []; s.remove(\"a\");",
            "\"a\"",
            "Expected int, found text.",
        ),
    ] {
        refuses(body, place, says);
    }
    // Every one of them is said at once.
    let found = errors("func f() { twice(); println(1, 2); let n: int = larger(1); }");
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn what_a_case_holds() {
    refuses(
        "let o: Opt<int> = Opt.none; match o { some(v) => { let t: text = v; }, none => { } }",
        "v",
        NOT_TEXT,
    );
    takes("let o: Opt<int> = Opt.none; let n: int = match o { some(v) => v, none => 0 };");
    refuses(
        "let c = Color.red; let n: int = match c { red, green => \"a\" };",
        "\"a\"",
        NOT_INT,
    );
}

#[test]
fn what_may_be_null() {
    refuses(
        "var x: int? = null; x = \"a\";",
        "\"a\"",
        "T010 Expected int?, found text.",
    );
    refuses("let x: text? = 3;", "3", "T010 Expected text?, found int.");
    refuses("let x: vec2? = 3;", "3", "T010 Expected vec2?, found int.");
    refuses("let x: Sale? = 3;", "3", "T010 Expected Sale?, found int.");
    refuses("let x: list<int>? = [\"a\"];", "\"a\"", NOT_INT);
    refuses(
        "let x: int? = true ? \"a\" : null;",
        "\"a\"",
        "T010 Expected int?, found text.",
    );
    takes(
        "var x: int? = null; x = 4; let y: int = x ?? 3; let z: float? = x; let v: vec2? = (1, 2);",
    );
}

#[test]
fn functions_and_tasks() {
    refuses("twice(x => \"a\");", "\"a\"", NOT_INT);
    refuses("twice(3);", "3", "T010 Expected func(int): int, found int.");
    refuses(
        "twice((a, b) => 1);",
        "(a, b) => 1",
        "T010 Expected func(int): int, found func(int, dynamic): int.",
    );
    refuses(
        "var f: func(int): int = x => x; f = \"a\";",
        "\"a\"",
        "T010 Expected func(int): int, found text.",
    );
    refuses(
        "let f: func(int): int = x => x; f(\"a\");",
        "\"a\"",
        NOT_INT,
    );
    refuses(
        "let f: func(int): int = x => x; f(1, 2);",
        "1",
        "T010 func(int): int expects 1 value, got 2.",
    );
    refuses(
        "let f: func(int): int = x => x; let t: text = f(1);",
        "f(1)",
        NOT_TEXT,
    );
    refuses(
        "let f: func(int): int = (x) => { if x > 1 { return \"a\"; } return x; };",
        "\"a\"",
        NOT_INT,
    );
    refuses("let t: text = await work();", "await work()", NOT_TEXT);
    takes("let task: Task<int>? = work(); let n: int? = await task;");
    takes_all("func start(): Task<int>? { return null; }", "let n: int? = await start();");
    refuses("let task: Task<int>? = work(); let t: text? = await task;", "await task", "text?");
    refuses("let slow: func(): int = () => { await 1fr; return 1; }; let t: text = await slow();", "await slow()", NOT_TEXT);
    refuses(
        "let t: int = work();",
        "work()",
        "T010 Expected int, found Task<int>. Add `await` before it.",
    );
    refuses(
        "let h = Holds { work: 3 };",
        "3",
        "T010 Expected func(int): int, found int.",
    );
    takes(
        "let f: func(int): float = x => x; let g: func() = () => 3; let h: func(int): dynamic = x => \"a\"; twice(x => x + 1);",
    );
}

#[test]
fn what_the_library_gives_keeps_the_type_of_the_items() {
    refuses(
        "let xs: list<int> = [3, 1]; let first: text = core.list.sort(xs)[0];",
        "core.list.sort(xs)[0]",
        "found int",
    );
    refuses(
        "let words = core.text.split(\"a b\", \" \"); let n: int = words[0];",
        "words[0]",
        "found text",
    );
    refuses(
        "let ages: map<text, int> = { \"Ann\": 3 }; for age in core.map.values(ages) { let t: text = age; }",
        "age",
        "found int",
    );
    refuses(
        "let xs: list<float> = [1.5]; let t: text = random.pick(xs);",
        "random.pick(xs)",
        "found float",
    );
    refuses(
        "let line: int = read_line();",
        "read_line()",
        "found text?",
    );
    let sound = errors(
        "func f() { let xs: list<int> = [3, 1]; let n: int = core.list.reverse(xs)[0]; let t = read_line() ?? \"\"; let u: text = t; }",
    );
    assert!(sound.is_empty(), "{sound:?}");
}

/// `sum` gives what the list holds, and the two functions of the library that went are answered with what is there now.
#[test]
fn a_list_adds_its_numbers() {
    takes("let n: int = [1, 2].sum(); let xs: list<f32> = [1.5]; let x: f32 = xs.sum(); let ys: list<float> = []; let y: float = ys.sum();");
    refuses("let t: text = [1, 2].sum();", "[1, 2].sum()", NOT_TEXT);
    refuses("let t = [\"a\"].sum();", "[\"a\"].sum", "T010 `sum` requires a list of numbers, got a list of text.");
    refuses("let n = [1, 2].sum(3);", "3", "no value");
    refuses("let n = core.list.sum([1, 2]);", "core.list.sum", "P007 Use the function of the list, for example `numbers.sum()`");
    refuses("let t = core.text.fixed(2.5, 2);", "fixed", "P007 Use 'to_fixed' instead of 'fixed'");
}

/// The fields of what the library gives have a type as well, so what they are asked for is known.
#[test]
fn the_fields_of_the_library_have_no_other_members() {
    let caught = |asks: &str| format!("try {{ f(); }} catch (error) {{ {asks} }}");
    takes(&caught("let n: int = error.message.length;"));
    refuses(&caught("let b = error.message.contains(\"a\");"), "contains", "T010 text has no member 'contains'. Use `in`, for example `\"a\" in error.message`.");
    refuses(&caught("let b = error.message.lenght;"), "lenght", "Did you mean 'length'?");
    refuses("let git = process.run(\"git\", []); let b = git.stdout.trim();", "trim", "text has no member 'trim'. Use `core.text.trim(…)`");
    refuses("let git = process.run(\"git\", []); let b = git.status.nope;", "nope", "T010 int has no members.");
    refuses("for entry in fs.walk(\".\") { let b = entry.path.split(\"/\"); }", "split", "text has no member 'split'.");
}

/// Like `takes`, with declarations beside the function.
fn takes_all(declared: &str, body: &str) {
    let source = format!("{declared} func f() {{ {body} }}");
    assert_eq!(errors(&source), [], "{source}");
}

#[test]
fn the_names_in_brackets_have_the_types_of_the_parts() {
    let pair = "func pair(): (int, text) { return (1, \"a\"); }";
    takes_all(
        pair,
        "let (a, b) = pair(); let n: int = a; let t: text = b;",
    );
    takes("let [a, b] = [1, 2]; let n: int = a + b;");
    takes(
        "let sale: Sale = { item: \"a\", price: 1.5 }; let {item, price} = sale; let t: text = item; let n: float = price;",
    );
    takes("let (a, b) = (1, \"x\"); let n: int = a; let t: text = b;");
    let deep = "let deep: ((int, text), float) = ((1, \"a\"), 2.5); let (one, two) = deep; let (n, word) = one;";
    takes(&format!("{deep} let a: int = n; let b: text = word; let c: float = two;"));
    refuses(&format!("{deep} let a: int = word;"), "word", "Expected int, found text");
    refuses("var (a, b) = (1, 2); a = 2.5;", "2.5", "T009 An int can't have a fraction");
    let wrong = [
        ("let (a, b) = pair(); let n: int = b;", "b", NOT_INT),
        (
            "let (a, b): (int, text) = pair(); let n: int = b;",
            "b",
            NOT_INT,
        ),
        (
            "let (a, b, c) = pair();",
            "(a, b, c)",
            "T010 3 names for a value with 2 parts.",
        ),
        ("let [a, b] = [1, 2]; let t: text = b;", "b", NOT_TEXT),
        (
            "let sale: Sale = { item: \"a\", price: 1.5 }; let {item} = sale; let n: int = item;",
            "item",
            NOT_INT,
        ),
    ];
    for (body, place, says) in wrong {
        let found = errors(&format!("{pair} func f() {{ {body} }}"));
        assert!(
            matches!(&found[..], [(at, message)] if at == place && message.contains(says)),
            "{body}\n{found:?}"
        );
    }
}

#[test]
fn a_function_that_replaces_another_one_can_leave_out_the_same_values() {
    let classes = "open class A { public: open func f(a: int = 1, b: int = 2): int => a; }
open class B: A { public: override func f(a: int, b: int): int => b; }
class C: B { public: override func f(a: int, b: int): int => 3; }";
    takes_all(
        classes,
        "let b = B(); b.f(); b.f(4); let c = C(); c.f(); let n = [1].map(c.f);",
    );
    let found = errors(&format!("{classes} func f() {{ C().f(1, 2, 3); }}"));
    assert!(
        matches!(&found[..], [(at, message)] if at == "3" && message.contains("expects 2 values")),
        "{found:?}"
    );
}

#[test]
fn a_field_that_says_no_type_can_get_any_value() {
    let classes = "class Enemy { public: var hp = 10; let name = \"x\"; }";
    takes_all(
        classes,
        "let enemy = Enemy(); enemy.hp = 2.5; let left: float = enemy.hp;",
    );
    let found = errors(&format!(
        "{classes} func f() {{ let n: int = Enemy().name; }}"
    ));
    assert!(
        matches!(&found[..], [(_, message)] if message.contains(NOT_INT)),
        "{found:?}"
    );
}

#[test]
fn a_function_may_take_more_than_it_is_handed() {
    let shows =
        "func show(x: float): text => $\"{x}\"; func all(xs: list<int>, f: func(int): text) { }";
    takes_all(shows, "all([1], show);");
    let whole = "func whole(x: int): int => x; func half(f: func(float): int): int => f(0.5);";
    let found = errors(&format!("{whole} func f() {{ half(whole); }}"));
    let says = "T010 Expected func(float): int, found func(int): int.";
    assert_eq!(found, [("whole".to_owned(), says.to_owned())]);
}

#[test]
fn the_first_value_does_not_say_what_the_others_have_to_be() {
    let functions = "func reduce<T, R>(start: R, all: list<T>, f: func(R, T): R): R { var one = start; for x in all { one = f(one, x); } return one; }
func contains<T>(item: T, all: list<T>): bool { return item in all; }";
    takes_all(
        functions,
        "let best: float = reduce(0, [0.5, 1.5], (best, x) => if x > best { x } else { best });",
    );
    takes_all(functions, "let is_in = contains(1, [0.5, 1.0]);");
    takes_all(
        functions,
        "let all = reduce([0], [0.5], (all, x) => { all.push(x); all });",
    );
    // What a function is handed is still known.
    let found = errors(&format!(
        "{functions} func f() {{ reduce(0, [1], (n, x) => {{ let t: text = x; n }}); }}"
    ));
    assert!(
        matches!(&found[..], [(at, message)] if at == "x" && message.contains(NOT_TEXT)),
        "{found:?}"
    );
}

#[test]
fn calls_in_calls_are_looked_at_once() {
    let class = "class Link<T>(value: T, next: Link<T>?) { public: let item: T = value; let more: Link<T>? = next; }";
    let nested = |depth: usize| (0..depth).fold("null".to_owned(), |deep, n| format!("Link({n}, {deep})"));
    takes_all(class, &format!("let all = {};", nested(20)));
    // Nobody waits for the end of this if each call is looked at twice.
    let begun = std::time::Instant::now();
    takes_all(class, &format!("let all = {};", nested(40)));
    assert!(begun.elapsed().as_secs() < 5, "{:?}", begun.elapsed());
}

#[test]
fn items_that_may_be_null_can_be_taken_apart() {
    takes(
        "let xs: list<(int, text)?> = [(1, \"a\")]; for (n, t) in xs { let m: int = n; let u: text = t; }",
    );
}

#[test]
fn what_nobody_needs_has_no_name() {
    takes(
        "let xs: list<(int, int, int)> = []; for (_, _, c) in xs { let n: int = c; } let (_, _, last) = (1, 2, 3); let n: int = last;",
    );
}

#[test]
fn a_mistake_where_half_a_type_is_wanted_is_said_once() {
    refuses("let xs: list<list> = [1];", "1", "Expected list");
    refuses("let xs: map<text, list> = { a: 1 };", "1", "Expected list");
    refuses("let xs: (list, int) = (1, 2);", "1", "Expected list");
}

/// Without a word about types in the script, and wherever the value comes from.
#[test]
fn a_member_that_nothing_there_has() {
    let animals = "
interface Heard { func call(): text; }
interface Seen: Heard { func look(): text; }
class Owl: Seen { public: var age: int = 1; func call(): text { return \"hu\"; } func look(): text { return \"o\"; } }
class Made { public: static func one(): int { return 1; } }
extend Cat { func purr() { } }
func f(all: list<Dog>, by: map<text, Dog>, seen: Seen, sales: list<Sale>, cats: list<Cat>, two: (Dog, int), animal: Dog) {";
    let check = |body: &str| errors(&format!("{animals} {body} }}"));
    for (body, place, says) in [
        ("all[0].nme = \"b\";", "nme", "T010 Dog has no member 'nme'. Did you mean 'name'?"),
        ("all[0].bark();", "bark", "T010 Dog has no member 'bark'. Available: name."),
        ("println(by[\"a\"].hp);", "hp", "Dog has no member 'hp'"),
        ("println(all.find(d => d.name == \"b\").hp);", "hp", "has no member 'hp'"),
        ("println(two.x.hp);", "hp", "Dog has no member 'hp'"),
        ("println(sales[0].prize);", "prize", "Did you mean 'price'?"),
        ("seen.fly();", "fly", "Seen has no member 'fly'. Available: look and call."),
        ("println(seen.age);", "age", "Seen has no member 'age'"),
        ("if (all[0] is Pug) println(all[0].hp);", "hp", "Store it first (`let one = all[0];`), then check `one is Pug`."),
        ("if (animal is Pug || animal.name == \"b\") println(animal.hp);", "hp", "Several classes are possible here. Check each in a separate"),
    ] {
        let found = check(body);
        let [(at, message)] = &found[..] else { panic!("{body}\n{found:?}") };
        assert_eq!(at, place, "{body} {message}");
        assert!(message.contains(says), "{body} {message}");
    }
    // What it isn't says nothing about what it is.
    let found = check("if (!(animal is Pug)) println(animal.hp);");
    assert!(matches!(&found[..], [(at, message)] if at == "hp" && !message.contains("Several classes are possible here. Check each in a separate")), "{found:?}");
    for body in [
        "all[0].name = \"b\"; println(by[\"a\"]?.name); println(two.x.name); println(sales[0].price);",
        "println(seen.call()); println(seen.look());",
        "cats[0].purr();",
        "if (seen is Owl) println(seen.age);",
        "if (!(seen is Owl)) return; println(seen.age);",
        "let one = seen; if (one is Owl && one.age > 1) println(one.age);",
        "var one = seen; if (one is Owl) println(one.age);",
        "for (one in all) { if (one is Pug) println(one.name); }",
    ] {
        assert_eq!(check(body), [], "{body}");
    }
}

/// Lowering has no type for a function, so nothing it does with one is checked there.
#[test]
fn a_function_has_no_members_and_a_list_of_them_has_those_of_a_list() {
    let given = "let all: list<func(): int> = []; let one: func(): int = () => 2; let deep: list<list<func(): int>> = [];";
    for (body, place, says) in [
        ("all.wipe();", "wipe", "T010 list<func(): int> has no member 'wipe'. Available: length, push,"),
        ("println(all.lenght);", "lenght", "Did you mean 'length'?"),
        ("deep[0].add(one);", "add", "Did you mean 'push'?"),
        ("println(one.name);", "name", "T010 func(): int has no members. It can only be called."),
        ("all[0].call();", "call", "has no members. It can only be called."),
    ] {
        refuses(&format!("{given} {body}"), place, says);
    }
    takes(&format!("{given} all.push(one); println(all.length + all[0]() + one()); all.remove(0); deep.push(all); deep[0].clear();"));
}

#[test]
fn a_match_gives_a_value_on_every_way() {
    refuses("let n = 3; let x: int = match n { 1 => 5, 2 => 6 };", "match", "T006 No arm for other values. It must return int.");
    refuses("let n = 3; let x: int = match n { 1 => 5, _ when n > 4 => 6 };", "match", "T006 No arm for other values");
    refuses("let n = 3; let x: int = match n { 1 => 5, _ => null };", "null", "T010 Expected int, found null.");
    refuses("let n = 3; let x: int = match n { 1 => 5, _ => { print(n); } };", "print(n);", "T010 Expected int, found nothing.");
    refuses("let n = 3; let x: int = match n { 1 => 5, _ => { } };", "{ }", "T010 Expected int, found nothing.");
    refuses("let n = 3; let x: int = match n { 1 => 5, _ => { if n > 4 { 6 } else { print(n); } } };", "print(n);", "T010 Expected int, found nothing.");
    refuses("let n = 3; let x: int = match n { 1 => 5, _ => { if n > 4 { 6 } else { \"a\" } } };", "\"a\"", NOT_INT);
    refuses("let s = \"red\"; let x: int = match s { red => 1, blue => 2 };", "match", "T006 No arm for other values");
    refuses("let x = twice(a => { print(a); });", "print(a);", "T010 Expected int, found nothing.");
    takes("let n = 3; let x: int = match n { 1 => 5, _ => { if n > 4 { return; } 6 } };");
    takes("let n = 3; let x: int = match n > 2 { true => 5, false => 6 };");
    takes("let n = 3; let x: int? = match n { 1 => 5, 2 => null }; let y: dynamic = match n { 1 => 5 }; let z = match n { 1 => 5 };");
    takes("let n = 3; match n { 1 => { print(n); }, 2 => { } }; let x = twice(a => { while true { return a; } });");
    takes("let c = Color.red; let x: int = match c { red => 1, green => 2 };");
    takes("let c: dynamic = Color.red; let x: int = match c { red => 1, green => 2 };");
    takes("let s = \"red\"; let x: int = match s { red => 1, _ => 2 };");
}

/// A script may do its work in a loop that only ends with the program.
#[test]
fn a_loop_at_the_top_of_a_script_may_never_end() {
    for script in [
        "while (true) { }",
        "var n = 0; while (true) { n += 1; }",
        "let n = 3; if (n > 2) { while (true) { } } else { while (true) { print(n); } }",
        "let n = 3; match n { 1 => { while (true) { } }, _ => { while (true) { print(n); } } };",
        "while (true) { print(behind()); } func behind(): int { return 5; }",
        "while (true) { } print(1);",
        "while (true) { break; } let n = 1; print(n);",
    ] {
        assert_eq!(errors(script), [], "{script}");
    }
    let found = errors("while (true) { } let n = 1; func behind(): int { return n; }");
    let [(at, message)] = &found[..] else { panic!("{found:?}") };
    assert_eq!((at.as_str(), message.as_str()), ("let n = 1;", "T010 Unreachable code: the loop before it never ends: let n = 1;"));
}

/// Nobody has to write `x => add(x)` because of a value that has a default.
#[test]
fn a_list_gives_a_function_only_the_value_it_needs() {
    let given = "func add(n: int, more: int = 2): int { return n + more; } func both(a: int, b: int): int { return a + b; }";
    for list in ["let xs: list<int> = [1, 2];", "let xs = [1, 2];", "let xs: list = [1, 2];"] {
        let takes = format!("{given} func f() {{ {list} let ys: list<int> = xs.map(add); let least = xs.min_by(add); }}");
        assert_eq!(errors(&takes), [], "{list}");
        let refused = errors(&format!("{given} func f() {{ {list} let ys = xs.map(both); }}"));
        assert!(refused.len() == 1 && refused[0].1.contains("`map` and `filter` take a function with one parameter"), "{list} {refused:?}");
    }
}

/// A function that also has a variable from around it is a closure, and the one that fills in its defaults is another.
#[test]
fn a_list_makes_the_function_with_the_defaults_once_and_not_for_each_item() {
    use hidl_compiler::mir::{self, Op};
    let source = "func f(k: int, xs: list<int>) { func add(n: int, more: int = 2): int { return n + more + k; } func above(n: int, most: int = 2): bool { return n > most + k; } let ys = xs.map(add); let few = xs.any(above); }";
    let module = mir::lower(&hidl_compiler::resolve(&[Module { path: "f.hor", source }])).unwrap();
    let f = module.functions.values().find(|f| f.name == "f").unwrap();
    let with = |wanted: fn(&Op) -> bool| -> Vec<usize> {
        let blocks = f.blocks.values().enumerate();
        blocks.flat_map(|(at, block)| block.insts.iter().filter(|&&inst| wanted(&f.insts[inst].op)).map(move |_| at)).collect()
    };
    let (made, called) = (with(|op| matches!(op, Op::Beside(_))), with(|op| matches!(op, Op::Call)));
    assert_eq!((made.len(), called.len()), (2, 2), "{made:?} {called:?}");
    assert!(made.iter().zip(&called).all(|(made, called)| made < called), "{made:?} {called:?}");
}

#[test]
fn a_case_that_is_not_there() {
    refuses("let a = Color.gren;", "gren", "T010 Color has no case 'gren'. Did you mean 'green'?");
    refuses("let a: Color = Color.blue;", "blue", "T010 Color has no case 'blue'. Available: red and green.");
    refuses("let a = Opt.many(3);", "many", "Opt has no case 'many'. Available: some and none.");
    refuses("let a = Opt.nope;", "nope", "Opt has no case 'nope'.");
    refuses("let c = Color.red; let n = match c { red => 1, blue => 2, _ => 3 };", "blue", "Color has no case 'blue'.");
    refuses("let c = Color.red; let n = match c { Color.red => 1, Color.blue => 2, _ => 3 };", "blue", "Color has no case 'blue'.");
    refuses("let c: Color? = null; let n = match c { red => 1, blue => 2, _ => 3 };", "blue", "Color has no case 'blue'.");
    refuses("let o: Opt<int> = Opt.none; let n = match o { some(x) => x, any(x) => 2, _ => 3 };", "any", "Opt has no case 'any'.");
    takes("let c: Color? = Color.green; let n = match c { red, green => 1, null => 2 };");
    takes("let o: Opt<int> = Opt.some(1); let n = match o { Opt.some(x) when x > 2 => x, some(_) => 2, none => 3 };");
}

#[test]
fn an_arm_that_never_fits() {
    let name = "An arm can only be a case or text, but the type is int. Use `_ when … == most => …`.";
    refuses("let most = 3; let n = 2; let t = match n { most => 1, _ => 2 };", "most", name);
    refuses("let n = 2; let t = match n { \"2\" => 1, _ => 2 };", "\"2\"", NOT_INT);
    refuses("let c = Color.red; let t = match c { 0 => 1, _ => 2 };", "0", "Expected Color, found int.");
    takes("let n = 2; let t = match n { -1 => 1, 0, 1 => 2, _ => 3 }; let f = 1.5; let u = match f { 1 => 1, 1.5 => 2, _ => 3 };");
    takes("let t = \"a\"; let n = match t { a => 1, \"b\" => 2, _ => 3 }; let b = true; let m = match b { true => 1, false => 2 };");
    takes("let any: dynamic = 1; let n = match any { a => 1, 2 => 2, null => 3, _ => 4 };");
}

#[test]
fn a_loop_over_a_map_names_its_key_without_brackets() {
    refuses(
        "let m: map<text, int> = { \"a\": 1 }; for (key, item) in m { }",
        "(key, item)",
        "each item is a single int. Without parentheses (`for a, b in …`), the first name is the key.",
    );
    refuses("let xs: list<int> = [1, 2]; for (i, x) in xs { }", "(i, x)", "the first name is the index.");
}

/// `println("Hi {name}")` prints the braces, and nobody told of it.
#[test]
fn a_printed_text_without_its_sign_is_warned_of() {
    let warned = |source: &str| -> Vec<String> {
        let modules = [Module { path: "t.hor", source }];
        let output = compile_report(&modules, Profile::Debug, TypingMode::Loose);
        assert!(output.program.is_some(), "{source} {:?}", output.diagnostics);
        let warnings = output.diagnostics.into_iter().filter(|d| d.code == "W006");
        warnings.map(|d| d.fixes[0].edits[0].1.clone()).collect()
    };
    assert_eq!(warned("func f(name: text) { println(\"Hi {name}\"); }"), ["$\"Hi {name}\""]);
    assert_eq!(warned("let at = vec2(1, 2); println(\"{at.x}\");"), ["$\"{at.x}\""]);
    assert_eq!(warned("func f(name: text): text => \"Hi {name}\" + \".\";"), ["$\"Hi {name}\""]);
    for fine in [
        "func f(name: text) { println($\"Hi {name}\"); }",
        "println(\"{name}\");",
        "func f(name: text): text => core.text.replace(\"Hi {name}\", \"{name}\", name);",
    ] {
        assert_eq!(warned(fine), Vec::<String>::new(), "{fine}");
    }
}

/// Code that does nothing, with what each warning marks.
#[test]
fn what_a_script_throws_and_catches_has_a_type() {
    refuses("throw 3;", "3", "T010 `throw` requires text or an Error, got int.");
    refuses("throw { message: \"no\" };", "{ message: \"no\" }", "got an object.");
    refuses("try { twice(as_it_is); } catch (error) { take_int(error.message); }", "error.message", NOT_INT);
    refuses("let n: int = try twice(as_it_is) catch (error) error.message;", "error.message", NOT_INT);
    refuses("try { twice(as_it_is); } catch (error) { println(error.reason); }", "reason", "Error has no member 'reason'");
    refuses("let n = try missing.message catch (missing) missing.line;", "missing", "R001 Unknown name 'missing'");
    refuses("try { twice(as_it_is); } catch (last) { println(last.line); } println(last);", "last", "R001 Unknown name 'last'");
    takes("try { twice(as_it_is); } catch (error) { if error.line > 3 { throw error; } throw $\"{error.message} in {error.file}\"; }");
    takes("let n: int = try twice(as_it_is) catch (error) { println(error.message); return; }; take_int(n);");
    takes("let n: int = try twice(as_it_is) catch (error) error.line; take_int(n);");
    takes_all("func told(error: Error): text { return $\"{error.code} {error.message}\"; }", "try { twice(as_it_is); } catch (error) { println(told(error)); }");
    // A function ends with a `throw` as it does with a `return`.
    takes_all("func half(n: int): int { if n % 2 == 0 { return n / 2; } throw \"odd\"; }", "take_int(half(4));");
    takes_all("func half(n: int): int { return match n { 2 => 1, _ => { throw \"odd\"; } }; }", "take_int(half(4));");
    takes_all("func maybe(): int? { return null; }", "let n = maybe(); if n == null { throw \"none\"; } take_int(n);");
    // Where it failed isn't known, so what the first side changed counts for the second one and for what follows.
    for body in [
        "var n = maybe(); if n == null { return; } try { n = maybe(); twice(as_it_is); } catch (error) { println(error.line); take_int(n); }",
        "var n = maybe(); if n == null { return; } try { n = maybe(); twice(as_it_is); } else { twice(as_it_is); } take_int(n);",
        "var n = maybe(); try { twice(as_it_is); if n == null { return; } } else { twice(as_it_is); } take_int(n);",
    ] {
        let found = errors(&format!("func maybe(): int? {{ return null; }} func f() {{ {body} }}"));
        assert!(matches!(&found[..], [(place, message)] if place == "n" && message.contains("null")), "{body} {found:?}");
    }
    takes_all("func maybe(): int? { return null; }", "var n = maybe(); try { if n == null { throw \"none\"; } } else { return; } take_int(n);");
}

#[test]
fn what_does_nothing_is_warned_of() {
    let warned = |source: &str| -> Vec<(&'static str, String, String, String)> {
        let modules = [Module { path: "t.hor", source }];
        let output = compile_report(&modules, Profile::Debug, TypingMode::Checked);
        assert!(output.program.is_some(), "{source} {:?}", output.diagnostics);
        let found = output.diagnostics.into_iter().filter(|d| matches!(d.code, "W007" | "W008" | "W009"));
        let marked = |d: &Diagnostic| source[d.site.span.start..d.site.span.end].to_owned();
        let fix = |d: &Diagnostic| d.fixes.first().map_or(String::new(), |fix| fix.edits[0].1.clone());
        found.map(|d| (d.code, marked(&d), d.message.clone(), fix(&d))).collect()
    };
    let calls = "func act(): int { println(\"\"); return 1; } struct P { x: int = 0 } class C { var n: int = 0; }";
    for (body, code, marked, message, fix) in [
        // The last value of a block is its result only at the end of a function.
        ("func f(x: int): text { if x > 1 { \"big\" } \"small\" }", "W007", "\"big\"", "Use `return \"big\";` to return it", "return \"big\";"),
        ("func f(x: int): text { if x > 1 { \"big\" } else if x > 0 { return \"one\"; } \"small\" }", "W007", "\"big\"", "This value isn't used, because more statements follow. Use", "return \"big\";"),
        ("func f(xs: list<int>) { for x in xs { x } }", "W007", "x", "The statement has no effect", ""),
        ("func f() { var a = 3; println(a); a == 4; }", "W007", "a == 4", "To assign, use `a = 4`.", "a = 4"),
        ("func f(a: int) { a + 1; }", "W007", "a + 1", "This value isn't used", ""),
        ("func f(a: int) { a > 3 && a < 5; }", "W007", "a > 3 && a < 5", "This value isn't used", ""),
        ("func f() { act; }", "W007", "act", "Call it with `act()`.", "act()"),
        ("func f() { 1s; act(); }", "W007", "1s", "Without `await`, this has no effect. Use `await", "await 1s"),
        ("func f() { 20fr; act(); }", "W007", "20fr", "Use `await 20fr`.", "await 20fr"),
        ("func f() { var p = P { }; println(p.x); p with { x: 1 }; }", "W007", "p with { x: 1 }", "`with` returns a changed copy, and the result isn't used.", "p = p with { x: 1 }"),
        ("func f() { let xs = [3, 1]; xs.sort_by(x => x); }", "W007", "xs.sort_by(x => x)", "`sort_by` has no side effects", ""),
        ("func f() { let xs = [3, 1]; core.list.sort(xs); }", "W007", "core.list.sort(xs)", "`sort` has no side effects", ""),
        ("func f(a: float) { max(a, 1.0); }", "W007", "max(a, 1.0)", "`max` has no side effects", ""),
        ("func f() { P { x: 3 }; }", "W007", "P { x: 3 }", "This value isn't used", ""),
        ("func f() { let unused = act(); }", "W008", "unused", "`unused` is never used", "_unused"),
        ("func f() { var last = 0; last = act(); last += 1; }", "W008", "last", "`last` is assigned, but never read", ""),
        ("func f(): int { return 1; println(\"\"); }", "W009", "println(\"\");", "Unreachable code", ""),
        ("func f() { while true { break; act(); act(); } }", "W009", "act();", "Unreachable code", ""),
        ("func f() { throw \"no\"; act(); }", "W009", "act();", "Unreachable code", ""),
        ("func f() { try { act(); } catch (error) { act(); } }", "W008", "catch (error)", "`error` is never used. Use `else`", "else"),
        ("func f(): int { return try act() catch (error) 0; }", "W008", "catch (error)", "`error` is never used", "else"),
        ("func f(x: int): int { if x > 1 { return 1; } else { return 2; } return 3; }", "W009", "return 3;", "Unreachable code", ""),
    ] {
        let source = format!("{calls}\n{body}");
        let found = warned(&source);
        let [(is, of, says, new)] = &found[..] else { panic!("{body} {found:?}") };
        assert_eq!((*is, &**of, &**new), (code, marked, fix), "{body} {says}");
        assert!(says.contains(message), "{body} {says}");
    }
    for fine in [
        "func f(x: int): text { if x > 1 { \"big\" } else { \"small\" } }",
        "func f(x: int): text { let size = if x > 1 { \"big\" } else { \"small\" }; size }",
        "func f() { act(); C(); try act() else 0; await 1ms; await race(1ms, 2fr); }",
        "func wait(n: int) { println(n); } func f() { wait(3); }",
        "func f() { try { act(); } catch (error) { println(error.message); } try { act(); } catch (_why) { act(); } }",
        "func f(): int { try act() catch (error) { println(error.code); error.line } }",
        "func f(x: int) { x > 1 && act() > 0; x > 1 ? act() : null; match x { 1 => act(), _ => null }; }",
        "func f() { let xs = [1]; xs.push(2); let _kept = act(); println($\"{xs}\"); }",
        "func f(): func(): int { let n = 1; var m = 2; m += 1; return () => n + m; }",
        "func f(): P { let x = 1; P { x: x } }",
        "func f(x: int): int { return helper(x); func helper(n: int): int => n; }",
        "func f(): int { for i in 0..3 { act(); } for (a, b) in [(1, 2)] { act(); } let (a, b) = (1, 2); return 0; }",
        "func f(x: int): int { if x > 1 { return 1; } return 2; }",
    ] {
        let source = format!("{calls}\n{fine}");
        let found = warned(&source);
        assert!(found.is_empty(), "{fine} {found:?}");
    }
}

/// `http.get` gives an `HttpResponse`, and what that has is known before the program runs.
#[test]
fn what_the_library_gives_has_a_type() {
    for (body, place, says) in [
        ("let r = http.get(\"u\"); println(r.statsu);", "statsu", "T010 HttpResponse has no member 'statsu'. Did you mean 'status'?"),
        ("let r = http.get(\"u\"); take_int(r.body);", "r.body", NOT_INT),
        ("take_int(process.run(\"git\", []).stdout);", "process.run(\"git\", []).stdout", NOT_INT),
        ("process.run(\"git\", []).close();", "close", "ProcessResult has no member 'close'. Available: status, ok, stdout and stderr."),
        ("for file in fs.walk(\".\") { println(file.name); }", "name", "FileEntry has no member 'name'."),
        ("println(env.get(\"HOME\").length);", "env.get(\"HOME\").length", "null"),
        ("let found = regex.find(\"a\", \"b\"); println(found.text);", "found.text", "'found' can be null."),
        ("let s = http.listen(\"127.0.0.1:0\"); println(s.next_request(10).path);", "s.next_request(10).path", "null"),
        ("let s = http.listen(\"127.0.0.1:0\"); s.next_request();", "s.next_request()", "`next_request` expects 1 value"),
        ("let s = http.listen(\"127.0.0.1:0\"); s.route(1, \"/\", \"home\");", "1", NOT_TEXT),
        ("let r: HttpResponse = 3;", "3", "Expected HttpResponse, found int."),
        ("let i: FileInfo = http.get(\"u\");", "http.get(\"u\")", "Expected FileInfo, found HttpResponse."),
    ] {
        refuses(body, place, says);
    }
    for body in [
        "let r = http.get(\"u\"); if r.ok { println(r.body); } take_int(r.status); println(r.json().name);",
        "let r: HttpResponse = http.get(\"u\"); let all: list<HttpResponse> = [r]; println(all[0].headers[\"etag\"] ?? \"\");",
        "let home = env.get(\"HOME\") ?? \".\"; println(path.join(home, \"a\"));",
        "let s = http.listen(\"127.0.0.1:0\"); let r = s.next_request(10); if (r != null) { r.respond(http.text_response(200, r.path)); }",
        "let w = await ws.connect(\"u\"); let m = await w.receive(); println(m?.text ?? \"\"); w.close();",
        "let answer: Answer = http.get(\"u\"); take_int(answer.status);",
    ] {
        takes(body);
    }
    // A script's own type with the name of one of the library comes first.
    let own = "struct FileInfo { title: text } func f(i: FileInfo) { println(i.title); println(fs.stat(\"a\").size); }";
    assert_eq!(errors(own), []);
    let misspelled = errors("func f(r: HttpRespons) { }");
    assert!(misspelled[0].1.contains("HttpRespons"), "{misspelled:?}");
}

/// `this.mover` is asked about as `mover` alone is.
#[test]
fn what_stands_behind_this_is_checked() {
    let class = |body: &str| {
        format!("class Mover {{ public: var x: int = 1; }} class Held<T> {{ public: var mover: Mover? = null; var all: list<T> = []; {body} }}")
    };
    for (body, at, says) in [
        ("func f(): int => this.mover.x;", "this.mover.x", "T016 'this.mover' can be null."),
        ("func f() { this.mover = Mover(); if this.mover != null { println(this.mover.y); } }", "y", "T010 Mover has no member 'y'."),
        ("func f() { println(this.movr); }", "movr", "Did you mean 'mover'?"),
    ] {
        let found = errors(&class(body));
        assert!(matches!(&found[..], [(place, message)] if place == at && message.contains(says)), "{body} {found:?}");
    }
    for body in [
        "func f(): int => this.mover?.x ?? 0;",
        "func f(): int { this.mover = Mover(); return this.mover.x; }",
        "func f(one: T) { this.all.push(one); if this.mover != null { println(this.mover.x); } }",
    ] {
        assert_eq!(errors(&class(body)), [], "{body}");
    }
}

/// A number in the brackets says which item of a tuple is meant, so its type is known.
#[test]
fn the_items_of_a_tuple_have_their_types() {
    let both = "let both: (text, int) = (\"a\", 1);";
    takes(&format!("{both} let name: text = both[0]; take_int(both[1] + both.y); let at = 1; println(both[at]);"));
    refuses(&format!("{both} let name: text = both[1];"), "both[1]", NOT_TEXT);
    refuses(&format!("{both} println(both[2]);"), "2", "T010 Index 2 is out of range. The value has 2, from `[0]` to `[1]`.");
}

/// A class keeps what stands above `public:` for itself, also in a script without a namespace and in a list.
#[test]
fn what_is_private_stays_in_its_class() {
    let classes = "class Purse { var coins: int = 3; func secret(): int => coins; static let most = 9; \
         public: var seen: int = 1; static func make(): Purse => Purse(); static func full(): int => Purse.most; \
         func both(other: Purse): int { let all = [this, other]; return all[0].coins + all.map(p => p.secret()).length; } }\n\
         open class Below { var own: int = 1; public: func get(): int => own; }\n";
    let refused = |body: &str| {
        let source = format!("{classes}{body}");
        errors(&source).into_iter().map(|(at, message)| format!("{at} {message}")).collect::<Vec<_>>()
    };
    let says = |name: &str, class: &str| {
        format!("{name} R002 '{name}' is private in {class}. Declare it below `public:` to use it from outside.")
    };
    for (body, name) in [
        ("func f() { let p = Purse(); p.coins = 99; }", "coins"),
        ("func f(p: Purse) { println(p.secret()); }", "secret"),
        ("func f() { println(Purse.make().coins); }", "coins"),
        ("func f(all: list<Purse>) { println(all[0].coins); }", "coins"),
        ("func f(all: list<Purse>) { for one in all { println(one.secret()); } }", "secret"),
        ("func f() { println(Purse.most); }", "most"),
    ] {
        assert_eq!(refused(body), [says(name, "Purse")], "{body}");
    }
    assert_eq!(refused("class Above: Below { public: func more(): int => this.own; }"), [says("own", "Below")]);
    let above = refused("class Above: Below { public: func more(): int => own; }");
    assert!(above.len() == 1 && above[0].contains("'own' is private in Below"), "{above:?}");
    for body in [
        "func f(p: Purse) { p.seen = 2; println(p.both(Purse.make()) + Purse.full()); }",
        "behaviour Mover { var speed: int = 3; } func f(m: Mover) { println(m.speed); }",
    ] {
        assert!(refused(body).is_empty(), "{body} {:?}", refused(body));
    }
}

/// A list of behaviours is what a game has most of. What its items have is as sure as with a class, and what stands in the
/// brackets behind the name is a field of them.
#[test]
fn a_behaviour_in_a_list_is_looked_at_like_one_with_a_type_beside_it() {
    let coins = "behaviour Coin(worth: int = 1) { var taken: bool = false; public: func take(): int { this.taken = true; this.worth } }\n";
    let said = |body: &str| {
        let source = format!("{coins}func f(bag: list<Coin>, one: Coin) {{ {body} }}");
        errors(&source).into_iter().map(|(at, message)| format!("{at} {message}")).collect::<Vec<_>>()
    };
    let no_takes = "takes T010 Coin has no member 'takes'. Did you mean 'take'?";
    for (body, says) in [
        ("bag[0].takes();", no_takes),
        ("let first = bag[0]; first.takes();", no_takes),
        ("for coin in bag { coin.takes(); }", no_takes),
        ("println(bag.map(coin => coin.takes()));", no_takes),
        ("one.takes();", no_takes),
        ("println(bag[0].taking);", "taking T010 Coin has no member 'taking'. Did you mean 'taken'?"),
        ("bag[0].worth = \"a\";", "\"a\" T010 Expected int, found text."),
        ("for coin in bag { let name: text = coin.worth; println(name); }", "coin.worth T010 Expected text, found int."),
    ] {
        assert_eq!(said(body), [says], "{body}");
    }
    // What an object has is no item of it.
    let no_item = |of: &str, name: &str, ty: &str| {
        format!("{of}[\"{name}\"] T010 {ty} isn't a list or map. Access members by name: `{of}.{name}`.")
    };
    assert_eq!(said("one[\"worth\"] = 3;"), [no_item("one", "worth", "Coin")]);
    assert_eq!(said("let purse = Purse { coins: 3 }; println(purse[\"coins\"]); } struct Purse { coins: int } func g() {"), [no_item("purse", "coins", "Purse")]);
    let fine = "bag[0].worth += 2; for coin in bag { if !coin.taken { println(coin.take() + coin.worth); } } println(bag.map(coin => coin.worth));";
    assert_eq!(said(fine), [] as [&str; 0]);
}

/// What is wrong stands there in a sentence, and none of them is about the inside of the compiler.
#[test]
fn a_mistake_is_told_in_a_sentence() {
    for (line, says) in [
        ("let x = 5px + 3s;", "Incompatible units. Both must be of the same kind, for example `5px + 3px`: 5px + 3s"),
        ("let x = 1s + 1;", "Incompatible units. Both must be of the same kind, for example `5px + 3px`"),
        ("let x = 2.5fr;", "Frames must be a whole number: 2.5fr"),
        ("let x = 10deg * 2deg;", "A value with a unit can only be multiplied or divided by a"),
        ("let x = 2s / 1px;", "or divided by a value with the same kind of unit: 2s / 1px"),
        ("let x: motion = \"9Z\";", "Invalid 'Z' in the motion."),
        ("let x = Buffer<int>();", "A `Buffer` requires a length, for example `Buffer<f32>(100)`"),
        ("let x = Buffer<text>(3);", "A `Buffer` can only hold `u8`, `int`, `f32` or `float`. Use a"),
        ("let x = ivec2(1);", "`ivec2` takes two integers: ivec2(1)"),
        ("let x = vec2(1, 2, 3);", "`vec2` takes two numbers: vec2(1, 2, 3)"),
        ("let f = (x: int) => { }; let y = f(1);", "This expression has no value to bind: f(1)"),
        ("break;", "'break' is only allowed in a loop"),
        ("let x = 0x;", "Expected digits, for example 0xff or 2e6"),
        ("let x = 5foo;", "Invalid number suffix. Units are px, pt, em, %, deg, ms, s and fr"),
    ] {
        let found = errors(&format!("func f() {{ {line} }}"));
        assert!(found.iter().any(|(_, message)| message.contains(says)), "{line} {found:?}");
    }
    let strict = errors_in("func f(n) { println(n); }", TypingMode::Strict);
    let says = "'n' has no type annotation, so its values aren't checked. Add one, for example `n: int`.";
    assert!(strict.iter().any(|(_, message)| message.contains(says)), "{strict:?}");
}

/// Values that are written out and with which a line stops every time it runs. Beside each stands one that works.
#[test]
fn what_never_works_is_told_before_it_runs() {
    for (wrong, at, says, right) in [
        ("print(5 / 0);", "0", "Division by zero.", "print(5 / 2);"),
        ("print(5 % 0);", "0", "Division by zero.", "print(5.0 / 0);"),
        ("print(random.int(5, 1));", "5", "The minimum comes first: `random.int(1, 5)`.", "print(random.int(1, 1));"),
        ("print(random.pick([]));", "[]", "Can't pick from an empty list.", "print(random.pick([1]));"),
        ("print(core.text.to_fixed(2.5, 40));", "40", "The number of decimals must be from 0 to 15.", "print(core.text.to_fixed(2.5, 15));"),
        ("print(core.text.split(name, \"\"));", "\"\"", "The separator can't be empty. Use `for letter in name` to iterate over the letters of text.", "print(core.text.split(name, \" \"));"),
        ("print(core.text.replace(name, \"\", \"a\"));", "\"\"", "The text to replace can't be empty.", "print(core.text.replace(name, \"a\", \"\"));"),
        ("print(core.text.pad_start(name, 5, \"ab\"));", "\"ab\"", "The padding must be a single letter, for example `\" \"`.", "print(core.text.pad_start(name, 5, \"0\"));"),
        ("print(core.list.slice(all, 2, 1));", "2", "The start comes before the end: `core.list.slice(all, 1, 2)`.", "print(core.list.slice(all, 1, 2));"),
    ] {
        let of = |body: &str| errors(&format!("func f(name: text, all: list<int>) {{ {body} }}"));
        assert_eq!(of(wrong), [(at.to_owned(), format!("T010 {says}"))], "{wrong}");
        assert_eq!(of(right), [], "{right}");
    }
    // Behind `else` stands what counts then.
    for fine in ["print(try 5 / 0 else 0);", "print(try random.pick([]) else 0);", "try { print(random.int(5, 1)); } catch (error) { print(error); }"] {
        assert_eq!(errors(&format!("func f() {{ {fine} }}")), [], "{fine}");
    }
}

/// What a function that gives nothing back gives can't be kept. It would be `null`, whatever is written beside it.
#[test]
fn nobody_can_keep_what_a_function_does_not_give() {
    let functions = "func show(a: int) { println(a); } async func walk() { await 1s; } func early(a: int) { if a > 1 { return; } println(a); }\n\
                     func count(): int => 2; func some(a: int) { if a > 1 { return 3; } 4 } func last(a: int) { a + 1 }\n\
                     async func far(): int { await 1s; return 1; }";
    let of = |body: &str| errors(&format!("{functions} async func f(one: int) {{ var kept: dynamic = null; {body} println(kept ?? one); }}"));
    let says = |name: &str| {
        format!(
            "T010 `{name}` returns nothing. To return a value, use `return` and declare the type: `func {name}(): int`."
        )
    };
    for (wrong, at, name) in [
        ("let a: int = show(1); println(a);", "show(1)", "show"),
        ("kept = show(1);", "show(1)", "show"),
        ("println(early(1));", "early(1)", "early"),
        ("show(show(1));", "show(1)", "show"),
        ("kept = 1 + early(2);", "early(2)", "early"),
        ("let a = await walk(); println(a);", "await walk()", "walk"),
        ("kept = kept ?? show(1);", "show(1)", "show"),
    ] {
        assert_eq!(of(wrong), [(at.to_owned(), says(name))], "{wrong}");
    }
    for fine in [
        "show(1);", "let a = count(); println(a);", "let a = some(1); println(a);", "let a = last(1); println(a);", "let a = walk(); a.stop();",
        "let a = await far(); println(a);", "await all(show(1), walk());", "let each = (a: int) => show(a); each(2);",
    ] {
        assert_eq!(of(fine), [], "{fine}");
    }
}

/// The type of a task that a call gives was known, and nobody looked at what it was asked for.
#[test]
fn a_task_has_three_members() {
    let of = |body: &str| errors(&format!("async func far(): int {{ await 1s; return 1; }} thread func apart(): int {{ 1 }} func f() {{ let t = far(); {body} t.stop(); }}"));
    let over = "`!t.running` is true when it has finished, and `await t` waits for it.";
    for (body, name, how) in [
        ("println(t.done);", "done", over),
        ("t.done = true;", "done", over),
        ("println(apart().is_finished);", "is_finished", "`!apart().running` is true when it has finished, and `await apart()` waits for it."),
        ("println(t.result);", "result", "`await t` waits for it to finish and returns its result."),
        ("t.cancel();", "cancel", "`t.stop()` stops it."),
        ("t.pause();", "pause", "`t.paused = true` pauses it, and `false` resumes it."),
        ("println(t.colour);", "colour", "Available: running, paused and stop."),
    ] {
        assert_eq!(of(body), [(name.to_owned(), format!("T010 A task has no member '{name}'. {how}"))], "{body}");
    }
    for fine in ["println(t.running);", "t.paused = !t.paused;", "let n: int = await t; println(n);", "let u: dynamic = t; println(u.done);"] {
        assert_eq!(of(fine), [], "{fine}");
    }
}

const TIMES: &str = "
class Clock(every: duration = 1s) { public:
    var gap: duration = 1s;
    func hold(time: duration): duration { return time * 2; }
    func rest(time: duration?): duration { return time ?? 1s; }
    func pause(many: frames): frames { return many * 2; }
    func turn(by: angle): angle { return by * 2; }
    func wide(by: length): length { return by; }
    func part(of: percent): percent { return of; }
}
struct Plan { wait: duration, turn: angle, rest: frames = 2fr }
func waits(time: duration): duration { return time * 2; }
";

/// What has a unit is a type of its own, also for a method, where it was found only when it ran.
#[test]
fn a_unit_does_not_stand_for_another_one() {
    const FRAMES: &str = "found frames. Frames have no fixed duration. Use a time, for example `200ms`.";
    for (line, place, says) in [
        ("Clock().hold(10fr);", "10fr", FRAMES),
        ("Clock().rest(10fr);", "10fr", FRAMES),
        ("waits(10fr);", "10fr", FRAMES),
        ("Clock(10fr);", "10fr", FRAMES),
        ("let n = 10fr; waits(n);", "n", FRAMES),
        ("let x: duration = 10fr;", "10fr", FRAMES),
        ("let c = Clock(); c.gap = 10fr;", "10fr", FRAMES),
        ("let x: list<duration> = [1s, 10fr];", "10fr", FRAMES),
        ("let p = Plan { wait: 10fr, turn: 1deg };", "10fr", FRAMES),
        ("Clock().pause(1s);", "1s", "Expected frames, found duration. Use a number of frames, for example `12fr`."),
        ("Clock().hold(2deg);", "2deg", "Expected duration, found angle."),
        ("let x: duration = 2s; Clock().turn(x);", "x", "Expected angle, found duration."),
        ("let x: duration = 2s; Clock().turn(x * 2);", "x * 2", "Expected angle, found duration."),
        // A time and an angle say their unit, and the others count what they are.
        ("Clock().hold(5);", "5", "Expected duration, found int."),
        ("waits(5);", "5", "Expected duration, found int."),
        ("let c = Clock(); c.gap = 5;", "5", "Expected duration, found int."),
        ("Clock().turn(5);", "5", "Expected angle, found int."),
        ("let n = 5; Clock().pause(n);", "n", "Multiply it by `1fr`."),
        ("let n = 5; Clock().wide(n);", "n", "Multiply it by `1px`."),
        ("let n = 5; Clock().part(n);", "n", "Multiply it by `1%`."),
        ("Clock().pause(2.5);", "2.5", "Expected frames, found float."),
        ("let x: int = 3s / 500ms;", "3s / 500ms", "Expected int, found float."),
    ] {
        let found = errors(&format!("{TIMES}func f() {{ {line} }}"));
        let [(at, message)] = &found[..] else { panic!("{line}\n{found:?}") };
        assert_eq!(at, place, "{line} {message}");
        assert!(message.contains(says), "{line} {message}");
    }
}

#[test]
fn values_with_a_unit_are_reckoned_with() {
    for line in [
        "let a = 1s + 500ms; waits(a); waits(-a); waits(a * 2.5); waits(3 * a); waits(a / 2); waits(a % 300ms);",
        "let times = 3s / 500ms; let half: float = times / 2; let less = 1s < 1500ms;",
        "let a: duration? = null; waits(a ?? 1s); Clock().rest(a); Clock().rest(null);",
        "let all = [1s, 2s]; waits(all[0]); let more: list<duration> = all;",
        "let c = Clock(); c.gap += 1s; c.gap *= 2; c.gap = Clock().hold(c.gap);",
        "let p = Plan { wait: 1s, turn: 5deg, rest: 3 }; Clock().hold(p.wait); Clock().turn(p.turn * 2);",
        "Clock().pause(5); Clock().wide(5); Clock().wide(50%); Clock().part(5); Clock().pause(2 * 3fr);",
        "let n = 5; Clock().pause(n * 1fr); Clock().hold(n * 1s); Clock().turn(n * 1deg);",
        "let any: dynamic = 3; Clock().hold(any); let long = true; waits(long ? 2s : 1s);",
    ] {
        assert_eq!(errors(&format!("{TIMES}func f() {{ {line} }}")), [], "{line}");
    }
}

#[test]
fn a_task_is_not_what_it_gives() {
    const LOAD: &str = "async func load(): int { await 1s; return 1; }\nasync func ready(): bool { await 1s; return true; }\n";
    for (line, place, says) in [
        ("let n = load() + 1;", "load()", "This is Task<int>, not its result. Add `await` before it."),
        ("let n = 1 + load();", "load()", "Add `await` before it."),
        ("let job = load(); let n = job * 2;", "job", "Add `await` before it."),
        ("let is_late = load() > 3;", "load()", "Add `await` before it."),
        ("let is_early = 0 < load();", "load()", "Add `await` before it."),
        ("let is_one = load() == 1;", "load()", "Add `await` before it."),
        ("let is_other = 1 != load();", "load()", "Add `await` before it."),
        ("let isnt = !ready();", "ready()", "This is Task<bool>"),
        ("let both = true && ready();", "ready()", "This is Task<bool>"),
        ("let less = -load();", "load()", "This is Task<int>"),
    ] {
        let found = errors(&format!("{LOAD}async func f() {{ {line} }}"));
        let [(at, message)] = &found[..] else { panic!("{line}\n{found:?}") };
        assert_eq!(at, place, "{line} {message}");
        assert!(message.contains(says), "{line} {message}");
    }
    for line in [
        "let n = await load() + 1;",
        "let n = 1 + await load();",
        "let job = load(); let same = job == null; job.stop();",
        "let job = load(); let other = load(); let same = job == other;",
        "let job = load(); let n = (await job) * 2; let is_so = await ready() && n > 1;",
    ] {
        assert_eq!(errors(&format!("{LOAD}async func f() {{ {line} }}")), [], "{line}");
    }
}
