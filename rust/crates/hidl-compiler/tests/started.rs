//! What the check says about `async func`: what a call gives, who may call one, and what begins again in every tick.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

/// Every error and every W013, with the place it stands at.
fn found(source: &str) -> Vec<(String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let told = output.diagnostics.into_iter().filter(|d| d.severity.is_error() || d.code == "W013");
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

const WALK: &str = "async func walk(frames: int): int { await (frames * 1fr); frames }\nthread func far(n: int): int { n }\n";

#[test]
fn a_hook_gives_nothing_back() {
    let hook = |body: &str| format!("behaviour Guard {{ var n: int = 0; {body} }}");
    let says = "gives nothing back, so nobody gets this value. `return;` alone leaves it.";
    refuses(&hook("on tick(dt) { return 3; }"), "3", &format!("T010 `on tick` {says}"));
    refuses(&hook("on ready { if this.n > 1 { return this.n; } }"), "this.n", &format!("T010 `on ready` {says}"));
    takes(&hook("on tick(dt) { if this.n > 1 { return; } this.n += 1; }"));
    takes(&hook("on ready { let twice = (n: int) => { return n * 2; }; this.n = twice(2); }"));
}

#[test]
fn a_call_gives_a_task_of_what_stands_behind_the_colon() {
    let f = |body: &str| format!("{WALK}func f() {{ {body} }}");
    takes(&f("let a: Task<int> = walk(1); let n: int = await a; let b: Task = walk(2); println(b.running && n > 1);"));
    takes(&f("let a = walk(1); a.paused = !a.paused; a.stop(); println(try await a else 0);"));
    takes(&f("let twice = async (n: int) => { await 1fr; n * 2 }; let a: Task<int> = twice(1); println(await a);"));
    refuses(&f("let n: int = walk(1); println(n);"), "walk(1)", "T010 Expected int, found Task<int>.");
    refuses(&f("let a = walk(1); let t: text = await a; println(t);"), "await a", "T010 Expected text, found int.");
    refuses(&f("let a = walk(1); a.running = false;"), "running", "T010 'running' can only be read. `stop()` ends a task");
    refuses(&f("let a = walk(1); a.stop = null;"), "stop", "T010 'stop' is a function and can't be set.");
    refuses("async func one(): Task<int> { await 1fr; 1 }", "Task<int>", "T010 A call of an `async func` gives a task anyway. Write what the task gives, ': int'.");
    refuses("async func one(): Task { await 1fr; }", "Task", "Leave the type out.");
}

/// A call that is over at once and gives a time doesn't wait for that time. The check says so only where it is certain.
#[test]
fn a_time_that_a_call_gives_is_waited_for_by_its_name() {
    let reading = "func reading(line: text): duration => line.length * 100ms;";
    let says = "T010 `await` waits for the call, which is over at once, and not for the time it gives.";
    refuses(&format!("{reading} func f() {{ await reading(\"a\"); println(1); }}"), "await reading(\"a\")", says);
    refuses(&format!("{reading} func f() {{ await (reading(\"a\")); }}"), "await (reading(\"a\"))", says);
    refuses("func short(): duration => max(1, 2) * 1s; func twice(): duration => short() * 2; func f() { await twice(); }", "await twice()", says);
    refuses("class A { func pause(): frames => 3fr; func f() { await this.pause(); } }", "await this.pause()", says);
    for body in ["let time = reading(\"a\"); await time;", "await (reading(\"a\") + 0ms);", "let time = await reading(\"a\"); println(time);", "await 2s;"] {
        takes(&format!("{reading} func f() {{ {body} }}"));
    }
    takes("func slow(): duration { await 1fr; 2s } func f() { await slow(); }");
    takes("func slow(): duration { await 1fr; 2s } func behind(): duration => slow(); func f() { await behind(); }");
    takes("func given(from: () => duration): duration => from(); func f() { await given(() => 1s); }");
    takes("class A { public: open func pause(): duration => 1s; } class B: A { public: override func pause(): duration { await 1fr; 1s } } func f(a: A) { await a.pause(); }");
    takes("async func walk(): duration { await 1fr; 2s } func f() { await walk(); }");
}

#[test]
fn only_what_runs_on_this_thread_can_be_paused() {
    let f = |body: &str| format!("{WALK}func f() {{ {body} }}");
    let says = "T010 A `thread func` runs on another core and can't be paused. Pause the `async func` that waits for it.";
    refuses(&f("let a = far(1); a.paused = true;"), "a.paused", says);
    refuses(&f("far(1).paused = true;"), "far(1).paused", says);
    takes(&f("let a = far(1); a.stop(); println(a.paused || a.running);"));
}

#[test]
fn a_thread_func_starts_none_of_them() {
    let says = "C003 `walk` is an `async func`, which runs on the thread of the program, and no `thread func` can start it.";
    let one = |rest: &str| found(&format!("{WALK}{rest}"));
    for rest in [
        "thread func bad(): int { walk(1); 1 }",
        "func between() { walk(1); }\nthread func bad(): int { between(); 1 }",
        "func bad(): list<int> => par map([1, 2], n => { walk(n); n });",
    ] {
        let all = one(rest);
        assert!(all.iter().any(|(_, message)| message.starts_with(says)), "{rest} {all:?}");
    }
    takes(&format!("{WALK}async func good(): int {{ await far(1) }}"));
}

#[test]
fn a_class_that_builds_on_another_one_keeps_what_a_call_gives() {
    let on = |base: &str, own: &str| format!("open class A {{ public: open {base} {{ 1 }} }}\nclass B: A {{ public: override {own} {{ 2 }} }}");
    takes(&on("async func go(): int", "async func go(): int"));
    refuses(&on("async func go(): int", "func go(): int"), "go", "T010 'go' is an `async func` in A, and has to be one here too.");
    refuses(&on("func go(): int", "async func go(): int"), "go", "T010 'go' is a plain `func` in A, and has to be one here too.");
    refuses(&on("thread func go(): int", "async func go(): int"), "go", "T010 'go' is a `thread func` in A, and has to be one here too.");
    let asks = |asks: &str, own: &str| format!("interface I {{ {asks}; }}\nclass B: I {{ public: {own} {{ 2 }} }}\nfunc f(it: I) {{ println(it.go()); }}");
    takes(&asks("async func go(): int", "async func go(): int"));
    refuses(&asks("async func go(): int", "func go(): int"), "go", "T010 I asks for an `async func` 'go', and has to get one.");
    refuses(&asks("func go(): int", "async func go(): int"), "go", "T010 I asks for a plain `func` 'go', and has to get one.");
}

/// One more of them sixty times a second is hardly ever meant, and nothing tells of it while the game runs.
#[test]
fn what_begins_again_in_every_tick_gets_a_hint() {
    let game = |hook: &str| {
        format!(
            "{WALK}behaviour Guard {{\n    var round: Task? = null;\n    var is_near: bool = false;\n    {hook}\n    func rest() {{ await 1s; this.is_near = false; }}
             async func patrol() {{ await 1s; }}\n    func looks() {{ if this.is_near {{ await 1s; }} }}\n    func turns() {{ this.rest(); }}\n    async func at_once() {{ this.is_near = true; }}\n}}"
        )
    };
    let says = "begins it again each time, while the ones before still run. Call it behind a condition, or in `on ready`.";
    for (hook, place, name) in [
        ("on tick(dt) { this.patrol(); }", "this.patrol()", "patrol"),
        ("on fixed_tick(dt) { this.round = this.patrol(); }", "this.patrol()", "patrol"),
        ("on fixed_tick(dt) { this.rest(); }", "this.rest()", "rest"),
        // It waits because it calls one that does.
        ("on fixed_tick(dt) { this.turns(); }", "this.turns()", "turns"),
        ("on tick(dt) { walk(2); }", "walk(2)", "walk"),
        ("on tick(dt) { this.is_near && this.is_near; if this.is_near { println(1); } this.patrol(); }", "this.patrol()", "patrol"),
    ] {
        let source = game(hook);
        let all: Vec<_> = found(&source).into_iter().filter(|(_, message)| message.starts_with("W013")).collect();
        let [(at, message)] = &all[..] else { panic!("{hook}\n{all:?}") };
        assert_eq!(at, place, "{hook} {message}");
        assert!(message.contains(&format!("W013 `{name}` waits, and `on ")) && message.contains(says), "{hook} {message}");
    }
    for hook in [
        "on ready { this.patrol(); }",
        "on tick(dt) { if this.is_near { this.patrol(); } }",
        "on tick(dt) { if !this.is_near { return; } this.patrol(); }",
        "on tick(dt) { this.is_near && walk(1).running; }",
        "on tick(dt) { let go = () => { this.patrol(); }; if this.is_near { go(); } }",
        "on tick(dt) { for i in 0..3 { if this.is_near { this.patrol(); } } }",
        // Neither of them waits each time, and one on another core holds up nobody.
        "on tick(dt) { this.looks(); this.at_once(); far(1); }",
    ] {
        let source = game(hook);
        let all: Vec<_> = found(&source).into_iter().filter(|(_, message)| message.starts_with("W013")).collect();
        assert_eq!(all, [], "{hook}");
    }
}
