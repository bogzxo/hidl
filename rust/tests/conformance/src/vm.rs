//! Input and observation contract shared with subsequent tiers.
use crate::fixtures::Case;
use hidl_compiler::{
    Resolution, Site,
    mir::{self, Binary, Effects, FnId, Global, Op, Type},
};
use hidl_runtime::{
    Trap, Value, Vm,
    vm::{Limits, Reason, Status},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scalar {
    Int(i64),
    Bool(bool),
    F32(u32),
    F64(u64),
    Text(String),
    Version([u32; 3]),
    Sequence(Vec<String>),
    /// A dimensioned scalar rendered as `<magnitude><unit>`, e.g. `3fr`.
    Measure(String),
}

fn scalar(s: &str) -> (Type, Scalar) {
    let (kind, value) = s.split_once(':').unwrap();
    match kind {
        "int" => (Type::Int, Scalar::Int(value.parse().unwrap())),
        "bool" => (Type::Bool, Scalar::Bool(value.parse().unwrap())),
        "float" if value == "NaN" => (Type::F64, Scalar::F64(0x7ff8_0000_0000_0000)),
        "float" => (
            Type::F64,
            Scalar::F64(value.parse::<f64>().unwrap().to_bits()),
        ),
        "f32" => (
            Type::F32,
            Scalar::F32(value.parse::<f32>().unwrap().to_bits()),
        ),
        "text" => (Type::Str, Scalar::Text(value.to_owned())),
        "version" => (
            Type::Version,
            Scalar::Version(
                value
                    .split('.')
                    .map(|s| s.parse::<u32>().unwrap())
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap(),
            ),
        ),
        "frames" => (
            Type::Measure(hidl_compiler::types::Unit::Frames),
            Scalar::Measure(format!("{value}fr")),
        ),
        "deg" => (
            Type::Measure(hidl_compiler::types::Unit::Deg),
            Scalar::Measure(format!("{value}deg")),
        ),
        "sequence" => (
            Type::List(mir::Element::Text),
            Scalar::Sequence(value.split(',').map(str::to_owned).collect()),
        ),
        _ => panic!("requires a later observation adapter: {kind}"),
    }
}

/// After the initializers, run these in order on the same instance.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Read(Global),
    Call(FnId, Vec<i64>),
    CallText(FnId, String),
    CallNull(FnId),
    CallList(FnId, Vec<i64>),
    Field(Global, Option<usize>, String),
}

pub use hidl_compiler::Profile;
pub const PROFILES: [Profile; 3] = [Profile::Debug, Profile::Dev, Profile::Release];

#[derive(Debug, PartialEq, Eq)]
pub enum Disposition {
    PausedAtInstructionWithLiveState,
    PausedAtTickWithOriginalTrace,
    HostUnwoundToNull { logged_line: usize },
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Detail {
    Operands(i64, i64),
    Boundary { expected: Type, actual: Type },
    Member(String),
    Bounds { index: usize, length: usize },
    Depth { limit: usize, consumed: usize },
    /// What a rule or an `assert` says that isn't so.
    Said(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Values(Vec<Scalar>),
    Fault {
        code: String,
        site: Site,
        detail: Detail,
        disposition: Disposition,
    },
}

#[derive(Debug)]
pub struct Plan {
    pub id: String,
    pub context: String,
    pub module: mir::Module,
    pub depth_limit: usize,
    pub actions: Vec<Action>,
    expected: Expected,
}
#[derive(Debug)]
enum Expected {
    Values(Vec<Scalar>),
    Fault(String, Site, Detail),
}

impl Plan {
    /// Supply observations from a fresh execution, including the actual host behavior.
    pub fn check(&self, profile: Profile, actual: &Outcome) -> Result<(), String> {
        let wanted = match &self.expected {
            Expected::Values(values) => Outcome::Values(values.clone()),
            Expected::Fault(code, site, detail) => {
                let text = &self.module.files[mir::Source(site.file as u32)].text;
                let disposition = match profile {
                    Profile::Debug => Disposition::PausedAtInstructionWithLiveState,
                    Profile::Dev => Disposition::PausedAtTickWithOriginalTrace,
                    Profile::Release => Disposition::HostUnwoundToNull {
                        logged_line: 1 + text[..site.span.start].matches('\n').count(),
                    },
                };
                Outcome::Fault {
                    code: code.clone(),
                    site: *site,
                    detail: detail.clone(),
                    disposition,
                }
            }
        };
        if actual == &wanted {
            Ok(())
        } else {
            Err(format!(
                "{} {profile:?}: expected {wanted:?}, observed {actual:?}",
                self.id
            ))
        }
    }
}

fn action(
    module: &mir::Module,
    res: &Resolution<'_>,
    file: usize,
    selector: &str,
) -> (Type, Action) {
    let source = mir::Source(file as u32);
    if let Some((var, key)) = selector.split_once('.') {
        let (var, index) = if let Some((name, i)) = var.split_once('[') {
            (name, Some(i.strip_suffix(']').unwrap().parse().unwrap()))
        } else {
            (var, None)
        };
        let (_, Action::Read(g)) = action(module, res, file, var) else {
            panic!("expected global")
        };
        return (Type::Dynamic, Action::Field(g, index, key.into()));
    }
    if let Some((name, params)) = selector.split_once('(') {
        let params = params.strip_suffix(')').unwrap();
        let single = |f: &dyn Fn(FnId) -> Action| {
            let (id, f_) = module
                .functions
                .iter()
                .find(|(_, f)| f.source == source && f.parent.is_none() && f.name == name)
                .unwrap();
            (f_.result, f(id))
        };
        if params == "null" {
            return single(&Action::CallNull);
        }
        if let Some(text) = params.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
            return single(&|id| Action::CallText(id, text.to_owned()));
        }
        let list = params.starts_with('[');
        let params = if list {
            params.strip_prefix('[').unwrap().strip_suffix(']').unwrap()
        } else {
            params
        };
        let args: Vec<i64> = if params.is_empty() {
            vec![]
        } else {
            params.split(',').map(|s| s.parse().unwrap()).collect()
        };
        let (id, f) = module
            .functions
            .iter()
            .find(|(_, f)| f.source == source && f.parent.is_none() && f.name == name)
            .unwrap();
        if list {
            assert!(
                f.params == [Type::List(mir::Element::Int)]
                    || args.is_empty() && f.params == [Type::List(mir::Element::Text)]
            );
            return (f.result, Action::CallList(id, args));
        }
        assert_eq!(f.params, vec![Type::Int; args.len()], "{selector}");
        return (f.result, Action::Call(id, args));
    }
    let binding = res.frames[file]
        .slots
        .iter()
        .find(|b| b.name == selector)
        .unwrap_or_else(|| panic!("missing global {selector}"));
    let span = res.files[file].ast.nodes[binding.node].span;
    let init = module
        .initializers
        .iter()
        .map(|&id| &module.functions[id])
        .find(|f| f.source == source)
        .unwrap();
    let g = init
        .insts
        .values()
        .find_map(|i| match i.op {
            Op::Init(g) if i.span == span || i.span == binding.site.span => Some(g),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing initializer for {selector} at {span:?}"));
    (module.globals[g].ty, Action::Read(g))
}

pub(crate) fn plan(
    case: &Case<'_>,
    module: mir::Module,
    res: &Resolution<'_>,
    file: usize,
) -> Plan {
    let depth_limit = case.fact("depth").map_or(256, |s| s.parse().unwrap());
    let mut actions = vec![];
    let expected = if case.phase == "trap" {
        match case.fact("entry").unwrap() {
            "init" => {}
            entry => {
                let (name, arg) = entry.split_once('(').unwrap();
                let id = module
                    .functions
                    .iter()
                    .find(|(_, f)| f.source.0 as usize == file && f.name == name)
                    .unwrap()
                    .0;
                actions.push(Action::CallText(
                    id,
                    arg.strip_suffix(')').unwrap().trim_matches('"').into(),
                ));
            }
        }
        let site = Site {
            file,
            span: case.span.unwrap(),
        };
        let detail = match case.code {
            "V001" => {
                let (a, b) = case.fact("operands").unwrap().split_once(',').unwrap();
                Detail::Operands(a.parse().unwrap(), b.parse().unwrap())
            }
            "V002" if let Some(says) = case.fact("says") => Detail::Said(says.into()),
            "V002" => {
                let ty = |fact| match case.fact(fact) {
                    Some("int") => Type::Int,
                    Some("null") => Type::Null,
                    Some("f32") => Type::F32,
                    Some("float") => Type::F64,
                    Some("text") => Type::Str,
                    other => panic!("{}: unknown type {other:?}", case.id),
                };
                Detail::Boundary {
                    expected: ty("expected"),
                    actual: ty("actual"),
                }
            }
            "V003" => Detail::Bounds {
                index: case.fact("index").unwrap().parse().unwrap(),
                length: case.fact("length").unwrap().parse().unwrap(),
            },
            "V004" => Detail::Member(case.fact("member").unwrap().into()),
            "V006" => Detail::Depth {
                limit: depth_limit,
                consumed: depth_limit,
            },
            "V011" | "V012" | "V013" => {
                let [says, left, right] = ["says", "left", "right"].map(|fact| case.fact(fact).unwrap());
                Detail::Said(format!("{says}\n  left:  {left}\n  right: {right}"))
            }
            _ => panic!("unsupported trap {}", case.code),
        };
        let found = module
            .functions
            .values()
            .filter(|f| f.source.0 as usize == file)
            .flat_map(|f| f.insts.values())
            .any(|i| {
                i.span == site.span
                    && i.effects.contains(Effects::TRAP)
                    && matches!(
                        (case.code, &i.op),
                        ("V001", Op::Binary(Binary::Div | Binary::Rem))
                            | (
                                "V002",
                                Op::Guard | Op::GuardType(_) | Op::CastNum | Op::CallDyn | Op::Put
                            )
                            | ("V003", Op::Index | Op::IndexFromEnd | Op::ListGet { .. })
                            | ("V004", Op::Member(_) | Op::In)
                            // What a function requires is a matter of the line that calls it.
                            | ("V006" | "V012", Op::Call)
                            | ("V011" | "V013", Op::Throw)
                    )
            });
        let ends = module.functions.values().filter(|f| f.source.0 as usize == file).flat_map(|f| f.blocks.values());
        let refuses = |end: &mir::Terminator| end.span == site.span && matches!(end.term, mir::Term::Trap(mir::TrapKind::Said(_)));
        let found = found || case.code == "V002" && ends.filter_map(|block| block.end.as_ref()).any(refuses);
        assert!(found, "{}: no trapping instruction at {site:?}", case.id);
        Expected::Fault(case.code.to_owned(), site, detail)
    } else {
        assert_eq!(case.phase, "pass");
        let mut values = vec![];
        for (selector, goal) in &case.facts {
            let (ty, action) = action(&module, res, file, selector);
            let (want, value) = scalar(goal);
            assert!(
                ty == want
                    || ty == Type::Dynamic
                    || matches!(ty, Type::Tuple | Type::List(_)) && matches!(value, Scalar::Sequence(_)),
                "{} {selector}: {ty:?} vs {want:?}",
                case.id
            );
            actions.push(action);
            values.push(value);
        }
        Expected::Values(values)
    };
    Plan {
        id: case.id.into(),
        context: case.context.into(),
        module,
        depth_limit,
        actions,
        expected,
    }
}

#[derive(Debug)]
pub struct Run {
    pub id: String,
    pub profile: Profile,
    pub steps: u64,
    pub outcome: Outcome,
    pub trace: Vec<hidl_runtime::vm::Frame>,
    pub logs: Vec<String>,
}
impl Plan {
    pub fn execute(&self, profile: Profile) -> Run {
        let program = hidl_compiler::emit(self.module.clone(), profile).unwrap();
        let mut vm = Vm::with_limits(
            program,
            Limits {
                depth: self.depth_limit,
                ..Limits::default()
            },
        )
        .unwrap();
        vm.bindings_mut().install_math().unwrap();
        let mut result = vm.initialize();
        let mut values = vec![];
        for action in &self.actions {
            if vm.fault().is_some() {
                break;
            }
            result = match action {
                Action::Read(g) => vm.global(*g).cloned(),
                Action::Field(g, index, k) => {
                    let mut value = vm.global(*g).unwrap();
                    if let Some(index) = index {
                        let Value::List(l) = value else {
                            panic!("list expected")
                        };
                        value = &vm.heap().list(*l).unwrap()[*index];
                    }
                    match value {
                        Value::Object(h) => {
                            Ok(vm.heap().object(*h).unwrap().get(k).unwrap().clone())
                        }
                        Value::List(l) if k == "length" => {
                            Ok(Value::Int(vm.heap().list(*l).unwrap().len() as i64))
                        }
                        _ => panic!("unsupported field {k}"),
                    }
                }
                Action::CallList(f, items) => {
                    let h = vm
                        .heap_mut()
                        .list_from(items.iter().copied().map(Value::Int).collect())
                        .unwrap();
                    vm.call(*f, &[Value::List(h)])
                }
                Action::Call(f, args) => vm.call(
                    *f,
                    &args.iter().copied().map(Value::Int).collect::<Vec<_>>(),
                ),
                Action::CallText(f, x) => vm.call(*f, &[Value::Text(x.as_str().into())]),
                Action::CallNull(f) => vm.call(*f, &[Value::Null]),
            };
            if vm.fault().is_some() {
                break;
            }
            values.push(match result.as_ref().unwrap() {
                Value::Int(v) => Scalar::Int(*v),
                Value::F32(v) => Scalar::F32(v.to_bits()),
                Value::F64(v) => Scalar::F64(v.to_bits()),
                Value::Bool(v) => Scalar::Bool(*v),
                Value::Text(t) => Scalar::Text(t.as_str().into()),
                Value::Version(v) => Scalar::Version(*v),
                v @ (Value::Frames(_) | Value::Degrees(_)) => Scalar::Measure(v.measure_text().unwrap()),
                Value::Tuple(h) => Scalar::Sequence(
                    vm.heap()
                        .list(*h)
                        .unwrap()
                        .iter()
                        .map(|v| v.measure_text().expect("expected a dimensioned scalar"))
                        .collect(),
                ),
                Value::List(h) => Scalar::Sequence(
                    vm.heap()
                        .list(*h)
                        .unwrap()
                        .iter()
                        .map(|v| match v {
                            Value::Text(t) => t.as_str().to_string(),
                            Value::Int(n) => n.to_string(),
                            Value::Bool(is_so) => is_so.to_string(),
                            _ => panic!("expected text, whole numbers, true or false"),
                        })
                        .collect(),
                ),
                v => panic!("{}: unexpected {v:?}", self.id),
            });
        }
        let steps = vm.steps();
        let mut trace = vec![];
        let outcome = if let Some(f) = vm.fault().cloned() {
            trace = f.trace.clone();
            // What a function requires is a matter of the one that called it.
            let above = usize::from(f.reason.code() == "V012");
            let top = &trace[trace.len() - 1 - above];
            assert_eq!(
                vm.program().entry(top.function).unwrap().debug_info[top.pc as usize],
                f.site
            );
            let disposition = match vm.status() {
                Status::Paused => {
                    assert_eq!(result, Err(Trap::Fault));
                    assert_eq!(vm.frames(), trace);
                    for i in 0..trace.len() {
                        for reg in vm.registers(i).unwrap() {
                            vm.heap().validate_graph(reg).unwrap();
                        }
                    }
                    Disposition::PausedAtInstructionWithLiveState
                }
                Status::PendingTick => {
                    assert_eq!(result, Ok(Value::Null));
                    assert_eq!(vm.finish_tick(), Err(Trap::Fault));
                    assert_eq!(vm.status(), Status::Paused);
                    assert_eq!(vm.fault(), Some(&f));
                    assert_eq!(vm.frames(), trace);
                    Disposition::PausedAtTickWithOriginalTrace
                }
                Status::Ready => {
                    assert_eq!(result, Ok(Value::Null));
                    assert!(vm.frames().is_empty());
                    let [log] = vm.logs() else {
                        panic!("missing or repeated log")
                    };
                    let (prefix, code) = log.rsplit_once(": ").unwrap();
                    assert_eq!(code, f.reason.code());
                    let (path, line) = prefix.rsplit_once(':').unwrap();
                    assert_eq!(
                        path,
                        self.module.files[mir::Source(f.site.file as u32)].path
                    );
                    Disposition::HostUnwoundToNull {
                        logged_line: line.parse().unwrap(),
                    }
                }
            };
            let code = f.reason.code().into();
            let detail = match f.reason {
                Reason::Zero(a, b) => Detail::Operands(a, b),
                Reason::Boundary { expected, actual }
                | Reason::Field {
                    expected, actual, ..
                } => Detail::Boundary { expected, actual },
                Reason::Bounds { index, length } => Detail::Bounds {
                    index: index.try_into().unwrap(),
                    length,
                },
                Reason::Member(name) | Reason::Missing { name, .. } => Detail::Member(name),
                Reason::Depth(limit) => Detail::Depth {
                    limit,
                    consumed: trace.len(),
                },
                Reason::Thrown(failure) => Detail::Said(failure.message),
                Reason::Unfit(says) => Detail::Said(says),
                other => panic!("{} unexpected fault {other:?}", self.id),
            };
            Outcome::Fault {
                code,
                site: f.site,
                detail,
                disposition,
            }
        } else {
            result.unwrap();
            assert!(vm.frames().is_empty() && vm.logs().is_empty());
            Outcome::Values(values)
        };
        self.check(profile, &outcome).unwrap();
        Run {
            id: self.id.clone(),
            profile,
            steps,
            outcome,
            trace,
            logs: vm.take_logs(),
        }
    }
}
