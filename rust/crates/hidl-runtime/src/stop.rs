//! What a script looks at before each round of a loop.
use std::sync::atomic::{AtomicU8, Ordering};

const CANCELLED: u8 = 1;
const FULL: u8 = 2;

/// Compiled code reads it as one byte and hands over to the interpreter when that isn't zero. So whatever else may
/// interrupt a loop costs nothing there: the interpreter finds out what it is.
#[derive(Debug, Default)]
pub struct StopFlag(AtomicU8);

impl StopFlag {
    /// Ends the script, from any thread.
    pub fn cancel(&self) {
        self.0.fetch_or(CANCELLED, Ordering::Release);
    }
    /// Takes [`Self::cancel`] back. The one who calls the script does it before the next function, since the time of the last
    /// one may have run out just as it ended.
    pub fn take_back(&self) {
        self.0.fetch_and(!CANCELLED, Ordering::Relaxed);
    }
    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed) & CANCELLED != 0
    }
    /// Whether there is anything to see to.
    #[inline(always)]
    pub(crate) fn is_raised(&self) -> bool {
        self.0.load(Ordering::Relaxed) != 0
    }
    /// The memory is filling up, and what nobody has any more should go.
    pub(crate) fn ask_to_tidy(&self) {
        self.0.fetch_or(FULL, Ordering::Relaxed);
    }
    pub(crate) fn is_full(&self) -> bool {
        self.0.load(Ordering::Relaxed) & FULL != 0
    }
    pub(crate) fn tidied(&self) {
        self.0.fetch_and(!FULL, Ordering::Relaxed);
    }
    /// The byte, for compiled code.
    pub(crate) fn byte(&self) -> *const u8 {
        self.0.as_ptr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taking_back_an_end_leaves_the_wish_to_tidy() {
        let flag = StopFlag::default();
        flag.ask_to_tidy();
        flag.cancel();
        assert!(flag.is_cancelled());
        flag.take_back();
        assert!(!flag.is_cancelled() && flag.is_full());
    }
}
