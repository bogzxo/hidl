//! Explicit host capability handles. A script cannot resolve a host function by name.
use super::*;
use crate::{
    Root,
    bindings::{self, Kind},
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Functions(pub(super) BTreeMap<u32, (&'static str, Kind, u32, Root<Closure>)>);
impl Functions {
    #[inline]
    pub(super) fn get(&self, value: &Value) -> Option<(&'static str, Kind, u32)> {
        let Value::Closure(h) = value else {
            return None;
        };
        let &(name, route, export_id, ref root) = self.0.get(&h.key.slot)?;
        (root.handle() == *h).then_some((name, route, export_id))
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
        let root = self.heap.root(root)?;
        for (export, function) in functions {
            self.bindings.install(export)?;
            let export_id = self
                .bindings
                .resolve_id(export.name())
                .ok_or(bindings::Error::Denied)?;
            self.hosts.0.insert(
                function.handle().key.slot,
                (export.name(), Kind::Engine, export_id, function),
            );
        }
        self.core = Some(root);
        Ok(())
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
        self.hosts
            .0
            .retain(|_, (_, _, _, root)| self.heap.closure(root.handle()).is_ok());
        if let Some((_, _, _, root)) = self
            .hosts
            .0
            .values()
            .find(|(n, k, _, _)| *n == export_name && *k == route)
        {
            return Ok(Value::Closure(root.handle()));
        }
        let h = self.heap.alloc_closure(ClosureData {
            function: u32::MAX,
            captures: vec![],
        })?;
        self.hosts.0.insert(
            h.key.slot,
            (export_name, route, export_id, self.heap.root(h)?),
        );
        Ok(Value::Closure(h))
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
        self.bindings
            .dispatch_by_id(&mut self.heap, Kind::Engine, export_id, &full, self.steps)
            .map_err(|error| Reason::Host {
                name,
                route: Kind::Engine,
                error,
            })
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
                .map_err(|error| Reason::Host { name, route, error });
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
            .map_err(|error| Reason::Host { name, route, error });
        self.scratch.clear();
        result
    }
}
