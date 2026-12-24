use crate::{Trap, value::Kind};
use std::{
    marker::PhantomData,
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
};

/// A host reference is valid only in its originating world and timeline.
/// It does not keep its target alive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct Handle<T> {
    pub(crate) key: Key,
    marker: PhantomData<T>,
}

impl<T> Handle<T> {
    /// The handle as register words for compiled code. No live handle is zero.
    #[doc(hidden)]
    pub fn to_bits(self) -> (u64, u32) {
        let Key {
            slot,
            generation,
            branch,
        } = self.key;
        (u64::from(slot) | u64::from(generation) << 32, branch)
    }
    /// Undo [`Self::to_bits`]. Any use of the handle still validates it.
    #[doc(hidden)]
    pub fn from_bits(key: u64, branch: u32) -> Self {
        Self {
            key: Key {
                slot: key as u32,
                generation: (key >> 32) as u32,
                branch,
            },
            marker: PhantomData,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub(crate) struct Key {
    pub slot: u32,
    pub generation: u32,
    // Fits alongside the enum tag. A replay can reuse (slot, generation)
    // without accepting a host reference from the discarded future.
    branch: u32,
}

pub(crate) fn fresh_branch() -> Result<u32, Trap> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| Trap::IdentityExhausted)
}

#[derive(Clone)]
pub(crate) struct Row<T> {
    pub slot: u32,
    /// Of a list, the timeline in which the host watches it. See
    /// [`Heap::watch_list`](crate::Heap::watch_list).
    pub watched: u32,
    pub data: T,
}

// Pages never reallocate. Vacant rows form a per-kind free chain separate
// from the generational handle table, whose slots may change kinds.
// Pages are shared copy-on-write between the live heap and every snapshot
// taken from it: a snapshot clones page pointers, and the first write to a
// shared page copies only that page (WP-5.3).
pub(crate) const PAGE: usize = 64;
#[derive(Clone)]
pub(crate) enum Entry<T> {
    Live(Row<T>),
    Free(Option<u32>),
}
#[derive(Clone)]
pub(crate) struct Slab<T> {
    pages: Vec<Rc<[Entry<T>; PAGE]>>,
    pub free: Option<u32>,
    pub len: usize,
}
impl<T> Default for Slab<T> {
    fn default() -> Self {
        Self {
            pages: vec![],
            free: None,
            len: 0,
        }
    }
}
impl<T> Slab<T> {
    #[inline]
    pub fn entry(&self, i: usize) -> &Entry<T> {
        &self.pages[i / PAGE][i % PAGE]
    }
    /// Whether a write to this row copies its page first, so that what is in it is somewhere else from then on.
    #[inline]
    pub fn is_shared(&self, i: usize) -> bool {
        Rc::strong_count(&self.pages[i / PAGE]) != 1
    }
    /// Visit each page once with its sharing identity and shallow size.
    /// The identity is only meaningful while the page is alive and is never
    /// exposed to scripts (I13).
    pub fn visit_pages(&self, visit: &mut dyn FnMut(usize, usize)) {
        for page in &self.pages {
            visit(
                Rc::as_ptr(page).cast::<()>() as usize,
                size_of::<[Entry<T>; PAGE]>(),
            );
        }
    }
    pub fn live(&self) -> impl Iterator<Item = &T> {
        (0..self.len).filter_map(|i| match self.entry(i) {
            Entry::Live(row) => Some(&row.data),
            Entry::Free(_) => None,
        })
    }
    #[cfg(test)]
    fn is_empty(&self) -> bool {
        (0..self.len).all(|i| matches!(self.entry(i), Entry::Free(_)))
    }
}
impl<T: Clone> Slab<T> {
    #[inline]
    fn cell(&mut self, i: usize) -> &mut Entry<T> {
        &mut Rc::make_mut(&mut self.pages[i / PAGE])[i % PAGE]
    }
    fn prepare(&mut self) -> Result<u32, Trap> {
        if let Some(row) = self.free {
            return Ok(row);
        }
        let row = u32::try_from(self.len).map_err(|_| Trap::HeapLimit)?;
        if self.len.is_multiple_of(PAGE) {
            self.pages.try_reserve(1)?;
            let mut page = Vec::new();
            page.try_reserve_exact(PAGE)?;
            page.resize_with(PAGE, || Entry::Free(None));
            let page: Rc<[Entry<T>]> = Rc::from(page);
            self.pages
                .push(page.try_into().ok().expect("it is as long as a page"));
        }
        Ok(row)
    }
    fn insert(&mut self, index: u32, row: Row<T>) {
        let i = index as usize;
        let len = self.len;
        let cell = self.cell(i);
        let Entry::Free(next) = cell else {
            unreachable!()
        };
        let next = *next;
        *cell = Entry::Live(row);
        self.free = next;
        if len == i {
            self.len += 1;
        }
    }
    fn remove(&mut self, i: usize) -> u32 {
        let next = self.free.replace(i as u32);
        let Entry::Live(row) = std::mem::replace(self.cell(i), Entry::Free(next)) else {
            unreachable!()
        };
        row.slot
    }
}
impl<T> std::ops::Index<usize> for Slab<T> {
    type Output = Row<T>;
    #[inline]
    fn index(&self, i: usize) -> &Row<T> {
        let Entry::Live(row) = self.entry(i) else {
            unreachable!()
        };
        row
    }
}
impl<T: Clone> std::ops::IndexMut<usize> for Slab<T> {
    #[inline]
    fn index_mut(&mut self, i: usize) -> &mut Row<T> {
        let Entry::Live(row) = self.cell(i) else {
            unreachable!()
        };
        row
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Location {
    Occupied(Kind, u32),
    Vacant(Option<u32>),
    Retired,
}

/// Generation tag for generational collection (WP-2.7).
pub(crate) const YOUNG_GEN: u8 = 0;
pub(crate) const OLD_GEN: u8 = 1;

#[derive(Clone)]
pub(crate) struct Slot {
    pub generation: u32,
    branch: u32,
    pub gen_age: u8,
    pub location: Location,
}

#[derive(Clone, Default)]
pub(crate) struct Table {
    pub slots: Vec<Slot>,
    pub free: Option<u32>,
    pub allocations: u64,
}

impl Table {
    #[inline]
    pub fn lookup(&self, kind: Kind, key: Key) -> Result<usize, Trap> {
        let slot = self.slots.get(key.slot as usize).ok_or(Trap::StaleHandle)?;
        match slot.location {
            Location::Occupied(actual, row)
                if slot.generation == key.generation
                    && slot.branch == key.branch
                    && actual == kind =>
            {
                Ok(row as usize)
            }
            _ => Err(Trap::StaleHandle),
        }
    }

    pub fn insert<T, D: Clone>(
        &mut self,
        branch: u32,
        kind: Kind,
        slab: &mut Slab<D>,
        data: D,
    ) -> Result<Handle<T>, Trap> {
        let allocations = self.allocations.checked_add(1).ok_or(Trap::HeapLimit)?;
        if self.free.is_none() {
            u32::try_from(self.slots.len()).map_err(|_| Trap::HeapLimit)?;
            self.slots.try_reserve(1)?;
        }
        let row = slab.prepare()?;
        let location = Location::Occupied(kind, row);
        let (slot, generation) = if let Some(index) = self.free {
            let entry = &mut self.slots[index as usize];
            let Location::Vacant(next) = entry.location else {
                unreachable!("only vacant slots are on the free list")
            };
            self.free = next;
            entry.branch = branch;
            entry.gen_age = YOUNG_GEN;
            entry.location = location;
            (index, entry.generation)
        } else {
            let index = self.slots.len() as u32;
            self.slots.push(Slot {
                generation: 1,
                branch,
                gen_age: YOUNG_GEN,
                location,
            });
            (index, 1)
        };
        let watched = 0;
        slab.insert(
            row,
            Row {
                slot,
                watched,
                data,
            },
        );
        self.allocations = allocations;
        Ok(Handle {
            key: Key {
                slot,
                generation,
                branch,
            },
            marker: PhantomData,
        })
    }

    /// The handle of what is in this slot.
    pub fn handle<T>(&self, slot: u32) -> Handle<T> {
        let Slot {
            generation, branch, ..
        } = self.slots[slot as usize];
        Handle {
            key: Key {
                slot,
                generation,
                branch,
            },
            marker: PhantomData,
        }
    }

    // The caller has resolved the handle before choosing the slab and row.
    pub fn remove<D: Clone>(&mut self, slab: &mut Slab<D>, row: usize) {
        let removed = slab.remove(row);
        let slot = &mut self.slots[removed as usize];
        slot.gen_age = YOUNG_GEN;
        if let Some(generation) = slot.generation.checked_add(1) {
            slot.generation = generation;
            slot.location = Location::Vacant(self.free.replace(removed));
        } else {
            slot.location = Location::Retired;
        }
    }
}

impl<T: Clone> Slab<T> {
    /// Count live and free rows currently within `0..self.len`.
    pub fn counts(&self) -> (usize, usize) {
        let mut live = 0usize;
        let mut free = 0usize;
        for i in 0..self.len {
            match self.entry(i) {
                Entry::Live(_) => live += 1,
                Entry::Free(_) => free += 1,
            }
        }
        (live, free)
    }

    /// Compact live rows toward index 0, updating the handle table via `on_move(slot, new_row)`.
    /// Returns the number of live rows relocated.
    pub fn compact_with(&mut self, mut on_move: impl FnMut(u32, u32)) -> usize {
        let mut write = 0usize;
        let mut moved = 0usize;
        for read in 0..self.len {
            if matches!(self.entry(read), Entry::Live(_)) {
                if write != read {
                    let row = std::mem::replace(self.cell(read), Entry::Free(None));
                    let Entry::Live(data) = row else {
                        unreachable!()
                    };
                    let slot = data.slot;
                    *self.cell(write) = Entry::Live(data);
                    on_move(slot, write as u32);
                    moved += 1;
                }
                write += 1;
            }
        }
        self.len = write;
        self.free = None;
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::List;

    #[test]
    fn exhausted_counter_does_not_consume_a_free_slot() {
        let mut table = Table::default();
        let mut slab = Slab::default();
        let old: Handle<List> = table.insert(1, Kind::List, &mut slab, ()).unwrap();
        table.remove(&mut slab, 0);
        table.allocations = u64::MAX;
        assert_eq!(
            table.insert::<List, _>(2, Kind::List, &mut slab, ()),
            Err(Trap::HeapLimit)
        );
        assert!(slab.is_empty());
        assert_eq!(table.free, Some(old.key.slot));
        assert_eq!(table.allocations, u64::MAX);
        assert_eq!(table.slots.len(), 1);
        assert_eq!(table.slots[0].generation, old.key.generation + 1);
        assert_eq!(table.lookup(Kind::List, old.key), Err(Trap::StaleHandle));
    }

    #[test]
    fn last_generation_retires_instead_of_wrapping() {
        let mut table = Table::default();
        let mut slab = Slab::default();
        let h: Handle<List> = table.insert(1, Kind::List, &mut slab, ()).unwrap();
        assert_eq!(table.lookup(Kind::Object, h.key), Err(Trap::StaleHandle));
        table.slots[0].generation = u32::MAX;
        table.remove(&mut slab, 0);
        let other: Handle<List> = table.insert(1, Kind::List, &mut slab, ()).unwrap();
        assert_ne!(other.key.slot, h.key.slot);
        assert_eq!(table.lookup(Kind::List, h.key), Err(Trap::StaleHandle));
    }
}
