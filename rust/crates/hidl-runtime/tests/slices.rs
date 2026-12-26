//! A collection goes on over several ticks, and scripts change everything in between. Nothing in use may go.
use hidl_runtime::{GcPhase, Handle, Heap, List, Root, Trap, Value};
use std::collections::{BTreeMap, BTreeSet};

struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n.max(1)
    }
}

/// What there should be: lists that begin with their number, and lead to others.
#[derive(Clone, Default)]
struct Model {
    lists: BTreeMap<i64, (Handle<List>, Vec<i64>)>,
    next: i64,
}
impl Model {
    fn in_use(&self, roots: &BTreeMap<i64, Root<List>>) -> Vec<i64> {
        let mut seen = BTreeSet::new();
        let mut open: Vec<i64> = roots.keys().copied().collect();
        while let Some(id) = open.pop() {
            if let Some((_, to)) = self.lists.get(&id)
                && seen.insert(id)
            {
                open.extend(to);
            }
        }
        seen.into_iter().collect()
    }
    fn make(&mut self, heap: &mut Heap) -> i64 {
        let id = self.next;
        self.next += 1;
        let list = heap.alloc_list().unwrap();
        heap.push(list, Value::Int(id)).unwrap();
        self.lists.insert(id, (list, vec![]));
        id
    }
    fn link(&mut self, heap: &mut Heap, from: i64, to: i64) {
        heap.push(self.lists[&from].0, Value::List(self.lists[&to].0)).unwrap();
        self.lists.get_mut(&from).unwrap().1.push(to);
    }
    /// Everything in use is there and holds what it should.
    fn compare(&self, heap: &Heap, used: &[i64]) {
        for id in used {
            let (list, to) = &self.lists[id];
            let values = heap.list(*list).unwrap_or_else(|_| panic!("{id} is gone"));
            assert_eq!(values[0], Value::Int(*id));
            assert_eq!(values.len(), to.len() + 1);
            for (value, to) in values[1..].iter().zip(to) {
                let there = self.lists.get(to);
                assert!(there.is_none_or(|(list, _)| *value == Value::List(*list)));
            }
        }
    }
}

/// Each seed is a test of its own, so that they run beside each other. Three of them always run, and all before a release, with
/// `cargo nextest run -E "test(while_everything_changes)" --run-ignored only`. Together they take more than two minutes.
mod while_everything_changes {
    macro_rules! seeds {
        ($($(#[$when:meta])? $name:ident: $seed:literal,)*) => { $(
            #[test]
            $(#[$when])?
            fn $name() {
                // Miri is slow, and one of them shows it what there is to see.
                if !cfg!(miri) || $seed == 0 {
                    super::nothing_in_use_goes($seed);
                }
            }
        )* };
    }
    seeds! {
        seed_0: 0,
        seed_1: 1,
        seed_2: 2,
        #[ignore = "runs before a release"]
        seed_3: 3,
        #[ignore = "runs before a release"]
        seed_4: 4,
        #[ignore = "runs before a release"]
        seed_5: 5,
        #[ignore = "runs before a release"]
        seed_6: 6,
        #[ignore = "runs before a release"]
        seed_7: 7,
        #[ignore = "runs before a release"]
        seed_8: 8,
        #[ignore = "runs before a release"]
        seed_9: 9,
        #[ignore = "runs before a release"]
        seed_10: 10,
        #[ignore = "runs before a release"]
        seed_11: 11,
    }
}

fn nothing_in_use_goes(seed: u64) {
    let ticks = if cfg!(miri) { 60 } else { 1500 };
    let mut random = Random(seed);
    let mut heap = Heap::with_limit(1 << 24).unwrap();
    heap.check_collecting();
    let mut model = Model::default();
    let mut roots = BTreeMap::new();
    let mut cut = None;
    let mut done = 0;
    for tick in 0..ticks {
        for _ in 0..random.below(12) {
            let used = model.in_use(&roots);
            if used.is_empty() || random.below(12) == 0 {
                let id = model.make(&mut heap);
                roots.insert(id, heap.root(model.lists[&id].0).unwrap());
                continue;
            }
            let mut one = || used[random.below(used.len())];
            let (a, b) = (one(), one());
            match random.below(10) {
                0..4 => {
                    let id = model.make(&mut heap);
                    model.link(&mut heap, a, id);
                }
                4 => model.link(&mut heap, a, b),
                // The only way to something moves from one that may not be looked at yet to one that was.
                5 | 6 if !model.lists[&a].1.is_empty() => {
                    let at = random.below(model.lists[&a].1.len());
                    let moved = heap.remove_at(model.lists[&a].0, at + 1).unwrap().unwrap();
                    let id = model.lists.get_mut(&a).unwrap().1.remove(at);
                    if model.lists.contains_key(&id) {
                        // It may hang on something new as well.
                        let to = match random.below(2) {
                            0 => b,
                            _ => {
                                let new = model.make(&mut heap);
                                model.link(&mut heap, b, new);
                                new
                            }
                        };
                        // Anywhere in it, at its end too.
                        let (list, there) = model.lists.get_mut(&to).unwrap();
                        let at = random.below(there.len() + 1);
                        heap.insert(*list, at + 1, moved).unwrap();
                        there.insert(at, id);
                    }
                }
                7 => drop(roots.remove(&a)),
                // The host takes one away that scripts still mention, and its place is free for another.
                8 if !roots.contains_key(&a) => {
                    heap.release(&Value::List(model.lists[&a].0)).unwrap();
                    model.lists.remove(&a);
                }
                _ => drop(roots.insert(b, heap.root(model.lists[&b].0).unwrap())),
            }
        }
        match random.below(40) {
            0 => cut = Some((heap.snapshot(), model.clone())),
            1 => {
                if let Some((snapshot, before)) = &cut {
                    heap.restore(snapshot).unwrap();
                    // No number is given twice, so what a root of a dropped future holds is not taken for another.
                    model = Model { next: model.next, ..before.clone() };
                    roots.retain(|id, _| model.lists.contains_key(id));
                }
            }
            _ => {}
        }
        done += usize::from(heap.finish_tick().unwrap().is_some());
        let used = model.in_use(&roots);
        model.compare(&heap, &used);
        if tick % 64 == 0 {
            // What is gone for good is no longer in the model either.
            let used: BTreeSet<_> = used.into_iter().collect();
            model.lists.retain(|id, _| used.contains(id));
        }
    }
    assert!(cfg!(miri) || done > 20, "only {done} collections");
    roots.clear();
    for _ in 0..100_000 {
        heap.finish_tick().unwrap();
        if heap.stats().live_lists == 0 {
            break;
        }
    }
    assert_eq!(heap.stats().live_lists, 0);
}

#[test]
#[should_panic(expected = "which is in use")]
fn the_check_finds_a_reference_nobody_was_told_of() {
    let mut heap = Heap::with_limit(1 << 24).unwrap();
    heap.check_collecting();
    let all: Vec<_> = (0..64)
        .map(|_| {
            let list = heap.alloc_list().unwrap();
            heap.push(list, Value::Null).unwrap();
            heap.root(list).unwrap()
        })
        .collect();
    heap.finish_tick().unwrap();
    assert_eq!(heap.gc_phase(), GcPhase::Marking);
    // The one made last is looked into first, so nobody looks there again.
    let new = heap.alloc_list().unwrap();
    heap.list_slice_mut(all[63].handle()).unwrap()[0] = Value::List(new);
    for _ in 0..16 {
        heap.finish_tick().unwrap();
    }
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_large_heap_is_collected_a_little_in_each_tick() {
    let mut heap = Heap::with_limit(1 << 28).unwrap();
    let all = heap.alloc_list().unwrap();
    let _all = heap.root(all).unwrap();
    for _ in 0..50_000 {
        let one = heap.alloc_list().unwrap();
        heap.push(all, one.into()).unwrap();
    }
    // The first one keeps up with what was made at the beginning, all in one tick.
    heap.finish_tick().unwrap();
    while heap.gc_phase() != GcPhase::Idle {
        heap.finish_tick().unwrap();
    }
    let (mut ticks, mut most) = (0, 0);
    let pass = loop {
        for _ in 0..200 {
            heap.alloc_list().unwrap();
        }
        let before = heap.used_bytes();
        let pass = heap.finish_tick().unwrap();
        ticks += usize::from(heap.gc_phase() != GcPhase::Idle);
        most = most.max(before - heap.used_bytes());
        if let Some(pass) = pass {
            break pass;
        }
    };
    assert!(pass.survivors > 50_000, "{pass:?}");
    assert!(pass.reclaimed >= 100_000, "{pass:?}");
    assert!(ticks > 20, "all in {ticks} ticks");
    assert!(most * 10 < pass.freed_bytes, "{most} bytes in one tick of {}", pass.freed_bytes);
    assert_eq!(heap.list(all).unwrap().len(), 50_000);
}

/// All that is in use is new in each tick and more than a slice may look at.
#[test]
#[cfg_attr(miri, ignore)]
fn a_collection_ends_although_everything_is_made_anew() {
    // It does the smallest steps then, whatever a script makes, and this is about steps that grow with it.
    if std::env::var_os("HIDL_GC_CHECK").is_some() {
        return;
    }
    let mut heap = Heap::with_limit(128 << 20).unwrap();
    let mut grid = None;
    let mut one_grid = 0;
    let (mut most, mut since, mut longest) = (0, 0, 0);
    for tick in 0..400 {
        let rows: Vec<_> = (0..256).map(|_| heap.list_from(vec![Value::Int(tick); 256]).unwrap().into()).collect();
        let new = heap.list_from(rows).unwrap();
        grid = Some(heap.root(new).unwrap());
        one_grid = one_grid.max(heap.used_bytes() * usize::from(tick == 0));
        most = most.max(heap.used_bytes());
        since = match heap.finish_tick().unwrap() {
            Some(_) => 0,
            None => since + usize::from(heap.gc_phase() != GcPhase::Idle),
        };
        longest = longest.max(since);
    }
    assert!(longest < 24, "a collection took {longest} ticks");
    // The interval is 8192 objects, which is 32 of them, and there is room for more than 100.
    assert!(most < one_grid * 80, "{most} bytes, and one grid is {one_grid}");
    let grid = grid.unwrap();
    let Value::List(row) = heap.list(grid.handle()).unwrap()[255] else { panic!("a row") };
    assert_eq!(heap.list(row).unwrap(), [const { Value::Int(399) }; 256]);
}

/// What a search reached stays, even if nobody has it any more when the heap fills up. Then there is no room for that.
#[test]
fn a_full_heap_lets_go_of_what_a_search_had_reached() {
    let limit = 16 << 20;
    let mut heap = Heap::with_limit(limit).unwrap();
    heap.check_collecting();
    let rest = heap.alloc_list().unwrap();
    let _rest = heap.root(rest).unwrap();
    for n in 0..200 {
        let one = heap.list_from(vec![Value::Int(n)]).unwrap();
        heap.push(rest, one.into()).unwrap();
    }
    let large = heap.list_from(vec![Value::Int(1); 1 << 17]).unwrap();
    let held = heap.root(large).unwrap();
    heap.finish_tick().unwrap();
    assert_eq!(heap.gc_phase(), GcPhase::Marking);
    drop(held);
    while heap.used_bytes() < limit / 16 * 15 {
        heap.list_from(vec![Value::Null; 1024]).unwrap();
    }
    assert!(heap.finish_tick().unwrap().is_some());
    assert!(heap.used_bytes() < 1 << 20, "{} bytes are in use", heap.used_bytes());
    assert_eq!(heap.list(rest).unwrap().len(), 200);
}

#[test]
fn what_is_dead_is_out_of_reach_before_its_memory_is_free() {
    let mut heap = Heap::with_limit(1 << 24).unwrap();
    heap.check_collecting();
    let dead: Vec<_> = (0..200).map(|_| heap.alloc_list().unwrap()).collect();
    while heap.gc_phase() != GcPhase::Freeing {
        assert!(dead.iter().all(|&list| heap.list(list).is_ok()));
        heap.finish_tick().unwrap();
    }
    assert!(heap.stats().live_lists > 0);
    for list in dead {
        assert_eq!(heap.list(list), Err(Trap::StaleHandle));
        assert_eq!(heap.push(list, Value::Null), Err(Trap::StaleHandle));
    }
}

/// What an object is made with is stored without a word, so whoever reaches the new one has to look into it.
#[test]
fn a_new_object_can_have_the_last_way_to_an_old_one() {
    for wait in 0..24 {
        let mut heap = Heap::with_limit(1 << 24).unwrap();
        heap.check_collecting();
        let all: Vec<_> = (0..200)
            .map(|n| {
                let one = heap.list_from(vec![Value::Int(n)]).unwrap();
                let list = heap.list_from(vec![one.into()]).unwrap();
                heap.root(list).unwrap()
            })
            .collect();
        for _ in 0..wait {
            heap.finish_tick().unwrap();
        }
        let new: Vec<_> = all
            .iter()
            .map(|from| {
                let one = heap.pop(from.handle()).unwrap().unwrap();
                let new = heap.list_from(vec![one]).unwrap();
                heap.root(new).unwrap()
            })
            .collect();
        // To the end of this collection and through the whole of the next.
        let mut ends = 0;
        while ends < 2 {
            ends += usize::from(heap.finish_tick().unwrap().is_some());
        }
        for (n, new) in (0..).zip(&new) {
            let Value::List(one) = heap.list(new.handle()).unwrap()[0] else { panic!("a list") };
            assert_eq!(heap.list(one).unwrap(), [Value::Int(n)]);
        }
    }
}
