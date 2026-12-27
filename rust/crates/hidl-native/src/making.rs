//! Constructors. What the compiler writes for a class puts one field after the
//! other into a new instance, by name and through a box, and one closure for
//! each method. Compiled code works out the values of the fields and hands all
//! of them to one helper, which makes the instance in the same order.
use crate::plan::Layouts;
use hidl_compiler::mir::{Block, Def, FnId, Function, Inst, InstData, Module, Op, Term, Type, Value};
use std::collections::{BTreeMap, BTreeSet};

/// One thing a constructor does to its new instance. `T` is a value of the
/// constructor, or how the helper finds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Part<T> {
    /// A cell for the methods, with the instance itself if there is no value.
    Cell(Option<T>),
    Field(u16, T),
    /// The method of this name with the cells it captures, by their number.
    Method(String, FnId, Vec<u32>),
}

/// A constructor that does nothing else but look at what it made, as one with
/// a rule does.
#[derive(Clone, Debug, PartialEq)]
pub struct Making {
    pub class: u32,
    pub instance: Value,
    pub parts: Vec<Part<Value>>,
    /// The instructions that are one: the one that makes the instance, and all
    /// that use it.
    within: BTreeSet<Inst>,
    /// Where they run, which is the last of them.
    pub last: Inst,
    /// Reads of a cell, with the value it was made with.
    pub reads: BTreeMap<Inst, Value>,
}
/// What the helper needs for a [`Making`].
pub type Recipe = (u32, Vec<Part<crate::plan::Operand>>);

impl Making {
    pub fn covers(&self, i: Inst) -> bool {
        self.within.contains(&i)
    }

    /// The values it puts into fields and cells.
    pub fn values(&self) -> impl Iterator<Item = Value> {
        self.parts.iter().filter_map(|part| match part {
            Part::Cell(v) => *v,
            Part::Field(_, v) => Some(*v),
            Part::Method(..) => None,
        })
    }

    pub fn of(mir: &Module, layouts: &Layouts, f: &Function) -> Option<Self> {
        let block = f.blocks.get(Block(0))?;
        let (&first, _) = block.insts.split_first()?;
        let instance = f.insts[first].result;
        let (Op::Object, Type::Class(class)) = (&f.insts[first].op, f.values[instance].ty) else {
            return None;
        };
        let gives_it = |term: &Term| !matches!(term, Term::Return(v) if *v != Some(instance));
        if !f.captures.is_empty() || !f.blocks.values().all(|block| block.end.as_ref().is_some_and(|end| gives_it(&end.term))) {
            return None;
        }
        let layout = &mir.classes[class as usize];
        // Without its boxes, which hold the same value.
        let inner = |mut v: Value| {
            while let Def::Inst(i) = f.values[v].def
                && f.insts[i].op == Op::Box
            {
                v = f.insts[i].args[0];
            }
            v
        };
        let name = |v: Value| match f.values[inner(v)].def {
            Def::Inst(i) => match &f.insts[i].op {
                Op::Str(name) => Some(name),
                _ => None,
            },
            Def::Param(..) => None,
        };
        let mut cells = vec![];
        let mut parts = vec![];
        let mut within = BTreeSet::from([first]);
        let mut reads = BTreeMap::new();
        // A class without anything is made where it is asked for.
        let mut last = first;
        // Closures that wait for being put into the instance.
        let mut closures: Vec<(Value, FnId, Vec<u32>)> = vec![];
        // What stands behind the instance once it has everything.
        let mut rest = &[][..];
        for (at, &i) in block.insts.iter().enumerate().skip(1) {
            let inst = &f.insts[i];
            let mine = |v: &Value| inner(*v) == instance;
            match &inst.op {
                Op::Box if mine(&inst.args[0]) => {}
                Op::Box if closures.iter().any(|c| c.0 == inst.args[0]) => {}
                Op::NewCell(_) => {
                    cells.push(inst.result);
                    let v = inst.args[0];
                    parts.push(Part::Cell((!mine(&v)).then_some(v)));
                }
                Op::ReadCell => {
                    let cell = cells.iter().position(|c| *c == inst.args[0])?;
                    let made = parts.iter().filter_map(|part| match part {
                        Part::Cell(v) => Some(*v),
                        _ => None,
                    });
                    // Nothing in here writes to a cell.
                    reads.insert(i, made.collect::<Vec<_>>()[cell]?);
                    continue;
                }
                Op::Closure(function) => {
                    let of = |v: &Value| cells.iter().position(|c| c == v).map(|at| at as u32);
                    let captures = inst.args.iter().map(of).collect::<Option<_>>()?;
                    closures.push((inst.result, *function, captures));
                }
                Op::Put if mine(&inst.args[0]) => {
                    let name = name(inst.args[1])?;
                    let v = inst.args[2];
                    let slot = layout.fields.iter().position(|(field, _)| field == name);
                    if let Some(slot) = slot {
                        let ty = layout.fields[slot].1;
                        if mine(&v) || ty != Type::Dynamic && ty != f.values[inner(v)].ty {
                            return None;
                        }
                        layouts.classes[class as usize].fields.get(slot)?;
                        parts.push(Part::Field(u16::try_from(slot).ok()?, v));
                    } else {
                        // Each closure is put away before the next is made.
                        let (closure, function, captures) = closures.pop()?;
                        if closure != inner(v) || !closures.is_empty() {
                            return None;
                        }
                        parts.push(Part::Method(name.clone(), function, captures));
                    }
                    last = i;
                }
                _ => {
                    if inst.args.iter().any(mine) || !pure(inst) {
                        rest = &block.insts[at..];
                        break;
                    }
                    continue;
                }
            }
            within.insert(i);
        }
        // It gets nothing more there, and only itself is known.
        let others = f.blocks.iter().filter(|&(at, _)| at != Block(0)).flat_map(|(_, block)| &block.insts);
        let is_hidden = |v: &Value| *v != instance && matches!(f.values[*v].def, Def::Inst(i) if within.contains(&i));
        let only_asks = rest.iter().chain(others).all(|&i| {
            let inst = &f.insts[i];
            let gets = matches!(inst.op, Op::Put | Op::StoreSlot { .. }) && inst.args.first().is_some_and(|&v| inner(v) == instance);
            !gets && !inst.args.iter().any(is_hidden)
        });
        let ends = f.blocks.values().filter_map(|block| block.end.as_ref());
        if !only_asks || ends.flat_map(|end| end.term.edges()).flat_map(|edge| &edge.args).any(is_hidden) {
            return None;
        }
        let used = |v: Value| cells.contains(&inner(v)) || inner(v) == instance;
        let out = Self {
            class,
            instance,
            parts,
            within,
            last,
            reads,
        };
        (closures.is_empty() && !out.values().any(used)).then_some(out)
    }
}

/// Whether an instruction only works out a value, or finds that it can't.
fn pure(inst: &InstData) -> bool {
    // All uses of a case without payload share one object.
    let shared = matches!(inst.op, Op::MakeVariantTag { .. }) && inst.args.is_empty();
    shared
        || matches!(
            inst.op,
            Op::Int(_)
                | Op::Bool(_)
                | Op::F32(_)
                | Op::F64(_)
                | Op::Null
                | Op::Str(_)
                | Op::Function(_)
                | Op::Core
                | Op::Box
                | Op::Literal(..)
                | Op::Copy
                | Op::Load(_)
                | Op::Guard
                | Op::GuardType(_)
                | Op::CastNum
                | Op::Widen
                | Op::Not
                | Op::Neg
                | Op::Binary(_)
                | Op::Vec2
                | Op::Vec3
                | Op::Vec4
                | Op::Vector
                | Op::VecLane(_)
                | Op::Quat
                | Op::Mat4
                | Op::Spatial(_)
        )
}
