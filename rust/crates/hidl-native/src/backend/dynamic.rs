//! Values without a type, which functions of behaviours read from the host.
//!
//! Such a value stays in a register of the interpreter and compiled code holds
//! its number. Every frame claims a window of registers and every value has its
//! own place in it, so a register is written where its value is defined and
//! nowhere else. A join has one as well, written on the edges that lead there.
//! Compiled code has no addresses in the window: [`crate::rt::hidl_rt_dynamic`]
//! runs the operations on these values by the interpreter's rules.
use super::*;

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
        if self.me.dynamic.is_empty() && !result && !self.me.kinds.iter().any(any) {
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

    /// Run an instruction, or pass its only operand on, by the interpreter's
    /// rules. A result without a type goes to the register `to`.
    fn dynamic(
        &mut self,
        id: Option<Inst>,
        args: &[Value],
        result: Option<Ty>,
        to: Option<V>,
        span: Span,
    ) -> Val {
        let mut at = 0;
        let mut operands = Vec::with_capacity(args.len());
        for &a in args {
            operands.push(match self.kind(a).clone() {
                Kind::Val(ty, nullable) => {
                    let val = self.val(a);
                    self.set_words(&val, ty, &mut at);
                    Operand::Value(ty, nullable)
                }
                Kind::Null => Operand::Null,
                Kind::Text(text) => Operand::Text(text),
                Kind::Func(id) => Operand::Func(id),
                Kind::Core(path) => Operand::Core(path),
                k => unreachable!("planned operand {k:?}"),
            });
        }
        let recipe = Dynamic {
            function: id.map_or(FnId(0), |_| self.id),
            inst: id.map(|i| i.0),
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
        if id.is_some() {
            self.lend_steps();
        }
        self.checked(
            "hidl_rt_dynamic",
            &[PTR, types::I32, types::I64],
            &[self.cx, index, register],
            span,
        );
        if id.is_some() {
            self.resume_steps();
        }
        match (result, to) {
            (_, Some(to)) => Val::one(to),
            (Some(ty), None) => self.words(ty, false, &mut 0),
            (None, None) => Val::NONE,
        }
    }

    /// An instruction the plan leaves to the interpreter's rules.
    pub(super) fn dynamic_inst(&mut self, id: Inst, inst: &InstData) -> Val {
        if matches!(inst.op, Op::Call | Op::CallDyn) {
            self.guard_depth(inst.span);
        }
        let result = match *self.kind(inst.result) {
            Kind::Val(ty, _) => Some(ty),
            _ => None,
        };
        let to = (result == Some(Ty::Any)).then(|| self.home(inst.result));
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
                self.dynamic(None, &[v], Some(Ty::Any), Some(to), span)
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
                    self.dynamic(None, &[a], Some(Ty::Any), Some(to), span);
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
