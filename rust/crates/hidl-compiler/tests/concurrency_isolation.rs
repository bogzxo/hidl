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
        msgs.iter().any(|m| m.contains("cannot capture mutable `var`") && m.contains("x")),
        "unexpected messages: {msgs:?}"
    );
}

#[test]
fn rejects_live_class_instance_sent_to_thread_func() {
    let msgs = compile_err_messages(
        r#"
        class Actor {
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
fn rejects_engine_call_and_module_var_in_par_for() {
    let msgs = compile_err_messages(
        r#"
        var total: int = 0;
        func run(): int {
            par for (i in 0..10) {
                spawn(i);
                total = total + i;
            }
            return total;
        }
        "#,
    );
    assert!(
        msgs.iter().any(|m| m.contains("engine call")),
        "expected engine call diagnostic: {msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("mutable module `var`")),
        "expected module var diagnostic: {msgs:?}"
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
            return b[0] + b.len;
        }
        func main(): dynamic {
            let a = worker(1);
            let b = worker(2);
            let f = freeze([1, 2, 3]);
            let both = all(a, b);
            let first = race(a, b);
            let _a = both.done;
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
