//! Typed lists and the records they hold.
//!
//! An element is a whole [`hidl_runtime::Value`] in the list's own storage, so
//! numbers and vectors up to three lanes are read and written in place after a
//! bounds check and a tag comparison. The tag is always compared: the host can
//! put any value into a list. Other elements, and every change of the length,
//! go through a helper of [`crate::rt`].
use super::*;
use crate::making::{Making, Part};

impl<M: CraneliftModule> Lower<'_, '_, M> {
    fn element_type(&self, list: Value) -> (Element, Ty) {
        let Kind::Val(Ty::List(el), _) = *self.kind(list) else {
            unreachable!("planned as a list")
        };
        let ty = self.plan.layouts.element(el).expect("planned element");
        (el, ty)
    }
    fn packed(&mut self, ty: Ty) -> V {
        self.iconst(pack_ty(ty))
    }

    /// Address of an element after its bounds check, and the index.
    fn item(&mut self, inst: &InstData, unchecked: bool) -> (V, V) {
        let (_, _, ptr, len) = self.buf_regs(inst.args[0]);
        let index = self.val(inst.args[1]).reg();
        // The proof that the index is inside covers the code of this program,
        // not a method the host put in place of one.
        if !unchecked || self.me.foreign {
            // Unsigned, so a negative index fails the same comparison.
            let out = self
                .b
                .ins()
                .icmp(IntCC::UnsignedGreaterThanOrEqual, index, len);
            if !self.exit_if(out) {
                let (bad, ok) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(bad);
                self.b.ins().brif(out, bad, &[], ok, &[]);
                self.b.switch_to_block(bad);
                self.set_context(index, field::OPERANDS);
                self.set_context(len, field::OPERANDS + 8);
                self.fault(Why::Bounds, inst.span);
                self.b.switch_to_block(ok);
            }
        }
        let offset = self.b.ins().imul_imm_s(index, ITEM as i64);
        (self.b.ins().iadd(ptr, offset), index)
    }

    pub(super) fn list_get(&mut self, inst: &InstData, unchecked: bool) -> Val {
        let (_, ty) = self.element_type(inst.args[0]);
        let (at, _) = self.item(inst, unchecked);
        let slow = |low: &mut Self| {
            let ty = low.packed(ty);
            low.checked(
                "hidl_rt_list_get",
                &[PTR, PTR, types::I64],
                &[low.cx, at, ty],
                inst.span,
            );
        };
        self.load_value(ty, [Region::ItemTag, Region::Item], at, 0, slow)
    }

    pub(super) fn list_set(&mut self, inst: &InstData, unchecked: bool) {
        let (_, ty) = self.element_type(inst.args[0]);
        let val = self.coerce(inst.args[2], ty, false, inst.span);
        let (at, index) = self.item(inst, unchecked);
        let (key, branch, ..) = self.buf_regs(inst.args[0]);
        let regions = [Region::ItemTag, Region::Item];
        self.store_value(ty, &val, regions, at, 0, |low| {
            low.set_words(&val, ty, &mut 0);
            let ty = low.packed(ty);
            low.checked(
                "hidl_rt_list_set",
                &[PTR, types::I64, types::I32, types::I64, types::I64],
                &[low.cx, key, branch, index, ty],
                inst.span,
            );
        });
    }

    fn push(&mut self, list: &Val, item: Value, ty: Ty, span: Span) {
        let val = self.coerce(item, ty, false, span);
        self.set_words(&val, ty, &mut 0);
        self.on_list("hidl_rt_list_push", list, ty, span);
    }
    /// Call a helper that takes a list and a type.
    fn on_list(&mut self, name: &'static str, list: &Val, ty: Ty, span: Span) {
        let Regs::Buf { key, branch, .. } = list.regs else {
            unreachable!("planned as a list")
        };
        let ty = self.packed(ty);
        self.checked(
            name,
            &[PTR, types::I64, types::I32, types::I64],
            &[self.cx, key, branch, ty],
            span,
        );
    }
    pub(super) fn list_push(&mut self, inst: &InstData) -> Val {
        let (_, ty) = self.element_type(inst.args[0]);
        let list = self.val(inst.args[0]);
        self.push(&list, inst.args[1], ty, inst.span);
        Val::NONE
    }
    pub(super) fn list_pop(&mut self, inst: &InstData) -> Val {
        let (_, ty) = self.element_type(inst.args[0]);
        let list = self.val(inst.args[0]);
        self.lend_steps();
        self.on_list("hidl_rt_list_pop", &list, ty, inst.span);
        self.words(ty, false, &mut 0)
    }
    pub(super) fn list_copy(&mut self, inst: &InstData) -> Val {
        let (el, _) = self.element_type(inst.args[0]);
        let list = self.val(inst.args[0]);
        self.on_list("hidl_rt_list_copy", &list, Ty::List(el), inst.span);
        self.words(Ty::List(el), false, &mut 0)
    }

    /// `[a, b, c]`: as many elements as the word buffer takes at once, the
    /// others one by one.
    pub(super) fn list_new(&mut self, inst: &InstData) -> Val {
        let Kind::Val(whole @ Ty::List(el), _) = *self.kind(inst.result) else {
            unreachable!("planned as a list")
        };
        let ty = self.plan.layouts.element(el).expect("planned element");
        let room = crate::rt::WORDS * 8 / word_bytes(ty, self.plan) as usize;
        let (first, rest) = inst.args.split_at(inst.args.len().min(room));
        let mut at = 0;
        for &item in first {
            let val = self.coerce(item, ty, false, inst.span);
            self.set_words(&val, ty, &mut at);
        }
        let code = self.packed(whole);
        let count = self.b.ins().iconst(types::I32, first.len() as i64);
        self.checked(
            "hidl_rt_list_new",
            &[PTR, types::I64, types::I32],
            &[self.cx, code, count],
            inst.span,
        );
        let list = self.words(whole, false, &mut 0);
        for &item in rest {
            self.push(&list, item, ty, inst.span);
        }
        if let (
            false,
            &Regs::Buf {
                key,
                branch,
                ptr,
                len,
            },
        ) = (rest.is_empty(), &list.regs)
        {
            let now = self.helper(
                "hidl_rt_list",
                &[PTR, types::I64, types::I32],
                PTR,
                &[self.cx, key, branch],
            );
            self.b.def_var(ptr, now);
            let now = self.context(types::I64, field::WORDS);
            self.b.def_var(len, now);
        }
        list
    }

    // ---- records ----------------------------------------------------------

    pub(super) fn load_field(&mut self, inst: &InstData, shape: u32, index: u32) -> Val {
        let ty = self.plan.layouts.records[shape as usize].fields[index as usize].1;
        let ty = ty.expect("planned field");
        let val = self.val(inst.args[0]);
        let val = self.present(&val, Why::Invalid, inst.span);
        let Regs::Class { key, branch, ptr } = val.regs else {
            unreachable!("planned as a record")
        };
        let base = self.b.use_var(ptr);
        let offset = (index as usize * SLOT + SLOT_VALUE) as i32;
        self.load_value(ty, [Region::Record; 2], base, offset, |low| {
            let shape = low.b.ins().iconst(types::I32, i64::from(shape));
            let index = low.b.ins().iconst(types::I32, i64::from(index));
            low.checked(
                "hidl_rt_load_field",
                &[PTR, types::I64, types::I32, types::I32, types::I32],
                &[low.cx, key, branch, shape, index],
                inst.span,
            );
        })
    }

    pub(super) fn record(&mut self, inst: &InstData, shape: u32, supplied: Option<u32>) -> Val {
        let mut fields = Vec::new();
        let mut at = 0;
        for pair in inst.args.chunks_exact(2) {
            let Kind::Text(name) = self.kind(pair[0]).clone() else {
                unreachable!("planned as a field name")
            };
            let ty = match *self.kind(pair[1]) {
                Kind::Val(ty, nullable) => Some((ty, nullable)),
                _ => None,
            };
            if let Some((ty, _)) = ty {
                let val = self.val(pair[1]);
                self.set_words(&val, ty, &mut at);
            }
            fields.push((name, ty));
        }
        let recipe = RecordRecipe {
            shape,
            supplied,
            fields,
        };
        let known = self.literals.iter().position(|r| *r == recipe);
        let index = known.unwrap_or_else(|| {
            self.literals.push(recipe);
            self.literals.len() - 1
        });
        let index = self.b.ins().iconst(types::I32, index as i64);
        self.checked(
            "hidl_rt_record",
            &[PTR, types::I32],
            &[self.cx, index],
            inst.span,
        );
        self.words(Ty::Record(shape), false, &mut 0)
    }

    /// Make the instance of a constructor, once all its values are known.
    pub(super) fn make(&mut self, making: &Making, span: Span) -> Val {
        let mut at = 0;
        let mut parts = Vec::with_capacity(making.parts.len());
        for part in &making.parts {
            parts.push(match part {
                Part::Cell(None) => Part::Cell(None),
                Part::Cell(Some(v)) => Part::Cell(Some(self.given(*v, &mut at))),
                Part::Field(slot, v) => Part::Field(*slot, self.given(*v, &mut at)),
                Part::Method(name, id, cells) => Part::Method(name.clone(), *id, cells.clone()),
            });
        }
        self.makings.push((making.class, parts));
        let index = (self.makings.len() - 1) as i64;
        let index = self.b.ins().iconst(types::I32, index);
        self.checked("hidl_rt_make", &[PTR, types::I32], &[self.cx, index], span);
        self.words(Ty::Class(making.class), false, &mut 0)
    }
}
