//! Explicit host capability handles. A script cannot resolve a host function by name.
use super::*;
use crate::{
    Root,
    bindings::{self, Kind},
};
use std::collections::BTreeMap;

/// A call into the module of the library that has the name of a type, `core.text` for `text`. Without `core.` in front
/// such a name means the type.
fn type_with_module(name: &str) -> Option<&'static str> {
    Some(match name {
        "text" => "upper(…)",
        "list" => "sort(…)",
        "map" => "keys(…)",
        "color" => "from_hex(…)",
        _ => return None,
    })
}

#[derive(Default)]
pub(super) struct Functions(
    pub(super) BTreeMap<u32, (&'static str, Kind, u32, Root<Closure>)>,
    /// Where the closure of an export was last, by the export's number.
    Vec<Option<Handle<Closure>>>,
    /// The export of a host function, by the function's number in the program.
    /// An export stays installed, so this holds as long as the program.
    Vec<u32>,
);
impl Functions {
    /// The export behind a host function of the program.
    fn export(&mut self, bindings: &bindings::Bindings, host: u32, name: &str) -> Option<u32> {
        let at = host as usize;
        if let Some(&id) = self.2.get(at)
            && id != u32::MAX
        {
            return Some(id);
        }
        let id = bindings.resolve_id(name)?;
        if self.2.len() <= at {
            self.2.resize(at + 1, u32::MAX);
        }
        self.2[at] = id;
        Some(id)
    }
    /// None of the closures is there any more.
    pub(super) fn clear(&mut self) {
        self.0.clear();
        self.1.clear();
    }
    /// Another program numbers its host functions anew.
    pub(super) fn renumber(&mut self) {
        self.2.clear();
    }
    /// Whether the closure of an effect was handed out before and is there.
    pub(super) fn named(
        &mut self,
        bindings: &bindings::Bindings,
        heap: &Heap,
        program: &Program,
        host: u32,
    ) -> bool {
        let Some(name) = program.mir().host_functions.get(host as usize) else {
            return false;
        };
        self.export(bindings, host, name)
            .filter(|&id| {
                bindings
                    .lookup_by_id(id)
                    .is_some_and(|e| e.kind() == Kind::Effect)
            })
            .and_then(|id| self.of(id))
            .is_some_and(|h| heap.closure(h).is_ok())
    }
    /// The closure of an export, if it was handed out before. It may be gone.
    fn of(&self, export: u32) -> Option<Handle<Closure>> {
        *self.1.get(export as usize)?
    }
    /// The number of the export a host function was found to be.
    #[inline]
    pub(super) fn known(&self, host: u32) -> Option<u32> {
        self.2.get(host as usize).copied().filter(|&id| id != u32::MAX)
    }
    fn note(&mut self, export: u32, h: Handle<Closure>) {
        let at = export as usize;
        if self.1.len() <= at {
            self.1.resize(at + 1, None);
        }
        self.1[at] = Some(h);
    }
    #[inline]
    pub(super) fn get(&self, value: &Value) -> Option<(&'static str, Kind, u32)> {
        let Value::Closure(h) = value else {
            return None;
        };
        let &(name, route, export_id, ref root) = self.0.get(&h.key.slot)?;
        (root.handle() == *h).then_some((name, route, export_id))
    }
}

/// Why a function of the host didn't work. Too little memory and a place that isn't there are the same faults as in the
/// script itself.
#[cold]
fn refused(name: &'static str, route: Kind, error: bindings::Error) -> Reason {
    match error {
        bindings::Error::Heap(Trap::HeapLimit) => Reason::Heap,
        bindings::Error::Bounds { index, length } => Reason::Bounds { index, length },
        error => Reason::Host { name, route, error },
    }
}

impl Vm {
    /// Publish a sealed, rooted tree of engine exports. The root is
    /// visible to bytecode only once the whole installation succeeds.
    pub fn install_core(&mut self, exports: &[bindings::Export]) -> bindings::Result<()> {
        if self.core.is_some() {
            return Err(bindings::Error::Duplicate);
        }
        let mut names = std::collections::BTreeSet::new();
        for export in exports {
            if export.kind() != Kind::Engine || !export.name().starts_with("core.") {
                return Err(bindings::Error::Denied);
            }
            if self.bindings.lookup(export.name()).is_some() || !names.insert(export.name()) {
                return Err(bindings::Error::Duplicate);
            }
        }
        let (root, functions) = self.core_tree(exports)?;
        for (export, function) in functions {
            self.bindings.install(export)?;
            self.know_core(export.name(), function)?;
        }
        self.core = Some(root);
        Ok(())
    }

    /// `core` for a worker, which makes it when a task first asks for it. Most tasks never do, and each begins with
    /// an empty heap.
    pub(super) fn worker_core(&mut self) -> bindings::Result<()> {
        let exports = self.library.clone();
        if self.core.is_some() || exports.is_empty() {
            return Ok(());
        }
        let (root, functions) = self.core_tree(&exports)?;
        for (export, function) in functions {
            self.know_core(export.name(), function)?;
        }
        self.core = Some(root);
        Ok(())
    }

    /// Give a worker the library of the machine it works for. Its `core` only has what the program can get at, because
    /// to make all of it takes longer than most tasks.
    pub(crate) fn lend_library(&mut self, exports: Arc<[bindings::Export]>) -> bindings::Result<()> {
        for &export in exports.iter() {
            self.bindings.install(export)?;
        }
        if let Some(reached) = hidl_compiler::library::Reached::of(self.program.mir()) {
            let names: Vec<&str> = exports.iter().map(|export| &export.name()[5..]).collect();
            let chosen = reached.choose(&names);
            self.library = exports.iter().filter(|export| chosen.contains(&export.name()[5..])).copied().collect();
        } else {
            self.library = exports;
        }
        Ok(())
    }

    /// Know the closure that stands for a function of the library.
    fn know_core(&mut self, name: &'static str, function: Root<Closure>) -> bindings::Result<()> {
        let id = self.bindings.resolve_id(name).ok_or(bindings::Error::Denied)?;
        let slot = function.handle().key.slot;
        self.hosts.0.insert(slot, (name, Kind::Engine, id, function));
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    fn core_tree(
        &mut self,
        exports: &[bindings::Export],
    ) -> bindings::Result<(Root<crate::Object>, Vec<(bindings::Export, Root<Closure>)>)> {
        let root = self.heap.alloc_object()?;
        let mut groups = BTreeMap::new();
        let mut functions = vec![];
        // `core.group.name`, or `core.name` for a top-level function such as
        // `core.print`. A top-level name may not also name a group.
        let top: std::collections::BTreeSet<&str> = exports
            .iter()
            .map(|e| &e.name()[5..])
            .filter(|n| !n.contains('.'))
            .collect();
        for &export in exports {
            let path = &export.name()[5..];
            let Some((group, name)) = path.split_once('.') else {
                if path.is_empty() {
                    return Err(bindings::Error::Denied);
                }
                let h = self.heap.alloc_closure(ClosureData {
                    function: u32::MAX,
                    captures: vec![],
                })?;
                self.heap.set_field(root, path, Value::Closure(h))?;
                functions.push((export, self.heap.root(h)?));
                continue;
            };
            if group.is_empty() || name.is_empty() || name.contains('.') {
                return Err(bindings::Error::Denied);
            }
            if top.contains(group) {
                return Err(bindings::Error::Duplicate);
            }
            let module = match groups.entry(group) {
                std::collections::btree_map::Entry::Occupied(e) => *e.get(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let h = self.heap.alloc_object()?;
                    self.heap.set_field(root, group, Value::Object(h))?;
                    *e.insert(h)
                }
            };
            let h = self.heap.alloc_closure(ClosureData {
                function: u32::MAX,
                captures: vec![],
            })?;
            self.heap.set_field(module, name, Value::Closure(h))?;
            functions.push((export, self.heap.root(h)?));
        }
        for &module in groups.values() {
            self.heap.seal_record(module, "#core")?;
        }
        self.heap.seal_record(root, "#core")?;
        Ok((self.heap.root(root)?, functions))
    }
    /// Obtain a callable only for an explicitly installed route. Interned
    /// host closures have VM lifetime and carry no pointers in the heap.
    pub fn host_function(&mut self, route: Kind, name: &str) -> bindings::Result<Value> {
        let export_id = self
            .bindings
            .resolve_id(name)
            .ok_or(bindings::Error::Denied)?;
        let export = self
            .bindings
            .lookup_by_id(export_id)
            .filter(|f| f.kind() == route)
            .ok_or(bindings::Error::Denied)?;
        let export_name = export.name();
        if let Some(h) = self.hosts.of(export_id)
            && self.heap.closure(h).is_ok()
        {
            return Ok(Value::Closure(h));
        }
        self.hosts
            .0
            .retain(|_, (_, _, _, root)| self.heap.closure(root.handle()).is_ok());
        if let Some((_, _, _, root)) = self
            .hosts
            .0
            .values()
            .find(|(n, k, _, _)| *n == export_name && *k == route)
        {
            let h = root.handle();
            self.hosts.note(export_id, h);
            return Ok(Value::Closure(h));
        }
        let h = self.heap.name_function(u32::MAX)?;
        self.hosts.0.insert(
            h.key.slot,
            (export_name, route, export_id, self.heap.root(h)?),
        );
        self.hosts.note(export_id, h);
        Ok(Value::Closure(h))
    }
    /// The value of [`Op::Effect`].
    pub(super) fn effect(&mut self, name: &str) -> Result<Value> {
        self.host_function(Kind::Effect, name)
            .map_err(|error| Reason::Host {
                name: "<effect>",
                route: Kind::Effect,
                error: match error {
                    bindings::Error::Denied => bindings::Error::Failed(match type_with_module(name) {
                        Some(call) => format!("'{name}' is a type. Its functions are in `core.{name}`, for example `core.{name}.{call}`"),
                        None => format!("'{name}' isn't available here. It requires a running game"),
                    }),
                    error => error,
                },
            })
    }
    /// The export [`Op::CallHost`] calls.
    pub(super) fn host_export(&mut self, host: u32) -> Result<(&'static str, Kind, u32)> {
        let functions = &self.program.mir().host_functions;
        let name = functions.get(host as usize).ok_or(Reason::Invalid)?;
        let id = self.hosts.export(&self.bindings, host, name);
        let export = id.and_then(|id| Some((id, self.bindings.lookup_by_id(id)?)));
        let (id, export) = export.ok_or(Reason::Host {
            name: "<host>",
            route: Kind::Effect,
            error: bindings::Error::Denied,
        })?;
        Ok((export.name(), export.kind(), id))
    }
    /// Dispatch a bound host method: resolve its export by name, require the
    /// engine route and pass the receiver before the call's arguments.
    pub(super) fn call_bound_host(&mut self, h: Handle<Closure>, args: &[Value]) -> Result<Value> {
        let [receiver, export] = self.heap.closure(h)?.captures[..] else {
            return Err(Reason::Invalid);
        };
        let receiver = self.heap.cell(receiver)?.clone();
        let denied = || Reason::Host {
            name: "<bound>",
            route: Kind::Engine,
            error: bindings::Error::Denied,
        };
        let Value::Text(export) = self.heap.cell(export)? else {
            return Err(Reason::Invalid);
        };
        let export_id = self
            .bindings
            .resolve_id(export.as_str())
            .ok_or_else(denied)?;
        let name = self
            .bindings
            .lookup_by_id(export_id)
            .filter(|f| f.kind() == Kind::Engine)
            .ok_or_else(denied)?
            .name();
        let mut full = Vec::with_capacity(args.len() + 1);
        full.push(receiver);
        full.extend_from_slice(args);
        for arg in &full {
            self.guard(arg, Type::Dynamic)?;
        }
        let result = self
            .bindings
            .dispatch_by_id(&mut self.heap, Kind::Engine, export_id, &full, self.steps);
        #[cfg(feature = "debugger")]
        self.show_output();
        result.map_err(|error| refused(name, Kind::Engine, error))
    }

    pub(super) fn call_host(
        &mut self,
        base: usize,
        args: &[Reg],
        name: &'static str,
        route: Kind,
        export_id: u32,
    ) -> Result<Value> {
        let callee = &self.regs[base + args[0] as usize];
        self.heap.validate(callee)?;
        self.call_host_by_id(base, &args[1..], name, route, export_id)
    }

    pub(super) fn call_host_by_id(
        &mut self,
        base: usize,
        call_args: &[Reg],
        name: &'static str,
        route: Kind,
        export_id: u32,
    ) -> Result<Value> {
        let result = self.dispatch_host(base, call_args, name, route, export_id);
        #[cfg(feature = "debugger")]
        self.show_output();
        result
    }
    #[inline(always)]
    fn dispatch_host(
        &mut self,
        base: usize,
        call_args: &[Reg],
        name: &'static str,
        route: Kind,
        export_id: u32,
    ) -> Result<Value> {
        let contiguous = call_args.is_empty()
            || call_args
                .windows(2)
                .all(|w| w[1] as usize == w[0] as usize + 1);
        if contiguous {
            let slice = if call_args.is_empty() {
                &[][..]
            } else {
                let start = base + call_args[0] as usize;
                &self.regs[start..start + call_args.len()]
            };
            for arg in slice {
                self.guard(arg, Type::Dynamic)?;
            }
            return self
                .bindings
                .dispatch_by_id(&mut self.heap, route, export_id, slice, self.steps)
                .map_err(|error| refused(name, route, error));
        }
        self.scratch.clear();
        self.scratch.reserve(call_args.len());
        for &r in call_args {
            let v = &self.regs[base + r as usize];
            if let Err(e) = self.guard(v, Type::Dynamic) {
                self.scratch.clear();
                return Err(e);
            }
            self.scratch.push(scalar_clone(v));
        }
        let result = self
            .bindings
            .dispatch_by_id(&mut self.heap, route, export_id, &self.scratch, self.steps)
            .map_err(|error| refused(name, route, error));
        self.scratch.clear();
        result
    }
}
