//! Per-function costs of the current entry (`hidl/functionCosts`).
//!
//! The counts come from the step trace, one instruction per boundary, so a
//! replay rewrites the same values instead of counting them twice. Worker
//! isolates run outside the trace and are counted by the VM.
use super::*;

/// What the current entry executed, by function.
#[derive(Default)]
pub(super) struct Costs {
    /// The function the entry called.
    entry: Option<u32>,
    /// The function that runs after boundary `step`: `next[step - 1]`.
    next: Vec<Option<u32>>,
    /// Functions whose frame appeared at a boundary.
    calls: BTreeMap<u64, Vec<u32>>,
    /// Calls and steps of `thread func` work: the largest any run reported.
    workers: BTreeMap<u32, (u64, u64)>,
}

impl Costs {
    /// Forget the previous entry and remember which function starts the next.
    pub(super) fn begin(&mut self, entry: Option<FnId>) {
        *self = Self {
            entry: entry.map(|f| f.0),
            ..Self::default()
        };
    }

    /// Record the frames at boundary `step`. `depth` is the frame count at
    /// the previous boundary.
    pub(super) fn record(&mut self, step: u64, depth: usize, frames: impl Iterator<Item = FnId>) {
        let Some(index) = (step as usize).checked_sub(1).filter(|&i| i < TRACE_LIMIT) else {
            return;
        };
        // The entry's own frame is counted through `entry`.
        let known = if step == 1 { 1 } else { depth };
        let mut pushed = vec![];
        let mut top = None;
        for (i, function) in frames.enumerate() {
            top = Some(function.0);
            if i >= known {
                pushed.push(function.0);
            }
        }
        if self.next.len() <= index {
            self.next.resize(index + 1, None);
        }
        self.next[index] = top;
        if pushed.is_empty() {
            self.calls.remove(&step);
        } else {
            self.calls.insert(step, pushed);
        }
    }

    /// The function whose instruction ran to reach boundary `step`.
    fn ran(&self, step: u64) -> Option<u32> {
        match step {
            0 => None,
            1 => self.entry,
            _ => self.next.get(step as usize - 2).copied().flatten(),
        }
    }

    pub(super) fn workers(&mut self, function: u32, calls: u64, steps: u64) {
        let row = self.workers.entry(function).or_default();
        row.0 = row.0.max(calls);
        row.1 = row.1.max(steps);
    }
}

impl Adapter {
    /// One row per function the current entry ran, up to the furthest
    /// boundary recorded: `{ name, path, line, calls, steps, allocations,
    /// workerCalls, workerSteps }`. `allocations` are the function's own,
    /// without those of its callees.
    pub(super) fn function_costs(&self, only: Option<usize>) -> Json {
        #[derive(Default)]
        struct Row {
            calls: u64,
            steps: u64,
            allocations: u64,
            worker_calls: u64,
            worker_steps: u64,
        }
        let mut rows: BTreeMap<u32, Row> = BTreeMap::new();
        let costs = &self.costs;
        if self.step > 0
            && let Some(entry) = costs.entry
        {
            rows.entry(entry).or_default().calls += 1;
        }
        for function in costs.calls.values().flatten() {
            rows.entry(*function).or_default().calls += 1;
        }
        let furthest = (self.trace.len() as u64).max(self.step);
        for step in 1..=furthest {
            if let Some(function) = costs.ran(step) {
                rows.entry(function).or_default().steps += 1;
            }
        }
        for (&step, &n) in &self.allocs {
            if let Some(function) = costs.ran(step) {
                rows.entry(function).or_default().allocations += n;
            }
        }
        for (&function, &(calls, steps)) in &costs.workers {
            let row = rows.entry(function).or_default();
            row.worker_calls = calls;
            row.worker_steps = steps;
        }
        let mir = self.vm().program().mir();
        let mut out = vec![];
        for (id, row) in rows {
            let Some(function) = mir.functions.get(FnId(id)) else {
                continue;
            };
            let file = function.source.0 as usize;
            if only.is_some_and(|f| f != file) {
                continue;
            }
            let Some(source) = mir.files.get(function.source) else {
                continue;
            };
            let (line, column) = self.line_column(file, function.span.start);
            out.push(json!({
                "name": function.name,
                "path": source.path,
                "line": line,
                "column": column,
                "calls": row.calls,
                "steps": row.steps,
                "allocations": row.allocations,
                "workerCalls": row.worker_calls,
                "workerSteps": row.worker_steps,
            }));
        }
        Json::Array(out)
    }

    /// `hidl/functionCosts { path? }`.
    pub(super) fn function_costs_request(&self, a: &Json) -> Result<Json> {
        let only = match a["path"].as_str().or_else(|| a["source"]["path"].as_str()) {
            Some(path) => {
                match self.source_files(&json!({"source":{"path":path}}))?[..] {
                    [file] => Some(file),
                    _ => return Ok(json!({"functions":[],"tick":self.ticks,"step":self.step})),
                }
            }
            None => None,
        };
        Ok(json!({
            "functions": self.function_costs(only),
            "tick": self.ticks,
            "step": self.step,
            "truncated": self.trace.len() >= TRACE_LIMIT,
        }))
    }
}
