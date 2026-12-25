//! Portable, bit-exact effect values and structured host errors for WP-5.1.
//!
//! Preserves IEEE-754 bit patterns (including `-0.0`), insertion order for maps
//! and objects (I12), and explicit errors for unsupported runtime values such
//! as closures, cells, coroutines, or cyclic object graphs.
use super::RecorderError;
use hidl_runtime::{Heap, Text, Value, bindings};
use std::rc::Rc;

/// Maximum nesting depth of a recorded compound value.
pub const MAX_VALUE_DEPTH: usize = 64;
/// Maximum total nodes in one recorded value tree.
pub const MAX_VALUE_NODES: usize = 65_536;
/// Maximum UTF-8 byte length of a recorded string value.
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

/// Portable, deterministic value carried in an [`super::EffectRecord`].
///
/// Floats and unit quantities store raw IEEE-754 bits so `PartialEq` and `Eq`
/// compare exact bit patterns (distinguishing `-0.0` from `+0.0`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedValue {
    Null,
    Bool(bool),
    Int(i64),
    F32(u32),
    F64(u64),
    Text(String),
    Motion(String),
    Frames(i64),
    Px(u64),
    Pt(u64),
    Em(u64),
    Percent(u64),
    Degrees(u64),
    Milliseconds(u64),
    Seconds(u64),
    Version([u32; 3]),
    Vec2([u32; 2]),
    Vec3([u32; 3]),
    Vec4([u32; 4]),
    List(Vec<RecordedValue>),
    Tuple(Vec<RecordedValue>),
    Map(Vec<(String, RecordedValue)>),
    Object {
        shape: Option<String>,
        supplied: Option<u32>,
        fields: Vec<(String, RecordedValue)>,
    },
    /// Since format version 2.
    Quat([u32; 4]),
    /// Four columns. Since format version 2.
    Mat4(Box<[u32; 16]>),
}

impl RecordedValue {
    /// Convert a live VM [`Value`] into a portable [`RecordedValue`].
    ///
    /// Rejects closures, cells, coroutines, cyclic graphs, stale handles, and
    /// values exceeding safety bounds with explicit [`RecorderError`] variants.
    pub fn from_vm(heap: &Heap, value: &Value) -> Result<Self, RecorderError> {
        let mut active = Vec::new();
        let mut nodes = 0usize;
        capture_value(heap, value, 0, &mut nodes, &mut active)
    }

    /// Reconstruct this recorded value inside a live [`Heap`].
    pub fn to_vm(&self, heap: &mut Heap) -> Result<Value, RecorderError> {
        let mut nodes = 0usize;
        materialize_value(self, heap, 0, &mut nodes)
    }
}

fn capture_value(
    heap: &Heap,
    value: &Value,
    depth: usize,
    nodes: &mut usize,
    active: &mut Vec<Value>,
) -> Result<RecordedValue, RecorderError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(RecorderError::LimitExceeded(format!(
            "effect value depth exceeds {MAX_VALUE_DEPTH}"
        )));
    }
    *nodes = nodes
        .checked_add(1)
        .filter(|&n| n <= MAX_VALUE_NODES)
        .ok_or_else(|| {
            RecorderError::LimitExceeded(format!(
                "effect value node count exceeds {MAX_VALUE_NODES}"
            ))
        })?;
    heap.validate(value)
        .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;

    match value {
        Value::Null => Ok(RecordedValue::Null),
        Value::Bool(b) => Ok(RecordedValue::Bool(*b)),
        Value::Int(i) => Ok(RecordedValue::Int(*i)),
        Value::F32(f) => Ok(RecordedValue::F32(f.to_bits())),
        Value::F64(f) => Ok(RecordedValue::F64(f.to_bits())),
        Value::Text(t) => {
            if t.as_str().len() > MAX_TEXT_BYTES {
                return Err(RecorderError::LimitExceeded(format!(
                    "text value exceeds {MAX_TEXT_BYTES} bytes"
                )));
            }
            Ok(RecordedValue::Text(t.as_str().to_owned()))
        }
        Value::Motion(t) => {
            if t.as_str().len() > MAX_TEXT_BYTES {
                return Err(RecorderError::LimitExceeded(format!(
                    "motion value exceeds {MAX_TEXT_BYTES} bytes"
                )));
            }
            Ok(RecordedValue::Motion(t.as_str().to_owned()))
        }
        Value::Frames(n) => Ok(RecordedValue::Frames(*n)),
        Value::Px(v) => Ok(RecordedValue::Px(v.to_bits())),
        Value::Pt(v) => Ok(RecordedValue::Pt(v.to_bits())),
        Value::Em(v) => Ok(RecordedValue::Em(v.to_bits())),
        Value::Percent(v) => Ok(RecordedValue::Percent(v.to_bits())),
        Value::Degrees(v) => Ok(RecordedValue::Degrees(v.to_bits())),
        Value::Milliseconds(v) => Ok(RecordedValue::Milliseconds(v.to_bits())),
        Value::Seconds(v) => Ok(RecordedValue::Seconds(v.to_bits())),
        Value::Version(parts) => Ok(RecordedValue::Version(*parts)),
        Value::Vec2(v) => Ok(RecordedValue::Vec2([v[0].to_bits(), v[1].to_bits()])),
        Value::Vec3(v) => Ok(RecordedValue::Vec3([
            v[0].to_bits(),
            v[1].to_bits(),
            v[2].to_bits(),
        ])),
        Value::Vec4(v) => Ok(RecordedValue::Vec4([
            v[0].to_bits(),
            v[1].to_bits(),
            v[2].to_bits(),
            v[3].to_bits(),
        ])),
        Value::Quat(v) => Ok(RecordedValue::Quat(v.map(f32::to_bits))),
        Value::Mat4(v) => Ok(RecordedValue::Mat4(Box::new(v.map(f32::to_bits)))),
        Value::List(h) | Value::Tuple(h) => {
            if active.contains(value) {
                return Err(RecorderError::UnsupportedValue(
                    "cyclic list or tuple cannot be serialized into an effect record".into(),
                ));
            }
            let items = heap
                .list(*h)
                .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            active.push(value.clone());
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match capture_value(heap, item, depth + 1, nodes, active) {
                    Ok(v) => out.push(v),
                    Err(e) => {
                        active.pop();
                        return Err(e);
                    }
                }
            }
            active.pop();
            if matches!(value, Value::Tuple(_)) {
                Ok(RecordedValue::Tuple(out))
            } else {
                Ok(RecordedValue::List(out))
            }
        }
        Value::Map(h) => {
            if active.contains(value) {
                return Err(RecorderError::UnsupportedValue(
                    "cyclic map cannot be serialized into an effect record".into(),
                ));
            }
            let entries = heap
                .map(*h)
                .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            active.push(value.clone());
            let mut out = Vec::with_capacity(entries.iter().len());
            for (k, v) in entries.iter() {
                match capture_value(heap, v, depth + 1, nodes, active) {
                    Ok(rv) => out.push((k.as_str().to_owned(), rv)),
                    Err(e) => {
                        active.pop();
                        return Err(e);
                    }
                }
            }
            active.pop();
            Ok(RecordedValue::Map(out))
        }
        Value::Object(h) => {
            if active.contains(value) {
                return Err(RecorderError::UnsupportedValue(
                    "cyclic object cannot be serialized into an effect record".into(),
                ));
            }
            let obj = heap
                .object(*h)
                .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            let shape = obj.shape().map(str::to_owned);
            let supplied = shape.as_ref().map(|_| obj.supplied() as u32);
            active.push(value.clone());
            let mut out = Vec::with_capacity(obj.iter().len());
            for (k, v) in obj.iter() {
                match capture_value(heap, v, depth + 1, nodes, active) {
                    Ok(rv) => out.push((k.as_str().to_owned(), rv)),
                    Err(e) => {
                        active.pop();
                        return Err(e);
                    }
                }
            }
            active.pop();
            Ok(RecordedValue::Object {
                shape,
                supplied,
                fields: out,
            })
        }
        Value::Cell(_) | Value::Closure(_) | Value::Coroutine(_) | Value::Task(_) => {
            Err(RecorderError::UnsupportedValue(
                "cells, closures, coroutines, and tasks cannot be serialized into an effect record"
                    .into(),
            ))
        }
        Value::Frozen(h) => {
            let fr = heap
                .frozen(*h)
                .map_err(|e| RecorderError::InvalidValue(e.to_string()))?;
            let mut bytes = Vec::new();
            fr.encode(&mut bytes);
            Ok(RecordedValue::Text(crate::recorder::format_hex(
                &crate::recorder::sha256(&bytes),
            )))
        }
        Value::Buffer(h) => {
            let buf = heap
                .buffer(*h)
                .map_err(|e| RecorderError::InvalidValue(e.to_string()))?;
            let mut bytes = Vec::new();
            buf.encode(&mut bytes);
            Ok(RecordedValue::Text(crate::recorder::format_hex(
                &crate::recorder::sha256(&bytes),
            )))
        }
    }
}

fn materialize_value(
    value: &RecordedValue,
    heap: &mut Heap,
    depth: usize,
    nodes: &mut usize,
) -> Result<Value, RecorderError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(RecorderError::LimitExceeded(format!(
            "effect value depth exceeds {MAX_VALUE_DEPTH}"
        )));
    }
    *nodes = nodes
        .checked_add(1)
        .filter(|&n| n <= MAX_VALUE_NODES)
        .ok_or_else(|| {
            RecorderError::LimitExceeded(format!(
                "effect value node count exceeds {MAX_VALUE_NODES}"
            ))
        })?;

    match value {
        RecordedValue::Null => Ok(Value::Null),
        RecordedValue::Bool(b) => Ok(Value::Bool(*b)),
        RecordedValue::Int(i) => Ok(Value::Int(*i)),
        RecordedValue::F32(bits) => Ok(Value::F32(f32::from_bits(*bits))),
        RecordedValue::F64(bits) => Ok(Value::F64(f64::from_bits(*bits))),
        RecordedValue::Text(s) => Ok(Value::Text(Text::from(s.as_str()))),
        RecordedValue::Motion(s) => Ok(Value::Motion(Text::from(s.as_str()))),
        RecordedValue::Frames(n) => Ok(Value::Frames(*n)),
        RecordedValue::Px(bits) => Ok(Value::Px(f64::from_bits(*bits))),
        RecordedValue::Pt(bits) => Ok(Value::Pt(f64::from_bits(*bits))),
        RecordedValue::Em(bits) => Ok(Value::Em(f64::from_bits(*bits))),
        RecordedValue::Percent(bits) => Ok(Value::Percent(f64::from_bits(*bits))),
        RecordedValue::Degrees(bits) => Ok(Value::Degrees(f64::from_bits(*bits))),
        RecordedValue::Milliseconds(bits) => Ok(Value::Milliseconds(f64::from_bits(*bits))),
        RecordedValue::Seconds(bits) => Ok(Value::Seconds(f64::from_bits(*bits))),
        RecordedValue::Version(parts) => Ok(Value::Version(*parts)),
        RecordedValue::Vec2(bits) => Ok(Value::Vec2([
            f32::from_bits(bits[0]),
            f32::from_bits(bits[1]),
        ])),
        RecordedValue::Vec3(bits) => Ok(Value::Vec3([
            f32::from_bits(bits[0]),
            f32::from_bits(bits[1]),
            f32::from_bits(bits[2]),
        ])),
        RecordedValue::Vec4(bits) => Ok(Value::Vec4(Rc::new([
            f32::from_bits(bits[0]),
            f32::from_bits(bits[1]),
            f32::from_bits(bits[2]),
            f32::from_bits(bits[3]),
        ]))),
        RecordedValue::Quat(bits) => Ok(Value::Quat(Rc::new(bits.map(f32::from_bits)))),
        RecordedValue::Mat4(bits) => Ok(Value::Mat4(Rc::new(bits.map(f32::from_bits)))),
        RecordedValue::List(items) | RecordedValue::Tuple(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(materialize_value(item, heap, depth + 1, nodes)?);
            }
            let h = heap
                .list_from(values)
                .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            if matches!(value, RecordedValue::Tuple(_)) {
                Ok(Value::Tuple(h))
            } else {
                Ok(Value::List(h))
            }
        }
        RecordedValue::Map(entries) => {
            let h = heap
                .alloc_map()
                .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            for (k, v) in entries {
                let mv = materialize_value(v, heap, depth + 1, nodes)?;
                heap.map_insert(h, k, mv)
                    .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            }
            Ok(Value::Map(h))
        }
        RecordedValue::Object {
            shape,
            supplied,
            fields,
        } => {
            let h = heap
                .alloc_object()
                .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            for (k, v) in fields {
                let mv = materialize_value(v, heap, depth + 1, nodes)?;
                heap.set_field(h, k, mv)
                    .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            }
            if let Some(name) = shape {
                heap.seal_object(h, name, *supplied)
                    .map_err(|trap| RecorderError::InvalidValue(trap.to_string()))?;
            }
            Ok(Value::Object(h))
        }
    }
}

/// Structured, portable mirror of [`hidl_runtime::bindings::Error`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedError {
    Panicked,
    Data(String),
    Compile(String),
    Denied,
    Duplicate,
    Missing(String),
    WrongKind,
    Argument(usize),
    Arity { expected: usize, actual: usize },
    Heap(String),
    Failed(String),
}

impl RecordedError {
    pub fn from_binding(err: &bindings::Error) -> Self {
        match err {
            bindings::Error::Panicked => Self::Panicked,
            bindings::Error::Data(msg) => Self::Data((*msg).to_owned()),
            bindings::Error::Compile(msg) => Self::Compile(msg.clone()),
            bindings::Error::Denied => Self::Denied,
            bindings::Error::Duplicate => Self::Duplicate,
            bindings::Error::Missing(name) => Self::Missing((*name).to_owned()),
            bindings::Error::WrongKind => Self::WrongKind,
            bindings::Error::Argument(index) => Self::Argument(*index),
            bindings::Error::Arity { expected, actual } => Self::Arity {
                expected: *expected,
                actual: *actual,
            },
            bindings::Error::Heap(trap) => Self::Heap(format!("{trap:?}")),
            // Only the library says this, and its functions aren't recorded.
            bindings::Error::Bounds { index, length } => Self::Failed(format!("{index} of {length}")),
            bindings::Error::Failed(msg) => Self::Failed(msg.clone()),
        }
    }

    pub fn to_binding(&self) -> bindings::Error {
        match self {
            Self::Panicked => bindings::Error::Panicked,
            Self::Data(msg) => bindings::Error::Data(known_data_message(msg)),
            Self::Compile(msg) => bindings::Error::Compile(msg.clone()),
            Self::Denied => bindings::Error::Denied,
            Self::Duplicate => bindings::Error::Duplicate,
            Self::Missing(_) => bindings::Error::Missing("recorded missing binding"),
            Self::WrongKind => bindings::Error::WrongKind,
            Self::Argument(index) => bindings::Error::Argument(*index),
            Self::Arity { expected, actual } => bindings::Error::Arity {
                expected: *expected,
                actual: *actual,
            },
            Self::Heap(kind) => bindings::Error::Heap(parse_trap_kind(kind)),
            Self::Failed(msg) => bindings::Error::Failed(msg.clone()),
        }
    }
}

fn known_data_message(msg: &str) -> &'static str {
    match msg {
        "invalid system request" => "invalid system request",
        "system limit exceeded" => "system limit exceeded",
        "invalid system reply" => "invalid system reply",
        "system operation failed" => "system operation failed",
        "core limit exceeded" => "core limit exceeded",
        _ => "recorded effect data error",
    }
}

fn parse_trap_kind(kind: &str) -> hidl_runtime::Trap {
    match kind {
        "StaleHandle" => hidl_runtime::Trap::StaleHandle,
        "ForeignSnapshot" => hidl_runtime::Trap::ForeignSnapshot,
        "HeapLimit" => hidl_runtime::Trap::HeapLimit,
        "IdentityExhausted" => hidl_runtime::Trap::IdentityExhausted,
        "OutOfBounds" => hidl_runtime::Trap::OutOfBounds,
        "ExpectedReference" => hidl_runtime::Trap::ExpectedReference,
        "ManagedHeap" => hidl_runtime::Trap::ManagedHeap,
        "ReadOnlyRecord" => hidl_runtime::Trap::ReadOnlyRecord,
        "InvalidProgram" => hidl_runtime::Trap::InvalidProgram,
        "FunctionRemoved" => hidl_runtime::Trap::FunctionRemoved,
        "Fault" => hidl_runtime::Trap::Fault,
        "Busy" => hidl_runtime::Trap::Busy,
        _ => hidl_runtime::Trap::Fault,
    }
}
