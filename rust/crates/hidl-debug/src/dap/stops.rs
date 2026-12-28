//! What decides where the script stops, apart from the machine it runs on.
//!
//! It looks at a boundary the same way whether the machine runs one
//! instruction at a time or calls it as an [`Observer`], only for the functions
//! that have breakpoints. In the second case it did not see everything that
//! happened since the last look, and works out what matters of it.
use super::*;
use hidl_runtime::{TaskId, vm::debug::Observer};
use std::sync::{Mutex, atomic::AtomicU64};

/// Where the events of a running session go right away.
pub(super) struct Port {
    pub(super) output: Box<dyn io::Write + Send>,
    pub(super) seq: u64,
    pub(super) failed: Option<io::Error>,
}
/// Positions of the entry that runs: what the machine counted before it, and
/// boundaries that no instruction stands for.
#[derive(Clone, Copy, Default)]
pub(super) struct Clock {
    pub(super) base: u64,
    pub(super) extra: u64,
}
impl Clock {
    /// The boundary behind this many instructions.
    pub(super) fn step(self, steps: u64) -> u64 {
        steps - self.base + 1 + self.extra
    }
}
pub(super) struct Stop {
    pub(super) reason: &'static str,
    pub(super) detail: Json,
}
/// The call that a step began in, as each `async func` runs beside the others with a stack of its own.
pub(super) struct Within {
    /// Nothing for what the host called, such as `main`.
    call: Option<TaskId>,
    around: Vec<TaskId>,
    /// The call below it on the same stack, where it goes on as soon as this one waits.
    below: Option<Option<TaskId>>,
}
impl Within {
    pub(super) fn here(vm: &Vm) -> Self {
        let call = vm.running_call();
        Self { call, around: call.map_or(vec![], |call| vm.calls_around(call)), below: vm.call_below() }
    }
    pub(super) fn is_beside(&self) -> bool {
        self.call.is_some()
    }
    /// Whether a step that began here can end where the machine is, if the depth of the stack says so. Once its call is
    /// through it ends in one of those around it, at any depth.
    fn ends_at(&self, vm: &Vm, is_deep_enough: bool) -> bool {
        let now = vm.running_call();
        match self.call {
            call if call == now || self.below == Some(now) => is_deep_enough,
            Some(call) => vm.is_call_over(call) && now.is_none_or(|now| self.around.contains(&now)),
            None => false,
        }
    }
}
/// Prints within this many steps share a mark in the timeline.
const PRINTS: u64 = 256;
const MARKS: usize = 4096;

#[derive(Default)]
pub(super) struct Stops {
    /// Where the lines of every file start.
    pub(super) lines: Vec<Vec<usize>>,
    pub(super) methods: Methods,
    pub(super) breaks: BTreeMap<usize, Vec<Breakpoint>>,
    pub(super) watches: Vec<Watch>,
    pub(super) literals: std::cell::RefCell<BTreeMap<String, V>>,
    pub(super) compiled: std::cell::RefCell<watch::Compiled>,
    pub(super) worked_out: std::cell::RefCell<worked_out::Known>,
    pub(super) running: Option<Run>,
    /// Where the last `next` or `stepOut` began.
    pub(super) within: Option<Within>,
    /// The function the current entry called.
    pub(super) entry: Option<FnId>,
    pub(super) clock: Clock,
    /// Where the last look was, and how many instructions had run.
    pub(super) previous: Option<Point>,
    pub(super) seen: Option<u64>,
    /// The call that ran then.
    pub(super) seen_in: Option<TaskId>,
    /// Re-executing what happened before: nothing is said and nothing stops.
    pub(super) quiet: bool,
    /// What a quiet run came by: every stop of one that steps, otherwise the
    /// last breakpoint.
    pub(super) passed: Vec<history::Mark>,
    pub(super) events: Vec<Json>,
    /// Also stop as soon as there is something to say.
    pub(super) chatty: bool,
    pub(super) port: Option<Arc<Mutex<Port>>>,
    /// Timeline events of the current entry by (step, kind): breakpoint,
    /// data breakpoint, fault, log, patch, fix, end.
    pub(super) marks: BTreeMap<(u64, String), String>,
    /// Step of the last print that has a mark.
    pub(super) print: u64,
    /// Step of the last print there is, so that going back and on again does
    /// not write them down twice.
    pub(super) printed: u64,
    /// Forward script `print` output as `output` events (stdio sessions;
    /// embedding hosts drain `Vm::take_output` themselves).
    pub(super) capture_output: bool,
    /// What the entry did, step by step, if this follows all of it.
    pub(super) record: Option<record::Record>,
    /// What the machine had counted when the game called it, inside a game.
    pub(super) began: Option<Arc<AtomicU64>>,
    /// Files nobody wants to step through.
    pub(super) hidden: Vec<String>,
    /// Why an observed run paused.
    pub(super) found: Option<Stop>,
}

/// Where each method is written. A constructor gives them to its object at these places, which runs none of their code.
#[derive(Default)]
pub(super) struct Methods(std::collections::HashMap<(usize, usize, usize), FnId>);
impl Methods {
    pub(super) fn of(vm: &Vm) -> Self {
        let mir = vm.newest_program().mir();
        let methods = mir.classes.iter().flat_map(|class| &class.methods);
        let place = |&(_, id): &(String, FnId)| {
            let function = &mir.functions[id];
            ((function.source.0 as usize, function.span.start, function.span.end), id)
        };
        Self(methods.map(place).collect())
    }
    /// The methods that are written in `file`, and where each begins.
    pub(super) fn begin_in(&self, file: usize) -> Vec<(FnId, usize)> {
        self.0.iter().filter(|((at, ..), _)| *at == file).map(|(&(_, start, _), &method)| (method, start)).collect()
    }
    /// Whether `function` only gives the method that is written there to an object.
    pub(super) fn gives(&self, function: FnId, file: usize, start: usize, end: usize) -> bool {
        self.0.get(&(file, start, end)).is_some_and(|&method| method != function)
    }
}

/// The innermost frame of a machine.
pub(super) fn position(vm: &Vm, lines: &[Vec<usize>]) -> Option<Point> {
    let frame = vm.frames().last()?;
    let entry = vm.program().entry(frame.function)?;
    let site = entry.debug_info.get(frame.pc as usize)?;
    Some(Point {
        file: site.file,
        line: lines[site.file].partition_point(|&b| b <= site.span.start),
        depth: vm.depth(),
        pc: frame.pc,
        start: site.span.start,
        end: site.span.end,
    })
}

/// Whether a jump back from `from` to `here`, on one line, is a loop's. The ways of an `a?.b` or a `?:` may stand in
/// any order and meet again further up, but only in a loop does the line lead from there to `from`.
fn loops(vm: &Vm, function: FnId, here: Point, from: u32, lines: &[usize]) -> bool {
    let program = vm.program();
    let Some(entry) = program.entry(function) else { return true };
    let blocks = &program.mir().functions[function].blocks;
    let mut starts = vec![];
    let mut pc = 0;
    for data in blocks.values() {
        starts.push(pc);
        pc += data.insts.len() as u32 + 1;
    }
    let block_of = |pc: u32| starts.partition_point(|&start| start <= pc) - 1;
    let on_line = |block: usize| {
        let site = entry.debug_info.get(starts[block] as usize);
        site.is_some_and(|site| lines.partition_point(|&b| b <= site.span.start) == here.line)
    };
    let (first, wanted) = (block_of(here.pc), block_of(from));
    let mut seen = vec![false; starts.len()];
    let mut left = vec![first];
    while let Some(block) = left.pop() {
        if block == wanted {
            return true;
        }
        if std::mem::replace(&mut seen[block], true) || block != first && !on_line(block) {
            continue;
        }
        let data = blocks.values().nth(block);
        let edges = data.and_then(|data| data.end.as_ref()).map_or(&[][..], |end| end.term.edges());
        left.extend(edges.iter().map(|edge| edge.target.0 as usize));
    }
    false
}

impl Stops {
    /// Forget the entry before.
    pub(super) fn begin(&mut self) {
        self.marks.clear();
        (self.print, self.printed) = (0, 0);
        self.record = None;
        self.found = None;
        self.passed.clear();
    }
    pub(super) fn event(&mut self, name: &str, body: Json) {
        if self.quiet {
            return;
        }
        self.events
            .push(json!({"type":"event","event":name,"body":body}));
        if let Some(port) = &self.port
            && let Ok(mut port) = port.lock()
        {
            for event in self.events.drain(..) {
                port.send(event);
            }
        }
    }
    /// Record a timeline event (forward runs only).
    pub(super) fn mark(&mut self, step: u64, kind: &str, detail: String) {
        if !self.quiet && self.marks.len() < MARKS {
            self.marks.insert((step, kind.to_owned()), detail);
        }
    }
    /// Script output (`print`, `println`, `log.*`) as an `output` event. Never
    /// writes to stdout, where the protocol runs. `step` is the statement.
    pub(super) fn say(&mut self, step: u64, out: String) {
        if self.quiet || out.is_empty() {
            return;
        }
        if step > self.printed {
            self.printed = step;
            let near = step - self.print < PRINTS;
            match self.marks.get_mut(&(self.print, "print".to_owned())) {
                Some(mark) if near => {
                    let room = 120usize.saturating_sub(mark.chars().count());
                    mark.extend(out.chars().take(room));
                }
                _ => {
                    self.print = step;
                    self.mark(step, "print", out.chars().take(120).collect());
                }
            }
        }
        self.event("output", json!({"category":"stdout","output":out}));
    }

    /// The boundary before this one. An observer did not see what ran in
    /// between, but it knows where that was: behind an instruction of its own
    /// frame only what this one called, and before the first instruction of a
    /// function only what called it.
    fn came_from(&self, vm: &Vm, here: Point, steps: u64) -> Option<Point> {
        let began = self.began.as_ref().map(|n| n.load(Ordering::Relaxed));
        if began == Some(steps) && here.pc == 0 {
            return None;
        }
        match (self.previous, self.seen) {
            // A call that waited goes on behind its `await`, wherever another one has just stopped.
            (Some(p), Some(seen)) if steps == seen + 1 && began != Some(steps) && self.seen_in == vm.running_call() => Some(p),
            _ if steps == self.clock.base && began.is_none() => None,
            _ => Some(Point {
                depth: match here.pc {
                    0 => here.depth - 1,
                    _ => here.depth + 1,
                },
                ..here
            }),
        }
    }

    /// Look at the boundary the machine is at. Returns why it stops there.
    pub(super) fn look(&mut self, vm: &Vm) -> Option<Stop> {
        let steps = vm.steps();
        // What only leads to others is no code of a script. A fault there still says where it is.
        if vm.program().mir().only_leads(vm.frames().last()?.function) {
            // Behind it the script goes on where it was, and that is no other line.
            let began = self.began.as_ref().map(|n| n.load(Ordering::Relaxed));
            if self.seen.is_some_and(|seen| steps == seen + 1) && began != Some(steps) {
                self.seen = Some(steps);
            }
            return None;
        }
        let here = position(vm, &self.lines)?;
        let old = self.came_from(vm, here, steps);
        self.previous = Some(here);
        self.seen = Some(steps);
        self.seen_in = vm.running_call();
        let step = self.clock.step(steps);
        let frame = vm.frames().len() - 1;
        let function = vm.frames()[frame].function;
        let returned = old.is_some_and(|p| p.depth > here.depth);
        // Where this frame last was: for a return, its call instruction.
        let call_site = if returned && here.pc > 0 {
            let entry = vm.program().entry(function);
            entry.and_then(|e| e.debug_info.get(here.pc as usize - 1).copied())
        } else {
            None
        };
        let anchor = match old {
            Some(p) if p.depth == here.depth => Some((p.file, p.start)),
            _ => call_site.map(|s| (s.file, s.span.start)),
        };
        // A multi-line site that encloses that position is the join of an
        // `if` or a loop's jump back to its header: it does not run the
        // line again, so it neither counts nor stops.
        let structural = anchor.is_some_and(|(file, at)| {
            file == here.file
                && here.start <= at
                && at < here.end
                && self.lines[here.file].partition_point(|&b| b < here.end) > here.line
        });
        let crossed = !structural
            && !self.methods.gives(function, here.file, here.start, here.end)
            && old.is_none_or(|p| {
                p.file != here.file
                    || p.line != here.line
                    || p.depth != here.depth
                    || p.pc >= here.pc && loops(vm, function, here, p.pc, &self.lines[here.file])
            });
        // A call can end the line. Returning onto the call's own line does
        // not run it again.
        let same_caller_line = call_site.is_some_and(|call| {
            call.file == here.file
                && self.lines[here.file].partition_point(|&b| b <= call.span.start) == here.line
        });
        if let Some(record) = &mut self.record {
            let known = old.map_or(1, |p| p.depth);
            record.boundary(step, vm, known);
            record.trace(
                step,
                pack(here.file, here.line, crossed && !same_caller_line),
            );
        }
        let mut hits = vec![];
        for w in &mut self.watches {
            let value = inspect::fetch(vm, &w.target);
            if !same(&w.previous, &value) {
                if value.is_some() {
                    hits.push(w.id)
                }
                w.previous = value;
            }
        }
        if !hits.is_empty() {
            let detail = json!({"hitBreakpointIds":hits});
            return Some(Stop {
                reason: "data breakpoint",
                detail,
            });
        }
        if !crossed {
            return None;
        }
        // Suppress a second breakpoint on the call's line, but preserve the
        // first stop on its successor.
        if same_caller_line && matches!(self.running, Some(Run::Over(_))) {
            return None;
        }
        let on_line = self.breaks.get(&here.file);
        let starts = here.pc == 0 && old.is_none_or(|p| p.depth != here.depth);
        let is_here = |bp: &Breakpoint| match bp.function {
            Some(id) => starts && id == function,
            None => bp.line == here.line,
        };
        let armed = on_line.is_some_and(|list| list.iter().any(is_here));
        if armed
            && !same_caller_line
            && let Some(mut list) = self.breaks.remove(&here.file)
        {
            for bp in list.iter_mut().filter(|bp| is_here(bp)) {
                bp.hits += 1;
                if bp.rule.count.is_some_and(|h| !h.matches(bp.hits)) {
                    continue;
                }
                if let Some(cond) = &bp.rule.condition {
                    match self.answer(vm, cond, frame).map(|answer| answer.value) {
                        Ok(V::Bool(true)) => {}
                        Ok(V::Bool(false)) => continue,
                        other => {
                            let why = match other {
                                Err(why) if why == inspect::UNSET => {
                                    format!("Breakpoint condition uses a variable that is {why}: {cond}\n")
                                }
                                Err(why) => format!("Invalid breakpoint condition: {cond}\n{why}\n"),
                                Ok(_) => format!("Invalid breakpoint condition: {cond}\nIt must be true or false\n"),
                            };
                            // A line in a loop would say it every time.
                            if !bp.wrong {
                                self.event("output", json!({"category":"stderr","output":why}));
                            }
                            bp.wrong = !self.quiet || bp.wrong;
                            hits.push(bp.id);
                            continue;
                        }
                    }
                }
                if let Some(log) = &bp.rule.log {
                    let line = self.interpolate(vm, log, frame);
                    self.mark(step, "log", line.clone());
                    self.event(
                        "output",
                        json!({"category":"console","output":format!("{line}\n")}),
                    );
                } else {
                    hits.push(bp.id)
                }
            }
            self.breaks.insert(here.file, list);
        }
        let stop = |reason| {
            Some(Stop {
                reason,
                detail: json!({}),
            })
        };
        if !hits.is_empty() {
            let detail = json!({"hitBreakpointIds":hits});
            return Some(Stop {
                reason: "breakpoint",
                detail,
            });
        }
        if !self.hidden.is_empty() {
            let files = &vm.program().mir().files;
            let path = &files[hidl_compiler::mir::Source(here.file as u32)].path;
            if self.hidden.contains(path) {
                return None;
            }
        }
        let ends = |is_deep_enough| self.within.as_ref().map_or(is_deep_enough, |within| within.ends_at(vm, is_deep_enough));
        match self.running {
            Some(Run::Entry) if self.entry.is_none() || self.entry == Some(function) => {
                stop("entry")
            }
            Some(Run::In) => stop("step"),
            Some(Run::Over(depth)) if ends(here.depth <= depth) => stop("step"),
            Some(Run::Out(depth)) if ends(here.depth < depth) => stop("step"),
            _ => None,
        }
    }
    /// Remember a boundary where a quiet run would have stopped.
    pub(super) fn pass(&mut self, step: u64, reason: &str) {
        if !matches!(self.running, Some(Run::In)) {
            self.passed.clear();
        }
        let here = self.previous;
        self.passed.push(history::Mark {
            step,
            reason: reason.to_owned(),
            depth: here.map_or(usize::MAX, |p| p.depth),
            line: here.map(|p| (p.file, p.line)),
        });
    }

    fn interpolate(&self, vm: &Vm, input: &str, frame: usize) -> String {
        let mut rest = input;
        let mut out = String::new();
        while let Some((prefix, r)) = rest.split_once('{') {
            let Some((expr, suffix)) = r.split_once('}') else {
                break;
            };
            out.push_str(prefix);
            match self.answer(vm, expr, frame) {
                Ok(watch::Answer { value: V::Text(text), .. }) => out.push_str(text.as_str()),
                Ok(v) => out.push_str(&eval::render(v.of.as_deref().unwrap_or(vm), &v.value).0),
                Err(why) if why == inspect::UNSET => out.push_str(&why),
                Err(_) => out.push_str("<error>"),
            }
            rest = suffix;
        }
        out.push_str(rest);
        out
    }
}

impl Observer for Stops {
    fn before(&mut self, vm: &Vm) -> bool {
        // It goes on with the instruction it stopped at.
        if self.seen == Some(vm.steps()) {
            return false;
        }
        match self.look(vm) {
            Some(stop) if self.quiet => {
                self.pass(self.clock.step(vm.steps()), stop.reason);
                false
            }
            None => self.chatty && !self.events.is_empty(),
            stop => {
                self.found = stop;
                true
            }
        }
    }
    fn printed(&mut self, vm: &mut Vm) {
        if self.capture_output {
            let out = vm.take_output();
            // The machine counted the statement already.
            self.say(self.clock.step(vm.steps()) - 1, out);
        }
    }
}
