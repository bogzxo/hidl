use hidl_compiler::{Module, Profile, mir, try_compile};
use hidl_runtime::{Trap, Value, Vm};
fn machine(source: &str) -> Vm {
    let p = try_compile(
        &[Module {
            path: "lanes.hor",
            source,
        }],
        Profile::Debug,
    )
    .unwrap();
    assert_eq!(&mir::parse(&mir::print(p.mir()).unwrap()).unwrap(), p.mir());
    let mut vm = Vm::load(p).unwrap();
    hidl_std::install(&mut vm, Default::default()).unwrap();
    vm.bindings_mut().install_math().unwrap();
    vm
}
fn call(vm: &mut Vm, name: &str) -> Result<Value, Trap> {
    let f = vm.program().lookup("lanes.hor", name).unwrap();
    vm.call(f, &[])
}
#[test]
fn lanes_arithmetic_swizzles_and_bad_access() {
    let mut vm = machine(
        "func calc()=>((vec3(1,2,3)+vec3(4,3,2))*2-vec3(0,2,4))/2;func x()=>vec2(1,-0.0).y;func swap()=>vec3(1,2,3).zyxz;func own():dynamic=>vec2(1,2);func bad()=>own().z;",
    );
    assert_eq!(call(&mut vm, "calc"), Ok(Value::Vec3([5., 4., 3.])));
    assert_eq!(
        call(&mut vm, "swap").unwrap().lanes(),
        Some([3., 2., 1., 3.].as_slice())
    );
    let Value::F32(x) = call(&mut vm, "x").unwrap() else {
        panic!()
    };
    assert_eq!(x.to_bits(), 0x80000000);
    assert_eq!(call(&mut vm, "bad"), Err(Trap::Fault));
}
#[test]
fn aliases_and_rollback() {
    let mut vm = machine(
        r#"func size()=>"🦀a".length+[1,2].length+core.map.keys(new {a:1}).length;
    func kind()=>typeof(vec2(0,2));func whole()=>abs(-5);
    func pick()=>random.pick([1,2,3,4,5]);"#,
    );
    assert_eq!(call(&mut vm, "size"), Ok(Value::Int(5)));
    assert_eq!(call(&mut vm, "kind"), Ok(Value::Text("vec2".into())));
    assert_eq!(call(&mut vm, "whole"), Ok(Value::Int(5)));
    vm.heap_mut().seed_random(54);
    let s = vm.heap().snapshot();
    let series = |vm: &mut Vm| {
        (0..12)
            .map(|_| call(vm, "pick").unwrap())
            .collect::<Vec<_>>()
    };
    let first = series(&mut vm);
    assert!(first.windows(2).any(|p| p[0] != p[1]));
    vm.heap_mut().restore(&s).unwrap();
    assert_eq!(series(&mut vm), first);
}
