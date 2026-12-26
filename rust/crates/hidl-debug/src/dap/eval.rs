//! Read-only expression trees. No calls, assignment, await or new script heap data.
use super::*;
use hidl_compiler::mir::Binary;
use hidl_runtime::{Handle, Object, task::TaskStatus};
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
        V::Vec2(_) | V::Vec3(_) | V::Vec4(_) | V::Quat(_) | V::Task(_) => vm.debug_member(object, key).ok(),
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
            N::Member => {
                let name = node.name.and_then(|s| s.text(src)).ok_or("member")?;
                match field(vm, &eval(0)?, name) {
                    // What is worked out when somebody reads it is a function here. The other way knows.
                    None | Some(V::Closure(_)) => Err("unknown member".into()),
                    Some(value) => Ok(value),
                }
            }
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

pub(super) use hidl_runtime::show::{placed, shows};

/// A value on one line, and its type.
pub(super) fn render(vm: &Vm, value: &V) -> (String, String) {
    let heap = vm.heap();
    let mut value = value;
    while let V::Cell(cell) = value
        && let Ok(inner) = heap.cell(*cell)
    {
        value = inner;
    }
    if let V::Task(task) = value
        && let Ok(task) = heap.task(*task)
    {
        let state = match vm.task_status(task.id) {
            Some(TaskStatus::Running) if vm.stands_still(task.id) => "paused",
            Some(TaskStatus::Running) => "running",
            Some(TaskStatus::Completed(_)) => "completed",
            Some(TaskStatus::Failed(_)) => "failed",
            Some(TaskStatus::Cancelled) => "stopped",
            Some(TaskStatus::TimedOut) => "timed out",
            None => "unknown",
        };
        let text = format!("<Task {}:{} {state}>", task.id.spawn_tick, task.id.spawn_seq);
        return (text, "task".to_owned());
    }
    let ty = match value {
        V::Null => "null",
        V::Bool(_) => "bool",
        V::Int(_) => "int",
        V::F32(_) => "f32",
        V::F64(_) => "float",
        V::Text(_) => "text",
        V::List(_) => "list",
        V::Tuple(_) => "tuple",
        V::Map(_) => "map",
        V::Object(object) => match (heap.type_shown(*object), heap.entity_shown(*object)) {
            (Some(_), _) if is_handle(vm, *object) => "handle",
            (Some(name), _) => name,
            (None, Some(_)) => "Entity",
            (None, None) => "object",
        },
        V::Cell(_) => "cell",
        V::Closure(_) => "func",
        V::Coroutine(_) => "coroutine",
        V::Task(_) => "task",
        V::Buffer(_) => "buffer",
        V::Frozen(_) => "frozen",
        V::Motion(_) => "motion",
        V::Frames(_) => "frames",
        V::Px(_) => "px",
        V::Pt(_) => "pt",
        V::Em(_) => "em",
        V::Percent(_) => "percent",
        V::Degrees(_) => "degrees",
        V::Milliseconds(_) | V::Seconds(_) => "duration",
        V::Version(_) => "version",
        V::Vec2(_) | V::Vec3(_) | V::Vec4(_) => "vector",
        V::Quat(_) => "quat",
        V::Mat4(_) => "mat4",
    };
    (heap.show_line(value, WIDTH), ty.to_owned())
}
/// Whether this stands for something of the host, such as an open file.
fn is_handle(vm: &Vm, object: Handle<Object>) -> bool {
    let fields = vm.heap().object(object);
    fields.is_ok_and(|fields| fields.shape().is_some_and(|shape| shape.starts_with("#std.")))
}
