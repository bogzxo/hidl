//! What the check says about `once`, `when` and `reset()`: where they can stand, what they can ask, and what only looks as if it
//! ran once.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

/// Every error and every W014, with the place it stands at.
fn found(source: &str) -> Vec<(String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let told = output.diagnostics.into_iter().filter(|d| d.severity.is_error() || d.code == "W014");
    told.map(|d| (d.site.span.text(source).unwrap().to_owned(), format!("{} {}", d.code, d.message))).collect()
}

fn takes(source: &str) {
    assert_eq!(found(source), [], "{source}");
}

/// The only thing found is at `place` and says `says`.
fn refuses(source: &str, place: &str, says: &str) {
    let all = found(source);
    let [(at, message)] = &all[..] else { panic!("{source}\n{all:?}") };
    assert_eq!(at, place, "{source} {message}");
    assert!(message.contains(says), "{source} {message}");
}

#[test]
fn they_ask_a_condition_and_promise_nothing_behind_it() {
    let f = |body: &str| format!("func g() {{ }}\nfunc f(n: int, name: text?) {{ {body} }}");
    takes(&f("once n > 2 { g(); } when n > 2 && name != null { println(name); }"));
    refuses(&f("once n { g(); }"), "n", "T010 Expected bool, found int");
    refuses(&f("when name { g(); }"), "name", "T016 'name' may be null here.");
    // The second time it isn't asked any more, so nothing is known behind it.
    let behind = |word: &str| f(&format!("{word} name == null {{ return; }} let sure: text = name; println(sure);"));
    takes(&behind("if"));
    refuses(&behind("once"), "name", "T016 'name' may be null here.");
    refuses(&behind("when"), "name", "T016 'name' may be null here.");
    // Nor does it give a function its value.
    let gives = |word: &str| format!("func f(n: int): int {{ {word} n > 1 {{ return 1; }} else {{ return 2; }} }}");
    takes(&gives("if"));
    let gives = |word: &str| format!("func f(n: int): int {{ {word} n > 1 {{ return 1; }} }}");
    assert_eq!(found(&gives("once")).len(), found(&gives("if")).len());
    assert!(!found(&gives("once")).is_empty());
}

#[test]
fn a_condition_that_waits_is_refused() {
    let says = "asks this again each time it gets here, so it can't wait.";
    let f = |body: &str| format!("async func near(): bool {{ await 1fr; true }}\nfunc slow(): bool {{ await 1fr; true }}\nfunc f() {{ {body} }}");
    refuses(&f("once await near() { println(1); }"), "await near()", says);
    refuses(&f("when slow() { println(1); }"), "slow()", says);
    takes(&f("let is_near = await near(); once is_near { await 1s; }"));
}

#[test]
fn what_has_no_object_of_its_own_remembers_nothing() {
    let says = "P004 There is no room for what `once` remembers here, as each copy of a struct is a value of its own.";
    refuses("struct A { n: int, func f() { once this.n > 1 { println(1); } } }", "once", says);
    refuses("struct A { n: int, once func f() { println(this.n); } }", "f", "what `once func` remembers here");
    refuses("class A { public: var n: int = 0; }\nextend A { func f() { when this.n > 1 { println(1); } } }", "when", "`extend` gives an object no fields.");
    takes("class A { public: var n: int = 0; func f() { once this.n > 1 { println(1); } } once func g() { println(this.n); } }");
    // A function has no object, and then the file remembers it.
    takes("var n: int = 0; func f() { when n > 1 { println(1); } } once func g() { println(n); }");
}

#[test]
fn another_thread_keeps_away_from_what_they_remember() {
    for rest in [
        "thread func bad(n: int): int { once n > 1 { println(n); } n }",
        "func between(n: int) { when n > 1 { println(n); } }\nthread func bad(n: int): int { between(n); n }",
        "once func first(): int { 1 }\nthread func bad(n: int): int { first() }",
    ] {
        let all = found(rest);
        assert!(all.iter().any(|(_, message)| message.starts_with("C003")), "{rest} {all:?}");
    }
}

#[test]
fn a_function_that_waits_runs_once_only_as_a_task() {
    let says = "Write `once async func boil`, and each call gives the same task.";
    refuses("once func boil() { await 1s; }", "await 1s", says);
    refuses("func slow() { await 1s; }\nonce func boil() { slow(); }", "slow()", says);
    takes("once async func boil(): int { await 1s; 1 }\nfunc f() { let a: Task<int> = boil(); println(await a); }");
}

#[test]
fn a_loop_has_one_memory_for_all_its_rounds() {
    let doors = "class Door { public: var is_open: bool = false; }\n";
    let f = |body: &str| format!("{doors}func f(doors: list<Door>, n: int) {{ {body} }}");
    let says = "W014 `once` remembers one thing for this line and not one for each `door`";
    refuses(&f("for door in doors { once door.is_open { println(1); } }"), "once", says);
    refuses(&f("for (door in doors) { if n > 1 { when !door.is_open { println(1); } } }"), "when", "`when` remembers one thing");
    takes(&f("for door in doors { once n > 2 { println(door.is_open); } }"));
    takes(&f("once n > 2 { for door in doors { println(door.is_open); } }"));
}

#[test]
fn a_class_that_builds_on_another_one_runs_it_once_too() {
    let on = |base: &str, own: &str| format!("open class A {{ public: open {base} {{ 1 }} }}\nclass B: A {{ public: override {own} {{ 2 }} }}");
    takes(&on("once func go(): int", "once func go(): int"));
    refuses(&on("once func go(): int", "func go(): int"), "go", "`once func`");
    refuses(&on("func go(): int", "once func go(): int"), "go", "'go' runs each time in A, so it can't be a `once func` here.");
}

#[test]
fn only_what_runs_once_can_be_reset() {
    let made = "class Door { public: once func open(): int { 1 } func close() { } var reset: int = 0; func f() { this.open.reset(); } }\n\
                class Clock { public: func reset() { } }\nclass House { public: var open: Clock = Clock(); var door: Door = Door(); }\n\
                once func boil() { }\nonce async func come() { await 1s; }\nfunc cook() { }\n";
    let f = |body: &str| format!("{made}func f(door: Door, house: House) {{ {body} }}");
    takes(&f("boil.reset(); come.reset(); door.open.reset(); house.door.open.reset(); door.open();"));
    takes(&f("let doors = [door]; doors[0].open.reset(); for one in [door, null] { one?.open.reset(); }"));
    // Something else that has the same name.
    takes(&f("house.open.reset(); println(door.reset);"));
    refuses(&f("cook.reset();"), "reset", "T010 `cook` runs each time it is called, so it has nothing to forget. Only a `once func` has `reset()`.");
    refuses(&f("door.close.reset();"), "reset", "`close` runs each time it is called");
    refuses(&f("boil.reset(1);"), "1", "`reset()` takes no values.");
    // It stands behind the name of the function and not behind a value of it.
    assert!(!found(&f("let it = boil; it.reset();")).is_empty());
    assert!(!found(&f("let again = boil.reset; again();")).is_empty());
}
