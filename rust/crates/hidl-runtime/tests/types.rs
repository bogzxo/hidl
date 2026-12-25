#![cfg(feature = "vm")]
use hidl_compiler::{
    Module, Profile,
    bytecode::{Code, CompileError, compile_report},
    compile, emit,
    mir::{self, Global, Type, Unit},
    resolve, types,
};
use hidl_runtime::{
    Trap, Value, Vm,
    vm::{Status, UnitContext},
};

const PROFILES: [Profile; 3] = [Profile::Debug, Profile::Dev, Profile::Release];
fn make(src: &str, p: Profile) -> Vm {
    let code = compile(
        &[Module {
            path: "typed.hor",
            source: src,
        }],
        p,
    );
    assert!(code.error().is_none(), "{src} {:?}", code.error());
    let text = mir::print(code.mir()).unwrap();
    assert_eq!(mir::parse(&text).unwrap(), *code.mir());
    Vm::load(code).unwrap()
}
fn invoke(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value, Trap> {
    let id = vm.program().lookup("typed.hor", name).unwrap();
    vm.call(id, args)
}
fn boundary(vm: &mut Vm, name: &str, args: &[Value], p: Profile) {
    let value = invoke(vm, name, args);
    match p {
        Profile::Debug => {
            assert_eq!(value, Err(Trap::Fault));
            assert_eq!(vm.status(), Status::Paused);
        }
        Profile::Dev => {
            assert_eq!(value, Ok(Value::Null));
            assert_eq!(vm.status(), Status::PendingTick);
        }
        Profile::Release => {
            assert_eq!(value, Ok(Value::Null));
            assert_eq!(vm.status(), Status::Ready);
            assert!(vm.logs().last().unwrap().ends_with("V002"));
            return;
        }
    }
    let fault = vm.fault().unwrap();
    assert_eq!(fault.reason.code(), "V002");
    let frame = fault.trace.last().unwrap();
    assert_eq!(
        vm.program().debug_info(frame.function).unwrap()[frame.pc as usize],
        fault.site
    );
    assert!(
        !fault
            .site
            .span
            .text(&vm.program().mir().files[mir::Source(0)].text)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn typed_boundaries_cannot_be_bypassed_in_any_profile() {
    let source = r#"
    var total: frames = 4fr;
    func param(x: frames): frames => x;
    func store(x: dynamic): frames {total=x; total}
    func pass(x:dynamic): frames => x;
    func cast(x:dynamic): frames => x as frames;
    func captured(x:dynamic):frames {var n:frames=3;let f=()=>n;n=x;f()}
    func use_pair(x:(length,frames)): frames => x[1];
    func accept(x:motion):motion => x;
    "#;
    for p in PROFILES {
        for name in ["param", "store", "pass", "cast", "captured"] {
            let mut vm = make(source, p);
            assert!(
                vm.program()
                    .bytecode()
                    .iter()
                    .flat_map(|e| e.code.iter())
                    .any(|i| matches!(i, Code::GuardType(_, _, Type::Measure(Unit::Frames))))
            );
            assert_eq!(
                invoke(&mut vm, name, &[Value::Frames(4)]),
                Ok(Value::Frames(4))
            );
            boundary(&mut vm, name, &[Value::Int(2)], p);
            assert_eq!(vm.global(Global(0)), Ok(&Value::Frames(4)));
        }
        let mut vm = make(source, p);
        let pair = vm
            .heap_mut()
            .list_from(vec![Value::Px(5.), Value::Int(8)])
            .unwrap();
        boundary(&mut vm, "use_pair", &[Value::Tuple(pair)], p);
        let mut vm = make(source, p);
        boundary(&mut vm, "accept", &[Value::Motion("0P".into())], p);
    }
}

#[test]
fn static_diagnostics_carry_the_whole_operation_or_literal() {
    for (s, code, span) in [
        ("let x=12fr + 1s;", "T004", "12fr + 1s"),
        ("let x=2px * 3deg;", "T004", "2px * 3deg"),
        ("let x=1ms < 2px;", "T004", "1ms < 2px"),
        ("let x: frames=2.3fr;", "T009", "2.3fr"),
        ("let x:f32=1e90;", "T009", "1e90"),
        (
            "let x:int=-9223372036854775809;",
            "T009",
            "-9223372036854775809",
        ),
        ("let x:int=-2.5;", "T009", "-2.5"),
        ("let x:motion=\"236P+P\";", "T005", "\"236P+P\""),
        ("let x:motion=\"5Q\";", "T005", "\"5Q\""),
        ("let x:bool=2;", "T010", "2"),
        ("let x:(frames,length)=(1,2,3);", "T010", "(1,2,3)"),
    ] {
        let m = [Module {
            path: "x",
            source: s,
        }];
        let Err(types::CheckError::Diagnostics(errors)) = types::check(&resolve(&m)) else {
            panic!("{s}")
        };
        assert_eq!(
            (errors[0].code, errors[0].site.span.text(s)),
            (code, Some(span)),
            "{s} {errors:?}"
        );
        for p in PROFILES {
            let program = compile(&m, p);
            assert!(matches!(program.error(),Some(CompileError::Type(e)) if e==&errors));
            assert!(program.bytecode().is_empty());
        }
    }
}

#[test]
fn unit_arithmetic_keeps_dimensions_uses_explicit_context_and_preserves_tuple_order() {
    let src = r#"
    func distances():(length,frames,angle,duration) => (3, 4, -12deg, 0.5s);
    func time():bool => 0.5s == 500ms;
    func add():duration => 50ms+1s;
    func mul():frames=> 3*4fr;
    func div():frames=> 10fr/3;
    func sum():length => 10px+1em+50%+9pt;
    func min():frames=> -9223372036854775808fr;
    func raw():int=>4;
    "#;
    for p in PROFILES {
        let mut vm = make(src, p);
        assert_eq!(invoke(&mut vm, "time", &[]), Ok(Value::Bool(true)));
        assert_eq!(invoke(&mut vm, "raw", &[]), Ok(Value::Int(4)));
        assert_eq!(invoke(&mut vm, "mul", &[]), Ok(Value::Frames(12)));
        assert_eq!(invoke(&mut vm, "div", &[]), Ok(Value::Frames(3)));
        assert_eq!(invoke(&mut vm, "min", &[]), Ok(Value::Frames(i64::MIN)));
        assert_eq!(invoke(&mut vm, "add", &[]), Ok(Value::Milliseconds(1050.)));
        let Value::Tuple(h) = invoke(&mut vm, "distances", &[]).unwrap() else {
            panic!()
        };
        assert_eq!(
            vm.heap().list(h).unwrap(),
            &[
                Value::Px(3.),
                Value::Frames(4),
                Value::Degrees(-12.),
                Value::Milliseconds(500.)
            ]
        );
        vm.unit_context = UnitContext {
            dpi: Some(96.),
            em_px: Some(15.),
            extent_px: Some(200.),
            frames_per_second: Some(60.),
        };
        assert_eq!(invoke(&mut vm, "sum", &[]), Ok(Value::Px(137.)));
        assert_eq!(
            vm.unit_context.convert(&Value::Frames(30), Unit::Ms),
            Ok(Value::Milliseconds(500.))
        );
        assert_eq!(
            vm.unit_context
                .convert(&Value::Milliseconds(500.), Unit::Frames),
            Ok(Value::Frames(30))
        );
        assert!(
            vm.unit_context
                .convert(&Value::Milliseconds(1.), Unit::Frames)
                .is_err()
        );
        vm.unit_context = UnitContext::default();
        assert!(
            vm.unit_context
                .convert(&Value::Frames(1), Unit::Ms)
                .is_err()
        );
        boundary(&mut vm, "sum", &[], p);
    }
}

#[test]
fn shapes_derive_defaults_recheck_ranges_and_keep_motion_separate_from_text() {
    let src = r#"
    struct Action { @range(0, 60) start: frames, active:frames=this.start, input:motion, size:(length,length) }
    const command="236P+K";
    let a=Action { start:3, input:command, size:(6,8) };
    let b=a with {start:7fr};
    func read():frames => b.start;
    func active():frames => b.active;
    func key():motion => a.input;
    func bad(x:dynamic):frames {let c=Action{start:x,input:"5K",size:(4,5)}; c.start}
    "#;
    for p in PROFILES {
        let mut vm = make(src, p);
        assert_eq!(invoke(&mut vm, "read", &[]), Ok(Value::Frames(7)));
        assert_eq!(invoke(&mut vm, "active", &[]), Ok(Value::Frames(3)));
        assert_eq!(
            invoke(&mut vm, "key", &[]),
            Ok(Value::Motion("236P+K".into()))
        );
        boundary(&mut vm, "bad", &[Value::Frames(61)], p);
    }
}

#[test]
fn declared_motion_buttons_survive_checked_mir_and_reject_corrupt_signatures() {
    let r = resolve(&[Module {
        path: "typed.hor",
        source: "func button():motion=>\"123LP+RK\";",
    }]);
    let mut mir = types::check_with_buttons(&r, &["LP", "RK"]).unwrap();
    assert_eq!(mir::parse(&mir::print(&mir).unwrap()).unwrap(), mir);
    let mut vm = Vm::load(emit(mir.clone(), Profile::Debug).unwrap()).unwrap();
    assert_eq!(
        invoke(&mut vm, "button", &[]),
        Ok(Value::Motion("123LP+RK".into()))
    );
    mir.motion_buttons.pop();
    assert!(mir::verify(&mir).is_err());
    assert_eq!(types::invalid_motion("234LP+LP", &["LP", "RK"]), Some("LP"));
    assert_eq!(types::invalid_motion("0P", &["P"]), Some("0"));
}

#[test]
fn tuples_compare_by_elements_and_their_arena_edges_are_traced() {
    let src = r#"
        let x=(3fr, (0.5s, "jump"));
        let y=(3fr, (500ms, "jump"));
        func same():bool=>x==y;
        func different():bool=>x!=(3fr,(501ms,"jump"));
    "#;
    for p in PROFILES {
        let mut vm = make(src, p);
        vm.initialize().unwrap();
        vm.heap_mut().set_gc_interval(1.try_into().unwrap());
        let before = vm.heap().snapshot().to_bytes();
        vm.finish_tick().unwrap();
        assert_eq!(invoke(&mut vm, "same", &[]), Ok(Value::Bool(true)));
        assert_eq!(invoke(&mut vm, "different", &[]), Ok(Value::Bool(true)));
        let mut second = make(src, p);
        second.initialize().unwrap();
        second.heap_mut().set_gc_interval(1.try_into().unwrap());
        assert_eq!(second.heap().snapshot().to_bytes(), before);
    }
}

#[test]
fn numeric_literals_apply_context_once_without_retyping_an_expression() {
    let src = r#"
        func divide():float => 5/2;
        func narrow(x:f32):f32 => 1.0+(x+0.25);
        func mixed(x:f32):float => x+1;
        func exact():bool => 9007199254740993 > 9007199254740992.0;
        func wrap():int => 9223372036854775807+1;
        func indexed():frames { let xs:list<frames>=[2]; xs.push(3);xs[0]=4; xs[0] }
    "#;
    for p in PROFILES {
        let mut vm = make(src, p);
        assert_eq!(invoke(&mut vm, "divide", &[]), Ok(Value::F64(2.)));
        assert_eq!(
            invoke(&mut vm, "narrow", &[Value::F32(0.25)]),
            Ok(Value::F32(1.5))
        );
        assert_eq!(
            invoke(&mut vm, "mixed", &[Value::F32(0.25)]),
            Ok(Value::F64(1.25))
        );
        assert_eq!(invoke(&mut vm, "exact", &[]), Ok(Value::Bool(true)));
        assert_eq!(invoke(&mut vm, "wrap", &[]), Ok(Value::Int(i64::MIN)));
        assert_eq!(invoke(&mut vm, "indexed", &[]), Ok(Value::Frames(4)));
    }
}

#[test]
fn a_variable_that_begins_with_null_takes_what_comes() {
    let src = r#"
        func most(): dynamic { var best = null; for x in [2, 5, 3] { if best == null || x > best { best = x; } } best }
        func named(): bool { var found = null; if found == null { found = "a"; } found == "a" }
        func none(): bool { var best = null; best == null }
    "#;
    for p in PROFILES {
        let mut vm = make(src, p);
        assert_eq!(invoke(&mut vm, "most", &[]), Ok(Value::Int(5)));
        assert_eq!(invoke(&mut vm, "named", &[]), Ok(Value::Bool(true)));
        assert_eq!(invoke(&mut vm, "none", &[]), Ok(Value::Bool(true)));
    }
}

#[test]
fn unresolved_length_is_storable_without_layout_context() {
    let src = "struct Layout { width:length, gap:length } let box1=Layout { width:50%,gap:8 }; func width():length=>box1.width; func gap():length=>box1.gap; func pixels():px=>width();";
    for p in PROFILES {
        let mut vm = make(src, p);
        assert_eq!(invoke(&mut vm, "width", &[]), Ok(Value::Percent(50.)));
        assert_eq!(invoke(&mut vm, "gap", &[]), Ok(Value::Px(8.)));
        vm.unit_context.extent_px = Some(480.);
        assert_eq!(invoke(&mut vm, "pixels", &[]), Ok(Value::Px(240.)));
        vm.unit_context.extent_px = None;
        boundary(&mut vm, "pixels", &[], p);
    }
}

#[test]
fn aliased_containers_reject_bad_writes_before_mutation() {
    for p in PROFILES {
        for write in ["alias[0]=x", "a[0]=x", "a.push(x)"] {
            let mut vm = make(
                &format!(
                    "let a:list<frames>=[1,2fr];let alias:dynamic=a;func write(x:dynamic){{{write};}}"
                ),
                p,
            );
            vm.initialize().unwrap();
            boundary(&mut vm, "write", &[Value::Milliseconds(1.)], p);
            let Value::List(h) = vm.global(Global(0)).unwrap() else {
                panic!()
            };
            assert_eq!(
                vm.heap().list(*h).unwrap(),
                [Value::Frames(1), Value::Frames(2)]
            );
        }
    }
}

#[test]
fn a_unit_is_no_name_of_a_value() {
    let files = [Module {
        path: "x",
        source: "let size:length=3; let value=s;",
    }];
    let r = resolve(&files);
    assert_eq!(r.errors.len(), 1);
    assert_eq!(r.errors[0].site.span.text(files[0].source), Some("s"));
}

#[test]
fn dynamic_numbers_cast_and_frozen_annotations_freeze() {
    let program = compile(
        &[Module {
            path: "t.hor",
            source: r#"
            class Road(bands = 24) {
                func depth(): f32 { (bands - 1) as f32 }
                func text(): int { let t: dynamic = "7"; t as int }
            }
            func depth(): f32 { let r = Road(); let d: f32 = r.depth(); d }
            func text(): int { let r = Road(); let d: int = r.text(); d }
            func grid(): int {
                let grid: frozen list<int> = [4, 5, 6];
                grid[1] + grid.length
            }
            "#,
        }],
        Profile::Debug,
    );
    assert!(program.error().is_none(), "{:?}", program.error());
    let mut vm = Vm::load(program).unwrap();
    let mut call = |name: &str| {
        let id = vm.program().lookup("t.hor", name).unwrap();
        vm.call(id, &[])
    };
    assert_eq!(call("depth"), Ok(Value::F32(23.0)));
    assert_eq!(call("grid"), Ok(Value::Int(8)));
    // Text never converts to a number.
    assert!(call("text").is_err());
}

#[test]
fn a_tuple_is_a_vector_where_one_is_expected() {
    for p in PROFILES {
        let mut vm = make(
            "struct A { p: vec2, q: vec3 = (1, 2, 3) }
            class Foe(at: vec2, hp: int = 5) { var goal: vec2 = at; var h: int = hp; }
            func half(v: vec2): vec2 { return v * 0.5; }
            func field(): f32 { let a = A { p: (3, 4) }; return a.p.x + a.p.y + a.q.z; }
            func call(): f32 { return half((2, 4)).y; }
            func add(x: f32): f32 { let v: vec2 = (x, 1); return ((v + (0, 1)) * (2, 2)).y; }
            func named(): int { let f = Foe((1, 2), hp: 7); f.goal = (3, 4); return f.h; }
            func swapped(): int { return Foe(hp: 8, at: (1, 2)).h; }
            func left(): int { return Foe(at: (1, 2)).h; }
            func same(): bool { let v = vec2(1, 2); return v == (1, 2); }
            func later(v): f32 { return (v + (0, 1)).y; }
            func both(v: vec2, w): f32 { return (v / (2, 4) + 6 / v + 2 * w + 4 / w).y; }
            func given(): f32 { let t = (1, 2); return half(t).y; }",
            p,
        );
        let number = Value::F32(10.0);
        assert_eq!(invoke(&mut vm, "field", &[]), Ok(number), "{p:?}");
        assert_eq!(invoke(&mut vm, "call", &[]), Ok(Value::F32(2.0)));
        let x = [Value::F32(1.0)];
        assert_eq!(invoke(&mut vm, "add", &x), Ok(Value::F32(4.0)));
        assert_eq!(invoke(&mut vm, "named", &[]), Ok(Value::Int(7)));
        assert_eq!(invoke(&mut vm, "swapped", &[]), Ok(Value::Int(8)));
        assert_eq!(invoke(&mut vm, "left", &[]), Ok(Value::Int(5)));
        assert_eq!(invoke(&mut vm, "same", &[]), Ok(Value::Bool(true)));
        let v = [Value::Vec2([1.0, 2.0])];
        assert_eq!(invoke(&mut vm, "later", &v), Ok(Value::F32(3.0)));
        let both = [Value::Vec2([1.0, 2.0]), Value::Vec2([1.0, 2.0])];
        assert_eq!(invoke(&mut vm, "both", &both), Ok(Value::F32(9.5)));
        assert_eq!(invoke(&mut vm, "given", &[]), Ok(Value::F32(1.0)));
    }
}

#[test]
fn a_struct_that_is_called_or_changed_says_what_to_write() {
    let first = |body: &str| {
        let source = format!(
            "struct A {{ a: int, b: int = 2 }}\nclass Foe(h: int, g: int = 1) {{ }}\nfunc f() {{ {body} }}"
        );
        let sources = [Module {
            path: "a.hor",
            source: &source,
        }];
        let mode = types::TypingMode::default();
        let code = compile_report(&sources, Profile::Release, mode);
        let error = (code.diagnostics.first())
            .unwrap_or_else(|| panic!("{body} is accepted"))
            .clone();
        let new = error.fixes.first().map(|fix| {
            assert_eq!(fix.edits.len(), 1);
            fix.edits[0].1.clone()
        });
        (error.code.to_string(), error.message, new)
    };
    let (code, message, fix) = first("let s = A(a: 1);");
    assert_eq!(
        (code.as_str(), fix.as_deref()),
        ("P007", Some("A { a: 1 }")),
        "{message}"
    );
    assert_eq!(
        first("let s = A(1, 3);").2.as_deref(),
        Some("A { a: 1, b: 3 }")
    );
    let (_, message, fix) = first("var s = A { a: 1 }; s.a = 3;");
    assert_eq!(fix.as_deref(), Some("s = s with { a: 3 }"), "{message}");
    let (_, message, fix) = first("var s = A { a: 1 }; s.a += 3;");
    assert_eq!(
        fix.as_deref(),
        Some("s = s with { a: s.a + 3 }"),
        "{message}"
    );
    for (body, says) in [
        ("Foe(x: 3);", "no parameter 'x'"),
        ("Foe(3, h: 3);", "already has a value"),
        ("Foe(h: 3, 4);", "go before"),
    ] {
        let message = first(body).1;
        assert!(message.contains(says), "{body}: {message}");
    }
}
