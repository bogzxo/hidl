//! Running the debuggee: as compiled code wherever nothing looks at it.
use super::*;
use hidl_runtime::vm::{Reason, debug::Sight};
use stops::Clock;

impl Adapter {
    /// Start the entry. If nothing looks at its first instruction it only runs
    /// with the next [`Self::go`], and compiled code can have all of it.
    pub(super) fn start(&mut self, call: history::Call) {
        self.stops.entry = self.target.entry;
        let entry = self.target.entry.map(|id| id.0 as usize);
        let looks = self.every()
            || !self.vm().is_initialized()
            || entry.is_none_or(|id| self.watched().get(id) == Some(&true));
        if looks {
            self.enter(&call, Some(0));
        } else {
            (self.step, self.furthest) = (1, 1);
            self.pending = Some(call);
        }
    }
    /// Get to the first instruction of an entry that waits to start.
    pub(super) fn begin_pending(&mut self) {
        if let Some(call) = self.pending.take() {
            self.enter(&call, Some(0));
        }
    }
    /// Whether the session looks at every instruction for now.
    fn every(&self) -> bool {
        self.stops.record.is_some()
            || !self.stops.watches.is_empty()
            || matches!(self.stops.running, Some(Run::In | Run::Entry))
    }
    /// Start the entry and run it for at most `limit` instructions.
    pub(super) fn enter(&mut self, call: &history::Call, limit: Option<u64>) {
        self.stops.clock = Clock {
            base: self.vm().steps(),
            extra: 0,
        };
        self.stops.entry = self.target.entry;
        self.stops.previous = None;
        self.stops.seen = None;
        self.observed(limit, |vm| match call {
            history::Call::Initialize => vm.initialize(),
            history::Call::Function(id, args) => vm.call(*id, args),
            history::Call::Closure(h, args) => vm.call_closure(*h, args),
        });
    }
    /// Run on until something happens, or for at most `limit` instructions.
    pub(super) fn go(&mut self, limit: Option<u64>) {
        if self.waiting.is_some() {
            self.poll_wait();
        } else if let Some(call) = self.pending.take() {
            self.enter(&call, limit);
        } else {
            self.observed(limit, Vm::debug_go);
        }
    }
    /// What there is to look at, for at most `limit` instructions from here.
    pub(super) fn sight(&mut self, limit: Option<u64>) -> Sight {
        let functions = self.watched();
        // A step in a call beside others may end in one around it, whose stack is deeper.
        let is_beside = self.stops.within.as_ref().is_some_and(stops::Within::is_beside);
        let every = self.every() || is_beside && matches!(self.stops.running, Some(Run::Over(_) | Run::Out(_)));
        let before = self.before.clone().filter(|_| functions.contains(&true));
        Sight {
            functions,
            before,
            depth: match self.stops.running {
                _ if every => usize::MAX,
                Some(Run::Over(depth)) => depth,
                Some(Run::Out(depth)) => depth.saturating_sub(1),
                _ => 0,
            },
            until: limit.map_or(u64::MAX, |n| self.vm().steps().saturating_add(n)),
        }
    }
    fn observed(
        &mut self,
        limit: Option<u64>,
        run: impl FnOnce(&mut Vm) -> std::result::Result<V, Trap>,
    ) {
        let result = self.looking(limit, run);
        self.boundary(result);
    }
    /// Has `run` stop where somebody wants to.
    pub(super) fn looking<R>(&mut self, limit: Option<u64>, run: impl FnOnce(&mut Vm) -> R) -> R {
        let sight = self.sight(limit);
        // Going back is short and has to be done at once.
        let attention = match self.stops.quiet && !self.follower {
            true => Default::default(),
            false => self.attention.clone(),
        };
        // What was seen once and is only run again doesn't stop.
        let caught = self.errors.caught && !self.stops.quiet;
        let stops = Box::new(std::mem::take(&mut self.stops));
        let vm = &mut self.target.vm;
        vm.share_attention(attention);
        vm.stop_at_caught(caught);
        vm.debug_observe(stops, sight);
        let result = run(vm);
        let stops: Option<Box<dyn std::any::Any>> = vm.debug_release().map(|o| o as _);
        let stops = stops.and_then(|stops| stops.downcast().ok());
        self.stops = *stops.expect("the machine gives back what it got");
        result
    }
    /// The functions with a line somebody wants to stop at.
    fn watched(&mut self) -> Arc<[bool]> {
        if let Some(watched) = &self.watched {
            return watched.clone();
        }
        let stops = &self.stops;
        let armed = |file: usize, line: usize| {
            let on = stops.breaks.get(&file);
            on.is_some_and(|list| list.iter().any(|bp| bp.line == line))
        };
        let table = self.target.vm.newest_program().bytecode();
        let watched = table.iter().map(|entry| {
            entry.debug_info.iter().any(|site| {
                stops.breaks.contains_key(&site.file)
                    && armed(
                        site.file,
                        stops.lines[site.file].partition_point(|&b| b <= site.span.start),
                    )
            })
        });
        let watched: Arc<[bool]> = watched.collect();
        self.watched = Some(watched.clone());
        watched
    }

    /// Take note of how a run ended.
    pub(super) fn boundary(&mut self, result: std::result::Result<V, Trap>) {
        // A suspension is not a boundary: the step is counted when the entry
        // resumes, so it does not depend on how long the wait took.
        self.note_outside();
        if self.was_beside(&result) {
            return;
        }
        if let Err(Trap::Suspended(handle)) = result
            && self.suspend_on(handle)
        {
            return;
        }
        let steps = self.vm().steps();
        self.step = self.stops.clock.step(steps);
        match result {
            Err(Trap::DebugStop) => {}
            // It was the instruction that found the budget empty.
            Err(Trap::Fault)
                if self
                    .vm()
                    .fault()
                    .is_some_and(|f| matches!(f.reason, Reason::Steps(_))) =>
            {
                self.step += 1
            }
            _ => {}
        }
        if !matches!(result, Err(Trap::DebugStop))
            && let Some(record) = &mut self.stops.record
        {
            record.allocated(self.step, &self.target.vm);
        }
        match result {
            Ok(v) => {
                self.end_step = Some(self.step);
                if matches!(self.tick, Tick::Active) {
                    self.tick = Tick::Returned(v);
                    self.stops.running = None;
                } else {
                    let code = if let V::Int(code) = v { code } else { 0 };
                    if !self.goes_on_serving(code) {
                        self.complete(code);
                    }
                }
            }
            Err(Trap::DebugStop) if self.vm().failing().is_some() => self.caught_stop(),
            Err(Trap::DebugStop) => {
                if let Some(stop) = self.paused() {
                    self.stop(stop.reason, stop.detail);
                }
            }
            Err(Trap::Fault) => match self.vm().fault() {
                None => self.finish(1),
                Some(_) if self.errors.uncaught || self.stops.quiet => self.fault_stop(),
                Some(_) => self.end_with_fault(),
            },
            Err(e) => {
                self.event(
                    "output",
                    json!({"category":"stderr","output":format!("{e}\n")}),
                );
                self.finish(1);
            }
        }
    }
    /// Why the machine paused. `None` if that was for a request, or because it
    /// got as far as it was asked to go.
    pub(super) fn paused(&mut self) -> Option<stops::Stop> {
        self.furthest = self.furthest.max(self.step);
        match self.stops.found.take() {
            None if self.stops.seen == Some(self.vm().steps()) => None,
            None => self.stops.look(&self.target.vm),
            found => found,
        }
    }
    /// The program fails as it does without a debugger, for a client that
    /// doesn't want to stop there.
    fn end_with_fault(&mut self) {
        if let Ok(info) = self.exception_info() {
            let (what, stack) = (&info["description"], &info["details"]["stackTrace"]);
            let text = |part: &Json| part.as_str().unwrap_or_default().to_owned();
            let said = format!("{}\n{}\n", text(what), text(stack));
            self.event("output", json!({"category":"stderr","output":said}));
        }
        self.target.vm.abandon();
        self.completed.get_or_insert(1);
        self.finish(1);
    }
    /// Stop at the fault the machine holds.
    pub(super) fn fault_stop(&mut self) {
        self.fault_step = Some(self.step);
        self.furthest = self.furthest.max(self.step);
        if let Some(here) = self.position()
            && let Some(record) = &mut self.stops.record
        {
            record.trace(self.step, pack(here.file, here.line, false));
        }
        self.exception_stop();
    }
    /// Stop where something failed that a `try` takes. Going on goes on there.
    pub(super) fn caught_stop(&mut self) {
        self.furthest = self.furthest.max(self.step);
        self.exception_stop();
    }
    fn exception_stop(&mut self) {
        let Some((reason, site, line)) = self.failed() else { return };
        let path = self.display_path(site.file);
        let (_, column) = self.line_column(site.file, site.span.start);
        let (code, message) = (reason.code(), crate::describe_reason(reason));
        let detail = json!({
            "description":format!("{code} {message}"),
            "text":message,
            "exceptionId":code,
            "line":line,
            "column":column,
            "path":path,
            "step":self.step,
            "tick":self.ticks,
        });
        self.mark("fault", format!("{code} {message}"));
        self.stop("exception", detail);
    }
    /// Why the machine stands still, and the place and the line where that was.
    pub(super) fn failed(&self) -> Option<(&Reason, Site, usize)> {
        let vm = self.vm();
        let caught = || vm.failing().map(|(reason, site)| (reason, site, self.line_column(site.file, site.span.start).0));
        vm.fault().map(|f| (&f.reason, f.site, f.line)).or_else(caught)
    }
}
