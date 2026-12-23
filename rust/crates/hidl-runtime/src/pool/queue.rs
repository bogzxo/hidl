//! The two places where the threads of a pool wait for each other. `tests/waiting.rs` runs them in every order there is,
//! with the locks of loom in the place of those of the standard library.
use super::{Condvar, Mutex};
use std::collections::VecDeque;

/// What the workers have to do. Whether it has ended stands under the same lock as the work, and a worker holds that
/// lock from looking until it sleeps. So nobody can end it, or give work, between the two.
pub(crate) struct Queue<T> {
    state: Mutex<State<T>>,
    wake: Condvar,
}

struct State<T> {
    work: VecDeque<T>,
    ended: bool,
}

impl<T> Queue<T> {
    pub(crate) fn new() -> Self {
        let state = State {
            work: VecDeque::new(),
            ended: false,
        };
        Self {
            state: Mutex::new(state),
            wake: Condvar::new(),
        }
    }

    pub(crate) fn give(&self, work: impl IntoIterator<Item = T>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = state.work.len();
        state.work.extend(work);
        let given = state.work.len() - before;
        drop(state);
        match given {
            1 => self.wake.notify_one(),
            _ => self.wake.notify_all(),
        }
    }

    /// The workers finish what is there and then go.
    pub(crate) fn end(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).ended = true;
        self.wake.notify_all();
    }

    /// The next work, if there is any now.
    pub(crate) fn next(&self) -> Option<T> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .work
            .pop_front()
    }

    /// The next work. Waits for it, and is `None` when there won't be any.
    pub(crate) fn take(&self) -> Option<T> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(work) = state.work.pop_front() {
                return Some(work);
            }
            if state.ended {
                return None;
            }
            state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Counts the parts of a loop that are done.
pub(crate) struct Parts {
    open: Mutex<usize>,
    wake: Condvar,
}

impl Parts {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            open: Mutex::new(count),
            wake: Condvar::new(),
        }
    }

    pub(crate) fn done(&self) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        *open -= 1;
        self.wake.notify_all();
    }

    pub(crate) fn wait(&self) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        while *open > 0 {
            open = self.wake.wait(open).unwrap_or_else(|e| e.into_inner());
        }
    }
}
