//! Tests in a scene of a game. The player runs them without a window, each in a process of its own, so that none of them
//! finds what another one left behind.
use super::{Ended, Failure, Outcome, Report, Scene, Test, printed::Printed};
use crate::{SourceTree, execute, folder_of, terminal};
use hidl_compiler::{Resolution, tests};
use hidl_services::lsp::json::Json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// The first start of a 3D game prepares its models, for which the player takes up to a quarter of an hour.
const START: Duration = Duration::from_secs(960);
/// The player ends a test that takes too long itself, and says where it was. One that doesn't answer is ended after this
/// time.
const GRACE: Duration = Duration::from_secs(10);
/// What a test may print. More of it helps nobody, and a test that prints in a loop would fill the memory.
const OUTPUT: u64 = 1 << 20;

const NO_PLAYER: &str = "a test in a scene needs the engine, and there is no `horizon-player` beside `hidl`";

/// A test and what the player has to know of it.
pub(super) struct InScene {
    pub test: Test,
    /// Its script, as the project calls it.
    script: String,
    /// The file of its scene, as the project calls it.
    scene: String,
    /// What the paths of the project begin with here.
    own: String,
    limit: Duration,
}

impl InScene {
    /// Whether its script is this one, as the project calls it.
    pub fn is_of(&self, script: &str) -> bool {
        self.script == script
    }
}

/// The tests in scenes of the project that is started, in the order of its scripts, or the first mistake in one.
pub(super) fn find(res: &Resolution<'_>, root: &str, trees: &[SourceTree], usual: Duration) -> Result<Vec<InScene>, String> {
    let project = res.project.as_ref();
    let Some(project) = project else { return Ok(vec![]) };
    let Some(manifest) = project.manifests.values().find(|manifest| manifest.path == root) else { return Ok(vec![]) };
    let own = format!("{}/", manifest.called());
    let documents = trees.iter().filter(|tree| tree.manifest.path == root).flat_map(|tree| &tree.documents);
    let documents: Vec<_> = documents.map(|document| document.path.as_str()).collect();
    let mut tests: Vec<InScene> = vec![];
    for (file, _) in res.files.iter().zip(&project.packages).filter(|(_, package)| **package == manifest.name) {
        if let Some(finding) = tests::check(&file.ast).first() {
            return Err(execute::at(file, finding.span, &format!("error[{}]: {}", finding.code, finding.message)));
        }
        for class in file.ast.top().filter(|&id| file.ast.scene_test(id).is_some()) {
            let node = &file.ast.nodes[class];
            let Some(name) = node.name.and_then(|name| hidl_syntax::sentence(name.text(file.source)?)) else { continue };
            // What is wrong with it was found above.
            let Ok(said) = tests::SceneTest::of(&file.ast, class) else { continue };
            let ending = format!("{}.scene.hor", said.scene);
            let is_it = |path: &&str| path.rsplit('/').next() == Some(&ending);
            let Some(scene) = documents.iter().copied().find(is_it) else {
                let known = documents.iter().filter_map(|path| path.rsplit('/').next()?.strip_suffix(".scene.hor"));
                let hint = hidl_syntax::layouts::hint(&said.scene, known);
                let message = format!("error[T021]: There is no scene '{}'{hint}", said.scene);
                return Err(execute::at(file, said.at, &message));
            };
            // Behaviours are known to the engine by their bare name.
            if let Some(other) = tests.iter().find(|other| other.test.name == name) {
                let message = format!("error[R003]: '{}' has a test \"{name}\" in a scene already. Give one of them another sentence.", other.test.file);
                return Err(execute::at(file, node.name.unwrap_or(node.span), &message));
            }
            tests.push(InScene {
                test: Test {
                    name: name.to_owned(),
                    file: terminal::shown(&file.path),
                    line: crate::line_col(file.source, node.span.start).0,
                    scene: Some(Scene { name: said.scene, file: terminal::shown(&format!("{own}{scene}")) }),
                },
                script: file.path.strip_prefix(&own).unwrap_or(&file.path).to_owned(),
                scene: scene.to_owned(),
                own: own.clone(),
                limit: said.limit.unwrap_or(usual),
            });
        }
    }
    Ok(tests)
}

/// Runs the tests, a few at the same time, and says of each how it ended as soon as it did. Gives how many failed, and how
/// many were not run.
pub(super) fn run(tests: &[InScene], root: &str, args: &[String], report: Report) -> (usize, usize) {
    let Some(player) = terminal::player() else {
        for one in tests {
            report.ended(&one.test, &Ended { outcome: Outcome::Skipped(NO_PLAYER.into()), ticks: None, took: None, cases: None, printed: None });
        }
        return (0, tests.len());
    };
    let folder = folder_of(Path::new(root));
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    // Each of them is a whole game with threads of its own.
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let next = AtomicUsize::new(0);
    let (tell, told) = mpsc::channel();
    let mut failed = 0;
    std::thread::scope(|scope| {
        for _ in 0..(cores / 4).clamp(1, 4).min(tests.len()) {
            let (tell, next, player, folder) = (tell.clone(), &next, &player, &folder);
            scope.spawn(move || {
                while let Some(one) = tests.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if tell.send((one, play(player, folder, args, one))).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tell);
        for (one, (printed, ended)) in told {
            // What it printed stands together, whatever ran at the same time. In JSON its own line has it.
            if !report.json {
                let _ = std::io::stdout().write_all(&printed);
            }
            failed += usize::from(!matches!(ended.outcome, Outcome::Passed));
            report.ended(&one.test, &ended);
        }
    });
    (failed, 0)
}

/// What the player says on its standard output, one line of JSON for each.
enum Said {
    /// The scene has started, and the time of the test runs.
    Began,
    Ended(Json),
}

impl Said {
    fn read(line: &str) -> Option<Self> {
        let said = Json::parse(line).ok()?;
        match said.get("began").and_then(Json::as_bool) {
            Some(true) => Some(Self::Began),
            _ => said.get("result").is_some().then_some(Self::Ended(said)),
        }
    }
}

/// Runs one test, and gives what it printed and how it ended.
fn play(player: &PathBuf, folder: &Path, args: &[String], one: &InScene) -> (Vec<u8>, Ended) {
    let began = Instant::now();
    let failed = |reason: String| Ended {
        outcome: Outcome::Failed(Failure::new(reason, None)),
        ticks: None,
        took: Some(began.elapsed()),
        cases: None,
        printed: None,
    };
    let mut command = Command::new(player);
    command.arg("--project").arg(folder).args(["--scene", &one.scene, "--scene-test", &one.test.name]);
    command.arg("--test-limit").arg(format!("{}ms", one.limit.as_millis())).args(args);
    let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return (vec![], failed(format!("{}: {e}", player.display()))),
    };
    let (Some(answers), Some(mut prints)) = (child.stdout.take(), child.stderr.take()) else {
        return (vec![], failed("the player has no output".into()));
    };
    let reader = std::thread::spawn(move || {
        let (mut printed, mut last) = (vec![], Printed::default());
        let _ = prints.by_ref().take(OUTPUT).read_to_end(&mut printed);
        let _ = last.write_all(&printed);
        // It would stand still if nobody read the rest.
        if std::io::copy(&mut prints, &mut last).is_ok_and(|more| more > 0) {
            printed.extend_from_slice(b"\nThe test printed more than that.\n");
        }
        (printed, last.text())
    });
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let lines = BufReader::new(answers).lines().map_while(Result::ok);
        for said in lines.filter_map(|line| Said::read(&line)) {
            if tell.send(said).is_err() {
                return;
            }
        }
    });
    let (mut time, mut late) = (START, format!("the game didn't start within {} s", START.as_secs()));
    let mut has_begun = false;
    let answer = loop {
        match told.recv_timeout(time) {
            Ok(Said::Began) => {
                has_begun = true;
                time = one.limit + GRACE;
                late = format!("not done after {} s, and the game didn't end when it was told to", one.limit.as_secs_f64());
            }
            Ok(Said::Ended(said)) => break Ok(said),
            Err(mpsc::RecvTimeoutError::Timeout) => break Err(Some(std::mem::take(&mut late))),
            Err(mpsc::RecvTimeoutError::Disconnected) => break Err(None),
        }
    };
    let took = began.elapsed();
    // What it printed came before its answer, and nobody needs the rest of it.
    let _ = child.kill();
    let status = child.wait();
    let (printed, last) = reader.join().unwrap_or_default();
    let ended = match answer {
        Ok(said) => read(&said, &one.own, took),
        Err(Some(late)) => failed(late),
        Err(None) if !has_begun => {
            let text = String::from_utf8_lossy(&printed);
            failed(format!("the game didn't start: {}", why(&text)))
        }
        Err(None) => {
            let how = status.map_or_else(|e| e.to_string(), |status| status.to_string());
            let said = panicked(&String::from_utf8_lossy(&printed)).map(|said| format!(": {said}")).unwrap_or_default();
            failed(format!("the game ended before the test did ({how}){said}"))
        }
    };
    (printed, Ended { printed: last, ..ended })
}

/// What the player said when a fault of its own ended it, and where that was.
fn panicked(printed: &str) -> Option<String> {
    let mut lines = printed.lines().skip_while(|line| !(line.starts_with("thread '") && line.contains(" panicked at ")));
    let place = lines.next()?.split_once(" panicked at ")?.1.trim_end_matches(':');
    let said: Vec<&str> = lines.map(str::trim).take_while(|line| !line.is_empty() && !line.starts_with("note: ") && *line != "stack backtrace:").take(4).collect();
    Some(format!("{} (a fault of the engine at {place})", said.join(" ")))
}

/// What the player said when a fault of its own ended it, and where that was.
fn panicked(printed: &str) -> Option<String> {
    let mut lines = printed.lines().skip_while(|line| !(line.starts_with("thread '") && line.contains(" panicked at ")));
    let place = lines.next()?.split_once(" panicked at ")?.1.trim_end_matches(':');
    let said: Vec<&str> = lines.map(str::trim).take_while(|line| !line.is_empty() && !line.starts_with("note: ") && *line != "stack backtrace:").take(4).collect();
    Some(format!("{} (a fault of the engine at {place})", said.join(" ")))
}

/// Why a player ended that printed this. A mistake in a script has the place in the script below it.
fn why(printed: &str) -> &str {
    let mut lines = printed.lines().map(str::trim).filter(|line| !line.is_empty());
    let said = lines.clone().filter_map(|line| line.strip_prefix("horizon-player: ")).next_back();
    said.or_else(|| lines.clone().rfind(|line| line.contains("error["))).or_else(|| lines.next_back()).unwrap_or_default()
}

/// What the last line of the player says.
fn read(said: &Json, own: &str, took: Duration) -> Ended {
    let text = |name: &str| said.get(name).and_then(Json::as_str).map(str::to_owned);
    let outcome = match text("result").as_deref() {
        Some("passed") => Outcome::Passed,
        _ => {
            let place = said.get("at").and_then(|at| Some((at.get("file")?.as_str()?, at.get("line")?.as_usize()?)));
            // The player calls a script as its project does.
            let place = place.map(|(file, line)| (terminal::shown(&format!("{own}{file}")), line));
            Outcome::Failed(Failure::new(text("reason").unwrap_or_else(|| "it failed, and nobody says why".into()), place))
        }
    };
    let ticks = said.get("ticks").and_then(Json::as_u64);
    Ended { outcome, ticks, took: Some(took), cases: None, printed: None }
}

#[cfg(test)]
mod what_a_player_said {
    use super::panicked;

    #[test]
    fn a_fault_of_the_engine_is_told_with_its_place() {
        let printed = "a door opens\n\nthread 'main' (32696) panicked at src\\host.rs:346:17:\na script changed body unseen\nstack backtrace:\n   0: more\nnote: run with\n";
        assert_eq!(panicked(printed).as_deref(), Some("a script changed body unseen (a fault of the engine at src\\host.rs:346:17)"));
        assert_eq!(panicked("thread 'main' waits\n"), None);
    }
}

#[cfg(test)]
mod tests {
    use super::panicked;

    #[test]
    fn a_fault_of_the_engine_is_told_with_its_place() {
        let printed = "a door opens\n\nthread 'main' (32696) panicked at src\\host.rs:346:17:\na script changed body unseen\nstack backtrace:\n   0: more\nnote: run with\n";
        assert_eq!(panicked(printed).as_deref(), Some("a script changed body unseen (a fault of the engine at src\\host.rs:346:17)"));
        assert_eq!(panicked("thread 'main' waits\n"), None);
    }
}
