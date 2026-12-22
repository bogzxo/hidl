//! Scripted dummy host with a persistent C5 session. No engine, device or OS capability.
use hidl_compiler::{Module, bytecode::compile_debug, resolve};
use hidl_debug::dap::{Pump, PumpCheckpoint};
use hidl_runtime::{Closure, Handle, Heap, Trap, Value, Vm};
use hidl_services::{Kind, migrate};
use serde_json::Value as Json;
use std::error::Error;

pub const PATH: &str = "Assets/data/dummy_behaviours.hor";
type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub struct Dummy {
    pub debugger: Pump,
    entry: Handle<Closure>,
    pub source: String,
}
impl Dummy {
    /// Compile the complete migrated behavior document without injecting a wrapper.
    pub fn load(original: &str, name: &str) -> Result<Self> {
        let (source, notes) = migrate(original);
        if notes.iter().any(|n| n.kind == Kind::Error) {
            return Err(format!("migration failed: {notes:?}").into());
        }
        let resolved = resolve(&[Module {
            path: PATH,
            source: &source,
        }]);
        let program = compile_debug(&resolved).map_err(|e| format!("{e:?}"))?;
        let global = program
            .symbols()
            .and_then(|s| {
                s.globals
                    .iter()
                    .find(|(_, (_, n))| n == "behaviours")
                    .map(|(k, _)| *k)
            })
            .ok_or("missing behaviours")?;
        let mut vm = Vm::load(program)?;
        hidl_std::install(&mut vm, Default::default()).map_err(|e| format!("{e:?}"))?;
        vm.initialize()?;
        let Value::Object(root) = vm.global(global)? else {
            return Err("expected behaviours object".into());
        };
        let Some(Value::Closure(entry)) = vm.heap().object(*root)?.get(name).cloned() else {
            return Err("unknown behaviour".into());
        };
        vm.finish_tick()?;
        Ok(Self {
            debugger: Pump::new(vm),
            entry,
            source,
        })
    }
    pub fn begin(&mut self, view: &Json) -> Result<()> {
        let heap = self.debugger.heap_mut()?;
        let input = copy_view(heap, view, false)?;
        self.debugger.begin_closure(self.entry, &[input])?;
        Ok(())
    }
    /// Accept an already migrated editor buffer between completed ticks.
    /// The retained closure and all DAP identifiers stay on the same host.
    pub fn reload(&mut self, source: String) -> Result<hidl_debug::reload::Report> {
        let change = hidl_debug::reload::prepare(self.debugger.vm(), PATH, &source)?;
        let report = self.debugger.reload(change)?;
        self.source = source;
        Ok(report)
    }
    pub fn version(&self) -> Result<u32> {
        let vm = self.debugger.vm();
        let slot = vm.heap().closure(self.entry)?.function;
        let id = vm.program().dispatch(slot).ok_or("function removed")?;
        Ok(vm.program().entry(id).ok_or("missing function")?.version)
    }
    pub fn global(&self, name: &str) -> Result<Value> {
        let vm = self.debugger.vm();
        let (&id, _) = vm
            .program()
            .global_names()
            .iter()
            .find(|(_, (_, n))| n == name)
            .ok_or("unknown global")?;
        Ok(vm.global(id)?.clone())
    }
    /// Decode before collection. The original host translates names into its own flags.
    pub fn finish(&mut self) -> Result<Vec<String>> {
        let result = self.debugger.result().ok_or("no tick result")?;
        let mut buttons = vec![];
        flatten(self.debugger.vm().heap(), result, &mut buttons, &mut 128, 0)?;
        self.debugger.finish_tick()?;
        Ok(buttons)
    }
    /// Capture an owned checkpoint of this dummy host and its idle DAP session.
    pub fn checkpoint(&self) -> std::result::Result<DummyCheckpoint, Trap> {
        self.debugger.vm().heap().closure(self.entry)?;
        let debugger = self.debugger.checkpoint()?;
        Ok(DummyCheckpoint {
            debugger,
            entry: self.entry,
            source: self.source.clone(),
        })
    }
    /// Atomically replace this dummy host from a same-world checkpoint.
    pub fn restore(&mut self, checkpoint: &DummyCheckpoint) -> std::result::Result<(), Trap> {
        if !self.debugger.vm().same_world(checkpoint.debugger.vm()) {
            return Err(Trap::ForeignSnapshot);
        }
        let restored = checkpoint.restore()?;
        *self = restored;
        Ok(())
    }
}

/// Owned, in-memory checkpoint of a [`Dummy`] host at an idle tick boundary.
#[derive(Clone)]
pub struct DummyCheckpoint {
    debugger: PumpCheckpoint,
    entry: Handle<Closure>,
    source: String,
}

impl DummyCheckpoint {
    /// Construct an independent [`Dummy`] host on a fresh heap allocation branch.
    pub fn restore(&self) -> std::result::Result<Dummy, Trap> {
        let debugger = self.debugger.restore()?;
        debugger.vm().heap().closure(self.entry)?;
        Ok(Dummy {
            debugger,
            entry: self.entry,
            source: self.source.clone(),
        })
    }
    /// Canonical same-build bytes for replay comparison.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = b"HIDL-DUM\x01".to_vec();
        let dap = self.debugger.to_bytes();
        out.extend_from_slice(&(dap.len() as u64).to_le_bytes());
        out.extend_from_slice(&dap);
        hidl_runtime::vm::checkpoint::encode_value(&Value::Closure(self.entry), &mut out);
        out.extend_from_slice(&(self.source.len() as u64).to_le_bytes());
        out.extend_from_slice(self.source.as_bytes());
        out
    }
}

fn copy_view(heap: &mut Heap, view: &Json, opponent: bool) -> Result<Value> {
    let keys: &[&str] = if opponent {
        &[
            "health",
            "meter",
            "attacking",
            "recovering",
            "in_hitstun",
            "blocking",
            "grounded",
            "invulnerable",
            "move",
        ]
    } else {
        &[
            "tick",
            "distance",
            "dx",
            "dy",
            "in_range",
            "can_reach",
            "grounded",
            "facing_away",
            "in_control",
            "can_start_move",
            "health",
            "meter",
            "move",
            "them",
        ]
    };
    if view.as_object().is_none_or(|o| o.len() != keys.len()) {
        return Err("invalid view shape".into());
    }
    let h = heap.alloc_object()?;
    for &key in keys {
        let v = &view[key];
        let item = match key {
            "them" => copy_view(heap, v, true)?,
            "move" => Value::Text(
                v.as_str()
                    .filter(|s| s.len() <= 256)
                    .ok_or("invalid move")?
                    .into(),
            ),
            "tick" | "health" | "meter" => Value::Int(v.as_i64().ok_or("expected integer")?),
            "distance" | "dx" | "dy" => {
                let n = v.as_f64().ok_or("expected position")? as f32;
                if !n.is_finite() {
                    return Err("invalid position".into());
                }
                Value::F32(n)
            }
            _ => Value::Bool(v.as_bool().ok_or("expected boolean")?),
        };
        heap.set_field(h, key, item)?;
    }
    Ok(Value::Object(h))
}
fn flatten(
    heap: &Heap,
    v: &Value,
    out: &mut Vec<String>,
    remaining: &mut usize,
    depth: usize,
) -> Result<()> {
    if *remaining == 0 || depth > 16 {
        return Err("button list limit".into());
    }
    *remaining -= 1;
    match v {
        Value::Text(t) if t.as_str().len() <= 64 => out.push(t.as_str().into()),
        Value::List(h) => {
            for child in heap.list(*h)? {
                flatten(heap, child, out, remaining, depth + 1)?;
            }
        }
        Value::Null | Value::Bool(false) => (),
        _ => return Err("invalid button result".into()),
    }
    Ok(())
}
