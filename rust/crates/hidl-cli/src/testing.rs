//! `hidl test`: runs the tests and says how each of them ended, for people or as one line of JSON.
pub(crate) mod alone;
mod printed;
mod rounds;
mod scenes;
mod values;

use crate::{
    SourceTree, execute::{self, Waits},
    project::{self, Flags, MessageFormat},
    terminal::shown,
};
use hidl_compiler::{Program, Resolution, Site, mir::FnId};
use hidl_syntax::NodeKind;
use hidl_runtime::{StopFlag, Trap, Vm, vm::Reason};
use hidl_services::lsp::json::Json;
use printed::Printed;
use rounds::{Cases, Rounds};
use std::{
    fmt,
    io::Write,
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// What to do about a test that can't be ended. The watch calls it from its own thread.
type Stuck = Box<dyn FnOnce() + Send>;

/// A script ends within microseconds of being told to. A call of the library that sleeps or waits for another program
/// doesn't hear it, and after this time nobody waits for it any more.
const GRACE: Duration = Duration::from_secs(5);

/// One test, as it is told.
#[derive(Clone)]
struct Test {
    /// Its sentence.
    name: String,
    file: String,
    /// Where it begins.
    line: usize,
    /// The one it runs in, if it needs one.
    scene: Option<Scene>,
}

/// A scene of the game that is tested.
#[derive(Clone)]
struct Scene {
    /// As behind `scenes.`.
    name: String,
    file: String,
}

/// How a test ended.
enum Outcome {
    Passed,
    Failed(Failure),
    /// It didn't run, and why.
    Skipped(String),
}

struct Ended {
    outcome: Outcome,
    /// How many ticks of the game it took.
    ticks: Option<u64>,
    took: Option<Duration>,
    /// For how many values a test with parameters ran.
    cases: Option<Cases>,
    /// The end of what it printed, unless that was shown already.
    printed: Option<String>,
}

impl fmt::Display for Test {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.name)?;
        match &self.scene {
            Some(scene) => write!(f, " (scenes.{})", scene.name),
            None => Ok(()),
        }
    }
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
    /// Where the output of a test goes. In JSON it stands in the line of the test, so that everybody knows whose it is.
    fn output(self, printed: &Printed) -> Box<dyn Write> {
        if self.json { Box::new(printed.clone()) } else { Box::new(std::io::stdout()) }
    }

    fn listed(self, test: &Test) {
        match self.json {
            true => print(&line(test)),
            false => println!("{test}"),
        }
    }

    fn ended(self, test: &Test, ended: &Ended) {
        let (result, reason, failure) = match &ended.outcome {
            Outcome::Passed => ("passed", None, None),
            Outcome::Failed(failure) => ("failed", Some(&failure.reason), Some(failure)),
            Outcome::Skipped(why) => ("skipped", Some(why), None),
        };
        if self.json {
            let mut said = line(test);
            let place = failure.and_then(|failure| failure.at.as_ref()).map(|(file, line)| {
                let mut place = Json::object();
                place.insert("file", Json::from(file.as_str()));
                place.insert("line", Json::from(*line));
                place
            });
            said.insert("result", Json::from(result));
            said.insert("ticks", ended.ticks.map_or(Json::Null, Json::from));
            said.insert("ms", ended.took.map_or(Json::Null, |took| Json::from(took.as_millis() as u64)));
            said.insert("cases", ended.cases.map_or(Json::Null, |cases| Json::from(cases.count)));
            said.insert("seed", ended.cases.and_then(|cases| cases.seed).map_or(Json::Null, Json::from));
            said.insert("reason", reason.map_or(Json::Null, |reason| Json::from(reason.as_str())));
            said.insert("at", place.unwrap_or(Json::Null));
            said.insert("printed", ended.printed.as_ref().map_or(Json::Null, |text| Json::from(text.as_str())));
            said.insert("kept", Json::Null);
            print(&said);
            return;
        }
        let Some(failure) = failure else {
            match reason {
                Some(why) => eprintln!("SKIPPED {test}: {why}"),
                None => println!("ok {test}{}", match ended.cases {
                    Some(Cases { count, are_all: true, .. }) => format!(", all {count} cases"),
                    Some(Cases { count, .. }) => format!(", {count} cases"),
                    None => String::new(),
                }),
            }
            return;
        };
        let place = match &failure.at {
            Some((file, line)) if failure.told.is_none() => format!("{file}:{line}: "),
            _ => String::new(),
        };
        let told = failure.told.as_ref().unwrap_or(&failure.reason);
        // Below its test, so that all of it stands together.
        let told = format!("{place}{told}").lines().map(|line| format!("  {line}").trim_end().to_owned()).collect::<Vec<_>>().join("\n");
        eprintln!("FAIL {test}\n{told}");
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
    said.insert("scene", test.scene.as_ref().map_or(Json::Null, |scene| Json::from(scene.file.as_str())));
    said
}

/// Runs the tests of the program, or those that `flags` ask for.
pub(crate) fn run(
    res: &Resolution<'_>,
    root: &str,
    trees: &[SourceTree],
    (program, mut tests): (Arc<Program>, Vec<FnId>),
    flags: &Flags,
) -> Result<u8, String> {
    let report = Report { json: flags.message_format == MessageFormat::Json };
    let place = || match &flags.only_file {
        Some(file) => file.clone(),
        None => shown(root).trim_end_matches("project.hor").trim_end_matches('/').to_owned(),
    };
    let mut in_scenes = scenes::find(res, root, trees, flags.test_limit)?;
    if let Some(file) = &flags.only_file {
        let path = |id| Some(res.files[program.mir().functions.get(id)?.source.0 as usize].path.split_once('/')?.1);
        tests.retain(|&id| path(id) == Some(file));
        in_scenes.retain(|one| one.is_of(file));
    }
    let is_empty = tests.is_empty() && in_scenes.is_empty();
    if let Some(only) = &flags.only {
        // Whoever writes a whole sentence means that test and not another one that goes on behind it.
        let is_one = |id: &FnId| named(&program, *id).name == *only;
        let is_whole = tests.iter().any(is_one) || in_scenes.iter().any(|one| one.test.name == *only);
        let fits = |name: &str| if is_whole { name == only } else { name.contains(only.as_str()) };
        tests.retain(|&id| fits(&named(&program, id).name));
        in_scenes.retain(|one| fits(&one.test.name));
    }
    // A program that asks for the list understands an empty one.
    if tests.is_empty() && in_scenes.is_empty() && !(flags.list && report.json) {
        return Err(match &flags.only {
            Some(only) if !is_empty => format!("There is no test in '{}' with '{only}' in its name", place()),
            _ => format!(
                "There is no test in '{}'. One is written `test \"two and two\" {{ assert 2 + 2 == 4; }}`",
                place()
            ),
        });
    }
    // No scene starts that `hidl check` refuses.
    if !in_scenes.is_empty() && !flags.list && project::check_world(trees, true)?.say(flags)? {
        return Ok(1);
    }
    let args = if in_scenes.is_empty() { vec![] } else { crate::told_to_player(flags, vec![])? };
    let count = tests.len() + in_scenes.len();
    // A short one is easier to write down.
    let seed = flags.seed.unwrap_or_else(|| fastrand::u64(1..1_000_000));
    let mut failed = 0;
    for (index, &id) in tests.iter().enumerate() {
        let test = named(&program, id);
        if flags.list {
            report.listed(&test);
            continue;
        }
        let began = Instant::now();
        let limit = flags.test_limit;
        let printed = Printed::default();
        let stuck = || -> Stuck {
            let (test, printed) = (test.clone(), printed.clone());
            Box::new(move || {
                let does = "it is in a call of the library that can't be ended, so no test behind it was run";
                let outcome = Outcome::Failed(Failure::late(limit, does, None));
                report.ended(&test, &Ended { outcome, ticks: None, took: Some(began.elapsed()), cases: None, printed: printed.text() });
                report.all(index - failed, failed + 1, count - index - 1);
                std::process::exit(1)
            })
        };
        let (result, cases) = if has_parameters(res, id) {
            let (result, cases) = Rounds::new(&program, id, limit, seed, &stuck).run(&mut report.output(&printed));
            (result, Some(cases))
        } else {
            let vm = execute::machine(&program).map_err(|message| Failure::new(message, None));
            (vm.and_then(|vm| go(&program, vm, id, (limit, limit), &mut report.output(&printed), stuck())), None)
        };
        let outcome = match result {
            Ok(()) => Outcome::Passed,
            Err(failure) => Outcome::Failed(failure),
        };
        failed += usize::from(!matches!(outcome, Outcome::Passed));
        report.ended(&test, &Ended { outcome, ticks: None, took: Some(began.elapsed()), cases, printed: printed.text() });
    }
    if flags.list {
        in_scenes.iter().for_each(|one| report.listed(&one.test));
        return Ok(0);
    }
    let (more, skipped) = scenes::run(&in_scenes, root, &args, report);
    failed += more;
    report.all(count - failed - skipped, failed, skipped);
    Ok(u8::from(failed + skipped != 0))
}

fn named(program: &Program, id: FnId) -> Test {
    let function = &program.mir().functions[id];
    let site = Site { file: function.source.0 as usize, span: function.span };
    let (file, line) = placed(program, site).unwrap_or_default();
    let name = hidl_syntax::sentence(&function.name).unwrap_or(&function.name).to_owned();
    Test { name, file, line, scene: None }
}

fn placed(program: &Program, site: Site) -> Option<(String, usize)> {
    let file = program.mir().files.values().nth(site.file)?;
    Some((shown(&file.path), crate::line_col(&file.text, site.span.start).0))
}

/// Whether a test is given values, `test "stays inside" (size: int in 1 to 64) { … }`.
fn has_parameters(res: &Resolution<'_>, id: FnId) -> bool {
    let frame = &res.frames[id.0 as usize];
    let nodes = &res.files[frame.file].ast.nodes;
    nodes[frame.owner].children.iter().any(|&child| nodes[child].kind == NodeKind::Parameter)
}

/// Runs a test in this machine, and says what went wrong in it. It may take what is `left` of the limit.
fn go(program: &Program, mut vm: Vm, id: FnId, (left, limit): (Duration, Duration), out: &mut dyn Write, stuck: Stuck) -> Result<(), Failure> {
    let broken = |message: String| Failure::new(message, None);
    let watch = Watch::new(vm.cancellation(), left, stuck);
    let result = execute::call_waiting(&mut vm, Some(id), &[], out, Waits::Skipped { until: limit }).map_err(broken)?;
    drop(watch);
    if let Some(fault) = vm.fault() {
        let at = placed(program, fault.site);
        return Err(match &fault.reason {
            Reason::Cancelled => Failure::late(limit, "it runs", at),
            // What the test says itself needs no code and no line of source, and what stands behind an `assert` is told already.
            Reason::Thrown(failure) if failure.code.is_empty() || failure.code == hidl_compiler::tests::NOT_SO => Failure::new(failure.message.clone(), at),
            reason => {
                let told = Some(execute::format_fault(program, fault));
                Failure { reason: hidl_debug::describe_reason(reason), at, told }
            }
        });
    }
    match result {
        Ok(_) => Ok(()),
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
