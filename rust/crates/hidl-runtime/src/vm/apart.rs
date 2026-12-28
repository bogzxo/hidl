//! Calls that are a task of their own: those of an `async func`, and those that stand directly in `race(…)`, `all(…)` or
//! before `within`.
//!
//! Such a call begins at once, on top of the function that makes it. A [`Mark`] says where its frames begin. If it ends
//! without waiting, its task has the value and the function below goes on. At its first `await` its frames are cut off
//! there and wait by themselves, so from then on it has a stack of its own. Compiled code hands its frame over in front of
//! the instruction and needs nothing else for it.
//!
//! What it gives stays a value of the heap, so an object is the same one for whoever gets it. A state of the machine holds
//! all of it, so after going back it runs again by itself and stands in no record of tasks.
use super::*;
use crate::{
    portable::PortableValue,
    task::{TaskCombinator, TaskId, TaskStatus},
};
use std::collections::{BTreeMap, BTreeSet};

/// So many of these calls may begin before time goes on.
const MOST: u32 = 65_536;
/// So many may be inside each other, each started by the one before.
const DEEPEST: u32 = 100;

/// Where the frames of a call begin that has not waited yet, among those of the function that made it.
#[derive(Clone)]
pub(super) struct Mark {
    /// Its first frame. The one below made the call.
    pub(super) frame: usize,
    task: TaskId,
    /// The task that made it, if that is one itself.
    around: Option<TaskId>,
    /// The `Task`, and the register of the frame below that gets it.
    given: Value,
    to: Reg,
}

impl Mark {
    pub(super) fn root(&self) -> Value {
        self.given.clone()
    }
    /// The same call, whose frames begin at `frame` now.
    pub(super) fn moved(self, frame: usize) -> Self {
        Self { frame, ..self }
    }
}

#[derive(Clone)]
pub(super) enum State {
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
    /// What was put aside since the host asked last, see [`Vm::take_begun`].
    begun: Vec<(TaskId, Handle<Coroutine>)>,
    /// The one whose function runs, or stands still in a debugger.
    pub(super) now: Option<TaskId>,
    /// How many began in which tick since time went on.
    count: (u64, u32),
    /// Those that stand still, see [`super::paused`].
    pub(super) paused: BTreeMap<TaskId, super::paused::Pause>,
    /// Those that the host has started and not asked about yet, see [`Vm::start`].
    pub(super) kept: BTreeSet<TaskId>,
}

impl Calls {
    pub(super) fn has(&self, id: TaskId) -> bool {
        self.all.contains_key(&id)
    }
    pub(super) fn is_overtaken(&self, id: TaskId) -> bool {
        self.all.get(&id).is_some_and(|call| matches!(call.state, State::Overtaken))
    }
    /// What began until now no longer counts for [`MOST`].
    pub(super) fn time_goes_on(&mut self) {
        self.count.1 = 0;
    }
    /// The task that runs has started another one.
    pub(super) fn made(&mut self, id: TaskId) {
        if let Some(now) = self.now
            && let Some(call) = self.all.get_mut(&now)
        {
            call.made.push(id);
        }
    }
    pub(super) fn made_by(&self, id: TaskId) -> &[TaskId] {
        self.all.get(&id).map_or(&[], |call| &call.made)
    }
    /// Whether it stands still because of what it belongs to, and its limits with it.
    pub(super) fn stands_with(&self, id: TaskId) -> bool {
        self.paused.get(&id).is_some_and(|pause| pause.is_around())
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
        self.paused.retain(|id, _| is_there(id));
    }
    /// Whether a call gave something that takes room.
    pub(super) fn has_results(&self) -> bool {
        let is_small = |value: &Value| matches!(value, Value::Null | Value::Bool(_) | Value::Int(_) | Value::F32(_) | Value::F64(_));
        self.all.values().any(|call| matches!(&call.state, State::Done(value) if !is_small(value)))
    }
    pub(super) fn forget_results(&mut self, is_there: impl Fn(&TaskId) -> bool) {
        for (_, call) in self.all.iter_mut().filter(|(id, _)| !is_there(id)) {
            if let State::Done(value) = &mut call.state {
                *value = Value::Null;
            }
        }
    }
    pub(super) fn has_some(&self) -> bool {
        !self.all.is_empty()
    }
    /// What only stands here.
    pub(super) fn roots(&self) -> impl Iterator<Item = Value> + '_ {
        self.all.values().filter_map(|call| match &call.state {
            State::Done(value) => Some(value.clone()),
            _ => None,
        })
    }
    pub(super) fn encode(&self, out: &mut crate::snapshot::Encoder) {
        out.len(self.all.len());
        for (id, call) in &self.all {
            out.u64(id.spawn_tick);
            out.u32(id.spawn_seq);
            match &call.state {
                State::Runs => out.tag(1),
                State::Waits(handle) => {
                    out.tag(2);
                    out.key(handle.key);
                }
                State::Done(value) => {
                    out.tag(3);
                    out.value(value);
                }
                State::Parts => out.tag(4),
                State::Over => out.tag(5),
                State::Overtaken => out.tag(6),
            }
        }
        // A game that pauses nothing keeps the number it had before.
        if !self.paused.is_empty() {
            out.len(self.paused.len());
            for (id, pause) in &self.paused {
                out.u64(id.spawn_tick);
                out.u32(id.spawn_seq);
                pause.encode(out);
            }
        }
    }
}

impl Vm {
    /// [`Op::Begin`]: a task for the call of `args[0]` with the others, which begins now. What gives a task itself, as a
    /// `thread func`, stays that task. The function that makes the call goes on with the instruction behind this one, once
    /// the frames that are here now are gone. Gives how the run ends if it does.
    pub(super) fn begin(&mut self, p: &Program, base: usize, args: &[Reg], to: Reg) -> Result<Option<Host<Value>>> {
        // A hook that could wait only turns out not to while it runs.
        let of_hook = |vm: &Self| {
            let running = vm.frames.last().and_then(|frame| p.mir().functions.get(frame.function));
            running.is_some_and(|f| f.name.starts_with(hidl_compiler::bytecode::CHANGE))
        };
        if self.concurrency.is_worker_isolate && !of_hook(self) {
            let why = "A `thread func` starts no `async func`, and no function of its own in `race`, `all` or before `within`.";
            return Err(Reason::Unfit(why.into()));
        }
        let callee = self.regs[base + args[0] as usize].clone();
        let closure = match callee {
            Value::Coroutine(_) if args.len() == 1 => {
                self.given_apart("wait", callee, to)?;
                return Ok(None);
            }
            Value::Closure(closure) => closure,
            _ => return Err(Reason::uncalled(&callee)),
        };
        #[cfg(feature = "bindings")]
        if let Some((name, route, export)) = self.hosts.get(&callee) {
            let given = self.call_host(base, args, name, route, export)?;
            self.given_apart(name, given, to)?;
            return Ok(None);
        }
        let function = self.heap.closure(closure)?.function;
        let Some(id) = p.dispatch(function) else {
            let values: Vec<Value> = args[1..].iter().map(|&r| self.regs[base + r as usize].clone()).collect();
            let given = match function {
                ClosureData::BOUND_HOST => self.call_bound(closure, &values)?,
                ClosureData::BOUND_LIST => {
                    let written = self.numbers_at(p).first().map(|l| (l.f32, l.f64));
                    self.call_bound_list(closure, &values, written)?
                }
                _ => return Err(Reason::FunctionRemoved),
            };
            self.given_apart("call", given, to)?;
            return Ok(None);
        };
        let id = p.called_with(id, args.len() - 1);
        let f = p.entry(id).ok_or(Reason::Invalid)?;
        if p.is_thread_function(id) {
            let values = self.given_to_work(p, base, args, &f.params);
            let task = self.spawn_task_fn(id, &values)?;
            self.goes_on_with(to, task);
            return Ok(None);
        }
        if self.is_waited_for(p) {
            return self.begin_in_place(p, base, args, closure, id);
        }
        let around = self.concurrency.calls.now;
        let (task, given) = self.apart(&f.name, State::Runs)?;
        self.concurrency.calls.now = Some(task);
        self.marks.push(Mark { frame: self.frames.len(), task, around, given, to });
        match self.invoke(p, base, args) {
            Ok(native::Entered::Frame) => Ok(None),
            Ok(native::Entered::Value(value)) => {
                self.ended_apart(Ok(value));
                Ok(None)
            }
            Ok(native::Entered::Left) => Ok(self.take_over(p)),
            Ok(native::Entered::Fault(why)) => Err(why),
            // A value that doesn't fit is a mistake of whoever gives it. Nothing began.
            Err(why) => {
                self.marks.pop();
                let calls = &mut self.concurrency.calls;
                calls.now = around;
                calls.open.remove(&task);
                calls.all.remove(&task);
                self.concurrency.tasks.remove(&task);
                Err(why)
            }
        }
    }

    /// Whether the function on top is an `async func` that whoever called it waits for right away, and that starts nothing
    /// which could outlast it. Nobody ever sees its task then.
    fn is_waited_for(&self, p: &Program) -> bool {
        let Some((front, below)) = self.frames.split_last() else { return false };
        if !p.mir().in_place.contains(&front.function) || self.marks.last().is_some_and(|mark| mark.frame == below.len()) {
            return false;
        }
        let Some(caller) = below.last() else { return self.native.nested > 0 && self.native.is_waited_for };
        let code = p.entry(caller.function).and_then(|entry| entry.code.get(caller.pc as usize..));
        let Some([Code::Eval { dst, .. } | Code::CallStatic { dst, .. }, Code::Eval { op: Op::Yield, args, .. }, ..]) = code else {
            return false;
        };
        args[0] == *dst
    }

    /// Calls what an `async func` does as a function like any other, in the place of the one on top, which only starts it.
    fn begin_in_place(
        &mut self,
        p: &Program,
        base: usize,
        args: &[Reg],
        closure: Handle<Closure>,
        id: FnId,
    ) -> Result<Option<Host<Value>>> {
        let values: Vec<Value> = args[1..].iter().map(|&r| self.regs[base + r as usize].clone()).collect();
        let entry = p.entry(id).ok_or(Reason::Invalid)?;
        let captures = !self.heap.closure(closure)?.captures.is_empty();
        let room = self.regs.len() - base;
        self.regs.truncate(base);
        let front = self.frames.pop();
        // The `await` behind the call takes any value, and waits if it is a task. Without a frame below, compiled code does that
        // with what this run gives.
        let caller = self.frames.last().map(|caller| (caller.function, caller.pc));
        if self.native_ready(id)
            && let Some(done) = self.call_native(id, &values, captures.then_some(closure))
        {
            return match (done, caller) {
                (native::Entered::Value(value), Some((caller, pc))) => {
                    let (Code::Eval { dst, .. } | Code::CallStatic { dst, .. }) =
                        &p.entry(caller).ok_or(Reason::Invalid)?.code[pc as usize]
                    else {
                        return Err(Reason::Invalid);
                    };
                    self.goes_on_with(*dst, value);
                    Ok(None)
                }
                (native::Entered::Value(value), None) => Ok(Some(Ok(value))),
                (native::Entered::Left, _) => Ok(self.take_over(p)),
                (native::Entered::Fault(why), Some(_)) => Err(why),
                (native::Entered::Fault(why), None) => {
                    let site = self.native.site.take().unwrap_or(entry.debug_info[0]);
                    Ok(Some(self.record(why, site)))
                }
                (native::Entered::Frame, _) => unreachable!("the tier pushes no frame"),
            };
        }
        if let Err(why) = self.push(id, entry) {
            // There is no room for it, which is said where it was to start.
            self.frames.extend(front);
            self.regs.resize(base + room, Value::Null);
            return Err(why);
        }
        // Its parameters are those of the function that was on top, which has looked at the values already.
        let (given, held) = entry.inputs.split_at(entry.params.len());
        for (value, &r) in values.into_iter().zip(given) {
            self.regs[base + r as usize] = value;
        }
        for (&cell, &r) in self.heap.closure(closure)?.captures.iter().zip(held) {
            self.regs[base + r as usize] = Value::Cell(cell);
        }
        Ok(None)
    }

    /// The values for a `thread func`, with the numbers that are written out as what its parameters take.
    pub(super) fn given_to_work(&self, p: &Program, base: usize, args: &[Reg], params: &[Type]) -> Vec<Value> {
        let mut values: Vec<Value> = args[1..].iter().map(|&r| self.regs[base + r as usize].clone()).collect();
        for l in self.numbers_at(p) {
            let at = l.argument as usize;
            if let Some(&ty) = params.get(at)
                && let Some(value) = ops::float(ty, l.f32, l.f64)
            {
                values[at] = value;
            }
        }
        values
    }

    /// The task for what a function of the host gave, which never waits itself, or for a time.
    fn given_apart(&mut self, name: &str, given: Value, to: Reg) -> Result<()> {
        if matches!(given, Value::Task(_)) {
            self.goes_on_with(to, given);
            return Ok(());
        }
        let around = self.concurrency.calls.now;
        let (task, handle) = self.apart(name, State::Runs)?;
        self.concurrency.calls.now = Some(task);
        self.marks.push(Mark { frame: self.frames.len(), task, around, given: handle, to });
        self.ended_apart(Ok(given));
        Ok(())
    }

    /// The function on top goes on behind its call, which gave `value`.
    fn goes_on_with(&mut self, to: Reg, value: Value) {
        if let Some(frame) = self.frames.last_mut() {
            self.regs[frame.base + to as usize] = value;
            frame.pc += 1;
        }
    }

    /// The innermost call that has a mark is over, or waits. Its frames are gone, and who made it goes on with the task.
    pub(super) fn ended_apart(&mut self, out: Host<Value>) {
        let Some(mark) = self.marks.pop() else { return };
        let given = match self.only_starts(&mark, &out) {
            Some(task) => task,
            None => {
                if let Err(Trap::Suspended(handle)) = self.conclude(mark.task, out) {
                    self.concurrency.calls.begun.push((mark.task, handle));
                }
                mark.given
            }
        };
        self.concurrency.calls.now = mark.around;
        self.goes_on_with(mark.to, given);
    }

    /// The task of an `async func` that stands in a `race`, an `all` or before `within`. The call around it did nothing but
    /// start that, so it needs no task as well, which would be through a step later.
    fn only_starts(&mut self, mark: &Mark, out: &Host<Value>) -> Option<Value> {
        let Ok(given @ Value::Task(task)) = out else { return None };
        if self.status == Status::Paused || self.fault.is_some() {
            return None;
        }
        let task = self.heap.task(*task).ok()?.id;
        let calls = &mut self.concurrency.calls;
        calls.all.get(&mark.task).filter(|call| call.made == [task])?;
        calls.open.remove(&mark.task);
        calls.all.remove(&mark.task);
        self.concurrency.tasks.remove(&mark.task);
        if let Some(call) = calls.all.get_mut(&task) {
            call.depth = call.depth.saturating_sub(1);
        }
        if let Some(around) = mark.around.and_then(|id| calls.all.get_mut(&id)) {
            around.made.retain(|&made| made != mark.task);
            around.made.push(task);
        }
        Some(given.clone())
    }

    /// Cuts off the frames of the innermost call that has a mark, as it waits for the first time. Who made it goes on.
    pub(super) fn set_apart(&mut self, waiting: Handle<Coroutine>, task: Option<TaskId>) -> Host<()> {
        let (Some(mark), Some(top)) = (self.marks.last(), self.frames.last()) else { return Err(Trap::StaleHandle) };
        let first = mark.frame;
        let (function, version, pc) = (top.function.0, top.version, top.pc);
        let from = self.frames[first].base;
        let mut regs = self.regs.split_off(from);
        let handle = match self.heap.alloc_coroutine_take(function, version, pc, &mut regs) {
            Ok(handle) => handle,
            Err(trap) => {
                self.regs.append(&mut regs);
                return Err(trap);
            }
        };
        let mut frames = self.frames.split_off(first);
        frames.iter_mut().for_each(|frame| frame.base -= from);
        let own = self.handlers.partition_point(|handler| (handler.frame as usize) < first);
        let mut handlers = self.handlers.split_off(own);
        handlers.iter_mut().for_each(|handler| handler.frame -= first as u32);
        let out = self.park(handle, waiting, task, frames, handlers);
        self.ended_apart(out);
        Ok(())
    }

    /// The innermost call that has a mark failed, and no `try` of its own takes it. It is the mistake of its task, for
    /// whoever waits for that, and who made the call goes on.
    pub(super) fn failed_apart(&mut self, reason: &Reason, site: Site) {
        let Some(mark) = self.marks.pop() else { return };
        if let Some(first) = self.frames.get(mark.frame) {
            self.regs.truncate(first.base);
            self.frames.truncate(mark.frame);
        }
        let own = self.handlers.partition_point(|handler| (handler.frame as usize) < mark.frame);
        self.handlers.truncate(own);
        self.fail_call(reason, site);
        self.concurrency.calls.now = mark.around;
        self.goes_on_with(mark.to, mark.given);
    }

    /// The whole run ends, together with the calls that began in it and have not waited yet.
    pub(super) fn give_up_marks(&mut self) {
        while let Some(mark) = self.marks.pop() {
            self.drop_call(mark.task, TaskStatus::Cancelled);
            self.concurrency.calls.now = mark.around;
        }
    }

    pub(super) fn apart(&mut self, name: &str, state: State) -> Result<(TaskId, Value)> {
        // What an `async func` does is a function of its own, and nobody has to know that.
        let name = hidl_compiler::bytecode::readable(name);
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
                "`{name}` is started again and again without an end. A function that starts itself needs a way out, and a loop \
                 that starts one an `await 1fr;`."
            )));
        }
        let (id, task) = self.plain_task(name, None, TaskStatus::Running)?;
        self.concurrency.tasks.is_call(&id);
        let calls = &mut self.concurrency.calls;
        calls.open.insert(id);
        calls.all.insert(id, Call { state, depth, made: vec![] });
        Ok((id, task))
    }

    /// A `race` or `all` that was made just now. With such a call in it, it is told of with them.
    pub(super) fn holds_calls(&mut self, id: TaskId, parts: &[TaskId]) {
        let calls = &mut self.concurrency.calls;
        if calls.all.is_empty() || !parts.iter().any(|&part| calls.has(part)) {
            return;
        }
        calls.open.insert(id);
        calls.all.insert(id, Call { state: State::Parts, depth: 0, made: vec![] });
        self.concurrency.tasks.is_call(&id);
    }

    /// Whether anything that was started this way has not ended.
    pub fn has_started(&self) -> bool {
        !self.concurrency.calls.open.is_empty()
    }

    /// What began as a task of its own since the last time and waits now, with whose it is. A host that keeps an owner for
    /// each suspension asks after each call it makes, also after one that goes on.
    pub fn take_begun(&mut self) -> Vec<(Handle<Coroutine>, Option<u64>)> {
        let state = &mut self.concurrency;
        let begun = std::mem::take(&mut state.calls.begun).into_iter();
        // One that began later may have ended it.
        let waits = |&(id, handle): &(TaskId, Handle<Coroutine>)| {
            state.calls.all.get(&id).is_some_and(|call| matches!(call.state, State::Waits(at) if at == handle))
        };
        begun.filter(waits).map(|(id, handle)| (handle, state.tasks.get(&id).and_then(|task| task.owner))).collect()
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
                self.pause_what_waits(id);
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

    /// The call with a task of its own whose function runs now, or stands still in a debugger. Nothing in what the host called.
    pub fn running_call(&self) -> Option<TaskId> {
        self.concurrency.calls.running()
    }

    /// Whether that call has not waited yet, so that the function that made it stands below it. Gives the call of that function.
    pub fn call_below(&self) -> Option<Option<TaskId>> {
        let mark = self.marks.last().filter(|mark| Some(mark.task) == self.running_call())?;
        Some(mark.around)
    }

    /// Whether that call is through, however it ended.
    pub fn is_call_over(&self, id: TaskId) -> bool {
        let state = self.concurrency.calls.all.get(&id).map(|call| &call.state);
        state.is_none_or(|state| matches!(state, State::Done(_) | State::Over | State::Overtaken))
    }

    /// The calls that this one was started in, the nearest first.
    pub fn calls_around(&self, id: TaskId) -> Vec<TaskId> {
        let all = &self.concurrency.calls.all;
        let around = |id: &TaskId| all.iter().find(|(_, call)| call.made.contains(id)).map(|(&by, _)| by);
        std::iter::successors(around(&id), around).take(DEEPEST as usize).collect()
    }

    /// Whether a fault happened in a call that was started this way. It is the mistake of that task then, for whoever waits
    /// for it, and the machine goes on. A host asks after a call with a fault, once nobody looks at it any more.
    ///
    /// If it waited while its script was changed and what it asks for is gone, whoever waited with it ends with
    /// [`Reason::Overtaken`], as it would have itself.
    pub fn fail_started(&mut self) -> bool {
        if self.concurrency.calls.now.is_none() {
            return false;
        }
        let Some(fault) = self.fault.take() else { return false };
        self.fail_call(&fault.reason, fault.site);
        self.concurrency.calls.now = None;
        self.forget_fault();
        true
    }

    /// The call that runs ends with this mistake.
    fn fail_call(&mut self, reason: &Reason, site: Site) {
        let Some(id) = self.concurrency.calls.now else { return };
        let (at, line) = self.placed(reason, site);
        let path = &self.program.mir().files[Source(at.file as u32)].path;
        let name = self.concurrency.tasks.get(&id).map_or("", |task| &task.name);
        let text = format!("Task '{name}' failed at {path}:{line}: {reason}");
        let why = crate::TaskFailure { text, failure: Some(self.failure(reason, at).into()) };
        let state = match self.current.is_some() && reason.is_from_a_change() {
            true => State::Overtaken,
            false => State::Over,
        };
        self.end_call(TaskStatus::Failed(why), state);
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
        if self.settle_calls() || self.goes_on_late() {
            return true;
        }
        let (tick, time) = (self.current_tick(), self.timer_nanos);
        let is_late = |id: &&TaskId| {
            let task = self.concurrency.tasks.get(id);
            task.is_some_and(|task| {
                !task.is_done()
                    && !self.concurrency.calls.stands_with(**id)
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

    /// Whether somebody waits for a task that ended while they stood still, and goes on in this tick.
    fn goes_on_late(&self) -> bool {
        self.concurrency.task_waiters.iter().any(|&(waiter, id)| {
            self.concurrency.tasks.get(&id).is_some_and(|task| task.delivered)
                && self.suspension(waiter).is_some()
                && !self.waits_paused(waiter)
        })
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

    /// Where in the source a call that was put aside waits.
    pub fn waits_at(&self, handle: Handle<Coroutine>) -> Option<Site> {
        let waits = &self.suspended[self.suspension(handle)?];
        let frame = waits.frames.last()?;
        waits.program.entry(frame.function)?.debug_info.get(frame.pc as usize).copied()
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

    /// For a run without a host that has rows for what waits: wakes the started calls whose time has come, and tells of
    /// those that ended. `false` if there was nothing to do.
    pub(super) fn drive_started(&mut self) -> Host<bool> {
        let mut any = false;
        let stands = |vm: &Self, out: Host<Value>| match out {
            Err(trap) if vm.status != Status::Ready => Err(trap),
            _ => Ok(()),
        };
        self.concurrency.calls.begun.clear();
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
    /// none waits for a time, or a worker still works, or something may come from outside.
    pub fn skip_to_started(&mut self) -> Host<bool> {
        if self.concurrency.in_flight > 0 || self.waits_for_outside() {
            return Ok(false);
        }
        let Some((nanos, frames)) = self.next_time() else { return Ok(false) };
        self.set_current_tick(self.current_tick().saturating_add(frames));
        self.advance_timers(frames, std::time::Duration::from_nanos(nanos))?;
        Ok(true)
    }

    /// When the next wait or limit is over, from now on in nanoseconds and in frames.
    pub(super) fn next_time(&self) -> Option<(u64, u64)> {
        const FRAME: u64 = 16_666_667;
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
        waits.chain(limits.flatten()).min()
    }
}
