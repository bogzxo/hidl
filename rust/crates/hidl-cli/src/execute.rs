//! Link static entry references before running any initializer.
use hidl_compiler::{
    Profile, Program, Resolution, Slot,
    TypingMode,
    bytecode::{CompileError, compile_debug_with, compile_resolved_with},
    mir::{Element, FnId, LowerError, Type},
    packages::Visibility,
};
use hidl_runtime::{Trap, Value, Vm};
use hidl_syntax::NodeKind;
use std::{io::Write, rc::Rc, sync::Arc};

pub(crate) fn compile(
    res: &Resolution<'_>,
    debug: bool,
    profile: Profile,
    typing: TypingMode,
) -> Result<Program, String> {
    let program = super::timed("compile", || match debug {
        true => compile_debug_with(res, typing),
        false => compile_resolved_with(res, profile, typing),
    });
    program.map_err(|err| refused(res, err))
}
/// What is wrong with scripts that don't compile.
fn refused(res: &Resolution<'_>, err: CompileError) -> String {
    match err {
        CompileError::Shape(d) | CompileError::Type(d) => super::diagnostics(res, &d)
            .err()
            .unwrap_or_else(|| "compilation failed".into()),
        CompileError::Lower(LowerError::Unsupported(site, why)) => {
            let file = &res.files[site.file];
            let (line, col) = super::line_col(file.source, site.span.start);
            format!("{}:{line}:{col}: {why}", file.path)
        }
        other => format!("compilation failed: {other:?}"),
    }
}
/// What is wrong with a function that the program is started by, at its name.
fn at(file: &hidl_compiler::File<'_>, span: hidl_syntax::Span, message: &str) -> String {
    let (line, col) = super::line_col(file.source, span.start);
    format!("{}:{line}:{col}: {message}", crate::terminal::shown(&file.path))
}
pub(crate) struct Launch {
    pub program: Arc<Program>,
    pub entry: Option<FnId>,
    tests: Vec<FnId>,
}
/// The typing of the project that is started, whatever those that it uses say.
pub(crate) fn typing_of(res: &Resolution<'_>, root: &str) -> TypingMode {
    let started = res.project.as_ref().and_then(|project| project.manifests.values().find(|m| m.path == root));
    started.and_then(|manifest| manifest.typing).unwrap_or_default()
}
pub(crate) fn link(
    res: &Resolution<'_>,
    root: &str,
    mode: &str,
    profile: Profile,
) -> Result<Launch, String> {
    link_as(res, root, mode, profile, typing_of(res, root))
}
/// [`link`] with the typing that the command line asks for.
pub(crate) fn link_as(
    res: &Resolution<'_>,
    root: &str,
    mode: &str,
    profile: Profile,
    typing: TypingMode,
) -> Result<Launch, String> {
    let program = Arc::new(compile(res, mode == "debug", profile, typing)?);
    link_program(res, root, mode, program)
}
pub(crate) fn link_program(
    res: &Resolution<'_>,
    root: &str,
    mode: &str,
    program: Arc<Program>,
) -> Result<Launch, String> {
    let manifest = res
        .project
        .as_ref()
        .map(|p| {
            p.manifests
                .values()
                .find(|m| m.path == root)
                .ok_or("Root project not found")
        })
        .transpose()?;
    let requested = manifest.and_then(|m| m.entry.as_ref());
    let functions: std::collections::BTreeMap<_, _> = program
        .mir()
        .functions
        .iter()
        .filter(|(_, func)| func.parent.is_none())
        .map(|(id, func)| {
            (
                (func.source.0 as usize, func.span.start, func.name.as_str()),
                id,
            )
        })
        .collect();
    let mut entry = None;
    let mut tests = vec![];
    for (file, f) in res.files.iter().enumerate() {
        if let (Some(p), Some(m)) = (&res.project, manifest) {
            if p.packages[file] != m.name {
                continue;
            }
        } else if f.path != root {
            continue;
        }
        for (index, b) in res.frames[file].slots.iter().enumerate() {
            let target = if let Some(p) = &res.project {
                requested
                    .is_some_and(|(name, _)| name == &format!("{}.{}", p.namespaces[file], b.name))
            } else {
                b.name == "main"
            };
            let test = b.name.starts_with("test_");
            if !target && !test {
                continue;
            }
            let node = &f.ast.nodes[b.node];
            if node.kind != NodeKind::Function {
                if target {
                    let message = format!("error[T007]: The program starts with '{}', which has to be a function.", b.name);
                    return Err(at(f, b.site.span, &message));
                }
                continue;
            }
            let &id = functions
                .get(&(file, node.span.start, b.name.as_str()))
                .ok_or("missing compiled function")?;
            let signature = program.entry(id).ok_or("invalid function ID")?;
            if target {
                if let Some(p) = &res.project
                    && p.visibility.get(&Slot { frame: file, index }) == Some(&Visibility::Private)
                {
                    let message = "error[R002]: The program starts with this function, so it can't be `private`.";
                    return Err(at(f, b.site.span, message));
                }
                let takes = signature.params.is_empty() || signature.params == [Type::List(Element::Text)];
                // What a function gives that doesn't say so, as `func main() => play();`, is of no use to anybody.
                let says = node.children.iter().any(|&child| f.ast.nodes[child].kind == NodeKind::Type);
                if !takes || says && !matches!(signature.result, Type::Int | Type::Unit) {
                    let message = format!(
                        "error[T007]: The program starts with this function. Write `func {0}()`, or `func {0}(args: \
                         list<text>): int` for the words behind its name and the number it ends with.",
                        b.name
                    );
                    return Err(at(f, b.site.span, &message));
                }
                entry = Some(id);
            }
            if test && mode == "test" {
                if !signature.params.is_empty() || signature.result != Type::Bool {
                    let message = format!("error[T007]: A test takes nothing and says whether it went well. Write `func {}(): bool`.", b.name);
                    return Err(at(f, b.site.span, &message));
                }
                tests.push(id);
            }
        }
    }
    if let Some((name, _)) = requested
        && entry.is_none()
    {
        let root = crate::terminal::shown(root);
        return Err(format!(
            "{root}: error[R001]: The program starts with '{name}', which isn't in the project. Write the function, or \
             the name of the right one behind `entry:`"
        ));
    }
    if manifest.is_some() && matches!(mode, "run" | "debug") && entry.is_none() {
        let namespace = manifest.map_or("Shop.Main".into(), |m| format!("{}.Main", m.name));
        let root = crate::terminal::shown(root);
        return Err(format!("{root} doesn't say where to begin. Write `entry: {namespace}.main,` into it, for a function `main`"));
    }
    Ok(Launch {
        program,
        entry,
        tests,
    })
}
pub(crate) fn machine(program: &Arc<Program>) -> Result<Vm, String> {
    machine_with(program, limits())
}
/// What a program may take that somebody started by hand. It runs until it is over or until Ctrl+C, as one from
/// `hidl build` does. Its memory has an end, or a mistake would take all that the computer has.
pub(crate) fn limits() -> hidl_runtime::vm::Limits {
    hidl_runtime::vm::Limits { steps: u64::MAX, heap_bytes: 4 << 30, ..Default::default() }
}
/// What the program about to run may touch, decided by its manifest and the command line.
#[derive(Clone)]
pub(crate) struct Grant {
    /// `--sandbox`: the pure modules only, whatever the manifest says.
    pub sandbox: bool,
    /// The capability names of the manifest's `uses:`; `None` grants everything.
    pub uses: Option<Vec<String>>,
    /// The project folder, where `ffi.plugin` looks for libraries.
    pub root: Option<std::path::PathBuf>,
}

static GRANT: std::sync::Mutex<Grant> = std::sync::Mutex::new(Grant {
    sandbox: false,
    uses: None,
    root: None,
});

pub(crate) fn set_grant(grant: Grant) {
    *GRANT.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = grant;
}

fn capabilities(grant: &Grant) -> Result<hidl_std::Capabilities, String> {
    if grant.sandbox {
        return Ok(hidl_std::Capabilities::sandboxed());
    }
    let Some(names) = &grant.uses else {
        return Ok(hidl_std::Capabilities::full());
    };
    let (mut capabilities, unknown) =
        hidl_std::Capabilities::from_names(names.iter().map(String::as_str));
    if !unknown.is_empty() {
        return Err(format!(
            "R001 unknown capability in `uses`: {}",
            unknown.join(", ")
        ));
    }
    // The program is run by its author: the sandbox data limits do not apply.
    capabilities.limits = Some(hidl_std::Limits::HOST);
    Ok(capabilities)
}

pub(crate) fn machine_with(
    program: &Arc<Program>,
    limits: hidl_runtime::vm::Limits,
) -> Result<Vm, String> {
    let grant = GRANT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    hidl_std::set_project_root(grant.root.clone());
    install(program, limits, capabilities(&grant)?)
}

/// A machine whose library cannot reach outside the process, for recording and replay.
pub(crate) fn machine_isolated(program: &Arc<Program>) -> Result<Vm, String> {
    install(
        program,
        Default::default(),
        hidl_std::Capabilities::desktop(),
    )
}

fn install(
    program: &Arc<Program>,
    limits: hidl_runtime::vm::Limits,
    capabilities: hidl_std::Capabilities,
) -> Result<Vm, String> {
    let mut vm = Vm::from_shared_arc(program.clone(), limits).map_err(|e| e.to_string())?;
    hidl_std::install(&mut vm, capabilities).map_err(|e| format!("install core+ui: {e:?}"))?;
    // `max(a, b)`, `clamp(..)` and the like, as in a game.
    let math = vm.bindings_mut().install_math();
    math.map_err(|e| format!("install math: {e:?}"))?;
    Ok(vm)
}

/// Keep serving after the entry function has returned, when it registered a server.
/// What the handlers print reaches `out` after each round of requests.
fn serve(vm: &mut Vm, out: &mut dyn Write) -> Result<(), String> {
    let mut written = Ok(());
    let served = hidl_std::run_event_loop_with(vm, |vm| {
        if written.is_ok() {
            written = write_output(vm, out);
        }
    });
    let last = write_output(vm, out);
    if let Some(f) = vm.fault() {
        return Err(format_fault(vm.program(), f));
    }
    served.and(written).and(last)
}
pub(crate) fn arguments(
    vm: &mut Vm,
    id: Option<FnId>,
    args: &[String],
) -> Result<Vec<Value>, String> {
    hidl_std::env::set_script_args(args.to_vec());
    if id.is_some_and(|id| vm.program().entry(id).is_some_and(|e| !e.params.is_empty())) {
        let items = args
            .iter()
            .map(|s| Value::Text(s.as_str().into()))
            .collect();
        return Ok(vec![Value::List(
            vm.heap_mut().list_from(items).map_err(|e| e.to_string())?,
        )]);
    }
    if !args.is_empty() {
        return Err("This script takes no arguments".into());
    }
    Ok(vec![])
}
pub(crate) fn format_fault(program: &Program, f: &hidl_runtime::Fault) -> String {
    if let Some(file) = program
        .mir()
        .files
        .get(hidl_compiler::mir::Source(f.site.file as u32))
    {
        let (_, col) = super::line_col(&file.text, f.site.span.start);
        let mut message = format!(
            "{}:{}:{col}: error[{}]: {}",
            crate::terminal::shown(&file.path),
            f.line,
            f.reason.code(),
            hidl_debug::describe_reason(&f.reason)
        );
        if let Some(s) = super::snippet(&file.text, f.site.span.start, f.site.span.end) {
            message.push('\n');
            message.push_str(&s);
        }
        message
    } else {
        format!(
            "error[{}]: {}",
            f.reason.code(),
            hidl_debug::describe_reason(&f.reason)
        )
    }
}

/// Run an entry with its compiled functions native and the rest interpreted.
/// Arguments, timers, output and faults are the VM's in both cases.
pub(crate) fn invoke_loaded_aot(
    loaded: &hidl_aot::LoadedAotImage,
    entry: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
) -> Result<Value, String> {
    if let Some(why) = loaded.fallback() {
        eprintln!("Running interpreted: {why}");
    }
    let mut vm = machine(loaded.program())?;
    vm.heap_mut().seed_random(hidl_std::math::any_seed());
    loaded.install(&mut vm);
    invoke_on(vm, entry, args, out)
}

pub(crate) fn invoke_aot(
    program: &Program,
    entry: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
) -> Result<Value, String> {
    let report = hidl_aot::compile_aot_image(program)?;
    let loaded = hidl_aot::LoadedAotImage::from_bytes(&report.image_bytes)?;
    invoke_loaded_aot(&loaded, entry, args, out)
}

/// [`invoke`] on the bytecode VM alone, to compare compiled code with.
pub(crate) fn interpret(
    program: &Arc<Program>,
    id: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
) -> Result<Value, String> {
    invoke_on(machine(program)?, id, args, out)
}

/// Run the entry function, then serve whatever it registered. The functions are
/// compiled meanwhile.
pub(crate) fn invoke(
    program: &Arc<Program>,
    id: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
) -> Result<Value, String> {
    let mut vm = machine(program)?;
    vm.compile_with(Arc::new(hidl_native::Compiler));
    // Most scripts are compiled in a few milliseconds, and one that is a
    // single long loop only gets there before it starts.
    vm.await_native(std::time::Duration::from_millis(20));
    invoke_on(vm, id, args, out)
}
fn invoke_on(
    mut vm: Vm,
    id: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
) -> Result<Value, String> {
    vm.heap_mut().seed_random(hidl_std::math::any_seed());
    let value = call(&mut vm, id, args, out, true)?;
    serve(&mut vm, out)?;
    Ok(value)
}

/// Run `id`, or only the module initialisers without one, to completion. What the
/// script printed goes to `out`, also when it faults. Tests use this: they do not
/// stay behind to serve, and don't wait for a timer unless `real` says so.
fn call(
    vm: &mut Vm,
    id: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
    real: bool,
) -> Result<Value, String> {
    let args = arguments(vm, id, args)?;
    let result = match id {
        Some(id) if !real => vm.call_alone(id, &args),
        Some(id) => vm.call(id, &args),
        None => vm.initialize(),
    };
    let result = drive_waits(vm, result, out, real);
    write_output(vm, out)?;
    if let Some(f) = vm.fault() {
        return Err(format_fault(vm.program(), f));
    }
    match result {
        Ok(value) => Ok(value),
        Err(Trap::Suspended(_)) => Err("Script suspended without a task host".into()),
        Err(other) => Err(other.to_string()),
    }
}
/// `read_line` of a program that runs in a terminal. A question printed before it has to be there first.
pub(crate) fn ask_the_terminal() {
    hidl_std::read_lines_with(|output| {
        let mut out = std::io::stdout();
        // A closed pipe is reported by the last write.
        let _ = out.write_all(output.as_bytes()).and_then(|()| out.flush());
        let mut line = String::new();
        let read = std::io::stdin().read_line(&mut line).ok()?;
        (read > 0).then(|| line.trim_end_matches(['\r', '\n']).to_owned())
    });
}

fn write_output(vm: &mut Vm, out: &mut dyn Write) -> Result<(), String> {
    // What a finished task printed comes with it.
    vm.deliver_completed_tasks(vm.current_tick());
    let dropped = vm.heap().output_dropped();
    out.write_all(vm.take_output().as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| format!("script output: {e}"))?;
    if dropped > 0 {
        eprintln!("{dropped} script output writes were dropped, too much at once");
    }
    for failure in vm.unheard_failures(true) {
        eprintln!("{failure}");
    }
    Ok(())
}
/// Resume an entry suspended on a timer or on a `thread func` task until it
/// returns, faults, or waits on something only a task host could complete.
/// Timers take their time only if `real` says so. A frame is a sixtieth of a second.
fn drive_waits(
    vm: &mut Vm,
    mut result: Result<Value, Trap>,
    out: &mut dyn Write,
    real: bool,
) -> Result<Value, Trap> {
    use hidl_runtime::vm::TimerDelay;
    use std::time::{Duration, Instant};

    while let Err(Trap::Suspended(handle)) = result {
        // The clocks stood still while the script ran, and what was slept below is counted already.
        let mut since = Instant::now();
        // A closed pipe is reported by the last write.
        let _ = out.write_all(vm.take_output().as_bytes());
        let _ = out.flush();
        if vm.awaits_task(handle) || vm.has_started() {
            result = loop {
                // What was started beside this one is through, and this one goes on waiting for its time.
                if !vm.awaits_task(handle) && !vm.has_started() {
                    break Err(Trap::Suspended(handle));
                }
                match vm.poll_task_waiter_unhosted(handle, &mut since) {
                    Ok(Some(resumed)) => break resumed,
                    // Nobody looks at a mistake in a call that was started beside this one, so it is that task's.
                    Err(_) if vm.fail_started() => continue,
                    done => done?,
                };
                if real || !vm.skip_to_started()? {
                    std::thread::sleep(Duration::from_micros(200));
                }
            };
            continue;
        }
        let delay = vm.timer_delay(handle)?;
        if real && let Some(delay) = delay {
            std::thread::sleep(match delay {
                TimerDelay::Frames(frames) => Duration::from_secs_f64(frames as f64 / 60.0),
                TimerDelay::Time(delay) => delay,
            });
        }
        match delay {
            Some(TimerDelay::Frames(frames)) => vm.advance_timers(frames, Duration::ZERO)?,
            Some(TimerDelay::Time(delay)) => vm.advance_timers(0, delay)?,
            None => break,
        }
        result = vm.resume(handle, Value::Null);
    }
    result
}
pub(crate) fn dispatch_with_jit(
    mode: &str,
    res: &Resolution<'_>,
    root: &str,
    args: &[String],
    verify_jit: bool,
) -> Result<u8, String> {
    if !verify_jit || mode != "run" {
        return dispatch(mode, res, root, args, false);
    }
    let Launch { program, entry, .. } = link(res, root, mode, Profile::Dev)?;
    let Some(entry_id) = entry else {
        return Err("missing entry function for --jit".into());
    };
    let mut vm = machine(&program)?;
    let vm_args = arguments(&mut vm, Some(entry_id), args)?;
    let vm_result = vm.call(entry_id, &vm_args);
    let vm_result = drive_waits(&mut vm, vm_result, &mut std::io::stdout(), true);
    write_output(&mut vm, &mut std::io::stdout())?;
    let vm_result = vm_result.map_err(|e| format!("VM execution failed: {e}"))?;
    if let Some(fault) = vm.fault() {
        return Err(format_fault(vm.program(), fault));
    }

    let jit_mod = hidl_native::jit(Rc::new((*program).clone()))
        .map_err(|e| format!("Cranelift JIT compile failed: {e}"))?;
    let mut jit_vm = machine(&program)?;
    let jit_args = arguments(&mut jit_vm, Some(entry_id), args)?;
    if let Some(reason) = jit_mod.unsupported(entry_id) {
        println!("[jit] VM fallback: {reason}");
        return match vm_result {
            Value::Null => Ok(0),
            Value::Int(code) => code
                .try_into()
                .map_err(|_| format!("exit code {code} outside 0..255")),
            _ => Ok(0),
        };
    }
    let jit_result = jit_mod.call(&mut jit_vm, entry_id, &jit_args);
    // The VM's run already printed this.
    let jit_result = drive_waits(&mut jit_vm, jit_result, &mut std::io::sink(), false)
        .map_err(|e| format!("Cranelift JIT execution failed: {e}"))?;
    if let Some(fault) = jit_vm.fault() {
        let fault = format_fault(jit_vm.program(), fault);
        return Err(format!("Only the compiled code faults: {fault}"));
    }

    if vm_result != jit_result {
        return Err(format!(
            "I1 tier equivalence mismatch: vm={vm_result:?} jit={jit_result:?}"
        ));
    }
    println!(
        "[jit] vm={vm_result:?} jit={jit_result:?} (I1 tier equivalence verified via Cranelift native machine code)"
    );
    match jit_result {
        Value::Null => Ok(0),
        Value::Int(code) => Ok((code & 0xff) as u8),
        _ => Ok(0),
    }
}

/// Runs the tests, or those with `only` in their names. `again` builds the program with another text in one of its files.
pub(crate) fn test(
    res: &Resolution<'_>,
    root: &str,
    only: Option<&str>,
    again: &dyn Fn(usize, &str) -> Result<Arc<Program>, String>,
) -> Result<u8, String> {
    let Launch { program, mut tests, .. } = link(res, root, "test", Profile::Debug)?;
    let place = || crate::terminal::shown(root).trim_end_matches("project.hor").trim_end_matches('/').to_owned();
    if tests.is_empty() {
        return Err(format!(
            "There is no test in '{}'. One is a function such as `func test_two(): bool => 1 + 1 == 2;`",
            place()
        ));
    }
    if let Some(only) = only {
        tests.retain(|&id| program.entry(id).is_some_and(|test| test.name.contains(only)));
        if tests.is_empty() {
            return Err(format!("There is no test in '{}' with '{only}' in its name", place()));
        }
    }
    let mut failed = 0;
    for &id in &tests {
        let label = program.entry(id).map_or_else(
            || format!("test #{}", id.0),
            |f| format!("{} {}", crate::terminal::shown(&f.path), f.name),
        );
        let done = machine(&program).and_then(|mut vm| call(&mut vm, Some(id), &[], &mut std::io::stdout(), false));
        let reason = match done {
            Ok(Value::Bool(true)) => {
                println!("ok {label}");
                continue;
            }
            Ok(_) => why(res, &program, id, again).unwrap_or_else(|| "returned false".into()),
            Err(reason) => reason,
        };
        failed += 1;
        eprintln!("FAIL {label}: {reason}");
    }
    match failed {
        0 => println!("{} passed", tests.len()),
        _ => println!("{} passed, {failed} failed", tests.len() - failed),
    }
    Ok(u8::from(failed != 0))
}

/// The comparison that a test failed at, with both of its sides.
fn why(
    res: &Resolution<'_>,
    program: &Program,
    test: FnId,
    again: &dyn Fn(usize, &str) -> Result<Arc<Program>, String>,
) -> Option<String> {
    let function = program.mir().functions.get(test)?;
    let index = function.source.0 as usize;
    let file = res.files.get(index)?;
    let is_it = |node: &hidl_syntax::Node| node.kind == NodeKind::Function && node.span.start == function.span.start;
    let node = file.ast.nodes.iter().position(is_it)?;
    use crate::why::{Asks, question};
    [Asks::BothSides, Asks::ButNames, Asks::OnlyWhich].into_iter().find_map(|asks| {
        let question = question(file, node, asks)?;
        let program = again(index, &format!("{}{}", file.source, question.added)).ok()?;
        let mut functions = program.mir().functions.iter();
        let (id, _) = functions.find(|(_, f)| f.parent.is_none() && f.source.0 as usize == index && f.name == question.name)?;
        let mut vm = machine(&program).ok()?;
        let Value::List(said) = call(&mut vm, Some(id), &[], &mut std::io::sink(), false).ok()? else { return None };
        question.answer(file, vm.heap().list(said).ok()?)
    })
}

/// `force_vm` keeps a run on the bytecode VM.
pub(crate) fn dispatch(
    mode: &str,
    res: &Resolution<'_>,
    root: &str,
    args: &[String],
    force_vm: bool,
) -> Result<u8, String> {
    let run = if force_vm { interpret } else { invoke };
    let Launch { program, entry, .. } = link(res, root, mode, Profile::Debug)?;
    match mode {
        "debug" => {
            let mut vm = machine(&program)?;
            if !force_vm {
                crate::debug::compile(&mut vm);
            }
            let values = arguments(&mut vm, entry, args)?;
            let target = hidl_debug::Target {
                vm,
                entry,
                args: values,
            };
            hidl_debug::serve_dap_io(std::io::stdin(), std::io::stdout(), target)
                .map_err(|e| e.to_string())?;
            Ok(0)
        }
        _ => match run(&program, entry, args, &mut std::io::stdout())? {
            Value::Null => Ok(0),
            Value::Int(code) => code
                .try_into()
                .map_err(|_| format!("exit code {code} outside 0..255")),
            _ => Ok(0),
        },
    }
}
