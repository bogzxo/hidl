//! What isn't in the language yet says so, once, where it stands, in every typing mode.
use hidl_compiler::build::{Data, Target, choose};
use hidl_compiler::gameplay::drawings::undrawn;
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

fn errors(source: &str, mode: TypingMode) -> Vec<(&'static str, String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, mode);
    let errors = output.diagnostics.into_iter().filter(|d| d.severity.is_error());
    errors.map(|d| (d.code, d.site.span.text(source).unwrap().to_owned(), d.message)).collect()
}

/// The only error of `source` is at `place` and says `says`.
fn says(source: &str, place: &str, says: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(source, mode);
        let [(_, at, message)] = &found[..] else { panic!("{source}\n{found:?}") };
        assert_eq!(at, place, "{source}");
        assert!(message.contains(says), "{message}");
    }
}

#[test]
fn extend_is_for_classes() {
    for (of, name) in [("text", "text"), ("list<int>", "list"), ("Hit", "Hit"), ("Gear", "Gear")] {
        let source = format!("struct Hit {{ n: int }} enum Gear {{ idle }} extend {of} {{ func shout() {{ }} }}");
        let instead = match name {
            "Hit" => "Hit is a struct. Declare its functions inside it.".to_owned(),
            _ => format!("Declare a function that takes {name}."),
        };
        says(&source, of, &format!("`extend` adds functions to a class. {instead}"));
    }
}

#[test]
fn styles_and_spreads_are_for_layouts() {
    for source in [
        "let a = new { x: 1 }; let b = new { ...a, y: 2 };",
        "struct A { x: int } let a = A { x: 1 }; let b = A { ...a };",
        "let a = [1]; let b = [...a, 2];",
    ] {
        let found = errors(source, TypingMode::Loose);
        assert!(matches!(&found[..], [("P004", at, _)] if at == "..."), "{source} {found:?}");
    }
    says("style warning { color: 0xff0000 }", "warning", "Styles are only allowed in files that start with `layout`");
}

#[test]
fn the_other_words_that_wait() {
    says("let title = $menu.title;", "$menu.title", "Localized texts aren't supported yet. Use plain text.");
}

#[test]
fn a_match_has_an_arm_for_every_case() {
    let gears = "enum Gear { idle, drive, back } func f(gear: Gear): int => match gear";
    says(&format!("{gears} {{ idle => 0, drive => 1 }};"), "match", "Missing arm for 'back'.");
    says(&format!("{gears} {{ idle => 0, back when 1 > 2 => 1 }};"), "match", "Missing arm for 'back' and 'drive'.");
    says(&format!("{gears} {{ _ => 0, back => 1 }};"), "back => 1", "Unreachable arm: the arm above matches everything.");
    let fine = [
        "{ idle => 0, drive => 1, back => 2 }",
        "{ idle => 0, _ => 1 }",
        "{ idle when 1 > 2 => 0, _ => 1 }",
        "{ Gear.idle => 0, Gear.drive => 1, Gear.back => 2 }",
    ];
    for arms in fine {
        assert_eq!(errors(&format!("{gears} {arms};"), TypingMode::Strict), [], "{arms}");
    }
}

#[test]
fn what_was_dropped_says_what_to_write() {
    says("macro func twice(e: Syntax.Expr): Syntax.Expr { e }", "macro", "Macros aren't supported. Use a function");
    says("generator kinds(sheet: path): list { }", "generator", "Macros aren't supported. Use a function");
    says("migrate 2 -> 3 { new { a: 1 } }", "migrate", "'migrate' isn't supported. Give new fields a default value, for");
    says("partial panel menu { func open() { } }", "partial", "Scripts aren't supported in layouts. A layout displays the");
    says("version 3 let a = 1;", "version", "Files have no version. Set the project version in 'project.hor'");
    says("func f() { } let g = ref f;", "ref", "`ref` isn't needed.");
    says("let a = `hello`;", "`", "Texts require double quotes");
    says("func main() { println!(1); }", "!", "Remove the '!' from the call");
}

#[test]
fn what_people_try_first_gets_a_sentence() {
    says("let a: dynamic = 1; let b = 3 as text;", "3", "for text, and core.text.int");
    says("let r = 1..4;", "1..4", "A range is only allowed after `in` of a `for`, or in brackets");
    // A call that stands there itself becomes a task, whatever it gives and through whomever it waits.
    let few = "func few(): dynamic { await 1s; return 1; } func more(): dynamic => few(); class A { public: func wait_a_bit(): dynamic { await 1s; return 1; } } func a(): A => A();";
    for call in [
        "await few() within 2s",
        "await (few()) within 2s",
        "await more() within 2s",
        "await a() within 2s",
        "await race(few(), more(), 5s)",
        "await all(more(), few())",
        "await a().wait_a_bit() within 2s",
        "await race(a()?.wait_a_bit(), few())",
    ] {
        assert_eq!(errors(&format!("{few} func f() {{ let n: dynamic = {call}; }}"), TypingMode::Checked), [], "{call}");
    }
    // In anything around it, it would run to its end before there is a task.
    for (call, at, says_it) in [
        ("await (few() ?? 1) within 2s", "(few() ?? 1)", "Put all of `(few() ?? 1)` into a function, or use only `few()` here."),
        ("await race([few()], more())", "[few()]", "` can only start a direct call. Put all of `"),
        ("await all(few(), 3)", "3", "`all` requires calls, tasks or times, and `3` is none of these."),
        ("await 5s within 2s", "5s", "`within` requires a call or a task, and `5s` is neither."),
        ("await 3 within 2s", "3", "`within` requires a call or a task, and `"),
    ] {
        says(&format!("{few} func f() {{ let n: dynamic = {call}; }}"), at, says_it);
    }
    // A static function gives what it says, though its name begins with that of a class.
    let hero = "class Hero(name: text) { public: static func make(name: text): Hero? => name == \"\" ? null : Hero(name); func greet(): text => name; }";
    says(&format!("{hero} func f() {{ let ann = Hero.make(\"Ann\"); println(ann.greet()); }}"), "ann.greet", "can be null");
    assert_eq!(errors(&format!("{hero} func f() {{ let ann: Hero? = Hero(\"Ann\"); println(ann.greet()); }}"), TypingMode::Strict), []);
    let slow = "func slow(): int { await 1s; 1 } func name(): text { await 1s; \"a\" }";
    says(&format!("{slow} func f() {{ let t = slow(); let n = await t within 2s; }}"), "t", "and `t` is neither");
    let far = "thread func far(): int { let n = await race(slow(), slow()); n }";
    says(&format!("{slow} {far}"), "slow()", "A `thread func` can't start a regular function in `race`, `all`");
    let named = errors("func f(door: dynamic) { door.knock(1, load: true); }", TypingMode::Loose);
    let says_so = "The function is only known at runtime. Remove `load:` and pass the arguments in order.";
    assert_eq!(named, [("T010", "load: true".to_owned(), says_so.to_owned())]);
    // What comes back has a type.
    for call in ["await race(slow(), slow())", "await slow() within 1s", "(await all(name(), slow()))[1]"] {
        assert_eq!(errors(&format!("{slow} func f() {{ let n: int = {call}; }}"), TypingMode::Strict), [], "{call}");
        says(&format!("{slow} func f() {{ let n: text = {call}; }}"), call, "int");
    }
    // A time that is over gives null, so whoever races against one may get nothing.
    for (call, ty) in [("race(slow(), 2s)", "int?"), ("race(1s, slow())", "int?"), ("race(slow(), (30fr))", "int?")] {
        assert_eq!(errors(&format!("{slow} func f() {{ let n: {ty} = await {call}; }}"), TypingMode::Strict), [], "{call}");
        says(&format!("{slow} func f() {{ let n: int = await {call}; }}"), &format!("await {call}"), "null");
    }
    says(&format!("{few} func f() {{ await wait(2s); }}"), "wait", "`await 2s;` waits");
    // Nothing can wait before the program runs, and whoever calls something that waits does.
    let few = "func few(): int { await 1s; return 1; } func more(): int => few(); func asks(): dynamic => () => few();";
    for (call, at) in [("let a = few();", "few()"), ("var b = 1 + more();", "more()"), ("more();", "more()"), ("await 1s;", "await 1s")] {
        says(&format!("{few} {call}"), at, "`await` isn't allowed outside of a function");
    }
    assert_eq!(errors(&format!("{few} let a = asks(); func f() {{ let b = more(); }}"), TypingMode::Checked), []);
    // The brackets of a type.
    let pair = "struct Pair<A, B> { a: A, b: B } struct Spot { x: int }";
    for (ty, says_it) in [
        ("map<int, text>", "must be texts: `map<text, text>`"),
        ("map<int>", "must be texts: `map<text, int>`"),
        ("list<int, int>", "list requires 1 type argument"),
        ("int<text>", "int has no type arguments"),
        ("Spot<int>", "Spot has no type arguments"),
        ("Pair<int>", "Pair requires 2 type arguments, got 1"),
        ("Pair<int, int, int>", "got 3"),
    ] {
        says(&format!("{pair} func f(given: {ty}) {{ }}"), ty, says_it);
        says(&format!("{pair} func f(given: list<{ty}?>) {{ }}"), &format!("{ty}?"), says_it);
    }
    let fine = "func f(a: list, b: map, c: map<text, list<Pair<int, Spot>>>, d: Pair, e: Task<int>, g: func(map<text, int>): list<int>) { }";
    assert_eq!(errors(&format!("{pair} {fine}"), TypingMode::Checked), []);
    let hands_on = "thread func one(): int => 1; func both(): dynamic { return race(one(), one()); } func later(): dynamic => () => { await 1s; };
        func f(given: dynamic) { let a: dynamic = await both() within 2s; let b: dynamic = await given within 2s; let c: dynamic = await race(one(), both()); let d: dynamic = later(); }";
    assert_eq!(errors(hands_on, TypingMode::Checked), []);
    says("let c = \"a\" + 1;", "\"a\" + 1", "Only text can be added to text. Use $\"");
    says("let a = math.sqr(4.0);", "sqr", "`math` has no function 'sqr'");
    says("let a = core.maths.sqrt(4.0);", "maths", "Unknown library name 'maths'");
    says("func f() { fs.remove(\"a\"); }", "remove", "`fs` has no function 'remove'. It has remove_dir and remove_file");
    says("func f() { time.sleep(5); }", "sleep", "Use `await 500ms`, which doesn't block the program");
    says("let a = math.clamp(4.0, 0.0, 1.0);", "math.clamp", "without `math.`");
    says("let a = 1 not in [2];", "not", "Use '!(x in list)' instead of 'x not in list'");
    says("let a = [\"a\", \"b\"].join(\", \");", "join", "Use `core.text.join(");
    says("let a = [1, 2]; let b = a + [3];", "a + [3]", "Operators don't support lists. Use `core.list.concat(a, b)` to");
    says("let a = core.list.contains([1], 1);", "core.list.contains", "Use `in`, for example `2 in numbers`");
    says("let k = \"a\"; let a = new { [k]: 1 };", "[", "`entries[name] = value;`");
    says("func f(n: ref int) { }", "ref", "`ref` isn't needed");
    says("struct Pair<A, B> { a: A, b: B } let p: Pair<int, text> = { a: 1 };", "{ a: 1 }", "Pair requires b");
    let own = "let math = { \"a\": 1 }; func f(): dynamic => math.a;";
    assert!(errors(own, TypingMode::Loose).is_empty());
    let map = "func f() { let m: map<text, int> = { \"b\": 1 }; let n = m.b; }";
    let found = errors(map, TypingMode::Checked);
    assert!(matches!(&found[..], [("T010", _, says)] if says.starts_with("A map has length, remove and clear. Use m[\"b\"] to read")), "{found:?}");
}

#[test]
fn a_condition_that_no_project_could_answer_is_said() {
    says("@if(target.os == \"window\") let a = 1;", "\"window\"", "Available: \"windows\", \"macos\"");
    says("@if(target.name == \"web\") let a = 1;", "target.name", "`@if` supports `target.os`, `target.arch`, `profile.debug` and");
    says("@if(debug) let a = 1;", "debug", "`profile.debug`");
    says("func f() { @if(profile.debug == 1) f(); }", "profile.debug == 1", "Different types: bool and int.");
    says("func f() { let web = target.os == \"web\"; }", "target", "`target` is only available in `@if(…)`");
    for source in [
        "@if(target.os == \"web\") func a(): int => 1; @if(target.os != \"web\") func a(): int => 2;",
        "class A { public: @if(profile.debug) func a(): int => 1; @if(!profile.debug) func a(): int => 2; }",
        "@if(config.anything && target.arch != \"wasm32\") let a = 1;",
        "struct S { at: int } func f(target: S): int => target.at;",
    ] {
        let target = Target { options: [("anything".to_owned(), Data::Bool(true))].into(), ..Target::default() };
        let chosen = choose(source, &target).unwrap();
        assert_eq!(errors(chosen.as_deref().unwrap_or(source), TypingMode::Checked), [], "{source}");
    }
}

#[test]
fn a_published_game_leaves_out_what_is_drawn_for_its_author() {
    let published = Target { debug: false, ..Target::default() };
    let left = |source: &str| {
        let chosen = choose(source, &published).unwrap().unwrap_or_else(|| source.to_owned());
        let chosen = undrawn(&[(None, &chosen)]).remove(0).unwrap_or(chosen);
        assert_eq!(chosen.len(), source.len());
        chosen.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    assert_eq!(left("func f() { g(); debug.line(a, b(1)); g(); }"), "func f() { g(); g(); }");
    assert_eq!(left("func f() { if (a) debug.line(a, b); else g(); }"), "func f() { if (a) {} else g(); }");
    assert_eq!(left("func f() { @if(profile.debug) debug.text(a, 1); g(); }"), "func f() { g(); }");
    assert_eq!(left("func f() { if a { debug.text(a, 1) } }"), "func f() { if a { } }");
    // One of its own is none of the engine's.
    for own in ["let debug = Log(); func f() { debug.line(1, 2); }", "func f(debug: Log) { debug.line(1, 2); }"] {
        assert_eq!(left(own), own);
    }
}

/// What another file calls `debug` is none of the engine's either.
#[test]
fn a_debug_of_another_file_stays_in_a_published_game() {
    let uses = "func f() { debug.note(count()); }";
    let stays = |own: &str, uses: &str| undrawn(&[(Some("Game"), own), (Some("Game"), uses)])[1].is_none();
    for (own, head) in [
        // The files of a namespace see each other, and one that names none is in that of its project.
        ("internal let debug = Log();", ""),
        ("namespace Game; internal let debug = Log();", ""),
        ("internal let debug = Log();", "namespace Game;"),
        ("namespace Game.Deep; internal let debug = Log();", "namespace Game . Deep;"),
        ("namespace Tools; public let debug = Log();", "using Tools;"),
        ("namespace Tools; public let debug = Log();", "using Tools.{debug};"),
        ("namespace Tools; public class debug { }", "namespace Game; using Tools.{other, debug};"),
    ] {
        assert!(stays(own, &format!("{head} {uses}")), "{own} {head}");
    }
    for (own, head) in [
        ("func other() { }", ""),
        ("namespace Tools; public let debug = Log();", ""),
        ("namespace Tools; public let debug = Log();", "using Tools.{other};"),
        ("func g() { let debug = Log(); debug.note(1); }", ""),
    ] {
        assert!(!stays(own, &format!("{head} {uses}")), "{own} {head}");
    }
}

/// A thread is handed its values and sees nothing of the function that starts it.
#[test]
fn what_a_thread_would_need_from_around_it() {
    let lambda = "func main() { let n = 4; let twice = thread () => n * 2; await twice(); }";
    says(lambda, "thread () => n * 2", "can't capture `n`");
    let map = "func main() { let k = 3; par map([1, 2], n => n * k); }";
    says(map, "par map([1, 2], n => n * k)", "can't capture `k`");
    for fine in [
        "let k = 3; func main() { par map([1, 2], n => n * k); }",
        "func main() { let twice = thread (n: int) => n * 2; await twice(4); }",
    ] {
        assert_eq!(errors(fine, TypingMode::Checked), []);
    }
}

/// Hex works the same list out, and gives no answer where the check says that it is wrong.
#[test]
fn a_condition_for_the_inspector_is_right_or_wrong() {
    let lines = include_str!("conditions.tsv").lines().filter(|line| !line.is_empty() && !line.starts_with('#'));
    let (values, conditions): (Vec<_>, Vec<_>) =
        lines.map(|line| line.split('\t').collect::<Vec<_>>()).partition(|line| line[0] == "value");
    let (mut enums, mut fields) = (String::new(), String::new());
    for value in values {
        let [_, name, ty, now] = value[..] else { panic!("{value:?}") };
        // An enum has its cases behind its name.
        if ty.contains('{') {
            enums += &format!("enum {ty}\n");
        }
        fields += &format!("    {name}: {} = {now},\n", ty.split(' ').next().unwrap());
    }
    assert!(conditions.len() > 30);
    for line in conditions {
        let [condition, answer] = line[..] else { panic!("{line:?}") };
        let source = format!("{enums}behaviour Foe(\n{fields}    @when({condition}) shown: int = 1,\n) {{}}\n");
        let parsed = hidl_syntax::parse(&source, hidl_syntax::ParseOptions::default());
        let found = hidl_compiler::inspector::check(&parsed.ast, &Default::default());
        let is_wrong = !parsed.errors.is_empty() || !found.is_empty();
        assert_eq!(is_wrong, answer == "wrong", "{condition}: {:?} {found:?}", parsed.errors);
    }
}

#[test]
fn an_annotation_that_can_do_nothing_is_told() {
    let found = |source: &str| {
        let parsed = hidl_syntax::parse(source, hidl_syntax::ParseOptions::default());
        assert!(parsed.errors.is_empty(), "{source} {:?}", parsed.errors);
        let found = hidl_compiler::inspector::check(&parsed.ast, &Default::default());
        found.into_iter().map(|finding| (finding.code, finding.message)).collect::<Vec<_>>()
    };
    for (source, code, says) in [
        ("@nonsense struct A { title: text }", "R001", "Unknown annotation `@nonsense`"),
        ("struct A { @primry n: int = 1 }", "R001", "Unknown annotation `@primry`. Did you mean 'primary'?"),
        ("@budget(0.2ms) func a() { }", "R001", "Unknown annotation `@budget`"),
        ("struct A { @range(1, 5) n: int = 1 }", "P007", "Declare the range after the type: `n: int in 1 to 5`."),
        ("func a(@range(0.5, 2) speed: f32) { }", "P007", "Declare the range after the type: `speed: f32 in 0.5 to 2`."),
        ("@command(\"A\") class A { }", "P004", "`@command` has no effect here. Use it before a function."),
        ("class A { public: @primary var x: int = 9; }", "P004", "`@primary` has no effect here. Use it before a field of a struct"),
        ("@preview { a: 1 } class A { }", "P004", "`@preview` is only available in layouts"),
        ("component A { @color tint: text = \"red\" }", "T010", "@color requires a vec3 or vec4, but 'tint' is text."),
    ] {
        let found = found(source);
        assert!(matches!(&found[..], [(is, message)] if *is == code && message.starts_with(says)), "{source}\n{found:?}");
    }
    for fine in [
        "component A { speed: f32 in 0.5 to 1_000 = 2, @group(\"Look\") @color tint: vec3 = (1, 1, 1) }",
        "struct A { @primary title: text, n: int in 0 to 5 = 1 }",
        "@command(\"Sort\") func sort() { }",
        "@if(debug) func a() { }",
        "layout\n@design { size: (1920, 1080) }\nstack hud { }",
    ] {
        assert_eq!(found(fine), [], "{fine}");
    }
}

#[test]
fn a_unit_or_a_number_of_another_language_is_no_type() {
    for (other, own) in [("ms", "duration"), ("s", "duration"), ("fr", "frames"), ("deg", "angle"), ("px", "length"), ("i64", "int"), ("number", "float")] {
        let source = format!("func f(a: {other}) {{ }}");
        let output = compile_report(&[Module { path: "t.hor", source: &source }], Profile::Debug, TypingMode::Checked);
        let found: Vec<_> = output.diagnostics.iter().map(|d| (d.code, d.suggestion.as_deref())).collect();
        assert_eq!(found, [("R001", Some(own))], "{source}");
    }
    for none in ["stack", "label", "path", "Node2D"] {
        says(&format!("func f(a: {none}) {{ }}"), none, "Unknown name");
    }
    for engine in ["Entity", "CharacterBody2D", "Hit2D"] {
        assert_eq!(errors(&format!("func f(a: {engine}) {{ }}"), TypingMode::Checked), []);
    }
}
