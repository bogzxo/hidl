use hidl_compiler::{
    Module, Profile,
    bytecode::{Code, CompileError},
    compile, emit,
    mir::{self, FnId},
};
fn program(source: &str) -> hidl_compiler::Program {
    let program: hidl_compiler::Program = compile(
        &[Module {
            path: "main.hor",
            source,
        }],
        Profile::Debug,
    );
    assert!(program.error().is_none(), "{:?}", program.error());
    program
}

#[test]
fn compiler_validates_before_emission_and_preserves_each_pc() {
    let src = "func choose(a: bool, b: int): int => a ? b+1 : b/2; let answer=choose(true, 8);";
    let p = program(src);
    for (id, f) in p.mir().functions.iter() {
        let e = p.entry(id).unwrap();
        assert_eq!(p.debug_info(id), Some(e.debug_info.as_slice()));
        assert_eq!(e.code.len(), f.insts.len() + f.blocks.len());
        assert_eq!(e.debug_info.len(), e.code.len());
        let mut pc = 0;
        for block in f.blocks.values() {
            for &inst in &block.insts {
                assert_eq!(e.debug_info[pc].span, f.insts[inst].span);
                pc += 1;
            }
            assert_eq!(e.debug_info[pc].span, block.end.as_ref().unwrap().span);
            pc += 1;
        }
        for site in &e.debug_info {
            assert_eq!(site.file, 0);
            assert!(site.span.text(src).is_some());
        }
    }
    let mut invalid = p.mir().clone();
    invalid.functions[FnId(1)].blocks[mir::Block(0)].end = None;
    assert!(matches!(
        emit(invalid, Profile::Dev),
        Err(CompileError::Verify(_))
    ));
}

#[test]
fn stable_qualified_table_and_linear_scan_reuse() {
    let p = program("func chain(x:int): int { let a=()=>x;let b=()=>x; a()+b()+1+2+3+4+5+6+7+8 }");
    assert_eq!(p.lookup("main.hor", "chain"), Some(FnId(1)));
    assert_eq!(p.lookup("other.hor", "chain"), None);
    let nested = &p.bytecode()[2..];
    assert_eq!(nested.len(), 2);
    assert_ne!(nested[0].name, nested[1].name);
    for e in nested {
        assert!(e.name.starts_with("chain::"));
        assert_eq!(e.version, 1);
    }
    let f = p.entry(FnId(1)).unwrap();
    assert!(f.registers < p.mir().functions[FnId(1)].values.len() / 2);
}

#[test]
fn every_copy_and_branch_stays_in_its_frame() {
    let p = program(
        "func f(x:int): int {var a=1;var b=2;for (i in 0..x) { let c=a; a=b;b=c; if(i==1)continue; b+=i; } a-b}",
    );
    let entry = p.entry(FnId(1)).unwrap();
    let mut copies = 0;
    for op in &entry.code {
        let edges = match op {
            Code::BranchDirect(r, pcs) => {
                assert!((*r as usize) < entry.registers);
                assert!(pcs.iter().all(|&pc| (pc as usize) < entry.code.len()));
                continue;
            }
            Code::Jump(e) => std::slice::from_ref(e),
            Code::Branch(_, arms) => arms.as_slice(),
            _ => continue,
        };
        for edge in edges {
            assert!((edge.pc as usize) < entry.code.len());
            for &(a, b) in &edge.copies {
                assert!(a != b && (a as usize) < entry.registers && (b as usize) < entry.registers);
                copies += 1;
            }
        }
    }
    assert!(copies > 0);
}

#[test]
fn expanded_ops_survive_mir_text() {
    for src in [
        "let v = [1, 2];",
        "let v = 3.2.1; let xs:list<int> = [1,2,3]; let x = xs[^1]; let y = xs[1..^0];",
        "func f(x:dynamic): int => await x;",
        "let m:map<text, int>={k:1}; m[\"b\"]=2; for(k,v in m){let a=new {key:k}; let b=new {key:a.key,value:v};}",
    ] {
        let p = program(src);
        let text = mir::print(p.mir()).unwrap();
        assert_eq!(mir::parse(&text).unwrap(), *p.mir());
    }
}

/// An image keeps a program as the text of its MIR, which doesn't say what names the host had.
#[test]
fn a_program_with_shapes_and_host_names_is_emitted_again() {
    let source = "struct Push { by: vec3 }
func f() { let hit = physics3d.raycast(vec3(0.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), 2.0); Push { by: hit.point } }";
    let input = Module { path: "main.hor", source };
    let resolved = hidl_compiler::resolve_with_effects(&[input], &["physics3d", "physics3d.raycast"]);
    let program = hidl_compiler::compile_resolved(&resolved, Profile::Release).unwrap();
    assert!(!program.mir().records.is_empty());
    let read = mir::parse(&mir::print(program.mir()).unwrap()).unwrap();
    let again = hidl_compiler::bytecode::emit_optimized(read, Profile::Release).unwrap();
    assert_eq!(again.mir(), program.mir());
}

/// An animation and somebody who walks both have a `play`, and one takes more than the other. Which of them stands behind a
/// name that only the scene knows is seen when the game runs.
#[test]
fn a_component_is_handed_what_the_call_gives_and_nothing_behind_it() {
    let source = "func one() => scene.Guard.walks.play(\"wave\");
func between() => scene.Guard.walks.play(\"wave\", sync: true);
func none() => scene.Eye.camera.show();";
    let names: Vec<_> = hidl_compiler::gameplay::schema::NAMES_3D.iter().copied().chain(["scene"]).collect();
    let resolved = hidl_compiler::resolve_with_effects(&[Module { path: "main.hor", source }], &names);
    let program = hidl_compiler::compile_resolved(&resolved, Profile::Debug).unwrap();
    let given = |name| {
        let function = &program.mir().functions[program.lookup("main.hor", name).unwrap()];
        let call = function.insts.values().find(|one| matches!(one.op, mir::Op::CallDyn)).unwrap();
        call.args.len() - 1
    };
    assert_eq!(["one", "between", "none"].map(given), [1, 3, 0]);
}
