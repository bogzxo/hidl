//! What the check says about `on change health(old)`: which variables can have one, what it is given, and what never runs or
//! never ends.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

/// Every error, W015 and W016, with the place it stands at.
fn found(source: &str) -> Vec<(String, String)> {
    let output = compile_report(&[Module { path: "t.hor", source }], Profile::Debug, TypingMode::Checked);
    let told = output.diagnostics.into_iter().filter(|d| d.severity.is_error() || matches!(&*d.code, "W015" | "W016"));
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

/// A class with a variable of each kind and `hook` in it.
fn class(hook: &str) -> String {
    format!(
        "open class Base {{ public: var life: int = 3; let id: int = 1; private: var own: int = 1; public: func f() {{ this.own += 1; }} }}\n\
         class A(size: int): Base {{ public: var n: int = size; var name: text? = null; var items: list<int> = []; let fixed: int = 1;\n\
         static var most: int = 1; twice: int => this.n * 2; {hook} }}"
    )
}

#[test]
fn a_hook_is_for_a_variable_that_can_change() {
    for hook in [
        "on change n(old) { println(old + 1); }",
        "on change n { println(this.n); }",
        "on change life(old) { println(old + 1); }",
        "on change name(old) { println(old ?? \"none\"); }",
        "on change items(old) { println(old.length); } func g() { this.items = []; }",
    ] {
        takes(&class(hook));
    }
    let on = |of: &str| class(&format!("on change {of} {{ }}"));
    refuses(&on("lif"), "lif", "R001 A has no variable 'lif'");
    refuses(&on("own"), "own", "R002");
    refuses(&on("fixed"), "fixed", "T010 'fixed' never changes. Write `var` in front of it if it does.");
    refuses(&on("id"), "id", "T010 'id' never changes.");
    refuses(&on("most"), "most", "T010 'most' is static, so it belongs to no object, and a hook does.");
    refuses(&on("twice"), "twice", "T010 'twice' is worked out each time somebody reads it.");
    refuses(&on("f"), "f", "T010 'f' is no variable");
    refuses(&on("size"), "size", "T010 'size' is only there while the object is made.");
}

#[test]
fn a_variable_has_one_hook_in_a_class() {
    refuses(&class("on change n { } on change n(old) { }"), "n", "R003 There is a hook for 'n' already. Put both into one.");
    takes("open class A { public: var n: int = 1; on change n { } }\nclass B: A { on change n { } }");
}

#[test]
fn the_value_from_before_has_the_type_of_the_variable() {
    takes(&class("on change n(old: int) { println(old); }"));
    refuses(&class("on change n(old: text) { println(old); }"), "old: text", "T010 'old' is what 'n' was before, and that is int. Leave the type out.");
    refuses(&class("on change n(old) { let t: text = old; println(t); }"), "old", "T010 Expected text, found int.");
    refuses(&class("on change name(old) { println(old.length); }"), "old.length", "T016 'old' may be null here.");
    refuses(&class("on change n(old) { old.nothing(); }"), "old.nothing", "T010");
}

#[test]
fn a_hook_that_never_runs_or_never_ends_gets_a_hint() {
    let says = "W016 This never runs, as nothing gives 'items' another value.";
    refuses(&class("on change items { println(1); } func g() { this.items.push(1); }"), "items", says);
    takes(&class("on change items { println(1); }\n}\nfunc g(a: A) { a.items = [1];"));
    let says = "W015 Behind an `await` this calls `on change n` again, which may go round for ever.";
    refuses(&class("on change n { await 1s; this.n = 0; }"), "this.n = 0;", says);
    refuses(&class("on change n { await 1s; this.n -= 1; }"), "this.n -= 1;", says);
    takes(&class("on change n { this.n = 0; await 1s; this.name = \"a\"; }"));
}

/// A `thread func` has objects of its own, and nothing in there can go on beside it.
#[test]
fn an_object_with_a_hook_in_another_thread() {
    let of = |body: &str| {
        format!("class A {{ public: var n: int = 1; on change n {{ {body} }} }}\nthread func far(): int {{ let a = A(); a.n = 2; a.n }}")
    };
    takes(&of("this.n = 5;"));
    let says = "C003 `on change n` of `A` waits, and nothing goes on beside a `thread func`.";
    let refused = |source: &str| {
        let all = found(source);
        assert!(all.iter().any(|(_, message)| message.starts_with(says)), "{source}\n{all:?}");
    };
    refused(&of("await 1s;"));
    refused(&format!("func slow() {{ await 1s; }}\n{}", of("slow();")));
    // Also in a function that the thread only calls.
    refused("class A { public: var n: int = 1; on change n { await 1s; } }\nfunc made(): int { let a = A(); a.n = 2; a.n }\nthread func far(): int => made();");
    takes("class A { public: var n: int = 1; on change n { await 1s; } }\nfunc made(): int { let a = A(); a.n = 2; a.n }\nthread func far(): int => 1;\nfunc g(): int => made();");
}
