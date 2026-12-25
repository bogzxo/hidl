//! Room on the stack for scripts in which a lot is in each other, such as a row of a hundred `else if`.
use crate::Resolution;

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
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name("hidl deep".into()).stack_size(ROOM);
        let done = thread.spawn_scoped(scope, work).expect("the system gives a thread to compile a deep script").join();
        done.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
