#![doc = include_str!("../../../../docs/agent/runtime/values-and-heap.md")]
mod arena;
#[cfg(feature = "bindings")]
pub mod bindings;
#[doc = include_str!("../../../../docs/agent/runtime/collection.md")]
pub mod gc;
pub use gc::{
    Collection, CompactionReport, DEFAULT_OLD_GC_BUDGET, GcPhase, HeapStats, RetainStep, Root,
};
pub mod ic;
pub use ic::{IcSlot, IcStats};
#[cfg(feature = "aot")]
pub mod aot;
pub mod buffer;
pub mod frozen;
mod heap;
mod known;
#[cfg(feature = "vm")]
pub mod pool;
pub mod portable;
#[cfg(all(feature = "vm", feature = "bindings"))]
pub mod prelude;
pub mod show;
mod snapshot;
pub mod task;
mod text;
mod types;
mod value;
#[cfg(feature = "vm")]
pub mod vm;
#[cfg(feature = "vm")]
pub use vm::{CLASS_TAG, Fault, Vm};
#[cfg(feature = "staging")]
#[doc = include_str!("../../../../docs/agent/language/comptime.md")]
pub mod stage;

pub use arena::Handle;
pub use buffer::{BufferData, BufferSlot};
pub use frozen::{FrozenNode, FrozenRef, FrozenSegment};
pub use heap::{ClosureData, CoroutineData, Fields, Heap, OUTPUT_LIMIT, SharedCase};
#[doc(hidden)]
pub use known::{Known, RECORD_TAG};
pub use portable::PortableValue;
pub use snapshot::Snapshot;
pub use task::{
    PAR_CHUNK_SIZE, TaskCombinator, TaskDescriptor, TaskHandleData, TaskId, TaskRecord,
    TaskReplayEntry, TaskStatus, par_random_f64, par_random_u64,
};
pub use text::Text;
pub use types::{ClassNames, TypeNames, VariantNames};
pub use value::{canonical_f32, canonical_f64, Buffer, Cell, Closure, Coroutine, Frozen, List, Map, Object, Task, Value};

/// Recoverable faults for the eventual VM instruction boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trap {
    StaleHandle,
    ForeignSnapshot,
    HeapLimit,
    IdentityExhausted,
    OutOfBounds,
    ExpectedReference,
    ManagedHeap,
    ReadOnlyRecord,
    #[cfg(feature = "vm")]
    InvalidProgram,
    #[cfg(feature = "vm")]
    FunctionRemoved,
    #[cfg(feature = "vm")]
    Fault,
    #[cfg(feature = "vm")]
    Suspended(Handle<Coroutine>),
    #[cfg(feature = "vm")]
    Busy,
    #[cfg(feature = "debugger")]
    DebugStop,
}

impl From<std::collections::TryReserveError> for Trap {
    fn from(_: std::collections::TryReserveError) -> Self {
        Self::HeapLimit
    }
}

impl std::fmt::Display for Trap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::StaleHandle => "stale or foreign heap handle",
            Self::ForeignSnapshot => "snapshot belongs to another world",
            Self::HeapLimit => "script heap limit exceeded",
            Self::IdentityExhausted => "world or timeline identities exhausted",
            Self::OutOfBounds => "index out of bounds",
            Self::ExpectedReference => "expected a heap reference",
            Self::ManagedHeap => "use Vm::finish_tick to include the VM roots",
            Self::ReadOnlyRecord => "the fields of a struct can't be changed, make a new one with `with`",
            #[cfg(feature = "vm")]
            Self::InvalidProgram => "compilation failed (see Program::error before loading)",
            #[cfg(feature = "vm")]
            Self::FunctionRemoved => "function removed",
            #[cfg(feature = "vm")]
            Self::Fault => "script fault (see Vm::fault)",
            #[cfg(feature = "vm")]
            Self::Suspended(_) => "script awaiting completion",
            #[cfg(feature = "vm")]
            Self::Busy => "VM is paused or awaiting a tick boundary",
            #[cfg(feature = "debugger")]
            Self::DebugStop => "stopped before the next VM instruction",
        })
    }
}

impl std::error::Error for Trap {}
