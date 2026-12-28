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
use std::{
    io::Write,
    sync::Arc,
    time::{Duration, Instant},
};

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
    program.map_err(|err| refused(res, err, debug))
}
/// What is wrong with scripts that don't compile. A debugger hears of the errors alone.
pub(crate) fn refused(res: &Resolution<'_>, err: CompileError, debug: bool) -> String {
    match err {
        CompileError::Shape(mut d) | CompileError::Type(mut d) => {
            d.retain(|found| !debug || found.severity.is_error());
            super::diagnostics(res, &d).err().unwrap_or_else(|| "compilation failed".into())
        }
        CompileError::Lower(LowerError::Unsupported(site, why)) => {
            let file = &res.files[site.file];
            let (line, col) = super::line_col(file.source, site.span.start);
            format!("{}:{line}:{col}: {why}", file.path)
        }
        other => format!("compilation failed: {other:?}"),
    }
}
/// What is wrong with a function that the program is started by, at its name.
pub(crate) fn at(file: &hidl_compiler::File<'_>, span: hidl_syntax::Span, message: &str) -> String {
    let (line, col) = super::line_col(file.source, span.start);
    format!("{}:{line}:{col}: {message}", crate::terminal::shown(&file.path))
}
pub(crate) struct Launch {
    pub program: Arc<Program>,
    pub entry: Option<FnId>,
    pub tests: Vec<FnId>,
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
/// [`link`] for the debugger, with the tests in place of a function to begin with.
pub(crate) fn link_tests(res: &Resolution<'_>, root: &str) -> Result<Launch, String> {
    let program = Arc::new(compile(res, true, Profile::Debug, typing_of(res, root))?);
    link_program(res, root, "test", program)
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
            let test = f.ast.test_name(b.node).is_some();
            if !target && !test {
                continue;
            }
            let node = &f.ast.nodes[b.node];
            if node.kind != NodeKind::Function {
                if target {
                    let message = format!("error[T007]: The entry point '{}' must be a function.", b.name);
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
                    let message = "error[R002]: The entry point can't be `private`.";
                    return Err(at(f, b.site.span, message));
                }
                if node.operator.and_then(|word| word.text(f.ast.source())) == Some("async") {
                    let message = format!(
                        "error[T007]: The entry point can't be an `async func`, because the program would end at its first `await`. Use `func {}()`, which can also use `await`.",
                        b.name
                    );
                    return Err(at(f, b.site.span, &message));
                }
                let takes = signature.params.is_empty() || signature.params == [Type::List(Element::Text)];
                // What a function gives that doesn't say so, as `func main() => play();`, is of no use to anybody.
                let says = node.children.iter().any(|&child| f.ast.nodes[child].kind == NodeKind::Type);
                if !takes || says && !matches!(signature.result, Type::Int | Type::Unit) {
                    let message = format!(
                        "error[T007]: Invalid entry point. Use `func {0}()`, or `func {0}(args: list<text>): int` for arguments and an exit code.",
                        b.name
                    );
                    return Err(at(f, b.site.span, &message));
                }
                entry = Some(id);
            }
            if test && mode == "test" {
                tests.push(id);
            }
        }
    }
    if let Some((name, _)) = requested
        && entry.is_none()
    {
        let root = crate::terminal::shown(root);
        return Err(format!(
            "{root}: error[R001]: Entry point '{name}' not found in the project. Add the function or correct `entry:`"
        ));
    }
    if let Some(m) = manifest.filter(|_| matches!(mode, "run" | "debug") && entry.is_none()) {
        let namespace = match m.namespace.is_empty() {
            true => hidl_compiler::packages::naming::namespace_of(&m.name),
            false => m.namespace.clone(),
        };
        let root = crate::terminal::shown(root);
        return Err(format!("{root} has no entry point. Add `entry: {namespace}.main,` and a function `main`"));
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
    let mut vm = Vm::from_shared(program.clone(), limits).map_err(|e| e.to_string())?;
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
        let (line, col) = super::line_col(&file.text, f.site.span.start);
        let mut message = format!(
            "{}:{line}:{col}: error[{}]: {}",
            crate::terminal::shown(&file.path),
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
    let value = call(&mut vm, id, args, out);
    let served = value.is_ok().then(|| serve(&mut vm, out)).transpose();
    // Whoever is still connected hears that this is the end, also after a mistake.
    hidl_std::leave_network();
    served.and(value)
}

/// How long the waits of a script take.
#[derive(Clone, Copy)]
pub(crate) enum Waits {
    /// As long as they say.
    Real,
    /// No time at all. Only the clock of the script goes on, and the run ends before it is past `until`.
    Skipped { until: Duration },
}
impl Waits {
    /// Whether the script has had its time, by its own clock or because somebody ended it.
    fn are_over(self, vm: &Vm) -> bool {
        match self {
            Self::Real => false,
            Self::Skipped { until } => vm.clock() > until || vm.cancellation().is_cancelled(),
        }
    }
}

/// Run `id`, or only the module initialisers without one, to completion. What the
/// script printed goes to `out`, also when it faults.
fn call(
    vm: &mut Vm,
    id: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
) -> Result<Value, String> {
    let result = call_waiting(vm, id, args, out, Waits::Real)?;
    if let Some(f) = vm.fault() {
        return Err(format_fault(vm.program(), f));
    }
    match result {
        Ok(value) => Ok(value),
        Err(Trap::Suspended(_)) => Err("Script suspended without a task host".into()),
        Err(other) => Err(other.to_string()),
    }
}
/// [`call`] for whoever looks at the fault, and at what the script still waits for. Tests use this. They do not stay
/// behind to serve.
pub(crate) fn call_waiting(
    vm: &mut Vm,
    id: Option<FnId>,
    args: &[String],
    out: &mut dyn Write,
    waits: Waits,
) -> Result<Result<Value, Trap>, String> {
    let args = arguments(vm, id, args)?;
    let result = match (id, waits) {
        (Some(id), Waits::Skipped { .. }) => vm.call_alone(id, &args),
        (Some(id), Waits::Real) => vm.call(id, &args),
        (None, _) => vm.initialize(),
    };
    let result = drive_waits(vm, result, out, waits);
    write_output(vm, out)?;
    Ok(result)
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
        eprintln!("{dropped} script output writes dropped because of too much output");
    }
    for failure in vm.unheard_failures(true) {
        eprintln!("{failure}");
    }
    Ok(())
}
/// Resume an entry suspended on a timer or on a `thread func` task until it
/// returns, faults, or waits on something only a task host could complete.
/// `waits` says whether timers take their time. A frame is a sixtieth of a second.
fn drive_waits(
    vm: &mut Vm,
    mut result: Result<Value, Trap>,
    out: &mut dyn Write,
    waits: Waits,
) -> Result<Value, Trap> {
    use hidl_runtime::vm::TimerDelay;

    let real = matches!(waits, Waits::Real);
    while let Err(Trap::Suspended(handle)) = result {
        // The clocks stood still while the script ran, and what was slept below is counted already.
        let mut since = Instant::now();
        // A closed pipe is reported by the last write.
        let _ = out.write_all(vm.take_output().as_bytes());
        let _ = out.flush();
        // A server answers while `main` waits, and a started call may wait for the network.
        let goes_on = |vm: &Vm| vm.awaits_task(handle) || vm.has_started() || vm.expects_outside();
        if goes_on(vm) {
            result = loop {
                // What was started beside this one is through, and this one goes on waiting for its time.
                if !goes_on(vm) {
                    break Err(Trap::Suspended(handle));
                }
                match vm.poll_task_waiter_unhosted(handle, &mut since) {
                    Ok(Some(resumed)) => break resumed,
                    // Nobody looks at a mistake in a call that was started beside this one, so it is that task's.
                    Err(_) if vm.fail_started() => continue,
                    done => done?,
                };
                // What a call beside this one printed is for now, not for when a window is closed.
                let printed = vm.take_output();
                if !printed.is_empty() {
                    let _ = out.write_all(printed.as_bytes()).and_then(|()| out.flush());
                }
                if real || !vm.skip_to_started()? {
                    hidl_std::rest(vm);
                }
                if real {
                    // What the scripts have made and nobody needs any more goes, as in a game after each tick.
                    vm.finish_tick()?;
                }
                if waits.are_over(vm) {
                    return Err(Trap::Suspended(handle));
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
        if real {
            vm.finish_tick()?;
        }
        if waits.are_over(vm) {
            break;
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
    let vm_result = drive_waits(&mut vm, vm_result, &mut std::io::stdout(), Waits::Real);
    write_output(&mut vm, &mut std::io::stdout())?;
    let vm_result = vm_result.map_err(|e| format!("VM execution failed: {e}"))?;
    if let Some(fault) = vm.fault() {
        return Err(format_fault(vm.program(), fault));
    }

    let jit_mod = hidl_native::jit(program.clone())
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
    let skipped = Waits::Skipped { until: Duration::MAX };
    let jit_result = drive_waits(&mut jit_vm, jit_result, &mut std::io::sink(), skipped)
        .map_err(|e| format!("Cranelift JIT execution failed: {e}"))?;
    if let Some(fault) = jit_vm.fault() {
        let fault = format_fault(jit_vm.program(), fault);
        return Err(format!("Only the compiled code fails: {fault}"));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What nobody needs any more goes while a program waits, also where nothing but a time is waited for.
    #[test]
    fn a_program_that_waits_keeps_little() {
        let source = "func main() { for n in 0..60 { var long = \"12345678\"; for _ in 0..18 { long += long; } await 1ms; } }";
        let program = hidl_compiler::compile(&[hidl_compiler::Module { path: "main.hor", source }], hidl_compiler::Profile::Dev);
        let mut vm = Vm::load(program).unwrap();
        let main = vm.program().lookup("main.hor", "main");
        call_waiting(&mut vm, main, &[], &mut std::io::sink(), Waits::Real).unwrap().unwrap();
        // It is looked through once there are 32 MB more than after the last time.
        let used = vm.heap().used_bytes() >> 20;
        assert!(used < 48, "{used} MB of the 240 that it made");
    }
}
