//! `hidl test`: runs the tests one after the other and says how each of them ended, for people or as one line of JSON.
use crate::{
    execute::{self, Waits},
    project::{Flags, MessageFormat},
    terminal::shown,
};
use hidl_compiler::{Program, Resolution, Site, mir::FnId};
use hidl_runtime::{StopFlag, Trap, Value, vm::Reason};
use hidl_services::lsp::json::Json;
use hidl_syntax::NodeKind;
use std::{
    io::Write,
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Builds the program with another text in one of its files.
pub(crate) type Again<'a> = &'a dyn Fn(usize, &str) -> Result<Arc<Program>, String>;
/// What to do about a test that can't be ended. The watch calls it from its own thread.
type Stuck = Box<dyn FnOnce() + Send>;

/// A script ends within microseconds of being told to. A call of the library that sleeps or waits for another program
/// doesn't hear it, and after this time nobody waits for it any more.
const GRACE: Duration = Duration::from_secs(5);

/// One test, as it is told.
#[derive(Clone)]
struct Test {
    name: String,
    file: String,
    /// Where it begins.
    line: usize,
}

/// Why a test didn't go well.
struct Failure {
    /// What went wrong, without the place.
    reason: String,
    at: Option<(String, usize)>,
    /// All of it for people, where that is more than the reason and the place.
    told: Option<String>,
}

impl Failure {
    fn new(reason: impl Into<String>, at: Option<(String, usize)>) -> Self {
        Self { reason: reason.into(), at, told: None }
    }
    fn late(limit: Duration, does: &str, at: Option<(String, usize)>) -> Self {
        Self::new(format!("not done after {} s, {does}", limit.as_secs_f64()), at)
    }
}

#[derive(Clone, Copy)]
struct Report {
    json: bool,
}

impl Report {
    /// Where the output of a test goes. The lines of JSON stand alone on stdout.
    fn output(self) -> Box<dyn Write> {
        if self.json { Box::new(std::io::stderr()) } else { Box::new(std::io::stdout()) }
    }

    fn listed(self, test: &Test) {
        match self.json {
            true => print(&line(test)),
            false => println!("{} {}", test.file, test.name),
        }
    }

    fn ended(self, test: &Test, failure: Option<&Failure>, took: Duration) {
        if self.json {
            let mut said = line(test);
            let place = failure.and_then(|failure| failure.at.as_ref()).map(|(file, line)| {
                let mut place = Json::object();
                place.insert("file", Json::from(file.as_str()));
                place.insert("line", Json::from(*line));
                place
            });
            said.insert("result", Json::from(if failure.is_some() { "failed" } else { "passed" }));
            said.insert("ticks", Json::Null);
            said.insert("ms", Json::from(took.as_millis() as u64));
            said.insert("reason", failure.map_or(Json::Null, |failure| Json::from(failure.reason.as_str())));
            said.insert("at", place.unwrap_or(Json::Null));
            said.insert("kept", Json::Null);
            print(&said);
            return;
        }
        let Some(failure) = failure else {
            println!("ok {} {}", test.file, test.name);
            return;
        };
        let place = match &failure.at {
            Some((file, line)) if failure.told.is_none() => format!(" ({file}:{line})"),
            _ => String::new(),
        };
        let told = failure.told.as_ref().unwrap_or(&failure.reason);
        eprintln!("FAIL {} {}: {told}{place}", test.file, test.name);
    }

    fn all(self, passed: usize, failed: usize, skipped: usize) {
        if self.json {
            let mut said = Json::object();
            for (name, count) in [("passed", passed), ("failed", failed), ("skipped", skipped)] {
                said.insert(name, Json::from(count));
            }
            print(&said);
            return;
        }
        let mut said = format!("{passed} passed");
        for (count, what) in [(failed, "failed"), (skipped, "not run")] {
            if count > 0 {
                said.push_str(&format!(", {count} {what}"));
            }
        }
        println!("{said}");
    }
}

fn print(json: &Json) {
    let mut line = String::new();
    json.write_to(&mut line);
    println!("{line}");
}

fn line(test: &Test) -> Json {
    let mut said = Json::object();
    said.insert("test", Json::from(test.name.as_str()));
    said.insert("file", Json::from(test.file.as_str()));
    said.insert("line", Json::from(test.line));
    said.insert("scene", Json::Null);
    said
}

/// Runs the tests of the program, or those that `flags` ask for.
pub(crate) fn run(
    res: &Resolution<'_>,
    root: &str,
    (program, mut tests): (Arc<Program>, Vec<FnId>),
    flags: &Flags,
    again: Again<'_>,
) -> Result<u8, String> {
    let report = Report { json: flags.message_format == MessageFormat::Json };
    let place = || shown(root).trim_end_matches("project.hor").trim_end_matches('/').to_owned();
    let is_empty = tests.is_empty();
    if let Some(only) = &flags.only {
        tests.retain(|&id| program.entry(id).is_some_and(|test| test.name.contains(only.as_str())));
    }
    // A program that asks for the list understands an empty one.
    if tests.is_empty() && !(flags.list && report.json) {
        return Err(match &flags.only {
            Some(only) if !is_empty => format!("There is no test in '{}' with '{only}' in its name", place()),
            _ => format!(
                "There is no test in '{}'. One is a function such as `func test_two(): bool => 1 + 1 == 2;`",
                place()
            ),
        });
    }
    let count = tests.len();
    let mut failed = 0;
    for (index, &id) in tests.iter().enumerate() {
        let test = named(&program, id);
        if flags.list {
            report.listed(&test);
            continue;
        }
        let began = Instant::now();
        let stuck: Stuck = {
            let (test, limit) = (test.clone(), flags.test_limit);
            Box::new(move || {
                let does = "it is in a call of the library that can't be ended, so no test behind it was run";
                report.ended(&test, Some(&Failure::late(limit, does, None)), began.elapsed());
                report.all(index - failed, failed + 1, count - index - 1);
                std::process::exit(1)
            })
        };
        let ended = match one(&program, id, flags.test_limit, report, stuck) {
            Ok(true) => None,
            Ok(false) => {
                let why = why(res, &program, id, flags.test_limit, again);
                Some(Failure::new(why.unwrap_or_else(|| "returned false".into()), None))
            }
            Err(failure) => Some(failure),
        };
        failed += usize::from(ended.is_some());
        report.ended(&test, ended.as_ref(), began.elapsed());
    }
    if !flags.list {
        report.all(count - failed, failed, 0);
    }
    Ok(u8::from(failed != 0))
}

fn named(program: &Program, id: FnId) -> Test {
    let function = &program.mir().functions[id];
    let site = Site { file: function.source.0 as usize, span: function.span };
    let (file, line) = placed(program, site).unwrap_or_default();
    Test { name: function.name.clone(), file, line }
}

fn placed(program: &Program, site: Site) -> Option<(String, usize)> {
    let file = program.mir().files.values().nth(site.file)?;
    Some((shown(&file.path), crate::line_col(&file.text, site.span.start).0))
}

/// What a test gives, or why it doesn't give anything.
fn one(program: &Arc<Program>, id: FnId, limit: Duration, report: Report, stuck: Stuck) -> Result<bool, Failure> {
    let broken = |message: String| Failure::new(message, None);
    let mut vm = execute::machine(program).map_err(broken)?;
    let mut out = report.output();
    let watch = Watch::new(vm.cancellation(), limit, stuck);
    let result = execute::call_waiting(&mut vm, Some(id), &[], &mut out, Waits::Skipped { until: limit }).map_err(broken)?;
    drop(watch);
    if let Some(fault) = vm.fault() {
        let at = placed(program, fault.site);
        return Err(match &fault.reason {
            Reason::Cancelled => Failure::late(limit, "it runs", at),
            // What the test says itself needs no code and no line of source.
            Reason::Thrown(failure) if failure.code.is_empty() => Failure::new(failure.message.clone(), at),
            reason => {
                let told = Some(execute::format_fault(program, fault));
                Failure { reason: hidl_debug::describe_reason(reason), at, told }
            }
        });
    }
    match result {
        Ok(value) => Ok(value == Value::Bool(true)),
        Err(Trap::Suspended(waits)) => {
            let at = vm.waits_at(waits).and_then(|site| placed(program, site));
            Err(match vm.clock() > limit || vm.cancellation().is_cancelled() {
                true => Failure::late(limit, "it waits", at),
                false => Failure::new("it waits for something that never comes", at),
            })
        }
        Err(other) => Err(broken(other.to_string())),
    }
}

/// Ends a test when its time is over, unless it is dropped before.
struct Watch(Option<(mpsc::Sender<()>, JoinHandle<()>)>);

impl Watch {
    fn new(stop: Arc<StopFlag>, limit: Duration, stuck: Stuck) -> Self {
        let (done, over) = mpsc::channel();
        let is_late = move |time| over.recv_timeout(time) == Err(mpsc::RecvTimeoutError::Timeout);
        let thread = std::thread::spawn(move || {
            if is_late(limit) {
                stop.cancel();
                if is_late(limit.min(GRACE)) {
                    stuck();
                }
            }
        });
        Self(Some((done, thread)))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some((done, thread)) = self.0.take() {
            drop(done);
            let _ = thread.join();
        }
    }
}

/// The comparison that a test failed at, with both of its sides.
fn why(res: &Resolution<'_>, program: &Program, test: FnId, limit: Duration, again: Again<'_>) -> Option<String> {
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
        let mut vm = execute::machine(&program).ok()?;
        // The test came to its end, and this is the same once more.
        let done = execute::call_waiting(&mut vm, Some(id), &[], &mut std::io::sink(), Waits::Skipped { until: limit });
        let Value::List(said) = done.ok()?.ok()? else { return None };
        question.answer(file, vm.heap().list(said).ok()?)
    })
}
