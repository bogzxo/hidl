//! Compile on save and publish separately at the host tick boundary.
//! For project or effect-aware resolution pass the caller's full Resolution
//! to Vm::prepare_reload so the original name environment is used.
use hidl_compiler::{Module, gameplay::schema, packages::extension, resolve_with_effects};
use hidl_runtime::Vm;
pub use hidl_runtime::vm::reload::{Error, Missed, Prepared, Report};

/// Whether the running program is that of a 3D project: it holds a 3D document, as a bundle does, or it uses
/// a name only a 3D project has.
pub(crate) fn is_3d(vm: &Vm) -> bool {
    let program = vm.program().mir();
    program.host_functions.iter().any(|name| schema::NAMES_3D.contains(&name.as_str()))
        || schema::is_3d(program.files.values().map(|file| file.text.as_ref()))
}

/// The names a host gives the program that runs, for compiling it once more.
pub(crate) fn host_names(vm: &Vm) -> Vec<&'static str> {
    let mut names = schema::host_names(is_3d(vm)).to_vec();
    // An extension has the library of Hex among its files, and that calls functions nobody else knows.
    if vm.program().mir().files.values().any(|file| file.text == extension::LIBRARY.script.source) {
        names.extend(extension::HOST_NAMES);
    }
    names
}

/// Compiles the program again with a new text for `path`, with the names it already runs with.
pub fn prepare(vm: &Vm, path: &str, source: &str) -> Result<Prepared, Error> {
    let files = vm
        .program()
        .mir()
        .files
        .values()
        .map(|file| Module {
            path: &file.path,
            source: if file.path == path {
                source
            } else {
                &file.text
            },
        })
        .collect::<Vec<_>>();
    vm.prepare_reload(path, &resolve_with_effects(&files, &host_names(vm)))
}
