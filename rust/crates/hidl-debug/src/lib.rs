#![doc = include_str!("../../../../docs/agent/runtime/traps.md")]
#[doc = include_str!("../../../../docs/agent/runtime/dap.md")]
pub mod dap;
#[doc = include_str!("../../../../docs/agent/runtime/recorder.md")]
pub mod recorder;
pub mod reload;
#[doc = include_str!("../../../../docs/agent/runtime/replay.md")]
pub mod replay;
pub mod ring;
pub mod telemetry;
pub mod travel;
pub use dap::{Launch, LaunchRequest, Listener, Target, serve_dap, serve_dap_io, serve_dap_launch};
pub use hidl_runtime::vm::{ActionError, Fault, FrameView, PatchType, Reason, Status};
use hidl_runtime::{Heap, Value, Vm};
pub use recorder::{Recorder, Recording, RecordingHeader, ReplayPolicy};
pub use replay::{ReplayError, ScriptHost, TickHost};
pub use ring::{Marker, MarkerKind, Retention, SnapshotRing, Tier};
pub use telemetry::{LiveValue, RuntimeTelemetry};
pub use travel::{PumpHost, TimeTravel};

/// The VM retains pause state across detach. Taking this borrow prevents
/// re-entry or frame mutation while a caller holds inspection references.
pub struct Session<'a> {
    vm: &'a mut Vm,
}

pub struct Pause<'a> {
    pub fault: &'a Fault,
    pub expected: Option<PatchType>,
    pub steps: u64,
    pub heap: &'a Heap,
    vm: &'a Vm,
}
impl Pause<'_> {
    /// Host entry first, faulting instruction last.
    pub fn frames(&self) -> impl DoubleEndedIterator<Item = FrameView<'_>> + ExactSizeIterator {
        (0..self.fault.trace.len())
            .map(|i| self.vm.paused_frame(i).expect("paused VM trace is live"))
    }
    pub fn frame(&self, index: usize) -> Option<FrameView<'_>> {
        self.vm.paused_frame(index)
    }
}

impl<'a> Session<'a> {
    pub fn attach(vm: &'a mut Vm) -> Self {
        Self { vm }
    }
    pub fn status(&self) -> Status {
        self.vm.status()
    }
    /// Pending Dev faults become inspectable only at the tick boundary.
    pub fn pause(&self) -> Option<Pause<'_>> {
        if self.status() != Status::Paused {
            return None;
        }
        Some(Pause {
            fault: self.vm.fault()?,
            expected: self.vm.patch_type(),
            steps: self.vm.steps(),
            heap: self.vm.heap(),
            vm: self.vm,
        })
    }
    /// A rejected replacement leaves the original trap live. Execution
    /// errors indicate that running the continuation produced a new stop.
    pub fn patch_and_resume(&mut self, value: Value) -> Result<Value, ActionError> {
        self.vm.patch_value(value)
    }
    /// End this host entry, log the original source site and return null.
    pub fn abandon(&mut self) -> Result<Value, ActionError> {
        if self.status() != Status::Paused {
            return Err(ActionError::NotPaused);
        }
        self.vm.abandon();
        Ok(Value::Null)
    }
}

/// What to write where a number does not fit. Only one written out in the source
/// changes its type by itself.
fn conversion(expected: hidl_compiler::mir::Type, actual: hidl_compiler::mir::Type) -> String {
    match (number(expected), number(actual)) {
        (Some(name), Some(_)) => format!(". Write `as {name}` behind the value to convert it"),
        _ => String::new(),
    }
}
/// How a script writes a type of numbers.
fn number(ty: hidl_compiler::mir::Type) -> Option<&'static str> {
    use hidl_compiler::mir::Type;
    match ty {
        Type::Int => Some("int"),
        Type::F32 => Some("f32"),
        Type::F64 => Some("f64"),
        _ => None,
    }
}

/// A runtime fault as a sentence for people, instead of the `Debug` form
/// (`Zero(100, 0)` becomes `Division by zero: 100 / 0`).
pub fn describe_reason(reason: &Reason) -> String {
    use hidl_compiler::mir::TrapKind;
    match reason {
        Reason::Zero(a, b) => format!("Division by zero: {a} / {b}"),
        Reason::Boundary { expected, actual } => {
            let text = format!("Type check failed: expected {expected:?}, got {actual:?}");
            text + &conversion(*expected, *actual)
        }
        Reason::Field {
            class,
            field,
            declared,
            given,
            expected,
            actual,
        } => {
            let text = format!("Field '{field}' of {class} is {declared}, not {given}");
            text + &conversion(*expected, *actual)
        }
        Reason::Invalid => "Invalid operation for these values".into(),
        Reason::Bounds { index, length } => {
            format!("Index {index} is out of bounds for length {length}")
        }
        Reason::Member(name) => format!("No member '{name}' on this value"),
        Reason::Stale => "Use of a stale handle (the value was released)".into(),
        Reason::Steps(n) => format!(
            "Step budget of {n} instructions exceeded: is there an infinite loop?"
        ),
        Reason::Depth(n) => format!("Call depth {n} exceeded: is there infinite recursion?"),
        Reason::Registers => "Register limit exceeded".into(),
        Reason::Heap => "Heap limit exceeded".into(),
        Reason::Cancelled => "Execution was cancelled".into(),
        Reason::Uninitialized => "Read of a value before it was initialized".into(),
        Reason::FunctionRemoved => "Call to a function removed by a reload".into(),
        Reason::FailedAwait => "Awaited task failed".into(),
        // The message already names the operation and says what went wrong.
        Reason::Host {
            error: hidl_runtime::bindings::Error::Failed(message),
            ..
        } => format!("host error: {message}"),
        Reason::Host { name, error, .. } => format!("Host function {name} failed: {error:?}"),
        Reason::Explicit(TrapKind::ZeroDivisor) => "Division by zero".into(),
        Reason::Explicit(TrapKind::TypeCheck) => "Type check failed".into(),
        Reason::Explicit(TrapKind::Index) => "Index out of bounds".into(),
        Reason::Explicit(TrapKind::Member) => "No such member".into(),
    }
}

/// What the objects of a class didn't get from a reload, as a sentence with its
/// place.
pub fn describe_missed(program: &hidl_compiler::bytecode::Program, missed: &reload::Missed) -> String {
    let class = &missed.class;
    let mut said = match &missed.field {
        Some((name, _)) => format!(
            "'{name}' of {class} needs a parameter, and a {class} doesn't keep those. The ones that exist go on without it"
        ),
        None => format!("the {class}s that exist go on without their new fields"),
    };
    let mut place = missed.field.as_ref().map(|(_, site)| *site);
    if let Some(fault) = &missed.fault {
        said = format!("{}, so {said}", describe_reason(&fault.reason));
        place = Some(fault.site);
    }
    let file = place.and_then(|site| Some((site, program.mir().files.values().nth(site.file)?)));
    if let Some((site, file)) = file {
        let line = 1 + file.text[..site.span.start].matches('\n').count();
        said = format!("{}:{line}: {said}", file.path);
    }
    said
}

/// A reload failure as a sentence for people.
pub fn describe_reload_error(e: &reload::Error) -> String {
    use reload::Error as E;
    match e {
        E::Busy => "the VM is busy; stop at a tick boundary first".into(),
        E::Stale => "the change was prepared for an older program".into(),
        E::Module => "the edited file is not part of the program".into(),
        E::Compile(c) => format!("the edited file does not compile: {c}"),
        E::Trap(t) => format!("runtime error while applying the change: {t}"),
        E::Global(g) => format!("global '{g}' cannot be migrated"),
        E::Field(f) => format!("field '{f}' changed type and cannot be migrated"),
        E::Shape(s) => format!("struct '{s}' cannot be migrated"),
        E::Hook(Some(f)) => format!("on_reload failed: {} at line {}", describe_reason(&f.reason), f.line),
        E::Hook(None) => "on_reload failed".into(),
        E::Initializer(Some(f)) => format!(
            "a module initializer failed: {} at line {}",
            describe_reason(&f.reason),
            f.line
        ),
        E::Initializer(None) => "a module initializer failed".into(),
    }
}
