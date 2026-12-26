use hidl_compiler::{Module, Profile, compile, isolation, resolve};

fn compile_err_messages(src: &str) -> Vec<String> {
    let program = compile(&[Module { path: "main.hor", source: src }], Profile::Dev);
    match program.error() {
        Some(hidl_compiler::bytecode::CompileError::Type(diags)) => {
            diags.iter().map(|d| d.message.clone()).collect()
        }
        Some(other) => panic!("expected CompileError::Type with isolation diagnostics, got {other:?}"),
        None => panic!("expected compile failure for:\n{src}"),
    }
}

fn compile_ok(src: &str) -> hidl_compiler::Program {
    let program = compile(&[Module { path: "main.hor", source: src }], Profile::Dev);
    assert!(
        program.error().is_none(),
        "expected compile success, got {:?} for:\n{src}",
        program.error()
    );
    program
}

#[test]
fn rejects_direct_engine_call_in_thread_func() {
    let msgs = compile_err_messages(
        r#"
        thread func bad(): int {
            spawn(1);
            return 0;
        }
        "#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("is an engine call and cannot run on a worker")),
        "unexpected messages: {msgs:?}"
    );
}

#[test]
fn rejects_transitive_engine_call_through_unannotated_helper() {
    let msgs = compile_err_messages(
        r#"
        func helper() {
            destroy(42);
        }
        thread func bad(): int {
            helper();
            return 0;
        }
        "#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("destroy") && m.contains("engine call")),
        "unexpected messages: {msgs:?}"
    );
}

#[test]
fn rejects_ambient_me_inside_thread_func() {
    let msgs = compile_err_messages(
        r#"
        thread func bad(): int {
            let x = me.hp;
            return 0;
        }
        "#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("me") && (m.contains("ambient") || m.contains("engine"))),
        "unexpected messages: {msgs:?}"
    );
}

#[test]
fn rejects_module_var_direct_and_transitive_in_thread_func() {
    let msgs = compile_err_messages(
        r#"
        var counter: int = 0;
        func bump(): int {
            counter = counter + 1;
            return counter;
        }
        thread func bad(): int {
            return bump();
        }
        "#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("counter") && m.contains("mutable module `var`")),
        "unexpected messages: {msgs:?}"
    );
}

#[test]
fn rejects_var_capturing_thread_lambda() {
    let msgs = compile_err_messages(
        r#"
        func outer(): int {
            var x: int = 1;
            let f = thread (y: int) => x + y;
            return 0;
        }
        "#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("can't use `x` from the function around it")),
        "unexpected messages: {msgs:?}"
    );
}

#[test]
fn rejects_live_class_instance_sent_to_thread_func() {
    let msgs = compile_err_messages(
        r#"
        class Actor { public:
            var hp: int = 100;
        }
        thread func inspect(a: dynamic): int {
            return 1;
        }
        func run(): int {
            let actor = Actor { hp: 50 };
            let t = inspect(actor);
            return 0;
        }
        "#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("live") && m.contains("class")),
        "unexpected messages: {msgs:?}"
    );
}

#[test]
fn accepts_unannotated_pure_helper_called_from_thread_func() {
    let prog = compile_ok(
        r#"
        func double(n: int): int {
            return n * 2;
        }
        func helper(n: int): int {
            return double(n) + 1;
        }
        thread func compute(x: int): int {
            return helper(x);
        }
        func start(x: int): dynamic {
            return compute(x);
        }
        "#,
    );
    let compute = prog.lookup("main.hor", "compute").expect("compute fn");
    assert!(prog.is_thread_function(compute));
}

#[test]
fn accepts_effect_binding_inside_thread_func() {
    let _ = compile_ok(
        r#"
        thread func load(path: text): int {
            let _ = path;
            return 42;
        }
        "#,
    );
}

#[test]
fn parses_and_compiles_full_concurrency_syntax() {
    let _ = compile_ok(
        r#"
        thread func worker(n: int): int {
            let b = Buffer<u8>(64);
            b[0] = n;
            return b[0] + b.length;
        }
        func main(): dynamic {
            let a = worker(1);
            let b = worker(2);
            let f = freeze([1, 2, 3]);
            let both = all(a, b);
            let first = race(a, b);
            let _a = both.running;
            let _b = first;
            return f[0];
        }
        func with_timeouts(t: dynamic): dynamic {
            let x = try await t within 60fr else -1;
            return x;
        }
        "#,
    );
}

#[test]
fn emits_implicit_freeze_hints_for_mutable_containers() {
    let src = r#"
        thread func sum_list(xs: dynamic): int {
            return 0;
        }
        func caller(): dynamic {
            let items = [1, 2, 3];
            return sum_list(items);
        }
    "#;
    let res = resolve(&[Module { path: "main.hor", source: src }]);
    let hints = isolation::implicit_freeze_hints(&res);
    assert!(
        !hints.is_empty(),
        "expected implicit freeze copy inlay hint for mutable list passed to thread func"
    );
    assert!(hints[0].label.contains("implicit freeze copy"));
}

const DOOR: &str = "open class Door {\npublic:\n    var width: int = 2;\n    func size(times: int): int { this.width * times }\n    MEMBER\n}\n";

/// What is told of a program with `member` in the class above and `rest` below it, and the line and the text it is told for.
fn told(member: &str, rest: &str) -> Vec<String> {
    let source = format!("{}{rest}\n", DOOR.replace("MEMBER", member));
    let program = compile(&[Module { path: "main.hor", source: &source }], Profile::Dev);
    match program.error() {
        None => vec![],
        Some(hidl_compiler::bytecode::CompileError::Type(all)) => {
            all.iter().map(|one| format!("{} {}", one.code, one.site.span.text(&source).unwrap())).collect()
        }
        Some(other) => panic!("{other:?}"),
    }
}

/// Each of these passed the check and stopped the game with `Invalid operation for these values`.
#[test]
fn a_thread_gets_no_object() {
    for (member, says) in [
        ("thread func far(): int { this.width }", "this"),
        ("thread func far(): int { this.width = 3; this.width }", "this"),
        ("thread func far(): int { let more = n => n + this.width; more(1) }", "this"),
        ("func far(): int { let work = thread (n: int) => n + this.width; await work(1) }", "this"),
        ("func far(): list<int> { par map([1, 2], n => n + this.width) }", "this"),
        ("func far(): list<int> { par map([1, 2], this.size) }", "this.size"),
        ("func far(): int { await work(this) }", "this"),
    ] {
        assert_eq!(told(member, "thread func work(of: dynamic): int { 1 }"), [format!("C001 {says}")], "{member}");
    }
    for (rest, says) in [
        ("extend Door {\n    thread func far(): int { this.width }\n}", "this"),
        ("class Gate: Door {\npublic:\n    thread func far(): int { base.size(2) }\n}", "base"),
        ("thread func far(door: Door): int { door.width }\nfunc go() { let door = Door(); println(await far(door)); }", "Door"),
        ("thread func far(doors: list<Door>): int { doors.length }", "list<Door>"),
        ("thread func far(door: Door?): int { door == null ? 1 : 2 }", "Door?"),
        ("thread func far(): Door { Door() }", "Door"),
        ("func go(): Task<int> { let work = thread (door: Door) => 1; work(Door()) }", "Door"),
    ] {
        assert_eq!(told("", rest), [format!("C001 {says}")], "{rest}");
    }
}

/// These ran before and run now.
#[test]
fn a_thread_gets_values_and_makes_objects_of_its_own() {
    for member in [
        "thread func far(width: int): int { width * 2 }\n    func go(): int { await this.far(this.width) }",
        "thread func far(): int { let door = Door(); door.width = 4; door.size(2) }",
        "static thread func far(n: int): int { n + 1 }",
        "func far(): list<int> { let width = this.width; [1, 2].map(n => n * width) }",
        "thread func far(base: int): int { base + 1 }",
    ] {
        assert_eq!(told(member, "").join("\n"), "", "{member}");
    }
    for rest in [
        "struct Part {\n    width: int,\n    thread func far(): int { this.width * 2 }\n}",
        "struct Part { width: int }\nthread func far(parts: list<Part>): Part { parts[0] }",
        "func go(): list<int> { par map([1, 2], Door.size_of) }\nextend Door {\n    func other(): int { this.width }\n}",
    ] {
        let member = if rest.contains("size_of") { "static func size_of(n: int): int { n * 2 }" } else { "" };
        assert_eq!(told(member, rest).join("\n"), "", "{rest}");
    }
}

/// It stopped the game with `script awaiting completion`.
#[test]
fn a_thread_waits_for_no_time() {
    for (rest, says) in [
        ("thread func far(): int { await 5ms; 3 }", "await 5ms"),
        ("func rest() { await 2fr; }\nthread func far(): int { rest(); 3 }", "await 2fr"),
        ("func go(): list<int> { par map([1, 2], n => { await 1s; n }) }", "par map([1, 2], n => { await 1s; n })"),
    ] {
        assert_eq!(told("", rest), [format!("C003 {says}")], "{rest}");
    }
    for rest in ["thread func one(): int { 1 }\nthread func far(): int { await one() }", "thread func one(): int { 1 }\nfunc go(): int { await 5ms; await one() }"] {
        assert_eq!(told("", rest).join("\n"), "", "{rest}");
    }
}
