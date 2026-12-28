use super::*;
use std::{collections::BTreeMap, fmt::Write, str::SplitAsciiWhitespace};

macro_rules! simple {
    ($show:ident,$parse:ident,$ty:ty,$($v:path => $name:literal),* $(,)?) => {
        fn $show(v:&$ty)->Option<&'static str>{
            match v {$($v=>Some($name),)* _=>None}
        }
        fn $parse(word:&str)->Option<$ty>{
            match word {$($name=>Some($v),)* _=>None}
        }
    }
}
simple!(type_name,simple_type,Type,
    Type::Motion=>"motion", Type::Tuple=>"tuple",
    Type::Version=>"version",
    Type::Unit=>"unit", Type::Int=>"int", Type::F32=>"f32", Type::F64=>"f64",
    Type::Vec2=>"vec2", Type::Vec3=>"vec3", Type::Vec4=>"vec4",
    Type::Quat=>"quat", Type::Mat4=>"mat4",
    Type::Task=>"task", Type::Frozen=>"frozen",
    Type::Str=>"str", Type::Bool=>"bool", Type::Null=>"null", Type::Dynamic=>"dynamic");
simple!(op_name,simple_op,Op,
    Op::Tuple=>"tuple",Op::ConvertUnit=>"unit.convert",
    Op::Null=>"null", Op::Neg=>"neg", Op::Not=>"not",
    Op::Widen=>"widen", Op::Copy=>"copy", Op::Box=>"box", Op::Guard=>"guard", Op::CastNum=>"cast.num", Op::In=>"in", Op::Same=>"same", Op::MadeAs=>"made.as", Op::IsNull=>"isnull",
    Op::Format=>"format", Op::Written=>"written", Op::Call=>"call", Op::CallDyn=>"call.dyn",
    Op::Vec2=>"vec2", Op::Vec3=>"vec3", Op::Vec4=>"vec4", Op::Quat=>"quat", Op::Mat4=>"mat4", Op::BufLen=>"buf.len",
    Op::ListNew=>"list.new", Op::ListLen=>"list.len", Op::ListPush=>"list.push", Op::ListPop=>"list.pop", Op::ListCopy=>"list.copy",
    Op::List=>"list", Op::IndexFromEnd=>"index.end", Op::Wait=>"wait", Op::Awaitable=>"awaitable", Op::WaitWithin=>"wait.within", Op::Yield=>"yield", Op::TryEnter=>"try.enter", Op::TryLeave=>"try.leave", Op::Caught=>"caught", Op::Rare=>"rare", Op::Throw=>"throw",
    Op::SpawnThreadDyn=>"spawn.dyn", Op::Freeze=>"freeze", Op::Begin=>"begin", Op::TaskAll=>"task.all", Op::TaskRace=>"task.race",
    Op::Object=>"object",Op::Map=>"map",Op::Core=>"core",Op::Put=>"put",Op::Spread=>"spread",Op::Push=>"push",Op::Entries=>"entries",
    Op::Index=>"index", Op::ReadCell=>"read", Op::WriteCell=>"write",Op::Vector=>"vector");

const BIN: &[(Binary, &str)] = &[
    (Binary::Add, "add"),
    (Binary::Sub, "sub"),
    (Binary::Mul, "mul"),
    (Binary::Div, "div"),
    (Binary::Rem, "rem"),
    (Binary::Eq, "eq"),
    (Binary::Ne, "ne"),
    (Binary::Lt, "lt"),
    (Binary::Le, "le"),
    (Binary::Gt, "gt"),
    (Binary::Ge, "ge"),
];
fn encode(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            ' ' => out.push_str("\\s"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if c.is_control() => write!(out, "\\u{:06x}", c as u32).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
fn decode(s: &str) -> Option<String> {
    let mut chars = s.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                'r' => '\r',
                's' => ' ',
                't' => '\t',
                '"' => '"',
                '\\' => '\\',
                'u' => {
                    let mut n = 0;
                    for _ in 0..6 {
                        n = n * 16 + chars.next()?.to_digit(16)?;
                    }
                    char::from_u32(n)?
                }
                _ => return None,
            },
            '"' => return None,
            c if c.is_control() => return None,
            _ => c,
        });
    }
    Some(out)
}

fn ty(t: Type) -> String {
    match t {
        Type::Measure(unit) => unit.suffix().into(),
        Type::Cell(c) => c.to_string(),
        Type::Product(id) => format!("p{id}"),
        // Not `f32`: that is the 32-bit float, and function 32 has a type too.
        Type::Func(f) => format!("fn{}", f.0),
        Type::Record(id) => format!("r{id}"),
        Type::Class(id) => format!("cls{id}"),
        Type::Enum(id) => format!("enm{id}"),
        Type::Buffer(Element::U8) => "buf.u8".into(),
        Type::Buffer(element) => format!("buf.{}", ty(element.ty())),
        Type::List(Element::U8) => "list.u8".into(),
        Type::List(element) => format!("list.{}", ty(element.ty())),
        Type::Map(Element::U8) => "map.u8".into(),
        Type::Map(element) => format!("map.{}", ty(element.ty())),
        _ => type_name(&t).unwrap().into(),
    }
}
fn opcode(op: &Op) -> String {
    match op {
        Op::Measure(bits) => format!("measure:{bits:016x}"),
        Op::Motion(text) => format!("motion:{}", encode(text)),
        Op::Int(n) => format!("int:{n}"),
        Op::F32(n) => format!("f32:{n:08x}"),
        Op::Literal(short, long) => format!("literal:{short:08x}{long:016x}"),
        Op::F64(n) => format!("f64:{n:016x}"),
        Op::Str(s) => format!("str:{}", encode(s)),
        Op::Version([a, b, c]) => format!("version:{a}.{b}.{c}"),
        Op::Slice {
            lower_end,
            upper_end,
        } => format!("slice:{}{}", *lower_end as u8, *upper_end as u8),
        Op::Member(s) => format!("member:{}", encode(s)),
        Op::GetFieldDyn { name, ic } => format!("getfield:{ic}:{}", encode(name)),
        Op::LoadField { shape, offset } => format!("loadfield:{shape}:{offset}"),
        Op::LoadSlot { class_id, slot } => format!("loadslot:{class_id}:{slot}"),
        Op::StoreSlot { class_id, slot } => format!("storeslot:{class_id}:{slot}"),
        Op::CallStatic { target } => format!("call.static:{target}"),
        Op::VecLane(lane) => format!("veclane:{lane}"),
        Op::Spatial(op) => format!("spatial:{}", op.name()),
        Op::BufLoad { elem, unchecked } => {
            format!("buf.load:{}:{}", elem.as_str(), u8::from(*unchecked))
        }
        Op::BufStore { elem, unchecked } => {
            format!("buf.store:{}:{}", elem.as_str(), u8::from(*unchecked))
        }
        Op::MakeVariantTag { enum_id, tag } => format!("variant.make:{enum_id}:{tag}"),
        Op::VariantTagEq { tag } => format!("variant.eq:{tag}"),
        Op::VariantPayload { index } => format!("variant.payload:{index}"),
        Op::GuardType(t) => format!("guardtype:{}", ty(*t)),
        Op::IsA(class) => format!("isa:{class}"),
        Op::Inside(takes_last) => format!("inside:{}", u8::from(*takes_last)),
        Op::Sides(contents) => format!("sides:{}", u8::from(*contents)),
        Op::IsRecord(record) => format!("isrecord:{record}"),
        Op::IsFinished(record) => format!("isfinished:{record}"),
        Op::CallHost(id) => format!("call.host:{id}"),
        Op::Effect(s) => format!("effect:{}", encode(s)),
        Op::Record(id) => format!("record:{id}"),
        Op::PartialRecord(id, count) => format!("record:{id}:{count}"),
        Op::Layer(id) => format!("layer:{id}"),
        Op::RecordInput(id) => format!("candidate:{id}"),
        Op::Variant(s) => format!("variant:{}", encode(s)),
        Op::VariantIs(s) => format!("variant-is:{}", encode(s)),
        Op::Has(name) => format!("has:{}", encode(name)),
        Op::Materialize(id) => format!("materialize:{id}"),
        Op::ListGet { unchecked } => format!("list.get:{}", u8::from(*unchecked)),
        Op::ListSet { unchecked } => format!("list.set:{}", u8::from(*unchecked)),
        Op::Bool(b) => format!("bool:{b}"),
        Op::Binary(b) => BIN.iter().find(|p| p.0 == *b).unwrap().1.into(),
        Op::Function(f) => format!("function:{f}"),
        Op::Closure(f) => format!("closure:{f}"),
        Op::Beside(f) => format!("beside:{f}"),
        Op::SpawnThread(f) => format!("spawn:{f}"),
        Op::BufferNew(e) => format!("buffer.new:{}", e.as_str()),
        Op::ParMap(loop_id) => format!("par.map:{loop_id}"),
        Op::NewCell(c) => format!("cell:{c}"),
        Op::Init(g) => format!("init:{g}"),
        Op::Load(g) => format!("load:{g}"),
        Op::Store(g) => format!("store:{g}"),
        _ => op_name(op).unwrap().into(),
    }
}
fn location(s: Span) -> String {
    format!("@{}..{}", s.start, s.end)
}
fn effect(e: Effects) -> String {
    let mut s = String::from("!");
    if e.0 == 0 {
        s.push_str("pure");
    }
    for (flag, c) in [(1, 'r'), (2, 'w'), (4, 'c'), (8, 't')] {
        if e.0 & flag != 0 {
            s.push(c);
        }
    }
    s
}
fn args(s: &mut String, a: &[Value]) {
    for v in a {
        write!(s, " {v}").unwrap();
    }
}
fn edge(s: &mut String, e: &Edge) {
    write!(s, " {}", e.target).unwrap();
    args(s, &e.args);
}

/// Canonical LF with explicit IDs, effects, operand order and source bytes.
pub fn print(m: &Module) -> Result<String, VerifyError> {
    verify(m)?;
    let mut s = String::from("mir 1\n");
    for (id, file) in m.files.iter() {
        writeln!(
            s,
            "source {id} {} {}",
            encode(&file.path),
            encode(&file.text)
        )
        .unwrap();
    }
    for name in &m.motion_buttons {
        writeln!(s, "button {}", encode(name)).unwrap();
    }
    for fields in &m.products {
        writeln!(
            s,
            "product {}",
            fields.iter().copied().map(ty).collect::<Vec<_>>().join(" ")
        )
        .unwrap();
    }
    for sentence in &m.sentences {
        writeln!(s, "says {}", encode(sentence)).unwrap();
    }
    for name in &m.records {
        writeln!(s, "shape {}", encode(name)).unwrap();
    }
    for cls in &m.classes {
        write!(
            s,
            "class {} {} {} {}",
            cls.id,
            encode(&cls.name),
            u8::from(cls.sealed),
            cls.base.map_or("-".into(), |base| base.to_string())
        )
        .unwrap();
        for (fname, fty) in &cls.fields {
            write!(s, " {}:{}", encode(fname), ty(*fty)).unwrap();
        }
        s.push_str(" |");
        for (mname, mfn) in &cls.methods {
            write!(s, " {}:{mfn}", encode(mname)).unwrap();
        }
        s.push('\n');
    }
    for of in &m.declared {
        write!(s, "holds {}", of.kind).unwrap();
        for field in &of.fields {
            write!(s, " {}:{}{}", encode(&field.name), ty(field.ty), if field.or_null { "?" } else { "" }).unwrap();
        }
        s.push('\n');
    }
    for enm in &m.enums {
        write!(s, "enum {} {}", enm.id, encode(&enm.name)).unwrap();
        for v in &enm.variants {
            let payload = v.payload_types.iter().copied().map(ty);
            write!(
                s,
                " {}:{}:{}:{}",
                v.tag,
                encode(&v.name),
                encode(&v.identity),
                payload.collect::<Vec<_>>().join(";")
            )
            .unwrap();
        }
        s.push('\n');
    }
    for name in &m.host_functions {
        writeln!(s, "host {}", encode(name)).unwrap();
    }
    for (id, d) in m
        .globals
        .iter()
        .map(|(id, d)| (id.to_string(), d))
        .chain(m.cells.iter().map(|(id, d)| (id.to_string(), d)))
    {
        writeln!(
            s,
            "storage {id} {} {} {}",
            d.owner,
            ty(d.ty),
            if d.mutable { "var" } else { "let" }
        )
        .unwrap();
    }
    for id in &m.initializers {
        writeln!(s, "init {id}").unwrap();
    }
    for id in &m.thread_functions {
        writeln!(s, "thread {id}").unwrap();
    }
    for (id, of) in &m.twins {
        writeln!(s, "twin {id} {of}").unwrap();
    }
    for (id, runs) in &m.starts {
        writeln!(s, "starts {id} {runs}").unwrap();
    }
    for id in &m.in_place {
        writeln!(s, "in-place {id}").unwrap();
    }
    for (id, all) in &m.shorter {
        write!(s, "shorter {id}").unwrap();
        for one in all {
            write!(s, " {one}").unwrap();
        }
        s.push('\n');
    }
    for (id, f) in m.functions.iter() {
        write!(
            s,
            "\nfn {id} {} {} {} {} -> {}",
            encode(&f.name),
            f.source,
            location(f.span),
            f.parent.map_or("-".into(), |p| p.to_string()),
            ty(f.result)
        )
        .unwrap();
        for &p in &f.params {
            write!(s, " {}", ty(p)).unwrap();
        }
        s.push_str(" |");
        for c in &f.captures {
            write!(s, " {c}").unwrap();
        }
        s.push('\n');
        for (b, block) in f.blocks.iter() {
            write!(s, "{b}").unwrap();
            for &p in &block.params {
                write!(s, " {p}:{}", ty(f.values[p].ty)).unwrap();
            }
            s.push('\n');
            for &i in &block.insts {
                let inst = &f.insts[i];
                let v = inst.result;
                write!(s, "  {i} {v}:{} = {}", ty(f.values[v].ty), opcode(&inst.op)).unwrap();
                args(&mut s, &inst.args);
                writeln!(s, " {} {}", effect(inst.effects), location(inst.span)).unwrap();
            }
            let t = block.end.as_ref().unwrap();
            match &t.term {
                Term::Jump(e) => {
                    s.push_str("  jump");
                    edge(&mut s, e);
                }
                Term::Branch(v, pair) => {
                    write!(s, "  branch {v}").unwrap();
                    edge(&mut s, &pair[0]);
                    s.push_str(" |");
                    edge(&mut s, &pair[1]);
                }
                Term::Return(Some(v)) => write!(s, "  return {v}").unwrap(),
                Term::Return(None) => s.push_str("  return"),
                Term::Trap(TrapKind::Said(at)) => write!(s, "  trap:said:{at}").unwrap(),
                Term::Trap(kind) => s.push_str(match kind {
                    TrapKind::ZeroDivisor => "  trap:V001",
                    TrapKind::TypeCheck => "  trap:V002",
                    TrapKind::Index => "  trap:V003",
                    TrapKind::Member => "  trap:V004",
                    TrapKind::Said(_) => unreachable!("above"),
                }),
            }
            writeln!(s, " {} {}", effect(t.effects), location(t.span)).unwrap();
        }
        s.push_str("end\n");
    }
    Ok(s)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Syntax { line: usize },
    Invalid(VerifyError),
}

fn number(s: &str, prefix: char) -> Option<u32> {
    let n = s.strip_prefix(prefix)?.parse::<u32>().ok()?;
    (n != u32::MAX).then_some(n)
}
fn value(s: &str) -> Option<Value> {
    Some(Value(number(s, 'v')?))
}
fn parse_type(s: &str) -> Option<Type> {
    let element =
        |name: &str| Element::parse(name).or_else(|| number(name, 'r').map(Element::Record));
    let id = |name: &str, prefix: &str| name.strip_prefix(prefix)?.parse::<u32>().ok();
    if let Some(name) = s.strip_prefix("list.") {
        return element(name)
            .or_else(|| id(name, "cls").map(Element::Class))
            .or_else(|| id(name, "enm").map(Element::Enum))
            .or_else(|| {
                Some(match name {
                    "vec2" => Element::Vec2,
                    "vec3" => Element::Vec3,
                    "vec4" => Element::Vec4,
                    "quat" => Element::Quat,
                    "mat4" => Element::Mat4,
                    _ => return None,
                })
            })
            .map(Type::List);
    }
    if let Some(name) = s.strip_prefix("map.") {
        let any = || (name == "dynamic").then_some(Element::Any);
        return element(name).or_else(|| id(name, "enm").map(Element::Enum)).or_else(any).map(Type::Map);
    }
    if let Some(name) = s.strip_prefix("buf.") {
        return element(name).map(Type::Buffer);
    }
    if let Some(id) = s.strip_prefix("cls").and_then(|n| n.parse::<u32>().ok()) {
        return Some(Type::Class(id));
    }
    if let Some(id) = s.strip_prefix("enm").and_then(|n| n.parse::<u32>().ok()) {
        return Some(Type::Enum(id));
    }
    simple_type(s)
        .or_else(|| Unit::parse(s).map(Type::Measure))
        .or_else(|| number(s, 'r').map(Type::Record))
        .or_else(|| number(s, 'p').map(Type::Product))
        .or_else(|| {
            s.strip_prefix('f')
                .and_then(|s| number(s, 'n'))
                .map(|id| Type::Func(FnId(id)))
        })
        .or_else(|| number(s, 'c').map(|id| Type::Cell(Cell(id))))
}
fn typed(s: &str) -> Option<(Value, Type)> {
    let (v, t) = s.split_once(':')?;
    Some((value(v)?, parse_type(t)?))
}
fn parse_op(s: &str) -> Option<Op> {
    if let Some(op) = simple_op(s) {
        return Some(op);
    }
    if let Some(&(b, _)) = BIN.iter().find(|p| p.1 == s) {
        return Some(Op::Binary(b));
    }
    let (tag, x) = s.split_once(':')?;
    Some(match tag {
        "measure" if x.len() == 16 => Op::Measure(u64::from_str_radix(x, 16).ok()?),
        "motion" => Op::Motion(decode(x)?),
        "int" => Op::Int(x.parse().ok()?),
        "f32" if x.len() == 8 => Op::F32(u32::from_str_radix(x, 16).ok()?),
        "literal" if x.len() == 24 && x.is_ascii() => Op::Literal(
            u32::from_str_radix(&x[..8], 16).ok()?,
            u64::from_str_radix(&x[8..], 16).ok()?,
        ),
        "f64" if x.len() == 16 => Op::F64(u64::from_str_radix(x, 16).ok()?),
        "str" => Op::Str(decode(x)?),
        "version" => Op::Version(
            x.split('.')
                .map(str::parse)
                .collect::<Result<Vec<u32>, _>>()
                .ok()?
                .try_into()
                .ok()?,
        ),
        "slice" if matches!(x, "00" | "01" | "10" | "11") => Op::Slice {
            lower_end: x.starts_with('1'),
            upper_end: x.ends_with('1'),
        },
        "member" => Op::Member(decode(x)?),
        "getfield" => {
            let (ic, name) = x.split_once(':')?;
            Op::GetFieldDyn {
                ic: ic.parse().ok()?,
                name: decode(name)?,
            }
        }
        "loadfield" => {
            let (shape, offset) = x.split_once(':')?;
            Op::LoadField {
                shape: shape.parse().ok()?,
                offset: offset.parse().ok()?,
            }
        }
        "loadslot" => {
            let (class_id, slot) = x.split_once(':')?;
            Op::LoadSlot {
                class_id: class_id.parse().ok()?,
                slot: slot.parse().ok()?,
            }
        }
        "storeslot" => {
            let (class_id, slot) = x.split_once(':')?;
            Op::StoreSlot {
                class_id: class_id.parse().ok()?,
                slot: slot.parse().ok()?,
            }
        }
        "call.static" => Op::CallStatic {
            target: FnId(number(x, 'f')?),
        },
        "veclane" => Op::VecLane(x.parse().ok()?),
        "spatial" => Op::Spatial(SpatialOp::parse(x)?),
        "buf.load" => {
            let (el, unc) = x.split_once(':')?;
            Op::BufLoad {
                elem: BufferElem::parse(el)?,
                unchecked: unc == "1",
            }
        }
        "buf.store" => {
            let (el, unc) = x.split_once(':')?;
            Op::BufStore {
                elem: BufferElem::parse(el)?,
                unchecked: unc == "1",
            }
        }
        "list.get" if matches!(x, "0" | "1") => Op::ListGet {
            unchecked: x == "1",
        },
        "list.set" if matches!(x, "0" | "1") => Op::ListSet {
            unchecked: x == "1",
        },
        "variant.make" => {
            let (enum_id, tag) = x.split_once(':')?;
            Op::MakeVariantTag {
                enum_id: enum_id.parse().ok()?,
                tag: tag.parse().ok()?,
            }
        }
        "variant.eq" => Op::VariantTagEq {
            tag: x.parse().ok()?,
        },
        "variant.payload" => Op::VariantPayload {
            index: x.parse().ok()?,
        },
        "guardtype" => Op::GuardType(parse_type(x)?),
        "isa" => Op::IsA(x.parse().ok()?),
        "inside" if matches!(x, "0" | "1") => Op::Inside(x == "1"),
        "sides" if matches!(x, "0" | "1") => Op::Sides(x == "1"),
        "isrecord" => Op::IsRecord(x.parse().ok()?),
        "isfinished" => Op::IsFinished(x.parse().ok()?),
        "call.host" => Op::CallHost(x.parse().ok()?),
        "effect" => Op::Effect(decode(x)?),
        "record" => {
            if let Some((id, count)) = x.split_once(':') {
                Op::PartialRecord(id.parse().ok()?, count.parse().ok()?)
            } else {
                Op::Record(x.parse().ok()?)
            }
        }
        "layer" => Op::Layer(x.parse().ok()?),
        "candidate" => Op::RecordInput(x.parse().ok()?),
        "variant" => Op::Variant(decode(x)?),
        "variant-is" => Op::VariantIs(decode(x)?),
        "has" => Op::Has(decode(x)?),
        "materialize" => Op::Materialize(x.parse().ok()?),
        "bool" => Op::Bool(x.parse().ok()?),
        "function" => Op::Function(FnId(number(x, 'f')?)),
        "closure" => Op::Closure(FnId(number(x, 'f')?)),
        "beside" => Op::Beside(FnId(number(x, 'f')?)),
        "spawn" => Op::SpawnThread(FnId(number(x, 'f')?)),
        "buffer.new" => Op::BufferNew(BufferElem::parse(x)?),
        "par.map" => Op::ParMap(x.parse().ok()?),
        "cell" => Op::NewCell(Cell(number(x, 'c')?)),
        "init" => Op::Init(Global(number(x, 'g')?)),
        "load" => Op::Load(Global(number(x, 'g')?)),
        "store" => Op::Store(Global(number(x, 'g')?)),
        _ => return None,
    })
}
fn span(s: &str) -> Option<Span> {
    let (a, b) = s.strip_prefix('@')?.split_once("..")?;
    Some(Span {
        start: a.parse().ok()?,
        end: b.parse().ok()?,
    })
}
fn effects(s: &str) -> Option<Effects> {
    (0..16).map(Effects).find(|&e| effect(e) == s)
}

#[derive(Default)]
struct Body {
    insts: BTreeMap<Inst, InstData>,
    values: BTreeMap<Value, ValueData>,
    block: Option<Block>,
}
fn expect(ok: bool) -> Option<()> {
    ok.then_some(())
}

fn destination(words: &mut SplitAsciiWhitespace<'_>) -> Option<Edge> {
    let target = Block(number(words.next()?, 'b')?);
    let args = words.map(value).collect::<Option<_>>()?;
    Some(Edge { target, args })
}

// Never reserve using input IDs. Only densely populated keys are admitted.
fn line(
    first: &str,
    mut words: SplitAsciiWhitespace<'_>,
    m: &mut Module,
    body: &mut Option<Body>,
) -> Option<()> {
    if let Some(data) = body {
        let id = FnId(u32::try_from(m.functions.len().checked_sub(1)?).ok()?);
        let f = m.functions.get_mut(id)?;
        if first == "end" {
            for (key, val) in std::mem::take(&mut data.insts) {
                expect(f.insts.push(val) == key)?;
            }
            for (key, val) in std::mem::take(&mut data.values) {
                expect(f.values.push(val) == key)?;
            }
            *body = None;
        } else if let Some(n) = number(first, 'b') {
            let b = f.blocks.push(BlockData::default());
            expect(b == Block(n))?;
            data.block = Some(b);
            for word in words.by_ref() {
                let (v, ty) = typed(word)?;
                let params = &mut f.blocks[b].params;
                let def = Def::Param(b, u32::try_from(params.len()).ok()?);
                expect(data.values.insert(v, ValueData { ty, def }).is_none())?;
                params.push(v);
            }
        } else {
            let block = f.blocks.get_mut(data.block?)?;
            expect(block.end.is_none())?;
            let span = span(words.next_back()?)?;
            let effects = effects(words.next_back()?)?;
            if let Some(n) = number(first, 'i') {
                let i = Inst(n);
                let (result, ty) = typed(words.next()?)?;
                expect(words.next()? == "=")?;
                let op = parse_op(words.next()?)?;
                let args = words.by_ref().map(value).collect::<Option<_>>()?;
                expect(
                    data.values
                        .insert(
                            result,
                            ValueData {
                                ty,
                                def: Def::Inst(i),
                            },
                        )
                        .is_none(),
                )?;
                expect(
                    data.insts
                        .insert(
                            i,
                            InstData {
                                op,
                                args,
                                result,
                                effects,
                                span,
                            },
                        )
                        .is_none(),
                )?;
                block.insts.push(i);
            } else {
                let term = match first {
                    "jump" => Term::Jump(destination(&mut words)?),
                    "return" => Term::Return(match words.next() {
                        Some(s) => Some(value(s)?),
                        None => None,
                    }),
                    "trap:V001" => Term::Trap(TrapKind::ZeroDivisor),
                    "trap:V002" => Term::Trap(TrapKind::TypeCheck),
                    "trap:V003" => Term::Trap(TrapKind::Index),
                    "trap:V004" => Term::Trap(TrapKind::Member),
                    said if said.starts_with("trap:said:") => Term::Trap(TrapKind::Said(said["trap:said:".len()..].parse().ok()?)),
                    "branch" => {
                        let cond = value(words.next()?)?;
                        let target = Block(number(words.next()?, 'b')?);
                        let mut args = Args::new();
                        loop {
                            let word = words.next()?;
                            if word == "|" {
                                break;
                            }
                            args.push(value(word)?);
                        }
                        Term::Branch(cond, [Edge { target, args }, destination(&mut words)?])
                    }
                    _ => return None,
                };
                block.end = Some(Terminator {
                    term,
                    span,
                    effects,
                });
            }
        }
    } else {
        match first {
            "shape" => m.records.push(decode(words.next()?)?),
            "class" => {
                let id = words.next()?.parse::<u32>().ok()?;
                let name = decode(words.next()?)?;
                let sealed = words.next()? == "1";
                let base = match words.next()? {
                    "-" => None,
                    id => Some(id.parse::<u32>().ok()?),
                };
                let mut fields = Vec::new();
                let mut methods = Vec::new();
                let mut in_methods = false;
                for word in words.by_ref() {
                    if word == "|" {
                        in_methods = true;
                        continue;
                    }
                    let (k, v) = word.split_once(':')?;
                    if in_methods {
                        methods.push((decode(k)?, FnId(number(v, 'f')?)));
                    } else {
                        fields.push((decode(k)?, parse_type(v)?));
                    }
                }
                m.classes.push(ClassLayout {
                    id,
                    name,
                    fields,
                    methods,
                    sealed,
                    base,
                });
            }
            "holds" => {
                let kind = words.next()?.parse().ok()?;
                let field = |word: &str| {
                    let (name, ty) = word.split_once(':')?;
                    let bare = ty.strip_suffix('?');
                    let (ty, or_null) = (parse_type(bare.unwrap_or(ty))?, bare.is_some());
                    Some(DeclaredField { name: decode(name)?, ty, or_null })
                };
                m.declared.push(Declared { kind, fields: words.by_ref().map(field).collect::<Option<_>>()? });
            }
            "enum" => {
                let id = words.next()?.parse::<u32>().ok()?;
                let name = decode(words.next()?)?;
                let mut variants = Vec::new();
                for word in words.by_ref() {
                    let (tag_str, rest) = word.split_once(':')?;
                    let tag = tag_str.parse::<u32>().ok()?;
                    let (vname, rest) = rest.split_once(':')?;
                    // An identity has colons of its own; a type list has no quote.
                    let quote = rest.rfind('"')?;
                    let (ident, payload) = rest.split_at(quote + 1);
                    let payload = payload.strip_prefix(':')?;
                    variants.push(EnumVariantLayout {
                        name: decode(vname)?,
                        tag,
                        identity: decode(ident)?,
                        payload_types: payload
                            .split(';')
                            .filter(|s| !s.is_empty())
                            .map(parse_type)
                            .collect::<Option<_>>()?,
                    });
                }
                m.enums.push(EnumLayout { id, name, variants });
            }
            "host" => m.host_functions.push(decode(words.next()?)?),
            "says" => m.sentences.push(decode(words.next()?)?),
            "button" => m.motion_buttons.push(decode(words.next()?)?),
            "product" => m
                .products
                .push(words.by_ref().map(parse_type).collect::<Option<Vec<_>>>()?),
            "source" => {
                let id = Source(number(words.next()?, 's')?);
                let path = decode(words.next()?)?;
                let text = decode(words.next()?)?;
                expect(m.files.push(SourceData { path, text }) == id)?;
            }
            "storage" => {
                let id = words.next()?;
                let owner = FnId(number(words.next()?, 'f')?);
                let ty = parse_type(words.next()?)?;
                let mutable = match words.next()? {
                    "var" => true,
                    "let" => false,
                    _ => return None,
                };
                let d = Storage { owner, ty, mutable };
                if let Some(g) = number(id, 'g') {
                    expect(m.globals.push(d) == Global(g))?;
                } else {
                    expect(m.cells.push(d) == Cell(number(id, 'c')?))?;
                }
            }
            "twin" => {
                let id = FnId(number(words.next()?, 'f')?);
                m.twins.insert(id, FnId(number(words.next()?, 'f')?));
            }
            "starts" => {
                let id = FnId(number(words.next()?, 'f')?);
                m.starts.insert(id, FnId(number(words.next()?, 'f')?));
            }
            "in-place" => {
                m.in_place.insert(FnId(number(words.next()?, 'f')?));
            }
            "shorter" => {
                let id = FnId(number(words.next()?, 'f')?);
                let all: Option<Vec<_>> = words.by_ref().map(|word| Some(FnId(number(word, 'f')?))).collect();
                m.shorter.insert(id, all?);
            }
            "init" => m.initializers.push(FnId(number(words.next()?, 'f')?)),
            "thread" => m
                .thread_functions
                .push(FnId(number(words.next()?, 'f')?)),
            "fn" => {
                let id = FnId(number(words.next()?, 'f')?);
                let name = decode(words.next()?)?;
                let source = Source(number(words.next()?, 's')?);
                let mut f = Function::new(name, source, span(words.next()?)?);
                let parent = words.next()?;
                if parent != "-" {
                    f.parent = Some(FnId(number(parent, 'f')?));
                }
                expect(words.next()? == "->")?;
                f.result = parse_type(words.next()?)?;
                loop {
                    let p = words.next()?;
                    if p == "|" {
                        break;
                    }
                    f.params.push(parse_type(p)?);
                }
                for word in words.by_ref() {
                    f.captures.push(Cell(number(word, 'c')?));
                }
                expect(m.functions.push(f) == id)?;
                *body = Some(Body::default());
            }
            _ => return None,
        }
    }
    expect(words.next().is_none())
}

pub fn parse(input: &str) -> Result<Module, ParseError> {
    let mut m = Module::default();
    let mut body = None;
    let mut lines = input.lines();
    if lines.next() != Some("mir 1") {
        return Err(ParseError::Syntax { line: 1 });
    }
    let mut n = 1;
    for s in lines {
        n += 1;
        let mut words = s.split_ascii_whitespace();
        if let Some(first) = words.next() {
            line(first, words, &mut m, &mut body).ok_or(ParseError::Syntax { line: n })?;
        }
    }
    if body.is_some() {
        return Err(ParseError::Syntax { line: n + 1 });
    }
    verify(&m).map_err(ParseError::Invalid)?;
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game reads the types of its compiled scripts from this text, and one that it can't read keeps it from starting.
    #[test]
    fn every_type_is_read_as_it_is_written() {
        use Element::*;
        let ms = Unit::parse("ms").unwrap();
        let all = [U8, Int, Text, Bool, F32, F64, Motion, Measure(ms), Record(3), Enum(4)];
        let lists = [Vec2, Vec3, Vec4, Quat, Mat4, Class(5)].into_iter().chain(all).map(Type::List);
        let maps = [Any].into_iter().chain(all).map(Type::Map);
        let buffers = all.into_iter().filter(|of| !matches!(of, Enum(_))).map(Type::Buffer);
        let alone = [Type::Measure(ms), Type::Record(1), Type::Product(2), Type::Enum(3), Type::Class(4), Type::Cell(Cell(5)), Type::Func(FnId(6))];
        for of in lists.chain(maps).chain(buffers).chain(alone).chain([Type::Dynamic, Type::Int, Type::Quat]) {
            assert_eq!(parse_type(&ty(of)), Some(of), "{}", ty(of));
        }
    }
}
