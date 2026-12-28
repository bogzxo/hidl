//! What a function of the library waits for, such as the answer of a server or the end of another program.
//!
//! The work is done on a thread of its own, and the script gets a token to wait for. So the function that called it waits, and
//! the rest of the program goes on: the window is drawn, a server answers, other calls get on. Where a script can't wait, as in
//! a `thread func` and outside of every function, the work is done at once and whoever called it stands still, see
//! [`Heap::can_wait`].
use crate::support::*;
use hidl_runtime::vm::{Came, Vm, Waiter};
use hidl_runtime::{Coroutine, Handle};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};

/// So many of them are at work at the same time. The others have to wait until one is through.
const AT_ONCE: usize = 32;
const NO_THREAD: &str = "can't start a thread";
const DRAWN: &str = "layouts can't wait for this. Call it in a function, such as one of `on_pressed`, and keep \
                     what it gives in a variable that the layout shows";

/// What came out of the work, as a value for the script.
type Made = Box<dyn FnOnce(&mut Heap) -> Result<V> + Send>;

struct Order {
    world: u32,
    token: Handle<Coroutine>,
    made: Receiver<Made>,
}

thread_local! {
    /// What the scripts of this thread wait for.
    static ORDERS: RefCell<Vec<Order>> = const { RefCell::new(Vec::new()) };
    /// How often [`BELL`] had rung when somebody looked for what is through the last time.
    static HEARD: Cell<u64> = const { Cell::new(0) };
}

/// Rings when some work is through, whoever waits for it. The number says how often it has.
static BELL: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());

fn rung() -> MutexGuard<'static, u64> {
    BELL.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Only its threads for work that blocks are used. It has as many of them as there is work, and they end when there is none.
static THREADS: LazyLock<Option<Runtime>> = LazyLock::new(|| {
    Builder::new_current_thread().thread_name("hidl waits").max_blocking_threads(AT_ONCE).build().ok()
});

/// Does `work` and gives what `then` makes of it. `context` is the name of the function in the library.
pub(crate) fn wait_for<T: Send + 'static>(
    h: &mut Heap,
    context: &str,
    work: impl FnOnce() -> Result<T> + Send + 'static,
    then: fn(&mut Heap, T) -> Result<V>,
) -> Result<V> {
    if crate::ui::is_drawing() {
        return Err(fail(context, DRAWN));
    }
    if !h.can_wait() {
        let done = work()?;
        return then(h, done);
    }
    let threads = THREADS.as_ref().ok_or_else(|| fail(context, NO_THREAD))?;
    let (world, token) = (h.world(), h.alloc_token()?);
    let (tell, made) = channel::<Made>();
    let limits = limits();
    threads.spawn_blocking(move || {
        // They are those of a thread, and this one may have done something for another program before.
        set_limits(limits);
        let done = work();
        // Nobody may listen any more.
        let _ = tell.send(Box::new(move |h| then(h, done?)));
        *rung() += 1;
        BELL.1.notify_all();
    });
    ORDERS.with_borrow_mut(|orders| orders.push(Order { world, token, made }));
    Ok(V::Coroutine(token))
}

/// The next script that has what it waited for.
pub(crate) fn next_waiter(vm: &mut Vm) -> Option<Came> {
    let world = vm.heap().world();
    HEARD.set(*rung());
    loop {
        let (token, made) = ORDERS.with_borrow_mut(|orders| {
            let mut at = 0;
            while at < orders.len() {
                let order = &orders[at];
                let mine = order.world == world && vm.waiter_of(order.token) != Waiter::Paused;
                match mine.then(|| order.made.try_recv()) {
                    Some(Ok(made)) => return Some((orders.remove(at).token, Some(made))),
                    // The work broke off without a word.
                    Some(Err(TryRecvError::Disconnected)) => return Some((orders.remove(at).token, None)),
                    Some(Err(TryRecvError::Empty)) | None => at += 1,
                }
            }
            None
        })?;
        // Whoever was stopped meanwhile gets nothing.
        let Waiter::There(waiter) = vm.waiter_of(token) else { continue };
        let given = match made {
            Some(made) => made(vm.heap_mut()).map_err(|why| match why {
                Error::Failed(why) => why,
                other => format!("{other:?}"),
            }),
            None => Err("operation canceled".into()),
        };
        return Some((waiter, given));
    }
}

/// Whether somebody in this machine waits for work that isn't through.
pub(crate) fn has_some(vm: &Vm) -> bool {
    let world = vm.heap().world();
    ORDERS.with_borrow(|orders| orders.iter().any(|order| order.world == world && vm.waiter_of(order.token) != Waiter::Gone))
}

/// Has the thread sleep until some work is through, but no longer than this.
pub(crate) fn rest(at_most: Duration) {
    let heard = HEARD.get();
    drop(BELL.1.wait_timeout_while(rung(), at_most, |now| *now == heard));
}

/// Forgets what a machine waits for when it is dropped. The work itself goes on to its end.
pub(crate) struct Guard(pub(crate) u32);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = ORDERS.try_with(|orders| orders.try_borrow_mut().map(|mut orders| orders.retain(|order| order.world != self.0)));
    }
}
