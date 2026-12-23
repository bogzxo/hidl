//! Read-only expression trees. No calls, assignment, await or new script heap data.
use super::*;
use hidl_compiler::mir::Binary;
use hidl_runtime::task::TaskStatus;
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
                .ok_or_else(|| format!("unknown variable {text}")),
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
pub(super) fn render(vm: &Vm, v: &V) -> (String, &'static str) {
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
        V::List(l) | V::Tuple(l) => (
            format!("[{}]", vm.heap().list(*l).map_or(0, |v| v.len())),
            "list",
        ),
        V::Object(h) => {
            let Ok(fields) = vm.heap().object(*h) else {
                return ("<stale>".into(), "object");
            };
            let shape = fields.shape().unwrap_or("object");
            // A host handle is a sealed `#std.{kind}` object with an `id`.
            match (shape.strip_prefix("#std."), fields.get("id")) {
                (Some(kind), Some(V::Int(id))) => (format!("<{kind} #{id}>"), "handle"),
                (Some(kind), _) => (format!("<{kind}>"), "handle"),
                (None, _) => (shape.to_owned(), "object"),
            }
        }
        V::Map(_) => ("map".into(), "map"),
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
        V::Cell(h) => match vm.heap().cell(*h) {
            Ok(inner) if !matches!(inner, V::Cell(_)) => render(vm, inner),
            _ => ("<cell>".into(), "cell"),
        },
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
