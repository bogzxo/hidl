//! One test in the debugger, in place of a `main`. A test with parameters is given the simplest values that make it fail.
use super::{
    Stuck, Watch, has_parameters, named,
    rounds::{Rounds, give},
    scenes,
    values::{How, Round},
};
use crate::{SourceTree, execute, terminal::shown};
use hidl_compiler::{Program, Resolution, mir::FnId};
use hidl_runtime::{Vm, vm::Limits};
use std::{sync::Arc, time::Duration};

/// How many tests a message names.
const MOST_NAMED: usize = 10;

/// What somebody asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    /// The sentence of the test.
    pub test: String,
    pub seed: Option<u64>,
    /// Its script as the project calls it, if there is a project.
    pub file: Option<String>,
}

/// A test that was found.
#[derive(Clone, Copy)]
pub(crate) struct Found {
    pub id: FnId,
    has_parameters: bool,
}

/// How each machine is made ready for the test, so that all of them do the same.
#[derive(Clone, Default)]
pub(crate) struct Ready {
    /// The choices for its values, if it has parameters.
    choices: Option<Vec<u64>>,
    /// Whether the values of some modules can't be made here and the test doesn't need them.
    without_all: bool,
}

impl Asked {
    /// The test with this sentence, or what there is in its place.
    pub fn find(&self, res: &Resolution<'_>, root: &str, trees: &[SourceTree], program: &Program, tests: &[FnId]) -> Result<Found, String> {
        // As the project calls it, without its package.
        let script = |id: FnId| {
            let path = &res.files[program.mir().functions[id].source.0 as usize].path;
            path.split_once('/').filter(|_| res.project.is_some()).map_or(path.as_str(), |(_, own)| own)
        };
        let here = tests.iter().filter(|&&id| self.file.as_deref().is_none_or(|file| script(id) == file));
        let here: Vec<_> = here.map(|&id| (id, named(program, id))).collect();
        let mut fitting = here.iter().filter(|(_, test)| test.name == self.test);
        match (fitting.next(), fitting.next()) {
            (Some(&(id, _)), None) => return Ok(Found { id, has_parameters: has_parameters(res, id) }),
            (Some(&(one, _)), Some(&(other, _))) => {
                return Err(format!("There is a test \"{}\" in {} and in {}. Name the script", self.test, script(one), script(other)));
            }
            (None, _) => {}
        }
        let mut in_scenes = scenes::find(res, root, trees, Duration::MAX)?;
        in_scenes.retain(|one| self.file.as_deref().is_none_or(|file| one.is_of(file)));
        if let Some(one) = in_scenes.iter().find(|one| one.test.name == self.test) {
            let scene = one.test.scene.as_ref().map_or("", |scene| &scene.name);
            return Err(format!("The test \"{}\" runs in scenes.{scene}, so only the player can debug it", self.test));
        }
        let place = match &self.file {
            Some(file) => file.clone(),
            None => shown(root).trim_end_matches("project.hor").trim_end_matches('/').to_owned(),
        };
        let place = if place.is_empty() { "here".to_owned() } else { format!("in '{place}'") };
        if here.is_empty() {
            return Err(format!("There is no test {place}"));
        }
        let names: Vec<_> = here.iter().take(MOST_NAMED).map(|(_, test)| format!("\"{}\"", test.name)).collect();
        let more = match here.len().saturating_sub(MOST_NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        Err(format!("There is no test \"{}\" {place}. There is {}{more}", self.test, names.join(", ")))
    }

    /// Looks for the values of a test with parameters, and for the modules that it can do without. If the test ran `before`
    /// its scripts were changed, it gets the same values again.
    pub fn prepare(&self, program: &Arc<Program>, found: Found, before: Option<&Ready>, limit: Duration) -> Result<Ready, String> {
        let stuck = || -> Stuck {
            Box::new(|| {
                eprintln!("The test is in a call of the library that can't be ended");
                std::process::exit(1)
            })
        };
        let mut ready = Ready::default();
        let mut vm = execute::machine(program)?;
        let watch = Watch::new(vm.cancellation(), limit, stuck());
        let _ = vm.initialize();
        drop(watch);
        ready.without_all = vm.fault().is_some() && !vm.cancellation().is_cancelled();
        if found.has_parameters {
            ready.choices = before.and_then(|before| before.choices.clone());
        }
        if found.has_parameters && ready.choices.is_none() {
            let seed = self.seed.unwrap_or_else(|| fastrand::u64(1..1_000_000));
            let choices = Rounds::new(program, found.id, limit, seed, &stuck).failing();
            ready.choices = Some(choices.map_err(|failure| failure.reason)?);
        }
        Ok(ready)
    }
}

impl Ready {
    /// A machine for the test, which has not begun.
    pub fn machine(&self, program: &Arc<Program>, limits: Limits, id: FnId) -> Result<Vm, String> {
        let new = || {
            let mut vm = execute::machine_with(program, limits)?;
            if let Some(choices) = &self.choices {
                give(&mut vm, Round::new(How::Kept(choices.clone()), true))?;
            }
            Ok::<_, String>(vm)
        };
        let mut vm = new()?;
        if self.without_all {
            let _ = vm.initialize_alone(id);
            // The debugger shows what is wrong with a module that the test needs.
            if vm.fault().is_some() || vm.finish_tick().is_err() {
                return new();
            }
        }
        Ok(vm)
    }
}
