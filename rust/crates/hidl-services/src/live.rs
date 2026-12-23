//! Sample execution for `hidl/liveValues` without a debug session
//! (WP-5.6, F7): compile one document and the files it imports, run its
//! `main` (or its top-level code) in a sandboxed VM under a tight step and
//! time budget, and report the last value of every binding and how often
//! each line ran. Only pure `core` functions are installed: nothing the
//! sample does can touch files, windows or the network, and an infinite
//! loop just stops at the budget.
use hidl_compiler::{Module, bytecode::Local, gameplay::schema};
use hidl_runtime::{Trap, Value as V, Vm, vm::Limits};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// Bounds for one sample run.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// VM instructions, including module initializers.
    pub steps: u64,
    pub time: Duration,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            steps: 200_000,
            time: Duration::from_millis(50),
        }
    }
}

/// The last value a binding held during the sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub name: String,
    pub value: String,
    pub ty: &'static str,
    /// 1-based line of the declaration.
    pub line: u32,
    /// Writes observed (value changes), for "ran 12×" style hints.
    pub writes: u64,
}

/// Why a sample run stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `main` or the top-level code finished.
    Finished,
    /// The step budget ran out (an infinite loop, or a long computation).
    Steps,
    /// The time budget ran out.
    Time,
    /// A runtime fault, with its code, message and 1-based line.
    Fault { code: &'static str, message: String, line: u32 },
    /// The document does not compile or cannot be run without a host.
    Unavailable(String),
}

#[derive(Clone, Debug)]
pub struct Run {
    pub values: Vec<Sample>,
    /// Line entries in the sampled document: line (1-based) to count.
    pub line_hits: BTreeMap<u32, u64>,
    pub steps: u64,
    pub elapsed: Duration,
    pub outcome: Outcome,
}

fn render(vm: &Vm, v: &V) -> (String, &'static str) {
    match v {
        V::Null => ("null".into(), "null"),
        V::Bool(b) => (b.to_string(), "bool"),
        V::Int(i) => (i.to_string(), "int"),
        V::F32(n) => (n.to_string(), "f32"),
        V::F64(n) => (n.to_string(), "float"),
        V::Text(t) => (
            format!("{:?}", t.as_str().chars().take(80).collect::<String>()),
            "text",
        ),
        V::List(l) | V::Tuple(l) => {
            let items = vm.heap().list(*l).map(|items| {
                let shown: Vec<String> = items.iter().take(8).map(|i| render(vm, i).0).collect();
                let more = if items.len() > 8 { ", …" } else { "" };
                format!("[{}{more}]", shown.join(", "))
            });
            (items.unwrap_or_else(|_| "[]".into()), "list")
        }
        V::Object(h) => (
            vm.heap()
                .object(*h)
                .ok()
                .and_then(|f| f.shape())
                .map_or_else(|| "{…}".to_owned(), |s| format!("{s} {{…}}")),
            "object",
        ),
        V::Map(_) => ("map {…}".into(), "map"),
        V::Closure(_) => ("<function>".into(), "func"),
        V::Coroutine(_) => ("<coroutine>".into(), "coroutine"),
        _ => ("…".into(), "value"),
    }
}

/// 1-based line of the first `let`/`var`/`const` of `name` at or after byte `from`.
fn declaration_line(text: &str, name: &str, from: usize) -> Option<u32> {
    let mut offset = 0;
    for (i, l) in text.split_inclusive('\n').enumerate() {
        let at = offset;
        offset += l.len();
        if offset <= from {
            continue;
        }
        let l = if at < from { l.get(from - at..).unwrap_or(l) } else { l };
        let found = l.match_indices(name).any(|(j, _)| {
            let before = l[..j].trim_end();
            let after = &l[j + name.len()..];
            !after.starts_with(|c: char| c.is_alphanumeric() || c == '_')
                && ["let", "var", "const"].iter().any(|k| {
                    before.strip_suffix(k).is_some_and(|b| {
                        !b.ends_with(|c: char| c.is_alphanumeric() || c == '_')
                    })
                })
        });
        if found {
            return Some(i as u32 + 1);
        }
    }
    None
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(n, _)| n + 1))
        .collect()
}

/// Run `path` from `modules` under `budget`. `is_3d` says whether they belong to a 3D project, whose scripts
/// know more names. The sandbox has no engine, so using one of those stops the run with a fault.
pub fn sample(modules: &[Module<'_>], path: &str, is_3d: bool, budget: Budget) -> Run {
    let started = Instant::now();
    let unavailable = |why: String| Run {
        values: vec![],
        line_hits: BTreeMap::new(),
        steps: 0,
        elapsed: started.elapsed(),
        outcome: Outcome::Unavailable(why),
    };
    let resolution = hidl_compiler::resolve_with_effects(modules, schema::host_names(is_3d));
    if let Some(e) = resolution.errors.first() {
        return unavailable(format!("{} {}", e.code, e.message));
    }
    let program = match hidl_compiler::bytecode::compile_debug(&resolution) {
        Ok(p) => p,
        Err(e) => return unavailable(format!("does not compile: {e:?}")),
    };
    let Some(file) = program
        .mir()
        .files
        .iter()
        .find(|(_, f)| f.path == path)
        .map(|(id, _)| id.0 as usize)
    else {
        return unavailable("not part of the program".into());
    };
    let main = program
        .lookup(path, "main")
        .filter(|&id| program.entry(id).is_some_and(|e| e.params.is_empty()));
    let limits = Limits {
        depth: 512,
        steps: budget.steps,
        registers: 1 << 16,
        heap_bytes: 16 << 20,
    };
    let mut vm = match Vm::with_limits(program, limits) {
        Ok(vm) => vm,
        Err(e) => return unavailable(format!("cannot load: {e}")),
    };
    // Default capabilities: the pure core library only.
    if let Err(e) = hidl_std::install(&mut vm, hidl_std::Capabilities::default()) {
        return unavailable(format!("cannot install core: {e:?}"));
    }
    if let Err(e) = vm.bindings_mut().install_math() {
        return unavailable(format!("cannot install math: {e:?}"));
    }
    if vm.debug_arm().is_err() {
        return unavailable("debug stepping unavailable".into());
    }
    let text = vm.program().mir().files[hidl_compiler::mir::Source(file as u32)]
        .text
        .clone();
    let starts = line_starts(&text);
    let line_of = |offset: usize| starts.partition_point(|&b| b <= offset) as u32;

    let mut scopes: Vec<BTreeMap<hidl_compiler::Slot, Local>> = vec![];
    // (name, declaration offset) -> (last rendered value, type, writes)
    let mut seen: BTreeMap<(String, usize), (String, &'static str, u64)> = BTreeMap::new();
    let mut line_hits = BTreeMap::new();
    let mut previous: Option<(usize, u32, usize, u32, usize)> = None;
    let mut steps = 0u64;
    let mut result = match main {
        Some(id) => vm.call(id, &[]),
        None => vm.initialize(),
    };
    let outcome = loop {
        match result {
            Ok(_) => break Outcome::Finished,
            Err(Trap::DebugStop) => {}
            Err(Trap::Fault) => {
                break match vm.fault() {
                    Some(f) if matches!(f.reason, hidl_runtime::vm::Reason::Steps(_)) => Outcome::Steps,
                    Some(f) => Outcome::Fault {
                        code: f.reason.code(),
                        message: format!("{:?}", f.reason),
                        line: if f.site.file == file { f.line as u32 } else { 0 },
                    },
                    None => Outcome::Unavailable("fault".into()),
                };
            }
            Err(e) => break Outcome::Unavailable(e.to_string()),
        }
        steps += 1;
        if steps >= budget.steps {
            break Outcome::Steps;
        }
        if steps.is_multiple_of(1024) && started.elapsed() >= budget.time {
            break Outcome::Time;
        }
        let depth = vm.frames().len();
        if let Some(frame) = vm.frames().last() {
            let (function, pc) = (frame.function, frame.pc);
            scopes.resize_with(depth, BTreeMap::new);
            if let Some(changes) = vm.program().symbols().and_then(|s| s.changes.get(&(function, pc))) {
                for local in changes {
                    scopes[depth - 1].insert(local.slot, local.clone());
                }
            }
            let site = vm
                .program()
                .entry(function)
                .and_then(|e| e.debug_info.get(pc as usize).copied());
            if let Some(site) = site
                && site.file == file
            {
                let line = line_of(site.span.start);
                let crossed = previous.is_none_or(|(f, l, d, p, _)| {
                    f != site.file || l != line || d != depth || p >= pc
                });
                // A multi-line site enclosing the previous position (end of
                // an `if`, loop back-edge) does not run its line again.
                let structural = previous.is_some_and(|(f, _, d, _, at)| {
                    f == site.file && d == depth && site.span.start <= at && at < site.span.end
                }) && line_of(site.span.end) > line;
                if crossed && !structural {
                    *line_hits.entry(line).or_insert(0) += 1;
                }
                previous = Some((site.file, line, depth, pc, site.span.start));
                // Sample the locals that are in scope here.
                for local in scopes[depth - 1].values() {
                    if !(local.scope.start <= site.span.start && site.span.start < local.scope.end) {
                        continue;
                    }
                    let Some(raw) = vm.registers(depth - 1).and_then(|r| r.get(local.reg as usize)) else {
                        continue;
                    };
                    let value = match raw {
                        V::Cell(h) => match vm.heap().cell(*h) {
                            Ok(v) => v.clone(),
                            Err(_) => continue,
                        },
                        v => v.clone(),
                    };
                    if vm.heap().validate(&value).is_err() {
                        continue;
                    }
                    let (shown, ty) = render(&vm, &value);
                    let entry = seen
                        .entry((local.name.clone(), local.scope.start))
                        .or_insert_with(|| (String::new(), ty, 0));
                    if entry.0 != shown {
                        entry.0 = shown;
                        entry.1 = ty;
                        entry.2 += 1;
                    }
                }
            } else if let Some(site) = site {
                previous = Some((site.file, 0, depth, pc, site.span.start));
            }
        }
        result = vm.debug_step();
    };
    // Globals of this document as they stand.
    let mut declared: BTreeSet<String> = BTreeSet::new();
    let mut values: Vec<Sample> = seen
        .into_iter()
        .map(|((name, start), (value, ty, writes))| {
            declared.insert(name.clone());
            Sample {
                // The scope may open before the declaration (at the body's
                // brace): the declaring line is the one the user wrote.
                line: declaration_line(&text, &name, start).unwrap_or_else(|| line_of(start)),
                name,
                value,
                ty,
                writes,
            }
        })
        .collect();
    if let Some(symbols) = vm.program().symbols() {
        for (&id, (owner, name)) in &symbols.globals {
            if *owner != file || declared.contains(name) {
                continue;
            }
            let Ok(value) = vm.global(id) else { continue };
            let (shown, ty) = render(&vm, value);
            let line = declaration_line(&text, name, 0).unwrap_or(0);
            values.push(Sample {
                name: name.clone(),
                value: shown,
                ty,
                line,
                writes: 1,
            });
        }
    }
    values.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
    Run {
        values,
        line_hits,
        steps,
        elapsed: started.elapsed(),
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(src: &str) -> Run {
        sample(
            &[Module {
                path: "s.hor",
                source: src,
            }],
            "s.hor",
            false,
            Budget::default(),
        )
    }
    fn value<'a>(r: &'a Run, name: &str) -> &'a Sample {
        r.values
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{name} missing from {:?}", r.values))
    }
    #[test]
    fn main_locals_globals_and_line_hits() {
        let r = run("var total = 0;\nfunc main(): int {\n    let x = 40 + 2;\n    for (i in 0..3) {\n        total += i;\n    }\n    let label = \"done\";\n    x\n}\n");
        assert_eq!(r.outcome, Outcome::Finished);
        assert_eq!(value(&r, "x").value, "42");
        assert_eq!(value(&r, "x").line, 3);
        assert_eq!(value(&r, "label").value, "\"done\"");
        assert_eq!(value(&r, "total").value, "3");
        // The compiler's scope for `i` covers the loop's exit check, where
        // the counter already holds the bound: the last body value or it.
        let i = &value(&r, "i").value;
        assert!(i == "2" || i == "3", "{i}");
        assert_eq!(r.line_hits.get(&5), Some(&3), "{:?}", r.line_hits);
    }
    #[test]
    fn a_script_of_a_3d_project_runs_again_after_each_change() {
        let sample = |x: i32, is_3d| {
            let source = format!(
                "func ground() => physics3d.raycast(vec3(0.0, 1.0, 0.0), vec3(0.0, -1.0, 0.0), 2.0);\n\
                 func main(): int {{\n    let x = {x};\n    x\n}}\n"
            );
            sample(&[Module { path: "s.hor", source: &source }], "s.hor", is_3d, Budget::default())
        };
        for x in [1, 2] {
            let r = sample(x, true);
            assert_eq!(r.outcome, Outcome::Finished);
            assert_eq!(value(&r, "x").value, x.to_string());
        }
        assert!(matches!(sample(1, false).outcome, Outcome::Unavailable(why) if why.contains("physics3d")));
    }
    #[test]
    fn top_level_scripts_and_infinite_loops_stay_bounded() {
        let r = run("let a = 6 * 7;\nlet b = a + 1;\n");
        assert_eq!(r.outcome, Outcome::Finished);
        assert_eq!(value(&r, "b").value, "43");
        let started = Instant::now();
        let r = run("func main(): int {\n    var i = 0;\n    while (i >= 0) { i += 1; }\n    i\n}\n");
        assert!(matches!(r.outcome, Outcome::Steps | Outcome::Time), "{:?}", r.outcome);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(value(&r, "i").value.parse::<i64>().unwrap() > 10);
        let r = run("func main(): int {\n    let z = 0;\n    10 / z\n}\n");
        assert!(matches!(r.outcome, Outcome::Fault { code: "V001", line: 3, .. }), "{:?}", r.outcome);
        assert_eq!(value(&r, "z").value, "0");
        let r = run("func main(): int {\n    let x = ;\n}\n");
        assert!(matches!(r.outcome, Outcome::Unavailable(_)));
    }
}
