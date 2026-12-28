//! Cold paths for paused inspection and expression recovery. No C5 dependency.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionError {
    NotPaused,
    NotExpression,
    Rejected(Reason),
    /// The replacement was applied. Continued execution stopped again.
    Execution(Trap),
}

/// A frame at the actual call or fault instruction. Line and UTF-8 byte
/// column are one-based. Registers are the live physical register file.
#[derive(Debug)]
pub struct FrameView<'a> {
    pub frame: &'a Frame,
    pub registers: &'a [Value],
    pub function: &'a str,
    pub path: &'a str,
    pub line: usize,
    pub column: usize,
    pub expression: &'a str,
}

impl Vm {
    pub fn paused_frame(&self, index: usize) -> Option<FrameView<'_>> {
        if self.status != Status::Paused {
            return None;
        }
        let frame = self.frames.get(index)?;
        let entry = self.program.entry(frame.function)?;
        let site = entry.debug_info.get(frame.pc as usize)?;
        let file = &self.program.mir().files[Source(site.file as u32)];
        let prefix = file.text.get(..site.span.start)?;
        Some(FrameView {
            frame,
            // Compiled code keeps its own in the machine's.
            registers: self.registers(index).unwrap_or_default(),
            function: &entry.name,
            path: &file.path,
            line: 1 + prefix.matches('\n').count(),
            column: 1 + prefix.rsplit('\n').next()?.len(),
            expression: site.span.text(&file.text)?,
        })
    }

    /// Path and line of what failed. A fault inside of `own`, a file of the host's, is told with the call that led
    /// there, which is the line somebody can mend.
    pub fn fault_place(&self, own: &str) -> Option<(&str, usize)> {
        let fault = self.fault.as_ref()?;
        let files = &self.program.mir().files;
        let of = |site: &Site| {
            let file = &files[Source(site.file as u32)];
            let line = 1 + file.text.get(..site.span.start)?.matches('\n').count();
            Some((file.path.as_str(), line))
        };
        let first = of(&fault.site)?;
        if first.0 != own {
            return Some(first);
        }
        let mut callers = fault.trace.iter().rev().filter_map(|frame| {
            let entry = self.program.entry(frame.function)?;
            of(entry.debug_info.get(frame.pc as usize)?)
        });
        callers.find(|place| place.0 != own).or(Some(first))
    }

    pub(super) fn log_fault(&mut self) {
        let Some(fault) = &self.fault else { return };
        let source = &self.program.mir().files[Source(fault.site.file as u32)];
        let message = format!("{}:{}: {}", source.path, fault.line, fault.reason.code());
        #[cfg(feature = "bindings")]
        if let Reason::Host { name, route, error } = &fault.reason {
            self.logs
                .push(format!("{message} {route:?} {name} {error:?}"));
            return;
        }
        self.logs.push(message);
    }

    // Emitter order is each block's instructions followed by its terminator.
    // Recover the verified result type even for specialized register opcodes.
    // No register can be patched arbitrarily. Stores, branches, entry checks,
    // internal record-validation predicates and budget checks have no action.
    pub(super) fn expression_result(&self, frame: &Frame) -> Option<(Reg, Type)> {
        let emitted = self.program.entry(frame.function)?;
        let pc = frame.pc as usize;
        let dest = match emitted.code.get(pc)? {
            Code::Binary(d, ..)
            | Code::AddInt(d, ..)
            | Code::SubInt(d, ..)
            | Code::MulInt(d, ..)
            | Code::EqInt(d, ..)
            | Code::NeInt(d, ..)
            | Code::LtInt(d, ..)
            | Code::LeInt(d, ..)
            | Code::GtInt(d, ..)
            | Code::GeInt(d, ..)
            | Code::CheckBool(d, ..)
            | Code::GuardType(d, ..)
            | Code::Global(d, ..)
            | Code::Member(d, ..)
            | Code::Function(d, ..)
            | Code::Not(d, ..)
            | Code::AddF32(d, ..)
            | Code::SubF32(d, ..)
            | Code::MulF32(d, ..)
            | Code::DivF32(d, ..)
            | Code::AddF64(d, ..)
            | Code::SubF64(d, ..)
            | Code::MulF64(d, ..)
            | Code::DivF64(d, ..)
            | Code::LoadSlot(d, ..)
            | Code::BufLoad(d, ..)
            | Code::VariantPayload(d, ..)
            | Code::CallStatic { dst: d, .. } => *d,
            Code::Eval {
                dst,
                op:
                    Op::Index
                    | Op::ListGet { .. }
                    | Op::ListPop
                    | Op::IndexFromEnd
                    | Op::Slice { .. }
                    | Op::Tuple
                    | Op::Neg
                    | Op::Format
                    | Op::Written
                    | Op::Sides(_)
                    | Op::ConvertUnit
                    | Op::Call
                    | Op::CallDyn
                    | Op::Yield
                    | Op::Closure(_)
                    | Op::Beside(_)
                    | Op::ReadCell
                    | Op::Record(_)
                    | Op::PartialRecord(_, _)
                    | Op::Materialize(_),
                ..
            } => *dst,
            _ => return None,
        };
        let f = &self.program.mir().functions[frame.function];
        let mut index = pc;
        for block in f.blocks.values() {
            if let Some(&inst) = block.insts.get(index) {
                let ty = f.values[f.insts[inst].result].ty;
                return ty.public().then_some((dest, ty));
            }
            index = index.checked_sub(block.insts.len() + 1)?;
        }
        None
    }

    pub fn patch_type(&self) -> Option<Type> {
        if self.status != Status::Paused {
            return None;
        }
        self.patch.map(|(_, ty)| ty)
    }

    /// Supply exactly one checked result, without retrying the expression
    /// or refunding its cost. A second fault follows normal profile policy.
    pub fn patch_value(&mut self, value: Value) -> std::result::Result<Value, ActionError> {
        if self.status != Status::Paused {
            return Err(ActionError::NotPaused);
        }
        let (dst, ty) = self.patch.ok_or(ActionError::NotExpression)?;
        self.guard(&value, ty).map_err(ActionError::Rejected)?;
        let program = self.program.clone();
        let initializing = program
            .mir()
            .initializers
            .contains(&self.frames[0].function);
        let frame = self.frames.last_mut().unwrap();
        self.regs[frame.base + dst as usize] = value;
        frame.pc += 1;
        self.status = Status::Ready;
        self.patch = None;
        self.fault = None;
        let ended = self.run(&program);
        let result = self.concluded(ended).map_err(ActionError::Execution)?;
        if !initializing || self.fault.is_some() {
            return Ok(result);
        }
        self.initialized += 1;
        self.initialize().map_err(ActionError::Execution)?;
        if self.fault.is_none()
            && let Some((id, args)) = self.deferred_entry.take()
        {
            return self.call(id, &args).map_err(ActionError::Execution);
        }
        Ok(Value::Null)
    }
}
