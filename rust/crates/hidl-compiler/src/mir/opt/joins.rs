//! Block parameters that no block needs.
//!
//! Lowering hands every variable in scope to every block, so a loop passes on
//! what it never assigns, and a variable nobody reads any more. Each of them is
//! a register written on every edge, in the interpreter as in compiled code.

use super::*;

/// Use a value by its own name where a parameter can only be that value, and
/// drop parameters nothing reads.
pub(in crate::mir) fn simplify_joins(f: &mut Function) -> bool {
    let reached = reached(f, None);
    // What a parameter stands for, by value.
    let mut stands: Vec<Value> = f.values.keys().collect();
    fn follow(stands: &[Value], mut v: Value) -> Value {
        while stands[v.0 as usize] != v {
            v = stands[v.0 as usize];
        }
        v
    }
    loop {
        // What each parameter receives, apart from itself. `None` for several.
        let mut incoming = BTreeMap::<Value, Option<Value>>::new();
        for e in edges(f, &reached) {
            for (&arg, &param) in e.args.iter().zip(&f.blocks[e.target].params) {
                let arg = follow(&stands, arg);
                if arg != param {
                    let known = incoming.entry(param).or_insert(Some(arg));
                    if *known != Some(arg) {
                        *known = None;
                    }
                }
            }
        }
        let mut changed = false;
        for (param, from) in incoming {
            let Some(from) = from.map(|v| follow(&stands, v)) else {
                continue;
            };
            // The entry block gets its parameters from the caller too.
            let joined = !f.blocks[Block(0)].params.contains(&param);
            let first = stands[param.0 as usize] == param && from != param;
            if joined && first && f.values[from].ty == f.values[param].ty {
                stands[param.0 as usize] = from;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // The parameters something other than a parameter without use reads.
    let mut read = vec![false; f.values.len()];
    let mut todo: Vec<Value> = Vec::new();
    for (b, data) in f.blocks.iter() {
        if !reached[b.0 as usize] {
            continue;
        }
        todo.extend(data.insts.iter().flat_map(|&i| f.insts[i].args.iter()));
        if let Some(Term::Branch(v, _) | Term::Return(Some(v))) = data.end.as_ref().map(|e| &e.term)
        {
            todo.push(*v);
        }
    }
    let mut passed = BTreeMap::<Value, Vec<Value>>::new();
    for e in edges(f, &reached) {
        for (&arg, &param) in e.args.iter().zip(&f.blocks[e.target].params) {
            passed.entry(param).or_default().push(arg);
        }
    }
    while let Some(v) = todo.pop() {
        let v = follow(&stands, v);
        if !std::mem::replace(&mut read[v.0 as usize], true) {
            todo.extend(passed.get(&v).into_iter().flatten());
        }
    }

    let mut keeps: Vec<Vec<bool>> = Vec::new();
    for (b, data) in f.blocks.iter() {
        let keep = |v: &Value| b == Block(0) || stands[v.0 as usize] == *v && read[v.0 as usize];
        keeps.push(data.params.iter().map(keep).collect());
    }
    if keeps.iter().flatten().all(|&keep| keep) {
        return false;
    }
    let named = |v: &mut Value| *v = follow(&stands, *v);
    for inst in f.insts.values_mut() {
        inst.args.iter_mut().for_each(named);
    }
    for b in f.blocks.keys().collect::<Vec<_>>() {
        let mut own = keeps[b.0 as usize].iter();
        let data = &mut f.blocks[b];
        data.params.retain(|_| own.next() == Some(&true));
        for (n, &p) in data.params.iter().enumerate() {
            f.values[p].def = Def::Param(b, n as u32);
        }
        let Some(end) = &mut data.end else {
            continue;
        };
        if let Term::Branch(v, _) | Term::Return(Some(v)) = &mut end.term {
            named(v);
        }
        for e in end.term.edges_mut() {
            let mut keep = keeps[e.target.0 as usize].iter();
            e.args.retain(|_| keep.next() == Some(&true));
            e.args.iter_mut().for_each(named);
        }
    }
    true
}

fn edges<'a>(f: &'a Function, reached: &'a [bool]) -> impl Iterator<Item = &'a Edge> {
    let blocks = f.blocks.iter().filter(|(b, _)| reached[b.0 as usize]);
    let ends = blocks.filter_map(|(_, data)| data.end.as_ref());
    ends.flat_map(|end| end.term.edges())
}
