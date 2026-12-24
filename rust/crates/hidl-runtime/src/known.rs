//! Where the slots of class instances are, for compiled code.
//!
//! The way from a handle to its slots goes over the handle table, a page, the
//! page's share count and the row. Compiled code would call a helper for that at
//! every element of a list, so it asks this table first: one entry per handle
//! slot (modulo the size), which names the handle it is about. An entry that
//! names another handle or class says nothing, and the helper answers.
//!
//! The heap owns the table and takes an entry out whenever the slots of that
//! instance move, change their number or lose their class. A snapshot shares
//! every page, after which a write has to copy it first, so that empties the
//! whole table. None of this can be seen by a script.
use crate::{Handle, Object, Text, Value};
use std::cell::Cell;

/// Tells the shape of a record from the tags of classes and cases.
pub const RECORD_TAG: u32 = 1 << 30;

/// One entry, 32 bytes for a cheap index. A `key` of zero is no live handle.
#[repr(C, align(32))]
#[derive(Clone, Copy)]
pub struct Known {
    /// Slot and generation of the handle, as [`Handle::to_bits`] gives them.
    pub key: u64,
    /// Its branch, and in the high half the tag of its class or its case, or
    /// the shape of a record with [`RECORD_TAG`].
    pub kind: u64,
    /// The first slot.
    pub slots: *mut (Text, Value),
}
const EMPTY: Known = Known {
    key: 0,
    kind: 0,
    slots: std::ptr::null_mut(),
};

/// Handle slots past this many share entries.
const MOST: usize = 1 << 20;

#[derive(Default)]
pub(crate) struct KnownSlots {
    entries: Vec<Cell<Known>>,
    /// Whether anything was written since the table was last emptied.
    used: Cell<bool>,
}
impl KnownSlots {
    /// Address and index mask, with room for `handles` where that is sensible.
    #[inline]
    pub fn table(&mut self, handles: usize) -> (*const Known, usize) {
        let size = handles.clamp(64, MOST).next_power_of_two();
        if self.entries.len() < size {
            self.entries = vec![Cell::new(EMPTY); size];
            self.used.set(false);
        }
        (self.entries.as_ptr().cast(), self.entries.len() - 1)
    }
    pub fn learn(&self, h: Handle<Object>, tag: u32, slots: *mut (Text, Value)) {
        let (key, branch) = h.to_bits();
        if let Some(at) = self.at(key as u32) {
            self.used.set(true);
            at.set(Known {
                key,
                kind: u64::from(branch) | u64::from(tag) << 32,
                slots,
            });
        }
    }
    /// The slots of the instance in this handle slot are no longer where, or
    /// what, they were.
    #[inline]
    pub fn forget(&self, slot: u32) {
        if let Some(at) = self.at(slot)
            && at.get().key as u32 == slot
        {
            at.set(EMPTY);
        }
    }
    pub fn forget_all(&self) {
        if self.used.replace(false) {
            self.entries.iter().for_each(|at| at.set(EMPTY));
        }
    }
    #[inline]
    fn at(&self, slot: u32) -> Option<&Cell<Known>> {
        // An empty table has no last index, and `get` finds nothing in it.
        self.entries
            .get(slot as usize & self.entries.len().wrapping_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Heap, Value};

    /// A page both have is copied by the next write, and what was in it goes with the snapshot.
    #[test]
    fn a_page_that_a_snapshot_shares_is_not_known() {
        let mut heap = Heap::with_limit(1 << 20).unwrap();
        let [a, b] = [(); 2].map(|()| heap.alloc_object().unwrap());
        for h in [a, b] {
            heap.set_field(h, "x", Value::Int(1)).unwrap();
        }
        heap.seal_object(a, "Point", None).unwrap();
        heap.known_slots();
        let before = heap.snapshot();
        let slots = heap.object(a).unwrap().slots().as_ptr();
        heap.learn_sealed(a, 5, slots);
        heap.set_field(b, "x", Value::Int(2)).unwrap();
        drop(before);
        let entry = heap.known.at(a.to_bits().0 as u32).unwrap().get();
        assert!(entry.key == 0 || entry.slots.cast_const() == heap.object(a).unwrap().slots().as_ptr());
    }
}
