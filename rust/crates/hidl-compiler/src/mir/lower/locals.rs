//! Which value every variable has at the start of every block, for a debugger.
//! The answer is the same whatever way the program came there, so a frame can
//! be read at any place without having watched it run.
use super::*;
use crate::bytecode::Local;

/// Different values reach this block, and nothing brings them together yet.
const MIXED: u32 = u32::MAX;

/// Give every variable one value at the start of every block where it exists.
/// `own` are the parameters lowering made for variables, `vars` which variable
/// belongs to a name, and `changes` who gets which value after how many
/// instructions of a block. Where the ways to a block bring different values
/// and nothing reads the variable later, the block gets a parameter for it.
pub(super) fn settle(
    f: &mut Function,
    own: &BTreeMap<Value, Var>,
    vars: impl Fn(Slot) -> Option<Var>,
    changes: &[((Block, usize), &[Local])],
) -> Vec<(Block, Vec<Local>)> {
    let mut slots = BTreeMap::<Slot, (usize, &Local)>::new();
    for local in changes.iter().flat_map(|(_, locals)| *locals) {
        let next = slots.len();
        slots.entry(local.slot).or_insert((next, local));
    }
    let (count, blocks) = (slots.len(), f.blocks.len());
    if count == 0 {
        return Vec::new();
    }
    // The value a block leaves a variable with, if it changes it.
    let mut last = vec![vec![None; count]; blocks];
    for ((block, _), locals) in changes {
        for local in *locals {
            last[block.0 as usize][slots[&local.slot].0] = Some(local.reg);
        }
    }
    let mut preds = vec![Vec::new(); blocks];
    for (b, data) in f.blocks.iter() {
        for (arm, edge) in data.end.iter().flat_map(|end| end.term.edges()).enumerate() {
            preds[edge.target.0 as usize].push((b, arm));
        }
    }
    // A variable exists where every way to the block has declared it.
    let mut exists = vec![vec![true; count]; blocks];
    exists[0].fill(false);
    let mut again = true;
    while std::mem::take(&mut again) {
        for b in 1..blocks {
            for s in 0..count {
                let from = |&(p, _): &(Block, usize)| {
                    let p = p.0 as usize;
                    last[p][s].is_some() || exists[p][s]
                };
                if exists[b][s] && !preds[b].iter().all(from) {
                    exists[b][s] = false;
                    again = true;
                }
            }
        }
    }
    // What lowering made for a variable is what the code reads.
    let mut fixed = vec![vec![None; count]; blocks];
    for (&slot, &(s, _)) in &slots {
        let Some(var) = vars(slot) else { continue };
        for (&param, _) in own.iter().filter(|(_, of)| **of == var) {
            if let Def::Param(b, _) = f.values[param].def {
                fixed[b.0 as usize][s] = Some(param.0);
            }
        }
    }
    let mut added = Vec::new();
    let starts = loop {
        let mut starts = fixed.clone();
        let mut mixed = Vec::new();
        let mut again = true;
        while std::mem::take(&mut again) {
            mixed.clear();
            for b in 1..blocks {
                for s in 0..count {
                    if !exists[b][s] || fixed[b][s].is_some() {
                        continue;
                    }
                    let mut now = None;
                    let mut differ = false;
                    for &(p, _) in &preds[b] {
                        let p = p.0 as usize;
                        match (now, last[p][s].or(starts[p][s])) {
                            (_, None) => {}
                            (Some(a), Some(b)) if a != b => {
                                differ |= a != MIXED && b != MIXED;
                                now = Some(MIXED);
                            }
                            (_, value) => now = value,
                        }
                    }
                    if differ {
                        mixed.push((b, s));
                    }
                    if starts[b][s] != now && starts[b][s] != Some(MIXED) {
                        starts[b][s] = now;
                        again = true;
                    }
                }
            }
        }
        if mixed.is_empty() {
            break starts;
        }
        for &(b, s) in &mixed {
            let (_, local) = slots.values().find(|(at, _)| *at == s).expect("a slot");
            let block = Block(b as u32);
            let ty = f.values[Value(local.reg)].ty;
            let index = f.blocks[block].params.len() as u32;
            let def = Def::Param(block, index);
            let param = f.values.push(ValueData { ty, def });
            f.blocks[block].params.push(param);
            fixed[b][s] = Some(param.0);
            added.push((b, s));
        }
    };
    for (b, s) in added {
        for &(p, arm) in &preds[b] {
            let from = p.0 as usize;
            let value = last[from][s].or(starts[from][s]).expect("declared before");
            let end = f.blocks[p].end.as_mut().expect("a finished block");
            end.term.edges_mut()[arm].args.push(Value(value));
        }
    }
    let at = |b: usize| {
        let of = slots.values().filter_map(|&(s, local)| {
            let reg = starts[b][s].filter(|_| exists[b][s])?;
            Some(Local {
                reg,
                ..local.clone()
            })
        });
        (Block(b as u32), of.collect::<Vec<_>>())
    };
    (1..blocks)
        .map(at)
        .filter(|(_, locals)| !locals.is_empty())
        .collect()
}
