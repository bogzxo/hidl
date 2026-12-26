//! Calls that stand directly in `race(…)`, `all(…)` or before `within`. Each is a task of its own.
//!
//! The instruction only notes the function and its values. Once the function around it waits, the host asks for what is
//! to be started with [`Vm::next_start`] and makes each call with [`Vm::start_task`], as it makes any other. So such a call
//! has a stack of its own, compiled code needs nothing for it, and it only ends early while it waits.
//!
//! What it gives stays a value of the heap, so an object is the same one for whoever gets it. A state of the machine holds
//! all of it, so after going back it runs again by itself and stands in no record of tasks.
use super::*;
use crate::{
    portable::PortableValue,
    task::{TaskCombinator, TaskId, TaskStatus},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

/// So many of these calls may begin in one tick.
const MOST: u32 = 65_536;
/// So many may be inside each other, each started by the one before.
const DEEPEST: u32 = 100;

#[derive(Clone)]
enum State {
    /// Not begun. The function and its values, or only a time that runs already.
    Due(Vec<Value>),
    Runs,
    Waits(Handle<Coroutine>),
    Done(Value),
    /// A `race` or `all` with such a call among its parts.
    Parts,
    /// It gave nothing, because it failed or somebody ended it.
    Over,
    /// It waited while its script was changed and failed at what is gone since.
    Overtaken,
}

#[derive(Clone)]
struct Call {
    state: State,
    depth: u32,
    /// The tasks it started itself, which end with it if it is ended early.
    made: Vec<TaskId>,
}

#[derive(Clone, Default)]
pub(super) struct Calls {
    all: BTreeMap<TaskId, Call>,
    /// Those nobody was told of yet.
    open: BTreeSet<TaskId>,
    /// With how deep each is, the deepest first. What a call started itself begins before the one beside it.
    due: BTreeSet<(Reverse<u32>, TaskId)>,
    /// The one whose function runs, or stands still in a debugger.
    now: Option<TaskId>,
    /// How many began in which tick.
    count: (u64, u32),
}

impl Calls {
    pub(super) fn has(&self, id: TaskId) -> bool {
        self.all.contains_key(&id)
    }
    pub(super) fn is_overtaken(&self, id: TaskId) -> bool {
        self.all.get(&id).is_some_and(|call| matches!(call.state, State::Overtaken))
    }
    /// The task that runs has started another one.
    pub(super) fn made(&mut self, id: TaskId) {
        if let Some(now) = self.now
            && let Some(call) = self.all.get_mut(&now)
        {
            call.made.push(id);
        }
    }
    /// Goes on whatever becomes of the call that started it.
    pub(super) fn detach(&mut self, id: TaskId) {
        for call in self.all.values_mut() {
            call.made.retain(|&made| made != id);
        }
    }
    pub(super) fn running(&self) -> Option<TaskId> {
        self.now
    }
    /// The task of a function that goes on now.
    pub(super) fn goes_on(&mut self, id: Option<TaskId>) {
        self.now = id;
        if let Some(call) = id.and_then(|id| self.all.get_mut(&id))
            && matches!(call.state, State::Waits(_))
        {
            call.state = State::Runs;
        }
    }
    pub(super) fn forget(&mut self, is_there: impl Fn(&TaskId) -> bool) {
        self.all.retain(|id, _| is_there(id));
    }
    pub(super) fn has_some(&self) -> bool {
        !self.all.is_empty()
    }
    /// What only stands here.
    pub(super) fn roots(&self) -> impl Iterator<Item = Value> + '_ {
        self.all.values().flat_map(|call| match &call.state {
            State::Due(values) => values.clone(),
            State::Done(value) => vec![value.clone()],
            _ => vec![],
        })
    }
    pub(super) fn encode(&self, out: &mut crate::snapshot::Encoder) {
        out.len(self.all.len());
        for (id, call) in &self.all {
            out.u64(id.spawn_tick);
            out.u32(id.spawn_seq);
            let (tag, values, waits) = match &call.state {
                State::Due(values) => (0, values.as_slice(), None),
                State::Runs => (1, &[][..], None),
                State::Waits(handle) => (2, &[][..], Some(handle)),
                State::Done(value) => (3, std::slice::from_ref(value), None),
                State::Parts => (4, &[][..], None),
                State::Over => (5, &[][..], None),
                State::Overtaken => (6, &[][..], None),
            };
            out.tag(tag);
            out.len(values.len());
            for value in values {
                out.value(value);
            }
            if let Some(handle) = waits {
                out.key(handle.key);
            }
        }
    }
}

impl Vm {
    /// [`Op::Begin`]: a task for the call of `args[0]` with the others. What gives a task itself, as a `thread func`, stays
    /// that task.
    pub(super) fn begin(&mut self, p: &Program, base: usize, args: &[Reg]) -> Result<Value> {
        if self.concurrency.is_worker_isolate {
            let why = "A `thread func` starts no function of its own in `race`, `all` or before `within`.";
            return Err(Reason::Unfit(why.into()));
        }
        let callee = self.regs[base + args[0] as usize].clone();
        let closure = match callee {
            Value::Coroutine(_) if args.len() == 1 => return self.apart("wait".into(), State::Due(vec![callee])),
            Value::Closure(closure) => closure,
            _ => return Err(Reason::uncalled(&callee)),
        };
        #[cfg(feature = "bindings")]
        if let Some((name, route, export)) = self.hosts.get(&callee) {
            let given = self.call_host(base, args, name, route, export)?;
            return self.given_apart(name, given);
        }
        let function = self.heap.closure(closure)?.function;
        let mut values: Vec<Value> = args[1..].iter().map(|&r| self.regs[base + r as usize].clone()).collect();
        let Some(id) = p.dispatch(function) else {
            let given = match function {
                ClosureData::BOUND_HOST => self.call_bound(closure, &values)?,
                ClosureData::BOUND_LIST => {
                    let written = self.numbers_at(p).first().map(|l| (l.f32, l.f64));
                    self.call_bound_list(closure, &values, written)?
                }
                _ => return Err(Reason::FunctionRemoved),
            };
            return self.given_apart("call", given);
        };
        let id = p.called_with(id, values.len());
        let f = p.entry(id).ok_or(Reason::Invalid)?;
        if values.len() != f.params.len() {
            return Err(reason::miscounted(f.params.len(), values.len()));
        }
        for l in self.numbers_at(p) {
            let at = l.argument as usize;
            if let Some(&ty) = f.params.get(at)
                && let Some(value) = ops::float(ty, l.f32, l.f64)
            {
                values[at] = value;
            }
        }
        // A value that doesn't fit is a mistake of whoever gives it.
        for (value, &ty) in values.iter_mut().zip(&f.params) {
            match typed::widened(value, ty) {
                Some(wider) => *value = wider,
                None => self.guard(value, ty)?,
            }
        }
        if p.is_thread_function(id) {
            return self.spawn_task_fn(id, &values);
        }
        values.insert(0, callee);
        self.apart(f.name.clone(), State::Due(values))
    }

    /// The task for what a function of the host gave, which never waits itself.
    fn given_apart(&mut self, name: &str, given: Value) -> Result<Value> {
        match given {
            Value::Task(_) => Ok(given),
            Value::Coroutine(_) => self.apart(name.into(), State::Due(vec![given])),
            _ => self.apart(name.into(), State::Done(given)),
        }
    }

    fn apart(&mut self, name: String, state: State) -> Result<Value> {
        let tick = self.current_tick();
        let calls = &mut self.concurrency.calls;
        let around = calls.now.and_then(|now| calls.all.get(&now));
        let depth = around.map_or(0, |call| call.depth + 1);
        if calls.count.0 != tick {
            calls.count = (tick, 0);
        }
        calls.count.1 += 1;
        if depth > DEEPEST || calls.count.1 > MOST {
            return Err(Reason::Unfit(format!(
                "`{name}` is started again and again in `race`, `all` or before `within`, without an end. A function that \
                 starts itself there needs a way out, and a loop around one an `await 1fr;`."
            )));
        }
        let status = match state {
            State::Done(_) => TaskStatus::Completed(PortableValue::Null),
            _ => TaskStatus::Running,
        };
        let (id, task) = self.plain_task(name, None, status)?;
        let calls = &mut self.concurrency.calls;
        if matches!(state, State::Due(_)) {
            calls.due.insert((Reverse(depth), id));
        }
        calls.open.insert(id);
        calls.all.insert(id, Call { state, depth, made: vec![] });
        Ok(task)
    }

    /// A `race` or `all` that was made just now. With such a call in it, it is told of with them.
    pub(super) fn holds_calls(&mut self, id: TaskId, parts: &[TaskId]) {
        let calls = &mut self.concurrency.calls;
        if calls.all.is_empty() || !parts.iter().any(|&part| calls.has(part)) {
            return;
        }
        calls.open.insert(id);
        calls.all.insert(id, Call { state: State::Parts, depth: 0, made: vec![] });
    }

    /// Whether anything that was started this way has not ended.
    pub fn has_started(&self) -> bool {
        !self.concurrency.calls.open.is_empty()
    }

    /// The next call to be started, with whose it is. A host asks after each call it makes, also after one that goes on, and
    /// starts all there are, in this order: from left to right, and what one of them starts itself before the next one.
    pub fn next_start(&self) -> Option<(TaskId, Option<u64>)> {
        let &(_, id) = self.concurrency.calls.due.first()?;
        Some((id, self.concurrency.tasks.get(&id).and_then(|task| task.owner)))
    }

    /// Makes a call that [`Self::next_start`] named, up to where it waits first. It gives `null`, as what comes of it is for
    /// whoever has the task, and so is a mistake in it. A host that keeps an owner for each suspension notes this one too.
    pub fn start_task(&mut self, id: TaskId) -> Host<Value> {
        if self.status != Status::Ready {
            return Err(Trap::Busy);
        }
        let calls = &mut self.concurrency.calls;
        let call = calls.all.get_mut(&id).ok_or(Trap::StaleHandle)?;
        if !calls.due.remove(&(Reverse(call.depth), id)) {
            return Err(Trap::StaleHandle);
        }
        let State::Due(values) = std::mem::replace(&mut call.state, State::Runs) else {
            return Err(Trap::StaleHandle);
        };
        calls.now = Some(id);
        let out = match values[0] {
            Value::Closure(closure) => self.call_closure(closure, &values[1..]),
            ref time => self.wait_for(time.clone()),
        };
        self.concluded(out)
    }

    /// Goes on with `given` if there is nothing to wait for, or waits for it without a function that does so.
    fn wait_for(&mut self, given: Value) -> Host<Value> {
        let (token, task) = match given {
            Value::Coroutine(token) if self.heap.coroutine(token)?.version == 0 => {
                if self.remaining_timer(token)?.is_some_and(timers::TimerDelay::elapsed) {
                    return Ok(Value::Null);
                }
                (token, None)
            }
            Value::Task(task) => {
                let id = self.heap.task(task)?.id;
                match self.concurrency.tasks.get(&id).map(|task| &task.status) {
                    Some(TaskStatus::Completed(_)) => return Ok(self.value_of(id)?.unwrap_or(Value::Null)),
                    Some(TaskStatus::Running) => {}
                    _ => {
                        self.heard(id);
                        let why = self.why_failed(id);
                        let state = match self.concurrency.calls.is_overtaken(id) {
                            true => State::Overtaken,
                            false => State::Over,
                        };
                        self.end_call(TaskStatus::Failed(why), state);
                        return Ok(Value::Null);
                    }
                }
                let Value::Coroutine(token) = self.pending()? else {
                    return Err(Trap::StaleHandle);
                };
                (token, Some(id))
            }
            other => return Ok(other),
        };
        let handle = self.heap.alloc_coroutine(CoroutineData {
            function: u32::MAX,
            version: 1,
            pc: 0,
            stack: vec![],
        })?;
        self.park(handle, token, task, vec![], vec![])
    }

    /// What `h` waited for without a function is there, or failed.
    pub(super) fn arrived(&mut self, value: Result<Value>) -> Host<Value> {
        match value {
            Ok(value) => {
                self.heap.validate(&value)?;
                Ok(value)
            }
            Err(why) => {
                let state = match why {
                    Reason::Overtaken => State::Overtaken,
                    _ => State::Over,
                };
                let why = match why {
                    Reason::FailedAwait(why) => why,
                    why => why.to_string().into(),
                };
                self.end_call(TaskStatus::Failed(why), state);
                Ok(Value::Null)
            }
        }
    }

    /// Notes how a stretch of a started call ended. Every other call passes as it is.
    #[inline]
    pub(super) fn concluded(&mut self, out: Host<Value>) -> Host<Value> {
        match self.concurrency.calls.now {
            None => out,
            Some(id) => self.conclude(id, out),
        }
    }

    #[cold]
    fn conclude(&mut self, id: TaskId, out: Host<Value>) -> Host<Value> {
        // It stands still for a debugger, or where it failed until [`Self::fail_started`].
        if self.status == Status::Paused {
            return out;
        }
        if self.fail_started() {
            return Ok(Value::Null);
        }
        // What it gives may be something to wait for.
        let out = out.and_then(|given| self.wait_for(given));
        let is_over = self.concurrency.tasks.get(&id).is_none_or(|task| task.is_done());
        let calls = &mut self.concurrency.calls;
        calls.now = None;
        let Some(call) = calls.all.get_mut(&id) else { return Ok(Value::Null) };
        match out {
            // Somebody ended it while it ran.
            Err(Trap::Suspended(handle)) if is_over => {
                let _ = self.cancel_suspension(handle);
                self.end_made(id);
                Ok(Value::Null)
            }
            Err(Trap::Suspended(handle)) => {
                call.state = State::Waits(handle);
                Err(Trap::Suspended(handle))
            }
            _ if is_over => Ok(Value::Null),
            Ok(given) => {
                call.state = State::Done(given);
                call.made.clear();
                if let Some(task) = self.concurrency.task_mut(&id) {
                    task.status = TaskStatus::Completed(PortableValue::Null);
                }
                Ok(Value::Null)
            }
            Err(trap) => {
                call.state = State::Over;
                if let Some(task) = self.concurrency.task_mut(&id) {
                    let why = format!("Task '{}' failed: {trap}", task.name);
                    task.status = TaskStatus::Failed(why.into());
                }
                Ok(Value::Null)
            }
        }
    }

    /// The call that runs ends with `status`, and nothing comes of it.
    fn end_call(&mut self, status: TaskStatus, state: State) {
        let Some(id) = self.concurrency.calls.now else { return };
        if let Some(task) = self.concurrency.task_mut(&id)
            && !task.is_done()
        {
            task.status = status;
        }
        if let Some(call) = self.concurrency.calls.all.get_mut(&id) {
            call.state = state;
        }
        self.end_made(id);
    }

    /// Whether a fault happened in a call that was started this way. It is the mistake of that task then, for whoever waits
    /// for it, and the machine goes on. A host asks after a call with a fault, once nobody looks at it any more.
    ///
    /// If it waited while its script was changed and what it asks for is gone, whoever waited with it ends with
    /// [`Reason::Overtaken`], as it would have itself.
    pub fn fail_started(&mut self) -> bool {
        let Some(id) = self.concurrency.calls.now else { return false };
        let Some(fault) = &self.fault else { return false };
        let files = &self.program.mir().files;
        let path = &files[Source(fault.site.file as u32)].path;
        let name = self.concurrency.tasks.get(&id).map_or("", |task| &task.name);
        let text = format!("Task '{name}' failed at {path}:{}: {}", fault.line, fault.reason);
        let why = crate::TaskFailure { text, failure: Some(self.failure(&fault.reason, fault.site).into()) };
        let state = match self.current.is_some() && fault.reason.is_from_a_change() {
            true => State::Overtaken,
            false => State::Over,
        };
        self.end_call(TaskStatus::Failed(why), state);
        self.concurrency.calls.now = None;
        self.forget_fault();
        true
    }

    /// The call that runs is given up, as with [`Self::abandon`].
    pub(super) fn give_up_call(&mut self) {
        if self.concurrency.calls.now.is_some() && !self.fail_started() {
            self.end_call(TaskStatus::Cancelled, State::Over);
            self.concurrency.calls.now = None;
        }
    }

    /// Ends a task of this kind early, together with what it waits for and what it started.
    pub(super) fn drop_call(&mut self, id: TaskId, status: TaskStatus) {
        let mut todo = vec![(id, status)];
        while let Some((id, status)) = todo.pop() {
            let Some(task) = self.concurrency.task_mut(&id) else { continue };
            task.cancel.cancel();
            if task.is_done() {
                continue;
            }
            task.status = status;
            let parts = match &task.combinator {
                Some(TaskCombinator::All(parts) | TaskCombinator::Race(parts)) => parts.clone(),
                None => vec![],
            };
            let calls = &mut self.concurrency.calls;
            let Some(call) = calls.all.get_mut(&id) else { continue };
            let ended = parts.into_iter().chain(std::mem::take(&mut call.made));
            todo.extend(ended.map(|id| (id, TaskStatus::Cancelled)));
            calls.due.remove(&(Reverse(call.depth), id));
            if let State::Waits(handle) = std::mem::replace(&mut call.state, State::Over) {
                let _ = self.cancel_suspension(handle);
            }
        }
    }

    fn end_made(&mut self, id: TaskId) {
        let call = self.concurrency.calls.all.get_mut(&id);
        for made in call.map(|call| std::mem::take(&mut call.made)).unwrap_or_default() {
            self.drop_call(made, TaskStatus::Cancelled);
        }
    }

    /// Ends those of `owner` and gives how many there were.
    pub(super) fn drop_calls_of(&mut self, owner: u64) -> usize {
        let is_of = |id: &&TaskId| {
            let task = self.concurrency.tasks.get(id);
            task.is_some_and(|task| task.owner == Some(owner) && !task.is_done())
        };
        let ids: Vec<TaskId> = self.concurrency.calls.open.iter().filter(is_of).copied().collect();
        for &id in &ids {
            self.drop_call(id, TaskStatus::Cancelled);
        }
        ids.len()
    }

    /// The value of a task that is through.
    pub(super) fn value_of(&mut self, id: TaskId) -> Host<Option<Value>> {
        if let Some(Call { state: State::Done(value), .. }) = self.concurrency.calls.all.get(&id) {
            return Ok(Some(value.clone()));
        }
        match self.concurrency.tasks.get(&id).map(|task| &task.status) {
            Some(TaskStatus::Completed(value)) => Ok(Some(value.clone().into_heap(&mut self.heap)?)),
            _ => Ok(None),
        }
    }

    /// Tells of the started calls that ended, a round of them. A host does this behind its timers, wakes who waits for them
    /// with [`Self::due_task`], and does both again until this gives `false`. Only then a tick has nothing left for them.
    ///
    /// The limits come last: whoever is through in the tick in which its time ends was in time.
    pub fn deliver_started(&mut self) -> bool {
        if self.concurrency.calls.open.is_empty() {
            return false;
        }
        if self.settle_calls() {
            return true;
        }
        let (tick, time) = (self.current_tick(), self.timer_nanos);
        let is_late = |id: &&TaskId| {
            let task = self.concurrency.tasks.get(id);
            task.is_some_and(|task| {
                !task.is_done()
                    && (task.deadline_tick.is_some_and(|end| tick >= end)
                        || task.deadline_nanos.is_some_and(|end| time >= end))
            })
        };
        let late: Vec<TaskId> = self.concurrency.calls.open.iter().filter(is_late).copied().collect();
        for &id in &late {
            self.drop_call(id, TaskStatus::TimedOut);
        }
        !late.is_empty() && self.settle_calls()
    }

    fn settle_calls(&mut self) -> bool {
        let tick = self.current_tick();
        // The parts of a `race` are made before it, so they come first here.
        let open: Vec<TaskId> = self.concurrency.calls.open.iter().copied().collect();
        let mut any = false;
        for id in open {
            let Some(task) = self.concurrency.tasks.get(&id) else {
                self.concurrency.calls.open.remove(&id);
                continue;
            };
            if !task.is_done()
                && let Some(parts) = task.combinator.clone()
            {
                self.put_together(id, &parts);
            }
            let Some(task) = self.concurrency.task_mut(&id) else { continue };
            if task.is_done() && tick >= task.deliver_after_tick {
                task.delivered = true;
                any = true;
                let failed = match &task.status {
                    TaskStatus::Failed(why) => Some(why.clone()),
                    _ => None,
                };
                self.concurrency.calls.open.remove(&id);
                if let Some(why) = failed {
                    self.concurrency.unheard.add(id, tick, &why.text);
                }
            }
        }
        if any {
            self.forget_tasks();
        }
        any
    }

    /// Ends a `race` with its first part that is through, from the left, and an `all` with the last one.
    fn put_together(&mut self, id: TaskId, parts: &TaskCombinator) {
        let failed = |vm: &Self, part: &TaskId| match vm.concurrency.calls.is_overtaken(*part) {
            true => State::Overtaken,
            false => State::Over,
        };
        let status = |vm: &Self, part: &TaskId| {
            let task = vm.concurrency.tasks.get(part);
            task.map_or(TaskStatus::Cancelled, |task| task.status.clone())
        };
        let (parts, end) = match parts {
            TaskCombinator::Race(parts) => {
                let mut all = parts.iter().map(|part| (part, status(self, part)));
                let first = all.find(|(_, status)| !matches!(status, TaskStatus::Running));
                let Some((&part, end)) = first else { return };
                let value = matches!(end, TaskStatus::Completed(_)).then(|| self.value_of(part));
                (parts, value.map_or_else(|| Err((failed(self, &part), end)), Ok))
            }
            TaskCombinator::All(parts) => {
                let all: Vec<_> = parts.iter().map(|part| status(self, part)).collect();
                let is_open = |status: &TaskStatus| matches!(status, TaskStatus::Running);
                let is_fine = |status: &TaskStatus| matches!(status, TaskStatus::Completed(_));
                if let Some(at) = all.iter().position(|status| !is_open(status) && !is_fine(status)) {
                    (parts, Err((failed(self, &parts[at]), all[at].clone())))
                } else if all.iter().any(is_open) {
                    return;
                } else {
                    let values = parts.iter().map(|&part| Ok(self.value_of(part)?.unwrap_or(Value::Null)));
                    let values: Host<Vec<Value>> = values.collect();
                    let tuple = values.and_then(|values| self.heap.list_from(values));
                    (parts, Ok(tuple.map(|tuple| Some(Value::Tuple(tuple)))))
                }
            }
        };
        let (state, status) = match end {
            Ok(Ok(value)) => (State::Done(value.unwrap_or(Value::Null)), TaskStatus::Completed(PortableValue::Null)),
            Ok(Err(trap)) => (State::Over, TaskStatus::Failed(trap.to_string().into())),
            Err(end) => end,
        };
        if let Some(task) = self.concurrency.task_mut(&id) {
            task.status = status;
        }
        if let Some(call) = self.concurrency.calls.all.get_mut(&id) {
            call.state = state;
        }
        for &part in parts {
            self.cancel_task(part);
        }
    }

    /// Whether a call is put aside in the function or method `name`, or in one that it called.
    pub fn waits_in(&self, name: &str) -> bool {
        let is = |waits: &Suspension, frame: &Frame| {
            // With what it belongs to in front, and behind it the number of a form that was made for certain types.
            let full = &waits.program.mir().functions[frame.function].name;
            let own = full.split('$').next().unwrap_or(full);
            own.rsplit('.').next() == Some(name)
        };
        self.suspended.iter().any(|waits| waits.frames.iter().any(|frame| is(waits, frame)))
    }

    /// For a run without a host that has rows for what waits: starts what is to be started, wakes the started calls whose
    /// time has come, and tells of those that ended. `false` if there was nothing to do.
    pub(super) fn drive_started(&mut self) -> Host<bool> {
        let mut any = false;
        let stands = |vm: &Self, out: Host<Value>| match out {
            Err(trap) if vm.status != Status::Ready => Err(trap),
            _ => Ok(()),
        };
        while let Some((id, _)) = self.next_start() {
            any = true;
            let out = self.start_task(id);
            stands(self, out)?;
        }
        let is_started = |waiter: &Handle<Coroutine>| {
            self.suspension(*waiter).is_some_and(|at| self.suspended[at].apart.is_some())
        };
        let ready: Vec<_> = self.ready_timers().filter(is_started).collect();
        for waiter in ready {
            if self.suspension(waiter).is_some() {
                any = true;
                let out = self.resume(waiter, Value::Null);
                stands(self, out)?;
            }
        }
        Ok(self.deliver_started() || any)
    }

    /// Moves the clocks to when the next started call has something to do, for a run that doesn't take its time. `false` if
    /// none waits for a time, or a worker still works.
    pub fn skip_to_started(&mut self) -> Host<bool> {
        const FRAME: u64 = 16_666_667;
        if self.concurrency.in_flight > 0 {
            return Ok(false);
        }
        let (tick, time) = (self.current_tick(), self.timer_nanos);
        let waits = self.suspended.iter().filter_map(|s| self.timer_delay(s.handle).ok()?);
        let waits = waits.map(|delay| match delay {
            TimerDelay::Frames(frames) => (frames.saturating_mul(FRAME), frames),
            TimerDelay::Time(time) => {
                let nanos = u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
                (nanos, nanos / FRAME)
            }
        });
        let limits = self.concurrency.calls.open.iter().filter_map(|id| self.concurrency.tasks.get(id));
        let limits = limits.flat_map(|task| {
            let frames = task.deadline_tick.map(|end| end.saturating_sub(tick));
            let nanos = task.deadline_nanos.map(|end| end.saturating_sub(time));
            [frames.map(|n| (n.saturating_mul(FRAME), n)), nanos.map(|n| (n, n / FRAME))]
        });
        let Some((nanos, frames)) = waits.chain(limits.flatten()).min() else { return Ok(false) };
        self.set_current_tick(tick.saturating_add(frames));
        self.advance_timers(frames, std::time::Duration::from_nanos(nanos))?;
        Ok(true)
    }
}
