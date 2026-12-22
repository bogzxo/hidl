use hidl_compiler::{Module, Profile, bytecode::compile_debug, compile_resolved, resolve};
use hidl_runtime::{
    Trap, Value as V, Vm,
    vm::{Limits, Reason},
};
const SCRIPT: &str = "var seed=1; func add(x:int):int=>x+seed; func main():int{ var a=0; for(i in 0..3){ a=add(a); } a }";
#[test]
fn instructions_preserve_cost_and_result_across_initialization() {
    let res = resolve(&[Module {
        path: "test.hor",
        source: SCRIPT,
    }]);
    let plain = compile_resolved(&res, Profile::Debug).unwrap();
    let p = compile_debug(&res).unwrap();
    let main = p.lookup("test.hor", "main").unwrap();
    let mut reference = Vm::load(plain).unwrap();
    let expected = reference.call(main, &[]).unwrap();
    let mut paused = Vm::load(p).unwrap();
    paused.debug_arm().unwrap();
    let mut result = paused.call(main, &[]);
    let mut count = 0;
    while result == Err(Trap::DebugStop) {
        assert!(paused.fault().is_none());
        assert_eq!(paused.steps(), count);
        assert!(paused.paused_frame(0).is_some());
        assert_eq!(paused.call(main, &[]), Err(Trap::Busy));
        count += 1;
        assert!(count <= reference.steps());
        result = paused.debug_step()
    }
    assert_eq!(result, Ok(expected));
    assert_eq!(paused.steps(), reference.steps());
    assert_eq!(paused.debug_step(), Err(Trap::Busy));
}
#[test]
fn step_budget_survives_stops() {
    let res = resolve(&[Module {
        path: "test.hor",
        source: SCRIPT,
    }]);
    let p = compile_debug(&res).unwrap();
    let main = p.lookup("test.hor", "main").unwrap();
    let mut vm = Vm::with_limits(
        p,
        Limits {
            steps: 7,
            ..Limits::default()
        },
    )
    .unwrap();
    vm.debug_arm().unwrap();
    assert_eq!(vm.call(main, &[]), Err(Trap::DebugStop));
    for _ in 0..7 {
        assert_eq!(vm.debug_step(), Err(Trap::DebugStop))
    }
    assert_eq!(vm.debug_step(), Err(Trap::Fault));
    assert_eq!(vm.fault().unwrap().reason, Reason::Steps(7));
    assert!(vm.patch_value(V::Int(0)).is_err());
    assert_eq!(vm.debug_step(), Err(Trap::Busy));
    let mut release = Vm::load(compile_resolved(&res, Profile::Release).unwrap()).unwrap();
    assert_eq!(release.debug_arm(), Err(Trap::Busy));
}
