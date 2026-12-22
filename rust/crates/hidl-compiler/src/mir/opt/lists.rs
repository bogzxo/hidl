//! What a function may do to a `list<T>` it does not own.
//!
//! `for (x in xs)` walks a copy of `xs`, and an element access checks its
//! index. Both can go when nothing between the copy (or the length) and the
//! access can change the list. A list keeps one element type for life, so a
//! write to a `list<int>` never touches a `list<Body>`; what remains is to
//! know which element types each call may write.

use super::*;

/// Modules of `core` whose functions neither keep, change nor call back into
/// anything they are given.
const QUIET: &[&str] = &["math", "random", "value", "print", "println", "text"];

/// Changes to lists that already exist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Changes {
    /// Element types of lists that may have an element replaced, get longer
    /// or get shorter.
    set: Vec<Element>,
    grown: Vec<Element>,
    shrunk: Vec<Element>,
    /// The same for a list of unknown element type.
    any_set: bool,
    any_grown: bool,
    /// Code nothing is known about.
    unknown: bool,
}
impl Changes {
    const UNKNOWN: Self = Self {
        set: Vec::new(),
        grown: Vec::new(),
        shrunk: Vec::new(),
        any_set: false,
        any_grown: false,
        unknown: true,
    };
    fn merge(&mut self, other: &Self) {
        for (to, from) in [
            (&mut self.set, &other.set),
            (&mut self.grown, &other.grown),
            (&mut self.shrunk, &other.shrunk),
        ] {
            for &el in from {
                if !to.contains(&el) {
                    to.push(el);
                }
            }
        }
        self.any_set |= other.any_set;
        self.any_grown |= other.any_grown;
        self.unknown |= other.unknown;
    }
    fn sets(&self, el: Element) -> bool {
        self.unknown || self.any_set || self.set.contains(&el)
    }
    fn grows(&self, el: Element) -> bool {
        self.unknown || self.any_grown || self.grown.contains(&el)
    }
    fn shrinks(&self, el: Element) -> bool {
        self.unknown || self.shrunk.contains(&el)
    }
}

/// The value behind boxes and copies, which keep identity.
fn origin(f: &Function, mut v: Value) -> Value {
    while let Def::Inst(id) = f.values[v].def
        && matches!(f.insts[id].op, Op::Box | Op::Copy | Op::Guard)
        && !f.insts[id].args.is_empty()
    {
        // A record or class guard does not change the object either.
        v = f.insts[id].args[0];
    }
    v
}
/// The most precise static type along the way to [`origin`].
fn known_type(f: &Function, mut v: Value) -> Type {
    loop {
        let ty = f.values[v].ty;
        if ty != Type::Dynamic {
            return ty;
        }
        match f.values[v].def {
            Def::Inst(id) if matches!(f.insts[id].op, Op::Box | Op::Copy) => {
                v = f.insts[id].args[0];
            }
            _ => return ty,
        }
    }
}
fn definition(f: &Function, v: Value) -> Option<&Op> {
    match f.values[v].def {
        Def::Inst(id) => Some(&f.insts[id].op),
        Def::Param(..) => None,
    }
}

/// Module facts, computed once and independent of later edits to a function.
pub(super) struct Facts {
    /// By function, with everything it calls.
    changes: Vec<Changes>,
    /// Functions a method call of this name may reach. A class-typed value may
    /// be an instance of another class with the same fields, so the receiver's
    /// class does not narrow it down.
    methods: BTreeMap<String, Vec<FnId>>,
    /// A hot reload may replace a callee, so only Release looks into calls.
    calls: bool,
}

impl Facts {
    pub(super) fn new(module: &Module, profile: Profile) -> Option<Self> {
        let lists = module.functions.values().any(|f| {
            f.insts
                .values()
                .any(|i| matches!(i.op, Op::ListCopy | Op::ListLen))
        });
        if !lists {
            return None;
        }
        let mut methods = BTreeMap::<String, Vec<FnId>>::new();
        for (name, id) in module.classes.iter().flat_map(|c| &c.methods) {
            methods.entry(name.clone()).or_default().push(*id);
        }
        // A method name is only as good as the module's writes to it.
        for f in module.functions.values() {
            for inst in f.insts.values().filter(|i| i.op == Op::Put) {
                let key = origin(f, inst.args[1]);
                if let Some(Op::Str(name)) = definition(f, key) {
                    let declared = methods.get(name).is_some_and(|own| {
                        matches!(known_type(f, inst.args[2]), Type::Func(t) if own.contains(&t))
                    });
                    if !declared {
                        methods.remove(name);
                    }
                } else if !matches!(known_type(f, key), Type::Int)
                    && !matches!(
                        known_type(f, inst.args[0]),
                        Type::List(_) | Type::Map(_) | Type::Buffer(_)
                    )
                {
                    methods.clear();
                }
            }
        }
        let mut facts = Self {
            changes: vec![Changes::default(); module.functions.len()],
            methods,
            calls: profile == Profile::Release,
        };
        loop {
            let mut settled = true;
            for (id, f) in module.functions.iter() {
                let mut total = facts.changes[id.0 as usize].clone();
                for inst in f.insts.values() {
                    total.merge(&facts.of(f, inst));
                }
                if total != facts.changes[id.0 as usize] {
                    facts.changes[id.0 as usize] = total;
                    settled = false;
                }
            }
            if settled {
                return Some(facts);
            }
        }
    }

    /// Changes one instruction may make.
    fn of(&self, f: &Function, inst: &InstData) -> Changes {
        let mut out = Changes::default();
        let element = |v: Value| match known_type(f, v) {
            Type::List(el) => Some(el),
            _ => None,
        };
        match &inst.op {
            Op::ListSet { .. } => out.set.extend(element(inst.args[0])),
            Op::ListPush => out.grown.extend(element(inst.args[0])),
            Op::ListPop => out.shrunk.extend(element(inst.args[0])),
            Op::Push => match element(inst.args[0]) {
                Some(el) => out.grown.push(el),
                None => out.any_grown = true,
            },
            Op::Put => {
                let key = known_type(f, inst.args[1]);
                let target = origin(f, inst.args[0]);
                let elsewhere = key == Type::Str
                    || matches!(
                        known_type(f, inst.args[0]),
                        Type::Map(_) | Type::Class(_) | Type::Record(_) | Type::Buffer(_)
                    )
                    || matches!(definition(f, target), Some(Op::Object | Op::Map));
                if !elsewhere {
                    match element(inst.args[0]) {
                        Some(el) => out.set.push(el),
                        None => out.any_set = true,
                    }
                }
            }
            Op::CallStatic { target } => return self.call(&[*target]),
            Op::Call | Op::CallDyn => return self.callee(f, inst.args[0]),
            Op::CallHost(_)
            | Op::ParMap(_)
            | Op::Yield
            | Op::TryYield
            | Op::SpawnThread(_)
            | Op::SpawnThreadDyn
            | Op::TaskAll
            | Op::TaskRace => return Changes::UNKNOWN,
            _ => {}
        }
        out
    }

    fn call(&self, targets: &[FnId]) -> Changes {
        if !self.calls {
            return Changes::UNKNOWN;
        }
        let mut out = Changes::default();
        for t in targets {
            match self.changes.get(t.0 as usize) {
                Some(changes) => out.merge(changes),
                None => return Changes::UNKNOWN,
            }
        }
        out
    }

    fn callee(&self, f: &Function, callee: Value) -> Changes {
        if let Type::Func(target) = known_type(f, callee) {
            return self.call(&[target]);
        }
        let Def::Inst(id) = f.values[origin(f, callee)].def else {
            return Changes::UNKNOWN;
        };
        let Op::Member(name) = &f.insts[id].op else {
            return Changes::UNKNOWN;
        };
        let receiver = f.insts[id].args[0];
        if matches!(known_type(f, receiver), Type::Class(_)) {
            return match self.methods.get(name) {
                Some(targets) => self.call(targets),
                None => Changes::UNKNOWN,
            };
        }
        // `core.math.sqrt`: the first member under the root decides.
        let mut module = name;
        let mut at = origin(f, receiver);
        while let Def::Inst(id) = f.values[at].def {
            match &f.insts[id].op {
                Op::Core if QUIET.contains(&module.as_str()) => return Changes::default(),
                Op::Member(outer) => {
                    module = outer;
                    at = origin(f, f.insts[id].args[0]);
                }
                _ => break,
            }
        }
        Changes::UNKNOWN
    }

    /// Whether the length of every `list<el>` stays the same while `id` runs.
    pub(super) fn keeps_lengths(&self, id: FnId, el: Element) -> bool {
        let own = &self.changes[id.0 as usize];
        !own.grows(el) && !own.shrinks(el)
    }
}

/// Where each instruction sits.
fn positions(f: &Function) -> BTreeMap<Inst, (Block, usize)> {
    f.blocks
        .iter()
        .flat_map(|(b, data)| {
            data.insts
                .iter()
                .enumerate()
                .map(move |(i, &id)| (id, (b, i)))
        })
        .collect()
}

/// Instructions that may run after `from` and before one of `uses`, without
/// `from` running again. Blocks with a use count as a whole.
fn between(
    f: &Function,
    at: &BTreeMap<Inst, (Block, usize)>,
    from: Inst,
    uses: &[Inst],
) -> Vec<Inst> {
    let (start, index) = at[&from];
    let next = |b: Block| {
        f.blocks[b]
            .end
            .iter()
            .flat_map(|end| end.term.edges())
            .map(|e| e.target)
            .collect::<Vec<_>>()
    };
    let mut ahead = BTreeSet::new();
    let mut todo = next(start);
    while let Some(b) = todo.pop() {
        if b != start && ahead.insert(b) {
            todo.extend(next(b));
        }
    }
    let targets: BTreeSet<Block> = uses
        .iter()
        .map(|u| at[u].0)
        .filter(|&b| b != start)
        .collect();
    // Blocks of `ahead` that still lead to a use.
    let mut leads = targets;
    loop {
        let more: Vec<Block> = ahead
            .iter()
            .copied()
            .filter(|b| !leads.contains(b) && next(*b).iter().any(|n| leads.contains(n)))
            .collect();
        if more.is_empty() {
            break;
        }
        leads.extend(more);
    }
    let mut out: Vec<Inst> = f.blocks[start].insts[index + 1..].to_vec();
    if leads.is_empty() {
        // Every use is in the block itself.
        let last = uses.iter().map(|u| at[u].1).max().unwrap_or(index);
        out.truncate(last.saturating_sub(index));
    }
    for b in ahead.intersection(&leads) {
        out.extend(&f.blocks[*b].insts);
    }
    out
}

/// Whether `other` is a list made after `list` was already at hand, which
/// makes them two lists.
fn younger(f: &Function, at: &BTreeMap<Inst, (Block, usize)>, list: Value, other: Value) -> bool {
    let Def::Inst(made) = f.values[origin(f, other)].def else {
        return false;
    };
    if !matches!(f.insts[made].op, Op::ListNew | Op::ListCopy) {
        return false;
    }
    let (block, index) = at[&made];
    match f.values[list].def {
        Def::Param(b, _) => b == Block(0) || dominated_by(f, b).contains(&block),
        Def::Inst(id) => {
            let (b, i) = at[&id];
            if b == block {
                i < index
            } else {
                dominated_by(f, b).contains(&block)
            }
        }
    }
}

/// Whether `list` keeps what `matters` asks about across `insts`.
fn untouched(
    facts: &Facts,
    f: &Function,
    at: &BTreeMap<Inst, (Block, usize)>,
    list: Value,
    insts: &[Inst],
    matters: impl Fn(&Changes, Element) -> bool,
) -> bool {
    let Type::List(el) = f.values[list].ty else {
        return false;
    };
    insts.iter().all(|&id| {
        let inst = &f.insts[id];
        let direct = matches!(
            inst.op,
            Op::ListSet { .. } | Op::ListPush | Op::ListPop | Op::Push | Op::Put
        );
        !matters(&facts.of(f, inst), el) || direct && younger(f, at, list, inst.args[0])
    })
}

/// Use a list by its own name where a block parameter can only be that list,
/// as in a loop that never assigns the variable holding it.
pub(super) fn follow_lists(f: &mut Function) -> bool {
    let mut changed = false;
    loop {
        // By block, what each parameter receives from every edge.
        let mut incoming = BTreeMap::<Value, BTreeSet<Value>>::new();
        for e in f
            .blocks
            .values()
            .flat_map(|b| &b.end)
            .flat_map(|end| end.term.edges())
        {
            for (&arg, &param) in e.args.iter().zip(&f.blocks[e.target].params) {
                if arg != param && matches!(f.values[param].ty, Type::List(_)) {
                    incoming.entry(param).or_default().insert(arg);
                }
            }
        }
        let used = |v: Value| {
            f.insts.values().any(|i| i.args.contains(&v))
                || f.blocks.values().any(|b| {
                    b.end.iter().any(|end| {
                        matches!(end.term, Term::Return(Some(r)) if r == v)
                            || end.term.edges().iter().any(|e| {
                                let params = &f.blocks[e.target].params;
                                e.args.iter().zip(params).any(|(&a, &p)| a == v && p != v)
                            })
                    })
                })
        };
        let single = incoming.iter().find_map(|(&param, from)| {
            let mut from = from.iter();
            let source = *from.next()?;
            let same = from.next().is_none() && f.values[source].ty == f.values[param].ty;
            // The entry block also gets its parameters from the caller.
            let joined = !f.blocks[Block(0)].params.contains(&param);
            (same && joined && used(param)).then_some((param, source))
        });
        let Some((param, source)) = single else {
            return changed;
        };
        for inst in f.insts.values_mut() {
            inst.args
                .iter_mut()
                .filter(|a| **a == param)
                .for_each(|a| *a = source);
        }
        for end in f.blocks.values_mut().filter_map(|b| b.end.as_mut()) {
            if let Term::Return(Some(v)) = &mut end.term
                && *v == param
            {
                *v = source;
            }
            for e in end.term.edges_mut() {
                e.args
                    .iter_mut()
                    .filter(|a| **a == param)
                    .for_each(|a| *a = source);
            }
        }
        changed = true;
    }
}

/// Walk the list itself instead of a copy where the loop cannot tell.
pub(super) fn drop_copies(facts: &Facts, f: &mut Function) -> bool {
    let copies: Vec<Inst> = f
        .blocks
        .values()
        .flat_map(|b| b.insts.iter().copied())
        .filter(|&id| f.insts[id].op == Op::ListCopy)
        .collect();
    if copies.is_empty() {
        return false;
    }
    let at = positions(f);
    let mut changed = false;
    for copy in copies {
        let (list, items) = (f.insts[copy].args[0], f.insts[copy].result);
        let Some((uses, lengths)) = reads(f, &at, items) else {
            continue;
        };
        let period = between(f, &at, copy, &uses);
        // The length has to be the one the copy had. Later growth is harmless,
        // because no index reaches past it.
        let still = lengths.iter().all(|&len| {
            let until = between(f, &at, copy, &[len]);
            at[&len].0 == at[&copy].0
                && untouched(facts, f, &at, list, &until, |c, el| {
                    c.grows(el) || c.shrinks(el)
                })
        });
        if !still
            || !untouched(facts, f, &at, list, &period, |c, el| {
                c.sets(el) || c.shrinks(el)
            })
        {
            continue;
        }
        for id in uses {
            f.insts[id].args[0] = list;
        }
        replace_inst(f, copy, Op::Copy, Args::from_slice(&[list]));
        changed = true;
    }
    changed
}

/// The instructions that read `items`, and those of them that ask its length.
/// `None` when it is used for anything else.
fn reads(
    f: &Function,
    at: &BTreeMap<Inst, (Block, usize)>,
    items: Value,
) -> Option<(Vec<Inst>, Vec<Inst>)> {
    let (mut uses, mut lengths) = (Vec::new(), Vec::new());
    for &id in at.keys() {
        let inst = &f.insts[id];
        if !inst.args.contains(&items) {
            continue;
        }
        match inst.op {
            Op::ListLen => lengths.push(id),
            Op::ListGet { .. } if inst.args[0] == items => {}
            _ => return None,
        }
        uses.push(id);
    }
    let escapes = f.blocks.values().flat_map(|b| &b.end).any(|end| {
        matches!(&end.term, Term::Return(Some(v)) if *v == items)
            || end.term.edges().iter().any(|e| e.args.contains(&items))
    });
    (!escapes).then_some((uses, lengths))
}

/// Whether an index below the length `len` measured is still in bounds at
/// `access`, a [`Op::ListGet`] or [`Op::ListSet`] of the same list.
pub(super) fn stays_in_bounds(facts: &Facts, f: &Function, len: Inst, access: Inst) -> bool {
    let at = positions(f);
    let list = f.insts[len].args[0];
    if !at.contains_key(&len) || !at.contains_key(&access) {
        return false;
    }
    // Nobody else holds a copy that is only read.
    let private = definition(f, list) == Some(&Op::ListCopy) && reads(f, &at, list).is_some();
    private || {
        let period = between(f, &at, len, &[access]);
        untouched(facts, f, &at, list, &period, |c, el| c.shrinks(el))
    }
}
