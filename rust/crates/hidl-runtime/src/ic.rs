//! Inline caches for dynamic field access and interface method dispatch.
//!
//! Each dynamic call or field-access site keeps the last hidden class / shape
//! seen and its resolved slot index (or method function ID). Both the VM and
//! native tiers share this structure so hot dynamic sites avoid repeated scans.

use crate::{Fields, Text, Value};

/// Monomorphic inline cache entry for a single dynamic field or method site.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IcSlot {
    /// Cached shape/hidden-class identity (None for unsealed dynamic objects).
    pub shape: Option<Text>,
    /// Cached field index within `Fields.0`, or cached method table slot.
    pub slot_index: u32,
    /// Number of cache hits observed at this site.
    pub hits: u64,
    /// Number of cache misses (shape mismatch or slot invalidation) at this site.
    pub misses: u64,
}

impl IcSlot {
    /// Create an empty, cold inline cache slot.
    pub const fn new() -> Self {
        Self {
            shape: None,
            slot_index: 0,
            hits: 0,
            misses: 0,
        }
    }

    /// Look up `name` in `fields` using this inline cache slot.
    ///
    /// Fast path: if the cached shape matches `fields.shape()` (or both are
    /// unsealed) and the entry at `slot_index` has key `name`, return it
    /// directly and increment `hits`. Slow path: scan `fields`, update the
    /// cache with the resolved shape and index, and increment `misses`.
    #[inline]
    pub fn lookup_field<'a>(&mut self, fields: &'a Fields, name: &str) -> Option<&'a Value> {
        let shape_matches = match (&self.shape, &fields.1) {
            (Some(cached), Some(actual)) => cached.shares_storage(actual) || cached == actual,
            (None, None) => true,
            _ => false,
        };
        if shape_matches
            && let Some((key, value)) = fields.0.get(self.slot_index as usize)
            && key.as_str() == name
        {
            self.hits = self.hits.saturating_add(1);
            return Some(value);
        }
        self.misses = self.misses.saturating_add(1);
        for (i, (key, value)) in fields.0.iter().enumerate() {
            if key.as_str() == name {
                self.shape = fields.1.clone();
                self.slot_index = i as u32;
                return Some(value);
            }
        }
        None
    }

    /// Look up an interned [`Text`] key in `fields` using this inline cache slot,
    /// comparing pointer identity first before falling back to string equality.
    #[inline]
    pub fn lookup_field_interned<'a>(
        &mut self,
        fields: &'a Fields,
        name: &Text,
    ) -> Option<&'a Value> {
        let shape_matches = match (&self.shape, &fields.1) {
            (Some(cached), Some(actual)) => cached.shares_storage(actual) || cached == actual,
            (None, None) => true,
            _ => false,
        };
        if shape_matches
            && let Some((key, value)) = fields.0.get(self.slot_index as usize)
            && (key.shares_storage(name) || key.as_str() == name.as_str())
        {
            self.hits = self.hits.saturating_add(1);
            return Some(value);
        }
        self.misses = self.misses.saturating_add(1);
        for (i, (key, value)) in fields.0.iter().enumerate() {
            if key.shares_storage(name) || key.as_str() == name.as_str() {
                self.shape = fields.1.clone();
                self.slot_index = i as u32;
                return Some(value);
            }
        }
        None
    }

    /// Look up a cached interface method slot for `shape`.
    #[inline]
    pub fn lookup_method(&mut self, shape: Option<&Text>) -> Option<u32> {
        let matches = match (&self.shape, shape) {
            (Some(cached), Some(actual)) => cached.shares_storage(actual) || cached == actual,
            (None, None) => true,
            _ => false,
        };
        if matches && (self.hits > 0 || self.misses > 0) {
            self.hits = self.hits.saturating_add(1);
            return Some(self.slot_index);
        }
        self.misses = self.misses.saturating_add(1);
        None
    }

    /// Populate this cache slot for a resolved interface method dispatch.
    #[inline]
    pub fn update_method(&mut self, shape: Option<Text>, method_fn_id: u32) {
        self.shape = shape;
        self.slot_index = method_fn_id;
    }

    /// Clear cached shape and counters.
    pub fn reset(&mut self) {
        self.shape = None;
        self.slot_index = 0;
        self.hits = 0;
        self.misses = 0;
    }
}

/// Aggregate inline cache statistics across a VM module or world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IcStats {
    pub sites: usize,
    pub hits: u64,
    pub misses: u64,
}

impl IcStats {
    /// Summarize a slice of [`IcSlot`] entries.
    pub fn from_slots(slots: &[IcSlot]) -> Self {
        let mut stats = Self {
            sites: slots.len(),
            hits: 0,
            misses: 0,
        };
        for slot in slots {
            stats.hits = stats.hits.saturating_add(slot.hits);
            stats.misses = stats.misses.saturating_add(slot.misses);
        }
        stats
    }

    /// Hit ratio in `[0.0, 1.0]`, or `0.0` when no lookups have occurred.
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits.saturating_add(self.misses);
        if total == 0 {
            0.0
        } else {
            self.hits as f64 / total as f64
        }
    }
}
