//! Runtime telemetry bridge for IntelliSense (WP-5.6, IS25) and execution heatmaps (F7).
//!
//! Captures lightweight observations from a live [`crate::dap::Pump`] debug session or
//! replay recording and serializes them into the JSON schema accepted by `hidl-services`'s
//! `hidl/liveValues` LSP custom method.
use serde_json::{Map, Value as Json, json};
use std::collections::BTreeMap;

/// One observed runtime value for hover, inlay hints, and `textDocument/inlineValue`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveValue {
    pub value: String,
    pub ty: Option<String>,
    pub tick: Option<u64>,
    pub line: Option<u32>,
}

/// Aggregated runtime observations from a debug session or replay recording.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeTelemetry {
    /// Receiver/variable name -> (member name -> observed access count) for IS25.
    pub observed_shapes: BTreeMap<String, BTreeMap<String, u64>>,
    /// Variable or qualified field name -> latest observed value (WP-5.6).
    pub live_values: BTreeMap<String, LiveValue>,
    /// Module path -> (1-based line number -> execution hit count) for F7.
    pub line_hits: BTreeMap<String, BTreeMap<u32, u64>>,
    /// Qualified or short function name -> measured microseconds per tick for CodeLens.
    pub tick_costs_us: BTreeMap<String, u64>,
    /// Currently paused location `(path, 1-based line)`, when stopped.
    pub paused_line: Option<(String, u32)>,
}

impl RuntimeTelemetry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Record an untyped member access on `receiver` for IS25 completion ranking.
    pub fn record_member_access(&mut self, receiver: &str, member: &str) {
        *self
            .observed_shapes
            .entry(receiver.to_owned())
            .or_default()
            .entry(member.to_owned())
            .or_insert(0) += 1;
    }

    /// Record that `line` (1-based) in `path` executed once (F7 execution heatmap).
    pub fn record_line_hit(&mut self, path: &str, line: u32) {
        *self
            .line_hits
            .entry(path.to_owned())
            .or_default()
            .entry(line)
            .or_insert(0) += 1;
    }

    /// Record the latest observed value of `name` (hover, inlay hints, inline values).
    pub fn record_live_value(
        &mut self,
        name: &str,
        value: impl Into<String>,
        ty: Option<String>,
        tick: Option<u64>,
        line: Option<u32>,
    ) {
        self.live_values.insert(
            name.to_owned(),
            LiveValue {
                value: value.into(),
                ty,
                tick,
                line,
            },
        );
    }

    /// Record a measured per-tick execution cost in microseconds for CodeLens.
    pub fn record_tick_cost(&mut self, function: &str, micros: u64) {
        self.tick_costs_us.insert(function.to_owned(), micros);
    }

    /// Set or clear the paused `(path, 1-based line)` for `textDocument/inlineValue`.
    pub fn set_paused_line(&mut self, location: Option<(String, u32)>) {
        self.paused_line = location;
    }

    /// Members observed on `receiver`, ordered highest occurrence count first (IS25).
    pub fn ranked_members(&self, receiver: &str) -> Vec<(&str, u64)> {
        let Some(members) = self.observed_shapes.get(receiver) else {
            return Vec::new();
        };
        let mut ranked: Vec<(&str, u64)> =
            members.iter().map(|(k, &c)| (k.as_str(), c)).collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ranked
    }

    /// Encode into the `hidl/liveValues` JSON payload expected by `hidl-services`.
    pub fn to_json(&self) -> Json {
        let mut shapes = Map::new();
        for (recv, members) in &self.observed_shapes {
            let mut m = Map::new();
            for (field, &count) in members {
                m.insert(field.clone(), json!(count));
            }
            shapes.insert(recv.clone(), Json::Object(m));
        }

        let mut values = Map::new();
        for (name, val) in &self.live_values {
            let mut entry = Map::new();
            entry.insert("value".into(), json!(val.value));
            if let Some(ty) = &val.ty {
                entry.insert("type".into(), json!(ty));
            }
            if let Some(tick) = val.tick {
                entry.insert("tick".into(), json!(tick));
            }
            if let Some(line) = val.line {
                entry.insert("line".into(), json!(line));
            }
            values.insert(name.clone(), Json::Object(entry));
        }

        let mut heatmap = Map::new();
        for (path, lines) in &self.line_hits {
            let mut m = Map::new();
            for (line, &count) in lines {
                m.insert(line.to_string(), json!(count));
            }
            heatmap.insert(path.clone(), Json::Object(m));
        }

        let mut costs = Map::new();
        for (func, &us) in &self.tick_costs_us {
            costs.insert(func.clone(), json!(us));
        }

        let paused = self
            .paused_line
            .as_ref()
            .map(|(path, line)| json!({ "path": path, "line": line }))
            .unwrap_or(Json::Null);

        json!({
            "observedShapes": shapes,
            "liveValues": values,
            "lineHits": heatmap,
            "tickCostsUs": costs,
            "paused": paused,
        })
    }

    /// Merge telemetry updates from a `hidl/liveValues` JSON payload.
    pub fn merge_json(&mut self, value: &Json) {
        if let Some(shapes) = value.get("observedShapes").and_then(Json::as_object) {
            for (recv, members) in shapes {
                if let Some(obj) = members.as_object() {
                    let target = self.observed_shapes.entry(recv.clone()).or_default();
                    for (field, count) in obj {
                        if let Some(n) = count.as_u64() {
                            target.insert(field.clone(), n);
                        }
                    }
                }
            }
        }
        if let Some(values) = value.get("liveValues").and_then(Json::as_object) {
            for (name, val) in values {
                if let Some(obj) = val.as_object()
                    && let Some(text) = obj.get("value").and_then(Json::as_str)
                {
                    self.live_values.insert(
                        name.clone(),
                        LiveValue {
                            value: text.to_owned(),
                            ty: obj.get("type").and_then(Json::as_str).map(str::to_owned),
                            tick: obj.get("tick").and_then(Json::as_u64),
                            line: obj
                                .get("line")
                                .and_then(Json::as_u64)
                                .and_then(|n| u32::try_from(n).ok()),
                        },
                    );
                }
            }
        }
        if let Some(heatmap) = value.get("lineHits").and_then(Json::as_object) {
            for (path, lines) in heatmap {
                if let Some(obj) = lines.as_object() {
                    let target = self.line_hits.entry(path.clone()).or_default();
                    for (line_str, count) in obj {
                        if let (Ok(line), Some(n)) = (line_str.parse::<u32>(), count.as_u64()) {
                            target.insert(line, n);
                        }
                    }
                }
            }
        }
        if let Some(costs) = value.get("tickCostsUs").and_then(Json::as_object) {
            for (func, us) in costs {
                if let Some(n) = us.as_u64() {
                    self.tick_costs_us.insert(func.clone(), n);
                }
            }
        }
        if let Some(paused) = value.get("paused") {
            if paused.is_null() {
                self.paused_line = None;
            } else if let (Some(path), Some(line)) = (
                paused.get("path").and_then(Json::as_str),
                paused
                    .get("line")
                    .and_then(Json::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
            ) {
                self.paused_line = Some((path.to_owned(), line));
            }
        }
    }
}
