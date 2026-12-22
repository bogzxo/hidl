//! Q2. Run with cargo bench --bench vectors. No dependencies or allocator hooks.
use hidl_runtime::Value;
use std::{hint::black_box, rc::Rc, time::Instant};

trait Register: Clone {
    fn scalar(x: f64) -> Self;
    fn vector<const N: usize>(x: [f32; N]) -> Self;
    fn step(&mut self) -> f64;
}

fn advance<const N: usize>(v: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| v[i] * 0.995 + v[(i + 1) % N] * 0.003 + 0.125)
}

macro_rules! layout {
    ($name:ident, $two:ty, $three:ty, $four:ty) => {
        #[derive(Clone)]
        enum $name {
            Number(f64),
            V2($two),
            V3($three),
            V4($four),
        }

        impl Register for $name {
            fn scalar(x: f64) -> Self {
                Self::Number(x)
            }

            fn vector<const N: usize>(x: [f32; N]) -> Self {
                match N {
                    2 => Self::V2([x[0], x[1]].into()),
                    3 => Self::V3([x[0], x[1], x[2]].into()),
                    4 => Self::V4([x[0], x[1], x[2], x[3]].into()),
                    _ => unreachable!(),
                }
            }

            fn step(&mut self) -> f64 {
                // Immutable results. One fresh allocation per Rc-backed update.
                match self {
                    Self::Number(x) => {
                        *x = *x * 0.998 + 0.125;
                        *x
                    }
                    Self::V2(v) => {
                        *v = advance([v[0], v[1]]).into();
                        f64::from(v[0])
                    }
                    Self::V3(v) => {
                        *v = advance([v[0], v[1], v[2]]).into();
                        f64::from(v[0])
                    }
                    Self::V4(v) => {
                        *v = advance([v[0], v[1], v[2], v[3]]).into();
                        f64::from(v[0])
                    }
                }
            }
        }
    };
}

layout!(Inline, [f32; 2], [f32; 3], [f32; 4]);
layout!(Shared, Rc<[f32; 2]>, Rc<[f32; 3]>, Rc<[f32; 4]>);
layout!(Hybrid, [f32; 2], [f32; 3], Rc<[f32; 4]>);

// Also exercise the complete register enum, including its real clone/drop glue.
impl Register for Value {
    fn scalar(x: f64) -> Self {
        Self::F64(x)
    }

    fn vector<const N: usize>(x: [f32; N]) -> Self {
        match N {
            2 => Self::Vec2([x[0], x[1]]),
            3 => Self::Vec3([x[0], x[1], x[2]]),
            4 => Self::Vec4(Rc::new([x[0], x[1], x[2], x[3]])),
            _ => unreachable!(),
        }
    }

    fn step(&mut self) -> f64 {
        match self {
            Self::F64(x) => {
                *x = *x * 0.998 + 0.125;
                *x
            }
            Self::Vec2(v) => {
                *v = advance(*v);
                f64::from(v[0])
            }
            Self::Vec3(v) => {
                *v = advance(*v);
                f64::from(v[0])
            }
            Self::Vec4(v) => {
                *v = Rc::new(advance(**v));
                f64::from(v[0])
            }
            _ => unreachable!(),
        }
    }
}

const COUNT: usize = 131_072;
const TICKS: usize = 24;
const SAMPLES: usize = 7;

fn measure<R: Register>(mix: [u32; 3]) -> u64 {
    let [a, b, c] = mix;
    let mut seed = 42u32;
    let initial: Vec<R> = (0..COUNT)
        .map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = (i % 512) as f32;
            match (seed >> 16) % 100 {
                n if n < a => R::vector([x, 2.0]),
                n if n < a + b => R::vector([x, 2.0, -1.0]),
                n if n < a + b + c => R::vector([x, 2.0, -1.0, 0.9]),
                _ => R::scalar(f64::from(x)),
            }
        })
        .collect();
    let mut tick = [0.; SAMPLES];
    let mut copy = [0.; SAMPLES];
    let mut checksum = 0.0;
    for pass in 0..=SAMPLES {
        let mut registers = initial.clone();
        let mut sum = 0.;
        let start = Instant::now();
        for _ in 0..TICKS {
            for r in black_box(&mut registers) {
                sum += r.step();
            }
        }
        let elapsed = start.elapsed();
        checksum = black_box(sum);
        let start = Instant::now();
        for _ in 0..TICKS {
            drop(black_box(registers.clone()));
        }
        let cloned = start.elapsed();
        if pass > 0 {
            let scale = 1e9 / (COUNT * TICKS) as f64;
            tick[pass - 1] = elapsed.as_secs_f64() * scale;
            copy[pass - 1] = cloned.as_secs_f64() * scale;
        }
    }
    tick.sort_by(f64::total_cmp);
    copy.sort_by(f64::total_cmp);
    println!(
        "{:25} {:2} B  update {:6.2} ns  clone/drop {:6.2} ns",
        std::any::type_name::<R>(),
        size_of::<R>(),
        tick[SAMPLES / 2],
        copy[SAMPLES / 2]
    );
    checksum.to_bits()
}

fn main() {
    for mix in [[3, 1, 1], [25, 40, 5], [0, 0, 100]] {
        println!("vec2/vec3/vec4 percentages {mix:?}, remainder scalar");
        let sum = measure::<Inline>(mix);
        assert_eq!(sum, measure::<Shared>(mix));
        assert_eq!(sum, measure::<Hybrid>(mix));
        assert_eq!(sum, measure::<Value>(mix));
    }
}
