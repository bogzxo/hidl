//! `test "stays inside" (size: int in 1 to 64) { … }`: runs a test with parameters for many values. If there are not many ways
//! they can be, it goes through all of them. Otherwise it takes the ends of the ranges first and then any others, and when one
//! fails it looks for the simplest that fails at the same place.
use super::{
    Failure, Stuck, Watch, go,
    values::{How, Round},
};
use crate::execute::{Waits, call_waiting, machine};
use fastrand::Rng;
use hidl_compiler::{Program, made_up::GIVES, mir::FnId};
use hidl_runtime::Vm;
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// If there are no more ways than this, each of them is a case.
const WAYS: usize = 2_000;
/// So many cases are enough where there are more.
const CASES: usize = 200;
/// So many of them are made up for that, as some may not fit a rule.
const TRIES: usize = 2_000;
/// So long, and so often, a simpler case is looked for. A build for tests of `hidl` itself takes a hundred times as long for a case.
const PATIENCE: Duration = Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 10 });
const LOOKS: usize = 2_000;

/// Which cases a test ran for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Cases {
    pub count: usize,
    /// Whether there are no others.
    pub are_all: bool,
    /// What makes up the same ones again.
    pub seed: Option<u64>,
}

pub(super) struct Rounds<'a> {
    pub program: &'a Arc<Program>,
    pub test: FnId,
    /// For all rounds together.
    pub limit: Duration,
    pub seed: u64,
    pub stuck: &'a dyn Fn() -> Stuck,
    began: Instant,
}

/// A case that fails.
struct Failed {
    choices: Vec<u64>,
    failure: Failure,
    told: Vec<String>,
    output: Vec<u8>,
}

enum Ended {
    /// With these choices.
    Passed(Vec<u64>),
    /// It never was one, because its values break a rule, as those of a struct with an `invariant` may.
    Unfit(String),
    Failed(Box<Failed>),
}

/// Why no more cases are tried.
enum Stop {
    /// A case fails, and this says how to get it again.
    Case(Box<Failed>, String),
    Broken(Failure),
}

/// Lets a machine give the test the values of this round.
pub(super) fn give(vm: &mut Vm, round: Round) -> Result<Rc<RefCell<Round>>, String> {
    let round = Rc::new(RefCell::new(round));
    let gives = Rc::clone(&round);
    let params = &[("what", "text"), ("first", "dynamic"), ("last", "dynamic"), ("takes_last", "bool")];
    let installed = vm.bindings_mut().install_effect(GIVES, params, "dynamic", move |_, asked| gives.borrow_mut().answer(asked));
    installed.map_err(|error| format!("{error:?}"))?;
    Ok(round)
}

impl<'a> Rounds<'a> {
    pub(super) fn new(program: &'a Arc<Program>, test: FnId, limit: Duration, seed: u64, stuck: &'a dyn Fn() -> Stuck) -> Self {
        Self { program, test, limit, seed, stuck, began: Instant::now() }
    }

    fn left(&self) -> Duration {
        self.limit.saturating_sub(self.began.elapsed())
    }

    /// Runs the test for its cases. If one fails, what it printed goes to `out`.
    pub(super) fn run(&self, out: &mut dyn std::io::Write) -> (Result<(), Failure>, Cases) {
        let (result, cases) = self.look();
        let result = result.map(drop).map_err(|stop| match stop {
            Stop::Broken(failure) => failure,
            Stop::Case(failed, more) => {
                let _ = out.write_all(&failed.output);
                failed.told(&more)
            }
        });
        (result, cases)
    }

    /// The choices of the simplest case that fails, or of the first one if none does.
    pub(super) fn failing(&self) -> Result<Vec<u64>, Failure> {
        match self.look().0 {
            Ok(first) => Ok(first),
            Err(Stop::Case(failed, _)) => Ok(failed.choices),
            Err(Stop::Broken(failure)) => Err(failure),
        }
    }

    /// Tries the cases until one fails, and gives the choices of the first one if none does.
    fn look(&self) -> (Result<Vec<u64>, Stop>, Cases) {
        match self.ways() {
            Ok(Some(ways)) => self.go_through(ways),
            Ok(None) => self.pick_some(),
            Err(failure) => (Err(Stop::Broken(failure)), Cases::default()),
        }
    }

    fn go_through(&self, ways: Vec<Vec<u64>>) -> (Result<Vec<u64>, Stop>, Cases) {
        let first = ways.first().cloned().unwrap_or_default();
        let of = ways.len();
        let cases = |count| Cases { count, are_all: count == of, seed: None };
        for (at, way) in ways.into_iter().enumerate() {
            match self.round(How::Kept(way)) {
                Err(failure) => return (Err(Stop::Broken(failure)), cases(at)),
                Ok(Ended::Failed(failed)) => {
                    return (Err(Stop::Case(failed, format!("case {} of {of}", at + 1))), cases(at + 1));
                }
                Ok(_) => {}
            }
        }
        (Ok(first), cases(of))
    }

    fn pick_some(&self) -> (Result<Vec<u64>, Stop>, Cases) {
        let mut rng = Rng::with_seed(self.seed);
        let mut cases = Cases { count: 0, are_all: false, seed: Some(self.seed) };
        let mut unfit = String::new();
        let mut first = None;
        for at in 0..TRIES {
            let how = match at {
                0 => How::First,
                1 => How::Last,
                _ => How::Any(rng.fork()),
            };
            match self.round(how) {
                Err(failure) => return (Err(Stop::Broken(failure)), cases),
                Ok(Ended::Unfit(why)) => {
                    unfit = why;
                    continue;
                }
                Ok(Ended::Passed(choices)) => {
                    cases.count += 1;
                    first.get_or_insert(choices);
                }
                Ok(Ended::Failed(failed)) => {
                    cases.count += 1;
                    let failed = self.simplest(*failed).into();
                    return (Err(Stop::Case(failed, format!("`--seed {}` makes up the same cases", self.seed))), cases);
                }
            }
            if cases.count == CASES {
                break;
            }
        }
        (first.ok_or_else(|| Stop::Broken(none_fits(&unfit))), cases)
    }

    /// All ways that the values can be, if there are not too many. The test itself doesn't run for that.
    fn ways(&self) -> Result<Option<Vec<Vec<u64>>>, Failure> {
        let mut found = vec![];
        let mut unfit = String::new();
        let mut next = Some(vec![]);
        let mut kept: Option<(Vm, Rc<RefCell<Round>>, Watch)> = None;
        for _ in 0..WAYS {
            let Some(choices) = next else { break };
            let round = Round::new(How::Kept(choices), false);
            let (mut vm, round, watch) = match kept.take() {
                Some((vm, last, watch)) => {
                    last.replace(round);
                    (vm, last, watch)
                }
                None => {
                    let (vm, round) = self.machine(round)?;
                    let watch = Watch::new(vm.cancellation(), self.left(), (self.stuck)());
                    (vm, round, watch)
                }
            };
            let result = call_waiting(&mut vm, Some(self.test), &[], &mut std::io::sink(), Waits::Skipped { until: self.limit });
            result.map_err(|error| Failure::new(error, None))?.ok();
            let fault = vm.fault().map(|fault| hidl_debug::describe_reason(&fault.reason));
            if self.left().is_zero() {
                return Err(Failure::late(self.limit, "its values take so long", None));
            }
            let made = round.borrow();
            if made.is_endless {
                return Ok(None);
            }
            if made.has_begun {
                found.push(made.chosen());
            }
            next = made.next();
            drop(made);
            match fault {
                Some(fault) => unfit = fault,
                None => kept = Some((vm, round, watch)),
            }
        }
        if next.is_some() {
            return Ok(None);
        }
        if found.is_empty() { Err(none_fits(&unfit)) } else { Ok(Some(found)) }
    }

    fn machine(&self, round: Round) -> Result<(Vm, Rc<RefCell<Round>>), Failure> {
        let broken = |message: String| Failure::new(message, None);
        let mut vm = machine(self.program).map_err(broken)?;
        let round = give(&mut vm, round).map_err(broken)?;
        Ok((vm, round))
    }

    /// Runs the test once, in a machine of its own.
    fn round(&self, how: How) -> Result<Ended, Failure> {
        let (vm, round) = self.machine(Round::new(how, true))?;
        let mut output = vec![];
        let result = go(self.program, vm, self.test, (self.left(), self.limit), &mut output, (self.stuck)());
        let round = round.borrow();
        Ok(match result {
            Ok(()) => Ended::Passed(round.chosen()),
            Err(failure) if !round.has_begun && !self.left().is_zero() => Ended::Unfit(failure.reason),
            Err(failure) => Ended::Failed(Box::new(Failed { choices: round.chosen(), failure, told: round.told.clone(), output })),
        })
    }

    /// The simplest case found that fails at the same place: with fewer choices, and with smaller ones.
    fn simplest(&self, mut failed: Failed) -> Failed {
        let until = Instant::now() + PATIENCE.min(self.left());
        let mut seen = HashSet::from([failed.choices.clone()]);
        let mut looks = 0;
        // Whether these fail too, and then they are the ones to go on with.
        let mut fail = |choices: Vec<u64>, failed: &mut Failed| {
            if looks == LOOKS || Instant::now() >= until || !seen.insert(choices.clone()) {
                return false;
            }
            looks += 1;
            let Ok(Ended::Failed(other)) = self.round(How::Kept(choices)) else { return false };
            let is_simpler = (other.choices.len(), &other.choices) < (failed.choices.len(), &failed.choices);
            if other.failure.at != failed.failure.at || !is_simpler {
                return false;
            }
            *failed = *other;
            true
        };
        loop {
            let before = failed.choices.clone();
            for size in [8, 4, 2, 1] {
                let mut at = 0;
                while at + size <= failed.choices.len() {
                    let mut fewer = failed.choices.clone();
                    fewer.drain(at..at + size);
                    if !fail(fewer, &mut failed) {
                        at += 1;
                    }
                }
            }
            let mut at = 0;
            while at < failed.choices.len() {
                let with = |chosen: u64, failed: &Failed| {
                    let mut choices = failed.choices.clone();
                    choices[at] = chosen;
                    choices
                };
                if failed.choices[at] > 0 && !fail(with(0, &failed), &mut failed) {
                    let mut passes = 0;
                    while failed.choices.get(at).is_some_and(|&fails| fails.saturating_sub(passes) > 1) {
                        let middle = passes + (failed.choices[at] - passes) / 2;
                        if !fail(with(middle, &failed), &mut failed) {
                            passes = middle;
                        }
                    }
                }
                at += 1;
            }
            if failed.choices == before {
                return failed;
            }
        }
    }
}

impl Failed {
    /// Why it fails, with the values and with what `more` says.
    fn told(self, more: &str) -> Failure {
        let Self { mut failure, told, .. } = self;
        let given = format!("\n  given: {}\n  {more}", told.join(", "));
        failure.reason.push_str(&given);
        if let Some(told) = &mut failure.told {
            told.push_str(&given);
        }
        failure
    }
}

fn none_fits(why: &str) -> Failure {
    Failure::new(format!("None of the values that `hidl test` can make up fits. {why}").trim().to_owned(), None)
}
