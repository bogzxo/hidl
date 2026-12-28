//! `std.time`: the wall clock, a monotonic clock and sleeping. Every function needs the
//! `clock` capability. Calendar values are UTC.

use crate::support::*;
use ::chrono::{DateTime, SecondsFormat, Utc};
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Clock], CLOCK)];

const CLOCK: &[Export] = &[
    export!("time.now_ms"() -> "int" => now_ms),
    export!("time.now_iso"() -> "text" => now_iso),
    export!("time.format"(unix_ms: "int", pattern: "text") -> "text" => format),
    export!("time.parse_iso"(iso: "text") -> "int" => parse_iso),
    export!("time.instant_ns"() -> "int" => instant_ns),
    export!("time.elapsed_ms"(start_ns: "int") -> "float" => elapsed_ms),
    export!("time.sleep_ms"(ms: "int") -> "unit" => sleep_ms),
];

pub(crate) const DOCS: &[Doc] = &[
    ("time.now_ms", "Milliseconds since the Unix epoch."),
    ("time.now_iso", "The current time as RFC 3339 text in UTC."),
    (
        "time.format",
        "Format a Unix time in UTC with a pattern such as `%Y-%m-%d %H:%M`.",
    ),
    (
        "time.parse_iso",
        "Read RFC 3339 text as milliseconds since the Unix epoch.",
    ),
    (
        "time.instant_ns",
        "A monotonic reading in nanoseconds, for measuring durations.",
    ),
    (
        "time.elapsed_ms",
        "Milliseconds since a reading from `time.instant_ns`.",
    ),
    ("time.sleep_ms", "Block the whole program for a number of milliseconds. `await 200ms` doesn't block."),
];

const PATTERN_BYTES: usize = 4096;

fn monotonic_ns() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    i64::try_from(START.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(i64::MAX)
}

fn now_ms(_: &mut Heap, _: &[V]) -> Result<V> {
    Ok(V::Int(Utc::now().timestamp_millis()))
}

fn now_iso(_: &mut Heap, _: &[V]) -> Result<V> {
    string(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn format(_: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "time.format";
    let time = DateTime::<Utc>::from_timestamp_millis(int(a, 0)?)
        .ok_or_else(|| fail(CONTEXT, "the time is out of range"))?;
    let pattern = text(a, 1)?;
    if pattern.len() > PATTERN_BYTES {
        return Err(fail(CONTEXT, "the pattern is too long"));
    }
    let mut out = String::new();
    // `to_string` would panic on a bad pattern.
    write!(out, "{}", time.format(pattern)).map_err(|_| fail(CONTEXT, "invalid pattern"))?;
    string(out)
}

fn parse_iso(_: &mut Heap, a: &[V]) -> Result<V> {
    let iso = text(a, 0)?;
    let time = DateTime::parse_from_rfc3339(iso).map_err(|e| fail("time.parse_iso", e))?;
    Ok(V::Int(time.timestamp_millis()))
}

fn instant_ns(_: &mut Heap, _: &[V]) -> Result<V> {
    Ok(V::Int(monotonic_ns()))
}

fn elapsed_ms(_: &mut Heap, a: &[V]) -> Result<V> {
    let elapsed = monotonic_ns().saturating_sub(int(a, 0)?);
    Ok(V::F64(elapsed as f64 / 1_000_000.0))
}

fn sleep_ms(_: &mut Heap, a: &[V]) -> Result<V> {
    let ms = u64::try_from(int(a, 0)?).map_err(|_| Error::Argument(0))?;
    std::thread::sleep(Duration::from_millis(ms));
    Ok(V::Null)
}
