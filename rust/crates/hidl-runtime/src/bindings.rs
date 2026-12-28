//! Checked host-facing exports and named component contracts (WP-2.4).
//! No host code runs until an installed descriptor is explicitly invoked.
use crate::{Fields, Handle, Heap, Object, Root, Text, Trap, Value};
use std::{any::TypeId, collections::BTreeMap, marker::PhantomData};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Effect,
    Engine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Panic payloads belong to the host and never enter script diagnostics.
    Panicked,
    Data(&'static str),
    Compile(String),
    Denied,
    Duplicate,
    Missing(&'static str),
    WrongKind,
    Argument(usize),
    Arity {
        expected: usize,
        actual: usize,
    },
    Heap(Trap),
    /// There is no item at this place of a list.
    Bounds {
        index: i64,
        length: usize,
    },
    /// A host operation failed and says why, for example a missing file.
    Failed(String),
}
impl From<Trap> for Error {
    fn from(value: Trap) -> Self {
        Self::Heap(value)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// Marker generated for an exported Rust type. TypeId is used only for
/// matching host types. No implementation-defined ID enters script state.
pub trait HostType: 'static {
    const NAME: &'static str;
    const KIND: Kind;
}
pub struct Bound<T: HostType> {
    handle: Handle<Object>,
    marker: PhantomData<fn() -> T>,
}
impl<T: HostType> Copy for Bound<T> {}
impl<T: HostType> Clone for Bound<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: HostType> Bound<T> {
    pub fn handle(self) -> Handle<Object> {
        self.handle
    }
    pub fn fields(self, heap: &Heap) -> Result<&Fields> {
        Ok(heap.object(self.handle)?)
    }
}

struct Component {
    ty: TypeId,
    root: Root<Object>,
}

/// Hook installed on [`Bindings`] to record or replay [`Kind::Effect`] host calls (D6, I3).
/// [`Kind::Engine`] calls never invoke this hook so engine state always runs for real.
pub trait EffectInterceptor: 'static {
    /// Called before a live [`Kind::Effect`] handler runs.
    /// Returning `Some(outcome)` skips the live handler and replays `outcome`.
    fn before_effect(
        &mut self,
        name: &'static str,
        step: u64,
        heap: &mut Heap,
        args: &[Value],
    ) -> Option<Result<Value>>;

    /// Called after a [`Kind::Effect`] call finishes, whether live or replayed.
    fn after_effect(
        &mut self,
        name: &'static str,
        step: u64,
        heap: &Heap,
        args: &[Value],
        outcome: &Result<Value>,
        replayed: bool,
    );
}

/// Hosts populate this registry only with unconditional, named instances.
/// A contract borrows their identities. Removing a registration drops its root.
#[derive(Default)]
pub struct Bindings {
    components: BTreeMap<String, Component>,
    functions: BTreeMap<&'static str, Export>,
    export_list: Vec<Export>,
    export_ids: BTreeMap<&'static str, u32>,
    contracts: BTreeMap<&'static str, &'static [(&'static str, &'static str)]>,
    effects: BTreeMap<&'static str, std::cell::RefCell<Box<EffectHandler>>>,
    interceptor: Option<std::cell::RefCell<Box<dyn EffectInterceptor>>>,
    /// How many functions of the prelude are installed.
    pub(crate) math: usize,
}
/// Why a worker can't call some functions. The compiler says so already where it sees the call.
#[cfg(feature = "vm")]
const STAYS: &str = "it belongs to the thread that runs the program and can't be used in a `thread func`";
type EffectHandler = dyn FnMut(&mut Heap, &[Value]) -> Result<Value>;

impl Bindings {
    /// What scripts call these by, without an import.
    pub fn effect_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        let effects = self.functions.values().filter(|f| f.kind == Kind::Effect);
        effects.map(|f| f.name)
    }

    /// The stateless effects, which worker isolates get too: each is a plain
    /// function of its arguments.
    #[cfg(feature = "vm")]
    pub(crate) fn stateless_effects(&self) -> Vec<Export> {
        self.export_list
            .iter()
            .filter(|f| matches!((f.kind, f.invoke), (Kind::Effect, Callback::Read(_))))
            .copied()
            .collect()
    }

    /// The library as a worker gets it.
    #[cfg(feature = "vm")]
    pub(crate) fn library(&self) -> Vec<Export> {
        let library = self.export_list.iter().filter(|f| f.name.starts_with("core.") && f.kind == Kind::Engine);
        library
            .map(|&f| match hidl_compiler::isolation::stays(f.name) {
                true => Export { invoke: Callback::Allocate(|_, _| Err(Error::Failed(STAYS.into()))), ..f },
                false => f,
            })
            .collect()
    }

    #[cfg(feature = "vm")]
    pub(crate) fn checkpoint_exports(&self) -> Option<Vec<Export>> {
        if !self.effects.is_empty()
            || !self.components.is_empty()
            || self.interceptor.is_some()
            || self.functions.values().any(|f| {
                !matches!(
                    (f.kind, f.invoke, f.name.starts_with("core.")),
                    (Kind::Engine, _, true) | (Kind::Effect, Callback::Read(_) | Callback::Allocate(_), _)
                )
            })
        {
            return None;
        }
        Some(self.functions.values().copied().collect())
    }
    /// Attach an effect recorder/replayer for all [`Kind::Effect`] calls on these bindings.
    pub fn set_effect_interceptor(&mut self, interceptor: impl EffectInterceptor) {
        self.interceptor = Some(std::cell::RefCell::new(Box::new(interceptor)));
    }
    /// Detach and return the active effect interceptor, if any.
    pub fn take_effect_interceptor(&mut self) -> Option<Box<dyn EffectInterceptor>> {
        self.interceptor.take().map(std::cell::RefCell::into_inner)
    }
    /// Whether an effect interceptor is currently attached.
    pub fn has_effect_interceptor(&self) -> bool {
        self.interceptor.is_some()
    }
    /// Install a pure, stateless, deterministic effect scoped to this VM. Because it carries
    /// no state, it is safe across lockstep checkpoints and replays.
    pub fn install_stateless_effect(
        &mut self,
        name: &'static str,
        params: &'static [(&'static str, &'static str)],
        result: &'static str,
        invoke: Invoke,
    ) -> Result<()> {
        self.install(Export {
            name,
            kind: Kind::Effect,
            params,
            result,
            invoke: Callback::Read(invoke),
            variadic: false,
            math: false,
        })
    }
    /// Install a question to the host's world, whose answer may be new heap data.
    ///
    /// Only for calls that change nothing, neither in the world nor in the host, and that give the same answer
    /// once the host has put its world back to an earlier tick. A checkpoint is taken as complete without
    /// them, so one that kept something of its own would make a rewound game go another way, unnoticed.
    /// Everything else is an [effect](Self::install_effect), which a checkpoint refuses.
    ///
    /// Worker isolates have no world to ask and don't get it.
    pub fn install_query(
        &mut self,
        name: &'static str,
        params: &'static [(&'static str, &'static str)],
        result: &'static str,
        invoke: Allocate,
    ) -> Result<()> {
        self.install(Export {
            name,
            kind: Kind::Effect,
            params,
            result,
            invoke: Callback::Allocate(invoke),
            variadic: false,
            math: false,
        })
    }
    /// Install a capability scoped to this VM. Stateful effects may return
    /// awaitable tokens but cannot access the caller's VM or raw registers.
    pub fn install_effect(
        &mut self,
        name: &'static str,
        params: &'static [(&'static str, &'static str)],
        result: &'static str,
        call: impl FnMut(&mut Heap, &[Value]) -> Result<Value> + 'static,
    ) -> Result<()> {
        self.install(Export {
            name,
            kind: Kind::Effect,
            params,
            result,
            invoke: Callback::Stateful,
            variadic: false,
            math: false,
        })?;
        self.effects
            .insert(name, std::cell::RefCell::new(Box::new(call)));
        Ok(())
    }
    pub fn bind<T: HostType>(
        &mut self,
        heap: &mut Heap,
        name: &str,
        h: Handle<Object>,
    ) -> Result<()> {
        if self.components.contains_key(name) {
            return Err(Error::Duplicate);
        }
        if T::KIND != Kind::Engine
            || self
                .components
                .values()
                .any(|entry| entry.root.handle() == h && entry.ty != TypeId::of::<T>())
        {
            return Err(Error::WrongKind);
        }
        let root = heap.root(h)?;
        self.components.insert(
            name.to_owned(),
            Component {
                ty: TypeId::of::<T>(),
                root,
            },
        );
        Ok(())
    }
    pub fn unbind(&mut self, name: &str) -> bool {
        self.components.remove(name).is_some()
    }
    pub fn resolve<T: HostType>(&self, heap: &Heap, name: &'static str) -> Result<Bound<T>> {
        let c = self.components.get(name).ok_or(Error::Missing(name))?;
        if c.ty != TypeId::of::<T>() {
            return Err(Error::WrongKind);
        }
        let handle = c.root.handle();
        heap.object(handle)?;
        Ok(Bound {
            handle,
            marker: PhantomData,
        })
    }
    pub fn install(&mut self, export: Export) -> Result<()> {
        let entry = self.functions.entry(export.name);
        match entry {
            std::collections::btree_map::Entry::Occupied(_) => Err(Error::Duplicate),
            std::collections::btree_map::Entry::Vacant(e) => {
                let id = self.export_list.len() as u32;
                self.math += usize::from(export.math);
                self.export_list.push(export);
                self.export_ids.insert(export.name, id);
                e.insert(export);
                Ok(())
            }
        }
    }
    #[inline]
    pub fn lookup(&self, name: &str) -> Option<&Export> {
        self.functions.get(name)
    }
    /// Resolve an installed host export name to its dense `u32` dispatch index.
    #[inline]
    pub fn resolve_id(&self, name: &str) -> Option<u32> {
        self.export_ids.get(name).copied()
    }
    /// Whether a call of the export can change the heap, or anything that sees it
    /// can.
    #[cfg(feature = "vm")]
    pub(crate) fn changes_heap(&self, id: u32) -> bool {
        self.interceptor.is_some()
            || !matches!(
                self.export_list.get(id as usize).map(|f| f.invoke),
                Some(Callback::Read(_))
            )
    }
    /// Look up an installed host export directly by dense `u32` index (`O(1)`).
    #[inline]
    pub fn lookup_by_id(&self, id: u32) -> Option<&Export> {
        self.export_list.get(id as usize)
    }
    /// Dispatch a host export directly by its pre-resolved `u32` index using a
    /// register slice `&[Value]`, bypassing the `BTreeMap` name lookup.
    #[inline]
    pub fn dispatch_by_id(
        &self,
        heap: &mut Heap,
        route: Kind,
        id: u32,
        args: &[Value],
        step: u64,
    ) -> Result<Value> {
        let f = self
            .export_list
            .get(id as usize)
            .filter(|f| f.kind == route)
            .ok_or(Error::Denied)?;
        self.dispatch_export(Access::Allocate(heap), route, f, args, step)
    }
    /// [`Self::dispatch_by_id`] for a function that only gets to see the heap, with
    /// arguments that are no references. Nothing if it is any other or if the call
    /// goes to an interceptor.
    #[cfg(feature = "vm")]
    #[inline]
    #[allow(clippy::type_complexity)]
    pub(crate) fn ask(
        &self,
        heap: &Heap,
        id: u32,
        args: &[Value],
    ) -> Option<std::result::Result<Value, (&'static str, Kind, Error)>> {
        let f = self.export_list.get(id as usize)?;
        let Callback::Read(call) = f.invoke else {
            return None;
        };
        if self.interceptor.is_some() || !f.variadic && args.len() != f.params.len() {
            return None;
        }
        let answer = guarded(|| call(self, heap, args)).and_then(|value| checked(heap, value));
        Some(answer.map_err(|error| (f.name, f.kind, error)))
    }
    /// Register a named `expects` binding contract for editor metadata export (IS23).
    pub fn register_contract(
        &mut self,
        name: &'static str,
        expects: &'static [(&'static str, &'static str)],
    ) {
        self.contracts.insert(name, expects);
    }
    /// Registered binding contracts keyed by contract name.
    pub fn contracts(&self) -> &BTreeMap<&'static str, &'static [(&'static str, &'static str)]> {
        &self.contracts
    }
    /// Export installed host functions and registered contracts as JSON metadata
    /// for `hidl-services` completions and hovers (IS11, IS23).
    pub fn metadata_json(&self) -> String {
        let mut out = String::from("{\"functions\":[");
        for (i, export) in self.functions.values().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&export.to_json());
        }
        out.push_str("],\"contracts\":[");
        for (i, (name, expects)) in self.contracts.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_string(&mut out, name);
            out.push_str(",\"expects\":[");
            for (j, (field, ty)) in expects.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                out.push_str("{\"name\":");
                push_json_string(&mut out, field);
                out.push_str(",\"type\":");
                push_json_string(&mut out, ty);
                out.push('}');
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }
    /// The host chooses a route from the installed metadata. A caller
    /// cannot invoke an effect on the engine route or vice versa.
    pub fn invoke(&self, heap: &Heap, route: Kind, name: &str, args: &[Value]) -> Result<Value> {
        self.dispatch(Access::Read(heap), route, name, args, 0)
    }
    pub fn invoke_mut(
        &self,
        heap: &mut Heap,
        route: Kind,
        name: &str,
        args: &[Value],
    ) -> Result<Value> {
        self.dispatch(Access::Allocate(heap), route, name, args, 0)
    }
    /// Invoke a host function while supplying the VM's current step counter for effect recording.
    pub fn invoke_mut_at(
        &self,
        heap: &mut Heap,
        route: Kind,
        name: &str,
        args: &[Value],
        step: u64,
    ) -> Result<Value> {
        self.dispatch(Access::Allocate(heap), route, name, args, step)
    }
    fn dispatch(
        &self,
        heap: Access<'_>,
        route: Kind,
        name: &str,
        args: &[Value],
        step: u64,
    ) -> Result<Value> {
        let f = self
            .lookup(name)
            .filter(|f| f.kind == route)
            .ok_or(Error::Denied)?;
        self.dispatch_export(heap, route, f, args, step)
    }

    fn dispatch_export(
        &self,
        mut heap: Access<'_>,
        route: Kind,
        f: &Export,
        args: &[Value],
        step: u64,
    ) -> Result<Value> {
        let name = f.name;
        if !f.variadic && args.len() != f.params.len() {
            return Err(Error::Arity {
                expected: f.params.len(),
                actual: args.len(),
            });
        }
        let intercept = route == Kind::Effect && self.interceptor.is_some() && !f.math;
        if intercept {
            let Access::Allocate(h) = &mut heap else {
                return Err(Error::Denied);
            };
            for (i, arg) in args.iter().enumerate() {
                h.validate(arg)?;
                if matches!(arg, Value::Cell(_)) {
                    return Err(Error::Argument(i));
                }
            }
            let replayed = {
                let mut guard = self
                    .interceptor
                    .as_ref()
                    .unwrap()
                    .try_borrow_mut()
                    .map_err(|_| Error::Denied)?;
                guard.before_effect(f.name, step, h, args)
            };
            if let Some(outcome) = replayed {
                let validated = outcome.and_then(|value| {
                    h.validate(&value)?;
                    if matches!(value, Value::Cell(_)) {
                        return Err(Error::WrongKind);
                    }
                    Ok(value)
                });
                let mut guard = self
                    .interceptor
                    .as_ref()
                    .unwrap()
                    .try_borrow_mut()
                    .map_err(|_| Error::Denied)?;
                guard.after_effect(f.name, step, h, args, &validated, true);
                return validated;
            }
        }
        let raw = guarded(|| match f.invoke {
            Callback::Read(call) => call(self, heap.read(), args),
            Callback::Allocate(_) | Callback::Stateful => match &mut heap {
                Access::Allocate(h) => {
                    for (i, arg) in args.iter().enumerate() {
                        h.validate(arg)?;
                        if matches!(arg, Value::Cell(_)) {
                            return Err(Error::Argument(i));
                        }
                    }
                    match f.invoke {
                        Callback::Allocate(call) => call(h, args),
                        Callback::Stateful => {
                            let mut call = self
                                .effects
                                .get(name)
                                .ok_or(Error::Denied)?
                                .try_borrow_mut()
                                .map_err(|_| Error::Denied)?;
                            call(h, args)
                        }
                        _ => unreachable!(),
                    }
                }
                Access::Read(_) => Err(Error::Denied),
            },
        });
        let outcome = raw.and_then(|value| checked(heap.read(), value));
        if intercept {
            let mut guard = self
                .interceptor
                .as_ref()
                .unwrap()
                .try_borrow_mut()
                .map_err(|_| Error::Denied)?;
            guard.after_effect(f.name, step, heap.read(), args, &outcome, false);
        }
        outcome
    }
}

/// What a function of the host gives, or that it panicked.
#[inline]
fn guarded(call: impl FnOnce() -> Result<Value>) -> Result<Value> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).unwrap_or_else(|payload| Err(panicked(payload)))
}
#[cold]
fn panicked(payload: Box<dyn std::any::Any + Send>) -> Error {
    // An arbitrary host payload can itself panic on drop. Only leak the
    // secondary payload in this pathological case.
    if let Err(second) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(payload))) {
        std::mem::forget(second);
    }
    Error::Panicked
}
/// A value from the host, if scripts may have it.
#[inline]
fn checked(heap: &Heap, value: Value) -> Result<Value> {
    heap.validate(&value)?;
    match value {
        Value::Cell(_) => Err(Error::WrongKind),
        value => Ok(value),
    }
}

pub type Invoke = fn(&Bindings, &Heap, &[Value]) -> Result<Value>;
pub type Allocate = fn(&mut Heap, &[Value]) -> Result<Value>;
enum Access<'a> {
    Read(&'a Heap),
    Allocate(&'a mut Heap),
}
impl Access<'_> {
    fn read(&self) -> &Heap {
        match self {
            Self::Read(h) => h,
            Self::Allocate(h) => h,
        }
    }
}
#[derive(Clone, Copy)]
enum Callback {
    Stateful,
    Read(Invoke),
    Allocate(Allocate),
}
#[derive(Clone, Copy)]
pub struct Export {
    name: &'static str,
    kind: Kind,
    params: &'static [(&'static str, &'static str)],
    result: &'static str,
    invoke: Callback,
    variadic: bool,
    /// One of the prelude's, which only calculates.
    pub(crate) math: bool,
}
impl Export {
    #[doc(hidden)]
    pub const fn new(
        name: &'static str,
        kind: Kind,
        params: &'static [(&'static str, &'static str)],
        result: &'static str,
        invoke: Invoke,
    ) -> Self {
        Self {
            name,
            kind,
            params,
            result,
            invoke: Callback::Read(invoke),
            variadic: false,
            math: false,
        }
    }
    /// Explicit deterministic host operation that can return new heap data.
    pub const fn allocating(
        name: &'static str,
        params: &'static [(&'static str, &'static str)],
        result: &'static str,
        invoke: Allocate,
    ) -> Self {
        Self {
            name,
            kind: Kind::Engine,
            params,
            result,
            invoke: Callback::Allocate(invoke),
            variadic: false,
            math: false,
        }
    }
    /// Variadic deterministic host operation accepting either spec-object or positional args.
    pub const fn allocating_variadic(
        name: &'static str,
        params: &'static [(&'static str, &'static str)],
        result: &'static str,
        invoke: Allocate,
    ) -> Self {
        Self {
            name,
            kind: Kind::Engine,
            params,
            result,
            invoke: Callback::Allocate(invoke),
            variadic: true,
            math: false,
        }
    }
    pub fn name(&self) -> &'static str {
        self.name
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn params(&self) -> &'static [(&'static str, &'static str)] {
        self.params
    }
    pub fn result(&self) -> &'static str {
        self.result
    }
    /// Whether trailing parameters may be omitted by a caller.
    pub fn variadic(&self) -> bool {
        self.variadic
    }
    /// Serialize this export's signature and `effect`/`engine` route as JSON (IS11).
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"name\":");
        push_json_string(&mut out, self.name);
        out.push_str(",\"kind\":");
        push_json_string(
            &mut out,
            match self.kind {
                Kind::Effect => "effect",
                Kind::Engine => "engine",
            },
        );
        out.push_str(",\"params\":[");
        for (i, (name, ty)) in self.params.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_string(&mut out, name);
            out.push_str(",\"type\":");
            push_json_string(&mut out, ty);
            out.push('}');
        }
        out.push_str("],\"result\":");
        push_json_string(&mut out, self.result);
        out.push('}');
        out
    }
}

fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Supported boundary types. No implicit narrowing or unchecked handles.
pub trait Abi: Sized {
    const NAME: &'static str;
    fn read(bindings: &Bindings, heap: &Heap, v: &Value, index: usize) -> Result<Self>;
    fn write(self) -> Value;
}
macro_rules! scalar {
    ($t:ty,$name:literal,$tag:ident) => {
        impl Abi for $t {
            const NAME: &'static str = $name;
            fn read(_: &Bindings, _: &Heap, v: &Value, i: usize) -> Result<Self> {
                if let Value::$tag(inner) = v {
                    Ok(inner.clone())
                } else {
                    Err(Error::Argument(i))
                }
            }
            fn write(self) -> Value {
                Value::$tag(self)
            }
        }
    };
}
scalar!(bool, "bool", Bool);
scalar!(i64, "int", Int);
scalar!(f32, "f32", F32);
scalar!(f64, "float", F64);
scalar!(Text, "text", Text);
impl Abi for String {
    const NAME: &'static str = "text";
    fn read(bindings: &Bindings, heap: &Heap, v: &Value, i: usize) -> Result<Self> {
        Ok(Text::read(bindings, heap, v, i)?.as_str().to_owned())
    }
    fn write(self) -> Value {
        Value::Text(self.into())
    }
}
impl Abi for () {
    const NAME: &'static str = "unit";
    fn read(_: &Bindings, _: &Heap, v: &Value, i: usize) -> Result<Self> {
        if matches!(v, Value::Null) {
            Ok(())
        } else {
            Err(Error::Argument(i))
        }
    }
    fn write(self) -> Value {
        Value::Null
    }
}
impl Abi for Value {
    const NAME: &'static str = "dynamic";
    fn read(_: &Bindings, heap: &Heap, v: &Value, i: usize) -> Result<Self> {
        heap.validate(v)?;
        if matches!(v, Self::Cell(_)) {
            return Err(Error::Argument(i));
        }
        Ok(v.clone())
    }
    fn write(self) -> Value {
        self
    }
}
impl<T: HostType> Abi for Bound<T> {
    const NAME: &'static str = T::NAME;
    fn read(bindings: &Bindings, heap: &Heap, v: &Value, i: usize) -> Result<Self> {
        let Value::Object(handle) = v else {
            return Err(Error::Argument(i));
        };
        heap.object(*handle)?;
        if !bindings
            .components
            .values()
            .any(|c| c.root.handle() == *handle && c.ty == TypeId::of::<T>())
        {
            return Err(Error::WrongKind);
        }
        Ok(Self {
            handle: *handle,
            marker: PhantomData,
        })
    }
    fn write(self) -> Value {
        Value::Object(self.handle)
    }
}
