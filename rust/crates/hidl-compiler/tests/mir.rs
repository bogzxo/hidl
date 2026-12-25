use hidl_compiler::{Module as Input, mir::*, resolve};
use hidl_syntax::Span;

fn lower_one(src: &str) -> Result<Module, LowerError> {
    let r = resolve(&[Input {
        path: "test.hor",
        source: src,
    }]);
    lower(&r)
}
fn build(src: &str) -> Module {
    let m = lower_one(src).unwrap_or_else(|err| panic!("{src}: {err:?}"));
    roundtrip(&m);
    m
}
fn roundtrip(m: &Module) {
    verify(m).unwrap();
    let text = print(m).unwrap();
    let copy = parse(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert_eq!(&copy, m);
    assert_eq!(print(&copy).unwrap(), text);
    assert_eq!(parse(&text.replace('\n', "\r\n")).unwrap(), copy);
}

/// The types of functions 32 and 64 are not the floats of those widths.
#[test]
fn text_keeps_function_types_apart_from_floats() {
    // Function 0 initializes the file.
    let mut src: String = (1..=70)
        .map(|n| format!("func f{n}(x: f32): f64 => 1.0;"))
        .collect();
    src.push_str("func uses(x: f32, y: f64) { let a = f32; let b = f64; let c = f7; }");
    // As values `f32` and `f64` are the functions of those names, as annotations the floats.
    let m = build(&src);
    let uses = m.functions.values().find(|f| f.name == "uses").unwrap();
    assert_eq!(uses.params, [Type::F32, Type::F64]);
    for n in [7, 32, 64] {
        let ty = Type::Func(FnId(n));
        assert!(uses.values.values().any(|v| v.ty == ty), "{n}");
        let word = format!(":fn{n} = function:f{n} ");
        assert!(print(&m).unwrap().contains(&word), "{word}");
    }
}

/// `thread` is part of what a function is: a call through a value looks it up.
#[test]
fn text_keeps_thread_functions() {
    let m = build(
        "func plain(x: int): int => x; thread func work(x: int): int => x * 2; \
         thread func more(x: int): int => x * 3; \
         func start() { let by_value: dynamic = work; await more(2) }",
    );
    let named = |name: &str| m.functions.iter().find(|(_, f)| f.name == name).unwrap().0;
    assert_eq!(m.thread_functions, [named("work"), named("more")]);
    let text = print(&m).unwrap();
    let copy = parse(&text).unwrap();
    assert_eq!(copy.thread_functions, m.thread_functions);
    // A row twice, of a function that is not there, or of an initializer
    let row = format!("thread {}\n", named("work"));
    assert!(text.contains(&row));
    for bad in [row.repeat(2), "thread f99\n".into(), "thread f0\n".into()] {
        assert!(matches!(
            parse(&text.replace(&row, &bad)),
            Err(ParseError::Invalid(e)) if e.message == "invalid thread function"
        ));
    }
    assert!(parse(&text.replace(&row, "thread\n")).is_err());
}

const LOOP: &str = "func sum(n: int): int { var x = 0; var i = 0; while (i < n) { i += 1; if (i == 2) continue; if (i > 10) break; x += i; } x }";
const CLOSURE: &str =
    "func make(seed: int) { var n = seed; let outer = () => () => { n += 1; n }; outer() }";
const LOGIC: &str = "func test(x: int): bool => x != 0 && 0 < 10 / x <= 5;";
const NUMBERS: &str =
    "let i = 1; let d = 1.0; let f: f32 = 0.25; let mix = f + i; let msg = $\"雪 {i}\";";
#[test]
fn goldens() {
    for (expected, src) in [
        (include_str!("mir/loop.mir"), LOOP),
        (include_str!("mir/closure.mir"), CLOSURE),
        (include_str!("mir/logic.mir"), LOGIC),
        (include_str!("mir/numbers.mir"), NUMBERS),
    ] {
        let output = print(&build(src)).unwrap();
        assert_eq!(output, expected.replace("\r\n", "\n"));
    }
}

#[test]
fn sealed_builder_repairs_edges_and_rejects_late_predecessors() {
    assert_eq!(size_of::<Value>(), 4);
    let span = Span { start: 0, end: 1 };
    let mut f = Function::new("test", Source(0), span);
    f.result = Type::Int;
    let mut b = Builder::new(f).unwrap();
    let x = b.var(Type::Int);
    assert!(b.read(Block(0), x).is_err());
    let one = b.emit(Block(0), Op::Int(1), &[], Type::Int, span).unwrap();
    b.write(Block(0), x, one).unwrap();
    let test = b
        .emit(Block(0), Op::Bool(true), &[], Type::Bool, span)
        .unwrap();
    assert!(b.write(Block(0), x, test).is_err());
    let done = b.block();
    let p = b.read(done, x).unwrap();
    let edge = Edge::new(done, &[]);
    b.end(
        Block(0),
        Term::Branch(test, [edge.clone(), edge.clone()]),
        span,
    )
    .unwrap();
    b.seal(done).unwrap();
    assert!(b.end(done, Term::Jump(edge), span).is_err());
    b.end(done, Term::Return(Some(p)), span).unwrap();
    assert!(b.emit(done, Op::Int(2), &[], Type::Int, span).is_err());
    let f = b.finish().unwrap();
    for edge in f.blocks[Block(0)].end.as_ref().unwrap().term.edges() {
        assert_eq!(edge.args.as_slice(), [one]);
    }
    let mut m = Module::default();
    m.files.push(SourceData {
        path: "x".into(),
        text: "x".into(),
    });
    m.functions.push(f);
    roundtrip(&m);
}

#[test]
fn arithmetic_and_guards() {
    use Binary::*;
    assert_eq!(Add.integer(i64::MAX, 1), Ok(i64::MIN));
    assert_eq!(Sub.integer(i64::MIN, 1), Ok(i64::MAX));
    assert_eq!(Mul.integer(i64::MAX, 2), Ok(-2));
    assert_eq!(Div.integer(i64::MIN, -1), Ok(i64::MIN));
    assert_eq!(Rem.integer(i64::MIN, -1), Ok(0));
    assert_eq!(Div.integer(-5, 2), Ok(-2));
    assert_eq!(Rem.integer(-5, 2), Ok(-1));
    for op in [Div, Rem] {
        assert_eq!(op.integer(1, 0), Err(IntError::ZeroDivisor));
    }
    let m = build(include_str!(
        "../../../../docs/spec/v1/examples/overflow.hor"
    ));
    let divs: Vec<_> = m.functions[FnId(0)]
        .insts
        .values()
        .filter(|i| matches!(i.op, Op::Binary(Div | Rem)))
        .map(|i| i.effects)
        .collect();
    assert_eq!(divs, [Effects::TRAP, Effects::TRAP, Effects::PURE]);
    let m = build(
        "let a: f32 = 0.1; let b = a + 0.2; let c = 0.3 + a; let d = a + 1; let e: float = 5 / 2; let f = 9007199254740993 > 9007199254740992.0;",
    );
    assert_eq!(
        m.globals.values().map(|g| g.ty).collect::<Vec<_>>(),
        [
            Type::F32,
            Type::F32,
            Type::F32,
            Type::F32,
            Type::F64,
            Type::Bool
        ]
    );
    let f = &m.functions[FnId(0)];
    let inst = |b| f.insts.values().find(|i| i.op == Op::Binary(b)).unwrap();
    assert_eq!(f.values[inst(Div).result].ty, Type::Int);
    assert_eq!(f.values[inst(Gt).args[0]].ty, Type::Int);
    assert_eq!(f.values[inst(Gt).args[1]].ty, Type::F64);
    let m = build("func checked(x: dynamic): int => x ?? 2; let a = checked(null);");
    let f = &m.functions[FnId(1)];
    assert!(
        f.insts
            .values()
            .any(|i| i.op == Op::Guard && i.effects == Effects::TRAP)
    );
    assert!(f.insts.values().any(|i| i.op == Op::IsNull));
}

#[test]
fn call_order_chains_and_short_circuit() {
    let src = "func a(): int => 1; func b(): int => 2; func pair(a: int, b: int): int => a+b; func chain(): bool => 0 < a() < b(); func test(x: bool): int => x || chain() ? pair(a(), b()) : 5 / 0;";
    let m = build(src);
    let calls = |f: &Function, block: Block| {
        f.blocks[block]
            .insts
            .iter()
            .map(|&i| &f.insts[i])
            .filter(|i| i.op == Op::Call)
            .map(|i| i.span.text(src).unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let chain = &m.functions[FnId(4)];
    assert_eq!(calls(chain, Block(0)), ["a()"]);
    assert_eq!(calls(chain, Block(2)), ["b()"]);
    let test = &m.functions[FnId(5)];
    assert!(calls(test, Block(0)).is_empty());
    assert_eq!(calls(test, Block(1)), ["chain()"]);
    assert_eq!(calls(test, Block(3)), ["a()", "b()", "pair(a(), b())"]);
    let div = &test.insts[*test.blocks[Block(4)].insts.last().unwrap()];
    assert_eq!(div.span.text(src), Some("5 / 0"));
    assert_eq!(div.effects, Effects::TRAP);
    let Term::Branch(_, edges) = &test.blocks[Block(0)].end.as_ref().unwrap().term else {
        panic!()
    };
    assert_eq!([edges[0].target, edges[1].target], [Block(2), Block(1)]);
}

#[test]
fn cross_file_globals_and_mutable_cells() {
    let a = Input {
        path: "a.hor",
        source: r#"import { count, bump } from "z.hor"; let before = count; let now = bump();"#,
    };
    let z = Input {
        path: "z.hor",
        source: "var count = 0; func bump(): int { count += 1; count }",
    };
    let m = lower(&resolve(&[a, z])).unwrap();
    assert_eq!(m, lower(&resolve(&[z, a])).unwrap());
    roundtrip(&m);
    assert_eq!(m.initializers, [FnId(1), FnId(0)]);
    assert_eq!(m.globals[Global(0)].owner, FnId(1));
    assert!(
        m.functions[FnId(2)]
            .insts
            .values()
            .any(|i| i.op == Op::Store(Global(0)))
    );
    let m = build(
        "func f(x: int): int { var n = x; let inc = () => { n += 1; }; let peek = () => n; inc(); peek() }",
    );
    assert_eq!(m.cells.len(), 1);
    assert_eq!(m.functions[FnId(2)].captures, [Cell(0)]);
    assert_eq!(m.functions[FnId(3)].captures, [Cell(0)]);
}

#[test]
fn rejected_sources_are_not_partially_lowered() {
    for src in [
        "let x = unknown;",
        "let x = ;",
        "let x = 1; x = 3;",
        "let x = 9223372036854775808;",
        "let x = 1e999;",
        "let x = true + 1;",
        "func f(x: int): int { if (x == 0) return 1; }",
        "let x = 1; let y = x?.field;",
        "let v: list<int> = [1, true];",
        "let a = await 1;",
        "func f(x: dynamic) { let a = try (1 + await x) else 2; }",
        "func f(x: int) { while (x) break; }",
    ] {
        match lower_one(src) {
            Err(
                LowerError::Resolution(site)
                | LowerError::Unsupported(site, _)
                | LowerError::Element(site, ..),
            ) => {
                assert!(site.span.text(src).is_some(), "{src}")
            }
            other => panic!("{src}: {other:?}"),
        }
    }
    assert!(matches!(
        lower_one(&format!("let x = 1{};", " + 1".repeat(300))),
        Err(LowerError::Resolution(..))
    ));
}

/// A long menu, a text put together from many parts and a row of calls are nothing unusual. Every part is in the next one.
#[test]
fn long_chains_are_lowered() {
    build(&format!("let x = 1; let y = x{};", " + x".repeat(200)));
    build(&format!("let x = true; let y = x{};", " && x".repeat(200)));
    build(&format!("class A {{ public: func b(): A => this; }} let a = A(); let b = a{};", ".b()".repeat(100)));
    let rows = |give: &dyn Fn(usize) -> String| {
        let rows: Vec<_> = (0..200).map(|n| format!("if (x == {n}) {{ {} }}", give(n))).collect();
        rows.join(" else ")
    };
    build(&format!("func f(x: int): int {{ {} return 0; }}", rows(&|n| format!("return {n};"))));
    build(&format!("func f(x: int): int {{ let y = {} else {{ 0 }}; return y; }}", rows(&|n| n.to_string())));
    build(&format!("func f(x: int): int => x; let y = {}1{};", "f(".repeat(40), ")".repeat(40)));
}

#[test]
fn range_bounds_run_once_capture_cells_are_in_the_loop() {
    let src = "func end(): int => 10; func f(flag: bool): int { var total = 0; for (i in 0..end()) { let read = () => i; if (flag) continue; total += read(); } total }";
    let m = build(src);
    let f = &m.functions[FnId(2)];
    let contains = |block, op| {
        f.blocks[Block(block)]
            .insts
            .iter()
            .any(|&id| f.insts[id].op == op)
    };
    assert!(contains(0, Op::Call));
    assert!(contains(1, Op::Binary(Binary::Lt)));
    assert!(!contains(1, Op::Call));
    assert!(contains(2, Op::NewCell(Cell(0))));
    assert!(contains(2, Op::Closure(FnId(3))));
    assert_eq!(m.functions[FnId(3)].captures, [Cell(0)]);
    assert_eq!(
        f.insts.values().filter(|inst| inst.op == Op::Call).count(),
        2
    );
    assert!(matches!(
        lower_one("for (k, v in 0..1) { }"),
        Err(LowerError::Unsupported(..))
    ));
    assert!(matches!(
        lower_one("func f(): int { { 2 } }"),
        Err(LowerError::Unsupported(..))
    ));
    build("func f(): int { { true } 2 }");
}

#[test]
fn float_bits_and_escaped_sources_are_lossless() {
    let mut m =
        build("\u{feff}let x = 0.0;\r\nlet y: f32 = -0.0;\nlet s = \"\\u{1f980}\\0\\t\\\"\\\\\";");
    let f = &mut m.functions[FnId(0)];
    f.insts[Inst(0)].op = Op::F64(0x7ff8_0000_1234_abcd);
    f.insts[Inst(2)].op = Op::F32(0x8000_0000);
    roundtrip(&m);
    build(r#"let s = $"{{{$"snow {4}"}}}";"#);
}

#[test]
fn optional_access_skips_the_contiguous_chain() {
    let m = build(
        "func mark(): int => 1; func skip(x: dynamic) => x?.run(mark())[mark()]?.name; func group(x: dynamic) => (x?.run)(mark());",
    );
    let skip = &m.functions[FnId(2)];
    let calls = |f: &Function, b| {
        f.blocks[Block(b)]
            .insts
            .iter()
            .filter(|&&i| matches!(f.insts[i].op, Op::Call | Op::CallDyn))
            .count()
    };
    assert_eq!(calls(skip, 0), 0);
    assert_eq!(calls(skip, 1), 0);
    assert_eq!(calls(skip, 2), 3);
    for b in [0, 2] {
        let edges = skip.blocks[Block(b)].end.as_ref().unwrap().term.edges();
        assert_eq!(edges[0].target, Block(1));
    }
    // The explicit parentheses force the following call after the join.
    assert_eq!(calls(&m.functions[FnId(3)], 1), 2);
}

#[test]
fn edited_sources_are_verified_or_rejected() {
    let mut rng = 89166_u64;
    let mut draw = |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng as usize % n
    };
    let seeds = [
        LOOP,
        CLOSURE,
        LOGIC,
        NUMBERS,
        "func f(a:dynamic) => a?.x(a);",
        "for (i in 0..4) { let x = i; }",
    ];
    let fragments = [
        "if", "true", "!", "(", ")", "{}", "let ", "1", "z", "x", ";", "=>", "?", ".", "/*", "=",
        "🦀", "\n", "", "i",
    ];
    for _ in 0..if cfg!(miri) { 2 } else { 10000 } {
        let mut text = seeds[draw(seeds.len())].to_owned();
        let start = text.floor_char_boundary(draw(text.len() + 1));
        let end = text.ceil_char_boundary((start + draw(6)).min(text.len()));
        text.replace_range(start..end, fragments[draw(fragments.len())]);
        match lower_one(&text) {
            Ok(m) => verify(&m).unwrap(),
            Err(
                LowerError::Resolution(s)
                | LowerError::Unsupported(s, _)
                | LowerError::Element(s, ..),
            ) => {
                assert!(s.span.text(&text).is_some(), "{text}")
            }
            Err(LowerError::Invalid(e)) => panic!("{text}: {e:?}"),
        }
    }
}
