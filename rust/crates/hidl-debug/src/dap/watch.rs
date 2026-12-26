//! Expressions with calls and everything else the language has.
//!
//! One is compiled at the end of the file of the frame, where it knows what the
//! file knows, and runs on a machine set aside. So a watch may call functions of
//! the script, and nothing in the game notices.
use super::*;
use hidl_compiler::{
    Module,
    bytecode::{CompileError, RelinkError},
    gameplay::schema,
    resolve_with_effects,
};
use hidl_runtime::vm::{Limits, reload};
use hidl_syntax::{Ast, NodeKind as N};

/// Names that a host gives a behaviour. The object of the behaviour has them.
const HOST: [&str; 10] = [
    "me", "nodes", "scene", "world", "prefabs", "environments", "layers", "tags", "actions", "input",
];
const WORLD: &str = "$hidl.world";
const NAME: &str = "hidl_watch";
/// A loop that does not end is noticed after this many instructions.
const STEPS: u64 = 2_000_000;
const ASSIGNS: &str = "a watch changes nothing, set the value of the variable instead";
/// Compiled expressions that are kept.
const KEPT: usize = 64;

/// What was asked and what the machine made of it. A new object is only in the
/// machine that ran the expression.
#[derive(Clone)]
pub(super) struct Answer {
    pub(super) value: V,
    pub(super) of: Option<std::rc::Rc<Vm>>,
}

#[derive(Default)]
pub(super) struct Compiled {
    /// The program they are for.
    base: Option<Arc<Program>>,
    all: BTreeMap<(String, String), Result<reload::Prepared>>,
}

/// What `name` is for a behaviour whose method runs in `frame`.
pub(super) fn of_host(vm: &Vm, frame: usize, name: &str) -> Option<V> {
    if !HOST.contains(&name) {
        return None;
    }
    let this = inspect::variable(vm, frame, "this")?;
    let world = eval::field(vm, &this, WORLD)?;
    eval::field(vm, &world, name)
}

/// Whether an object has a field, a function or something it works out of this name.
fn has_member(vm: &Vm, object: &V, name: &str) -> bool {
    let V::Object(handle) = object else {
        return false;
    };
    let function = vm
        .heap()
        .type_shown(*handle)
        .map(|of| format!("{of}.{name}"));
    eval::field(vm, object, name).is_some()
        || function.is_some_and(|function| {
            vm.program()
                .mir()
                .functions
                .values()
                .any(|known| known.name == function)
        })
}

/// The class around a function, and what belongs to the class itself.
fn statics_around(vm: &Vm, function: hidl_compiler::mir::FnId) -> Option<(String, Vec<String>)> {
    let program = vm.program().mir();
    let function = &program.functions[function];
    let parsed = hidl_syntax::parse(&program.files[function.source].text, Default::default());
    let ast = &parsed.ast;
    let text = |span: Option<hidl_syntax::Span>| Some(span?.text(ast.source())?.to_owned());
    let holds = |&&id: &&hidl_syntax::NodeId| {
        let node = &ast.nodes[id];
        node.kind == N::Class
            && node.span.start <= function.span.start
            && function.span.end <= node.span.end
    };
    let class = *ast.nodes[ast.root].children.iter().find(holds)?;
    let names = ast
        .statics(class)
        .filter_map(|id| text(ast.nodes[id].name))
        .collect();
    Some((text(ast.nodes[class].name)?, names))
}

impl From<V> for Answer {
    fn from(value: V) -> Self {
        Self { value, of: None }
    }
}
impl Answer {
    /// A tuple is how a vector is written where one belongs.
    pub(super) fn as_vector(self, vm: &Vm) -> Self {
        let V::Tuple(items) = self.value else {
            return self;
        };
        let heap = self.of.as_deref().unwrap_or(vm).heap();
        let lanes = heap
            .list(items)
            .unwrap_or_default()
            .iter()
            .map(|item| match *item {
                V::Int(n) => Some(n as f32),
                V::F32(n) => Some(n),
                V::F64(n) => Some(n as f32),
                _ => None,
            });
        let lanes: Option<Vec<f32>> = lanes.collect();
        match lanes.as_deref() {
            Some(&[x, y]) => V::Vec2([x, y]).into(),
            Some(&[x, y, z]) => V::Vec3([x, y, z]).into(),
            Some(&[x, y, z, w]) => V::Vec4(std::rc::Rc::new([x, y, z, w])).into(),
            _ => self,
        }
    }
    /// The value as one of `vm`, the machine of the script.
    pub(super) fn known_to(self, vm: &Vm) -> Result<V> {
        match vm.heap().validate(&self.value) {
            Ok(()) => Ok(self.value),
            Err(_) => Err("a new object exists only for the watch, not in the script".into()),
        }
    }
}

impl Stops {
    /// `expr` where `frame` is, whatever it does.
    pub(super) fn answer(&self, vm: &Vm, expr: &str, frame: usize) -> Result<Answer> {
        match self.evaluate(vm, expr, frame) {
            Ok(value) => Ok(value.into()),
            Err(why) if why == inspect::UNSET => Err(why),
            Err(_) => self.run(vm, expr, frame),
        }
    }

    fn run(&self, vm: &Vm, expr: &str, frame: usize) -> Result<Answer> {
        let (prefix, suffix) = ("let watch = ", ";");
        let source = format!("{prefix}{expr}{suffix}");
        let parsed = hidl_syntax::parse(&source, Default::default());
        let ast = &parsed.ast;
        if let Some(error) = parsed.errors.first() {
            let line = hidl_syntax::parse(&format!("func f() {{ {expr}; }}"), Default::default());
            let assigns = line.ast.nodes.iter().any(|node| node.kind == N::Assignment);
            return Err(match assigns && line.errors.is_empty() {
                true => ASSIGNS.into(),
                false => error.message.clone(),
            });
        }
        if ast.nodes[ast.root].children.len() != 1 {
            return Err("expected a single expression".into());
        }
        let refused = ast.nodes.iter().find_map(|node| match node.kind {
            N::Assignment => Some(ASSIGNS),
            N::Unary if matches!(operator(ast, node), "await" | "++" | "--") => {
                Some("a watch cannot wait or change anything")
            }
            _ => None,
        });
        if let Some(why) = refused {
            return Err(why.into());
        }
        // The variables of the frame are its parameters.
        let (mut names, mut args) = (BTreeMap::new(), Vec::new());
        let mut text = expr.to_owned();
        let mut used: Vec<_> = (0..ast.nodes.len())
            .filter(|&id| ast.nodes[id].kind == N::Name)
            .collect();
        used.sort_by_key(|&id| std::cmp::Reverse(ast.nodes[id].span.start));
        let words = match of_host(vm, frame, "me") {
            Some(_) => hidl_compiler::gameplay::words::in_part(ast),
            None => vec![],
        };
        let own = vm.program().mir();
        let function = vm.frames().get(frame).ok_or("frame ID")?.function;
        let path = &own.files[own.functions[function].source].path;
        let around = statics_around(vm, function);
        for id in used {
            let node = &ast.nodes[id];
            let at = node.span.start - prefix.len()..node.span.end - prefix.len();
            let Some(name) = node.span.text(ast.source()) else {
                continue;
            };
            let value = match inspect::variable_of_frame(vm, frame, name)? {
                Some(value) => Some(value),
                None => of_host(vm, frame, name),
            };
            let this = || inspect::variable_of_frame(vm, frame, "this").ok().flatten();
            let known = value.is_some() || inspect::variable(vm, frame, name).is_some();
            let has = |this: &V| !known && !words.contains(&id) && has_member(vm, this, name);
            if let Some((class, names)) = around.as_ref().filter(|_| !known)
                && names.iter().any(|own| own == name)
            {
                text.replace_range(at, &format!("{class}.{name}"));
                continue;
            }
            // Something of the object, such as what it works out.
            if let Some(this) = this().filter(has) {
                text.replace_range(at, &format!("hidl_this.{name}"));
                names.entry("hidl_this".to_owned()).or_insert_with(|| {
                    args.push(this);
                    args.len() - 1
                });
                continue;
            }
            let Some(value) = value else {
                // The tag in `world.query(coin)` stands for itself.
                if words.contains(&id) && inspect::variable(vm, frame, name).is_none() {
                    text.replace_range(at, &format!("{name:?}"));
                }
                continue;
            };
            let own = name == "this" || HOST.contains(&name);
            let given = if own {
                format!("hidl_{name}")
            } else {
                name.to_owned()
            };
            if own {
                text.replace_range(at, &given);
            }
            if !names.contains_key(&given) {
                names.insert(given, args.len());
                args.push(value);
            }
        }
        let mut order: Vec<_> = names.into_iter().collect();
        order.sort_by_key(|&(_, at)| at);
        let order: Vec<String> = order.into_iter().map(|(name, _)| name).collect();
        let function = format!("\nfunc {NAME}({}) {{ return {text}; }}\n", order.join(", "));

        let prepared = self.compiled(vm, path, function)?;
        let limits = Limits {
            steps: STEPS,
            ..Limits::default()
        };
        let broken = |trap: Trap| format!("the expression cannot run here: {trap}");
        let mut aside = vm.aside(limits).map_err(broken)?;
        aside
            .apply_reload(prepared)
            .map_err(|e| crate::describe_reload_error(&e))?;
        let id = aside
            .program()
            .lookup(path, NAME)
            .ok_or("missing expression")?;
        let value = aside.call(id, &args);
        if let Some(fault) = aside.fault() {
            return Err(crate::describe_reason(&fault.reason));
        }
        match value {
            Ok(value) => Ok(Answer {
                value,
                of: Some(std::rc::Rc::new(aside)),
            }),
            Err(Trap::Suspended(_)) => Err("a watch cannot wait".into()),
            Err(trap) => Err(broken(trap)),
        }
    }

    fn compiled(&self, vm: &Vm, path: &str, function: String) -> Result<reload::Prepared> {
        let base = vm.newest_program();
        let mut compiled = self.compiled.borrow_mut();
        if compiled
            .base
            .as_ref()
            .is_none_or(|of| !Arc::ptr_eq(of, base))
            || compiled.all.len() >= KEPT
        {
            compiled.all.clear();
            compiled.base = Some(base.clone());
        }
        let key = (path.to_owned(), function);
        if let Some(known) = compiled.all.get(&key) {
            return known.clone();
        }
        let files = &base.mir().files;
        let edited = files.values().find(|file| file.path == path);
        let edited = edited.ok_or("this file is not in the program any more")?;
        let edited = format!("{}{}", edited.text, key.1);
        let modules: Vec<Module<'_>> = files
            .values()
            .map(|file| Module {
                path: &file.path,
                source: if file.path == path {
                    &edited
                } else {
                    &file.text
                },
            })
            .collect();
        let mut names = schema::host_names(crate::reload::is_3d(vm)).to_vec();
        // What a host adds to them is called by a path, or by its own scripts only.
        names.extend(
            vm.bindings()
                .effect_names()
                .filter(|name| name.contains('.') || name.starts_with("__")),
        );
        let resolution = resolve_with_effects(&modules, &names);
        let ready = vm.prepare_question(path, &resolution).map_err(|e| {
            // Tags and layers are words that nobody declares, so the compiler
            // has to say first whether a name it does not know is wrong.
            let unknown = resolution.errors.iter().rfind(|e| {
                resolution.files[e.site.file].path == path
                    && e.site.span.end > edited.len() - key.1.len()
            });
            match (unknown, e) {
                (Some(error), _) => error.message.clone(),
                (
                    _,
                    reload::Error::Compile(RelinkError::Compile(
                        CompileError::Type(errors) | CompileError::Shape(errors),
                    )),
                ) if !errors.is_empty() => errors[0].message.clone(),
                (_, other) => crate::describe_reload_error(&other),
            }
        });
        compiled.all.insert(key, ready.clone());
        ready
    }
}

fn operator<'a>(ast: &'a Ast, node: &hidl_syntax::Node) -> &'a str {
    node.operator
        .and_then(|s| s.text(ast.source()))
        .unwrap_or("")
}
