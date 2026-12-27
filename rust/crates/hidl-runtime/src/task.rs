//! Deterministic `TaskId`, task descriptors, replay records, and counter-based
//! `par map` random number generation (C3, C4, C5).

use crate::StopFlag;
use crate::portable::PortableValue;
use std::sync::Arc;

/// Fixed logical chunk size for `par map` (C5).
/// Independent of CPU core count so 1, 4, and 16 workers produce bit-identical results!
pub const PAR_CHUNK_SIZE: usize = 256;

/// Maximum result size cached directly inside a [`TaskReplayEntry`] (4 KiB).
pub const MAX_INLINE_REPLAY_BYTES: usize = 4096;

/// Deterministic task identity ordered lexicographically by `(spawn_tick, spawn_seq)`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct TaskId {
    pub spawn_tick: u64,
    pub spawn_seq: u32,
}

impl TaskId {
    pub const fn new(spawn_tick: u64, spawn_seq: u32) -> Self {
        Self {
            spawn_tick,
            spawn_seq,
        }
    }
}

/// Structured combinator relationship stored on a synthetic `Task` handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskCombinator {
    All(Vec<TaskId>),
    Race(Vec<TaskId>),
}

/// Lightweight heap-slab payload referenced by `Value::Task(Handle<Task>)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskHandleData {
    pub id: TaskId,
    pub combinator: Option<TaskCombinator>,
}

/// Serializable descriptor of an in-flight worker task saved inside [`crate::vm::Checkpoint`].
/// Allows rewinding across a `thread func` completion and deterministically replaying
/// its result on the exact same tick.
#[derive(Clone, Debug)]
pub struct TaskDescriptor {
    pub id: TaskId,
    pub fn_id: u32,
    pub args: Vec<PortableValue>,
    /// Where chance starts in it.
    pub random: i64,
    pub owner: Option<u64>,
    pub deliver_after_tick: u64,
    pub deadline_tick: Option<u64>,
    pub deadline_nanos: Option<u64>,
}

/// Recorded completion of a worker task for deterministic tick-boundary replay (C3).
#[derive(Clone, Debug)]
pub struct TaskReplayEntry {
    pub task_id: TaskId,
    pub completion_tick: u64,
    pub result_hash: u64,
    pub result: Option<PortableValue>,
    pub failed: Option<TaskFailure>,
    pub cancelled: bool,
    pub timed_out: bool,
}

/// What a script failed with, as `catch (error)` gives it and `throw` takes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    /// `V003` and the like. Empty for a text that was just thrown.
    pub code: String,
    pub message: String,
    /// Where it failed. Empty and 0 for a text that was just thrown. A line without a file means that it is where the function
    /// was called that throws it.
    pub file: String,
    pub line: usize,
}

/// Why a task failed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskFailure {
    /// All of it in one line, with the name of the task and the place. Empty if nobody knows.
    pub text: String,
    /// What the script in the task failed with, for whoever catches it. Nothing if the task never ran or was ended.
    pub failure: Option<Box<Failure>>,
}
impl From<String> for TaskFailure {
    fn from(text: String) -> Self {
        Self { text, failure: None }
    }
}

/// Runtime lifecycle state of a task tracked by the simulation [`crate::Vm`].
#[derive(Clone, Debug)]
pub enum TaskStatus {
    Running,
    Completed(PortableValue),
    Failed(TaskFailure),
    Cancelled,
    TimedOut,
}

/// Per-task runtime record owned by the simulation VM.
#[derive(Clone)]
pub struct TaskRecord {
    pub id: TaskId,
    pub name: String,
    pub descriptor: Option<TaskDescriptor>,
    /// The program its function belongs to.
    #[cfg(feature = "vm")]
    pub program: Option<Arc<hidl_compiler::bytecode::Program>>,
    pub owner: Option<u64>,
    pub cancel: Arc<StopFlag>,
    pub deliver_after_tick: u64,
    pub deadline_tick: Option<u64>,
    pub deadline_nanos: Option<u64>,
    pub combinator: Option<TaskCombinator>,
    pub status: TaskStatus,
    pub delivered: bool,
    /// What it printed. The host sees it with the result.
    pub output: String,
}

impl TaskRecord {
    pub fn is_done(&self) -> bool {
        !matches!(self.status, TaskStatus::Running)
    }
}

/// Counter-based deterministic PRNG for `par map` (C5).
/// Produces the exact same 64-bit output for a given `(tick_seed, loop_id, elem_index)`
/// regardless of worker thread scheduling or core count (1, 4, or 16 threads).
#[inline]
pub fn par_random_u64(tick_seed: u64, loop_id: u64, elem_index: u64) -> u64 {
    let mut z = tick_seed
        .wrapping_add(loop_id.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add(elem_index.wrapping_mul(0xbf58_476d_1ce4_e5b9));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Deterministic uniform float in `[0.0, 1.0)` for `par map`.
#[inline]
pub fn par_random_f64(tick_seed: u64, loop_id: u64, elem_index: u64) -> f64 {
    let bits = par_random_u64(tick_seed, loop_id, elem_index) >> 11;
    (bits as f64) * (1.0 / ((1u64 << 53) as f64))
}
