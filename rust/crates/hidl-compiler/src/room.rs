//! Room on the stack for scripts in which a lot is in each other, such as a row of a hundred `else if`.
use crate::Resolution;
use std::sync::{Mutex, PoisonError};
use std::thread;

/// So deep every thread can go that compiles something, also in a debug build. Hardly any script is deeper.
const USUAL: u16 = 48;
/// The parser stops at a few hundred nodes in each other. In a debug build each takes about 20 KB.
const ROOM: usize = 64 << 20;

/// Does `work`, which goes down into the trees of the scripts. If one of them is deep it is done in a thread of its own
/// that has room for that.
pub(crate) fn with_room<T: Send>(res: &Resolution<'_>, work: impl FnOnce() -> T + Send) -> T {
    if res.files.iter().all(|file| file.ast.deepest <= USUAL) {
        return work();
    }
    in_a_thread(ROOM, work)
}

/// Does `work` in a thread with `room` bytes of stack, or right here where the system gives no such thread. A browser
/// gives none. A page is a release build, which needs much less for each node, and has a few megabytes itself.
fn in_a_thread<T: Send>(room: usize, work: impl FnOnce() -> T + Send) -> T {
    // The thread takes it out, so it is still there when none came.
    let work = Mutex::new(Some(work));
    let take = || work.lock().unwrap_or_else(PoisonError::into_inner).take().expect("only one of the two takes it");
    thread::scope(|scope| {
        match thread::Builder::new().name("hidl deep".into()).stack_size(room).spawn_scoped(scope, || take()()) {
            Ok(thread) => thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(_) => take()(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_done_here_when_there_is_no_thread_for_it() {
        let here = thread::current().id();
        assert_ne!(in_a_thread(ROOM, || thread::current().id()), here);
        // No system has so much room.
        assert_eq!(in_a_thread(isize::MAX as usize, || thread::current().id()), here);
    }
}
