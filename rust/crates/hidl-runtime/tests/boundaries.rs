use hidl_runtime::{
    Cell, ClosureData, CoroutineData, Handle, Heap, List, Map, Object, Text, Trap, Value,
};

struct Setup {
    object: Handle<Object>,
    map: Handle<Map>,
    list: Handle<List>,
    cell: Handle<Cell>,
    spare: Handle<Cell>,
    known: Text,
}

fn setup(limit: usize, reused: bool) -> Result<(Heap, Setup), Trap> {
    let mut h = Heap::with_limit(limit)?;
    let object = h.alloc_object()?;
    let map = h.alloc_map()?;
    let list = h.alloc_list()?;
    let cell = h.alloc_cell(Value::Bool(true))?;
    let spare = h.alloc_cell(Value::Text(Text::from("releasable")))?;
    // Create the vacancy before filling containers so setup itself fits
    // even one byte below the smallest reused-row allocation.
    if reused {
        let hole = h.alloc_list()?;
        h.release(&Value::List(hole))?;
    }
    let known = h.intern("known")?;
    h.set_field(object, "old", Value::Int(1))?;
    h.map_insert(map, "old", Value::Int(2))?;
    h.push(list, Value::Int(3))?;
    Ok((
        h,
        Setup {
            object,
            map,
            list,
            cell,
            spare,
            known,
        },
    ))
}

fn payload() -> Value {
    Value::Text(Text::from("🦀\0é"))
}

fn frame(cell: Handle<Cell>) -> CoroutineData {
    CoroutineData {
        function: 3,
        version: 5,
        pc: 8,
        stack: vec![
            Value::Cell(cell),
            payload(),
            Value::Vec4([1., 2., 3., -0.].into()),
        ],
    }
}

// Derive ABI-dependent sizes once. Assert the exact success/failure boundary,
// then compare a successful retry with the same trace omitting both failures.
fn boundary(op: fn(&mut Heap, &Setup) -> Result<(), Trap>, reused: bool) -> Result<(), Trap> {
    let (mut probe, p) = setup(usize::MAX, reused)?;
    let initial = probe.used_bytes();
    op(&mut probe, &p)?;
    let exact = probe.used_bytes();
    assert!(exact > initial);

    let (mut fits, f) = setup(exact, reused)?;
    op(&mut fits, &f)?;
    assert_eq!(fits.used_bytes(), exact);
    assert_eq!(fits.allocations(), probe.allocations());

    let (mut h, s) = setup(exact - 1, reused)?;
    let cut = h.snapshot();
    let before = cut.to_bytes();
    let count = h.allocations();
    for _ in 0..2 {
        assert_eq!(op(&mut h, &s), Err(Trap::HeapLimit));
        assert_eq!(h.used_bytes(), initial);
        assert_eq!(h.allocations(), count);
        assert_eq!(h.snapshot().to_bytes(), before);
        assert!(h.intern("known")?.shares_storage(&s.known));
        assert_eq!(h.object(s.object)?.iter().len(), 1);
        assert_eq!(h.object(s.object)?.get("old"), Some(&Value::Int(1)));
        assert_eq!(h.map(s.map)?.iter().len(), 1);
        assert_eq!(h.map(s.map)?.get("old"), Some(&Value::Int(2)));
        assert_eq!(h.list(s.list)?, [Value::Int(3)]);
        assert_eq!(h.cell(s.cell)?, &Value::Bool(true));
    }

    let retry = |h: &mut Heap| -> Result<_, Trap> {
        h.set_cell(s.spare, Value::Null)?;
        op(h, &s)?;
        Ok(h.snapshot().to_bytes())
    };
    let retried = retry(&mut h)?;
    h.restore(&cut)?;
    assert_eq!(retry(&mut h)?, retried);
    Ok(())
}

#[test]
fn every_slab_allocation_is_atomic_on_new_and_reused_slots() -> Result<(), Trap> {
    for reused in [false, true] {
        boundary(|h, _| h.alloc_object().map(drop), reused)?;
        boundary(|h, _| h.alloc_map().map(drop), reused)?;
        boundary(|h, _| h.alloc_list().map(drop), reused)?;
        boundary(|h, _| h.alloc_cell(payload()).map(drop), reused)?;
        boundary(
            |h, s| {
                h.alloc_closure(ClosureData {
                    function: 7,
                    captures: vec![s.cell, s.cell],
                })
                .map(drop)
            },
            reused,
        )?;
        boundary(|h, s| h.alloc_coroutine(frame(s.cell)).map(drop), reused)?;
    }
    Ok(())
}

#[test]
fn writes_are_atomic_for_new_interned_and_replaced_keys_and_values() -> Result<(), Trap> {
    boundary(|h, _| h.intern("unseen").map(drop), false)?;
    boundary(|h, s| h.set_field(s.object, "unseen", payload()), false)?;
    boundary(|h, s| h.set_field(s.object, "known", payload()), false)?;
    boundary(|h, s| h.set_field(s.object, "old", payload()), false)?;
    boundary(|h, s| h.map_insert(s.map, "unseen", payload()), false)?;
    boundary(|h, s| h.map_insert(s.map, "known", payload()), false)?;
    boundary(|h, s| h.map_insert(s.map, "old", payload()), false)?;
    boundary(|h, s| h.push(s.list, payload()), false)?;
    boundary(|h, s| h.list_set(s.list, 0, payload()), false)?;
    boundary(
        |h, s| h.set_cell(s.cell, Value::Vec4([0.; 4].into())),
        false,
    )?;
    Ok(())
}

#[test]
fn stale_edges_checked_before_dedup_and_failed_stores_leave_no_trace() -> Result<(), Trap> {
    let (mut h, s) = setup(4096, false)?;
    let shared = h.alloc_cell(Value::Object(s.object))?;
    let closure = h.alloc_closure(ClosureData {
        function: 4,
        captures: vec![shared, shared],
    })?;
    let suspended = h.alloc_coroutine(CoroutineData {
        function: 9,
        version: 3,
        pc: 77,
        stack: vec![Value::Closure(closure)],
    })?;
    h.set_field(s.object, "map", Value::Map(s.map))?;
    h.map_insert(s.map, "list", Value::List(s.list))?;
    h.push(s.list, Value::Coroutine(suspended))?;
    let root = Value::Object(s.object);
    h.validate_graph(&root)?;
    let intact = h.snapshot();

    h.release(&Value::Cell(shared))?;
    let replacement = h.alloc_cell(Value::Null)?;
    // Object traversal visits the replacement slot before following the
    // suspended frame to the obsolete generation of that same slot.
    h.set_field(s.object, "replacement", Value::Cell(replacement))?;
    h.validate(&root)?;
    assert_eq!(h.validate_graph(&root), Err(Trap::StaleHandle));
    assert_eq!(
        h.cell(h.closure(closure)?.captures[1]),
        Err(Trap::StaleHandle)
    );
    let broken = h.snapshot();

    h.restore(&intact)?;
    h.validate_graph(&root)?;
    let (foreign, other) = setup(4096, false)?;
    let before = h.snapshot().to_bytes();
    for bad in [replacement, other.cell] {
        assert_eq!(h.validate_graph(&Value::Cell(bad)), Err(Trap::StaleHandle));
        assert_eq!(
            h.alloc_closure(ClosureData {
                function: 5,
                captures: vec![shared, bad]
            }),
            Err(Trap::StaleHandle)
        );
        let mut data = frame(shared);
        data.stack.push(Value::Cell(bad));
        assert_eq!(h.alloc_coroutine(data), Err(Trap::StaleHandle));
        assert_eq!(h.set_cell(shared, Value::Cell(bad)), Err(Trap::StaleHandle));
        assert_eq!(
            h.map_insert(s.map, "unseen", Value::Cell(bad)),
            Err(Trap::StaleHandle)
        );
        assert_eq!(
            h.list_set(s.list, 0, Value::Cell(bad)),
            Err(Trap::StaleHandle)
        );
    }
    assert_eq!(h.restore(&foreign.snapshot()), Err(Trap::ForeignSnapshot));
    assert_eq!(h.snapshot().to_bytes(), before);
    h.restore(&broken)?;
    assert_eq!(h.validate_graph(&root), Err(Trap::StaleHandle));
    h.validate(&Value::Cell(replacement))?;
    Ok(())
}
