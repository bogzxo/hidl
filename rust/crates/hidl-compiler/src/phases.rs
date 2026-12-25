//! How long each step of compiling takes. With `HIDL_PHASES` set, every step says it to the error output when it is
//! done, the steps inside of another one further to the right and before it.

use std::cell::Cell;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

static ASKED: LazyLock<bool> = LazyLock::new(|| std::env::var_os("HIDL_PHASES").is_some());

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// A step that lasts until this is dropped, or until [`Step::next`].
#[must_use]
pub struct Step(Option<(&'static str, usize, Instant)>);

impl Step {
    pub fn new(name: &'static str) -> Self {
        Self(ASKED.then(|| (name, DEPTH.replace(DEPTH.get() + 1), Instant::now())))
    }

    /// The step after this one.
    pub fn next(&mut self, name: &'static str) {
        self.end();
        *self = Self::new(name);
    }

    fn end(&mut self) {
        if let Some((name, depth, since)) = self.0.take() {
            DEPTH.set(depth);
            say(name, depth, since.elapsed());
        }
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        self.end();
    }
}

/// Steps that take turns, as for one function after the other. Each is said as one sum when this is dropped.
pub struct Turns<const N: usize> {
    names: [&'static str; N],
    took: [Duration; N],
    since: Option<Instant>,
}

impl<const N: usize> Turns<N> {
    pub fn new(names: [&'static str; N]) -> Self {
        Self { names, took: [Duration::ZERO; N], since: ASKED.then(Instant::now) }
    }

    /// What was done since the last call belongs to the step with this number.
    pub fn was(&mut self, step: usize) {
        if let Some(since) = &mut self.since {
            let now = Instant::now();
            self.took[step] += now - *since;
            *since = now;
        }
    }
}

impl<const N: usize> Drop for Turns<N> {
    fn drop(&mut self) {
        if self.since.is_some() {
            for (name, took) in self.names.iter().zip(self.took) {
                say(name, DEPTH.get(), took);
            }
        }
    }
}

/// Does `work`, and says how long it took if somebody asked.
pub fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    if !*ASKED {
        return work();
    }
    let depth = DEPTH.replace(DEPTH.get() + 1);
    let since = Instant::now();
    let result = work();
    let took = since.elapsed();
    DEPTH.set(depth);
    say(name, depth, took);
    result
}

fn say(name: &str, depth: usize, took: Duration) {
    let took = took.as_secs_f64() * 1e3;
    eprintln!("{took:9.2} ms {}{name}", "  ".repeat(depth));
}
