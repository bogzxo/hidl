//! Lean AOT / JIT runtime support surface for Cranelift-compiled code.
//!
//! Because the workspace forbids `unsafe` code (`unsafe_code = "forbid"`), all
//! ABI helpers here are safe Rust functions exposed through [`RuntimeAbi`].
//! Cranelift JIT and AOT callers pass opaque `&mut AotContext` handles and
//! register function pointers from [`RuntimeAbi::default()`] without needing
//! `#[unsafe(no_mangle)]` or raw pointer dereferences inside `hidl-runtime`.

use crate::{Heap, Trap, Value};

/// Shadow stack of live heap roots for native frames until Cranelift stack
/// maps replace spilling at safepoints.
#[derive(Clone, Debug, Default)]
pub struct ShadowStack {
    roots: Vec<Value>,
    frames: Vec<usize>,
}

impl ShadowStack {
    pub const fn new() -> Self {
        Self {
            roots: Vec::new(),
            frames: Vec::new(),
        }
    }

    /// Begin a native frame, returning its frame depth marker.
    #[inline]
    pub fn enter_frame(&mut self) -> usize {
        let mark = self.roots.len();
        self.frames.push(mark);
        mark
    }

    /// Push a live reference or dynamic value into the current native frame.
    #[inline]
    pub fn push_root(&mut self, value: Value) {
        self.roots.push(value);
    }

    /// Leave the most recent native frame, dropping all roots pushed inside it.
    #[inline]
    pub fn leave_frame(&mut self) {
        if let Some(mark) = self.frames.pop() {
            self.roots.truncate(mark);
        }
    }

    /// Active frame nesting depth.
    #[inline]
    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    /// Total number of spilled roots across all active native frames.
    #[inline]
    pub fn len(&self) -> usize {
        self.roots.len()
    }

    /// Whether the shadow stack holds no roots.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// Iterate all live roots for minor/major garbage collection.
    pub fn iter_roots(&self) -> impl Iterator<Item = Value> + '_ {
        self.roots.iter().cloned()
    }
}

/// Execution context passed to every AOT/JIT runtime helper call.
pub struct AotContext {
    pub heap: Heap,
    pub shadow_stack: ShadowStack,
    pub last_trap: Option<Trap>,
    pub steps: u64,
}

impl AotContext {
    /// Construct a fresh AOT runtime context with the given script heap cap.
    pub fn with_limit(heap_bytes: usize) -> Result<Self, Trap> {
        Ok(Self {
            heap: Heap::with_limit(heap_bytes)?,
            shadow_stack: ShadowStack::new(),
            last_trap: None,
            steps: 0,
        })
    }

    /// Record a recoverable trap instead of unwinding native code (R4).
    #[inline]
    pub fn record_trap(&mut self, trap: Trap) {
        self.last_trap = Some(trap);
    }

    /// Take and clear the most recently recorded trap.
    #[inline]
    pub fn take_trap(&mut self) -> Option<Trap> {
        self.last_trap.take()
    }

    /// Run an end-of-tick minor GC using the shadow stack as native roots.
    pub fn finish_tick(&mut self) -> Result<Option<crate::Collection>, Trap> {
        let roots: Vec<Value> = self.shadow_stack.iter_roots().collect();
        let _minor = self.heap.minor_collect(roots.iter().cloned())?;
        let budget = self.heap.gc_step_budget();
        self.heap.step_incremental_gc(roots.into_iter(), budget)
    }
}

/// C-ABI status codes returned by [`RuntimeAbi`] helpers (`0` = ok, nonzero = trap).
pub const ABI_OK: i32 = 0;
pub const ABI_TRAP: i32 = 1;

/// Table of safe `extern "C"` helper entry points for Cranelift JIT/AOT code.
#[derive(Clone, Copy)]
pub struct RuntimeAbi {
    pub enter_frame: extern "C" fn(&mut AotContext) -> usize,
    pub leave_frame: extern "C" fn(&mut AotContext),
    pub alloc_object: extern "C" fn(&mut AotContext, &mut Value) -> i32,
    pub alloc_list: extern "C" fn(&mut AotContext, &mut Value) -> i32,
    pub alloc_map: extern "C" fn(&mut AotContext, &mut Value) -> i32,
    pub push_root: extern "C" fn(&mut AotContext, &Value),
    pub write_barrier: extern "C" fn(&mut AotContext, u32, &Value),
    pub get_field_dyn: extern "C" fn(&mut AotContext, &Value, *const u8, usize, &mut Value) -> i32,
    pub set_field_dyn: extern "C" fn(&mut AotContext, &Value, *const u8, usize, &Value) -> i32,
    pub add_int_wrap: extern "C" fn(i64, i64) -> i64,
    pub sub_int_wrap: extern "C" fn(i64, i64) -> i64,
    pub mul_int_wrap: extern "C" fn(i64, i64) -> i64,
    pub div_int_checked: extern "C" fn(&mut AotContext, i64, i64, &mut i64) -> i32,
    pub record_trap_code: extern "C" fn(&mut AotContext, u32),
}

impl Default for RuntimeAbi {
    fn default() -> Self {
        Self {
            enter_frame: rt_enter_frame,
            leave_frame: rt_leave_frame,
            alloc_object: rt_alloc_object,
            alloc_list: rt_alloc_list,
            alloc_map: rt_alloc_map,
            push_root: rt_push_root,
            write_barrier: rt_write_barrier,
            get_field_dyn: rt_get_field_dyn_empty,
            set_field_dyn: rt_set_field_dyn_empty,
            add_int_wrap: rt_add_int_wrap,
            sub_int_wrap: rt_sub_int_wrap,
            mul_int_wrap: rt_mul_int_wrap,
            div_int_checked: rt_div_int_checked,
            record_trap_code: rt_record_trap_code,
        }
    }
}

pub extern "C" fn rt_enter_frame(ctx: &mut AotContext) -> usize {
    ctx.shadow_stack.enter_frame()
}

pub extern "C" fn rt_leave_frame(ctx: &mut AotContext) {
    ctx.shadow_stack.leave_frame();
}

pub extern "C" fn rt_push_root(ctx: &mut AotContext, value: &Value) {
    ctx.shadow_stack.push_root(value.clone());
}

pub extern "C" fn rt_alloc_object(ctx: &mut AotContext, out: &mut Value) -> i32 {
    match ctx.heap.alloc_object() {
        Ok(h) => {
            *out = Value::Object(h);
            ABI_OK
        }
        Err(trap) => {
            ctx.record_trap(trap);
            ABI_TRAP
        }
    }
}

pub extern "C" fn rt_alloc_list(ctx: &mut AotContext, out: &mut Value) -> i32 {
    match ctx.heap.alloc_list() {
        Ok(h) => {
            *out = Value::List(h);
            ABI_OK
        }
        Err(trap) => {
            ctx.record_trap(trap);
            ABI_TRAP
        }
    }
}

pub extern "C" fn rt_alloc_map(ctx: &mut AotContext, out: &mut Value) -> i32 {
    match ctx.heap.alloc_map() {
        Ok(h) => {
            *out = Value::Map(h);
            ABI_OK
        }
        Err(trap) => {
            ctx.record_trap(trap);
            ABI_TRAP
        }
    }
}

pub extern "C" fn rt_write_barrier(ctx: &mut AotContext, container_slot: u32, stored: &Value) {
    ctx.heap.write_barrier(container_slot, stored);
}

/// Safe fallback for raw pointer field access under `unsafe_code = "forbid"`.
/// Native crates that allow `unsafe` can wrap [`rt_get_field_by_name`] directly.
pub extern "C" fn rt_get_field_dyn_empty(
    ctx: &mut AotContext,
    _target: &Value,
    _name_ptr: *const u8,
    _name_len: usize,
    out: &mut Value,
) -> i32 {
    *out = Value::Null;
    ctx.record_trap(Trap::ExpectedReference);
    ABI_TRAP
}

/// Safe fallback for raw pointer field store under `unsafe_code = "forbid"`.
/// Native crates that allow `unsafe` can wrap [`rt_set_field_by_name`] directly.
pub extern "C" fn rt_set_field_dyn_empty(
    ctx: &mut AotContext,
    _target: &Value,
    _name_ptr: *const u8,
    _name_len: usize,
    _value: &Value,
) -> i32 {
    ctx.record_trap(Trap::ExpectedReference);
    ABI_TRAP
}

/// Safe field lookup helper for native tiers (no raw pointers).
pub fn rt_get_field_by_name(
    ctx: &mut AotContext,
    target: &Value,
    name: &str,
) -> Result<Value, Trap> {
    let Value::Object(h) = *target else {
        let trap = Trap::ExpectedReference;
        ctx.record_trap(trap);
        return Err(trap);
    };
    let fields = match ctx.heap.object(h) {
        Ok(f) => f,
        Err(t) => {
            ctx.record_trap(t);
            return Err(t);
        }
    };
    Ok(fields.get(name).cloned().unwrap_or(Value::Null))
}

/// Safe field store helper with write barrier for native tiers (no raw pointers).
pub fn rt_set_field_by_name(
    ctx: &mut AotContext,
    target: &Value,
    name: &str,
    value: Value,
) -> Result<(), Trap> {
    let Value::Object(h) = *target else {
        let trap = Trap::ExpectedReference;
        ctx.record_trap(trap);
        return Err(trap);
    };
    match ctx.heap.set_field(h, name, value) {
        Ok(()) => Ok(()),
        Err(t) => {
            ctx.record_trap(t);
            Err(t)
        }
    }
}

/// I8 wrapping integer addition.
pub extern "C" fn rt_add_int_wrap(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}

/// I8 wrapping integer subtraction.
pub extern "C" fn rt_sub_int_wrap(a: i64, b: i64) -> i64 {
    a.wrapping_sub(b)
}

/// I8 wrapping integer multiplication.
pub extern "C" fn rt_mul_int_wrap(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b)
}

/// I8 integer division: traps on zero divisor, wraps `i64::MIN / -1` to `i64::MIN`.
pub extern "C" fn rt_div_int_checked(ctx: &mut AotContext, a: i64, b: i64, out: &mut i64) -> i32 {
    if b == 0 {
        ctx.record_trap(Trap::OutOfBounds);
        return ABI_TRAP;
    }
    *out = a.wrapping_div(b);
    ABI_OK
}

/// Record a trap code from native code without unwinding.
pub extern "C" fn rt_record_trap_code(ctx: &mut AotContext, code: u32) {
    let trap = match code {
        1 => Trap::StaleHandle,
        2 => Trap::HeapLimit,
        3 => Trap::OutOfBounds,
        4 => Trap::ExpectedReference,
        5 => Trap::ReadOnlyRecord,
        _ => Trap::ExpectedReference,
    };
    ctx.record_trap(trap);
}
