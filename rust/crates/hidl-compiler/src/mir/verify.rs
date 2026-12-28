use super::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    pub function: Option<FnId>,
    pub block: Option<Block>,
    pub inst: Option<Inst>,
    pub message: &'static str,
}
type Result<T> = std::result::Result<T, &'static str>;
fn check(ok: bool, msg: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(msg) }
}
fn valid(ty: Type, m: &Module) -> bool {
    match ty {
        Type::Product(id) => m.products.get(id as usize).is_some(),
        Type::Func(id) => m.functions.get(id).is_some() && !m.initializers.contains(&id),
        Type::Cell(c) => m.cells.get(c).is_some(),
        Type::Record(id) | Type::List(Element::Record(id)) | Type::Map(Element::Record(id)) => {
            m.records.get(id as usize).is_some()
        }
        Type::Class(id) | Type::List(Element::Class(id)) => m.classes.get(id as usize).is_some(),
        Type::Enum(id) | Type::List(Element::Enum(id)) | Type::Map(Element::Enum(id)) => m.enums.get(id as usize).is_some(),
        // Only lists have these elements.
        Type::Buffer(Element::Enum(_)) => false,
        Type::Map(e) | Type::Buffer(e) if matches!(e, Element::Class(_) | Element::Vec2 | Element::Vec3 | Element::Vec4 | Element::Quat | Element::Mat4) => false,
        Type::List(Element::Any) => false,
        Type::Buffer(el) => el.to_buffer_elem().is_some(),
        _ => true,
    }
}

/// Reject invalid graph structure before trusting any user-supplied arena ID.
pub fn verify(m: &Module) -> std::result::Result<(), VerifyError> {
    let mut loc = VerifyError {
        function: None,
        block: None,
        inst: None,
        message: "",
    };
    let result = (|| {
        let mut identities = BTreeSet::new();
        let mut buttons = BTreeSet::new();
        for b in &m.motion_buttons {
            check(
                !b.is_empty() && b.bytes().all(|c| c.is_ascii_uppercase()) && buttons.insert(b),
                "invalid motion button",
            )?;
        }
        for (at, fields) in m.products.iter().enumerate() {
            // One inside of another stands before it, so none can hold itself.
            let inside = |t: Type| !matches!(t, Type::Product(id) if id as usize >= at);
            check(
                fields.len() >= 2 && fields.iter().all(|&t| t.public() && inside(t) && valid(t, m)),
                "invalid tuple signature",
            )?;
        }
        for name in &m.records {
            check(
                !name.is_empty() && identities.insert(name),
                "invalid shape identity",
            )?;
        }
        check(m.declared.is_sorted_by(|a, b| a.kind < b.kind), "declared fields out of order")?;
        for of in &m.declared {
            let is_there = match u32::try_from(of.kind) {
                Ok(class) => m.classes.get(class as usize).is_some(),
                Err(_) => u32::try_from(of.kind - COMPONENT_KIND).is_ok_and(|id| m.records.get(id as usize).is_some()),
            };
            check(is_there && of.fields.iter().all(|field| field.ty.public() && valid(field.ty, m)), "invalid declared fields")?;
        }
        let sentences = m.sentences.len();
        let ends = m.functions.iter().flat_map(|(_, function)| function.blocks.values()).filter_map(|block| block.end.as_ref());
        check(
            ends.into_iter().all(|end| !matches!(end.term, Term::Trap(TrapKind::Said(at)) if at as usize >= sentences)),
            "a trap without its sentence",
        )?;
        let mut hosts = BTreeSet::new();
        for name in &m.host_functions {
            check(
                !name.is_empty() && hosts.insert(name),
                "invalid host function",
            )?;
        }
        let mut seen = BTreeSet::new();
        for &init in &m.initializers {
            let f = m.functions.get(init).ok_or("invalid initializer")?;
            check(
                seen.insert(init)
                    && f.parent.is_none()
                    && f.params.is_empty()
                    && f.result == Type::Unit,
                "invalid initializer signature",
            )?;
        }
        let mut threads = BTreeSet::new();
        for &id in &m.thread_functions {
            check(
                m.functions.get(id).is_some() && !seen.contains(&id) && threads.insert(id),
                "invalid thread function",
            )?;
        }
        for (id, runs) in &m.starts {
            let both = m.functions.get(*id).zip(m.functions.get(*runs));
            check(
                m.twins.get(runs) == Some(id)
                    && both.is_some_and(|(id, runs)| id.params == runs.params && id.captures == runs.captures),
                "invalid async function",
            )?;
        }
        check(m.in_place.iter().all(|id| m.starts.contains_key(id)), "invalid async function")?;
        for (id, all) in &m.shorter {
            let f = m.functions.get(*id).ok_or("invalid function with default values")?;
            let mut counts = BTreeSet::new();
            for one in all {
                let short = m.functions.get(*one).ok_or("invalid function with default values")?;
                check(
                    short.params.len() < f.params.len()
                        && counts.insert(short.params.len())
                        && short.captures == f.captures
                        && short.result == f.result,
                    "invalid function with default values",
                )?;
            }
        }
        let mut initialized = BTreeSet::new();
        for f in m.functions.values() {
            for inst in f.insts.values() {
                if let Op::Init(g) = inst.op {
                    check(initialized.insert(g), "duplicate global initializer")?;
                }
            }
        }
        for (g, storage) in m.globals.iter() {
            check(
                seen.contains(&storage.owner) && storage.ty.public() && valid(storage.ty, m),
                "invalid global storage",
            )?;
            check(initialized.contains(&g), "global needs one initializer")?;
        }
        for (_, storage) in m.cells.iter() {
            check(
                m.functions.get(storage.owner).is_some()
                    && storage.ty.public()
                    && valid(storage.ty, m),
                "invalid cell storage",
            )?;
        }
        let one = |at: usize, f: &Function| {
            let id = FnId(at as u32);
            let mut loc = VerifyError { function: Some(id), ..loc.clone() };
            verify_function(m, id, f, &mut loc).map_err(|message| VerifyError { message, ..loc })
        };
        let all = crate::many::of_each(m.functions.values().as_slice(), one);
        match all.into_iter().find_map(std::result::Result::err) {
            Some(wrong) => {
                loc = wrong;
                Err(loc.message)
            }
            None => Ok(()),
        }
    })();
    result.map_err(|message| VerifyError { message, ..loc })
}

/// Whether `owner` is this function, or the one it does a part of.
fn is(m: &Module, id: FnId, owner: FnId) -> bool {
    owner == id || m.twins.get(&id) == Some(&owner)
}

fn verify_function(m: &Module, id: FnId, f: &Function, loc: &mut VerifyError) -> Result<()> {
    let text = &m.files.get(f.source).ok_or("unknown source")?.text;
    let span_ok = |s: Span| {
        // What a file does that has nothing in it can't have a place of its own.
        let has_text = s.start < s.end || text.is_empty();
        s.start >= f.span.start && s.end <= f.span.end && has_text && s.text(text).is_some()
    };
    check(span_ok(f.span), "invalid function span")?;
    if let Some(p) = f.parent {
        let outer = m.functions.get(p).ok_or("unknown parent")?;
        check(
            p < id
                && outer.source == f.source
                && f.span.start >= outer.span.start
                && f.span.end <= outer.span.end,
            "invalid lexical parent",
        )?;
        let mut seen = BTreeSet::new();
        for &c in &f.captures {
            let cell = m.cells.get(c).ok_or("unknown capture")?;
            check(
                seen.insert(c) && (cell.owner == p || outer.captures.contains(&c)),
                "capture outside lexical scope",
            )?;
        }
    } else {
        check(f.captures.is_empty(), "top-level capture")?;
    }
    check(
        valid(f.result, m)
            && !matches!(f.result, Type::Cell(_))
            && f.params.iter().all(|&ty| ty.public() && valid(ty, m)),
        "invalid signature",
    )?;
    let entry = f.blocks.get(Block(0)).ok_or("missing entry")?;
    let types = f
        .params
        .iter()
        .copied()
        .chain(f.captures.iter().copied().map(Type::Cell));
    check(
        entry
            .params
            .iter()
            .map(|&v| f.values.get(v).map(|v| v.ty))
            .eq(types.map(Some)),
        "entry parameter mismatch",
    )?;
    let mut defs = vec![None; f.values.len()];
    let mut insts = vec![false; f.insts.len()];
    let mut preds = vec![vec![]; f.blocks.len()];
    let mut define = |v: Value, def: Def, b: Block, at: usize| -> Result<()> {
        let d = f.values.get(v).ok_or("invalid result value")?;
        check(
            d.def == def && defs[v.0 as usize].replace((b, at)).is_none(),
            "inconsistent or repeated definition",
        )?;
        check(valid(d.ty, m), "invalid value type")?;
        if let Type::Cell(c) = d.ty {
            check(
                is(m, id, m.cells[c].owner) || f.captures.contains(&c),
                "cell outside lexical scope",
            )?;
        }
        Ok(())
    };
    for (b, data) in f.blocks.iter() {
        loc.block = Some(b);
        loc.inst = None;
        for (n, &v) in data.params.iter().enumerate() {
            define(v, Def::Param(b, n as u32), b, 0)?;
            check(f.values[v].ty != Type::Unit, "unit block parameter")?;
        }
        for (n, &i) in data.insts.iter().enumerate() {
            loc.inst = Some(i);
            let d = f.insts.get(i).ok_or("invalid instruction id")?;
            check(
                !std::mem::replace(&mut insts[i.0 as usize], true),
                "repeated instruction",
            )?;
            define(d.result, Def::Inst(i), b, n + 1)?;
            check(span_ok(d.span), "invalid instruction span")?;
        }
        loc.inst = None;
        let end = data.end.as_ref().ok_or("missing terminator")?;
        check(span_ok(end.span), "invalid terminator span")?;
        check(
            end.effects == end.term.effects(),
            "wrong terminator effects",
        )?;
        for edge in end.term.edges() {
            let target = f.blocks.get(edge.target).ok_or("unknown destination")?;
            check(edge.target != Block(0), "entry cannot have predecessors")?;
            check(edge.args.len() == target.params.len(), "wrong edge arity")?;
            preds[edge.target.0 as usize].push(b);
        }
    }
    check(
        insts.iter().all(|&s| s) && defs.iter().all(Option::is_some),
        "orphan arena entry",
    )?;
    loc.block = None;
    let dom = dominance(f, &preds)?;
    for (b, data) in f.blocks.iter() {
        loc.block = Some(b);
        let operand = |v: Value, at: usize| -> Result<Type> {
            let d = f.values.get(v).ok_or("unknown operand")?;
            let (owner, pos) = defs[v.0 as usize].ok_or("missing definition")?;
            let (begin, end) = dom[owner.0 as usize];
            let point = dom[b.0 as usize].0;
            check(
                if owner == b {
                    pos < at
                } else {
                    begin <= point && point < end
                },
                "definition does not dominate use",
            )?;
            Ok(d.ty)
        };
        for (n, &i) in data.insts.iter().enumerate() {
            loc.inst = Some(i);
            let inst = &f.insts[i];
            let args = inst
                .args
                .iter()
                .map(|&v| operand(v, n + 1))
                .collect::<Result<SmallVec<[Type; 3]>>>()?;
            let ty = f.values[inst.result].ty;
            check(
                inst.effects == inst.op.effects(ty, args.iter().copied()),
                "wrong instruction effects",
            )?;
            check(
                signature(m, id, &inst.op, &args, ty),
                "invalid instruction signature or scope",
            )?;
        }
        loc.inst = None;
        let term = &data.end.as_ref().unwrap().term;
        // A caught fault resumes at the branch that follows `TryEnter`.
        if let Some(n) = data
            .insts
            .iter()
            .position(|&i| f.insts[i].op == Op::TryEnter)
        {
            check(
                n + 1 == data.insts.len()
                    && matches!(term, Term::Branch(v, _) if *v == f.insts[data.insts[n]].result),
                "try handler must end its block with a branch on it",
            )?;
        }
        let use_end = |v| operand(v, usize::MAX);
        match term {
            Term::Branch(v, _) => check(use_end(*v)? == Type::Bool, "branch requires bool")?,
            Term::Return(v) => check(
                match v {
                    Some(v) => f.result != Type::Unit && use_end(*v)? == f.result,
                    None => f.result == Type::Unit,
                },
                "wrong return type",
            )?,
            _ => {}
        }
        for e in term.edges() {
            for (&v, &p) in e.args.iter().zip(&f.blocks[e.target].params) {
                check(use_end(v)? == f.values[p].ty, "wrong edge argument type")?;
            }
        }
    }
    Ok(())
}

fn signature(m: &Module, id: FnId, op: &Op, args: &[Type], out: Type) -> bool {
    use Type as T;
    let constant = |ty| args.is_empty() && ty == out;
    match *op {
        Op::Int(_) => constant(T::Int),
        Op::Bool(_) => constant(T::Bool),
        Op::Null => constant(T::Null),
        Op::F32(_) => constant(T::F32),
        Op::F64(_) => constant(T::F64),
        Op::Str(_) => constant(T::Str),
        Op::Version(_) => constant(T::Version),
        Op::Motion(ref text) => constant(T::Motion) && m.invalid_motion(text).is_none(),
        Op::Measure(bits) => {
            args.is_empty()
                && matches!(out,T::Measure(u) if u!=Unit::Length && (u==Unit::Frames || f64::from_bits(bits).is_finite()))
        }
        Op::ConvertUnit => matches!((args,out),([T::Measure(a)],T::Measure(b)) if a.compatible(b)),
        Op::Tuple => match out {
            T::Product(id) => m
                .products
                .get(id as usize)
                .is_some_and(|fields| args == fields),
            T::Tuple => args.len() >= 2 && args.iter().all(|t| t.public()),
            _ => false,
        },
        Op::Binary(b) => {
            let &[l, r] = args else { return false };
            if (matches!(l, T::Measure(_)) || matches!(r, T::Measure(_)))
                && !matches!(l, T::Dynamic | T::Null)
                && !matches!(r, T::Dynamic | T::Null)
            {
                return Unit::result(b, l, r) == Some(out);
            }
            if b.comparison() {
                out == T::Bool
                    && ((l.number() && r.number())
                        || (l.public() && r.public() && (l == T::Dynamic || r == T::Dynamic))
                        || (l == T::Str && r == T::Str)
                        || (matches!(b, Binary::Eq | Binary::Ne)
                            && l.public()
                            && r.public()
                            && (l == r || l == T::Null || r == T::Null)))
            } else {
                (l == r
                    && l == out
                    && (l.number()
                        || l.is_vec()
                        || l == T::Dynamic
                        || (b == Binary::Add && l == T::Str)))
                    || (matches!(b, Binary::Mul | Binary::Div)
                        && ((l.is_vec() && r == T::F32 && out == l)
                            || (l == T::F32 && r.is_vec() && out == r)))
            }
        }
        Op::Neg => {
            (out.number() || out.is_vec() || matches!(out, T::Measure(_) | T::Dynamic))
                && args == [out]
        }
        Op::Not => out == T::Bool && args == [out],
        Op::Widen => out == T::F64 && matches!(args, [T::Int | T::F32]),
        Op::Copy => out.public() && args == [out],
        Op::Literal(..) => out == T::Dynamic && matches!(args, [T::Int | T::F64]),
        Op::Box => out == T::Dynamic && matches!(args,[t] if t.public() && *t!=T::Dynamic),
        Op::Guard => out.public() && out != T::Dynamic && args == [T::Dynamic],
        Op::CastNum => {
            out.number() && args.len() == 1 && (args[0].number() || args[0] == T::Dynamic)
        }
        Op::GuardType(expected) => {
            expected.public() && expected != T::Dynamic && out == expected && args == [T::Dynamic]
        }
        Op::IsA(class) => {
            m.classes.get(class as usize).is_some() && out == T::Bool && args == [T::Dynamic]
        }
        Op::IsRecord(record) | Op::IsFinished(record) => {
            m.records.get(record as usize).is_some() && out == T::Bool && args == [T::Dynamic]
        }
        Op::In | Op::Same => out == T::Bool && args == [T::Dynamic, T::Dynamic],
        Op::Inside(_) => out == T::Bool && args == [T::Dynamic; 3],
        Op::MadeAs => out == T::Int && args == [T::Dynamic],
        Op::IsNull => out == T::Bool && matches!(args,[t] if t.public()),
        Op::Written => out == T::Str && args == [T::Dynamic],
        Op::Sides(_) => out == T::Str && args == [T::Dynamic; 2],
        Op::Format => {
            out == T::Str
                && matches!(
                    args,
                    [T::Null
                        | T::Int
                        | T::Bool
                        | T::F32
                        | T::F64
                        | T::Vec2
                        | T::Vec3
                        | T::Vec4
                        | T::Class(_)
                        | T::Enum(_)
                        | T::Buffer(_)
                        | T::Task
                        | T::Frozen
                        | T::Str
                        | T::Measure(_)
                        | T::Motion
                        | T::Dynamic]
                )
        }
        Op::Function(target) => {
            constant(T::Func(target)) && m.functions.get(target).is_some_and(|f| f.parent.is_none())
        }
        Op::Closure(target) => {
            out == T::Func(target)
                && m.functions.get(target).is_some_and(|f| {
                    f.parent.is_some_and(|parent| is(m, id, parent))
                        && args
                            .iter()
                            .copied()
                            .eq(f.captures.iter().copied().map(T::Cell))
                })
        }
        Op::Beside(short) => {
            out == T::Func(short)
                && matches!(args, [T::Func(of)] if m.twins.get(&short) == Some(of)
                    && m.functions.get(short).zip(m.functions.get(*of)).is_some_and(|(a, b)| a.captures == b.captures))
        }
        Op::Call => {
            matches!(args,[T::Func(target),params @ ..] if m.functions.get(*target).is_some_and(|f|f.result==out && f.params==params))
        }
        Op::CallStatic { target } => m
            .functions
            .get(target)
            .is_some_and(|f| {
                let cells = f.captures.iter().copied().map(T::Cell);
                f.result == out && f.params.iter().copied().chain(cells).eq(args.iter().copied())
            }),
        Op::CallDyn => {
            out == T::Dynamic && !args.is_empty() && args.iter().all(|t| *t == T::Dynamic)
        }
        Op::CallHost(host) => {
            m.host_functions.get(host as usize).is_some()
                && out.public()
                && args.iter().all(|t| t.public())
        }
        Op::Member(ref name) => !name.is_empty() && out == T::Dynamic && args == [T::Dynamic],
        Op::GetFieldDyn { ref name, .. } => {
            !name.is_empty() && out == T::Dynamic && args == [T::Dynamic]
        }
        Op::LoadField { shape, .. } => {
            m.records.get(shape as usize).is_some() && out.public() && args == [T::Record(shape)]
        }
        Op::LoadSlot { class_id, slot } => {
            m.classes
                .get(class_id as usize)
                .is_some_and(|c| (slot as usize) < c.fields.len())
                && out.public()
                && matches!(args, [T::Class(cid)] if *cid == class_id)
        }
        Op::StoreSlot { class_id, slot } => {
            m.classes
                .get(class_id as usize)
                .is_some_and(|c| (slot as usize) < c.fields.len())
                && out == T::Unit
                && matches!(args, [T::Class(cid), val] if *cid == class_id && val.public())
        }
        Op::Vec2 => out == T::Vec2 && args == [T::F32, T::F32],
        Op::Vec3 => out == T::Vec3 && args == [T::F32, T::F32, T::F32],
        Op::Vec4 => out == T::Vec4 && args == [T::F32, T::F32, T::F32, T::F32],
        Op::VecLane(lane) => {
            out == T::F32
                && args.len() == 1
                && match args[0] {
                    T::Quat => lane < 4,
                    vector => vector.vec_lanes().is_some_and(|lanes| lane < lanes),
                }
        }
        Op::Quat => out == T::Quat && args == [T::F32, T::F32, T::F32, T::F32],
        Op::Mat4 => out == T::Mat4 && args == [T::Vec4, T::Vec4, T::Vec4, T::Vec4],
        Op::Spatial(op) => op.result(args) == Some(out),
        Op::BufLoad { elem, .. } => {
            out == elem.value_ty()
                && matches!(args, [T::Buffer(el), T::Int] if *el == elem.to_element())
        }
        Op::BufStore { elem, .. } => {
            out == T::Unit
                && matches!(args, [T::Buffer(el), T::Int, val] if *el == elem.to_element() && *val == elem.value_ty())
        }
        Op::BufLen => out == T::Int && matches!(args, [T::Buffer(_)]),
        Op::ListNew => matches!(out, T::List(el) if args.iter().all(|t| *t == el.ty())),
        Op::ListLen => out == T::Int && matches!(args, [T::List(_)]),
        Op::ListGet { .. } => matches!(args, [T::List(el), T::Int] if out == el.ty()),
        Op::ListSet { .. } => {
            out == T::Unit && matches!(args, [T::List(el), T::Int, v] if *v == el.ty())
        }
        Op::ListPush => out == T::Unit && matches!(args, [T::List(el), v] if *v == el.ty()),
        Op::ListPop => matches!(args, [T::List(el)] if out == el.ty()),
        Op::ListCopy => matches!(args, [T::List(_)] if args == [out]),
        Op::MakeVariantTag { enum_id, tag } => {
            m.enums
                .get(enum_id as usize)
                .is_some_and(|e| e.variants.iter().any(|v| v.tag == tag))
                && out == T::Enum(enum_id)
                && args.iter().all(|t| t.public())
        }
        Op::VariantTagEq { .. } => {
            out == T::Bool && matches!(args, [T::Enum(_) | T::Dynamic])
        }
        Op::VariantPayload { .. } => {
            out.public() && matches!(args, [T::Enum(_) | T::Dynamic])
        }
        Op::Index => out == T::Dynamic && args == [T::Dynamic, T::Dynamic],
        Op::IndexFromEnd => out == T::Dynamic && args == [T::Dynamic, T::Int],
        Op::List => out == T::Dynamic && args.iter().all(|ty| ty.public()),
        Op::Core | Op::Map => constant(T::Dynamic),
        Op::Object => args.is_empty() && matches!(out, T::Dynamic | T::Class(_)),
        Op::Vector => {
            out == T::Dynamic
                && (2..=4).contains(&args.len())
                && args.iter().all(|t| t.number() || *t == T::Dynamic)
        }
        Op::RecordInput(id) => {
            m.records.get(id as usize).is_some() && out == T::Bool && args == [T::Dynamic]
        }
        Op::Variant(ref tag) => {
            !tag.is_empty() && out == T::Dynamic && args.iter().all(|t| t.public())
        }
        Op::VariantIs(ref tag) => !tag.is_empty() && out == T::Bool && args == [T::Dynamic],
        Op::Has(ref name) => !name.is_empty() && out == T::Bool && args == [T::Dynamic],
        Op::Materialize(id) => {
            m.records.get(id as usize).is_some()
                && out == T::Record(id)
                && matches!(args,[T::Dynamic,fields @ ..] if fields.iter().all(|t|t.public()))
        }
        Op::Layer(id) => {
            m.records.get(id as usize).is_some()
                && out == T::Dynamic
                && args.len() >= 2
                && args.iter().all(|t| *t == T::Record(id))
        }
        Op::Record(id) | Op::PartialRecord(id, _) => {
            m.records.get(id as usize).is_some()
                && !matches!(*op,Op::PartialRecord(_,n) if n as usize >= args.len()/2)
                && out == T::Record(id)
                && args.len().is_multiple_of(2)
                && args
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|p| p[0] == T::Str && p[1].public())
        }
        Op::Put => out == T::Unit && args == [T::Dynamic, T::Dynamic, T::Dynamic],
        Op::Push | Op::Spread => out == T::Unit && args == [T::Dynamic, T::Dynamic],
        Op::Entries => out == T::Dynamic && args == [T::Dynamic],
        Op::Slice { .. } => {
            out == T::Dynamic && matches!(args, [T::Dynamic, T::Int | T::Null, T::Int | T::Null])
        }
        Op::Effect(ref name) => !name.is_empty() && constant(T::Dynamic),
        Op::TryEnter => out == T::Bool && args.is_empty(),
        Op::TryLeave | Op::Rare => out == T::Unit && args.is_empty(),
        Op::Caught => out == T::Dynamic && args.is_empty(),
        Op::Throw => out == T::Unit && args == [T::Dynamic],
        Op::Wait | Op::Awaitable => out == T::Dynamic && args == [T::Dynamic],
        Op::WaitWithin => out == T::Dynamic && args == [T::Dynamic, T::Dynamic],
        Op::SpawnThread(target) => {
            m.functions.get(target).is_some()
                && matches!(out, T::Dynamic | T::Task)
                && args.iter().all(|t| t.public())
        }
        Op::SpawnThreadDyn => {
            matches!(out, T::Dynamic | T::Task)
                && !args.is_empty()
                && args.iter().all(|t| t.public())
        }
        Op::Freeze => matches!(out, T::Dynamic | T::Frozen) && args.len() == 1 && args[0].public(),
        Op::BufferNew(elem) => {
            (out == T::Dynamic || out == T::Buffer(elem.to_element())) && args == [T::Int]
        }
        Op::Begin => {
            out == T::Dynamic
                && match args {
                    [T::Func(target), params @ ..] => m.functions.get(*target).is_some_and(|f| f.params == params),
                    _ => !args.is_empty() && args.iter().all(|t| *t == T::Dynamic),
                }
        }
        Op::TaskAll | Op::TaskRace => {
            matches!(out, T::Dynamic | T::Task) && args.iter().all(|t| t.public())
        }
        Op::ParMap(_) => out == T::Dynamic && args.len() == 2 && args.iter().all(|t| t.public()),
        Op::Yield => {
            out == T::Dynamic && args == [T::Dynamic] && !m.initializers.contains(&id)
        }
        Op::NewCell(c) => {
            out == T::Cell(c)
                && m.cells
                    .get(c)
                    .is_some_and(|s| is(m, id, s.owner) && args == [s.ty])
        }
        Op::ReadCell => matches!(args,[T::Cell(c)] if m.cells[*c].ty==out),
        Op::WriteCell => {
            out == T::Unit
                && matches!(args,[T::Cell(c),v] if m.cells[*c].mutable && m.cells[*c].ty==*v)
        }
        Op::Load(g) => m.globals.get(g).is_some_and(|s| constant(s.ty)),
        Op::Init(g) | Op::Store(g) => {
            out == T::Unit
                && m.globals.get(g).is_some_and(|s| {
                    args == [s.ty]
                        && if matches!(op, Op::Init(_)) {
                            s.owner == id
                        } else {
                            s.mutable
                        }
                })
        }
    }
}

// Cooper-Harvey-Kennedy immediate dominators in reverse postorder. Number
// the resulting tree with half-open DFS intervals for constant-time queries.
fn dominance(f: &Function, preds: &[Vec<Block>]) -> Result<Vec<(usize, usize)>> {
    let n = preds.len();
    let mut seen = vec![false; n];
    let mut order = Vec::new();
    let mut todo = vec![(0, false)];
    while let Some((b, exit)) = todo.pop() {
        if exit {
            order.push(b);
        } else if !std::mem::replace(&mut seen[b], true) {
            todo.push((b, true));
            for e in f.blocks[Block(b as u32)].end.as_ref().unwrap().term.edges() {
                todo.push((e.target.0 as usize, false));
            }
        }
    }
    check(order.len() == n, "unreachable block")?;
    order.reverse();
    let mut rank = vec![0; n];
    for (i, &b) in order.iter().enumerate() {
        rank[b] = i;
    }
    let mut parent = vec![usize::MAX; n];
    parent[0] = 0;
    loop {
        let mut changed = false;
        for &b in &order[1..] {
            let mut known = preds[b]
                .iter()
                .map(|p| p.0 as usize)
                .filter(|&p| parent[p] != usize::MAX);
            let mut a = known.next().ok_or("missing reachable predecessor")?;
            for mut p in known {
                while a != p {
                    if rank[a] > rank[p] {
                        a = parent[a]
                    } else {
                        p = parent[p]
                    }
                }
            }
            if parent[b] != a {
                parent[b] = a;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut tree = vec![vec![]; n];
    for b in 1..n {
        tree[parent[b]].push(b);
    }
    let mut clock = 0;
    let mut ranges = vec![(0, 0); n];
    todo.push((0, false));
    while let Some((b, exit)) = todo.pop() {
        if exit {
            ranges[b].1 = clock;
        } else {
            ranges[b].0 = clock;
            clock += 1;
            todo.push((b, true));
            todo.extend(tree[b].iter().map(|&c| (c, false)));
        }
    }
    Ok(ranges)
}
