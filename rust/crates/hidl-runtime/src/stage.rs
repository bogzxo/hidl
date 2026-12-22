//! Closed-world implementation of the compiler's evaluation boundary.
use crate::{
    Heap, Trap, Value as V, Vm,
    bindings::{self, Export},
    vm::{Limits, Reason},
};
use hidl_compiler::{
    Evaluator, Profile, Program,
    mir::{Source, Type},
    stage::{Budget, Cost, Data, Error, Outcome},
};

#[derive(Default)]
pub struct VmEvaluator {
    library: Vec<Export>,
}
impl VmEvaluator {
    /// An embedding compiler may supply a trusted pure library. This never
    /// imports an application's bindings or effects from another VM.
    pub fn with_library(exports: impl IntoIterator<Item = Export>) -> Self {
        Self {
            library: exports.into_iter().collect(),
        }
    }
}
fn fail(_: &mut Heap, args: &[V]) -> bindings::Result<V> {
    match &args[0] {
        V::Text(t) => Err(bindings::Error::Compile(t.as_str().into())),
        _ => Err(bindings::Error::Argument(0)),
    }
}
impl Evaluator for VmEvaluator {
    fn evaluate(&mut self, program: Program, limits: Budget) -> Result<Outcome, Error> {
        let mut error = Error {
            code: "C002",
            path: "query.hor".into(),
            span: Default::default(),
            message: format!("staged budget {limits:?}"),
            trace: vec![],
            steps: 0,
        };
        if program.profile() != Profile::Debug || program.error().is_some() {
            error.code = "C001";
            error.message = "only verified debug queries are permitted".into();
            return Err(error);
        }
        let id = program
            .lookup("query.hor", "__hidl_query")
            .ok_or_else(|| error.clone())?;
        let unit = program.entry(id).unwrap().result == Type::Unit;
        let mut vm = Vm::with_limits(
            program,
            Limits {
                depth: limits.depth,
                steps: limits.steps,
                registers: limits.bytes / size_of::<V>(),
                heap_bytes: limits.bytes,
            },
        )
        .map_err(|_| error.clone())?;
        let mut exports = self.library.clone();
        exports.push(Export::allocating(
            "core.stage.fail",
            &[("message", "text")],
            "unit",
            fail,
        ));
        if let Err(e) = vm.install_core(&exports) {
            if !matches!(e, bindings::Error::Heap(_)) {
                error.code = "C001";
                error.message = "invalid staged library".into()
            }
            return Err(error);
        }
        vm.staged_bytes = Some(0);
        let result = vm.call(id, &[]);
        error.steps = vm.steps();
        if let Some(f) = vm.fault() {
            error.span = f.site.span;
            error.path = vm.program().mir().files[Source(f.site.file as u32)]
                .path
                .clone();
            error.trace = f
                .trace
                .iter()
                .map(|frame| vm.program().entry(frame.function).unwrap().name.clone())
                .collect();
            match &f.reason {
                Reason::Steps(_)
                | Reason::Depth(_)
                | Reason::Heap
                | Reason::Registers
                | Reason::Host {
                    error: bindings::Error::Heap(Trap::HeapLimit),
                    ..
                } => {}
                Reason::Host {
                    error: bindings::Error::Compile(s),
                    ..
                } => {
                    error.code = "C004";
                    error.message = s.clone()
                }
                reason => {
                    error.code = "C004";
                    error.message = format!("{} {reason:?}", reason.code())
                }
            }
            return Err(error);
        }
        let value = result.map_err(|e| {
            error.code = "C001";
            error.message = format!("forbidden staged operation: {e}");
            error.clone()
        })?;
        let mut cost = Cost {
            steps: vm.steps(),
            bytes: vm.staged_bytes.unwrap_or_default().max(vm.stage_usage()),
            nodes: 0,
        };
        let value = if unit {
            Data::Unit
        } else {
            freeze(vm.heap(), &value, limits, &mut cost, &mut vec![]).map_err(|message| {
                if message != "budget" {
                    error.code = "C003";
                    error.message = message.into()
                }
                error
            })?
        };
        Ok(Outcome { value, cost })
    }
}
fn freeze(
    heap: &Heap,
    v: &V,
    limit: Budget,
    cost: &mut Cost,
    path: &mut Vec<V>,
) -> Result<Data, &'static str> {
    cost.nodes += 1;
    cost.bytes = cost.bytes.saturating_add(size_of::<Data>() + v.extra());
    if path.len() > limit.depth.min(48) || cost.nodes > limit.nodes || cost.bytes > limit.bytes {
        return Err("budget");
    }
    if path.contains(v) {
        return Err("cyclic staged value");
    }
    path.push(v.clone());
    let out = match v {
        V::Int(n) => Data::Int(*n),
        V::F32(n) if n.is_finite() => Data::F32(n.to_bits()),
        V::F64(n) if n.is_finite() => Data::F64(n.to_bits()),
        V::Text(s) => Data::Text(s.to_string()),
        V::Bool(b) => Data::Bool(*b),
        V::Null => Data::Null,
        V::List(h) | V::Tuple(h) => {
            let mut values = vec![];
            for child in heap.list(*h).map_err(|_| "stale list")? {
                values.push(freeze(heap, child, limit, cost, path)?)
            }
            if matches!(v, V::List(_)) {
                Data::List(values)
            } else {
                Data::Tuple(values)
            }
        }
        V::Map(_) | V::Object(_) => {
            let fields = match v {
                V::Map(h) => heap.map(*h),
                V::Object(h) => heap.object(*h),
                _ => unreachable!(),
            }
            .map_err(|_| "stale object")?;
            let mut items = vec![];
            for (k, v) in fields.iter() {
                let key = k.as_str();
                if !key.starts_with(|c: char| c == '_' || c.is_alphabetic())
                    || !key.chars().all(|c| c == '_' || c.is_alphanumeric())
                {
                    return Err("invalid data key");
                }
                cost.bytes = cost.bytes.saturating_add(key.len());
                items.push((key.to_string(), freeze(heap, v, limit, cost, path)?))
            }
            Data::Object(items)
        }
        _ => return Err("non-serializable compile-time value"),
    };
    path.pop();
    Ok(out)
}
