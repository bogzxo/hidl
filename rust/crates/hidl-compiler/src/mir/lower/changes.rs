//! `on change health(old) { }`, what a script does right after one of its variables got another value.
//!
//! An object keeps each hook in a hidden field, and beside it a function that all assignments call. That one sees to it that
//! the hook of a class below runs first and that none runs within itself. Which variables have a hook is known here, so an
//! assignment to any other one does nothing more than before.
use super::remembering::Kept;
use super::*;

/// A node by its file.
type Place = (usize, NodeId);

pub(super) struct Hook {
    class: Place,
    node: NodeId,
    /// The variable.
    of: String,
}

/// The field that keeps the function that an assignment to `name` calls with the value from before.
fn calls_of(name: &str) -> String {
    format!("{}{name}", crate::bytecode::CHANGE)
}

/// The field that says that a hook for `name` runs just now.
fn runs_of(name: &str) -> String {
    format!("$hidl.changing.{name}")
}

/// What a hook is called where a function has a name.
pub(super) fn spelled(file: &File<'_>, function: NodeId) -> Option<String> {
    let name = file.ast.nodes[file.ast.on_change(function)?].name?;
    Some(format!("on change {}", name.text(file.source)?))
}

impl Context<'_, '_> {
    /// Finds the hooks of the program.
    pub(super) fn find_hooks(&mut self) {
        for (index, file) in self.res.files.iter().enumerate() {
            for (class, node) in file.ast.nodes.iter().enumerate().filter(|(_, node)| node.kind == N::Class) {
                for &member in &node.children {
                    let name = file.ast.on_change(member).and_then(|name| file.ast.nodes[name].name);
                    if let Some(of) = name.and_then(|name| name.text(file.source)) {
                        self.hooks.push(Hook { class: (index, class), node: member, of: of.to_owned() });
                    }
                }
            }
        }
    }

    /// The hidden fields that a class has for them. One that it builds on may have the same already.
    pub(super) fn hooked_by(&self, class: Place) -> Vec<(String, Type)> {
        let below = crate::bases::chain(&self.res.files, class);
        let own = self.hooks.iter().filter(|hook| hook.class == class);
        let new = own.filter(|own| !self.hooks.iter().any(|hook| hook.of == own.of && below.contains(&hook.class)));
        new.map(|hook| (runs_of(&hook.of), Type::Dynamic)).collect()
    }

    /// The type of the variable that the hook at `place` belongs to, as its object keeps it.
    pub(super) fn changes(&self, (index, hook): Place) -> Option<Type> {
        let hook = self.hooks.iter().find(|one| one.class.0 == index && one.node == hook)?;
        self.class_field_slot(*self.class_ids.get(&hook.class)?, &hook.of).map(|(_, ty)| ty)
    }

    /// Whether an object that gets a value may have a hook for it. The one that comes in may be of a class above.
    fn may_have_hook(&self, receiver: Type, name: &str) -> bool {
        self.hooks.iter().filter(|hook| hook.of == name).any(|hook| match (receiver, self.class_ids.get(&hook.class)) {
            (Type::Class(class), Some(&with)) => self.module.is_a(class, with) || self.module.is_a(with, class),
            _ => true,
        })
    }

    /// Whether a function could wait: with an `await` of its own, or in one that it calls. Of a member only the name is known
    /// here, and of what a variable holds nothing, so both may.
    fn may_wait(&self, (index, function): Place, seen: &mut BTreeSet<Place>) -> bool {
        if !seen.insert((index, function)) {
            return false;
        }
        let file = &self.res.files[index];
        let mut todo = file.ast.nodes[function].children.to_vec();
        while let Some(id) = todo.pop() {
            let node = &file.ast.nodes[id];
            match node.kind {
                // What is in there waits when it is called, and not here.
                N::Lambda | N::Function => continue,
                N::Unary if node.operator.and_then(|op| op.text(file.source)) == Some("await") => return true,
                N::Call if self.call_may_wait((index, node.children[0]), seen) => return true,
                _ => {}
            }
            todo.extend(&node.children);
        }
        false
    }

    fn call_may_wait(&self, (index, callee): Place, seen: &mut BTreeSet<Place>) -> bool {
        let file = &self.res.files[index];
        let mut called = |(index, node): Place| {
            let file = &self.res.files[index];
            let gives_task = |node: &hidl_syntax::Node| {
                matches!(node.operator.and_then(|word| word.text(file.source)), Some("async" | "thread"))
            };
            match &file.ast.nodes[node] {
                node if gives_task(node) => false,
                function if function.kind == N::Function => self.may_wait((index, node), seen),
                node => holds(node.kind),
            }
        };
        if let Some(&slot) = self.refs.get(&(index, callee)) {
            let binding = self.res.binding(slot);
            return called((binding.site.file, binding.node));
        }
        let callee = &file.ast.nodes[callee];
        match callee.kind {
            N::Member if callee.span.text(file.source).is_some_and(crate::library::waits) => return true,
            N::Member => {}
            // One of the language or of the engine, which never wait themselves.
            N::Name => return false,
            _ => return true,
        }
        let name = callee.name.and_then(|name| name.text(file.source)).unwrap_or_default();
        self.declared_as(name).iter().any(|&place| called(place))
    }

    /// Everything in the program that is declared with this name.
    fn declared_as(&self, name: &str) -> &[Place] {
        let names = self.declared.get_or_init(|| {
            let mut names = BTreeMap::<&str, Vec<Place>>::new();
            for (index, file) in self.res.files.iter().enumerate() {
                for (id, node) in file.ast.nodes.iter().enumerate() {
                    if (matches!(node.kind, N::Function | N::Class) || holds(node.kind))
                        && let Some(name) = node.name.and_then(|name| name.text(file.source))
                    {
                        names.entry(name).or_default().push((index, id));
                    }
                }
            }
            names
        });
        names.get(name).map_or(&[], Vec::as_slice)
    }

    /// What a name or a member stands for. Of a member only the name is known here, so it can be all that have it.
    fn meant_by(&self, (index, id): Place) -> Vec<Place> {
        if let Some(&slot) = self.refs.get(&(index, id)) {
            let binding = self.res.binding(slot);
            return vec![(binding.site.file, binding.node)];
        }
        let file = &self.res.files[index];
        let node = &file.ast.nodes[id];
        self.declared_as(node.name.unwrap_or(node.span).text(file.source).unwrap_or_default()).to_vec()
    }

    fn kind_at(&self, (index, id): Place) -> N {
        self.res.files[index].ast.nodes[id].kind
    }

    /// Whether something that the function or the class at this place does could give a variable with this name a value. What
    /// can't be known here could.
    fn may_set(&self, (index, node): Place, of: &str, seen: &mut BTreeSet<Place>) -> bool {
        if !seen.insert((index, node)) {
            return false;
        }
        let file = &self.res.files[index];
        let root = &file.ast.nodes[node];
        let is_class = root.kind == N::Class;
        if is_class && crate::bases::chain(&self.res.files, (index, node)).into_iter().any(|below| self.may_set(below, of, seen)) {
            return true;
        }
        // Making an object works out its variables. Its functions do something only when somebody calls them.
        let is_done = |child: &NodeId| !is_class || file.ast.nodes[*child].kind != N::Function;
        let mut todo: Vec<_> = root.children.iter().copied().filter(is_done).collect();
        while let Some(id) = todo.pop() {
            let node = &file.ast.nodes[id];
            todo.extend(&node.children);
            let reaches = match node.kind {
                N::Assignment => self.sets((index, node.children[0]), of, seen),
                N::Name | N::Member => self.meant_by((index, id)).into_iter().any(|place| !holds(self.kind_at(place)) && self.may_set(place, of, seen)),
                N::Call => self.calls_what_is_held((index, id)),
                _ => false,
            };
            if reaches {
                return true;
            }
        }
        false
    }

    /// Whether an assignment to this may give the variable a value, in itself or in a hook that it runs. `this.at.x = 1` gives
    /// `at` another value too.
    fn sets(&self, (index, target): Place, of: &str, seen: &mut BTreeSet<Place>) -> bool {
        let file = &self.res.files[index];
        let mut todo = vec![target];
        while let Some(id) = todo.pop() {
            let node = &file.ast.nodes[id];
            todo.extend(&node.children);
            if !matches!(node.kind, N::Name | N::Member) {
                continue;
            }
            let name = node.name.unwrap_or(node.span).text(file.source);
            let runs = |hook: &Hook, seen: &mut BTreeSet<Place>| Some(&*hook.of) == name && self.may_set((hook.class.0, hook.node), of, seen);
            if name == Some(of) || self.hooks.iter().any(|hook| runs(hook, seen)) {
                return true;
            }
        }
        false
    }

    /// Whether a call is one of a function that a variable holds, itself or by way of a list, as in `items.map(this.shown)`.
    fn calls_what_is_held(&self, (index, call): Place) -> bool {
        let file = &self.res.files[index];
        let is_held = |id: NodeId| self.meant_by((index, id)).into_iter().any(|place| holds(self.kind_at(place)));
        let Some((&callee, given)) = file.ast.nodes[call].children.split_first() else { return true };
        let node = &file.ast.nodes[callee];
        match node.kind {
            N::Name => is_held(callee),
            N::Member => {
                let (id, of) = (node.children[0], &file.ast.nodes[node.children[0]]);
                // `math.max` is a function of the library, whatever else is called `max`.
                let is_module = of.kind == N::Name && of.span.text(file.source).is_some_and(|name| crate::STD_MODULES.contains(&name));
                let is_library = is_module && self.meant_by((index, id)).is_empty();
                let name = node.name.and_then(|name| name.text(file.source)).unwrap_or_default();
                let is_given = |&argument: &NodeId| {
                    let value = file.ast.nodes[argument].children.last().filter(|_| file.ast.nodes[argument].kind == N::Argument);
                    let id = value.copied().unwrap_or(argument);
                    matches!(file.ast.nodes[id].kind, N::Name | N::Member) && is_held(id)
                };
                !is_library && is_held(callee) || CALL_WHAT_THEY_GET.contains(&name) && given.iter().any(is_given)
            }
            _ => true,
        }
    }
}

/// The functions of a list that call what they are given.
const CALL_WHAT_THEY_GET: [&str; 8] = ["map", "filter", "find", "any", "all", "sort_by", "min_by", "max_by"];

/// Whether what is declared like this has a value, which may be a function that nobody knows here.
fn holds(kind: N) -> bool {
    matches!(kind, N::Let | N::Var | N::Const | N::Field | N::Parameter | N::Event)
}

impl Body<'_, '_, '_> {
    /// Sets a field of something that is no object of a known class, and runs the hook for it if it has one.
    pub(super) fn put_field(&mut self, receiver: Value, name: &str, value: Value, s: Span) -> Result<()> {
        self.put_and_tell(receiver, name, value, s)?;
        self.wrote(receiver, name, Some(value), s)
    }

    fn put_and_tell(&mut self, receiver: Value, name: &str, value: Value, s: Span) -> Result<()> {
        if !self.cx.may_have_hook(Type::Dynamic, name) {
            return self.put_case_field(receiver, name.into(), value, s);
        }
        let [hooked, plain, after] = std::array::from_fn(|_| self.builder.block());
        let has = self.emit(Op::Has(calls_of(name)), &[receiver], Type::Bool, s)?;
        self.branch(has, hooked, plain, s)?;
        self.enter(plain)?;
        self.put_case_field(receiver, name.into(), value, s)?;
        self.jump(after, &[], s)?;
        self.enter(hooked)?;
        let before = self.emit(Op::Member(name.into()), &[receiver], Type::Dynamic, s)?;
        self.put_case_field(receiver, name.into(), value, s)?;
        // The object may keep it as another type than it came in.
        let now = self.emit(Op::Member(name.into()), &[receiver], Type::Dynamic, s)?;
        self.goes_on_if_other(before, now, after, s)?;
        self.tell(receiver, name, before, s)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    /// Sets the field at `slot` of an object of a known class, and runs the hook for it if it has one.
    pub(super) fn store_field(&mut self, receiver: Value, name: &str, at: (u16, Type), value: Value, s: Span) -> Result<()> {
        self.store_and_tell(receiver, name, at, value, s)?;
        self.wrote(receiver, name, Some(value), s)
    }

    fn store_and_tell(&mut self, receiver: Value, name: &str, (slot, ty): (u16, Type), value: Value, s: Span) -> Result<()> {
        let of = self.builder.ty(receiver)?;
        let Type::Class(class_id) = of else { return Err("missing class of an object") };
        let before = match self.cx.may_have_hook(of, name) {
            true => Some(self.emit(Op::LoadSlot { class_id, slot }, &[receiver], ty, s)?),
            false => None,
        };
        self.emit(Op::StoreSlot { class_id, slot }, &[receiver, value], Type::Unit, s)?;
        let Some(before) = before else { return Ok(()) };
        let after = self.builder.block();
        self.goes_on_if_other(before, value, after, s)?;
        let receiver = self.coerce(receiver, Type::Dynamic, s)?;
        // One of a class below has none, nor one that lost it in a reload while this waited.
        let hooked = self.builder.block();
        let has = self.emit(Op::Has(calls_of(name)), &[receiver], Type::Bool, s)?;
        self.branch(has, hooked, after, s)?;
        self.enter(hooked)?;
        self.tell(receiver, name, before, s)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    /// Calls what the object keeps for a variable that got another value.
    fn tell(&mut self, receiver: Value, name: &str, before: Value, s: Span) -> Result<()> {
        let method = self.emit(Op::Member(calls_of(name)), &[receiver], Type::Dynamic, s)?;
        let before = self.coerce(before, Type::Dynamic, s)?;
        self.emit(Op::CallDyn, &[method, before], Type::Dynamic, s).map(drop)
    }

    /// Goes to `same` if a variable got the value that it had, and on here if it is another one.
    fn goes_on_if_other(&mut self, before: Value, now: Value, same: Block, s: Span) -> Result<()> {
        let other = self.builder.block();
        let ty = self.builder.ty(before)?;
        if ty != self.builder.ty(now)? || !matches!(ty, Type::Int | Type::F32 | Type::F64 | Type::Bool | Type::Str) {
            let before = self.coerce(before, Type::Dynamic, s)?;
            let now = self.coerce(now, Type::Dynamic, s)?;
            let is_same = self.emit(Op::Same, &[before, now], Type::Bool, s)?;
            self.branch(is_same, same, other, s)?;
            return self.enter(other);
        }
        let is_same = self.binary("==", before, now, s)?;
        if !matches!(ty, Type::F32 | Type::F64) {
            self.branch(is_same, same, other, s)?;
            return self.enter(other);
        }
        // Not a number is no other one than not a number.
        let [differs, was_none] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_same, same, differs, s)?;
        self.enter(differs)?;
        let was_number = self.binary("==", before, before, s)?;
        self.branch(was_number, other, was_none, s)?;
        self.enter(was_none)?;
        let is_number = self.binary("==", now, now, s)?;
        self.branch(is_number, other, same, s)?;
        self.enter(other)
    }

    /// Gives an object the function that an assignment to the variable of the hook at `id` calls. It runs the hooks of the
    /// classes below first. While one runs, another assignment to the same variable runs none.
    pub(super) fn install_change(&mut self, object: Value, hook: NodeId, s: Span) -> Result<String> {
        let class = *self.cx.class_fn_to_id.get(&self.id).ok_or("missing class of a hook")?;
        let of = self.cx.hooks.iter().find(|one| one.node == hook && one.class.0 == self.index);
        let of = of.ok_or("missing variable of a hook")?.of.clone();
        let mut all = vec![];
        let mut may_set = false;
        for class in self.cx.module.line(class) {
            let place = self.cx.class_place(class);
            let of_class = self.cx.hooks.iter().filter(|one| one.of == of && Some(one.class) == place);
            for one in of_class {
                let place = (one.class.0, one.node);
                let takes = !classes::parameters(&self.cx.res.files[place.0], one.node).is_empty();
                let waits = self.cx.may_wait(place, &mut BTreeSet::new());
                may_set |= waits || self.cx.may_set(place, &of, &mut BTreeSet::new());
                all.push((self.cx.base_key(class, &format!("on change {of}")), takes, waits));
            }
        }
        let own = calls_of(&of);
        let mut method = Function::new(own.clone(), Source(self.index as u32), s);
        method.parent = Some(self.id);
        // With the type of the variable it has machine code.
        method.params.push(self.cx.class_field_slot(class, &of).map_or(Type::Dynamic, |(_, ty)| ty));
        method.result = Type::Unit;
        method.captures.push(self.cx.class_cells[&self.id]);
        let id = self.cx.module.functions.push(method.clone());
        let builder = Builder::new(method)?;
        let given = builder.function().blocks[Block(0)].params.clone();
        let mut body = Body::bare(self.cx, self.index, id, builder, Some(Type::Unit));
        body.receiver_cell = given.last().copied();
        if may_set {
            body.run_hooks(&runs_of(&of), given[0], all.into_iter().rev(), s)?;
        } else {
            body.call_hooks(given[0], all.into_iter().rev(), s)?;
        }
        let method = body.builder.finish()?;
        self.cx.module.functions[id] = method;
        self.cx.known.insert(id);
        let methods = &mut self.cx.module.classes[class as usize].methods;
        match methods.iter_mut().find(|(name, _)| *name == own) {
            Some((_, below)) => *below = id,
            None => methods.push((own.clone(), id)),
        }
        let receiver = self.receiver_cell.ok_or("missing class receiver capture")?;
        let method = self.emit(Op::Closure(id), &[receiver], Type::Func(id), s)?;
        self.put_case_field(object, own.clone(), method, s)?;
        Ok(own)
    }

    /// The hooks where none gives the variable another value and none waits. Then nothing has to be noted while they run, and a
    /// mistake in one is the mistake of the assignment as it is.
    fn call_hooks(&mut self, before: Value, hooks: impl Iterator<Item = (String, bool, bool)>, s: Span) -> Result<()> {
        let before = self.coerce(before, Type::Dynamic, s)?;
        let this = self.this_value(s)?;
        let this = self.coerce(this, Type::Dynamic, s)?;
        for (field, takes, _) in hooks {
            let hook = self.emit(Op::Member(field), &[this], Type::Dynamic, s)?;
            let args = if takes { &[hook, before][..] } else { &[hook] };
            self.emit(Op::CallDyn, args, Type::Dynamic, s)?;
        }
        self.ret(None, s)
    }

    /// The hooks by the field that has them, with whether they take the value from before and whether they may wait.
    fn run_hooks(&mut self, runs: &str, before: Value, hooks: impl Iterator<Item = (String, bool, bool)>, s: Span) -> Result<()> {
        let state = Kept::Field(runs.to_owned());
        let before = self.coerce(before, Type::Dynamic, s)?;
        let [free, works, fails, after] = std::array::from_fn(|_| self.builder.block());
        let was = self.recall(&state, s)?;
        let is_free = self.emit(Op::IsNull, &[was], Type::Bool, s)?;
        self.branch(is_free, free, after, s)?;
        self.enter(free)?;
        self.remember(&state, Op::Bool(true), s)?;
        let entered = self.emit(Op::TryEnter, &[], Type::Bool, s)?;
        self.branch(entered, works, fails, s)?;
        self.enter(works)?;
        let this = self.this_value(s)?;
        let this = self.coerce(this, Type::Dynamic, s)?;
        for (field, takes, waits) in hooks {
            let hook = self.emit(Op::Member(field), &[this], Type::Dynamic, s)?;
            let args = if takes { &[hook, before][..] } else { &[hook] };
            if !waits {
                self.emit(Op::CallDyn, args, Type::Dynamic, s)?;
                continue;
            }
            // Whoever assigned goes on once it waits. If it is over by then it was a call as any other, which can fail.
            let task = self.emit(Op::Begin, args, Type::Dynamic, s)?;
            let [over, next] = std::array::from_fn(|_| self.builder.block());
            let is_running = self.emit(Op::Member("running".into()), &[task], Type::Dynamic, s)?;
            let is_running = self.coerce(is_running, Type::Bool, s)?;
            self.branch(is_running, next, over, s)?;
            self.enter(over)?;
            self.emit(Op::Yield, &[task], Type::Dynamic, s)?;
            self.jump(next, &[], s)?;
            self.enter(next)?;
        }
        self.emit(Op::TryLeave, &[], Type::Unit, s)?;
        self.remember(&state, Op::Null, s)?;
        self.jump(after, &[], s)?;
        self.enter(fails)?;
        let error = self.emit(Op::Caught, &[], Type::Dynamic, s)?;
        self.remember(&state, Op::Null, s)?;
        self.throw(error, s)?;
        self.enter(after)?;
        self.ret(None, s)
    }
}
