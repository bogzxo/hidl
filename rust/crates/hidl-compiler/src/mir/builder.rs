use super::*;
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
struct State {
    sealed: bool,
    // Distinguish a branch whose two arms have the same destination.
    preds: Vec<(Block, usize)>,
    defs: BTreeMap<Var, Value>,
    incomplete: Vec<(Var, usize)>,
}

/// Demand-driven sealed-block SSA. Explicit join operands precede local
/// parameters. A loop header stays open until its last back edge is known.
pub struct Builder {
    function: Function,
    states: PrimaryMap<Block, State>,
    vars: PrimaryMap<Var, Type>,
    /// The variables that parameters were made for.
    own: BTreeMap<Value, Var>,
    /// The place in the source that everything gets, where that isn't its own one.
    pub only: Option<Span>,
}

impl Builder {
    pub fn new(function: Function) -> Result<Self> {
        if !function.blocks.is_empty() || !function.insts.is_empty() || !function.values.is_empty()
        {
            return Err("builder expects an empty signature");
        }
        let mut this = Self {
            function,
            states: PrimaryMap::new(),
            vars: PrimaryMap::new(),
            own: BTreeMap::new(),
            only: None,
        };
        let entry = this.block();
        for ty in this.function.params.clone() {
            this.param(entry, ty)?;
        }
        for cell in this.function.captures.clone() {
            this.param(entry, Type::Cell(cell))?;
        }
        this.seal(entry)?;
        Ok(this)
    }
    pub fn function(&self) -> &Function {
        &self.function
    }
    pub fn block(&mut self) -> Block {
        self.states.push(State::default());
        self.function.blocks.push(BlockData::default())
    }
    pub fn var(&mut self, ty: Type) -> Var {
        self.vars.push(ty)
    }
    pub fn var_type(&self, var: Var) -> Option<Type> {
        self.vars.get(var).copied()
    }
    pub fn ty(&self, value: Value) -> Result<Type> {
        self.function
            .values
            .get(value)
            .map(|v| v.ty)
            .ok_or("unknown value")
    }
    /// What gives a value, if it is an instruction.
    pub fn op(&self, value: Value) -> Option<&Op> {
        match self.function.values.get(value)?.def {
            Def::Inst(id) => Some(&self.function.insts[id].op),
            Def::Param(..) => None,
        }
    }
    /// The same with what it was made of.
    pub fn made(&self, value: Value) -> Option<(&Op, &Args)> {
        match self.function.values.get(value)?.def {
            Def::Inst(id) => Some((&self.function.insts[id].op, &self.function.insts[id].args)),
            Def::Param(..) => None,
        }
    }
    pub fn param(&mut self, block: Block, ty: Type) -> Result<Value> {
        let s = self.states.get(block).ok_or("unknown block")?;
        if s.sealed || !s.preds.is_empty() || !s.incomplete.is_empty() {
            return Err("declare explicit parameters before incoming edges");
        }
        Ok(self.append(block, ty))
    }
    /// Change the type of a declared parameter that nothing passes or reads yet.
    pub fn retype(&mut self, param: Value, ty: Type) -> Result<()> {
        let value = &mut self.function.values[param];
        let Def::Param(block, _) = value.def else {
            return Err("not a block parameter");
        };
        if !self.states[block].preds.is_empty() {
            return Err("retype a parameter before incoming edges");
        }
        value.ty = ty;
        Ok(())
    }
    fn append(&mut self, block: Block, ty: Type) -> Value {
        let params = &mut self.function.blocks[block].params;
        let v = self.function.values.push(ValueData {
            ty,
            def: Def::Param(block, params.len() as u32),
        });
        params.push(v);
        v
    }
    fn open(&self, block: Block) -> Result<()> {
        let b = self.function.blocks.get(block).ok_or("unknown block")?;
        if b.end.is_some() {
            return Err("already terminated");
        }
        Ok(())
    }
    pub fn emit(
        &mut self,
        block: Block,
        op: Op,
        args: &[Value],
        ty: Type,
        span: Span,
    ) -> Result<Value> {
        self.open(block)?;
        for &v in args {
            self.ty(v)?;
        }
        let def = Def::Inst(self.function.insts.next_key());
        let result = self.function.values.push(ValueData { ty, def });
        let effects = op.effects(ty, args.iter().map(|&v| self.function.values[v].ty));
        let inst = self.function.insts.push(InstData {
            op,
            args: Args::from_slice(args),
            result,
            span: self.only.unwrap_or(span),
            effects,
        });
        self.function.blocks[block].insts.push(inst);
        Ok(result)
    }
    pub fn end(&mut self, block: Block, term: Term, span: Span) -> Result<()> {
        self.open(block)?;
        for edge in term.edges() {
            let s = self.states.get(edge.target).ok_or("unknown destination")?;
            if s.sealed {
                return Err("edge added after sealing");
            }
            let p = &self.function.blocks[edge.target].params;
            if edge.args.len() + s.incomplete.len() != p.len() {
                return Err("wrong explicit argument count");
            }
            for (&arg, &param) in edge.args.iter().zip(p) {
                if self.ty(arg)? != self.ty(param)? {
                    return Err("wrong explicit argument type");
                }
            }
        }
        for (i, e) in term.edges().iter().enumerate() {
            self.states[e.target].preds.push((block, i));
        }
        let effects = term.effects();
        self.function.blocks[block].end = Some(Terminator {
            term,
            span: self.only.unwrap_or(span),
            effects,
        });
        Ok(())
    }
    pub fn write(&mut self, block: Block, var: Var, value: Value) -> Result<()> {
        self.open(block)?;
        if self.vars.get(var) != Some(&self.ty(value)?) {
            return Err("variable type mismatch");
        }
        self.states[block].defs.insert(var, value);
        Ok(())
    }
    pub fn read(&mut self, block: Block, var: Var) -> Result<Value> {
        self.open(block)?;
        let mut todo = vec![];
        let value = self.find(block, var, &mut todo)?;
        self.complete(todo)?;
        Ok(value)
    }
    pub fn seal(&mut self, block: Block) -> Result<()> {
        let s = self.states.get_mut(block).ok_or("unknown block")?;
        if s.sealed {
            return Err("already sealed");
        }
        if s.preds.is_empty() && block != Block(0) {
            return Err("unreachable block");
        }
        s.sealed = true;
        let todo = std::mem::take(&mut s.incomplete)
            .into_iter()
            .map(|(v, i)| (block, v, i))
            .collect();
        self.complete(todo)
    }
    // Install a parameter before following predecessors, so even a self
    // edge resolves to an existing definition. Single-predecessor chains
    // are compressed without consuming the host stack.
    fn find(
        &mut self,
        mut b: Block,
        var: Var,
        todo: &mut Vec<(Block, Var, usize)>,
    ) -> Result<Value> {
        let ty = *self.vars.get(var).ok_or("unknown variable")?;
        let mut chain = vec![];
        let value = loop {
            let s = &self.states[b];
            if let Some(&v) = s.defs.get(&var) {
                break v;
            }
            if s.sealed && s.preds.is_empty() {
                return Err("variable read before definition");
            }
            if s.sealed && s.preds.len() == 1 {
                if chain.len() >= self.states.len() {
                    return Err("unreachable predecessor cycle");
                }
                chain.push(b);
                b = s.preds[0].0;
                continue;
            }
            let index = self.function.blocks[b].params.len();
            let v = self.append(b, ty);
            self.own.insert(v, var);
            let s = &mut self.states[b];
            s.defs.insert(var, v);
            if s.sealed {
                todo.push((b, var, index));
            } else {
                s.incomplete.push((var, index));
            }
            break v;
        };
        for p in chain {
            self.states[p].defs.insert(var, value);
        }
        Ok(value)
    }
    fn complete(&mut self, mut todo: Vec<(Block, Var, usize)>) -> Result<()> {
        while let Some((b, var, index)) = todo.pop() {
            for i in 0..self.states[b].preds.len() {
                let (pred, arm) = self.states[b].preds[i];
                let arg = self.find(pred, var, &mut todo)?;
                let end = self.function.blocks[pred]
                    .end
                    .as_mut()
                    .ok_or("missing predecessor")?;
                let args = &mut end.term.edges_mut()[arm].args;
                // Multiple incomplete reads may be completed in reverse order.
                if args.len() <= index {
                    args.resize(index + 1, Value(u32::MAX));
                }
                args[index] = arg;
            }
        }
        Ok(())
    }
    /// The parameters made for variables, by the variable they are for.
    pub fn own(&self) -> &BTreeMap<Value, Var> {
        &self.own
    }
    pub fn finish(self) -> Result<Function> {
        for (b, s) in self.states.iter() {
            if !s.sealed || self.function.blocks[b].end.is_none() {
                return Err("unsealed or unterminated block");
            }
            if self.function.blocks[b]
                .end
                .iter()
                .flat_map(|t| t.term.edges())
                .any(|e| e.args.iter().any(|v| v.0 == u32::MAX))
            {
                return Err("incomplete argument");
            }
        }
        Ok(self.function)
    }
}
