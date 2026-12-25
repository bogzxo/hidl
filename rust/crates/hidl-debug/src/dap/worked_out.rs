//! Members that are worked out when somebody reads them, `line: text => $"{name} {price}";`, among the parts of a value.
//!
//! Each is read on a machine set aside, as a watch is, so nothing in the script notices.
use super::{watch::Answer, *};
use hidl_runtime::{Closure, Handle, vm::Limits};
use std::collections::BTreeSet;

/// One that takes longer than this many instructions shows no value.
const STEPS: u64 = 200_000;
/// How many of one value are read.
const MOST: usize = 32;

/// How a member is read.
#[derive(Clone, Copy)]
enum Read {
    /// An object of a class has a function for each.
    Closure(Handle<Closure>),
    /// The function of a struct gets the value.
    Function(FnId),
}

/// The functions of a program that are read like fields.
#[derive(Default)]
pub(super) struct Known {
    of: Option<Arc<Program>>,
    functions: BTreeSet<FnId>,
}
impl Known {
    fn of(&mut self, program: &Arc<Program>) -> &BTreeSet<FnId> {
        if self.of.as_ref().is_none_or(|of| !Arc::ptr_eq(of, program)) {
            self.functions = functions(program);
            self.of = Some(program.clone());
        }
        &self.functions
    }
}
fn functions(program: &Program) -> BTreeSet<FnId> {
    let mir = program.mir();
    let mut places = BTreeSet::new();
    for (source, file) in mir.files.iter() {
        // Most files have none, and need not be read then.
        if !file.text.contains("=>") {
            continue;
        }
        let parsed = hidl_syntax::parse(&file.text, Default::default());
        let nodes = parsed.ast.nodes.iter();
        let computed = nodes.filter(|node| node.is_computed(parsed.ast.source()));
        places.extend(computed.map(|node| (source, node.span.start, node.span.end)));
    }
    let known = mir.functions.iter();
    known
        .filter(|(_, f)| places.contains(&(f.source, f.span.start, f.span.end)))
        .map(|(id, _)| id)
        .collect()
}

impl Stops {
    /// The members of a value that are worked out, by name, and how each is read.
    fn worked_out(&self, vm: &Vm, value: &V) -> BTreeMap<String, Read> {
        let mut found = BTreeMap::new();
        let V::Object(object) = value else {
            return found;
        };
        let Ok(fields) = vm.heap().object(*object) else {
            return found;
        };
        let program = vm.newest_program();
        let mut known = self.worked_out.borrow_mut();
        let known = known.of(program);
        if known.is_empty() {
            return found;
        }
        let functions = &program.mir().functions;
        if let Some(shape) = fields.shape() {
            for &id in known {
                let f = &functions[id];
                let path = &program.mir().files[f.source].path;
                if let Some((of, name)) = f.name.rsplit_once('.')
                    && shape
                        .strip_prefix(path.as_str())
                        .and_then(|rest| rest.strip_prefix("::"))
                        == Some(of)
                {
                    found.insert(name.to_owned(), Read::Function(id));
                }
            }
            return found;
        }
        for (name, field) in fields.iter() {
            // One with a `$` is what a class above replaced, and `base.area` reads it.
            if !name.as_str().starts_with('$')
                && let V::Closure(closure) = field
                && let Ok(function) = vm.heap().closure(*closure)
                && program
                    .dispatch(function.function)
                    .is_some_and(|id| known.contains(&id))
            {
                found.insert(name.as_str().to_owned(), Read::Closure(*closure));
            }
        }
        found
    }
    /// Whether `name` of this value is worked out and so can't be set.
    pub(super) fn is_worked_out(&self, vm: &Vm, value: &V, name: &str) -> bool {
        self.worked_out(vm, value).contains_key(name)
    }
    /// What the members of a value are that are worked out, or why there is nothing.
    pub(super) fn work_out(&self, vm: &Vm, value: &V) -> Vec<(String, Result<Answer>)> {
        let members = self.worked_out(vm, value).into_iter().take(MOST);
        members
            .map(|(name, read)| (name, work_out(vm, value, read)))
            .collect()
    }
}

fn work_out(vm: &Vm, value: &V, read: Read) -> Result<Answer> {
    let broken = |trap: Trap| trap.to_string();
    let limits = Limits {
        steps: STEPS,
        ..Limits::default()
    };
    let mut aside = vm.aside(limits).map_err(broken)?;
    let read = match read {
        Read::Closure(closure) => aside.call_closure(closure, &[]),
        Read::Function(id) => aside.call(id, std::slice::from_ref(value)),
    };
    if let Some(fault) = aside.fault() {
        return Err(crate::describe_reason(&fault.reason));
    }
    let value = read.map_err(broken)?;
    Ok(Answer {
        value,
        of: Some(std::rc::Rc::new(aside)),
    })
}
