//! A program that runs, compiled again from its files while it does. Whoever has its window does that when they are saved.
use crate::{execute, folder_of, project, with_sources};
use hidl_compiler::bytecode::{CompileError, RelinkError};
use hidl_runtime::vm::{
    Vm,
    reload::{Error, Prepared, Replacing},
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// What was started, with the command line it was started by.
#[derive(Clone)]
pub struct Running {
    paths: Vec<PathBuf>,
    flags: project::Flags,
}

thread_local! {
    static NOW: RefCell<Option<Running>> = const { RefCell::new(None) };
}

/// Notes what runs from here on, until it is dropped.
pub(crate) struct Noted(());

pub(crate) fn note(paths: &[PathBuf], flags: &project::Flags) -> Noted {
    NOW.set(Some(Running { paths: paths.to_vec(), flags: flags.clone() }));
    Noted(())
}
impl Drop for Noted {
    fn drop(&mut self) {
        NOW.take();
    }
}

impl Running {
    /// The program of this thread. Nothing for one that was published, since its files are inside of it.
    pub fn now() -> Option<Self> {
        NOW.with_borrow(Clone::clone)
    }

    pub fn folder(&self) -> &Path {
        match self.paths[0].is_dir() {
            true => &self.paths[0],
            false => folder_of(&self.paths[0]),
        }
    }

    /// The program that the files are now, or what is wrong with it. That takes a while, so another thread does it.
    pub fn compile(&self, replacing: &Replacing) -> Result<Prepared, String> {
        with_sources(&self.paths, false, &self.flags, |res, _, _, _| {
            if res.errors.iter().any(|error| error.severity.is_error()) {
                return Err(execute::refused(res, CompileError::Type(res.errors.clone()), false));
            }
            replacing.changes(res).map_err(|why| match why {
                Error::Compile(RelinkError::Compile(why)) => execute::refused(res, why, false),
                Error::Module => "A script was removed. Restart the program to apply the change".into(),
                why => hidl_debug::describe_reload_error(&why),
            })
        })
    }
}

/// Puts the program that [`Running::compile`] made in the place of the one that `vm` runs. Its variables and objects stay, and a
/// function that waits goes on as it was until it returns. Gives what those objects didn't get.
pub fn take(vm: &mut Vm, made: Prepared) -> Result<Vec<String>, String> {
    let before = vm.shared_program().clone();
    let wrong = |why: Error| hidl_debug::describe_reload_error(&why);
    let mut report = vm.apply_reload(made).map_err(wrong)?;
    report.missed.extend(vm.catch_up_all(&before).map_err(|why| wrong(why.into()))?);
    Ok(report.missed.iter().map(|missed| hidl_debug::describe_missed(vm.program(), missed)).collect())
}
