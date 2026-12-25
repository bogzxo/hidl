//! Memory that the next instances of a hook need, fetched while others run.
//!
//! A small script waits for memory more than it calculates. `me.body.velocity`
//! leads over four objects, each of which says where the next one is, so the
//! processor can only wait for one after the other. Where all of that lies
//! hardly ever changes, so it is noted once per instance, and a hook of many
//! instances asks for it a few instances ahead.
//!
//! What is noted is only ever a hint: nothing is read through it, and an
//! address that no longer means anything costs a little time and nothing else.
use super::*;
use hidl_compiler::{
    gameplay::Lifecycle,
    mir::{Function, Module, Op as MirOp},
};
use hidl_runtime::vm::hooks::HookRows;
use std::collections::BTreeSet;

/// How many instances ahead. Memory takes about as long as one or two small
/// hooks, and what is fetched too early is gone again when it is needed.
pub(super) const AHEAD: usize = 2;
/// The processor can wait for about this many lines at the same time.
const LINES: usize = 24;
const OBJECTS: usize = 8;
const LINE: u64 = 64;
/// Lines of the slots of an object whose fields are read by their place.
const OWN_LINES: u64 = 4;

/// By function, the routes that start at the instance it belongs to, its own and
/// those of functions it may call on that instance.
pub(super) fn trails(module: &Module, layouts: &Layouts) -> Vec<Box<[u32]>> {
    let mut by_function: BTreeMap<FnId, Vec<u32>> = BTreeMap::new();
    for (i, route) in layouts.routes.iter().enumerate() {
        by_function.entry(route.function).or_default().push(i as u32);
    }
    let trail = |(id, f): (FnId, &Function)| {
        let Some(class) = hook_class(module, f) else {
            return Box::default();
        };
        let methods = &module.classes[class as usize].methods;
        let (mut seen, mut left) = (BTreeSet::from([id]), vec![id]);
        let mut found = Vec::new();
        while let Some(id) = left.pop() {
            found.extend(by_function.get(&id).into_iter().flatten().filter(|&&i| {
                let start = &layouts.routes[i as usize].start;
                matches!(start, Some(Operand::Value(Ty::Class(own), _)) if *own == class)
            }));
            for inst in module.functions[id].insts.values() {
                let called = match &inst.op {
                    MirOp::CallStatic { target } => Some(*target),
                    MirOp::Member(name) => methods.iter().find(|(own, _)| own == name).map(|m| m.1),
                    _ => None,
                };
                left.extend(called.filter(|&id| seen.insert(id)));
            }
        }
        found.into()
    };
    module.functions.iter().map(trail).collect()
}
/// The behaviour whose instance a function belongs to.
fn hook_class(module: &Module, f: &Function) -> Option<u32> {
    let own = f.captures.iter().find_map(|&cell| match module.cells[cell].ty {
        MirType::Class(class) => Some(class),
        _ => None,
    })?;
    let fields = &module.classes[own as usize].fields;
    fields.iter().any(|(name, _)| name == WORLD).then_some(own)
}
/// The object with everything a host gives to one behaviour.
const WORLD: &str = "$hidl.world";

#[derive(Default)]
struct Found {
    objects: SmallVec<[u64; OBJECTS]>,
    lines: SmallVec<[u64; LINES]>,
}
impl Found {
    fn object(&mut self, h: Handle<Object>) {
        let slot = u64::from(h.to_bits().0 as u32);
        if self.objects.len() < OBJECTS && !self.objects.contains(&slot) {
            self.objects.push(slot);
        }
    }
    fn line<T>(&mut self, at: *const T) {
        let line = at.addr() as u64 & !(LINE - 1);
        if self.lines.len() < LINES && !self.lines.contains(&line) {
            self.lines.push(line);
        }
    }
    fn slot(&mut self, slot: &(Text, Value)) {
        self.line(slot);
        // The value may reach into the next line.
        self.line((&raw const *slot).wrapping_add(1).cast::<u8>().wrapping_sub(1));
    }
    fn slots(&mut self, vm: &Vm, h: Handle<Object>) {
        let Ok(object) = vm.heap().object(h) else { return };
        let range = object.slots().as_ptr_range();
        let mut at = range.start.cast::<u8>();
        for _ in 0..OWN_LINES {
            if at < range.end.cast() {
                self.line(at);
                at = at.wrapping_add(LINE as usize);
            }
        }
    }
}

impl NativeCode {
    /// Note what a hook of an instance will read. Gives where among the words
    /// of the rows that is.
    pub(super) fn note_ahead(&self, vm: &Vm, rows: &mut HookRows, instance: Handle<Object>, id: FnId) -> u32 {
        let mut found = Found::default();
        found.object(instance);
        found.slots(vm, instance);
        for &i in self.trails.get(id.0 as usize).into_iter().flatten() {
            self.follow_ahead(vm, &mut found, instance, &self.layouts.routes[i as usize]);
        }
        let start = rows.words.len();
        rows.words.push(found.objects.len() as u64 | (found.lines.len() as u64) << 32);
        rows.words.extend(found.objects);
        rows.words.extend(found.lines);
        start as u32
    }
    fn follow_ahead(&self, vm: &Vm, found: &mut Found, instance: Handle<Object>, route: &Route) {
        let hints = &self.layouts.hints[route.hints as usize..];
        let mut h = instance;
        let mut behind_world = false;
        for (read, hint) in route.reads.iter().zip(hints) {
            // Everybody has the rest of the world in common, so it is there.
            if behind_world && read.name != "me" {
                return;
            }
            behind_world = h == instance && read.name == WORLD;
            let Ok(object) = vm.heap().object(h) else { return };
            let value = vm.heap().hinted_field(h, &read.name, hint);
            let slot = value.and_then(|value| {
                object.slots().iter().find(|(_, own)| std::ptr::eq(own, value))
            });
            match slot {
                Some(slot) => {
                    found.slot(slot);
                    let &Value::Object(next) = &slot.1 else { break };
                    h = next;
                    found.object(h);
                }
                None => break,
            }
        }
        let name = match &route.act {
            Some((_, Act::Put { name, .. })) => Some(name),
            Some((_, Act::Call { .. })) => None,
            _ => return,
        };
        // A write counts at the object itself, and a call looks for its class there.
        if let Some(mark) = vm.heap().write_mark(h) {
            found.line(mark);
        }
        match name {
            Some(name) => {
                let slots = vm.heap().object(h).ok().map_or(&[][..], |object| object.slots());
                if let Some(slot) = slots.iter().find(|(own, _)| own.as_str() == name.as_str()) {
                    found.slot(slot);
                }
            }
            None => found.slots(vm, h),
        }
    }

    /// Ask for the memory that was noted for an instance.
    #[inline]
    pub(super) fn fetch_ahead(&self, context: &JitContext, rows: &HookRows, hook: Lifecycle, instance: Handle<Object>) {
        let (key, branch) = instance.to_bits();
        let row = rows.rows[hook as usize].get(key as u32 as usize);
        let Some(row) = row.filter(|row| row.key == key && row.branch == branch) else {
            return;
        };
        let Some((&count, noted)) = rows.words.get(row.ahead as usize..).and_then(<[u64]>::split_first) else {
            return;
        };
        let (objects, lines) = (count as u32 as usize, (count >> 32) as usize);
        for &slot in noted.iter().take(objects) {
            let at = (slot as usize * size_of::<Known>()) & context.known_mask as usize;
            fetch(context.known.wrapping_byte_add(at));
        }
        for &line in noted.iter().skip(objects).take(lines) {
            fetch(std::ptr::without_provenance::<u8>(line as usize));
        }
    }
}

/// Have the processor bring the line an address is in, without waiting for it.
#[inline(always)]
pub fn fetch<T>(at: *const T) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: every x86-64 processor has the instruction. It reads nothing a
    // program could see and does not fault, whatever the address is.
    unsafe {
        use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        _mm_prefetch::<_MM_HINT_T0>(at.cast());
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: as above. It changes no register and no flag.
    unsafe {
        std::arch::asm!("prfm pldl1keep, [{at}]", at = in(reg) at, options(nostack, readonly, preserves_flags));
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let _ = at;
}
