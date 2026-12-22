//! A deterministic model keyed by logical records, independent of slot numbers,
//! slab order, and snapshot encoding. All floats in the model are raw bits.
use hidl_runtime::{
    Cell, Closure, ClosureData, Coroutine, CoroutineData, Fields, Handle, Heap, List, Map, Object,
    Trap, Value,
};

const KEYS: [&str; 4] = ["z", "a", "β", "nul\0key"];
const LANES: [u32; 4] = [0, 0x8000_0000, 0x7fc0_0123, 0xffc0_0456];

// Each entry records when this key first appeared, including after reinsertion.
#[derive(Clone, Default)]
struct Ordered([Option<(usize, u64)>; 4]);

impl Ordered {
    fn put(&mut self, key: usize, tick: usize, bits: u64) {
        let first = self.0[key].map_or(tick, |(t, _)| t);
        self.0[key] = Some((first, bits));
    }

    fn remove(&mut self, key: usize, result: Option<Value>) {
        let expected = self.0[key].take().map(|(_, bits)| bits);
        assert_eq!(result.as_ref().map(bits64), expected);
    }

    fn check(&self, actual: &Fields) {
        let mut entries: Vec<_> = self
            .0
            .iter()
            .enumerate()
            .filter_map(|(key, entry)| entry.map(|(tick, bits)| (tick, KEYS[key], bits)))
            .collect();
        entries.sort_by_key(|e| e.0);
        assert_eq!(entries.len(), actual.iter().len());
        for ((_, expected, bits), (name, value)) in entries.into_iter().zip(actual.iter()) {
            assert_eq!(name.as_str(), expected);
            assert_eq!(bits64(value), bits);
        }
    }
}

fn bits64(v: &Value) -> u64 {
    let Value::F64(x) = v else {
        panic!("expected f64, got {v:?}")
    };
    x.to_bits()
}

#[derive(Clone)]
struct Record {
    object: Handle<Object>,
    map: Handle<Map>,
    list: Handle<List>,
    cell: Handle<Cell>,
    closure: Handle<Closure>,
    frame: Handle<Coroutine>,
    serial: u32,
    fields: Ordered,
    entries: Ordered,
    samples: Vec<u32>,
    shared: u64,
}

impl Record {
    fn new(h: &mut Heap, serial: u32) -> Result<Self, Trap> {
        let object = h.alloc_object()?;
        let map = h.alloc_map()?;
        let list = h.alloc_list()?;
        let cell = h.alloc_cell(Value::F64(-0.0))?;
        let closure = h.alloc_closure(ClosureData {
            function: serial,
            captures: vec![cell, cell],
        })?;
        let frame = h.alloc_coroutine(CoroutineData {
            function: serial,
            version: serial ^ 17,
            pc: serial.rotate_left(4),
            stack: vec![
                Value::Object(object),
                Value::List(list),
                Value::Map(map),
                Value::Closure(closure),
                Value::Vec4(LANES.map(f32::from_bits).into()),
            ],
        })?;
        h.push(list, Value::Coroutine(frame))?;
        Ok(Self {
            object,
            map,
            list,
            cell,
            closure,
            frame,
            serial,
            fields: Ordered::default(),
            entries: Ordered::default(),
            samples: vec![],
            shared: (-0.0f64).to_bits(),
        })
    }

    fn handles(&self) -> [Value; 6] {
        [
            Value::Object(self.object),
            Value::Map(self.map),
            Value::List(self.list),
            Value::Cell(self.cell),
            Value::Closure(self.closure),
            Value::Coroutine(self.frame),
        ]
    }

    fn mutate(&mut self, h: &mut Heap, tick: usize, random: u32) -> Result<(), Trap> {
        let key = (random as usize >> 12) % KEYS.len();
        let bits = match random % 4 {
            0 => 0,
            1 => 1 << 63,
            2 => 0x7ff8_0000_0000_0000 | u64::from(random),
            _ => 0xfff8_0000_0000_0000 | u64::from(random),
        };
        let value = Value::F64(f64::from_bits(bits));
        match tick % 10 {
            0 | 1 => {
                h.set_field(self.object, KEYS[key], value)?;
                self.fields.put(key, tick, bits);
            }
            2 | 3 => {
                h.map_insert(self.map, KEYS[key], value)?;
                self.entries.put(key, tick, bits);
            }
            4 => self
                .fields
                .remove(key, h.remove_field(self.object, KEYS[key])?),
            5 => self.entries.remove(key, h.map_remove(self.map, KEYS[key])?),
            6 | 7 => {
                let lane = LANES[key];
                let sample = Value::F32(f32::from_bits(lane));
                if tick % 10 == 6 || self.samples.is_empty() {
                    h.push(self.list, sample)?;
                    self.samples.push(lane);
                } else {
                    let i = random as usize % self.samples.len();
                    h.list_set(self.list, i + 1, sample)?;
                    self.samples[i] = lane;
                }
            }
            8 => {
                let capture = h.closure(self.closure)?.captures[key % 2];
                h.set_cell(capture, value)?;
                self.shared = bits;
            }
            _ => unreachable!("reclamation handled by the driver"),
        }
        Ok(())
    }

    fn check(&self, h: &Heap) -> Result<(), Trap> {
        h.validate_graph(&Value::Coroutine(self.frame))?;
        self.fields.check(h.object(self.object)?);
        self.entries.check(h.map(self.map)?);
        let list = h.list(self.list)?;
        assert_eq!(list[0], Value::Coroutine(self.frame));
        assert_eq!(list.len(), self.samples.len() + 1);
        for (sample, expected) in list[1..].iter().zip(&self.samples) {
            let Value::F32(x) = sample else {
                panic!("expected f32")
            };
            assert_eq!(x.to_bits(), *expected);
        }
        let f = h.closure(self.closure)?;
        assert_eq!(f.function, self.serial);
        assert_eq!(f.captures, [self.cell, self.cell]);
        assert_eq!(bits64(h.cell(f.captures[1])?), self.shared);
        let c = h.coroutine(self.frame)?;
        assert_eq!(
            (c.function, c.version, c.pc),
            (self.serial, self.serial ^ 17, self.serial.rotate_left(4))
        );
        assert_eq!(
            &c.stack[..4],
            &[
                Value::Object(self.object),
                Value::List(self.list),
                Value::Map(self.map),
                Value::Closure(self.closure)
            ]
        );
        let [.., Value::Vec4(lanes)] = c.stack.as_slice() else {
            panic!("expected vec4")
        };
        assert_eq!(lanes.map(f32::to_bits), LANES);
        Ok(())
    }
}

fn run(seed: u32, steps: usize) -> Result<(), Trap> {
    let mut h = Heap::with_limit(1 << 20)?;
    let initial: Vec<_> = (0..4)
        .map(|serial| Record::new(&mut h, serial))
        .collect::<Result<_, _>>()?;
    let base = h.snapshot();
    let mut expected = None;
    let mut discarded = vec![];
    for _ in 0..3 {
        let mut records = initial.clone();
        let mut random = seed;
        let mut stale = vec![];
        let mut future = vec![];
        for tick in 0..steps {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            let index = (random >> 24) as usize % records.len();
            if tick % 10 == 9 {
                // Vary free order independently of slab order. The next six
                // allocations can reuse the same slots for different kinds.
                let mut old = records[index].handles();
                old.rotate_left(random as usize % 6);
                if random & 0x100 != 0 {
                    old.reverse();
                }
                for v in &old {
                    h.release(v)?;
                }
                stale.extend(old);
                records[index] = Record::new(&mut h, tick as u32)?;
                future.extend(records[index].handles());
                for r in &records {
                    r.check(&h)?;
                }
            } else {
                records[index].mutate(&mut h, tick, random)?;
                records[index].check(&h)?;
            }
        }
        assert_eq!(h.allocations(), 24 + (steps / 10 * 6) as u64);
        for v in stale.iter().chain(&discarded) {
            assert_eq!(h.validate(v), Err(Trap::StaleHandle));
            assert_eq!(h.release(v), Err(Trap::StaleHandle));
        }
        let bytes = h.snapshot().to_bytes();
        if let Some(expected) = &expected {
            assert_eq!(&bytes, expected);
        } else {
            expected = Some(bytes);
        }
        discarded.extend(future);
        h.restore(&base)?;
        assert_eq!(h.allocations(), 24);
        for r in &initial {
            r.check(&h)?;
        }
        for v in &discarded {
            assert_eq!(h.validate(v), Err(Trap::StaleHandle));
        }
    }
    Ok(())
}

#[test]
fn cloned_captures_and_frames_cannot_reenter_an_identical_replay() -> Result<(), Trap> {
    let mut h = Heap::with_limit(4096)?;
    let start = h.snapshot();
    let first = Record::new(&mut h, 1)?;
    let captures = h.closure(first.closure)?.clone();
    let suspended = h.coroutine(first.frame)?.clone();
    let original = h.snapshot();
    for _ in 0..3 {
        h.restore(&start)?;
        let current = Record::new(&mut h, 1)?;
        // Every logical key and generation is identical. Only the host
        // timeline guard can distinguish the old nested references.
        assert_eq!(h.snapshot().to_bytes(), original.to_bytes());
        assert_eq!(h.alloc_closure(captures.clone()), Err(Trap::StaleHandle));
        assert_eq!(h.alloc_coroutine(suspended.clone()), Err(Trap::StaleHandle));
        assert_eq!(
            h.set_cell(captures.captures[0], Value::Null),
            Err(Trap::StaleHandle)
        );
        assert_eq!(h.snapshot().to_bytes(), original.to_bytes());
        current.check(&h)?;
        h.restore(&original)?;
        first.check(&h)?;
        for v in current.handles() {
            assert_eq!(h.validate(&v), Err(Trap::StaleHandle));
        }
    }
    Ok(())
}

#[test]
fn mixed_model_and_three_identical_timelines() -> Result<(), Trap> {
    // Miri exercises the same transitions and all six slabs on a short trace.
    let (seeds, steps) = if cfg!(miri) { (1, 20) } else { (16, 500) };
    for seed in 0..seeds {
        run(seed, steps)?;
    }
    Ok(())
}
