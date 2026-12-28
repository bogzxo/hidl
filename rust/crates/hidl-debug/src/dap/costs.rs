//! Per-function costs of the current entry (`hidl/functionCosts`).
//!
//! The counts come from the step trace, one instruction per boundary, so a
//! replay rewrites the same values instead of counting them twice. Worker
//! isolates run outside the trace and are counted by the VM.
use super::*;

/// What one function cost.
#[derive(Default)]
pub(super) struct Row {
    pub(super) calls: u64,
    pub(super) steps: u64,
    pub(super) allocations: u64,
    pub(super) worker_calls: u64,
    pub(super) worker_steps: u64,
}

impl Adapter {
    /// One row per function the current entry ran, up to the furthest
    /// boundary recorded: `{ name, path, line, calls, steps, allocations,
    /// workerCalls, workerSteps }`. `allocations` are the function's own,
    /// without those of its callees.
    pub(super) fn function_costs(&self, only: Option<usize>) -> Json {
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
        self.shown_costs(rows.into_iter().map(|(id, row)| (FnId(id), row)), only)
    }

    /// Rows for the answer. A function that waits, or that has default values, is several for the machine and one here.
    pub(super) fn shown_costs(&self, rows: impl Iterator<Item = (FnId, Row)>, only: Option<usize>) -> Json {
        let mir = self.vm().program().mir();
        let mut all: Vec<(String, usize, usize, Row)> = vec![];
        let mut known = BTreeMap::new();
        for (id, row) in rows {
            let Some(function) = mir.functions.get(id) else { continue };
            let file = function.source.0 as usize;
            let is_hidden = mir.files.get(function.source).is_none_or(|file| self.stops.hidden.contains(&file.path));
            if is_hidden || only.is_some_and(|f| f != file) {
                continue;
            }
            let (name, start) = (readable(&function.name), function.span.start);
            let at = *known.entry((file, start, name.clone())).or_insert(all.len());
            match all.get_mut(at) {
                // One of them runs the other, so a call counts in both.
                Some((.., all)) => {
                    all.calls = all.calls.max(row.calls);
                    all.steps += row.steps;
                    all.allocations += row.allocations;
                    all.worker_calls = all.worker_calls.max(row.worker_calls);
                    all.worker_steps += row.worker_steps;
                }
                None => all.push((name, file, start, row)),
            }
        }
        let mut paths = BTreeMap::new();
        for &(_, file, ..) in &all {
            paths.entry(file).or_insert_with(|| self.display_path(file));
        }
        let shown = all.into_iter().map(|(name, file, start, row)| {
            let (line, column) = self.line_column(file, start);
            json!({
                "name": name,
                "path": paths[&file],
                "line": line,
                "column": column,
                "calls": row.calls,
                "steps": row.steps,
                "allocations": row.allocations,
                "workerCalls": row.worker_calls,
                "workerSteps": row.worker_steps,
            })
        });
        Json::Array(shown.collect())
    }

    /// The file that a request asks about, by `path` or `source.path`.
    pub(super) fn only(&self, a: &Json) -> Result<Only> {
        let Some(path) = a["path"].as_str().or_else(|| a["source"]["path"].as_str()) else {
            return Ok(Only::All);
        };
        Ok(match self.source_files(&json!({"source":{"path":path}}))?[..] {
            [file] => Only::File(file),
            _ => Only::Nothing,
        })
    }

    /// `hidl/functionCosts { path? }`.
    pub(super) fn function_costs_request(&self, a: &Json) -> Result<Json> {
        let only = match self.only(a)? {
            Only::Nothing => return Ok(json!({"functions":[],"tick":self.ticks,"step":self.step})),
            Only::File(file) => Some(file),
            Only::All => None,
        };
        Ok(json!({
            "functions": self.function_costs(only),
            "tick": self.ticks,
            "step": self.step,
            "truncated": self.record().trace.len() >= TRACE_LIMIT,
        }))
    }
}

/// Which files somebody asks about.
pub(super) enum Only {
    All,
    File(usize),
    /// One that the program doesn't have.
    Nothing,
}

/// What the numbers of a line are in the answer to `hidl/heatmap`.
pub(super) const COLUMNS: [&str; 7] = ["line", "total", "current", "allocations", "allocationsCurrent", "workerHits", "steps"];

/// How often each line ran, for `format: "lineHits"`.
pub(super) fn line_hits(files: &Json) -> Json {
    let lines = |rows: &Json| -> Json {
        let rows = rows.as_array().into_iter().flatten();
        Json::Object(rows.map(|row| (row[0].to_string(), row[1].clone())).collect())
    };
    let files = files.as_object().into_iter().flatten();
    Json::Object(files.map(|(path, rows)| (path.clone(), lines(rows))).collect())
}
