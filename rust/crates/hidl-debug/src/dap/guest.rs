//! A session inside a game that runs.
//!
//! The game owns the machine and calls into it many times a tick. A [`Guest`]
//! only borrows it. It looks on while a script runs, and where the script stops
//! the call comes back without a result. The game remembers what it had left to
//! do, goes on drawing, and passes on what the client asks. Once the client
//! lets the script run on, [`Guest::go_on`] gives the result the call would have
//! given.
//!
//! The game has a history of its own, so nothing is recorded here and there is
//! no way back within a tick.
use super::{counts::Counts, *};
use hidl_compiler::{Module, bytecode::compile_debug, mir::Global, resolve};
use hidl_runtime::{Coroutine, Handle};
use std::sync::atomic::AtomicU64;

type Outcome = std::result::Result<V, Trap>;

/// Where the program's files are on the disk.
struct Folder(String);
impl Launch for Folder {
    fn absolute_path(&self, path: &str) -> Option<String> {
        Some(launch::program_path(path, Some(&self.0)))
    }
    fn launch(&mut self, _: &LaunchRequest) -> std::result::Result<Target, String> {
        Err("the game is already running".into())
    }
}

/// What a client may only ask of a script that runs on its own.
const ALONE: [&str; 10] = [
    "stepBack",
    "reverseContinue",
    "hidl/jumpToTick",
    "hidl/jumpToStep",
    "hidl/jumpTo",
    "hidl/timeline",
    "hidl/fixAndResume",
    "hidl/fix",
    "hidl/lastWrite",
    "hidl/provenance",
];

/// What somebody can do who misses the variables at a fault.
const NO_SYMBOLS: &str = "Variables are only available for functions with a breakpoint, because scripts otherwise run at full speed. Set a breakpoint in this function to show them at the next stop.";

pub struct Guest {
    /// Its machine is an empty one, except while the adapter works with the
    /// game's.
    adapter: Adapter,
    seq: u64,
    /// How the next run goes on.
    mode: Run,
    /// Why it stops at the next line, if somebody asked for that.
    asked: Option<&'static str>,
    /// Whether the game's machine has the observer.
    looks: bool,
    /// The script stopped at a fault, and what to replace the value with.
    fault: bool,
    patch: Option<V>,
    /// A step over an `await`, which ends when the script goes on.
    parked: Option<(Handle<Coroutine>, Run)>,
    /// What the machine had counted when the last call began.
    began: Arc<AtomicU64>,
    /// The globals of the program it knows.
    names: BTreeMap<Global, (usize, String)>,
    /// The scripts of the program, as the numbers of files mean them.
    paths: Vec<String>,
    /// What the scripts cost since a client asked for it.
    counts: Option<Counts>,
    over: bool,
}

impl Guest {
    /// `vm` may have a program without debug symbols. It runs as fast as without
    /// a client then and stops at faults only, until the client
    /// [wants more](Self::wants_symbols). `hidden` are files that nobody wants to step through.
    /// `before` is the program it had without them. What waits in there can be
    /// looked at as well, except for its variables.
    pub fn new(vm: &mut Vm, before: Option<Arc<Program>>, hidden: &[&str]) -> Result<Self> {
        let nothing = Module {
            path: "nothing.hor",
            source: "let nothing = 0;",
        };
        let empty = compile_debug(&resolve(&[nothing])).map_err(|e| format!("{e:?}"))?;
        let mut adapter = Adapter::new(Target {
            vm: Vm::load(empty).map_err(|e| e.to_string())?,
            entry: None,
            args: vec![],
        });
        let began = Arc::new(AtomicU64::new(0));
        adapter.tick = Tick::Idle;
        adapter.guest = true;
        adapter.stops.began = Some(began.clone());
        adapter.stops.capture_output = false;
        adapter.origin_error = Some("can't step back inside a tick of a running game".into());
        adapter.stops.hidden = hidden.iter().map(|&path| path.to_owned()).collect();
        let mut guest = Self {
            adapter,
            seq: 0,
            mode: Run::Continue,
            asked: None,
            looks: false,
            fault: false,
            patch: None,
            parked: None,
            began,
            names: BTreeMap::new(),
            paths: vec![],
            counts: None,
            over: false,
        };
        guest.relink(vm, before);
        Ok(guest)
    }
    /// Let the adapter work with the game's machine.
    fn with<R>(&mut self, vm: &mut Vm, work: impl FnOnce(&mut Adapter) -> R) -> R {
        std::mem::swap(&mut self.adapter.target.vm, vm);
        let out = work(&mut self.adapter);
        std::mem::swap(&mut self.adapter.target.vm, vm);
        out
    }

    /// Whether a script stands still in the middle of a call.
    pub fn is_stopped(&self) -> bool {
        matches!(self.adapter.tick, Tick::Active)
    }
    /// Whether the client lets the stopped script run on.
    pub fn may_go_on(&self) -> bool {
        self.is_stopped() && self.adapter.stops.running.is_some()
    }
    /// Whether the client told all it wants to stop at.
    pub fn is_ready(&self) -> bool {
        self.adapter.started
    }
    /// Whether a client is there that chose not to stop at errors nobody catches.
    pub fn lets_faults_pass(&self) -> bool {
        self.is_ready() && !self.over && !self.adapter.errors.uncaught
    }
    /// Whether the program has to get its symbols, see [`Vm::prepare_symbols`],
    /// because the client wants to stop at a line or at errors that a `try`
    /// takes, to step or to watch a value.
    /// `request` is what it says next, if that is not known here yet.
    pub fn wants_symbols(&self, request: Option<&Json>) -> bool {
        let a = &self.adapter;
        let some = |list: &Json| list.as_array().is_some_and(|list| !list.is_empty());
        let asks = |request: &Json| {
            let arguments = &request["arguments"];
            match request["command"].as_str() {
                Some("pause") => true,
                Some("attach" | "launch") => arguments["stopOnEntry"] == json!(true),
                Some("setExceptionBreakpoints") => Errors::chosen(arguments).caught,
                _ => some(&arguments["breakpoints"]) || some(&arguments["lines"]),
            }
        };
        !self.over
            && (self.asked.is_some()
                || !matches!(self.mode, Run::Continue)
                || a.errors.caught
                || a.stops.breaks.values().any(|list| !list.is_empty())
                || !a.stops.watches.is_empty()
                || !a.functions.is_empty()
                || !a.unmet.is_empty()
                || request.is_some_and(asks))
    }
    /// Whether the machine counts what the scripts cost, so nobody should have it stop.
    pub fn is_counting(&self) -> bool {
        self.counts.is_some()
    }
    /// `hidl/countCosts { on? }` begins to count, once more if it did already, and with `on: false` stops.
    fn count(&mut self, vm: &mut Vm, arguments: &Json) -> Json {
        let tick = self.adapter.ticks;
        if let Some(counts) = self.counts.take() {
            counts.end(vm);
        }
        let on = arguments["on"].as_bool().unwrap_or(true);
        self.counts = on.then(|| Counts::begin(vm, tick));
        json!({"on":on,"tick":tick})
    }
    fn costs(&mut self, vm: &mut Vm, command: &str, arguments: &Json) -> Result<Json> {
        let counts = self.counts.take().ok_or("Nothing has been counted yet. Call `hidl/countCosts` to start, then this request returns the cost of the ticks since then")?;
        let answer = self.with(vm, |a| counts.answer(a, command, arguments));
        self.counts = Some(counts);
        answer
    }
    /// Whether the client left.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Call the machine. `None` if a script stopped, which then has to
    /// [go on](Self::go_on) before the machine is called again.
    ///
    /// Nothing stops as long as the client did not [tell](Self::is_ready) where.
    pub fn call(&mut self, vm: &mut Vm, run: impl FnOnce(&mut Vm) -> Outcome) -> Option<Outcome> {
        if !self.is_ready() {
            return Some(run(vm));
        }
        if self.looks_at_faults(vm) {
            let result = run(vm);
            return self.returned(vm, result);
        }
        if !self.looks {
            self.adapter.stops.previous = None;
            self.adapter.stops.seen = None;
            self.look_on(vm);
        }
        self.began.store(vm.steps(), Ordering::Relaxed);
        let result = run(vm);
        let runs = matches!(self.mode, Run::Continue);
        match result {
            // A program without symbols returns nothing where it fails.
            Ok(_) | Err(Trap::Suspended(_)) if runs && vm.fault().is_none() => Some(result),
            result => self.settle(vm, result),
        }
    }
    /// Whether the next calls are of a program without symbols, where only
    /// faults matter. The game may make them itself then, many at once, and
    /// tell how they [came back](Self::returned).
    pub fn looks_at_faults(&mut self, vm: &mut Vm) -> bool {
        if vm.newest_program().symbols().is_some() {
            return false;
        }
        self.look_away(vm);
        vm.hold_faults(self.is_ready() && !self.over && self.adapter.errors.uncaught);
        true
    }
    /// The result of a call that nobody looked at. `None` if it stopped at a fault.
    pub fn returned(&mut self, vm: &mut Vm, result: Outcome) -> Option<Outcome> {
        match vm.fault() {
            Some(_) if self.is_ready() => self.settle(vm, result),
            _ => Some(result),
        }
    }
    /// Go on where the script stopped, once [`Self::may_go_on`].
    pub fn go_on(&mut self, vm: &mut Vm) -> Option<Outcome> {
        if !self.may_go_on() {
            return None;
        }
        if let Some(run) = self.adapter.stops.running {
            self.mode = run;
        }
        if !std::mem::take(&mut self.fault) {
            self.look_on(vm);
            let result = vm.debug_go();
            return self.settle(vm, result);
        }
        let Some(value) = self.patch.take() else {
            // The game finds the fault in the machine, as without a debugger.
            self.leave();
            return Some(Err(Trap::Fault));
        };
        self.look_on(vm);
        self.adapter.stops.clock.extra += 1;
        match vm.patch_value(value) {
            Ok(value) => self.settle(vm, Ok(value)),
            Err(crate::ActionError::Execution(trap)) => self.settle(vm, Err(trap)),
            Err(error) => {
                self.look_away(vm);
                self.fault = true;
                let text = format!("The value can't replace the result that failed: {error:?}\n");
                let body = json!({"category":"stderr","output":text});
                self.adapter.event("output", body);
                self.with(vm, Adapter::fault_stop);
                None
            }
        }
    }
    /// The next call resumes this coroutine. A step over its `await` ends there.
    pub fn resumes(&mut self, vm: &mut Vm, coroutine: Handle<Coroutine>) {
        if let Some((_, run)) = self.parked.take_if(|(parked, _)| *parked == coroutine) {
            self.look_away(vm);
            self.mode = run;
        }
    }
    /// Before the machine finishes `tick`.
    pub fn finish_tick(&mut self, vm: &mut Vm, tick: u64) {
        self.look_away(vm);
        self.adapter.ticks = tick;
        self.adapter.stops.begin();
        self.adapter.stops.clock = Default::default();
    }
    /// The next calls are of the game's own affair and nothing looks at them.
    pub fn step_aside(&mut self, vm: &mut Vm) {
        self.look_away(vm);
        vm.hold_faults(false);
    }
    /// The script that stopped will not go on, because the game went elsewhere.
    pub fn abandon(&mut self, vm: &mut Vm) {
        self.look_away(vm);
        self.parked = None;
        if self.is_stopped() {
            self.leave();
            let body = json!({"threadId":1,"allThreadsContinued":true});
            self.adapter.event("continued", body);
        }
    }

    fn look_on(&mut self, vm: &mut Vm) {
        if std::mem::replace(&mut self.looks, true) {
            return;
        }
        let mode = self.mode;
        self.with(vm, |a| {
            a.stops.running = Some(mode);
            a.stops.entry = None;
            let sight = a.sight(None);
            let stops = Box::new(std::mem::take(&mut a.stops));
            a.target.vm.share_attention(a.attention.clone());
            a.target.vm.stop_at_caught(a.errors.caught);
            a.target.vm.debug_observe(stops, sight);
        });
    }
    fn look_away(&mut self, vm: &mut Vm) {
        if !std::mem::take(&mut self.looks) {
            return;
        }
        let stops: Option<Box<dyn std::any::Any>> = vm.debug_detach().map(|stops| stops as _);
        let stops = stops.and_then(|stops| stops.downcast().ok());
        self.adapter.stops = *stops.expect("the machine gives back what it got");
        self.adapter.stops.running = None;
    }
    /// The call is over.
    fn leave(&mut self) {
        let a = &mut self.adapter;
        a.tick = Tick::Idle;
        a.stops.running = None;
        a.refs.clear();
        a.stops.literals.get_mut().clear();
        // A place in the stack may belong to anything from now on.
        let stays = |target: &Location| !matches!(target, Location::Local(..));
        a.data.retain(|_, target| stays(target));
        let gone = a.stops.watches.extract_if(.., |watch| !stays(&watch.target));
        let gone: Vec<usize> = gone.map(|watch| watch.id).collect();
        for id in gone {
            let point = json!({"id":id,"verified":false,"message":"the function with this variable has returned"});
            a.event("breakpoint", json!({"reason":"changed","breakpoint":point}));
        }
        self.mode = Run::Continue;
        self.fault = false;
        self.patch = None;
        if self.asked.is_some() {
            self.mode = Run::In;
        }
    }
    /// See how a run ended.
    fn settle(&mut self, vm: &mut Vm, mut result: Outcome) -> Option<Outcome> {
        loop {
            self.look_away(vm);
            let asked = self.asked;
            let steps = vm.steps();
            // With the client gone nobody could let a fault go on.
            let faulted = !self.over
                && self.adapter.errors.uncaught
                && matches!(result, Ok(_) | Err(Trap::Fault))
                && vm.fault().is_some();
            self.adapter.step = self.adapter.stops.clock.step(steps);
            if !faulted && !matches!(result, Err(Trap::DebugStop)) {
                if let (Err(Trap::Suspended(at)), Run::In | Run::Over(_) | Run::Out(_), None) =
                    (&result, self.mode, asked)
                {
                    self.parked = Some((*at, self.mode));
                }
                self.leave();
                return Some(result);
            }
            let stopped = self.with(vm, |a| {
                if faulted {
                    a.fault_stop();
                    a.explain();
                    return true;
                }
                if a.vm().failing().is_some() {
                    a.caught_stop();
                    a.explain();
                    return true;
                }
                let stop = a.paused();
                if let Some(stop) = &stop {
                    let reason = match (stop.reason, asked) {
                        ("step", Some(asked)) => asked,
                        (reason, _) => reason,
                    };
                    a.stop(reason, stop.detail.clone());
                    a.explain();
                }
                stop.is_some()
            });
            if stopped {
                self.adapter.tick = Tick::Active;
                self.asked = None;
                self.parked = None;
                self.fault = faulted;
                return None;
            }
            self.look_on(vm);
            result = vm.debug_go();
        }
    }

    /// Answer a request of the client. The answer is among the
    /// [messages](Self::take_messages).
    pub fn receive(&mut self, vm: &mut Vm, request: &Json) {
        self.look_away(vm);
        let earlier = std::mem::take(&mut self.adapter.stops.events);
        let command = request["command"].as_str().unwrap_or_default();
        let answer = match command {
            _ if self.over => Err("the session has ended".into()),
            _ if ALONE.contains(&command) => {
                Err("not available in a running game, which has its own history".into())
            }
            "attach" | "launch" if !self.adapter.started => {
                let arguments = &request["arguments"];
                if let Some(folder) = arguments["cwd"].as_str() {
                    self.adapter.launcher =
                        Some(Box::new(Folder(launch::program_path(folder, None))));
                }
                if arguments["stopOnEntry"] == json!(true) {
                    self.stop_soon("entry");
                }
                Ok(json!({}))
            }
            "pause" => {
                if !self.is_stopped() || self.may_go_on() {
                    self.stop_soon("pause");
                }
                Ok(json!({}))
            }
            "hidl/countCosts" => Ok(self.count(vm, &request["arguments"])),
            "hidl/heatmap" | "hidl/executionCounts" | "hidl/functionCosts" => {
                self.costs(vm, command, &request["arguments"])
            }
            "disconnect" | "terminate" => {
                self.over = true;
                if let Some(counts) = self.counts.take() {
                    counts.end(vm);
                }
                self.asked = None;
                self.parked = None;
                self.mode = Run::Continue;
                let stopped = self.is_stopped();
                let a = &mut self.adapter;
                a.errors.caught = false;
                a.stops.breaks.clear();
                a.unmet.clear();
                a.functions.clear();
                a.stops.watches.clear();
                a.watched = None;
                a.stops.running = stopped.then_some(Run::Continue);
                self.adapter.event("terminated", json!({}));
                Ok(json!({}))
            }
            "continue" | "next" | "stepIn" | "stepOut" | "hidl/abandon" if self.fault => {
                self.run_on();
                Ok(json!({"allThreadsContinued":true}))
            }
            "hidl/patch" | "hidl/patchFault" => self.replace(vm, &request["arguments"]),
            _ => {
                let arguments = &request["arguments"];
                self.with(vm, |a| a.request(command, arguments))
            }
        };
        let answer = match command {
            "initialize" => answer.map(|mut body| {
                body["supportsStepBack"] = json!(false);
                body
            }),
            _ => answer,
        };
        let events = std::mem::replace(&mut self.adapter.stops.events, earlier);
        self.adapter
            .stops
            .events
            .push(wire::response(request, answer));
        self.adapter.stops.events.extend(events);
    }
    fn stop_soon(&mut self, why: &'static str) {
        self.asked = Some(why);
        self.mode = Run::In;
        if self.may_go_on() {
            self.adapter.stops.running = Some(Run::In);
        }
    }
    fn run_on(&mut self) {
        self.adapter.stops.running = Some(Run::Continue);
        let body = json!({"threadId":1,"allThreadsContinued":true});
        self.adapter.event("continued", body);
    }
    /// Go on with another value than the one the fault is about.
    fn replace(&mut self, vm: &mut Vm, arguments: &Json) -> Result<Json> {
        if !self.fault {
            return Err("there is no error".into());
        }
        if !arguments["source"].is_null() {
            return Err("save the script to apply changes to a running game".into());
        }
        if vm.program().symbols().is_none() {
            return Err(NO_SYMBOLS.into());
        }
        let expression = arguments["expression"].as_str().ok_or("expression")?;
        let value = self.with(vm, |a| {
            let frame = a
                .vm()
                .frames()
                .len()
                .checked_sub(1)
                .ok_or("missing frame")?;
            a.evaluate(expression, frame)
        })?;
        self.patch = Some(value);
        self.run_on();
        Ok(json!({}))
    }
    /// What the client has to get, in order.
    pub fn take_messages(&mut self) -> Vec<Json> {
        let mut messages = std::mem::take(&mut self.adapter.stops.events);
        for message in &mut messages {
            self.seq += 1;
            message["seq"] = json!(self.seq);
        }
        messages
    }

    /// The machine has another program. `before` as for [`Self::new`].
    pub fn relink(&mut self, vm: &mut Vm, before: Option<Arc<Program>>) {
        self.look_away(vm);
        let next = vm.program().global_names().clone();
        let mut names = std::mem::replace(&mut self.names, next);
        let files = vm.program().mir().files.values();
        let paths: Vec<String> = files.map(|file| file.path.clone()).collect();
        let before_that = std::mem::replace(&mut self.paths, paths);
        if before_that != self.paths {
            // A new script moved the others.
            let now = |file: &usize| {
                let path = before_that.get(*file)?;
                self.paths.iter().position(|p| p == path)
            };
            names.retain(|_, (file, _)| now(file).map(|now| *file = now).is_some());
            let breaks = std::mem::take(&mut self.adapter.stops.breaks);
            let moved = breaks
                .into_iter()
                .filter_map(|(file, list)| Some((now(&file)?, list)));
            self.adapter.stops.breaks = moved.collect();
        }
        self.with(vm, |a| a.relink(&names));
        self.adapter.before = before;
        if let Some(counts) = &mut self.counts {
            counts.relink(vm, self.adapter.ticks);
        }
    }
}

impl Adapter {
    /// Say why there are no variables.
    fn explain(&mut self) {
        if self.vm().program().symbols().is_none() {
            let text = match self.vm().newest_program().symbols() {
                Some(_) => "This routine started before the debugger was attached. Its variables are available the next time it starts.",
                None => NO_SYMBOLS,
            };
            self.event("output", json!({"category":"console","output":format!("{text}\n")}));
        }
    }
}
