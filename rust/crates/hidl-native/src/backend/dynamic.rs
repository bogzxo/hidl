//! Values without a type, which functions of behaviours read from the host.
//!
//! Such a value stays in a register of the interpreter and compiled code holds
//! its number. Every frame claims a window of registers and every value has its
//! own place in it, so a register is written where its value is defined and
//! nowhere else. A join has one as well, written on the edges that lead there.
//! Compiled code has no addresses in the window: [`crate::rt::hidl_rt_dynamic`]
//! runs the operations on these values by the interpreter's rules.
use super::*;
use crate::plan::{Act, Check, Read};
use crate::routes::Path;
use hidl_compiler::gameplay::schema::may_be_read_only;

#[derive(Default)]
pub(super) struct Window {
    /// The first register, in functions that need any.
    start: Option<V>,
    /// The instruction with their number, known at the end.
    count: Option<ir::Inst>,
    used: u32,
    homes: BTreeMap<Value, u32>,
}

impl<M: CraneliftModule> Lower<'_, '_, M> {
    pub(super) fn open_window(&mut self) {
        let any = |k: &Kind| matches!(k, Kind::Val(Ty::Any, _));
        let result = matches!(self.me.result, Some((Ty::Any, _)));
        // A wild function may also pass a value with a type to a parameter
        // without one.
        if !self.me.wild && !result && !self.me.kinds.iter().any(any) {
            return;
        }
        let count = self.iconst(0);
        let ir::ValueDef::Result(at, _) = self.b.func.dfg.value_def(count) else {
            unreachable!("a constant is an instruction")
        };
        self.window.count = Some(at);
        self.window.start = Some(self.helper(
            "hidl_rt_window",
            &[PTR, types::I64],
            types::I64,
            &[self.cx, count],
        ));
    }
    /// Fill in how many registers the finished function needs.
    pub(super) fn size_window(&mut self) {
        if let Some(at) = self.window.count {
            self.b.func.dfg.insts[at] = ir::InstructionData::UnaryImm {
                opcode: ir::Opcode::Iconst,
                imm: i64::from(self.window.used).into(),
            };
        }
    }
    pub(super) fn close_window(&mut self) {
        if let Some(start) = self.window.start {
            self.helper(
                "hidl_rt_release",
                &[PTR, types::I64],
                types::I64,
                &[self.cx, start],
            );
        }
    }

    fn register(&mut self, place: u32) -> V {
        let start = self.window.start.expect("a function with such values");
        self.b.ins().iadd_imm_s(start, i64::from(place))
    }
    fn fresh(&mut self) -> V {
        self.window.used += 1;
        self.register(self.window.used - 1)
    }
    /// The register of a value of this function.
    pub(super) fn home(&mut self, v: Value) -> V {
        let place = *self.window.homes.entry(v).or_insert_with(|| {
            self.window.used += 1;
            self.window.used - 1
        });
        self.register(place)
    }
    pub(super) fn move_register(&mut self, to: V, from: V) {
        self.helper(
            "hidl_rt_move",
            &[PTR, types::I64, types::I64],
            types::I64,
            &[self.cx, to, from],
        );
    }

    /// Give a helper an operand, in the word buffer unless it is the same every
    /// time.
    pub(super) fn given(&mut self, v: Value, at: &mut i32) -> Operand {
        match self.kind(v).clone() {
            Kind::Val(ty, nullable) => {
                let val = self.val(v);
                self.set_words(&val, ty, at);
                Operand::Value(ty, nullable)
            }
            Kind::Null => Operand::Null,
            Kind::Text(text) => Operand::Text(text),
            Kind::Func(id) => Operand::Func(id),
            Kind::Core(path) => Operand::Core(path),
            k => unreachable!("planned operand {k:?}"),
        }
    }

    /// Whether nothing a script could see happens when an instruction runs later
    /// than it is written, or again.
    pub(super) fn passes(&self, i: Inst) -> bool {
        let inst = &self.f.insts[i];
        if self.exits.is_none() {
            // Two faults must not change their order.
            return matches!(
                inst.op,
                Op::Int(_)
                    | Op::Bool(_)
                    | Op::F32(_)
                    | Op::F64(_)
                    | Op::Null
                    | Op::Str(_)
                    | Op::Box
                    | Op::Literal(..)
                    | Op::Copy
            );
        }
        match &inst.op {
            Op::CallStatic { .. } => false,
            Op::Call | Op::CallDyn => matches!(self.kind(inst.args[0]), Kind::Core(_)),
            op if self.me.dynamic.contains(&i) => routes::reads(op),
            op => exits::repeats(op),
        }
    }

    /// Run the instructions of a route, the last of which is `last`.
    pub(super) fn route(&mut self, block: Block, last: Inst, path: &Path) -> Val {
        let Some(join) = self.go_by_name(block, path, last, self.hints()) else {
            return self.route_by_helper(last, path);
        };
        let regs = self.b.block_params(join).to_vec();
        self.aside(|low| match low.route_by_helper(last, path) {
            // Nothing reads it.
            _ if regs.is_empty() => {
                low.b.ins().jump(join, &[]);
            }
            val => low.join(&val, join),
        });
        self.b.switch_to_block(join);
        if regs.is_empty() {
            return Val::NONE;
        }
        match *self.kind(self.f.insts[last].result) {
            Kind::Val(ty, nullable) => self.build(ty, nullable, &regs),
            _ => Val::NONE,
        }
    }
    /// How many hints the routes up to here have.
    fn hints(&self) -> u32 {
        let last = self.routes.last();
        last.map_or(0, |route| route.hints + route.hinted() as u32)
    }
    fn route_by_helper(&mut self, last: Inst, path: &Path) -> Val {
        let f = self.f;
        let hints = self.hints();
        let mut at = 0;
        let join = self.join;
        let number = |i: Inst| join.map_or(i, |join| join.insts[i.0 as usize]).0;
        let start = path.start.map(|v| self.given(v, &mut at));
        let reads = path.reads.iter().map(|&i| {
            let (name, slot) = match &f.insts[i].op {
                Op::Member(name) => (name.clone(), None),
                Op::LoadSlot { class_id, slot } => {
                    let (name, ty) = &self.mir.classes[*class_id as usize].fields[*slot as usize];
                    let at = Some((*class_id, *slot));
                    // Without a type there is nothing to check.
                    match ty {
                        MirType::Dynamic => (name.clone(), None),
                        _ => (name.clone(), at),
                    }
                }
                op => unreachable!("planned as a read: {op:?}"),
            };
            Read {
                inst: number(i),
                name,
                slot,
            }
        });
        let reads = reads.collect();
        let act = path.act.map(|i| {
            let inst = &f.insts[i];
            let act = match &inst.op {
                Op::Put => {
                    let Kind::Text(name) = self.kind(inst.args[1]).clone() else {
                        unreachable!("planned as a name")
                    };
                    let value = self.given(inst.args[2], &mut at);
                    let shown = may_be_read_only(&name);
                    Act::Put {
                        name,
                        value,
                        shown,
                    }
                }
                Op::Index => {
                    let key = self.given(inst.args[1], &mut at);
                    Act::Index { key }
                }
                Op::Call | Op::CallDyn => {
                    let args = inst.args[1..].iter().map(|&v| self.given(v, &mut at));
                    Act::Call {
                        args: args.collect(),
                    }
                }
                Op::CallHost(host) => {
                    let args = inst.args.iter().map(|&v| self.given(v, &mut at));
                    Act::Host {
                        host: *host,
                        args: args.collect(),
                    }
                }
                op => unreachable!("planned as an act: {op:?}"),
            };
            (number(i), act)
        });
        let check = path.check.map(|i| {
            let check = match f.insts[i].op {
                Op::GuardType(ty) => Check::Guard(self.plan.layouts.ty(ty).filter(|ty| ty.plain())),
                Op::CastNum => match *self.kind(f.insts[i].result) {
                    Kind::Val(ty, _) => Check::Cast(ty),
                    _ => unreachable!("planned as a number"),
                },
                _ => Check::Null,
            };
            (number(i), check)
        });
        let inst = &f.insts[last];
        let result = match *self.kind(inst.result) {
            Kind::Val(ty, nullable) => Some((ty, nullable)),
            _ => None,
        };
        let to = match result {
            Some((Ty::Any, _)) => self.home(inst.result),
            _ => self.iconst(0),
        };
        self.routes.push(Route {
            function: self.source,
            start,
            reads,
            hints,
            act,
            check,
            result,
        });
        let index = self.routes.len() - 1;
        let effect = path.act.filter(|&i| !routes::reads(&f.insts[i].op));
        let go = |low: &mut Self| {
            let index = low.b.ins().iconst(types::I32, index as i64);
            low.helper(
                "hidl_rt_route",
                &[PTR, types::I32, types::I64],
                types::I64,
                &[low.cx, index, to],
            )
        };
        let words = |low: &mut Self| match result {
            Some((Ty::Any, _)) => Val::one(to),
            Some((ty, nullable)) => low.words(ty, nullable, &mut 0),
            None => Val::NONE,
        };
        let Some(i) = effect else {
            let status = go(self);
            self.fault_if(status, Why::Raised, inst.span);
            return words(self);
        };
        let act = &f.insts[i];
        let calls = matches!(act.op, Op::Call | Op::CallDyn);
        if calls {
            self.guard_depth(act.span);
        }
        self.around(i, true, |low| {
            let run = |low: &mut Self| {
                if act.op != Op::Put {
                    low.lend_steps();
                }
                if calls && low.exits.is_none() {
                    let next = low.b.ins().iadd_imm_s(low.depth, 1);
                    low.set_context(next, field::DEPTH);
                }
                go(low)
            };
            if low.exits.is_some() {
                low.exits_around(usize::from(i != last), run);
            } else {
                let status = run(low);
                low.fault_if(status, Why::Raised, act.span);
            }
            if calls {
                low.resume_steps();
            }
            words(low)
        })
    }

    /// Name a host function that only the call of it uses.
    pub(super) fn name_host(&mut self, inst: &InstData, name: &str) -> bool {
        let functions = &self.mir.host_functions;
        let Some(host) = functions.iter().position(|known| known == name) else {
            return false;
        };
        let host = self.b.ins().iconst(types::I32, host as i64);
        let params = [PTR, types::I32];
        self.checked("hidl_rt_host", &params, &[self.cx, host], inst.span);
        true
    }

    /// Run an instruction, or pass its only operand on, by the interpreter's
    /// rules. A result without a type goes to the register `to`.
    fn dynamic(
        &mut self,
        id: Option<Inst>,
        args: &[Value],
        result: Option<(Ty, bool)>,
        to: Option<V>,
        span: Span,
    ) -> Val {
        let mut at = 0;
        let mut operands = Vec::with_capacity(args.len());
        for &a in args {
            operands.push(self.given(a, &mut at));
        }
        let recipe = Dynamic {
            function: id.map_or(FnId(0), |_| self.source),
            inst: id.map(|i| self.join.map_or(i, |join| join.insts[i.0 as usize]).0),
            args: operands,
            result,
            moves: id.is_some_and(|i| moves(&self.f.insts[i].op)),
        };
        let index = self.dynamics.iter().position(|d| *d == recipe);
        let index = index.unwrap_or_else(|| {
            self.dynamics.push(recipe);
            self.dynamics.len() - 1
        });
        let index = self.b.ins().iconst(types::I32, index as i64);
        let register = to.unwrap_or_else(|| self.iconst(0));
        // The interpreter counts what it runs, and names the step of a call.
        let counts = id.is_some_and(|i| !routes::reads(&self.f.insts[i].op));
        if counts {
            self.lend_steps();
        }
        self.checked(
            "hidl_rt_dynamic",
            &[PTR, types::I32, types::I64],
            &[self.cx, index, register],
            span,
        );
        if counts {
            self.resume_steps();
        }
        match (result, to) {
            (_, Some(to)) => Val::one(to),
            (Some((ty, nullable)), None) => self.words(ty, nullable, &mut 0),
            (None, None) => Val::NONE,
        }
    }

    /// An instruction the plan leaves to the interpreter's rules.
    pub(super) fn dynamic_inst(&mut self, id: Inst, inst: &InstData) -> Val {
        if matches!(inst.op, Op::Call | Op::CallDyn) {
            self.guard_depth(inst.span);
        }
        let result = match *self.kind(inst.result) {
            Kind::Val(ty, nullable) => Some((ty, nullable)),
            _ => None,
        };
        let to = matches!(result, Some((Ty::Any, _))).then(|| self.home(inst.result));
        self.around(id, moves(&inst.op), |low| {
            low.dynamic(Some(id), &inst.args, result, to, inst.span)
        })
    }

    /// A value as one without a type.
    pub(super) fn any(&mut self, v: Value, span: Span) -> Val {
        match self.kind(v) {
            Kind::Val(Ty::Any, _) => self.val(v),
            Kind::Null => self.null_of(Ty::Any, false),
            _ => {
                let to = self.fresh();
                self.dynamic(None, &[v], Some((Ty::Any, false)), Some(to), span)
            }
        }
    }

    /// Bring a result without a type home from the registers of the callee,
    /// which the next frame uses again.
    pub(super) fn settle(&mut self, val: Val, inst: &InstData) -> Val {
        if !matches!(self.kind(inst.result), Kind::Val(Ty::Any, _)) {
            return val;
        }
        let home = self.home(inst.result);
        self.move_register(home, val.reg());
        Val::one(home)
    }

    pub(super) fn writes_registers(&self, edge: &Edge) -> bool {
        let params = &self.f.blocks[edge.target].params;
        params
            .iter()
            .any(|&p| matches!(self.kind(p), Kind::Val(Ty::Any, _)))
    }
    /// Write the registers of the parameters an edge leads to.
    pub(super) fn edge_registers(&mut self, edge: &Edge, span: Span) {
        let params = &self.f.blocks[edge.target].params;
        let mut pairs: Vec<(Value, Value)> = edge
            .args
            .iter()
            .copied()
            .zip(params.iter().copied())
            .collect();
        pairs.retain(|&(a, p)| a != p && matches!(self.kind(p), Kind::Val(Ty::Any, _)));
        let single = pairs.len() == 1;
        let mut moves = Vec::new();
        for (a, p) in pairs {
            let home = self.home(p);
            // One of several may be read after it is written, so all of them go
            // through registers of their own.
            let to = if single { home } else { self.fresh() };
            match self.kind(a) {
                Kind::Val(Ty::Any, _) | Kind::Null => {
                    let from = self.any(a, span).reg();
                    self.move_register(to, from);
                }
                _ => {
                    self.dynamic(None, &[a], Some((Ty::Any, false)), Some(to), span);
                }
            }
            if !single {
                moves.push((home, to));
            }
        }
        for (home, from) in moves {
            self.move_register(home, from);
        }
    }
}
