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
    bindings.install_math().unwrap();
    // The functions without a module are effects, those of the library are not.
    let mut call = |name: &str, a: &[V]| {
        let kind = if name.contains('.') {
            Kind::Engine
        } else {
            Kind::Effect
        };
        bindings
            .invoke_mut(&mut h, kind, name, black_box(a))
            .unwrap()
    };
    for (name, x, y, wide) in [
        ("sin", 1.0, None, 0x3feaed548f090cee),
        ("cos", 1.0, None, 0x3fe14a280fb5068c),
        ("tan", 0.5, None, 0x3fe17b4f5bf3474a),
        ("asin", 0.5, None, 0x3fe0c152382d7366),
        ("acos", 0.5, None, 0x3ff0c152382d7366),
        ("atan", 1.0, None, 0x3fe921fb54442d18),
        // libm 0.2.16 returns one ULP above correctly rounded e.
        ("exp", 1.0, None, 0x4005bf0a8b14576a),
        ("log", 2.0, None, 0x3fe62e42fefa39ef),
        ("log10", 10.0, None, 0x3ff0000000000000),
        ("log2", 8.0, None, 0x4008000000000000),
        ("exp2", 3.0, None, 0x4020000000000000),
        ("sqrt", 2.0, None, 0x3ff6a09e667f3bcd),
        ("cbrt", 8.0, None, 0x4000000000000000),
        ("atan2", 1.0, Some(-1.0), 0x4002d97c7f3321d2),
        ("pow", 2.0, Some(3.0), 0x4020000000000000),
        ("hypot", 3.0, Some(4.0), 0x4014000000000000),
        ("sqrt", -1.0, None, 0x7ff8000000000000),
        ("sin", -0.0, None, 0x8000000000000000),
        ("round", -0.5, None, 0xbff0000000000000),
        ("trunc", -0.5, None, 0x8000000000000000),
        ("abs", -0.0, None, 0),
        ("ceil", 0.5, None, 0x3ff0000000000000),
        ("floor", -0.5, None, 0xbff0000000000000),
        ("log", 0.0, None, 0xfff0000000000000),
    ] {
        let plain = [
            "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sqrt", "round", "abs", "ceil",
            "floor",
        ]
        .contains(&name);
        let key = if plain {
            name.into()
        } else {
            format!("core.math.{name}")
        };
        let inputs = [x, y.unwrap_or_default()];
        let args = &inputs[..1 + usize::from(y.is_some())];
        // What finds an angle gives one, in degrees.
        let turn = name.starts_with('a') && name != "abs";
        let wide = if turn {
            f64::from_bits(wide).to_degrees().to_bits()
        } else {
            wide
        };
        let (V::F64(v) | V::Degrees(v)) =
            call(&key, &args.iter().copied().map(V::F64).collect::<Vec<_>>())
        else {
            panic!()
        };
        assert_eq!(v.to_bits(), wide, "{name} f64 {x}");
        // Those without a module keep the type of their numbers, the others calculate as `float`.
        let narrow: Vec<_> = args.iter().map(|n| V::F32(*n as f32)).collect();
        match call(&key, &narrow) {
            V::F32(v) if plain && x.fract() == 0.0 && name != "sin" && name != "cos" => {
                let near = f64::from_bits(wide) as f32;
                assert!(v == near || v.is_nan() && near.is_nan(), "{name} f32 {x}");
            }
            V::F32(_) if plain => {}
            V::Degrees(v) if turn => assert_eq!(v.to_bits(), wide, "{name} f32 {x}"),
            V::F64(v) if !plain => assert_eq!(v.to_bits(), wide, "{name} f32 {x}"),
            other => panic!("{name} {other:?}"),
        }
    }
    let least = f32::from_bits(1);
    for (x, same) in [
        (V::F64(f64::from_bits(1)), V::F64(f64::from_bits(1))),
        (V::F32(least), V::F32(least)),
    ] {
        assert_eq!(call("sin", &[x]), same);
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
