//! One lifecycle hook of many instances, in one go.
//!
//! A game calls the same few functions for all of its entities every tick. What
//! leads from an instance to the function and to what that captured never
//! changes, so it is looked up once and kept in a row. Compiled code then runs
//! one instance after the other without going back to the host.
use super::*;
use crate::Object;
use hidl_compiler::gameplay::Lifecycle;

/// The function behind a hook of an instance, and where its captures are noted.
#[doc(hidden)]
#[derive(Clone, Copy, Default)]
pub struct HookRow {
    /// Slot, generation and branch of the instance. No live one has a zero key.
    pub key: u64,
    pub branch: u32,
    pub function: u32,
    /// The first of its words in [`HookRows::words`].
    pub words: u32,
    /// The first of those in [`HookRows::words`] that say what memory the hook
    /// will read.
    pub ahead: u32,
}
/// When rows were made. They say nothing about any other time.
#[doc(hidden)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct HookTime {
    code: u64,
    branch: u32,
    cells: u64,
}
#[doc(hidden)]
#[derive(Default)]
pub struct HookRows {
    pub made: HookTime,
    /// By hook, and by the handle slot of the instance.
    pub rows: [Vec<HookRow>; Lifecycle::COUNT],
    pub words: Vec<u64>,
}

/// Calls that a [`NativeTier`] makes one after the other.
pub struct HookCalls<'a> {
    pub instances: &'a [Handle<Object>],
    pub hook: Lifecycle,
    pub args: &'a [Value],
    /// The one to go on with.
    pub next: usize,
    /// Asked before each call who owns the tasks it starts, see
    /// [`Vm::set_current_owner`].
    pub owner: &'a mut dyn FnMut(usize) -> Option<u64>,
}

impl Vm {
    /// [`Self::call_lifecycle`] of all these instances. `owner` is asked before
    /// each call who owns the tasks it starts, by the index of the instance.
    /// Ends early with a call that waits or that failed. Returns how many were
    /// made and what became of the last one.
    pub fn call_lifecycle_each(
        &mut self,
        instances: &[Handle<Object>],
        hook: Lifecycle,
        args: &[Value],
        owner: &mut dyn FnMut(usize) -> Option<u64>,
    ) -> (usize, Host<Value>) {
        let mut calls = HookCalls {
            instances,
            hook,
            args,
            next: 0,
            owner,
        };
        let before = self.concurrency.current_owner;
        let mut last = Ok(Value::Null);
        while calls.next < instances.len() {
            let mut left = None;
            if self.ready().is_ok() && self.native_runs() {
                left = self.call_native_hooks(&mut calls);
            }
            if calls.next == instances.len() {
                break;
            }
            last = match left {
                Some(outcome) => self.settle_native(outcome),
                None => {
                    let owner = (calls.owner)(calls.next);
                    self.set_current_owner(owner);
                    self.call_lifecycle(instances[calls.next], hook, args)
                }
            };
            calls.next += 1;
            if last.is_err() || self.fault.is_some() {
                break;
            }
        }
        self.set_current_owner(before);
        (calls.next, last)
    }

    /// The closure behind a hook, or nothing if the instance has no such hook.
    #[doc(hidden)]
    pub fn hook(&self, instance: Handle<Object>, hook: Lifecycle) -> Host<Option<Handle<Closure>>> {
        let table = self
            .heap
            .hinted_field(instance, "$hidl.lifecycle", &self.lifecycle);
        let Some(Value::List(table)) = table else {
            self.heap.object(instance)?;
            return Err(Trap::ExpectedReference);
        };
        match self.heap.list(*table)?.get(hook as usize) {
            Some(Value::Closure(closure)) => Ok(Some(*closure)),
            Some(Value::Null) => Ok(None),
            _ => Err(Trap::ExpectedReference),
        }
    }

    /// The rows that hold now. They have to be given back.
    #[doc(hidden)]
    pub fn take_hook_rows(&mut self) -> HookRows {
        let now = self.hook_time();
        let mut rows = std::mem::take(&mut self.native.hooks);
        // The words of instances that are gone stay until then.
        const MANY: usize = 1 << 22;
        if rows.made != now || rows.words.len() > MANY {
            rows.rows.iter_mut().for_each(Vec::clear);
            rows.words.clear();
            rows.made = now;
        }
        rows
    }
    #[doc(hidden)]
    pub fn give_hook_rows(&mut self, rows: HookRows) {
        self.native.hooks = rows;
    }
    #[doc(hidden)]
    #[inline]
    pub fn hook_time(&self) -> HookTime {
        HookTime {
            code: self.native.changes,
            branch: self.heap.timeline(),
            cells: self.heap.cells_set(),
        }
    }
}
