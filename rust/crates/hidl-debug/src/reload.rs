//! Compile on save and publish separately at the host tick boundary.
//! For project or effect-aware resolution pass the caller's full Resolution
//! to Vm::prepare_reload so the original name environment is used.
use hidl_compiler::{Module, resolve};
use hidl_runtime::Vm;
pub use hidl_runtime::vm::reload::{Error, Prepared, Report};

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
    vm.prepare_reload(path, &resolve(&files))
}
