//! One hook of many instances, one call right after the other.
//!
//! All of them share a context, and what an instance captured is noted in words
//! ahead of time, see [`hidl_runtime::vm::hooks`]. What is left for each is to
//! copy a few words and to find where the slots of its objects are.
use super::*;
use hidl_runtime::vm::hooks::{HookCalls, HookRow, HookRows};

/// The words of a captured value in a row. None for a type whose addresses
/// change without anybody hearing of it.
fn noted(ty: Ty) -> Option<usize> {
    match ty {
        // Slot and generation, and the branch.
        Ty::Class(_) | Ty::Any => Some(2),
        ty => ty.plain().then(|| crate::plan::words(ty)),
    }
}

impl NativeCode {
    pub(super) fn call_hooks(
        &self,
        vm: &mut Vm,
        calls: &mut HookCalls<'_>,
    ) -> Option<NativeOutcome> {
        if self.counts || !vm.is_initialized() || self.uses_core && !vm.has_core() {
            return None;
        }
        let (mut context, outermost) = self.context(vm, std::ptr::null_mut())?;
        let registers = vm.open_registers();
        let mut rows = vm.take_hook_rows();
        let outcome = self.each(vm, &mut context, calls, &mut rows);
        vm.give_hook_rows(rows);
        vm.close_registers(registers);
        if outermost {
            *vm.native_stack_limit() = 0;
        }
        outcome
    }

    fn each(
        &self,
        vm: &mut Vm,
        context: &mut JitContext,
        calls: &mut HookCalls<'_>,
        rows: &mut HookRows,
    ) -> Option<NativeOutcome> {
        let mut words = [0u64; WORDS];
        let mut results = [0u64; WORDS];
        let first = vm.claim_registers(0);
        // The function the arguments in `words` are for, how many words they
        // take, and the first register behind them.
        let mut ready = None;
        while let Some(&instance) = calls.instances.get(calls.next) {
            if vm.hook_time() != rows.made {
                return None;
            }
            if let Some(&later) = calls.instances.get(calls.next + ahead::AHEAD) {
                self.fetch_ahead(context, rows, calls.hook, later);
            }
            let (key, branch) = instance.to_bits();
            let noted = rows.rows[calls.hook as usize].get(key as u32 as usize);
            let noted = noted.filter(|row| row.key == key && row.branch == branch);
            let row = match noted {
                Some(&row) => row,
                None => self.note(vm, rows, instance, calls)?,
            };
            let id = FnId(row.function);
            let (code, entry) = self.entries.get(row.function as usize)?.as_ref()?;
            let steps = u64::from(entry.steps);
            if steps != 0 && context.steps.saturating_add(steps) > context.step_limit {
                return None;
            }
            let (mut at, registers) = match ready {
                Some((function, at, registers)) if function == row.function => (at, registers),
                _ => {
                    if calls.args.len() != entry.params.len()
                        || entry.math && !vm.has_math()
                        || !vm.runs_native(id)
                    {
                        return None;
                    }
                    let mut at = 0;
                    vm.release_registers(first);
                    for (v, &ty) in calls.args.iter().zip(&entry.params) {
                        if !self.layouts.write(vm, v, ty, &mut words, &mut at) {
                            return None;
                        }
                    }
                    let registers = vm.claim_registers(0);
                    // The function may change a value without a type in its
                    // register, and slots of an instance move.
                    if entry.params.iter().all(|ty| ty.plain()) {
                        ready = Some((row.function, at, registers));
                    }
                    (at, registers)
                }
            };
            vm.release_registers(registers);
            let mut from = row.words as usize;
            let mut lives = false;
            for &ty in &entry.captured {
                match ty {
                    Ty::Class(class) => {
                        let (key, branch) = (rows.words[from], rows.words[from + 1]);
                        words[at] = key;
                        words[at + 1] = branch;
                        words[at + 2] = self.whereabouts(vm, context, key, branch, class)?;
                        // Only instances that are there have their slots somewhere.
                        lives |= key == row.key && branch as u32 == row.branch;
                        from += 2;
                        at += 3;
                    }
                    Ty::Any => {
                        let cell = Handle::<Cell>::from_bits(
                            rows.words[from],
                            rows.words[from + 1] as u32,
                        );
                        let content = vm.heap().cell(cell).ok()?.clone();
                        let register = vm.claim_registers(1);
                        *vm.register(register) = content;
                        words[at] = register as u64;
                        from += 2;
                        at += 1;
                    }
                    ty => {
                        let count = crate::plan::words(ty);
                        words[at..at + count].copy_from_slice(&rows.words[from..from + count]);
                        from += count;
                        at += count;
                    }
                }
            }
            if !lives && !vm.heap().is_object(instance) {
                return None;
            }
            let owner = (calls.owner)(calls.next);
            vm.set_current_owner(owner);
            // SAFETY: as for the call in `run`. The context is that of this
            // machine, and nothing changed what it points to since the last
            // call, or `hook_time` would be another. The results have words of
            // their own, so those of the arguments stay for the next call.
            let status = unsafe {
                code(
                    context,
                    words.as_ptr(),
                    results.as_mut_ptr(),
                    context.depth,
                )
            };
            if vm.leaving() {
                return Some(NativeOutcome::Left);
            }
            vm.set_steps(context.steps);
            if status != 0 {
                let (reason, site) = self.fault(status, context);
                return Some(NativeOutcome::Fault(reason, site));
            }
            calls.next += 1;
        }
        None
    }

    /// Where the slots of an instance are, most often from the table that
    /// compiled code uses itself. Nothing if it is no longer of that class.
    #[inline]
    fn whereabouts(
        &self,
        vm: &mut Vm,
        context: &JitContext,
        key: u64,
        branch: u64,
        class: u32,
    ) -> Option<u64> {
        let absent = ABSENT.as_ptr() as u64;
        if key == 0 {
            return Some(absent);
        }
        let at = (key as u32 as usize * size_of::<Known>()) & context.known_mask as usize;
        // SAFETY: the mask keeps the offset within the table, which `find_known`
        // got from the heap of this machine and gets again when it grows.
        let known = unsafe { *context.known.byte_add(at) };
        if known.key == key && known.kind == (branch | u64::from(CLASS_TAG | class) << 32) {
            return Some(known.slots as u64);
        }
        let h = Handle::from_bits(key, branch as u32);
        let slots = self.layouts.slots(vm, h, class);
        // An instance may have lost its class.
        let is = || vm.check_type(&Value::Object(h), MirType::Class(class));
        (slots != absent || is().is_ok()).then_some(slots)
    }

    /// Look up what a hook of an instance leads to. Nothing if it cannot be
    /// noted, or if this code has no function for it.
    #[cold]
    fn note(
        &self,
        vm: &mut Vm,
        rows: &mut HookRows,
        instance: Handle<Object>,
        calls: &HookCalls<'_>,
    ) -> Option<HookRow> {
        let closure = vm.hook(instance, calls.hook).ok()??;
        let id = vm.target(closure).filter(|&id| vm.runs_native(id))?;
        let (_, entry) = self.entries.get(id.0 as usize)?.as_ref()?;
        let cells = vm.heap().closure(closure).ok()?.captures.clone();
        if cells.len() != entry.captured.len() {
            return None;
        }
        let start = rows.words.len();
        let mut words: SmallVec<[u64; 16]> = SmallVec::new();
        for (&cell, &ty) in cells.iter().zip(&entry.captured) {
            let count = noted(ty)?;
            let content = vm.heap().cell(cell).ok()?.clone();
            match (ty, content) {
                (Ty::Any, _) => {
                    let (key, branch) = cell.to_bits();
                    words.extend([key, u64::from(branch)]);
                }
                (Ty::Class(_), Value::Null) => words.extend([0, 0]),
                (Ty::Class(class), v @ Value::Object(h)) => {
                    if vm.check_type(&v, MirType::Class(class)).is_err() {
                        return None;
                    }
                    let (key, branch) = h.to_bits();
                    words.extend([key, u64::from(branch)]);
                }
                (ty, v) => {
                    let mut plain = [0; WORDS];
                    let mut at = 0;
                    if !write_plain(&v, ty, &mut plain, &mut at) || at != count {
                        return None;
                    }
                    words.extend_from_slice(&plain[..count]);
                }
            }
        }
        rows.words.extend(words);
        let ahead = self.note_ahead(vm, rows, instance, id);
        let (key, branch) = instance.to_bits();
        let row = HookRow {
            key,
            branch,
            function: id.0,
            words: u32::try_from(start).ok()?,
            ahead,
        };
        let rows = &mut rows.rows[calls.hook as usize];
        let slot = key as u32 as usize;
        if rows.len() <= slot {
            rows.resize(slot + 1, HookRow::default());
        }
        rows[slot] = row;
        Some(row)
    }
}
