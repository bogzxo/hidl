//! Run unchanged on native and wasm32. Any mismatch panics (traps in Wasm).
use hidl_runtime::{
    Heap, Value as V,
    bindings::{Bindings, Kind},
};
use std::hint::black_box;

fn main() {
    let mut h = Heap::with_limit(1 << 20).unwrap();
    let mut bindings = Bindings::default();
    for f in hidl_std::exports() {
        bindings.install(f).unwrap()
    }
    let mut call = |name: &str, a: &[V]| {
        bindings
            .invoke_mut(&mut h, Kind::Engine, name, black_box(a))
            .unwrap()
    };
    for (name, x, y, wide, narrow) in [
        ("sin", 1.0, None, 0x3feaed548f090cee, 0x3f576aa4),
        ("cos", 1.0, None, 0x3fe14a280fb5068c, 0x3f0a5140),
        ("tan", 0.5, None, 0x3fe17b4f5bf3474a, 0x3f0bda7b),
        ("asin", 0.5, None, 0x3fe0c152382d7366, 0x3f060a92),
        ("acos", 0.5, None, 0x3ff0c152382d7366, 0x3f860a92),
        ("atan", 1.0, None, 0x3fe921fb54442d18, 0x3f490fdb),
        // libm 0.2.16 returns one ULP above correctly rounded e.
        ("exp", 1.0, None, 0x4005bf0a8b14576a, 0x402df854),
        ("log", 2.0, None, 0x3fe62e42fefa39ef, 0x3f317218),
        ("log10", 10.0, None, 0x3ff0000000000000, 0x3f800000),
        ("log2", 8.0, None, 0x4008000000000000, 0x40400000),
        ("exp2", 3.0, None, 0x4020000000000000, 0x41000000),
        ("sqrt", 2.0, None, 0x3ff6a09e667f3bcd, 0x3fb504f3),
        ("cbrt", 8.0, None, 0x4000000000000000, 0x40000000),
        ("atan2", 1.0, Some(-1.0), 0x4002d97c7f3321d2, 0x4016cbe4),
        ("pow", 2.0, Some(3.0), 0x4020000000000000, 0x41000000),
        ("hypot", 3.0, Some(4.0), 0x4014000000000000, 0x40a00000),
        ("sqrt", -1.0, None, 0x7ff8000000000000, 0x7fc00000),
        ("sin", -0.0, None, 0x8000000000000000, 0x80000000),
        ("round", -0.5, None, 0xbff0000000000000, 0xbf800000),
        ("trunc", -0.5, None, 0x8000000000000000, 0x80000000),
        ("abs", -0.0, None, 0, 0),
        ("ceil", 0.5, None, 0x3ff0000000000000, 0x3f800000),
        ("floor", -0.5, None, 0xbff0000000000000, 0xbf800000),
        ("log", 0.0, None, 0xfff0000000000000, 0xff800000),
    ] {
        let key = format!("core.math.{name}");
        let inputs = [x, y.unwrap_or_default()];
        let args = &inputs[..1 + usize::from(y.is_some())];
        let V::F64(v) = call(&key, &args.iter().copied().map(V::F64).collect::<Vec<_>>()) else {
            panic!()
        };
        assert_eq!(v.to_bits(), wide, "{name} f64 {x}");
        let V::F32(v) = call(
            &key,
            &args.iter().map(|n| V::F32(*n as f32)).collect::<Vec<_>>(),
        ) else {
            panic!()
        };
        assert_eq!(v.to_bits(), narrow, "{name} f32 {x}");
    }
    for x in [V::F64(f64::from_bits(1)), V::F32(f32::from_bits(1))] {
        assert_eq!(call("core.math.sin", std::slice::from_ref(&x)), x);
    }
    for (index, want) in [
        0xe220a8397b1dcdafu64,
        0x6e789e6aa1b965f4,
        0x06c45d188009454f,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call("core.random.bits", &[V::Int(0), V::Int(index as i64)]),
            V::Int(want as i64)
        );
    }
}

#[test]
fn exact_exports() {
    main()
}
