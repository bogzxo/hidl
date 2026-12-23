//! Functions that only read a field of their instance, or an entry of a map in
//! one with something to give when there is none.
//!
//! What a game asks its host in every tick is like that: `input.axis("move_x")`
//! is `this.axes[action] ?? 0.0`. A call through [`crate::routes`] that finds
//! such a function reads the value itself, without a frame.
use crate::plan::{Layouts, Ty};
use hidl_compiler::mir::{Block, Function, Op, Term, Type as MirType, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Getter {
    /// Which captured cell has the instance.
    pub cell: usize,
    pub class: u32,
    pub slot: u16,
    /// The type of the map, if the only parameter is the name of an entry.
    pub map: Option<MirType>,
    pub ty: Ty,
    /// The word of what a missing entry gives, unless that is null.
    pub missing: Option<u64>,
    /// Steps of the function with the entry there and without.
    pub steps: [u64; 2],
    /// The blocks it goes through for that.
    pub blocks: [Vec<u32>; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Known {
    This {
        cell: usize,
        class: u32,
    },
    Param,
    Field {
        cell: usize,
        class: u32,
        slot: u16,
        ty: MirType,
    },
    Entry {
        cell: usize,
        class: u32,
        slot: u16,
        map: MirType,
        ty: Ty,
    },
    Null,
    Flag(bool),
    Const(Ty, u64),
}

/// More would be no small function.
const MOST: u64 = 24;

pub fn getter(layouts: &Layouts, f: &Function) -> Option<Getter> {
    if f.params.len() > 1 || f.captures.is_empty() {
        return None;
    }
    let (found, there, way) = follow(layouts, f, false)?;
    let mut out = match found {
        Known::Field {
            cell,
            class,
            slot,
            ty,
        } if f.params.is_empty() => {
            let ty = layouts.ty(ty).filter(|ty| ty.plain())?;
            return Some(Getter {
                cell,
                class,
                slot,
                map: None,
                ty,
                missing: None,
                steps: [there; 2],
                blocks: [way.clone(), way],
            });
        }
        Known::Entry {
            cell,
            class,
            slot,
            map,
            ty,
        } => Getter {
            cell,
            class,
            slot,
            map: Some(map),
            ty,
            missing: None,
            steps: [there, 0],
            blocks: [way, Vec::new()],
        },
        _ => return None,
    };
    let (found, steps, way) = follow(layouts, f, true)?;
    (out.steps[1], out.blocks[1]) = (steps, way);
    match found {
        Known::Null => {}
        Known::Const(ty, word) if ty == out.ty => out.missing = Some(word),
        _ => return None,
    }
    Some(out)
}

/// What the function returns, after how many steps and through which blocks, if
/// it does nothing on the way that this knows not of. `missing` is whether the map has no such entry.
fn follow(layouts: &Layouts, f: &Function, missing: bool) -> Option<(Known, u64, Vec<u32>)> {
    let mut known: Vec<Option<Known>> = vec![None; f.values.len()];
    let mut block = Block(0);
    let mut steps = 0;
    let mut way = Vec::new();
    for (i, &v) in f.blocks[block].params.iter().enumerate() {
        known[v.0 as usize] = (i < f.params.len()).then_some(Known::Param);
    }
    let cell = |v: Value| {
        let at = f.blocks[Block(0)].params.iter().position(|&p| p == v)?;
        at.checked_sub(f.params.len())
    };
    loop {
        let data = &f.blocks[block];
        way.push(block.0);
        for &i in &data.insts {
            steps += 1;
            if steps > MOST {
                return None;
            }
            let inst = &f.insts[i];
            let arg = |i: usize| known[inst.args[i].0 as usize];
            let now = match &inst.op {
                Op::ReadCell => match f.values[inst.result].ty {
                    MirType::Class(class) => Known::This {
                        cell: cell(inst.args[0])?,
                        class,
                    },
                    _ => return None,
                },
                Op::LoadSlot { class_id, slot } => match arg(0)? {
                    Known::This { cell, class } if class == *class_id => Known::Field {
                        cell,
                        class,
                        slot: *slot,
                        ty: f.values[inst.result].ty,
                    },
                    _ => return None,
                },
                Op::Box | Op::Literal(..) | Op::Copy | Op::GuardType(MirType::Dynamic) => arg(0)?,
                Op::GuardType(ty) => match (arg(0)?, layouts.ty(*ty)?) {
                    (known @ (Known::Entry { ty, .. } | Known::Const(ty, _)), want)
                        if ty == want =>
                    {
                        known
                    }
                    _ => return None,
                },
                Op::Index => match (arg(0)?, arg(1)?) {
                    (
                        Known::Field {
                            cell,
                            class,
                            slot,
                            ty: map @ MirType::Map(el),
                        },
                        Known::Param,
                    ) => {
                        let ty = layouts.ty(el.ty()).filter(|ty| ty.plain())?;
                        match missing {
                            true => Known::Null,
                            false => Known::Entry {
                                cell,
                                class,
                                slot,
                                map,
                                ty,
                            },
                        }
                    }
                    _ => return None,
                },
                Op::IsNull => match arg(0)? {
                    Known::Null => Known::Flag(true),
                    Known::Entry { .. } => Known::Flag(false),
                    _ => return None,
                },
                Op::Null => Known::Null,
                Op::Bool(b) => Known::Const(Ty::Bool, u64::from(*b)),
                Op::Int(n) => Known::Const(Ty::Int, *n as u64),
                Op::F32(bits) => Known::Const(Ty::F32, u64::from(*bits)),
                Op::F64(bits) => Known::Const(Ty::F64, *bits),
                // `?? 0.0` for a smaller number.
                Op::CastNum => match (arg(0)?, layouts.ty(f.values[inst.result].ty)?) {
                    (Known::Const(from, word), to) if from == to => Known::Const(to, word),
                    (Known::Const(Ty::F64, word), Ty::F32) => {
                        let x = f64::from_bits(word) as f32;
                        if x.is_nan() {
                            return None;
                        }
                        Known::Const(Ty::F32, u64::from(x.to_bits()))
                    }
                    _ => return None,
                },
                _ => return None,
            };
            known[inst.result.0 as usize] = Some(now);
        }
        steps += 1;
        let edge = match &data.end.as_ref()?.term {
            Term::Return(Some(v)) => return Some((known[v.0 as usize]?, steps, way)),
            Term::Jump(edge) => edge,
            Term::Branch(v, [then, other]) => match known[v.0 as usize]? {
                Known::Flag(true) => then,
                Known::Flag(false) => other,
                _ => return None,
            },
            _ => return None,
        };
        // Going round would be a loop, which ends at the most steps.
        let given: Vec<_> = edge.args.iter().map(|a| known[a.0 as usize]).collect();
        for (&param, now) in f.blocks[edge.target].params.iter().zip(given) {
            known[param.0 as usize] = now;
        }
        block = edge.target;
        if steps > MOST {
            return None;
        }
    }
}
