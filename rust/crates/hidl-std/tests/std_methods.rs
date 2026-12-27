//! How scripts reach the library: module aliases, shadowing, bound handle methods,
//! capability gating and recoverable host failures.
use hidl_compiler::{Module, Profile, STD_MODULES, library, try_compile};
use hidl_runtime::{Trap, Value as V, Vm, bindings::Error, vm::Reason};
use hidl_std::{Capabilities, install};
use std::collections::BTreeSet;

const PROFILES: [Profile; 3] = [Profile::Debug, Profile::Dev, Profile::Release];

fn vm(source: &str, profile: Profile, capabilities: Capabilities) -> Vm {
    let program = try_compile(
        &[Module {
            path: "test.hor",
            source,
        }],
        profile,
    )
    .unwrap();
    let mut vm = Vm::load(program).unwrap();
    install(&mut vm, capabilities).unwrap();
    vm
}

fn call(vm: &mut Vm, name: &str, args: &[V]) -> Result<V, Trap> {
    let id = vm.program().lookup("test.hor", name).unwrap();
    vm.call(id, args)
}

fn text(value: &str) -> V {
    V::Text(value.into())
}

#[test]
fn every_alias_names_a_module_of_the_library() {
    let catalog = hidl_std::catalog();
    for module in STD_MODULES {
        assert!(
            catalog.iter().any(|entry| entry.module == *module),
            "{module}"
        );
    }
}

/// `HIDL_WRITE_LISTS=1` writes the lists of the compiler anew. The second one has what only the library itself calls.
#[test]
fn the_compiler_knows_every_function() {
    is_listed(&hidl_std::catalog(), library::FUNCTIONS, "library.txt");
    is_listed(&hidl_std::inside(), library::INSIDE, "inside.txt");
}

#[track_caller]
fn is_listed(functions: &[hidl_std::CatalogEntry], known: &str, file: &str) {
    let mut names: Vec<_> = functions
        .iter()
        .map(|entry| {
            let name = entry.name.strip_prefix("core.").unwrap_or(entry.name);
            let takes: Vec<_> = entry.params.iter().map(|(_, ty)| *ty).collect();
            let more = if entry.variadic { ", .." } else { "" };
            format!("{name}({}{more}) {}", takes.join(", "), entry.result)
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    let list = names.join("\n") + "\n";
    if std::env::var_os("HIDL_WRITE_LISTS").is_some() {
        let path = format!("{}/../hidl-compiler/src/{file}", env!("CARGO_MANIFEST_DIR"));
        std::fs::write(path, list).unwrap();
        return;
    }
    assert!(known.replace("\r\n", "\n") == list, "{file} is old, run this test with HIDL_WRITE_LISTS=1");
}

/// `has_its_parts` in the tests of the modules looks at the values themselves.
#[test]
fn the_compiler_knows_what_the_values_of_the_library_do() {
    let catalog = hidl_std::catalog();
    let kinds = hidl_std::handle_kinds();
    for made in &library::MADE {
        let name = made.name;
        let gives = |result: &str| result.split(['<', '>', ',', '?', ' ']).any(|word| word == name);
        // An error comes from `catch (error)`, and a message from a `WebSocket`, which is written in HIDL.
        let is_elsewhere = [library::ERROR, "WebSocketMessage"].contains(&name);
        assert_eq!(catalog.iter().any(|entry| gives(entry.result)), !is_elsewhere, "what gives a {name}");
        let calls: Vec<_> = made.parts.iter().filter_map(|part| Some((part.name, part.calls()?))).collect();
        for (part, path) in &calls {
            let full = format!("core.{path}");
            let entry = catalog.iter().find(|entry| entry.name == full);
            let first = entry.unwrap_or_else(|| panic!("{name}.{part} calls {path}")).params[0].1;
            assert!([name, "dynamic"].contains(&first), "{path} takes a {first} first and no {name}");
        }
        if let Some((_, methods)) = kinds.iter().find(|(kind, _)| *kind == name) {
            let methods = methods.iter().map(|&(method, export)| (method, export.strip_prefix("core.").unwrap()));
            assert_eq!(calls, methods.collect::<Vec<_>>(), "{name}");
        }
    }
    for (kind, _) in kinds {
        assert!(library::made(kind).is_some(), "{kind}");
    }
    for entry in &catalog {
        let words = entry.result.split(['<', '>', ',', '?', ' ']);
        let named = words.filter(|word| word.starts_with(char::is_uppercase) && *word != "Buffer");
        let unknown: Vec<_> = named.filter(|word| library::made(word).is_none()).collect();
        assert!(unknown.is_empty(), "{} gives {unknown:?}", entry.name);
    }
}

/// A game gets the functions that need no right. The check knows the others, and says so before the game runs.
#[test]
fn the_compiler_knows_what_a_game_has_not() {
    let mut useless: BTreeSet<_> = library::OUTSIDE.into_iter().collect();
    for entry in hidl_std::catalog().into_iter().chain(hidl_std::inside()) {
        let name = entry.name.strip_prefix("core.").unwrap_or(entry.name);
        assert_eq!(library::is_outside(name), !entry.requires.is_empty(), "{name}");
        useless.retain(|outside| *outside != name && *outside != entry.module);
    }
    assert!(useless.is_empty(), "{useless:?} is in no library");
}

#[test]
fn modules_have_short_and_qualified_names() {
    let source = r#"
        func names() => core.json.stringify([
            std.path.stem("a.txt"),
            path.stem("b.txt"),
            core.path.stem("c.txt"),
            std.math.exp(4.0) == math.exp(4.0),
        ]);
        func output() {
            print("a");
            println("b");
            std.println("c");
        }
    "#;
    for profile in PROFILES {
        let mut vm = vm(source, profile, Capabilities::default());
        assert_eq!(
            call(&mut vm, "names", &[]),
            Ok(text(r#"["a","b","c",true]"#)),
            "{profile:?} {:?}",
            vm.fault()
        );
        call(&mut vm, "output", &[]).unwrap();
        assert_eq!(vm.take_output(), "ab\nc\n", "{profile:?}");
    }
}

#[test]
fn declarations_shadow_the_aliases() {
    let source = r#"
        func env() => 3;
        func shadow(regex: int) {
            let time = 5;
            let print = regex;
            env() + time + print
        }
    "#;
    for profile in PROFILES {
        let mut vm = vm(source, profile, Capabilities::default());
        assert_eq!(
            call(&mut vm, "shadow", &[V::Int(10)]),
            Ok(V::Int(18)),
            "{profile:?} {:?}",
            vm.fault()
        );
    }
}

#[test]
fn handle_methods_are_bound_to_their_handle() {
    let source = r#"
        func apply(action: dynamic) => action();
        func methods() {
            let listener = net.tcp_listen("127.0.0.1:0");
            let stored = listener.local_addr;
            let seen = [
                listener.local_addr() == listener.addr,
                stored() == listener.addr,
                apply(listener.local_addr) == listener.addr,
                net.tcp_listener_local_addr(listener) == listener.addr,
            ];
            listener.close();
            let after = try listener.accept(10) else "closed";
            core.json.stringify([seen, after])
        }
    "#;
    for profile in PROFILES {
        let mut capabilities = Capabilities::default();
        capabilities.net = true;
        let mut vm = vm(source, profile, capabilities);
        assert_eq!(
            call(&mut vm, "methods", &[]),
            Ok(text(r#"[[true,true,true,true],"closed"]"#)),
            "{profile:?} {:?}",
            vm.fault()
        );
    }
}

#[test]
fn an_ungranted_function_does_not_exist() {
    let source = r#"
        func pure() => path.stem("a.b");
        func files() => try fs.exists(".") else "denied";
        func others() => core.json.stringify([
            try time.now_ms() else "denied",
            try env.os() else "denied",
            try process.id() else "denied",
            try crypto.random_float() else "denied",
            try ffi.plugin("x") else "denied",
            try net.tcp_listen("127.0.0.1:0") else "denied",
            try path.absolute("a") else "denied",
        ]);
        func unguarded() => fs.exists(".");
    "#;
    for profile in PROFILES {
        let mut sandbox = vm(source, profile, Capabilities::default());
        assert_eq!(call(&mut sandbox, "pure", &[]), Ok(text("a")));
        assert_eq!(
            call(&mut sandbox, "files", &[]),
            Ok(text("denied")),
            "{profile:?} {:?}",
            sandbox.fault()
        );
        assert_eq!(
            call(&mut sandbox, "others", &[]),
            Ok(text(
                r#"["denied","denied","denied","denied","denied","denied","denied"]"#
            )),
            "{profile:?} {:?}",
            sandbox.fault()
        );
        // Only the Debug profile also returns an error; the others return `null` and
        // keep the fault until the tick ends.
        let _ = call(&mut sandbox, "unguarded", &[]);
        assert!(sandbox.fault().is_some(), "{profile:?}");

        let mut capabilities = Capabilities::default();
        capabilities.fs = true;
        let mut granted = vm(source, profile, capabilities);
        assert_eq!(call(&mut granted, "files", &[]), Ok(V::Bool(true)));
    }
}

#[test]
fn host_failures_carry_a_message_and_can_be_recovered() {
    let source = r#"
        func read(file: text) => fs.read_text(file);
        func recover(file: text) => try fs.read_text(file) else "fallback";
    "#;
    let file = text("hidl-std-no-such-file");
    for profile in PROFILES {
        let mut capabilities = Capabilities::default();
        capabilities.fs = true;
        let mut vm = vm(source, profile, capabilities);
        assert_eq!(
            call(&mut vm, "recover", std::slice::from_ref(&file)),
            Ok(text("fallback")),
            "{profile:?} {:?}",
            vm.fault()
        );
        let _ = call(&mut vm, "read", std::slice::from_ref(&file));
        let reason = vm.fault().map(|fault| &fault.reason);
        assert!(
            matches!(
                reason,
                Some(Reason::Host { error: Error::Failed(message), .. })
                    if message.starts_with("fs.read_text: hidl-std-no-such-file")
            ),
            "{profile:?} {reason:?}"
        );
    }
}
