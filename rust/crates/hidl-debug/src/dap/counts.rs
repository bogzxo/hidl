//! What the scripts of a running game cost over many ticks (`hidl/countCosts`).
//!
//! Nobody follows a game step by step, so its machine counts from when somebody asks for it. `hidl/functionCosts` and
//! `hidl/heatmap` answer with that then. Compiled code counts as well, so the game doesn't fall back to the interpreter.
use super::{costs::Row, *};

/// Calls or executions, steps and allocations.
type Numbers = [u64; 3];

pub(super) struct Counts {
    /// The tick after which it began.
    pub(super) since: u64,
    /// Whether the machine only counts because of this.
    is_own: bool,
    program: Arc<Program>,
    /// What it had counted by then, for somebody else.
    functions: BTreeMap<FnId, Numbers>,
    lines: BTreeMap<(usize, u32), Numbers>,
}

impl Counts {
    pub(super) fn begin(vm: &mut Vm, tick: u64) -> Self {
        let is_own = !vm.counters_enabled();
        vm.enable_counters();
        Self { since: tick, is_own, program: vm.shared_program().clone(), functions: functions(vm), lines: lines(vm) }
    }
    /// The machine is another one now. With the same program, as in a game that went back in time, it still has its numbers. The
    /// functions of another program have others, so it begins again.
    pub(super) fn relink(&mut self, vm: &mut Vm, tick: u64) {
        if vm.counters_enabled() && Arc::ptr_eq(&self.program, vm.shared_program()) {
            return;
        }
        let is_own = self.is_own;
        *self = Self::begin(vm, tick);
        self.is_own |= is_own;
    }
    pub(super) fn end(self, vm: &mut Vm) {
        if self.is_own {
            vm.disable_counters();
        }
    }

    /// The answer to `command`.
    pub(super) fn answer(&self, a: &Adapter, command: &str, arguments: &Json) -> Result<Json> {
        let (since, tick) = (self.since, a.ticks);
        let only = match a.only(arguments)? {
            Only::Nothing => return Ok(json!({"functions":[],"files":{},"since":since,"tick":tick})),
            Only::File(file) => Some(file),
            Only::All => None,
        };
        let rows = less(functions(a.vm()), &self.functions).map(|(id, [calls, steps, allocations])| {
            (id, Row { calls, steps, allocations, ..Row::default() })
        });
        let costs = || a.shown_costs(rows, only);
        if command == "hidl/functionCosts" {
            return Ok(json!({"functions":costs(),"since":since,"tick":tick,"truncated":false}));
        }
        let mut files: BTreeMap<usize, Vec<Json>> = BTreeMap::new();
        for ((file, line), [runs, steps, allocations]) in less(lines(a.vm()), &self.lines) {
            let path = &a.vm().program().mir().files[hidl_compiler::mir::Source(file as u32)].path;
            if only.is_none_or(|only| only == file) && !a.stops.hidden.contains(path) {
                files.entry(file).or_default().push(json!([line, runs, runs, allocations, allocations, 0, steps]));
            }
        }
        let files = a.by_path(files.into_iter().map(|(file, rows)| (file, Json::Array(rows))));
        if arguments["format"] == "lineHits" {
            return Ok(json!({"lineHits":line_hits(&files),"since":since,"tick":tick}));
        }
        Ok(json!({"functions":costs(),"columns":COLUMNS,"files":files,"since":since,"tick":tick,"truncated":false}))
    }
}

fn functions(vm: &Vm) -> BTreeMap<FnId, Numbers> {
    vm.function_execution_counts().into_iter().map(|n| (n.function, [n.calls, n.steps, n.allocations])).collect()
}
fn lines(vm: &Vm) -> BTreeMap<(usize, u32), Numbers> {
    vm.line_execution_counts().into_iter().map(|n| ((n.file, n.line), [n.executions, n.steps, n.allocations])).collect()
}
/// What came to the numbers since `before`.
fn less<K: Ord>(now: BTreeMap<K, Numbers>, before: &BTreeMap<K, Numbers>) -> impl Iterator<Item = (K, Numbers)> {
    let since = now.into_iter().map(|(at, numbers)| {
        let before = before.get(&at).copied().unwrap_or_default();
        (at, std::array::from_fn(|i| numbers[i].saturating_sub(before[i])))
    });
    since.filter(|(_, numbers)| *numbers != [0; 3])
}
