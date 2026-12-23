//! Read-only expression trees. No calls, assignment, await or new script heap data.
use super::*;
use hidl_compiler::mir::Binary;
use hidl_runtime::{Handle, Object, task::TaskStatus, vm::CLASS_TAG};
use hidl_syntax::{Ast, NodeId, NodeKind as N, ParseOptions};

pub(super) fn field(vm: &Vm, object: &V, key: &str) -> Option<V> {
    match object {
        V::Object(h) => vm.heap().object(*h).ok()?.get(key).cloned(),
        V::Map(h) => vm.heap().map(*h).ok()?.get(key).cloned(),
        V::List(h) | V::Tuple(h) if key == "length" => {
            Some(V::Int(vm.heap().list(*h).ok()?.len() as i64))
        }
        V::List(h) | V::Tuple(h) => vm
            .heap()
            .list(*h)
            .ok()?
            .get(key.parse::<usize>().ok()?)
            .cloned(),
        V::Text(t) if key == "length" => Some(V::Int(t.as_str().chars().count() as i64)),
        V::Vec2(_) | V::Vec3(_) | V::Vec4(_) | V::Quat(_) => vm.debug_member(object, key).ok(),
        _ => None,
    }
}
fn binary(vm: &Vm, op: &str, a: &V, b: &V) -> Result<V> {
    use Binary::*;
    let op = match op {
        "+" => Add,
        "-" => Sub,
        "*" => Mul,
        "/" => Div,
        "%" => Rem,
        "==" => Eq,
        "!=" => Ne,
        "<" => Lt,
        "<=" => Le,
        ">" => Gt,
        ">=" => Ge,
        _ => return Err("unsupported operator".into()),
    };
    vm.debug_binary(op, a, b).map_err(|e| e.code().into())
}
fn literal(text: &str) -> Result<V> {
    let source = format!("func literal() => {text};");
    let p = hidl_compiler::try_compile(
        &[hidl_compiler::Module {
            path: "literal.hor",
            source: &source,
        }],
        hidl_compiler::Profile::Debug,
    )
    .map_err(|_| "invalid literal")?;
    let id = p
        .lookup("literal.hor", "literal")
        .ok_or("invalid literal")?;
    Vm::load(p)
        .and_then(|mut v| v.call(id, &[]))
        .map_err(|_| "invalid literal".into())
}
impl Stops {
    fn literal(&self, text: &str) -> Result<V> {
        if let Some(v) = self.literals.borrow().get(text) {
            return Ok(v.clone());
        }
        let value = literal(text)?;
        let mut cache = self.literals.borrow_mut();
        if cache.len() == 256 {
            cache.clear()
        }
        cache.insert(text.to_owned(), value.clone());
        Ok(value)
    }
    pub(super) fn evaluate(&self, vm: &Vm, expr: &str, frame: usize) -> Result<V> {
        if expr.len() > 2048 || frame >= vm.frames().len() {
            return Err("invalid frame or expression limit".into());
        }
        let source = format!("let watch = {expr};");
        let parsed = hidl_syntax::parse(&source, ParseOptions::default());
        let ast = &parsed.ast;
        if !parsed.errors.is_empty()
            || ast.nodes.len() > 256
            || ast.nodes[ast.root].children.len() != 1
        {
            return Err("expected a single expression".into());
        }
        let root = ast.nodes[ast.root].children[0];
        let id = *ast.nodes[root]
            .children
            .last()
            .ok_or("missing expression")?;
        self.eval_node((vm, frame), ast, id, 0)
    }
    fn eval_node(&self, at: (&Vm, usize), ast: &Ast, id: NodeId, depth: usize) -> Result<V> {
        if depth > 32 {
            return Err("expression depth".into());
        }
        let node = &ast.nodes[id];
        let src = ast.source();
        let (vm, frame) = at;
        let children = &node.children;
        let eval =
            |i: usize| self.eval_node(at, ast, *children.get(i).ok_or("operand")?, depth + 1);
        let op = node.operator.and_then(|s| s.text(src)).unwrap_or("");
        let text = node.span.text(src).ok_or("span")?;
        match node.kind {
            N::Literal => self.literal(text),
            N::Name => inspect::variable(vm, frame, text)
                .or_else(|| watch::of_host(vm, frame, text))
                .ok_or_else(|| inspect::missing(vm, frame, text)),
            N::Member => field(
                vm,
                &eval(0)?,
                node.name.and_then(|s| s.text(src)).ok_or("member")?,
            )
            .ok_or("unknown member".into()),
            N::Index => vm
                .debug_index(&eval(0)?, &eval(1)?)
                .map_err(|e| e.code().into()),
            N::Group => eval(0),
            N::Unary if op == "-" && ast.nodes[children[0]].kind == N::Literal => {
                self.literal(text)
            }
            N::Unary => match (op, eval(0)?) {
                ("!", V::Bool(b)) => Ok(V::Bool(!b)),
                ("-", V::Int(n)) => Ok(V::Int(n.wrapping_neg())),
                ("-", V::F64(n)) => Ok(V::F64(-n)),
                ("-", V::F32(n)) => Ok(V::F32(-n)),
                _ => Err("invalid unary operand".into()),
            },
            N::Conditional => match eval(0)? {
                V::Bool(b) => eval(if b { 1 } else { 2 }),
                _ => Err("expected bool".into()),
            },
            N::CompareChain => {
                let mut left = eval(0)?;
                for (i, span) in ast.operators(id).enumerate() {
                    let right = eval(i + 1)?;
                    if binary(vm, span.text(src).ok_or("operator")?, &left, &right)?
                        != V::Bool(true)
                    {
                        return Ok(V::Bool(false));
                    }
                    left = right;
                }
                Ok(V::Bool(true))
            }
            N::Binary => {
                let a = eval(0)?;
                match (op, &a) {
                    ("&&", V::Bool(false)) | ("||", V::Bool(true)) => Ok(a),
                    ("&&" | "||", V::Bool(_)) => match eval(1)? {
                        b @ V::Bool(_) => Ok(b),
                        _ => Err("expected bool".into()),
                    },
                    ("??", V::Null) => eval(1),
                    ("??", _) => Ok(a),
                    _ => binary(vm, op, &a, &eval(1)?),
                }
            }
            _ => Err("only read-only expressions are supported".into()),
        }
    }
}
/// How many characters a value may have on one line, about.
const WIDTH: usize = 120;

/// Whether people want to see this part of an object. What the compiler and the
/// host put there, and methods, are left out.
pub(super) fn shows(name: &str, value: &V) -> bool {
    (!name.starts_with("$hidl.") || placed(name).is_some()) && !matches!(value, V::Closure(_))
}
/// The place of what an enum case holds, which has no name.
pub(super) fn placed(name: &str) -> Option<&str> {
    let place = name.strip_prefix("$hidl.")?;
    place.bytes().all(|b| b.is_ascii_digit()).then_some(place)
}

/// A value on one line, and its type.
pub(super) fn render(vm: &Vm, v: &V) -> (String, String) {
    let mut room = WIDTH;
    line(vm, v, 0, &mut room)
}

/// `parts` between brackets, as many as there is room for.
fn within<'a>(
    vm: &Vm,
    [open, close]: [&str; 2],
    parts: impl ExactSizeIterator<Item = (Option<&'a str>, &'a V)>,
    depth: usize,
    room: &mut usize,
) -> String {
    let count = parts.len();
    if count == 0 {
        return format!("{}{}", open.trim_end(), close.trim_start());
    }
    if depth > 2 || *room == 0 {
        return format!("{}…{}", open.trim_end(), close.trim_start());
    }
    let mut out = open.to_owned();
    for (at, (name, value)) in parts.enumerate() {
        if at > 0 {
            out.push_str(", ");
        }
        if *room == 0 {
            out.push_str(&format!("… {} more", count - at));
            break;
        }
        if let Some(name) = name {
            out.push_str(name);
            out.push_str(": ");
            *room = room.saturating_sub(name.len() + 2);
        }
        out.push_str(&line(vm, value, depth + 1, room).0);
        *room = room.saturating_sub(2);
    }
    out.push_str(close);
    out
}

fn line(vm: &Vm, v: &V, depth: usize, room: &mut usize) -> (String, String) {
    match v {
        V::List(l) | V::Tuple(l) => {
            let items = vm.heap().list(*l).unwrap_or_default();
            let items = items.iter().map(|v| (None, v));
            match v {
                V::List(_) => (within(vm, ["[", "]"], items, depth, room), "list".to_owned()),
                _ => (within(vm, ["(", ")"], items, depth, room), "tuple".to_owned()),
            }
        }
        V::Map(h) => {
            let entries: Vec<_> = vm.heap().map(*h).into_iter().flat_map(|m| m.iter()).collect();
            let entries = entries.into_iter().map(|(k, v)| (Some(k.as_str()), v));
            (within(vm, ["{", "}"], entries, depth, room), "map".to_owned())
        }
        V::Object(h) => object(vm, *h, depth, room),
        V::Cell(h) => match vm.heap().cell(*h) {
            Ok(inner) if !matches!(inner, V::Cell(_)) => return line(vm, inner, depth, room),
            _ => ("<cell>".into(), "cell".into()),
        },
        _ => {
            let (text, ty) = simple(vm, v);
            *room = room.saturating_sub(text.chars().count());
            (text, ty.to_owned())
        }
    }
}

fn object(vm: &Vm, h: Handle<Object>, depth: usize, room: &mut usize) -> (String, String) {
    let Ok(fields) = vm.heap().object(h) else {
        return ("<stale>".into(), "object".into());
    };
    let program = vm.newest_program();
    let shape = fields.shape();
    // A host handle is a sealed `#std.{kind}` object with an `id`.
    if let Some(kind) = shape.and_then(|shape| shape.strip_prefix("#std.")) {
        let text = match fields.get("id") {
            Some(V::Int(id)) => format!("<{kind} #{id}>"),
            _ => format!("<{kind}>"),
        };
        return (text, "handle".into());
    }
    let entity = shape.is_none()
        && fields.variant_tag().is_none()
        && matches!((fields.get("id"), fields.get("name")), (Some(_), Some(V::Text(_))));
    let parts: Vec<_> = fields
        .iter()
        .filter(|(name, value)| shows(name.as_str(), value))
        .filter(|(name, _)| !(entity && matches!(name.as_str(), "id" | "name")))
        .map(|(name, value)| (Some(name.as_str()).filter(|n| placed(n).is_none()), value))
        .collect();
    let cases = program.enums().iter();
    let mut cases = cases.flat_map(|e| e.variants.iter().map(move |v| (e, v)));
    if let Some((of, case)) = shape.and_then(|shape| cases.find(|(_, v)| v.identity == shape)) {
        let name = format!("{}.{}", of.name, case.name);
        *room = room.saturating_sub(name.len());
        let text = match parts.is_empty() {
            true => name,
            false => within(vm, [&format!("{name}("), ")"], parts.into_iter(), depth, room),
        };
        return (text, of.name.clone());
    }
    let class = fields.variant_tag().filter(|tag| tag & CLASS_TAG != 0);
    let class = class.and_then(|tag| program.classes().get((tag & !CLASS_TAG) as usize));
    let name = match (class, shape) {
        (Some(class), _) => class.name.clone(),
        (None, Some(shape)) => shape.rsplit([':', '#', '.', '/']).next().unwrap_or(shape).to_owned(),
        // An entity goes by its name.
        (None, None) => match fields.get("name") {
            Some(V::Text(name)) if entity => format!("\"{}\"", name.as_str()),
            _ => String::new(),
        },
    };
    *room = room.saturating_sub(name.len());
    let open = if name.is_empty() { "{ ".to_owned() } else { format!("{name} {{ ") };
    let text = within(vm, [&open, " }"], parts.into_iter(), depth, room);
    let ty = match (class, shape) {
        (None, None) if name.is_empty() => "object".to_owned(),
        (None, None) => "Entity".to_owned(),
        _ => name,
    };
    (text, ty)
}

/// A value without parts.
fn simple(vm: &Vm, v: &V) -> (String, &'static str) {
    match v {
        V::Null => ("null".into(), "null"),
        V::Bool(b) => (b.to_string(), "bool"),
        V::Int(i) => (i.to_string(), "int"),
        V::F32(n) => (n.to_string(), "f32"),
        V::F64(n) => (n.to_string(), "float"),
        V::Text(t) => (
            format!("{:?}", t.as_str().chars().take(512).collect::<String>()),
            "text",
        ),
        V::List(_) | V::Tuple(_) | V::Map(_) | V::Object(_) | V::Cell(_) => ("…".into(), "object"),
        V::Closure(_) => ("<function>".into(), "func"),
        V::Coroutine(_) => ("<coroutine>".into(), "coroutine"),
        V::Task(h) => {
            let Ok(task) = vm.heap().task(*h) else {
                return ("<stale>".into(), "task");
            };
            let state = match vm.task_status(task.id) {
                Some(TaskStatus::Running) => "running",
                Some(TaskStatus::Completed(_)) => "completed",
                Some(TaskStatus::Failed(_)) => "failed",
                Some(TaskStatus::Cancelled) => "cancelled",
                Some(TaskStatus::TimedOut) => "timed out",
                None => "unknown",
            };
            (
                format!("<Task {}:{} {state}>", task.id.spawn_tick, task.id.spawn_seq),
                "task",
            )
        }
        V::Buffer(h) => (
            vm.heap().buffer(*h).map_or_else(
                |_| "<buffer>".into(),
                |b| format!("<buffer {} bytes>", b.bytes.len()),
            ),
            "buffer",
        ),
        V::Frozen(_) => ("<frozen>".into(), "frozen"),
        V::Motion(t) => (t.as_str().to_owned(), "motion"),
        V::Frames(n) => (format!("{n}fr"), "frames"),
        V::Px(n) => (format!("{n}px"), "px"),
        V::Pt(n) => (format!("{n}pt"), "pt"),
        V::Em(n) => (format!("{n}em"), "em"),
        V::Percent(n) => (format!("{n}%"), "percent"),
        V::Degrees(n) => (format!("{n}deg"), "degrees"),
        V::Milliseconds(n) => (format!("{n}ms"), "duration"),
        V::Seconds(n) => (format!("{n}s"), "duration"),
        V::Version([a, b, c]) => (format!("{a}.{b}.{c}"), "version"),
        V::Vec2(_) | V::Vec3(_) | V::Vec4(_) => {
            let lanes = v.lanes().unwrap_or_default();
            (format!("vec{}({})", lanes.len(), numbers(lanes)), "vector")
        }
        V::Quat(q) => (format!("quat({})", numbers(q.as_slice())), "quat"),
        V::Mat4(m) => {
            let columns: Vec<String> = m
                .chunks(4)
                .map(|column| format!("vec4({})", numbers(column)))
                .collect();
            (format!("mat4({})", columns.join(", ")), "mat4")
        }
    }
}
/// Lanes as they are written in source.
fn numbers(lanes: &[f32]) -> String {
    let parts: Vec<String> = lanes.iter().map(f32::to_string).collect();
    parts.join(", ")
}
