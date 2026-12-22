use hidl_runtime::{ClosureData, CoroutineData, Heap, Text, Trap, Value};
use std::rc::Rc;

fn heap() -> Heap {
    Heap::with_limit(4 << 20).unwrap()
}

#[test]
fn independent_worlds_and_replayed_churn_match_byte_for_byte() -> Result<(), Trap> {
    fn churn(h: &mut Heap, mut seed: u32) -> Result<(), Trap> {
        let mut live = Vec::new();
        for i in 0..96 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if !live.is_empty() && seed % 5 < 2 {
                let dead = live.swap_remove(seed as usize % live.len());
                h.release(&dead)?;
                assert_eq!(h.validate(&dead), Err(Trap::StaleHandle));
                continue;
            }
            let item = match (seed >> 8) % 3 {
                0 => {
                    let row = h.alloc_list()?;
                    h.push(row, Value::Int(i))?;
                    h.push(row, Value::List(row))?;
                    Value::List(row)
                }
                1 => {
                    let row = h.alloc_map()?;
                    h.map_insert(row, "x", Value::F32(f32::from_bits(seed)))?;
                    Value::Map(row)
                }
                _ => h
                    .alloc_cell(Value::Text(Text::from("different allocations")))
                    .map(Value::Cell)?,
            };
            live.push(item);
        }
        for item in live {
            h.validate(&item)?;
        }
        Ok(())
    }

    let mut left = heap();
    let mut right = heap();
    churn(&mut left, 1)?;
    let cut = left.snapshot();
    churn(&mut left, 2)?;
    let expected = left.snapshot().to_bytes();
    churn(&mut right, 1)?;
    churn(&mut right, 2)?;
    assert_eq!(right.snapshot().to_bytes(), expected);
    left.restore(&cut)?;
    churn(&mut left, 2)?;
    assert_eq!(left.snapshot().to_bytes(), expected);
    Ok(())
}

#[test]
fn aliases_cycles_captures_and_suspended_stacks_survive_repeated_restore() -> Result<(), Trap> {
    let mut h = heap();
    let root = h.alloc_object()?;
    let list = h.alloc_list()?;
    let map = h.alloc_map()?;
    let cell = h.alloc_cell(Value::Null)?;
    let closure = h.alloc_closure(ClosureData {
        function: 42,
        captures: vec![cell, cell],
    })?;
    let coroutine = h.alloc_coroutine(CoroutineData {
        function: 17,
        version: 9,
        pc: 22,
        stack: vec![
            Value::Closure(closure),
            Value::Object(root),
            Value::Cell(cell),
        ],
    })?;
    h.set_cell(cell, Value::Coroutine(coroutine))?;
    h.set_field(root, "self", Value::Object(root))?;
    h.set_field(root, "a", Value::List(list))?;
    h.set_field(root, "b", Value::List(list))?;
    h.push(list, Value::Map(map))?;
    h.map_insert(map, "root", Value::Object(root))?;
    h.map_insert(map, "callback", Value::Closure(closure))?;
    let snapshot = h.snapshot();
    let bytes = snapshot.to_bytes();
    for _ in 0..3 {
        h.set_cell(cell, Value::Bool(false))?;
        h.list_set(list, 0, Value::Null)?;
        h.remove_field(root, "self")?;
        for v in [
            Value::Object(root),
            Value::Closure(closure),
            Value::Map(map),
            Value::Cell(cell),
            Value::Coroutine(coroutine),
            Value::List(list),
        ] {
            h.release(&v)?;
            assert_eq!(h.validate(&v), Err(Trap::StaleHandle));
        }
        assert_ne!(h.snapshot().to_bytes(), bytes);
        h.restore(&snapshot)?;
        assert_eq!(h.snapshot().to_bytes(), bytes);
        assert_eq!(h.object(root)?.get("self"), Some(&Value::Object(root)));
        assert_eq!(h.object(root)?.get("a"), h.object(root)?.get("b"));
        assert_eq!(h.list(list)?, &[Value::Map(map)]);
        assert_eq!(h.map(map)?.get("root"), Some(&Value::Object(root)));
        let frame = h.coroutine(coroutine)?;
        assert_eq!((frame.function, frame.version, frame.pc), (17, 9, 22));
        assert_eq!(frame.stack[0], Value::Closure(closure));
        assert_eq!(h.closure(closure)?.function, 42);
        let [a, b] = h.closure(closure)?.captures[..] else {
            panic!()
        };
        assert_eq!(h.cell(a)?, &Value::Coroutine(coroutine));
        h.set_cell(a, Value::Int(5))?;
        assert_eq!(h.cell(b)?, &Value::Int(5));
    }
    Ok(())
}

#[test]
fn compact_registers_round_trip_every_scalar_and_ieee_payload() -> Result<(), Trap> {
    assert_eq!(size_of::<Value>(), 16);
    let mut h = heap();
    let list = h.alloc_list()?;
    let nan32 = f32::from_bits(0xffc01234);
    let nan64 = f64::from_bits(0x7ff8_1234_5678_9abc);
    let values = [
        Value::Null,
        Value::Bool(true),
        Value::Int(i64::MIN),
        Value::Int(i64::MAX),
        Value::F32(nan32),
        Value::F64(nan64),
        Value::Text(Text::from("空\0é")),
        Value::Vec2([-0.0, f32::INFINITY]),
        Value::Vec3([nan32, 1., -1.]),
        Value::Vec4(Rc::new([f32::NEG_INFINITY, -0.0, 0., nan32])),
    ];
    for v in &values {
        h.push(list, v.clone())?;
    }
    let snap = h.snapshot();
    for (i, v) in values.iter().enumerate() {
        h.list_set(
            list,
            i,
            if *v == Value::Null {
                Value::Bool(false)
            } else {
                Value::Null
            },
        )?;
        assert_ne!(h.snapshot().to_bytes(), snap.to_bytes());
        h.restore(&snap)?;
    }
    let regs = h.list(list)?;
    assert_eq!(&regs[..4], &values[..4]);
    let Value::F32(a) = regs[4] else { panic!() };
    let Value::F64(b) = regs[5] else { panic!() };
    assert_eq!(a.to_bits(), nan32.to_bits());
    assert_eq!(b.to_bits(), nan64.to_bits());
    assert_eq!(regs[6], values[6]);
    let Value::Vec2(xy) = regs[7] else { panic!() };
    assert_eq!(
        xy.map(f32::to_bits),
        [-0.0f32, f32::INFINITY].map(f32::to_bits)
    );
    let Value::Vec3(xyz) = regs[8] else { panic!() };
    assert_eq!(xyz[0].to_bits(), nan32.to_bits());
    let Value::Vec4(xyzw) = &regs[9] else {
        panic!()
    };
    assert_eq!(xyzw[3].to_bits(), nan32.to_bits());
    h.list_set(list, 7, Value::Vec2([0., f32::INFINITY]))?;
    assert_ne!(h.snapshot().to_bytes(), snap.to_bytes());
    h.restore(&snap)?;
    h.list_set(list, 5, Value::F64(f64::from_bits(nan64.to_bits() + 1)))?;
    assert_ne!(h.snapshot().to_bytes(), snap.to_bytes());
    Ok(())
}

#[test]
fn ordered_objects_maps_and_immutable_names() -> Result<(), Trap> {
    let mut h = heap();
    let obj = h.alloc_object()?;
    let map = h.alloc_map()?;
    let key = h.intern("ζ")?;
    let text = Text::from("ζ");
    assert_eq!(text, key);
    assert!(!text.shares_storage(&key));
    assert!(text.shares_storage(&text.clone()));
    for name in ["ζ", "A", "z", "ζ"] {
        h.set_field(obj, name, Value::Int(3))?;
        h.map_insert(map, name, Value::Bool(false))?;
    }
    assert!(h.object(obj)?.iter().next().unwrap().0.shares_storage(&key));
    assert!(h.map(map)?.iter().next().unwrap().0.shares_storage(&key));
    let names = |f: &hidl_runtime::Fields| f.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>();
    let snapshot = h.snapshot();
    assert_eq!(h.remove_field(obj, "A")?, Some(Value::Int(3)));
    assert_eq!(h.map_remove(map, "A")?, Some(Value::Bool(false)));
    h.set_field(obj, "A", Value::Null)?;
    h.map_insert(map, "A", Value::Null)?;
    assert_eq!(names(h.object(obj)?), ["ζ", "z", "A"]);
    assert_eq!(names(h.map(map)?), ["ζ", "z", "A"]);
    let later = h.intern("later")?;
    h.restore(&snapshot)?;
    assert_eq!(names(h.object(obj)?), ["ζ", "A", "z"]);
    assert_eq!(names(h.map(map)?), ["ζ", "A", "z"]);
    assert!(h.intern("ζ")?.shares_storage(&key));
    assert!(!h.intern("later")?.shares_storage(&later));
    Ok(())
}

#[test]
fn stale_foreign_and_dangling_edges_trap_before_stores() -> Result<(), Trap> {
    let mut h = heap();
    let mut foreign = heap();
    let old = h.alloc_list()?;
    let other = foreign.alloc_list()?;
    let list = h.alloc_list()?;
    let object = h.alloc_object()?;
    h.push(list, Value::List(old))?;
    h.release(&Value::List(old))?;
    let new = h.alloc_list()?;
    assert_ne!(new, old);
    // swap_remove moved the live list. Its own handle still resolves.
    assert_eq!(h.validate(&h.list(list)?[0]), Err(Trap::StaleHandle));
    let before = h.snapshot().to_bytes();
    for bad in [old, other] {
        assert_eq!(h.list(bad), Err(Trap::StaleHandle));
        assert_eq!(h.release(&Value::List(bad)), Err(Trap::StaleHandle));
        assert_eq!(
            h.set_field(object, "bad", Value::List(bad)),
            Err(Trap::StaleHandle)
        );
        assert_eq!(h.push(list, Value::List(bad)), Err(Trap::StaleHandle));
        assert_eq!(h.alloc_cell(Value::List(bad)), Err(Trap::StaleHandle));
        assert_eq!(
            h.alloc_coroutine(CoroutineData {
                function: 0,
                version: 0,
                pc: 0,
                stack: vec![Value::List(bad)]
            }),
            Err(Trap::StaleHandle)
        );
    }
    assert_eq!(h.restore(&foreign.snapshot()), Err(Trap::ForeignSnapshot));
    assert_eq!(h.release(&Value::Null), Err(Trap::ExpectedReference));
    assert_eq!(
        h.list_set(new, usize::MAX, Value::Null),
        Err(Trap::OutOfBounds)
    );
    assert_eq!(before, h.snapshot().to_bytes());
    Ok(())
}

#[test]
fn replay_restores_free_list_and_prevents_discarded_future_aliases() -> Result<(), Trap> {
    let mut h = heap();
    let anchor = h.alloc_list()?;
    let a = h.alloc_object()?;
    let b = h.alloc_cell(Value::Int(1))?;
    h.release(&Value::Cell(b))?;
    h.release(&Value::Object(a))?;
    let start = h.snapshot();
    let replay = |h: &mut Heap| -> Result<_, Trap> {
        let mut allocated = vec![];
        for i in 0..4 {
            let object = h.alloc_object()?;
            h.set_field(object, "index", Value::Int(i))?;
            h.push(anchor, Value::Object(object))?;
            allocated.push(object);
        }
        Ok(allocated)
    };
    let first = replay(&mut h)?;
    let end = h.snapshot();
    h.restore(&start)?;
    assert_eq!(h.allocations(), 3);
    let second = replay(&mut h)?;
    assert_eq!(end.to_bytes(), h.snapshot().to_bytes());
    for &handle in &first {
        assert!(matches!(h.object(handle), Err(Trap::StaleHandle)));
    }
    h.restore(&end)?;
    for handle in second {
        assert!(matches!(h.object(handle), Err(Trap::StaleHandle)));
    }
    assert_eq!(h.object(first[2])?.get("index"), Some(&Value::Int(2)));
    Ok(())
}

#[test]
fn limits_are_atomic_and_reclaimed_rows_can_be_reused() -> Result<(), Trap> {
    let mut probe = heap();
    let o = probe.alloc_object()?;
    probe.set_field(o, "k", Value::Null)?;
    let limit = probe.used_bytes();
    let mut h = Heap::with_limit(limit)?;
    let obj = h.alloc_object()?;
    h.set_field(obj, "k", Value::Null)?;
    let bytes = h.snapshot().to_bytes();
    assert_eq!(
        h.set_field(obj, "k", Value::Text(Text::from("é"))),
        Err(Trap::HeapLimit)
    );
    assert_eq!(
        h.set_field(obj, "never_intern", Value::Null),
        Err(Trap::HeapLimit)
    );
    assert_eq!(h.alloc_list(), Err(Trap::HeapLimit));
    assert_eq!(h.intern("other"), Err(Trap::HeapLimit));
    assert_eq!(bytes, h.snapshot().to_bytes());
    h.release(&Value::Object(obj))?;
    let obj = h.alloc_object()?;
    h.set_field(obj, "k", Value::Bool(true))?;
    assert_eq!(h.used_bytes(), limit);
    Ok(())
}
