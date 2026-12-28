//! What a script does only once, `once x > 3 { }` and `once func`, and what it does each time that something becomes true,
//! `when x > 3 { }`.
//!
//! What was done is a hidden field of the object that the code belongs to, so it goes back in time with it and ends with it.
//! Code without a `this` has a hidden variable of its file. Both have a name that says where they stand, by which a reload
//! finds them again.
use super::*;

/// Where it is kept what was done.
#[derive(Clone)]
pub(super) enum Kept {
    /// In this field of `this`.
    Field(String),
    Variable(Global),
}

/// A `once`, a `when` or a `once func`.
pub(super) struct Memory {
    /// The class whose objects have it.
    class: Option<NodeId>,
    name: String,
    /// Null as long as nothing was done, and `true` afterwards. What an `async func` gave is its task. A plain one that gives
    /// something has `false` while it runs, and an error here if it failed.
    state: Kept,
    /// What a plain function gave.
    result: Option<Kept>,
}

impl Memory {
    fn kept(&self) -> impl Iterator<Item = &Kept> {
        std::iter::once(&self.state).chain(&self.result)
    }
}

/// The field with the method that forgets that a function ran.
fn reset_of(name: &str) -> String {
    format!("{}{name}", crate::bytecode::RESET)
}

/// All of them in a file, each with the class whose `this` it has and its name.
fn found(file: &File<'_>) -> Vec<(NodeId, Option<NodeId>, String)> {
    let ast = &file.ast;
    let mut all: Vec<(NodeId, Option<NodeId>, String)> = vec![];
    let mut open = vec![(ast.root, None, String::new())];
    while let Some((id, mut class, mut path)) = open.pop() {
        let node = &ast.nodes[id];
        let name = node.name.and_then(|name| name.text(file.source));
        if matches!(node.kind, N::Class | N::Function | N::Computed) && let Some(name) = name {
            path = format!("{path}{name}.");
        }
        match node.kind {
            N::Class => class = Some(id),
            // The objects of these have no room for it, and the check refuses them.
            N::Shape | N::Extend => class = None,
            // What belongs to the class itself has no `this`.
            N::Static => class = None,
            _ => {}
        }
        if ast.is_once(id) {
            all.push((id, class, format!("$hidl.once.{path}")));
        } else if ast.remembers(id).is_some() {
            // It is another one as soon as it asks for something else, however that is laid out.
            let words = ast.tokens_in(ast.nodes[node.children[0]].span).iter().filter(|token| !token.kind.is_trivia());
            let words: Vec<_> = words.filter_map(|token| token.span.text(file.source)).collect();
            all.push((id, class, format!("$hidl.once.{path}{}", words.join(" "))));
        }
        open.extend(node.children.iter().rev().map(|&child| (child, class, path.clone())));
    }
    let mut seen = BTreeMap::<_, usize>::new();
    for (_, _, name) in &mut all {
        let count = seen.entry(name.clone()).or_default();
        *count += 1;
        if *count > 1 {
            name.push_str(&format!(" {count}"));
        }
    }
    all
}

impl<'r, 's> Context<'r, 's> {
    /// Gives each `once` and `when` of the program its place.
    pub(super) fn find_memories(&mut self) {
        for (index, file) in self.res.files.iter().enumerate() {
            let body = self.res.frames.iter().position(|frame| frame.file == index && frame.owner == file.ast.root);
            for (node, class, name) in found(file) {
                let mut place = |name: &str| match (class, body) {
                    (Some(_), _) | (_, None) => Kept::Field(name.to_owned()),
                    (None, Some(body)) => {
                        let storage = Storage { owner: FnId(body as u32), ty: Type::Dynamic, mutable: true };
                        Kept::Variable(self.module.globals.push(storage))
                    }
                };
                let state = place(&name);
                // Whether it gives something is known only later.
                let is_function = file.ast.nodes[node].kind == N::Function;
                let result = is_function.then(|| place(&format!("{name} =")));
                self.memories.insert((index, node), Memory { class, name, state, result });
            }
        }
    }

    /// Whether a class has a `once func` of this name.
    fn is_once_of_a_class(&self, name: &str) -> bool {
        self.memories.iter().any(|(&(file, node), memory)| {
            let file = &self.res.files[file];
            let node = &file.ast.nodes[node];
            memory.class.is_some() && node.kind == N::Function && node.name.and_then(|own| own.text(file.source)) == Some(name)
        })
    }

    /// The hidden fields that a class has for them.
    pub(super) fn remembered_by(&self, class: (usize, NodeId)) -> Vec<(String, Type)> {
        let own = self.memories.range((class.0, 0)..=(class.0, NodeId::MAX)).filter(|(_, memory)| memory.class == Some(class.1));
        let names = own.flat_map(|(_, memory)| memory.kept()).filter_map(|kept| match kept {
            Kept::Field(name) => Some(name),
            Kept::Variable(_) => None,
        });
        names.map(|name| (name.clone(), Type::Dynamic)).collect()
    }

    /// The hidden variables with their file and their name, for a reload.
    pub(super) fn remembered_names(&self) -> Vec<(Global, (usize, String))> {
        let mut all = vec![];
        for (&(file, _), memory) in &self.memories {
            for (kept, end) in memory.kept().zip(["", " ="]) {
                if let Kept::Variable(global) = kept {
                    all.push((*global, (file, format!("{}{end}", memory.name))));
                }
            }
        }
        all
    }

    /// Puts what a function does in one of its own, and a front in its place that takes the same. That one only runs it.
    pub(super) fn split(&mut self, id: FnId) -> (FnId, Function) {
        let all = &mut self.module.functions;
        let mut runs = all[id].clone();
        let mut front = Function::new(runs.name.clone(), runs.source, runs.span);
        front.parent = runs.parent;
        front.params.clone_from(&runs.params);
        front.captures.clone_from(&runs.captures);
        front.result = runs.result;
        // A function that stands in another one is a closure, also if it captures nothing.
        runs.parent = runs.parent.is_some().then_some(id);
        runs.name.push_str(crate::bytecode::RUNS);
        let inner = all.push(runs);
        self.known.insert(inner);
        self.module.twins.insert(inner, id);
        self.module.starts.insert(id, inner);
        if let Some(symbols) = &mut self.symbols {
            symbols.moves(id, inner);
        }
        (inner, front)
    }

    /// Lets a `once func` run only the first time. Later calls get what it gave then, or hear why it failed.
    pub(super) fn run_once(&mut self, id: FnId) -> Result<()> {
        let frame = &self.res.frames[id.0 as usize];
        let place = (frame.file, frame.owner);
        let name = self.module.functions[id].name.clone();
        let (inner, front) = self.split(id);
        let (span, gives) = (front.span, front.result);
        let mut body = self.in_front(id, place.0, front)?;
        let (state, result) = {
            let memory = body.cx.memories.get(&place).ok_or("missing place of a `once`")?;
            (memory.state.clone(), memory.result.clone().ok_or("missing place of a result")?)
        };
        let [first, later] = std::array::from_fn(|_| body.builder.block());
        let was = body.recall(&state, span)?;
        let is_first = body.emit(Op::IsNull, &[was], Type::Bool, span)?;
        body.branch(is_first, first, later, span)?;
        body.enter(first)?;
        if gives == Type::Unit {
            body.remember(&state, Op::Bool(true), span)?;
            body.run(inner, Op::Call, gives, span)?;
            body.ret(None, span)?;
            body.enter(later)?;
            body.ret(None, span)?;
        } else {
            body.remember(&state, Op::Bool(false), span)?;
            let [works, fails] = std::array::from_fn(|_| body.builder.block());
            let entered = body.emit(Op::TryEnter, &[], Type::Bool, span)?;
            body.branch(entered, works, fails, span)?;
            body.enter(works)?;
            let value = body.run(inner, Op::Call, gives, span)?;
            body.emit(Op::TryLeave, &[], Type::Unit, span)?;
            let kept = body.coerce(value, Type::Dynamic, span)?;
            body.write(&result, kept, span)?;
            body.remember(&state, Op::Bool(true), span)?;
            body.ret(Some(value), span)?;
            body.enter(fails)?;
            let error = body.emit(Op::Caught, &[], Type::Dynamic, span)?;
            let again = body.retold(error, &name, span)?;
            body.write(&state, again, span)?;
            body.throw(error, span)?;
            body.enter(later)?;
            let [done, open, inside, failed] = std::array::from_fn(|_| body.builder.block());
            let yes = body.emit(Op::Bool(true), &[], Type::Bool, span)?;
            let is_done = body.binary("==", was, yes, span)?;
            body.branch(is_done, done, open, span)?;
            body.enter(done)?;
            let value = body.recall(&result, span)?;
            let value = body.coerce(value, gives, span)?;
            body.ret(Some(value), span)?;
            body.enter(open)?;
            let no = body.emit(Op::Bool(false), &[], Type::Bool, span)?;
            let is_inside = body.binary("==", was, no, span)?;
            body.branch(is_inside, inside, failed, span)?;
            body.enter(inside)?;
            let text = format!("'{name}' runs only once and is still computing its result, so it can't call itself for it");
            let text = body.emit(Op::Str(text), &[], Type::Str, span)?;
            body.throw(text, span)?;
            body.enter(failed)?;
            body.throw(was, span)?;
        }
        let front = body.builder.finish()?;
        self.module.functions[id] = front;
        Ok(())
    }

    /// An `async func` is two functions. The one that calls get takes the same values, starts the other one as a task and
    /// gives that. So whoever calls it needs to know nothing about it, a value of it included. A `once async func` gives all
    /// calls the same task.
    pub(super) fn start_as_task(&mut self, id: FnId) -> Result<()> {
        let frame = &self.res.frames[id.0 as usize];
        let place = (frame.file, frame.owner);
        let name = self.module.functions[id].name.clone();
        let (inner, mut front) = self.split(id);
        front.result = Type::Dynamic;
        let span = front.span;
        let state = self.memories.get(&place).map(|memory| memory.state.clone());
        let mut body = self.in_front(id, place.0, front)?;
        if let Some(state) = state {
            let [first, later, inside, there] = std::array::from_fn(|_| body.builder.block());
            let was = body.recall(&state, span)?;
            let is_first = body.emit(Op::IsNull, &[was], Type::Bool, span)?;
            body.branch(is_first, first, later, span)?;
            body.enter(later)?;
            let no = body.emit(Op::Bool(false), &[], Type::Bool, span)?;
            let is_inside = body.binary("==", was, no, span)?;
            body.branch(is_inside, inside, there, span)?;
            body.enter(inside)?;
            let text = format!("'{name}' runs only once and has no task yet. It can only call itself after its first `await`");
            let text = body.emit(Op::Str(text), &[], Type::Str, span)?;
            body.throw(text, span)?;
            body.enter(there)?;
            body.ret(Some(was), span)?;
            body.enter(first)?;
            body.remember(&state, Op::Bool(false), span)?;
            let task = body.run(inner, Op::Begin, Type::Dynamic, span)?;
            body.write(&state, task, span)?;
            body.ret(Some(task), span)?;
        } else {
            let task = body.run(inner, Op::Begin, Type::Dynamic, span)?;
            body.ret(Some(task), span)?;
        }
        let front = body.builder.finish()?;
        self.module.functions[id] = front;
        Ok(())
    }

    /// What a front does, with `this` as the function behind it has it.
    fn in_front(&mut self, id: FnId, index: usize, front: Function) -> Result<Body<'_, 'r, 's>> {
        let result = front.result;
        let has_receiver = self.extension_receivers.contains_key(&id);
        let (at, inherits) = (front.params.len(), self.inherited_receiver(id).is_some());
        let builder = Builder::new(front)?;
        let given = &builder.function().blocks[Block(0)].params;
        let receiver = match (has_receiver, inherits) {
            (true, _) => Some(given[at - 1]),
            (false, true) => given.last().copied(),
            (false, false) => None,
        };
        let mut body = Body::bare(self, index, id, builder, Some(result));
        body.receiver_cell = receiver;
        Ok(body)
    }
}

impl<'a, 'r, 's> Body<'a, 'r, 's> {
    /// The body of a function that no script has written.
    pub(super) fn bare(cx: &'a mut Context<'r, 's>, index: usize, id: FnId, builder: Builder, result: Option<Type>) -> Self {
        let file = &cx.res.files[index];
        Self {
            implicit: None,
            receiver_cell: None,
            receivers: vec![],
            cx,
            file,
            index,
            id,
            builder,
            current: Some(Block(0)),
            locals: BTreeMap::new(),
            loops: vec![],
            tries: vec![],
            homes: vec![],
            result,
            present: BTreeMap::new(),
            held: BTreeMap::new(),
            tuples: BTreeMap::new(),
            failed: false,
            checks: Default::default(),
            sides: None,
        }
    }

    /// Gives `inner` all that this front was given, in a call or as a task.
    fn run(&mut self, inner: FnId, how: Op, gives: Type, s: Span) -> Result<Value> {
        let front = self.builder.function();
        let (count, is_within) = (front.params.len(), front.parent.is_some());
        let given = front.blocks[Block(0)].params.clone();
        let op = if is_within { Op::Closure(inner) } else { Op::Function(inner) };
        let runs = self.emit(op, &given[count..], Type::Func(inner), s)?;
        let args: Args = std::iter::once(runs).chain(given[..count].iter().copied()).collect();
        self.emit(how, &args, gives, s)
    }

    pub(super) fn throw(&mut self, value: Value, s: Span) -> Result<()> {
        let value = self.coerce(value, Type::Dynamic, s)?;
        self.emit(Op::Throw, &[value], Type::Unit, s)?;
        self.end(Term::Trap(TrapKind::TypeCheck), s)
    }

    /// The same error for the calls behind the one that failed. It says so, and still where that was.
    fn retold(&mut self, error: Value, name: &str, s: Span) -> Result<Value> {
        let again = self.emit(Op::Object, &[], Type::Dynamic, s)?;
        for part in ["code", "file", "line"] {
            let value = self.emit(Op::Member(part.into()), &[error], Type::Dynamic, s)?;
            self.put_case_field(again, part.into(), value, s)?;
        }
        let message = self.emit(Op::Member("message".into()), &[error], Type::Dynamic, s)?;
        let message = self.emit(Op::Format, &[message], Type::Str, s)?;
        let end = format!(" (in the first call of '{name}', which runs only once)");
        let end = self.emit(Op::Str(end), &[], Type::Str, s)?;
        let message = self.binary("+", message, end, s)?;
        self.put_case_field(again, "message".into(), message, s)?;
        Ok(again)
    }

    pub(super) fn recall(&mut self, at: &Kept, s: Span) -> Result<Value> {
        let name = match at {
            Kept::Variable(global) => return self.emit(Op::Load(*global), &[], Type::Dynamic, s),
            Kept::Field(name) => name,
        };
        let this = self.this_value(s)?;
        if let Type::Class(class_id) = self.builder.ty(this)?
            && let Some((slot, ty)) = self.cx.class_field_slot(class_id, name)
        {
            return self.emit(Op::LoadSlot { class_id, slot }, &[this], ty, s);
        }
        let this = self.coerce(this, Type::Dynamic, s)?;
        self.emit(Op::Member(name.clone()), &[this], Type::Dynamic, s)
    }

    fn write(&mut self, at: &Kept, value: Value, s: Span) -> Result<()> {
        let value = self.coerce(value, Type::Dynamic, s)?;
        let name = match at {
            Kept::Variable(global) => return self.emit(Op::Store(*global), &[value], Type::Unit, s).map(drop),
            Kept::Field(name) => name,
        };
        let this = self.this_value(s)?;
        if let Type::Class(class_id) = self.builder.ty(this)?
            && let Some((slot, _)) = self.cx.class_field_slot(class_id, name)
        {
            return self.emit(Op::StoreSlot { class_id, slot }, &[this, value], Type::Unit, s).map(drop);
        }
        let this = self.coerce(this, Type::Dynamic, s)?;
        self.put_case_field(this, name.clone(), value, s)
    }

    /// [`Self::write`] of something that stands for itself.
    pub(super) fn remember(&mut self, at: &Kept, what: Op, s: Span) -> Result<()> {
        let ty = if what == Op::Null { Type::Null } else { Type::Bool };
        let value = self.emit(what, &[], ty, s)?;
        self.write(at, value, s)
    }

    /// Gives the hidden variables of the file their first value.
    pub(super) fn begin_memories(&mut self) -> Result<()> {
        let own = self.cx.memories.range((self.index, 0)..=(self.index, NodeId::MAX));
        let all: Vec<_> = own.flat_map(|(&(_, node), memory)| memory.kept().map(move |kept| (node, kept.clone()))).collect();
        for (node, kept) in all {
            let Kept::Variable(global) = kept else { continue };
            let span = self.file.ast.nodes[node].span;
            let start = self.position()?;
            let null = self.emit(Op::Null, &[], Type::Null, span)?;
            let null = self.coerce(null, Type::Dynamic, span)?;
            self.emit(Op::Init(global), &[null], Type::Unit, span)?;
            // Each is one of its own, so that a new one begins anew in a reload and no other.
            let (end, at) = (self.position()?, global.0 as usize);
            let range = crate::bytecode::InitRange { id: self.id, start, end, globals: at..at + 1, written: None };
            self.cx.starts.push(range);
        }
        Ok(())
    }

    /// `once x > 3 { }` and `when x > 3 { }`. It counts as done before the block begins, so an `await` or an error in there
    /// doesn't bring it back.
    pub(super) fn remembering(&mut self, id: NodeId, word: &str) -> Result<()> {
        let node = &self.file.ast.nodes[id];
        let (s, asked, body) = (node.span, node.children[0], node.children[1]);
        let asks = self.file.ast.nodes[asked].span;
        let state = self.cx.memories.get(&(self.index, id)).ok_or("missing place of a `once`")?.state.clone();
        let [run, after] = std::array::from_fn(|_| self.builder.block());
        if word == "once" {
            let was = self.recall(&state, asks)?;
            let is_open = self.emit(Op::IsNull, &[was], Type::Bool, asks)?;
            let ask = self.builder.block();
            self.branch(is_open, ask, after, asks)?;
            self.enter(ask)?;
            let holds = self.expr(asked, Some(Type::Bool))?;
            self.branch(holds, run, after, asks)?;
        } else {
            let holds = self.expr(asked, Some(Type::Bool))?;
            let [begins, ends, forget] = std::array::from_fn(|_| self.builder.block());
            self.branch(holds, begins, ends, asks)?;
            self.enter(ends)?;
            let was = self.recall(&state, asks)?;
            let is_open = self.emit(Op::IsNull, &[was], Type::Bool, asks)?;
            self.branch(is_open, after, forget, asks)?;
            self.enter(forget)?;
            self.remember(&state, Op::Null, asks)?;
            self.jump(after, &[], asks)?;
            self.enter(begins)?;
            let was = self.recall(&state, asks)?;
            let is_open = self.emit(Op::IsNull, &[was], Type::Bool, asks)?;
            self.branch(is_open, run, after, asks)?;
        }
        self.enter(run)?;
        self.remember(&state, Op::Bool(true), asks)?;
        self.statement(body)?;
        if self.current.is_some() {
            self.jump(after, &[], s)?;
        }
        self.enter(after)
    }

    /// The method of an object that lets `name` run again. It forgets what all classes below did by that name, as each of
    /// them can have a function that the next one calls with `base.`.
    pub(super) fn install_reset(&mut self, object: Value, function: NodeId, s: Span) -> Result<String> {
        let name = self.file.ast.nodes[function].name.and_then(|name| name.text(self.file.source)).ok_or("missing function name")?;
        let class = *self.cx.class_fn_to_id.get(&self.id).ok_or("missing class of a function")?;
        let mut forgets = vec![];
        for class in self.cx.module.line(class) {
            let Some((file, class)) = self.cx.class_place(class) else { continue };
            let source = &self.cx.res.files[file];
            let named = source.ast.nodes[class].children.iter().filter(|&&member| {
                source.ast.is_once(member) && source.ast.nodes[member].name.and_then(|own| own.text(source.source)) == Some(name)
            });
            forgets.extend(named.map(|&member| (file, member)));
        }
        let own = reset_of(name);
        let mut method = Function::new(own.clone(), Source(self.index as u32), s);
        method.parent = Some(self.id);
        method.result = Type::Unit;
        let cell = self.cx.class_cells[&self.id];
        method.captures.push(cell);
        let id = self.cx.module.functions.push(method.clone());
        let builder = Builder::new(method)?;
        let this = builder.function().blocks[Block(0)].params.last().copied();
        let mut body = Body::bare(self.cx, self.index, id, builder, Some(Type::Unit));
        body.receiver_cell = this;
        for place in forgets {
            body.forget(place, s)?;
        }
        body.ret(None, s)?;
        let method = body.builder.finish()?;
        self.cx.module.functions[id] = method;
        self.cx.known.insert(id);
        let receiver = self.receiver_cell.ok_or("missing class receiver capture")?;
        let method = self.emit(Op::Closure(id), &[receiver], Type::Func(id), s)?;
        self.put_case_field(object, own.clone(), method, s)?;
        Ok(own)
    }

    /// Lets the function at `place` run again. A task that it gave ends first.
    fn forget(&mut self, place: (usize, NodeId), s: Span) -> Result<()> {
        let memory = self.cx.memories.get(&place).ok_or("missing place of a `once`")?;
        let (state, result) = (memory.state.clone(), memory.result.clone());
        let source = &self.cx.res.files[place.0];
        if source.ast.nodes[place.1].operator.and_then(|word| word.text(source.source)) == Some("async") {
            let [asked, stops, after] = std::array::from_fn(|_| self.builder.block());
            let was = self.recall(&state, s)?;
            let is_open = self.emit(Op::IsNull, &[was], Type::Bool, s)?;
            self.branch(is_open, after, asked, s)?;
            self.enter(asked)?;
            // Before its first `await` there is no task yet.
            let no = self.emit(Op::Bool(false), &[], Type::Bool, s)?;
            let is_inside = self.binary("==", was, no, s)?;
            self.branch(is_inside, after, stops, s)?;
            self.enter(stops)?;
            let stop = self.emit(Op::Member("stop".into()), &[was], Type::Dynamic, s)?;
            self.emit(Op::CallDyn, &[stop], Type::Dynamic, s)?;
            self.jump(after, &[], s)?;
            self.enter(after)?;
        }
        for kept in std::iter::once(&state).chain(&result) {
            self.remember(kept, Op::Null, s)?;
        }
        Ok(())
    }

    /// `door.open.reset()` where the check doesn't know what `door` is, such as an item of a list without a type. An object with
    /// a `once func` of this name lets it run again, and anything else does what its own `reset` does.
    pub(super) fn may_reset(&mut self, call: NodeId) -> Result<Option<Value>> {
        let ast = &self.file.ast;
        let text = |node: &hidl_syntax::Node| node.name.and_then(|name| name.text(self.file.source));
        let [callee] = ast.nodes[call].children[..] else { return Ok(None) };
        if ast.nodes[callee].kind != N::Member || text(&ast.nodes[callee]) != Some("reset") {
            return Ok(None);
        }
        let id = ast.nodes[callee].children[0];
        let named = &ast.nodes[id];
        let Some(name) = text(named).filter(|name| named.kind == N::Member && self.cx.is_once_of_a_class(name)) else { return Ok(None) };
        if self.cx.refs.contains_key(&(self.index, id)) || self.cx.builtins.contains_key(&(self.index, id)) {
            return Ok(None);
        }
        let (s, own) = (ast.nodes[call].span, reset_of(name));
        let object = self.expr(named.children[0], None)?;
        let object = self.coerce(object, Type::Dynamic, s)?;
        let done = self.builder.block();
        let given = self.builder.param(done, Type::Dynamic)?;
        self.leave_if_left_out(id, object, done, s)?;
        let [once, other] = std::array::from_fn(|_| self.builder.block());
        let has = self.emit(Op::Has(own.clone()), &[object], Type::Bool, s)?;
        self.branch(has, once, other, s)?;
        self.enter(once)?;
        let method = self.emit(Op::Member(own), &[object], Type::Dynamic, s)?;
        self.emit(Op::CallDyn, &[method], Type::Dynamic, s)?;
        self.leave_with_nothing(done, s)?;
        self.enter(other)?;
        self.held.insert(named.children[0], object);
        let value = self.chain(call, None);
        self.held.remove(&named.children[0]);
        let value = value?;
        match self.builder.ty(value)? {
            Type::Unit => self.leave_with_nothing(done, s)?,
            _ => {
                let value = self.coerce(value, Type::Dynamic, s)?;
                self.jump(done, &[value], s)?;
            }
        }
        self.enter(done)?;
        Ok(Some(given))
    }

    fn leave_with_nothing(&mut self, done: Block, s: Span) -> Result<()> {
        let null = self.emit(Op::Null, &[], Type::Null, s)?;
        let null = self.coerce(null, Type::Dynamic, s)?;
        self.jump(done, &[null], s)
    }

    /// With a `?.` in front of the function at `named` its object may be `null`, and then nothing is left to do.
    fn leave_if_left_out(&mut self, named: NodeId, object: Value, done: Block, s: Span) -> Result<()> {
        if !crate::nulls::is_left_out(&self.file.ast, named) {
            return Ok(());
        }
        let [nothing, there] = std::array::from_fn(|_| self.builder.block());
        let is_null = self.emit(Op::IsNull, &[object], Type::Bool, s)?;
        self.branch(is_null, nothing, there, s)?;
        self.enter(nothing)?;
        self.leave_with_nothing(done, s)?;
        self.enter(there)
    }

    /// `boil.reset()` and `door.open.reset()`, where `function` is what stands in front of it.
    pub(super) fn reset(&mut self, call: NodeId, function: (usize, NodeId)) -> Result<Value> {
        let ast = &self.file.ast;
        let s = ast.nodes[call].span;
        let id = ast.nodes[ast.nodes[call].children[0]].children[0];
        let named = &ast.nodes[id];
        let memory = self.cx.memories.get(&function).ok_or("missing place of a `once`")?;
        if memory.class.is_some() {
            let source = &self.cx.res.files[function.0];
            let name = source.ast.nodes[function.1].name.and_then(|name| name.text(source.source)).ok_or("missing function name")?;
            let object = match named.kind {
                N::Member => self.expr(named.children[0], None)?,
                _ => self.this_value(s)?,
            };
            let object = self.coerce(object, Type::Dynamic, s)?;
            let done = self.builder.block();
            let given = self.builder.param(done, Type::Dynamic)?;
            self.leave_if_left_out(id, object, done, s)?;
            let method = self.emit(Op::Member(reset_of(name)), &[object], Type::Dynamic, s)?;
            self.emit(Op::CallDyn, &[method], Type::Dynamic, s)?;
            self.leave_with_nothing(done, s)?;
            self.enter(done)?;
            return Ok(given);
        } else {
            self.forget(function, s)?;
        }
        self.emit(Op::Null, &[], Type::Null, s)
    }
}
