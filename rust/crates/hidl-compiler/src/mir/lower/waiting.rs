//! `within`, `race` and `all` end a task. A call that stands directly in one of them is started as a task of its own
//! ([`Op::Begin`]). Everywhere else whoever calls a function that waits waits with it.
use super::*;
use std::collections::BTreeSet;

type Place = (usize, NodeId);

/// Which call becomes a task of its own.
#[derive(Default)]
pub(super) struct Apart {
    /// The call that stands directly where a task has to.
    call: Option<Place>,
    /// Whether the next function that lowers a call has that one.
    next: bool,
    /// Whether it did so, and the type of what the task gives if that is known.
    began: Option<Option<Type>>,
}

impl Context<'_, '_> {
    /// An `async func` is two functions. The one that calls get takes the same values, starts the other one as a task and
    /// gives that. So whoever calls it needs to know nothing about it, a value of it included.
    pub(super) fn start_as_task(&mut self, id: FnId) -> Result<()> {
        let all = &mut self.module.functions;
        let mut runs = all[id].clone();
        let mut starts = Function::new(runs.name.clone(), runs.source, runs.span);
        starts.parent = runs.parent;
        starts.params.clone_from(&runs.params);
        starts.captures.clone_from(&runs.captures);
        starts.result = Type::Dynamic;
        // A function that stands in another one is a closure, also if it captures nothing.
        let is_within = runs.parent.is_some();
        runs.parent = is_within.then_some(id);
        runs.name.push_str(crate::bytecode::RUNS);
        let task = all.push(runs);
        self.known.insert(task);
        self.module.twins.insert(task, id);
        self.module.starts.insert(id, task);
        if let Some(symbols) = &mut self.symbols {
            symbols.moves(id, task);
        }
        let (count, span) = (starts.params.len(), starts.span);
        let mut builder = Builder::new(starts)?;
        let given = builder.function().blocks[Block(0)].params.clone();
        let op = if is_within { Op::Closure(task) } else { Op::Function(task) };
        let runs = builder.emit(Block(0), op, &given[count..], Type::Func(task), span)?;
        let args: Args = std::iter::once(runs).chain(given[..count].iter().copied()).collect();
        let started = builder.emit(Block(0), Op::Begin, &args, Type::Dynamic, span)?;
        builder.end(Block(0), Term::Return(Some(started)), span)?;
        self.module.functions[id] = builder.finish()?;
        Ok(())
    }
}

impl Body<'_, '_, '_> {
    /// The task that `word` needs, and the type of what it gives if that is known. A call that stands here directly, also
    /// one in brackets, is started as a task. A time in `race` and `all` is a task that is through when it is over.
    pub(super) fn task(&mut self, id: NodeId, word: &str) -> Result<(Value, Option<Type>)> {
        let ast = &self.file.ast;
        let mut call = id;
        while ast.nodes[call].kind == N::Group {
            call = ast.nodes[call].children[0];
        }
        let call = (ast.nodes[call].kind == N::Call).then_some((self.index, call));
        let around = std::mem::replace(&mut self.cx.apart, Apart { call, ..Apart::default() });
        let value = self.contextual(id, Some(Type::Dynamic));
        let began = std::mem::replace(&mut self.cx.apart, around).began;
        let value = value?;
        let span = ast.nodes[id].span;
        if word != "within" && matches!(self.builder.ty(value)?, Type::Measure(Unit::Frames | Unit::Ms | Unit::Seconds)) {
            // A time that is over is a result as any other, and it takes the same way.
            let delay = self.coerce(value, Type::Dynamic, span)?;
            let wait = self.emit(Op::Wait, &[delay], Type::Dynamic, span)?;
            return Ok((self.emit(Op::Begin, &[wait], Type::Dynamic, span)?, None));
        }
        if began.is_none() {
            self.is_task(value, id, word)?;
        }
        let gives = began.flatten().filter(|ty| !matches!(ty, Type::Dynamic | Type::Unit | Type::Null | Type::Task));
        Ok((self.coerce(value, Type::Dynamic, span)?, gives))
    }

    /// Whether `call` is the one that becomes a task. The function that lowers it asks with [`Self::takes_apart`].
    pub(super) fn sets_apart(&mut self, call: NodeId) -> bool {
        let gives_task = |method: &crate::gameplay::schema::Member| method.ty.starts_with("Task");
        let apart = self.cx.apart.call == Some((self.index, call))
            && !self.host_method(&self.file.ast.nodes[call]).is_some_and(gives_task);
        self.cx.apart.next = apart;
        apart
    }

    /// Whether the call that is lowered now becomes a task. Asked before its arguments, which are calls of their own.
    pub(super) fn takes_apart(&mut self) -> bool {
        std::mem::take(&mut self.cx.apart.next)
    }

    /// The task for a call with `args`, the function first. What it gives is known once it is through.
    pub(super) fn begin_task(&mut self, args: &[Value], gives: Type, span: Span) -> Result<Value> {
        self.cx.apart.began = Some(Some(gives));
        if self.cx.thread_functions.contains(&self.id) {
            let message = "A `thread func` starts no function of its own in `race`, `all` or before `within`. It can start \
                           another `thread func`.";
            return self.refuse(span, message.into());
        }
        self.emit(Op::Begin, args, Type::Dynamic, span)
    }

    /// Refuses `id` where a task has to stand, if what stands there is known to give none.
    fn is_task(&mut self, value: Value, id: NodeId, word: &str) -> Result<()> {
        let ty = self.builder.ty(value)?;
        let inside = self.waits_inside(id);
        if inside.is_none() && matches!(ty, Type::Task | Type::Dynamic) {
            return Ok(());
        }
        let span = self.file.ast.nodes[id].span;
        let text = span.text(self.file.source).unwrap_or("");
        let message = match (inside, ty) {
            (Some(call), _) => {
                let call = self.file.ast.nodes[call].span.text(self.file.source).unwrap_or("");
                format!("`{word}` only starts a call that stands there itself. Put all of `{text}` into a function, or only `{call}` here.")
            }
            _ if word == "within" => format!("`within` takes calls and tasks, and `{text}` is neither."),
            _ => format!("`{word}` takes calls, tasks and times, and `{text}` is none of them."),
        };
        self.refuse(span, message)
    }

    /// A call within `id` of a function that waits, which would run to its end before there is a task.
    fn waits_inside(&self, id: NodeId) -> Option<NodeId> {
        let mut todo = vec![id];
        while let Some(id) = todo.pop() {
            let node = &self.file.ast.nodes[id];
            match node.kind {
                N::Lambda | N::Function => continue,
                N::Call if self.surely_waits(id) => return Some(id),
                _ => todo.extend(&node.children),
            }
        }
        None
    }

    /// Whether the call at `id` is one of a plain function that waits, whichever of those with its name it means.
    pub(super) fn surely_waits(&self, id: NodeId) -> bool {
        let waits = |&place: &Place| !self.gives_task(place) && self.waits(place, &mut BTreeSet::new());
        self.called(id).is_some_and(|all| !all.is_empty() && all.iter().all(waits))
    }

    /// The functions of this program that the call at `id` may mean, or nothing if it is no call of one by its name.
    /// Of a method only the name is known here, so it is every function that has it.
    fn called(&self, mut id: NodeId) -> Option<Vec<Place>> {
        let ast = &self.file.ast;
        while ast.nodes[id].kind == N::Group {
            id = ast.nodes[id].children[0];
        }
        if ast.nodes[id].kind != N::Call {
            return None;
        }
        let callee = ast.nodes[id].children[0];
        if let Some(place) = self.declared_at((self.index, callee)) {
            return Some(vec![place]);
        }
        let name = ast.nodes[callee].name.filter(|_| ast.nodes[callee].kind == N::Member)?;
        let name = name.text(self.file.source)?;
        let mut all = vec![];
        for (index, file) in self.cx.res.files.iter().enumerate() {
            let named = |(_, node): &(NodeId, &hidl_syntax::Node)| {
                node.kind == N::Function && node.name.and_then(|own| own.text(file.source)) == Some(name)
            };
            all.extend(file.ast.nodes.iter().enumerate().filter(named).map(|(node, _)| (index, node)));
        }
        Some(all)
    }

    /// The function that the name at `place` means.
    fn declared_at(&self, place: Place) -> Option<Place> {
        let binding = self.cx.res.binding(*self.cx.refs.get(&place)?);
        let found = (binding.site.file, binding.node);
        (self.cx.res.files[found.0].ast.nodes[found.1].kind == N::Function).then_some(found)
    }

    /// Whether a call of this function gives a task, so that nobody waits for it by calling it.
    fn gives_task(&self, (file, function): Place) -> bool {
        let file = &self.cx.res.files[file];
        let word = file.ast.nodes[function].operator.and_then(|word| word.text(file.source));
        matches!(word, Some("async" | "thread"))
    }

    /// Whether a function has an `await` of its own, or calls one by its name that has.
    fn waits(&self, function: Place, seen: &mut BTreeSet<Place>) -> bool {
        if !seen.insert(function) {
            return false;
        }
        let (index, function) = function;
        let file = &self.cx.res.files[index];
        let mut todo: Vec<_> = file.ast.nodes[function].children.to_vec();
        while let Some(id) = todo.pop() {
            let node = &file.ast.nodes[id];
            match node.kind {
                // What is in there waits when it is called, and not here.
                N::Lambda | N::Function => continue,
                N::Unary if node.operator.and_then(|op| op.text(file.source)) == Some("await") => return true,
                N::Call => {
                    let called = self.declared_at((index, node.children[0]));
                    if called.is_some_and(|called| !self.gives_task(called) && self.waits(called, seen)) {
                        return true;
                    }
                }
                _ => {}
            }
            todo.extend(&node.children);
        }
        false
    }
}
