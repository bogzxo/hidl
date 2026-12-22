//! Thin CLI entrypoint over the embeddable [`hidl_cli`] library.

use std::process::ExitCode;

fn main() -> ExitCode {
    if let Some(code) = hidl_cli::try_run_bundled_self() {
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    let code = hidl_cli::run_cli_args(std::env::args_os().skip(1));
    ExitCode::from(code.clamp(0, 255) as u8)
}
