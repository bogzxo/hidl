//! How long each step of compiling takes. With `HIDL_PHASES` set, every step says it to the error output when it is
//! done, the steps inside of another one further to the right and before it.

use std::cell::Cell;
use std::sync::LazyLock;
use std::time::Instant;

static ASKED: LazyLock<bool> = LazyLock::new(|| std::env::var_os("HIDL_PHASES").is_some());

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Does `work`, and says how long it took if somebody asked.
pub fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    if !*ASKED {
        return work();
    }
    let depth = DEPTH.replace(DEPTH.get() + 1);
    let since = Instant::now();
    let result = work();
    let took = since.elapsed().as_secs_f64() * 1e3;
    DEPTH.set(depth);
    eprintln!("{took:9.2} ms {}{name}", "  ".repeat(depth));
    result
}
