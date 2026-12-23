//! Per-function costs of the current entry (`hidl/functionCosts`).
//!
//! The counts come from the step trace, one instruction per boundary, so a
//! replay rewrites the same values instead of counting them twice. Worker
//! isolates run outside the trace and are counted by the VM.
use super::*;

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
        let record = self.record();
        if self.step > 0
            && let Some(entry) = self.called
        {
            rows.entry(entry).or_default().calls += 1;
        }
        for function in record.calls.values().flatten() {
            rows.entry(*function).or_default().calls += 1;
        }
        let furthest = (record.trace.len() as u64).max(self.step);
        for step in 1..=furthest {
            if let Some(function) = record.ran(self.called, step) {
                rows.entry(function).or_default().steps += 1;
            }
        }
        for (&step, &n) in &record.allocs {
            if let Some(function) = record.ran(self.called, step) {
                rows.entry(function).or_default().allocations += n;
            }
        }
        for (&function, &(calls, steps)) in &self.worker_costs {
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
            "truncated": self.record().trace.len() >= TRACE_LIMIT,
        }))
    }
}
