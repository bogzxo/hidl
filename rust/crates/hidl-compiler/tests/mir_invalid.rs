use hidl_compiler::mir::*;
use hidl_syntax::Span;

const GOOD: &str = include_str!("mir/logic.mir");
const CELLS: &str = include_str!("mir/closure.mir");

fn bad(m: &Module, message: &str) {
    let error = verify(m).expect_err("seeded defect escaped verification");
    assert_eq!(error.message, message, "{error:?}");
    assert_eq!(print(m).unwrap_err(), error);
}

#[test]
fn dominance_definitions_and_ownership() {
    let base = parse(GOOD).unwrap();
    let test = |msg: &str, edit: fn(&mut Function)| {
        let mut m = base.clone();
        edit(&mut m.functions[FnId(1)]);
        bad(&m, msg);
    };
    test("definition does not dominate use", |f| {
        f.insts[Inst(4)].args[0] = Value(9)
    });
    test("definition does not dominate use", |f| {
        f.insts[Inst(4)].args[0] = Value(6)
    });
    test("definition does not dominate use", |f| {
        f.blocks[Block(1)].insts.swap(1, 2)
    });
    test("definition does not dominate use", |f| {
        f.blocks[Block(2)].end.as_mut().unwrap().term = Term::Return(Some(Value(7)))
    });
    test("inconsistent or repeated definition", |f| {
        f.values[Value(1)].def = Def::Inst(Inst(7))
    });
    test("inconsistent or repeated definition", |f| {
        f.values[Value(3)].def = Def::Param(Block(3), 0)
    });
    test("repeated instruction", |f| {
        f.blocks[Block(1)].insts.push(Inst(0))
    });
    test("orphan arena entry", |f| {
        f.blocks[Block(1)].insts.pop();
    });
    test("invalid instruction id", |f| {
        f.blocks[Block(1)].insts.push(Inst(u32::MAX))
    });
    test("invalid result value", |f| {
        f.insts[Inst(0)].result = Value(u32::MAX)
    });
    test("unknown operand", |f| {
        f.insts[Inst(1)].args[0] = Value(u32::MAX)
    });
}

#[test]
fn control_flow_types_effects_and_spans() {
    let base = parse(GOOD).unwrap();
    let test = |msg: &str, edit: fn(&mut Function)| {
        let mut m = base.clone();
        edit(&mut m.functions[FnId(1)]);
        bad(&m, msg);
    };
    test("entry parameter mismatch", |f| f.params[0] = Type::Bool);
    test("missing terminator", |f| f.blocks[Block(0)].end = None);
    test("wrong return type", |f| f.result = Type::F32);
    test("invalid function span", |f| f.span.end = usize::MAX);
    test("invalid instruction span", |f| {
        f.insts[Inst(4)].span = Span::default()
    });
    test("invalid terminator span", |f| {
        f.blocks[Block(1)].end.as_mut().unwrap().span.end = 99999
    });
    test("wrong instruction effects", |f| {
        f.insts[Inst(4)].effects = Effects::PURE
    });
    test("wrong terminator effects", |f| {
        f.blocks[Block(2)].end.as_mut().unwrap().effects = Effects::WRITE
    });
    test("invalid instruction signature or scope", |f| {
        f.insts[Inst(4)].args[1] = Value(2)
    });
    test("invalid instruction signature or scope", |f| {
        f.insts[Inst(4)].args.push(Value(0))
    });
    test("branch requires bool", |f| {
        if let Term::Branch(v, _) = &mut f.blocks[Block(0)].end.as_mut().unwrap().term {
            *v = Value(1)
        }
    });
    test("entry cannot have predecessors", |f| {
        f.blocks[Block(0)].end.as_mut().unwrap().term.edges_mut()[0].target = Block(0)
    });
    test("unknown destination", |f| {
        f.blocks[Block(0)].end.as_mut().unwrap().term.edges_mut()[0].target = Block(u32::MAX)
    });
    test("wrong edge arity", |f| {
        f.blocks[Block(0)].end.as_mut().unwrap().term.edges_mut()[1]
            .args
            .clear()
    });
    test("wrong edge argument type", |f| {
        f.blocks[Block(0)].end.as_mut().unwrap().term.edges_mut()[1].args[0] = Value(1)
    });
    test("unreachable block", |f| {
        f.blocks[Block(1)].end.as_mut().unwrap().term = Term::Jump(Edge::new(Block(3), &[Value(7)]))
    });
    let mut m = parse(include_str!("mir/numbers.mir")).unwrap();
    let at = m.files[Source(0)].text.find('雪').unwrap();
    m.functions[FnId(0)].insts[Inst(0)].span = Span {
        start: at + 1,
        end: at + 3,
    };
    bad(&m, "invalid instruction span");
}

#[test]
fn captures_and_calls_are_checked() {
    let base = parse(CELLS).unwrap();
    let mut m = base.clone();
    let mut child = m.functions[FnId(3)].clone();
    child.parent = Some(FnId(0));
    m.functions.push(child);
    bad(&m, "capture outside lexical scope");
    let mut m = base.clone();
    m.cells[Cell(0)].mutable = false;
    bad(&m, "invalid instruction signature or scope");
    let mut m = base.clone();
    m.functions[FnId(1)].insts[Inst(1)].args.clear();
    bad(&m, "invalid instruction signature or scope");
    let mut m = base.clone();
    m.functions[FnId(1)].insts[Inst(2)].args.push(Value(0));
    bad(&m, "invalid instruction signature or scope");
    let mut m = base.clone();
    m.functions[FnId(1)].insts[Inst(2)].effects = Effects::TRAP;
    bad(&m, "wrong instruction effects");
    let mut m = base;
    m.functions[FnId(3)].parent = Some(FnId(3));
    bad(&m, "invalid instruction signature or scope");
}

#[test]
fn malformed_text_and_sparse_arena_ids() {
    for (from, to) in [
        ("mir 1", "mir 0"),
        ("b0 v0:int", "b0 v4294967294:int"),
        ("i1 v2:bool", "i0 v2:bool"),
        ("i1 v2:bool", "i4294967294 v2:bool"),
        ("i0 v1:int", "i0 v0:int"),
        ("b1\n", "b1\nb1\n"),
        ("int:10", "int:9223372036854775808"),
        ("!t @41", "!w @41"),
        ("!t @41", "!x @41"),
        ("branch v2 b1 |", "branch v2 b1"),
        ("jump b3 v10", "jump b3 v99"),
        ("return v3", "return v3 v3"),
        ("test.hor", "\\q"),
        ("b0 v0:int", "b0 v0:unknown"),
        ("return v3", "trap"),
        ("v4 v6", "v4 v6 !t"),
        ("@27..33", "@33..27"),
        ("end\n", ""),
        ("le v6", "missing v6"),
    ] {
        let stable = GOOD.replace("\r\n", "\n");
        assert!(stable.contains(from));
        assert!(
            parse(&stable.replacen(from, to, 1)).is_err(),
            "{from} => {to}"
        );
    }
    let mut m = parse(GOOD).unwrap();
    let end = m.functions[FnId(1)].blocks[Block(2)].end.as_mut().unwrap();
    end.term = Term::Trap(TrapKind::ZeroDivisor);
    end.effects = Effects::TRAP;
    assert_eq!(parse(&print(&m).unwrap()).unwrap(), m);
}

#[test]
fn text_mutations_have_no_unchecked_failure_path() {
    let mut rng = 0x9a1b_u64;
    let mut draw = |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng as usize % n
    };
    let seeds = [
        GOOD,
        CELLS,
        include_str!("mir/numbers.mir"),
        include_str!("mir/loop.mir"),
    ];
    let inserts = [
        "v100000000",
        "-1",
        "!r",
        "\0",
        "🦀",
        "b0",
        "\n",
        " ",
        "\"",
        "\u{feff}",
        "\\u11ffff",
        "|",
        "@0..0",
        "fn",
        "",
    ];
    for _ in 0..if cfg!(miri) { 4 } else { 20000 } {
        let mut text = seeds[draw(seeds.len())].to_owned();
        for _ in 0..=draw(4) {
            let start = text.floor_char_boundary(draw(text.len() + 1));
            let end = text.ceil_char_boundary((start + draw(12)).min(text.len()));
            text.replace_range(start..end, inserts[draw(inserts.len())]);
        }
        if let Ok(m) = parse(&text) {
            let clean = print(&m).unwrap();
            assert_eq!(parse(&clean).unwrap(), m);
        }
    }
}
