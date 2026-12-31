//! Thin CLI entrypoint over the embeddable [`hidl_cli`] library.

use std::process::ExitCode;

/// A Mac allows a program from the Finder 256 open files, sockets and pipes, and this one gets by with that no better than what it
/// starts. A limit that can't be raised stays, which is no reason not to run.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn allow_many_open_files() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    // More than this macOS refuses, whatever it gives as the most.
    const ENOUGH: u64 = 10_240;
    let limit = getrlimit(Resource::Nofile);
    let wanted = limit.maximum.map_or(ENOUGH, |most| most.min(ENOUGH));
    if limit.current.is_some_and(|now| now < wanted)
        && let Err(why) = setrlimit(Resource::Nofile, Rlimit { current: Some(wanted), maximum: limit.maximum })
    {
        eprintln!("The limit of open files stays at {}: {why}", limit.current.unwrap_or_default());
    }
}

fn main() -> ExitCode {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    allow_many_open_files();
    if let Some(code) = hidl_cli::try_run_bundled_self() {
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    let code = hidl_cli::run_cli_args(std::env::args_os().skip(1));
    ExitCode::from(code.clamp(0, 255) as u8)
}
