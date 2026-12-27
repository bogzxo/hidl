//! Ways back into the middle of a function.
//!
//! What handed its frame to the interpreter stays there until it returns. A
//! routine that waits in a loop never does. So such a function has ways back:
//! behind an `await` in a loop, and at the start of a loop the interpreter may
//! find itself in. Each is a function of its own ([`Join`]). It takes the values
//! that are still needed from the interpreter's registers and goes on to the
//! end, or to where the frame is handed over again.
//!
//! A value of the function may then come from two places: from before the way
//! in, or from the same instruction in the next round. The blocks that both
//! lead to get a parameter for it, as for a variable that a loop changes.
use crate::leaves::{END, Set, before, before_end, edges, forget, guarded, leaves, live_and, within};
use crate::plan::{Kind, reverse_postorder};
use hidl_compiler::mir::{
    Block, BlockData, Def, Edge, FnId, Function, Inst, Op, Term, Terminator, TrapKind, Value,
    ValueData,
};
use std::collections::{BTreeMap, BTreeSet};

/// The rest of a function from one place on.
pub struct Join {
    pub function: FnId,
    /// The instruction it starts with, by its place in the bytecode.
    pub pc: u32,
    pub body: Function,
    /// The block with that instruction. The one before it only takes values.
    pub start: Block,
    /// Where that is in the function.
    pub rest: (Block, usize),
    /// The values of the function it takes, by its parameters and then by the
    /// cells it captures.
    pub takes: Vec<Value>,
    /// What each of its values and instructions is in the function.
    pub values: Vec<Value>,
    pub insts: Vec<Inst>,
    /// What holds a value of the function in a block, if another one does.
    versions: BTreeMap<Block, BTreeMap<Value, Value>>,
}

impl Join {
    pub fn version(&self, block: Block, v: Value) -> Value {
        let of = self.versions.get(&block).and_then(|of| of.get(&v));
        of.copied().unwrap_or(v)
    }
}

/// Most ways into one function.
const MOST: usize = 8;
/// Instructions between two waits that are worth a way in. Going there and back
/// costs about as much as these take in the interpreter. A call counts for
/// several, because it is cheaper from compiled code.
const WORTH: usize = 4;
const CALL: usize = 12;

/// Where a function that hands its frame over goes on. `waits` says of a call
/// whether it may.
pub(crate) fn places(f: &Function, waits: impl Fn(Inst) -> bool) -> Vec<(Block, usize)> {
    let order = reverse_postorder(f);
    let place: BTreeMap<Block, usize> = order.iter().copied().zip(0..).collect();
    let mut loops: BTreeMap<Block, BTreeSet<Block>> = BTreeMap::new();
    for &head in &order {
        let back =
            |b: &Block| place[b] >= place[&head] && edges(f, *b).iter().any(|e| e.target == head);
        let back: Vec<Block> = order.iter().copied().filter(back).collect();
        if !back.is_empty() {
            loops.insert(head, within(f, &order, head, &back));
        }
    }
    let mut out = Vec::new();
    let (tried, guarded) = guarded(f);
    // Blocks the interpreter may get to without going through one of those.
    let mut left = BTreeSet::new();
    for &b in &order {
        for (at, &i) in f.blocks[b].insts.iter().enumerate() {
            let inst = &f.insts[i];
            let called = || {
                crate::awaits::origin(f, inst.args[0]).is_some_and(|of| {
                    matches!(of.op, Op::Call | Op::CallDyn | Op::CallStatic { .. })
                })
            };
            match inst.op {
                // The call itself waited if anything did.
                Op::Yield if called() => {}
                Op::Yield if !guarded.contains(&i) && loops.values().any(|l| l.contains(&b)) => {
                    out.push((b, at + 1));
                }
                Op::Yield
                | Op::TryEnter
                | Op::SpawnThread(_)
                | Op::SpawnThreadDyn
                | Op::Begin
                | Op::Rare => {
                    left.insert(b);
                }
                Op::Call | Op::CallDyn | Op::CallStatic { .. } if waits(i) => {
                    left.insert(b);
                }
                _ => {}
            }
        }
    }
    let mut open: Vec<Block> = left.iter().copied().collect();
    let mut after = BTreeSet::new();
    while let Some(b) = open.pop() {
        for e in edges(f, b) {
            if after.insert(e.target) {
                open.push(e.target);
            }
        }
    }
    for (&head, inside) in &loops {
        let outermost = !loops.iter().any(|(h, l)| *h != head && l.contains(&head));
        let gets_there = inside.iter().any(|b| left.contains(b));
        if after.contains(&head) && !tried.contains(&head) && (outermost || gets_there) {
            out.push((head, 0));
        }
    }
    out.truncate(MOST);
    out
}

/// What a way in needs to know about its function.
pub(crate) struct Source<'a> {
    pub id: FnId,
    pub f: &'a Function,
    /// The function up to what only the interpreter runs.
    pub cut: &'a Function,
    /// What its values hold, if it is compiled itself.
    pub kinds: Option<&'a [Kind]>,
    /// The values a debugger reads in front of an instruction, by its place in
    /// the bytecode.
    pub shown: &'a dyn Fn(u32) -> Vec<Value>,
}

/// Makes the body of a [`Join`].
struct Builder<'a> {
    of: Source<'a>,
    body: Function,
    values: Vec<Value>,
    insts: Vec<Inst>,
}
impl Builder<'_> {
    fn value(&mut self, of: Value, def: Def) -> Value {
        self.values.push(of);
        let ty = self.of.f.values[of].ty;
        self.body.values.push(ValueData { ty, def })
    }
    /// A copy of an instruction, with a result of its own.
    fn copy(&mut self, i: Inst, now: &BTreeMap<Value, Value>) -> Inst {
        let mut inst = self.of.f.insts[i].clone();
        for v in &mut inst.args {
            *v = now.get(v).copied().unwrap_or(*v);
        }
        let of = inst.result;
        self.insts.push(i);
        let next = Inst(self.body.insts.len() as u32);
        inst.result = self.value(of, Def::Inst(next));
        self.body.insts.push(inst)
    }
    /// Whether a value is the same every time, so that it need not be taken.
    fn constant(&self, v: Value) -> bool {
        let Def::Inst(i) = self.of.f.values[v].def else {
            return false;
        };
        let inst = &self.of.f.insts[i];
        let from_core = || {
            let kind = self.of.kinds.map(|kinds| &kinds[v.0 as usize]);
            matches!(kind, Some(Kind::Core(_)))
        };
        match inst.op {
            Op::Int(_)
            | Op::Bool(_)
            | Op::F32(_)
            | Op::F64(_)
            | Op::Null
            | Op::Str(_)
            | Op::Function(_)
            | Op::Core => true,
            Op::Box | Op::Literal(..) | Op::Copy => self.constant(inst.args[0]),
            Op::Member(_) => from_core() && self.constant(inst.args[0]),
            _ => false,
        }
    }
    /// Write a constant again in the first block.
    fn repeat(&mut self, v: Value, now: &mut BTreeMap<Value, Value>) {
        if now.contains_key(&v) {
            return;
        }
        let Def::Inst(i) = self.of.f.values[v].def else {
            unreachable!("a constant is an instruction")
        };
        for a in self.of.f.insts[i].args.clone() {
            self.repeat(a, now);
        }
        let made = self.copy(i, now);
        self.body.blocks[Block(0)].insts.push(made);
        now.insert(v, self.body.insts[made].result);
    }
}

/// The rest of a function from instruction `at` of `block` on. `None` if the
/// place is of no use.
pub(crate) fn join(of: Source, block: Block, at: usize) -> Option<Join> {
    let f = of.f;
    let order = reverse_postorder(f);
    let mut offsets = Vec::new();
    let mut next = 0;
    for data in f.blocks.values() {
        offsets.push(next);
        next += data.insts.len() as u32 + 1;
    }
    let looks = |b: Block, at: usize, set: &mut Set| {
        let shown = (of.shown)(offsets[b.0 as usize] + at as u32);
        shown.into_iter().for_each(|v| set.insert(v));
    };
    let (live_out, live_in) = live_and(f, &order, looks);
    let mut live = live_out[&block].clone();
    before_end(f, block, &mut live);
    looks(block, f.blocks[block].insts.len(), &mut live);
    for (n, &i) in f.blocks[block].insts.iter().enumerate().skip(at).rev() {
        before(&f.insts[i], &mut live);
        looks(block, n, &mut live);
    }

    let mut home: BTreeMap<Value, Block> = BTreeMap::new();
    for &b in &order {
        let data = &f.blocks[b];
        home.extend(data.params.iter().map(|&p| (p, b)));
        home.extend(data.insts.iter().map(|&i| (f.insts[i].result, b)));
    }
    let entry = &f.blocks[Block(0)].params;
    let pc = offsets[block.0 as usize] + at as u32;
    let mut made = Builder {
        body: of.cut.clone(),
        values: (0..f.values.len() as u32).map(Value).collect(),
        insts: (0..f.insts.len() as u32).map(Inst).collect(),
        of,
    };
    let end = f.blocks[block].end.clone()?;
    let start = made.body.blocks.push(BlockData::default());
    let first = &mut made.body.blocks[Block(0)];
    first.params.clear();
    first.insts.clear();
    first.end = Some(Terminator {
        term: Term::Jump(Edge::new(start, &[])),
        ..end.clone()
    });

    // The rest of the block, up to where the frame is handed over.
    let stops = leaves(f, block, at);
    let reached: BTreeSet<Block> = {
        let mut seen = BTreeSet::new();
        let mut open: Vec<Block> = match stops {
            Some(_) => Vec::new(),
            None => end.term.edges().iter().map(|e| e.target).collect(),
        };
        while let Some(b) = open.pop() {
            if seen.insert(b) {
                open.extend(edges(&made.body, b).iter().map(|e| e.target));
            }
        }
        seen
    };
    if reached.contains(&Block(0)) {
        return None;
    }
    let again = |v: &Value| home.get(v).is_some_and(|b| reached.contains(b));

    let mut now: BTreeMap<Value, Value> = BTreeMap::new();
    let mut takes = Vec::new();
    let mut cells = Vec::new();
    for v in live.iter() {
        if made.constant(v) {
            made.repeat(v, &mut now);
        } else if entry
            .iter()
            .position(|&p| p == v)
            .is_some_and(|i| i >= f.params.len())
        {
            cells.push(v);
        } else {
            takes.push(v);
        }
    }
    made.body.captures = cells
        .iter()
        .map(|v| {
            let at = entry.iter().position(|p| p == v).expect("just found");
            f.captures[at - f.params.len()]
        })
        .collect();
    made.body.params = takes.iter().map(|&v| f.values[v].ty).collect();
    takes.extend(cells);
    for (n, &v) in takes.iter().enumerate() {
        let def = Def::Param(Block(0), n as u32);
        let taken = match again(&v) {
            true => made.value(v, def),
            false => {
                made.body.values[v].def = def;
                v
            }
        };
        made.body.blocks[Block(0)].params.push(taken);
        now.insert(v, taken);
    }

    let rest = &f.blocks[block].insts[at..];
    let rest = &rest[..stops.map_or(rest.len(), |stop| stop - at)];
    for &i in rest {
        let copied = made.copy(i, &now);
        made.body.blocks[start].insts.push(copied);
        now.insert(f.insts[i].result, made.body.insts[copied].result);
    }
    let mut end = end;
    if let Some(stop) = stops {
        let data = &f.blocks[block].insts;
        let mut needs = live_out[&block].clone();
        before_end(f, block, &mut needs);
        for &i in data[stop..].iter().rev() {
            before(&f.insts[i], &mut needs);
        }
        let last = made.copy(data[stop], &now);
        made.body.blocks[start].insts.push(last);
        let last = &mut made.body.insts[last];
        last.op = END;
        last.args = needs
            .iter()
            .map(|v| now.get(&v).copied().unwrap_or(v))
            .collect();
        end.term = Term::Trap(TrapKind::TypeCheck);
    }
    made.body.blocks[start].end = Some(end);

    // Which value holds what where.
    let mut versions: BTreeMap<Block, BTreeMap<Value, Value>> = BTreeMap::new();
    let mut joined: Vec<(Block, Value, Value)> = Vec::new();
    for &b in &reached {
        let mut of = BTreeMap::new();
        for v in live_in[&b].iter().filter(|v| now.contains_key(v)) {
            if !again(&v) {
                of.insert(v, now[&v]);
                continue;
            }
            let n = made.body.blocks[b].params.len() as u32;
            let param = made.value(v, Def::Param(b, n));
            made.body.blocks[b].params.push(param);
            joined.push((b, v, param));
            of.insert(v, param);
        }
        versions.insert(b, of);
    }
    versions.insert(start, now);
    for &b in reached.iter().chain([&start]) {
        let own = &versions[&b];
        let is = |v: Value| own.get(&v).copied().unwrap_or(v);
        if b != start {
            for i in made.body.blocks[b].insts.clone() {
                made.body.insts[i].args.iter_mut().for_each(|v| *v = is(*v));
            }
        }
        let end = made.body.blocks[b].end.as_mut().expect("planned");
        if let Term::Return(Some(v)) | Term::Branch(v, _) = &mut end.term {
            *v = is(*v);
        }
        for e in end.term.edges_mut() {
            e.args.iter_mut().for_each(|v| *v = is(*v));
            let more = joined.iter().filter(|(to, ..)| *to == e.target);
            e.args.extend(more.map(|&(_, v, _)| is(v)));
        }
    }
    simplify(&mut made.body, joined, &reached, start, &mut versions);

    forget(&mut made.body);
    let enough = {
        let order = reverse_postorder(&made.body);
        let place: BTreeMap<Block, usize> = order.iter().copied().zip(0..).collect();
        let loops = order.iter().any(|b| {
            let mut to = edges(&made.body, *b).iter().map(|e| place[&e.target]);
            to.any(|to| to <= place[b])
        });
        let insts = order[1..].iter().flat_map(|&b| &made.body.blocks[b].insts);
        let work = insts.map(|&i| match made.body.insts[i].op {
            Op::Call | Op::CallDyn | Op::CallStatic { .. } | Op::CallHost(_) => CALL,
            Op::Box | Op::Literal(..) | Op::Copy | Op::Null | Op::Str(_) | Op::Core => 0,
            _ => 1,
        });
        loops || work.sum::<usize>() >= WORTH
    };
    enough.then(|| Join {
        function: made.of.id,
        pc,
        body: made.body,
        start,
        rest: (block, at),
        takes,
        values: made.values,
        insts: made.insts,
        versions,
    })
}

/// Take out the parameters that always hold the same value.
fn simplify(
    body: &mut Function,
    mut joined: Vec<(Block, Value, Value)>,
    reached: &BTreeSet<Block>,
    start: Block,
    versions: &mut BTreeMap<Block, BTreeMap<Value, Value>>,
) {
    let blocks: Vec<Block> = reached.iter().copied().chain([start]).collect();
    loop {
        let single = joined.iter().enumerate().find_map(|(n, &(b, _, param))| {
            let at = body.blocks[b].params.iter().position(|&p| p == param)?;
            let into = blocks.iter().flat_map(|&from| edges(body, from));
            let given = into.filter(|e| e.target == b).map(|e| e.args[at]);
            let given: BTreeSet<Value> = given.filter(|&v| v != param).collect();
            (given.len() == 1).then(|| (n, b, at, param, given.into_iter().next().expect("one")))
        });
        let Some((n, b, at, param, by)) = single else {
            break;
        };
        joined.swap_remove(n);
        body.blocks[b].params.remove(at);
        for &from in &blocks {
            let data = &mut body.blocks[from];
            let end = data.end.as_mut().expect("planned");
            for e in end.term.edges_mut().iter_mut().filter(|e| e.target == b) {
                e.args.remove(at);
            }
            let swap = |v: &mut Value| {
                if *v == param {
                    *v = by;
                }
            };
            if let Term::Return(Some(v)) | Term::Branch(v, _) = &mut end.term {
                swap(v);
            }
            end.term
                .edges_mut()
                .iter_mut()
                .flat_map(|e| &mut e.args)
                .for_each(swap);
            for &i in &data.insts {
                body.insts[i].args.iter_mut().for_each(swap);
            }
        }
        versions
            .values_mut()
            .flat_map(|of| of.values_mut())
            .for_each(|v| {
                if *v == param {
                    *v = by;
                }
            });
    }
    for &b in reached {
        for (n, p) in body.blocks[b].params.clone().into_iter().enumerate() {
            body.values[p].def = Def::Param(b, n as u32);
        }
    }
}
