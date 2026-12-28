//! `quat` and `mat4` in the compiler: the MIR they give and its text form, what
//! the types accept and what they say otherwise, and that a script which has its
//! own `quat`, `mat4`, `length` and so on keeps them.
use hidl_compiler::{
    Module, Profile, Program, compile, compile_report, compile_resolved,
    mir::{self, Effects, Function, Op, SpatialOp, Type},
    resolve, resolve_with_effects,
    types::TypingMode,
};

const PATH: &str = "spatial.hor";

fn input(source: &str) -> [Module<'_>; 1] {
    [Module { path: PATH, source }]
}
fn accept(source: &str) -> Program {
    let program = compile(&input(source), Profile::Release);
    assert!(program.error().is_none(), "{source}\n{:?}", program.error());
    program
}
/// Lowered, not optimised, so every operation written is still there.
fn lowered(source: &str) -> mir::Module {
    mir::lower(&resolve(&input(source))).unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}
fn function<'a>(module: &'a mir::Module, name: &str) -> &'a Function {
    module.functions.values().find(|f| f.name == name).unwrap()
}
fn count(function: &Function, wanted: impl Fn(&Op) -> bool) -> usize {
    let insts = function.blocks.values().flat_map(|b| &b.insts);
    insts.filter(|&&i| wanted(&function.insts[i].op)).count()
}
/// The message and source text of the only error, in both typing modes.
fn reject(source: &str) -> (String, String) {
    let [loose, checked] = [TypingMode::Loose, TypingMode::Checked].map(|mode| {
        let output = compile_report(&input(source), Profile::Release, mode);
        let errors: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|d| d.severity.is_error())
            .collect();
        let [error] = errors[..] else {
            panic!("{mode:?} {source}\n{errors:?}")
        };
        assert_eq!(error.code, "T010", "{source}\n{}", error.message);
        let at = error.site.span.text(source).unwrap_or("").to_owned();
        (error.message.clone(), at)
    });
    assert_eq!(loose, checked);
    loose
}

/// One expression for each form of each operation, with the parameters it uses.
const FORMS: &[(SpatialOp, &str, &str, &str)] = {
    use SpatialOp as S;
    &[
        (S::QuatMul, "a: quat, b: quat", "quat", "a * b"),
        (S::QuatRotate, "a: quat, b: vec3", "vec3", "a * b"),
        (S::QuatRotate, "a: quat, b: vec3", "vec3", "rotate_vec3(a, b)"),
        (S::Slerp, "a: quat, b: quat, t: f32", "quat", "slerp(a, b, t)"),
        (S::Nlerp, "a: quat, b: quat, t: f32", "quat", "nlerp(a, b, t)"),
        (
            S::RotateToward,
            "a: quat, b: quat, t: f32",
            "quat",
            "quat.rotate_toward(a, b, t * 1deg)",
        ),
        (S::AxisAngle, "a: vec3, t: f32", "quat", "quat.axis_angle(a, t * 1deg)"),
        (S::LookAt, "a: vec3, b: vec3", "quat", "quat.look_at(a, b)"),
        (
            S::LookAt,
            "a: vec3, b: vec3, c: vec3",
            "quat",
            "quat.look_at(a, b, c)",
        ),
        (S::FromEuler, "a: vec3", "quat", "quat.from_euler(a.x * 1deg, a.y * 1deg, 1deg * a.z)"),
        (S::ToEuler, "a: quat", "vec3", "a.euler"),
        (S::Mat4Mul, "a: mat4, b: mat4", "mat4", "a * b"),
        (S::Mat4MulVec4, "a: mat4, b: vec4", "vec4", "a * b"),
        (S::TransformPoint, "a: mat4, b: vec3", "vec3", "transform_point(a, b)"),
        (S::TransformVector, "a: mat4, b: vec3", "vec3", "transform_vector(a, b)"),
        (S::Transpose, "a: mat4", "mat4", "transpose(a)"),
        (S::Trs, "a: vec3, b: quat, c: vec3", "mat4", "mat4.trs(a, b, c)"),
        (
            S::Perspective,
            "a: f32, b: f32, c: f32",
            "mat4",
            "mat4.perspective(a * 1deg, b, c)",
        ),
        (S::Inverse, "a: quat", "quat", "inverse(a)"),
        (S::Inverse, "a: mat4", "mat4", "inverse(a)"),
        (S::Inverse, "a: dynamic", "dynamic", "inverse(a)"),
        (S::Normalize, "a: vec2", "vec2", "normalize(a)"),
        (S::Normalize, "a: vec3", "vec3", "normalize(a)"),
        (S::Normalize, "a: vec4", "vec4", "normalize(a)"),
        (S::Normalize, "a: quat", "quat", "normalize(a)"),
        (S::Normalize, "a: dynamic", "dynamic", "normalize(a)"),
        (S::Dot, "a: vec2, b: vec2", "f32", "dot(a, b)"),
        (S::Dot, "a: vec3, b: vec3", "f32", "dot(a, b)"),
        (S::Dot, "a: vec4, b: vec4", "f32", "dot(a, b)"),
        (S::Dot, "a: quat, b: quat", "f32", "dot(a, b)"),
        (S::Dot, "a: dynamic, b: dynamic", "f32", "dot(a, b)"),
        (S::Cross, "a: vec3, b: vec3", "vec3", "cross(a, b)"),
        (S::Cross, "a: vec2, b: vec2", "f32", "cross(a, b)"),
        (S::Cross, "a: dynamic, b: dynamic", "dynamic", "cross(a, b)"),
        (S::Length, "a: vec2", "f32", "length(a)"),
        (S::Length, "a: vec3", "f32", "length(a)"),
        (S::Length, "a: vec4", "f32", "length(a)"),
        (S::Length, "a: dynamic", "f32", "length(a)"),
        (S::Distance, "a: vec2, b: vec2", "f32", "distance(a, b)"),
        (S::Distance, "a: vec3, b: vec3", "f32", "distance(a, b)"),
        (S::Distance, "a: vec4, b: vec4", "f32", "distance(a, b)"),
        (S::Distance, "a: dynamic, b: dynamic", "f32", "distance(a, b)"),
    ]
};

#[test]
fn every_spatial_op_round_trips_mir_text() {
    let mut source: String = FORMS
        .iter()
        .enumerate()
        .map(|(i, (_, params, result, body))| format!("func f{i}({params}): {result} => {body};\n"))
        .collect();
    source.push_str(
        "func lanes(x: f32): quat => quat(x, 0.0, 0.0, 1.0);\n\
         func columns(a: vec4): mat4 => mat4(a, a, a, a);\n\
         func read(q: quat): f32 => q.x + q.y + q.z + q.w;\n\
         func same(a: mat4, b: mat4): bool => a == b;\n\
         func names(): quat { let m = mat4.identity; quat.identity }\n\
         func many(all: list<quat>, more: list<mat4>): quat { more[0] = mat4.identity; all[0] }\n",
    );
    let module = lowered(&source);
    let optimised = accept(&source);
    for module in [&module, optimised.mir()] {
        mir::verify(module).unwrap();
        let text = mir::print(module).unwrap();
        let copy = mir::parse(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        assert_eq!(&copy, module);
        assert_eq!(mir::print(&copy).unwrap(), text);
        for (i, (op, params, _, body)) in FORMS.iter().enumerate() {
            let f = function(&copy, &format!("f{i}"));
            assert_eq!(count(f, |o| *o == Op::Spatial(*op)), 1, "{params}: {body}");
            // Only a form that is chosen at run time can fault.
            let expected = if params.contains("dynamic") {
                Effects::TRAP
            } else {
                Effects::PURE
            };
            for inst in f.insts.values().filter(|i| i.op == Op::Spatial(*op)) {
                assert_eq!(inst.effects, expected, "{params}: {body}");
            }
            assert!(text.contains(&format!("spatial:{}", op.name())), "{op:?}");
        }
    }
    for op in SpatialOp::ALL {
        assert!(FORMS.iter().any(|(form, ..)| form == op), "{op:?}");
        assert_eq!(SpatialOp::parse(op.name()), Some(*op));
    }
    assert_eq!(SpatialOp::parse("quat.add"), None);
    // An unknown operation is an error, not another one.
    let text = mir::print(&module).unwrap();
    assert!(mir::parse(&text.replace("spatial:quat.mul", "spatial:quat.add")).is_err());
}

#[test]
fn the_verifier_refuses_operands_of_another_type() {
    let base = lowered("func f(a: quat, b: quat, v: vec4): quat { let w = v; a * b }");
    mir::verify(&base).unwrap();
    let id = base.functions.iter().find(|(_, f)| f.name == "f").unwrap().0;
    for op in SpatialOp::ALL {
        let mut module = base.clone();
        let f = &mut module.functions[id];
        let inst = f
            .insts
            .values_mut()
            .find(|i| i.op == Op::Spatial(SpatialOp::QuatMul))
            .unwrap();
        inst.op = Op::Spatial(*op);
        // Two quats that give a quat are one operation, and no other.
        assert_eq!(mir::verify(&module).is_ok(), *op == SpatialOp::QuatMul, "{op:?}");
    }
    let mut module = base.clone();
    let f = &mut module.functions[id];
    let vector = f.values.iter().find(|(_, v)| v.ty == Type::Vec4).unwrap().0;
    let product = f
        .insts
        .values_mut()
        .find(|i| i.op == Op::Spatial(SpatialOp::QuatMul))
        .unwrap();
    product.args[1] = vector;
    assert!(mir::verify(&module).is_err(), "a vec4 is not a quat");
}

#[test]
fn a_quat_and_a_vec4_are_different_types() {
    let cases = [
        // Declared types
        ("func f(v: vec4) { let q: quat = v; }", "v", "Expected quat, found vec4"),
        ("func f(q: quat) { let v: vec4 = q; }", "q", "Expected vec4, found quat"),
        ("func f(q: quat): vec4 => q;", "q", "Expected vec4, found quat"),
        ("func f(v: vec4): mat4 => mat4(v, v, v, quat.identity);", "quat.identity", "Expected vec4, found quat"),
        // Operators that rotations and matrices do not have
        ("func f(q: quat) => q + q;", "q + q", "'+' doesn't support quat and quat"),
        ("func f(q: quat) => q * 2.0;", "q * 2.0", "'*' doesn't support quat and float"),
        ("func f(q: quat, v: vec3) => v * q;", "v * q", "The rotation must come first: q * v."),
        ("func f(q: quat) => -q;", "-q", "'-' doesn't support a quat"),
        ("func f(m: mat4) => m + m;", "m + m", "'+' doesn't support mat4 and mat4"),
        ("func f(m: mat4, v: vec3) => m * v;", "m * v", "Use transform_point(m, v)"),
        ("func f(q: quat, m: mat4) => q == m;", "q == m", "'==' doesn't support quat and mat4"),
        ("func f(q: quat, v: vec4) => q == v;", "q == v", "'==' doesn't support quat and vec4"),
        // Members and calls
        ("func f(q: quat) => q.xyz;", "xyz", "A quat has no member 'xyz'"),
        ("func f(m: mat4) => m.x;", "x", "A mat4 has no member 'x'"),
        ("func f() => quat.zero;", "zero", "quat has no member 'zero'"),
        ("func f() => mat4.look_at();", "look_at", "mat4 has no member 'look_at'"),
        ("func f() => quat(1.0, 2.0);", "(1.0, 2.0)", "quat requires 4 arguments, found 2"),
        ("func f(q: quat) => slerp(q, q);", "(q, q)", "slerp requires 3 arguments, found 2"),
        ("func f(v: vec3) => quat.look_at(v);", "(v)", "quat.look_at requires 2 or 3 arguments"),
        ("func f(q: quat) => length(q);", "(q)", "length requires a vector, found quat"),
        ("func f(a: vec3, b: vec2) => dot(a, b);", "(a, b)", "found vec3 and vec2"),
        ("func f(v: vec3) => quat.axis_angle(v, 90);", "90", "Expected angle, found int. Use `90deg`."),
        ("func f(v: vec3, n: f32) => quat.axis_angle(v, n);", "n", "If it is in degrees, multiply it by `1deg`."),
        ("func f(v: vec3) => quat.from_euler(v);", "v", "`quat.from_euler(0deg, 90deg, 0deg)`"),
        ("func f(y: f32, x: f32): vec3 => atan2(y, x);", "atan2(y, x)", "`transform.orientation = quat.axis_angle("),
        ("func f(y: f32, x: f32) => vec3(0, atan2(y, x), 0);", "atan2(y, x)", "by `1deg` to get degrees"),
        ("func f() => slerp;", "slerp", "'slerp' is a built-in function and must be called here"),
    ];
    for (source, at, expected) in cases {
        let (message, found) = reject(source);
        assert!(message.contains(expected), "{source}\n{message}");
        assert!(found.contains(at), "{source}\n{message}\nat {found:?}");
    }
}

/// Any number fits into a vector, and brackets around it change nothing.
#[test]
fn a_vector_takes_a_number_that_is_worked_out() {
    for lane in ["down / 1deg", "(down / 1deg)", "-(down / 1deg)", "-down / 1deg", "-n", "-(n / 2)", "(up ? 1 : 2.5)", "-(3)"] {
        let _ = accept(&format!("func f(down: angle, n: float, up: bool): vec3 => vec3({lane}, 1, 0);"));
    }
}

/// The new names are looked up last. These scripts compiled before there were
/// any, and still mean what they meant.
#[test]
fn a_scripts_own_names_win() {
    let own = [
        "func quat(x: int): int => x + 1; func f(): int => quat(1);",
        "func f(quat: int, mat4: int): int => quat * mat4;",
        "func f(): int { let length = 3; let normalize = 4; length + normalize }",
        "var dot = 1; var cross = 2; func f(): int => dot + cross;",
        "class quat(start: int) { public: var n: int = start; } func f(q: quat): int => q.n; func g() => f(quat(3));",
        "enum mat4 { on, off } func f(m: mat4): bool => m == mat4.on;",
        "struct quat { a: int } func f(q: quat): int => q.a;",
        "func distance(a: int, b: int): int => b - a; func f(): int => distance(1, 4);",
    ];
    for source in own {
        let program = accept(source);
        for f in program.mir().functions.values() {
            let spatial = |op: &Op| matches!(op, Op::Spatial(_) | Op::Quat | Op::Mat4);
            assert_eq!(count(f, spatial), 0, "{source}");
            assert!(f.values.values().all(|v| !v.ty.spatial()), "{source}");
        }
    }
    // So does an effect of the host.
    let source = "func f(a: vec3) => length(a);";
    for (effects, expected) in [(&[][..], 1), (&["length"][..], 0)] {
        let resolved = resolve_with_effects(&input(source), effects);
        let program = compile_resolved(&resolved, Profile::Release).unwrap();
        let f = function(program.mir(), "f");
        let found = count(f, |op| *op == Op::Spatial(SpatialOp::Length));
        assert_eq!(found, expected, "{effects:?}");
    }
}

#[test]
fn the_optimiser_shares_repeats_and_drops_what_nobody_reads() {
    let program = accept(
        "func shared(a: quat, b: quat): quat { let x = a * b; let y = a * b; x * y }\n\
         func unread(a: mat4): int { let x = inverse(a); let y = a * a; 1 }\n\
         func lane(x: f32): f32 { let q = quat(x, 1.0, 2.0, 3.0); q.x + q.w }\n\
         func kept(a: dynamic): int { let x = inverse(a); 1 }\n\
         func swapped(a: quat, b: quat): bool => a * b == b * a;",
    );
    let spatial = |name| {
        let f = function(program.mir(), name);
        count(f, |op| matches!(op, Op::Spatial(_) | Op::Quat))
    };
    assert_eq!(spatial("shared"), 2, "one a * b, and x * x");
    assert_eq!(spatial("unread"), 0);
    assert_eq!(spatial("lane"), 0, "the lanes are read without making the quat");
    assert_eq!(spatial("kept"), 1, "it may fault");
    assert_eq!(spatial("swapped"), 2, "the order matters");
}
