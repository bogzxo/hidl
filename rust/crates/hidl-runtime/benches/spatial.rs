//! A million `quat * vec3` on the VM, the JIT and a loaded image, next to the
//! same loop over the reference in Rust. Run with `cargo bench --bench spatial`.
//!
//! In a chain every rotation waits for the one before it. Over buffers they do
//! not wait, and each one also reads and writes three numbers.
use hidl_aot::{LoadedAotImage, compile_aot_image};
use hidl_compiler::{Module, Profile, compile};
use hidl_native::JitModule;
use hidl_runtime::vm::spatial::reference::quat_rotate;
use hidl_runtime::{BufferData, Value, Vm, buffer::BufferElem};
use std::{hint::black_box, rc::Rc, sync::Arc, time::Instant};

const PATH: &str = "spatial.hor";
const SOURCE: &str = "
func chain(q: quat, v: vec3, n: int): vec3 {
    var p: vec3 = v;
    for (i in 0..n) { p = q * p; }
    p
}
func buffers(q: quat, x: Buffer<f32>, y: Buffer<f32>, n: int): f32 {
    for (i in 0..n) {
        let at = i * 3;
        let p = q * vec3(x[at], x[at + 1], x[at + 2]);
        y[at] = p.x;
        y[at + 1] = p.y;
        y[at + 2] = p.z;
    }
    y[n * 3 - 1]
}
";
const COUNT: usize = 1_000_000;
const SAMPLES: usize = 15;
const TURN: [f32; 4] = [0.0, 0.6, 0.0, 0.8];
const START: [f32; 3] = [1.0, 2.0, 3.0];

/// The best and the median time of one rotation in nanoseconds, after a run
/// that is not counted.
fn measure(mut run: impl FnMut()) -> [f64; 2] {
    run();
    let mut times: Vec<f64> = (0..SAMPLES)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed().as_nanos() as f64 / COUNT as f64
        })
        .collect();
    times.sort_by(f64::total_cmp);
    [times[0], times[SAMPLES / 2]]
}
fn report(tier: &str, chain: [f64; 2], buffers: [f64; 2]) {
    println!(
        "{tier:<16}{:>9.2}{:>9.2}{:>12.2}{:>9.2}",
        chain[0], chain[1], buffers[0], buffers[1]
    );
}
fn input() -> Vec<f32> {
    (0..COUNT * 3)
        .map(|i| (i % 997) as f32 * 0.01 - 5.0)
        .collect()
}

fn script(tier: &str, mut vm: Vm) -> ([f32; 3], f32) {
    let mut make = |values: &[f32]| {
        let mut data = BufferData::new(BufferElem::F32, values.len()).unwrap();
        for (i, &x) in values.iter().enumerate() {
            data.set_f32(i, x).unwrap();
        }
        Value::Buffer(vm.heap_mut().alloc_buffer_data(data).unwrap())
    };
    let turn = Value::Quat(Rc::new(TURN));
    let n = Value::Int(COUNT as i64);
    let chain = [turn.clone(), Value::Vec3(START), n.clone()];
    let buffers = [turn, make(&input()), make(&vec![0.0; COUNT * 3]), n];
    let [chained, buffered] = ["chain", "buffers"].map(|f| vm.program().lookup(PATH, f).unwrap());
    let mut results = (Value::Null, Value::Null);
    let a = measure(|| results.0 = vm.call(chained, black_box(&chain)).unwrap());
    let b = measure(|| results.1 = vm.call(buffered, black_box(&buffers)).unwrap());
    assert!(vm.fault().is_none(), "{:?}", vm.fault());
    report(tier, a, b);
    let (Value::Vec3(p), Value::F32(last)) = results else {
        panic!("{results:?}");
    };
    (p, last)
}
/// The same two loops in Rust.
fn rust() -> ([f32; 3], f32) {
    let (x, mut y) = (input(), vec![0.0f32; COUNT * 3]);
    let mut end = START;
    let a = measure(|| {
        let (q, mut p) = (black_box(TURN), black_box(START));
        for _ in 0..COUNT {
            p = quat_rotate(q, p);
        }
        end = black_box(p);
    });
    let b = measure(|| {
        let q = black_box(TURN);
        for (from, to) in black_box(&x).chunks_exact(3).zip(y.chunks_exact_mut(3)) {
            to.copy_from_slice(&quat_rotate(q, [from[0], from[1], from[2]]));
        }
        black_box(&mut y);
    });
    report("Rust reference", a, b);
    (end, y[COUNT * 3 - 1])
}

fn main() {
    let module = Module {
        path: PATH,
        source: SOURCE,
    };
    let program = compile(&[module], Profile::Release);
    assert!(program.error().is_none(), "{:?}", program.error());
    let program = Arc::new(program);
    let jit = JitModule::compile(program.clone()).unwrap();
    let report = compile_aot_image(&program).unwrap();
    let image = LoadedAotImage::from_bytes(&report.image_bytes).unwrap();
    assert_eq!(image.native_function_count(), 2);

    println!("ns per quat * vec3, {COUNT} a run, {SAMPLES} runs");
    println!(
        "{:<16}{:>18}{:>21}",
        "", "chain best/median", "buffers best/median"
    );
    let plain = Vm::from_shared(program.clone(), Default::default()).unwrap();
    let mut jitted = Vm::from_shared(program, Default::default()).unwrap();
    assert!(jit.install(&mut jitted));
    let mut loaded = Vm::from_shared(image.program().clone(), Default::default()).unwrap();
    assert!(image.install(&mut loaded));
    let expected = script("VM", plain);
    assert_eq!(script("JIT", jitted), expected);
    assert_eq!(script("AOT", loaded), expected);
    assert_eq!(rust(), expected);
}
