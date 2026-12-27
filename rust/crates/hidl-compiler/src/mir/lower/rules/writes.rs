//! The writes of a function to what has a rule. A mistake is noted there and told where the function ends or waits.
use super::*;

/// The functions of a list or a map that change how long it is.
const CHANGES: [&str; 5] = ["push", "insert", "remove", "pop", "clear"];

/// What is noted for the end of a function.
impl Body<'_, '_, '_> {
    /// Looks through what a function does for writes to something with a rule, and makes room for a note on each.
    pub(in crate::mir::lower) fn begin_checks(&mut self, function: Option<NodeId>, nodes: &[NodeId], s: Span) -> Result<()> {
        self.checks.result = function.and_then(|function| self.cx.res.limits((self.index, function))).filter(|_| !self.cx.is_published());
        if self.cx.rules.names.is_empty() && self.cx.rules.variables.is_empty() {
            return Ok(());
        }
        let ast = &self.file.ast;
        let (mut paths, mut variables) = (BTreeSet::new(), BTreeSet::new());
        let mut todo = nodes.to_vec();
        while let Some(id) = todo.pop() {
            let node = &ast.nodes[id];
            let set = match node.kind {
                // Each has its own end.
                N::Function | N::Lambda | N::Class => continue,
                N::Assignment => node.children.first().copied(),
                N::Call => self.changed_list(id),
                _ => None,
            };
            if let Some(set) = set {
                for (path, _, name) in self.fields_in(set) {
                    if self.cx.rules.names.contains(name) {
                        paths.insert(path);
                    }
                }
                variables.extend(self.variable_in(set));
            }
            todo.extend(&node.children);
        }
        let all = Rc::clone(&self.cx.rules.all);
        let named = |rule: &Rule| rule.variables.iter().any(|slot| variables.contains(slot));
        let is_written = |ruled: &Ruled| matches!(ruled.of, Of::Variable(own) if variables.contains(&own) || ruled.rules.iter().any(named));
        let written: Vec<usize> = all.iter().enumerate().filter(|(_, ruled)| is_written(ruled)).map(|(at, _)| at).collect();
        if paths.is_empty() && written.is_empty() {
            return Ok(());
        }
        let mut last = BTreeSet::new();
        nodes.iter().rev().fold(BTreeSet::new(), |later, &id| self.find_last(id, later, &mut last));
        self.checks.last = last;
        let nothing = self.emit(Op::Null, &[], Type::Null, s)?;
        let nothing = self.coerce(nothing, Type::Dynamic, s)?;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let here = self.here()?;
        for path in paths {
            let (object, line) = (self.builder.var(Type::Dynamic), self.builder.var(Type::Int));
            self.builder.write(here, object, nothing)?;
            self.builder.write(here, line, zero)?;
            self.checks.notes.insert(path, Note { object, line, is_usual: false });
        }
        for at in written {
            let line = self.builder.var(Type::Int);
            self.builder.write(here, line, zero)?;
            self.checks.variables.insert(at, line);
        }
        Ok(())
    }

    /// The objects with rules that an assignment or a call changes, as they are spelled, and where it says so.
    fn sets(&self, id: NodeId) -> Option<(NodeId, Vec<String>)> {
        let node = &self.file.ast.nodes[id];
        let set = match node.kind {
            N::Assignment => *node.children.first()?,
            N::Call => self.changed_list(id)?,
            _ => return None,
        };
        let paths = self.fields_in(set).into_iter().filter(|(_, _, name)| self.cx.rules.names.contains(*name));
        Some((set, paths.map(|(path, _, _)| path).collect()))
    }

    /// Finds the writes behind which it isn't certain that one more to the same object follows. `later` are the objects that
    /// something behind this node writes to for certain, before the function ends, waits or begins a `try`, and what this gives
    /// are those from this node on. It only says where an object is looked at first, and never whether.
    fn find_last(&self, id: NodeId, mut later: BTreeSet<String>, last: &mut BTreeSet<(NodeId, String)>) -> BTreeSet<String> {
        let ast = &self.file.ast;
        let node = &ast.nodes[id];
        let operator = node.operator.and_then(|op| op.text(self.file.source));
        match (node.kind, operator) {
            (N::Function | N::Lambda | N::Class, _) => return later,
            // What stands behind it may not run, or not before the function ends or waits.
            (N::Return | N::Throw | N::Break | N::Continue | N::For | N::While | N::Try, _) | (_, Some("await")) => {
                for &child in &node.children {
                    self.find_last(child, BTreeSet::new(), last);
                }
                return BTreeSet::new();
            }
            // Only one of them runs, or some of it.
            (N::If | N::Conditional | N::Switch, _) | (N::Binary, Some("&&" | "||" | "??")) => {
                let from = node.children.iter().map(|&child| self.find_last(child, later.clone(), last)).collect::<Vec<_>>();
                later.retain(|path| from.iter().all(|from| from.contains(path)));
                return later;
            }
            _ => {}
        }
        // In front of this the name means another object.
        let named = match node.kind {
            N::Let | N::Var => node.name.and_then(|name| name.text(self.file.source)).map(str::to_owned),
            N::Assignment => node.children.first().map(|&set| self.path_of(set)),
            _ => None,
        };
        if let Some(named) = named {
            let is_in = |path: &String| path.strip_prefix(&*named).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'));
            later.retain(|path| !is_in(path));
        }
        if let Some((set, paths)) = self.sets(id) {
            for path in paths {
                if later.insert(path.clone()) {
                    last.insert((set, path));
                }
            }
        }
        node.children.iter().rev().fold(later, |later, &child| self.find_last(child, later, last))
    }

    /// The list or the map that a call changes, as in `items.push(rope)`.
    fn changed_list(&self, call: NodeId) -> Option<NodeId> {
        let ast = &self.file.ast;
        let callee = &ast.nodes[*ast.nodes[call].children.first()?];
        let name = callee.name.filter(|_| callee.kind == N::Member)?.text(self.file.source)?;
        CHANGES.contains(&name).then(|| callee.children[0])
    }

    fn path_of(&self, id: NodeId) -> String {
        let text = self.file.ast.nodes[id].span.text(self.file.source).unwrap_or_default();
        text.split_whitespace().collect()
    }

    /// The fields on the way to what stands there, from the last one to the first. In `this.shop.items[2]` that is `items` of
    /// `this.shop` and then `shop` of `this`. A bare name has no node for its object.
    fn fields_in(&self, id: NodeId) -> Vec<(String, Option<NodeId>, &str)> {
        let ast = &self.file.ast;
        let (mut found, mut at) = (vec![], id);
        loop {
            let node = &ast.nodes[at];
            if let Some(&slot) = self.cx.refs.get(&(self.index, at)) {
                let name = node.name.unwrap_or(node.span).text(self.file.source);
                found.extend(name.filter(|_| self.cx.class_member(slot).is_some()).map(|name| ("this".into(), None, name)));
                return found;
            }
            match node.kind {
                N::Member => {
                    let of = node.children[0];
                    let name = node.name.and_then(|name| name.text(self.file.source));
                    found.extend(name.map(|name| (self.path_of(of), Some(of), name)));
                    at = of;
                }
                N::Index | N::Group => at = node.children[0],
                _ => return found,
            }
        }
    }

    /// The variable of a file that stands there, or whose part.
    fn variable_in(&self, id: NodeId) -> Option<Slot> {
        let mut at = id;
        loop {
            if let Some(&slot) = self.cx.refs.get(&(self.index, at)) {
                return Some(slot).filter(|slot| self.cx.is_variable(*slot));
            }
            let node = &self.file.ast.nodes[at];
            at = *node.children.first().filter(|_| matches!(node.kind, N::Member | N::Index | N::Group))?;
        }
    }

    /// Runs `write` for what stands at `lhs`, and afterwards looks at what it is a part of.
    pub(in crate::mir::lower) fn writing(&mut self, lhs: NodeId, write: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        if self.checks.notes.is_empty() && self.checks.variables.is_empty() {
            return write(self);
        }
        let ast = &self.file.ast;
        let is_named = self.cx.refs.contains_key(&(self.index, lhs));
        let path = match ast.nodes[lhs].kind {
            N::Member if !is_named => self.path_of(ast.nodes[lhs].children[0]),
            _ => "this".into(),
        };
        let around = (self.checks.path.replace(path), self.checks.writes.replace(lhs));
        write(self)?;
        self.checks.path = around.0;
        if matches!(ast.nodes[lhs].kind, N::Member | N::Index) && !is_named {
            self.touched(ast.nodes[lhs].children[0])?;
        }
        self.checks.writes = around.1;
        Ok(())
    }

    /// Looks at what a chain of calls changed, `this.items.push(rope).length`.
    pub(in crate::mir::lower) fn after_calls(&mut self, id: NodeId) -> Result<()> {
        if self.checks.notes.is_empty() && self.checks.variables.is_empty() {
            return Ok(());
        }
        let ast = &self.file.ast;
        let mut at = id;
        while matches!(ast.nodes[at].kind, N::Call | N::Member | N::Index | N::Slice) {
            if let Some(list) = self.changed_list(at).filter(|_| ast.nodes[at].kind == N::Call) {
                let around = self.checks.writes.replace(list);
                self.touched(list)?;
                self.checks.writes = around;
            }
            at = ast.nodes[at].children[0];
        }
        Ok(())
    }

    /// Something in the value that stands there is another one now.
    fn touched(&mut self, id: NodeId) -> Result<()> {
        if self.current.is_none() {
            return Ok(());
        }
        let s = self.file.ast.nodes[id].span;
        let fields: Vec<_> = self.fields_in(id).into_iter().map(|(path, of, name)| (path, of, name.to_owned())).collect();
        for (path, of, name) in fields {
            if !self.cx.rules.names.contains(&name) {
                continue;
            }
            let object = match of {
                None => self.this_value(s)?,
                Some(of) if self.only_names(of) => self.expr(of, None)?,
                // Whatever gives it isn't called again for this.
                Some(_) => continue,
            };
            let around = self.checks.path.replace(path);
            self.wrote(object, &name, None, s)?;
            self.checks.path = around;
        }
        match self.variable_in(id) {
            Some(slot) => self.wrote_variable(slot, None, s),
            None => Ok(()),
        }
    }

    fn only_names(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        node.kind == N::Name || matches!(node.kind, N::Member | N::Group) && self.only_names(node.children[0])
    }

    /// Whether what is known to be `ty` could have these rules.
    fn may_have(&self, ty: Type, of: Of) -> bool {
        match (ty, of) {
            (Type::Class(class), Of::Class(own)) => self.cx.module.is_a(class, own) || self.cx.module.is_a(own, class),
            (Type::Dynamic, Of::Class(_) | Of::Component(_)) => true,
            _ => false,
        }
    }

    /// A field of `object` has got this value. Without one something in it has changed, such as the length of a list.
    pub(in crate::mir::lower) fn wrote(&mut self, object: Value, name: &str, value: Option<Value>, s: Span) -> Result<()> {
        if !self.cx.rules.names.contains(name) {
            return Ok(());
        }
        let Some(path) = self.checks.path.clone().filter(|path| self.checks.notes.contains_key(path)) else { return Ok(()) };
        let of = self.builder.ty(object)?;
        // A write by name puts the value into a box, and it is compared without that.
        let value = value.map(|value| self.unboxed(value));
        let all = Rc::clone(&self.cx.rules.all);
        let (mut always, mut quick) = (false, vec![]);
        for ruled in all.iter().filter(|ruled| self.may_have(of, ruled.of)) {
            always |= ruled.invariants.iter().any(|rule| rule.names.iter().any(|own| own == name));
            for rule in &ruled.rules {
                let is_named = rule.names.iter().any(|own| own == name);
                let is_own = rule.name == name && value.is_some();
                if !is_own && !is_named {
                    continue;
                }
                // Every other use of the name is one that only the function of the type works out.
                let is_end = rule.names.iter().filter(|own| *own == name).count()
                    == rule.ends.iter().filter(|end| matches!(end, End::Field(own) if own == name)).count();
                match value {
                    Some(value) if self.at_hand(rule) && is_end => quick.push((rule, is_own, value)),
                    _ => always = true,
                }
            }
        }
        if always {
            let at = self.cx.direct(of).filter(|&at| self.cx.is_always_fine_to_ask(at)).zip(self.checks.writes);
            return match at {
                // The write that follows is looked at.
                Some((_, set)) if !self.checks.last.contains(&(set, path.clone())) => self.note(&path, object, false, s),
                Some((at, _)) => self.look_now(&path, object, at, s),
                None => self.note(&path, object, true, s),
            };
        }
        if quick.is_empty() {
            return Ok(());
        }
        let [miss, after] = std::array::from_fn(|_| self.builder.block());
        for (rule, is_own, value) in quick {
            let next = self.builder.block();
            let mut ends = [None; 2];
            let value = if is_own {
                let ty = self.builder.ty(value)?;
                for (kept, end) in ends.iter_mut().zip(&rule.ends) {
                    *kept = match end {
                        End::Known(amount) => Some(self.amount(*amount, Some(ty), s)?),
                        End::Field(other) => Some(self.field_or(object, other, next, s)?),
                        End::Variable(slot) => Some(self.read(*slot, s)?),
                        End::Open | End::Worked => None,
                    };
                }
                value
            } else {
                for (kept, end) in ends.iter_mut().zip(&rule.ends) {
                    *kept = matches!(end, End::Field(own) if own == name).then_some(value);
                }
                self.field_or(object, &rule.name, next, s)?
            };
            self.compare(value, ends, rule.takes_last, next, s)?;
            self.jump(miss, &[], s)?;
            self.enter(next)?;
        }
        self.jump(after, &[], s)?;
        self.enter(miss)?;
        self.note(&path, object, false, s)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    fn unboxed(&self, mut value: Value) -> Value {
        while let Some((Op::Box, from)) = self.builder.made(value) {
            value = from[0];
        }
        value
    }

    /// Whether a write can compare with both ends itself.
    fn at_hand(&self, rule: &Rule) -> bool {
        rule.ends.iter().all(|end| match end {
            End::Open | End::Known(_) | End::Field(_) => true,
            End::Variable(slot) => self.cx.globals.contains_key(slot),
            End::Worked => false,
        })
    }

    /// A field of something that may be of another type with the same names. Without it there is nothing to compare, and it
    /// goes on in `next`.
    fn field_or(&mut self, object: Value, name: &str, next: Block, s: Span) -> Result<Value> {
        if self.builder.ty(object)? == Type::Dynamic {
            let there = self.builder.block();
            let has = self.emit(Op::Has(name.into()), &[object], Type::Bool, s)?;
            self.branch(has, there, next, s)?;
            self.enter(there)?;
        }
        self.field_of(object, name, s)
    }

    /// Keeps that an object has to be looked at once the function ends. If the script means another one by now, the one from
    /// before is looked at right away.
    fn note(&mut self, path: &str, object: Value, is_usual: bool, s: Span) -> Result<()> {
        let note = self.checks.notes.get_mut(path).ok_or("missing room for a note")?;
        note.is_usual |= is_usual;
        let Note { object: kept, line, is_usual } = *note;
        let object = self.coerce(object, Type::Dynamic, s)?;
        let was = self.builder.read(self.here()?, line)?;
        if path != "this" && self.builder.op(was) != Some(&Op::Int(0)) {
            let [asks, looks, goes] = std::array::from_fn(|_| self.builder.block());
            let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
            let is_first = self.binary("==", was, zero, s)?;
            self.branch(is_first, goes, asks, s)?;
            self.enter(asks)?;
            if !is_usual {
                self.rare(s)?;
            }
            let before = self.builder.read(self.here()?, kept)?;
            let is_same = self.emit(Op::Same, &[before, object], Type::Bool, s)?;
            self.branch(is_same, goes, looks, s)?;
            self.enter(looks)?;
            self.look(before, was, s)?;
            self.jump(goes, &[], s)?;
            self.enter(goes)?;
        }
        let number = self.line_of(s)?;
        let here = self.here()?;
        self.builder.write(here, kept, object)?;
        self.builder.write(here, line, number)
    }

    /// Looks at an object right behind a write to it, where its type says which rules it has. If something is wrong it is noted
    /// like any other write, as something that the function does later may still put it right.
    fn look_now(&mut self, path: &str, object: Value, at: usize, s: Span) -> Result<()> {
        let is_fine = self.asks_if_it_fits(at, object, s)?;
        let [miss, fits, after] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_fine, fits, miss, s)?;
        self.enter(miss)?;
        self.note(path, object, false, s)?;
        self.jump(after, &[], s)?;
        self.enter(fits)?;
        self.forget_note(path, object, s)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    /// An object is fine, so what was noted about it is over. A note about another one stays.
    fn forget_note(&mut self, path: &str, object: Value, s: Span) -> Result<()> {
        let Note { object: kept, line, is_usual } = *self.checks.notes.get(path).ok_or("missing room for a note")?;
        let was = self.builder.read(self.here()?, line)?;
        if self.builder.op(was) == Some(&Op::Int(0)) {
            return Ok(());
        }
        let [noted, over, after] = std::array::from_fn(|_| self.builder.block());
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let is_none = self.binary("==", was, zero, s)?;
        self.branch(is_none, after, noted, s)?;
        self.enter(noted)?;
        if !is_usual {
            self.rare(s)?;
        }
        if path == "this" {
            self.jump(over, &[], s)?;
        } else {
            let before = self.builder.read(self.here()?, kept)?;
            let object = self.coerce(object, Type::Dynamic, s)?;
            let is_same = self.emit(Op::Same, &[before, object], Type::Bool, s)?;
            self.branch(is_same, over, after, s)?;
        }
        self.enter(over)?;
        let here = self.here()?;
        self.builder.write(here, line, zero)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    fn line_of(&mut self, s: Span) -> Result<Value> {
        let source = self.file.source;
        let ends = self.cx.rules.lines.entry(self.index).or_insert_with(|| source.match_indices('\n').map(|(at, _)| at).collect());
        let line = 1 + ends.partition_point(|&end| end < s.start);
        self.emit(Op::Int(line as i64), &[], Type::Int, s)
    }

    /// Looks at an object that was written to in this line.
    fn look(&mut self, object: Value, line: Value, s: Span) -> Result<()> {
        let look = self.cx.looks();
        let look = self.emit(Op::Function(look), &[], Type::Func(look), s)?;
        let said = self.emit(Op::Call, &[look, object], Type::Dynamic, s)?;
        self.insist(said, Some(line), s)
    }

    /// A variable of a file has got this value, or something in it has changed.
    pub(in crate::mir::lower) fn wrote_variable(&mut self, slot: Slot, value: Option<Value>, s: Span) -> Result<()> {
        let all = Rc::clone(&self.cx.rules.all);
        for (at, line) in self.checks.variables.clone() {
            let (ruled, rule) = (&all[at], &all[at].rules[0]);
            let is_own = ruled.of == Of::Variable(slot);
            if !is_own && !rule.variables.contains(&slot) {
                continue;
            }
            let number = self.line_of(s)?;
            let Some(value) = value.filter(|_| is_own && self.at_hand(rule)) else {
                let here = self.here()?;
                self.builder.write(here, line, number)?;
                continue;
            };
            let ty = self.builder.ty(value)?;
            let mut ends = [None; 2];
            for (kept, end) in ends.iter_mut().zip(&rule.ends) {
                *kept = match end {
                    End::Known(amount) => Some(self.amount(*amount, Some(ty), s)?),
                    End::Variable(slot) => Some(self.read(*slot, s)?),
                    _ => None,
                };
            }
            let after = self.builder.block();
            self.compare(value, ends, rule.takes_last, after, s)?;
            let here = self.here()?;
            self.builder.write(here, line, number)?;
            self.jump(after, &[], s)?;
            self.enter(after)?;
        }
        Ok(())
    }

    /// Looks at everything that was noted, before the function ends or waits.
    pub(in crate::mir::lower) fn settle_notes(&mut self, s: Span) -> Result<()> {
        for noted in self.noted()? {
            self.settle_note(noted, s)?;
        }
        Ok(())
    }

    /// The same where the function waits. It still has what was noted before a `try` around that.
    pub(in crate::mir::lower) fn before_waiting(&mut self, s: Span) -> Result<()> {
        self.settle_notes(s)?;
        for noted in self.checks.outside.concat() {
            self.settle_note(noted, s)?;
        }
        Ok(())
    }

    /// What is noted here and may be wrong.
    fn noted(&mut self) -> Result<Vec<Noted>> {
        let notes = self.checks.notes.iter().map(|(path, note)| (Some((note.object, path == "this")), 0, note.line, note.is_usual));
        let is_usual = |at: usize| !self.at_hand(&self.cx.rules.all[at].rules[0]);
        let variables = self.checks.variables.iter().map(|(&at, &line)| (None, at, line, is_usual(at)));
        let all: Vec<_> = notes.chain(variables).collect();
        let here = self.here()?;
        let mut noted = vec![];
        for (object, variable, line, is_usual) in all {
            let was = self.builder.read(here, line)?;
            if self.builder.op(was) == Some(&Op::Int(0)) {
                continue;
            }
            let is_this = object.is_some_and(|(_, is_this)| is_this);
            let object = match object {
                Some((object, _)) => Some((object, self.builder.read(here, object)?)),
                None => None,
            };
            noted.push(Noted { object, is_this, variable, line: (line, was), is_usual });
        }
        Ok(noted)
    }

    /// Looks at one of them, if its line says that something may be wrong. Nothing is noted there afterwards.
    fn settle_note(&mut self, noted: Noted, s: Span) -> Result<()> {
        let (line, was) = noted.line;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let is_fine = self.binary("==", was, zero, s)?;
        let [looks, after] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_fine, after, looks, s)?;
        self.enter(looks)?;
        if !noted.is_usual {
            self.rare(s)?;
        }
        // Of its own object a function knows which rules it has.
        let own = self.this_type().filter(|_| noted.is_this).and_then(|ty| self.cx.direct(ty));
        if let Some(at) = own {
            let this = self.this_value(s)?;
            self.insist_that_it_fits(at, this, Some(was), s)?;
        } else {
            let said = self.asked_about(&noted, s)?;
            self.insist(said, Some(was), s)?;
        }
        self.jump(after, &[], s)?;
        self.enter(after)?;
        let here = self.here()?;
        self.builder.write(here, line, zero)
    }

    /// The sentence about what was noted, or null if nothing is wrong with it.
    fn asked_about(&mut self, noted: &Noted, s: Span) -> Result<Value> {
        match noted.object {
            Some((_, object)) => {
                let look = self.cx.looks();
                let look = self.emit(Op::Function(look), &[], Type::Func(look), s)?;
                self.emit(Op::Call, &[look, object], Type::Dynamic, s)
            }
            None => {
                let all = Rc::clone(&self.cx.rules.all);
                self.ask(&all[noted.variable], None, s)
            }
        }
    }

    /// Forgets what is noted in front of a `try` and is fine by now. A mistake in it that its `catch` took is then no mistake of
    /// an earlier line. The `catch` knows what was noted before it began, so this has to come first.
    pub(in crate::mir::lower) fn before_try(&mut self, s: Span) -> Result<()> {
        self.noted()?.iter().try_for_each(|noted| self.tidy(noted, s))
    }

    fn tidy(&mut self, noted: &Noted, s: Span) -> Result<()> {
        let (line, was) = noted.line;
        let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
        let is_none = self.binary("==", was, zero, s)?;
        let [looks, fine, after] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_none, after, looks, s)?;
        self.enter(looks)?;
        if !noted.is_usual {
            self.rare(s)?;
        }
        let said = self.asked_about(noted, s)?;
        let is_fine = self.emit(Op::IsNull, &[said], Type::Bool, s)?;
        self.branch(is_fine, fine, after, s)?;
        self.enter(fine)?;
        self.builder.write(fine, line, zero)?;
        self.jump(after, &[], s)?;
        self.enter(after)
    }

    /// Begins a `try`. What is noted in it is looked at before it ends, so that its `catch` gets the mistake.
    pub(in crate::mir::lower) fn enter_try(&mut self, s: Span) -> Result<()> {
        let noted = self.noted()?;
        if !noted.is_empty() {
            let zero = self.emit(Op::Int(0), &[], Type::Int, s)?;
            let here = self.here()?;
            for noted in &noted {
                self.builder.write(here, noted.line.0, zero)?;
            }
        }
        self.checks.outside.push(noted);
        Ok(())
    }

    /// Ends the `try` with this number, the innermost one that hasn't ended. What was noted before it is noted again.
    pub(in crate::mir::lower) fn leave_try(&mut self, at: usize, s: Span) -> Result<()> {
        self.settle_notes(s)?;
        let here = self.here()?;
        for noted in self.checks.outside.get(at).ok_or("malformed try")?.clone() {
            for (var, value) in noted.object.into_iter().chain([noted.line]) {
                self.builder.write(here, var, value)?;
            }
        }
        self.emit(Op::TryLeave, &[], Type::Unit, s).map(drop)
    }

    /// What a function does with its result and with what it noted before it gives the result back.
    pub(in crate::mir::lower) fn before_leaving(&mut self, value: Option<Value>, s: Span) -> Result<()> {
        let result = self.checks.result.zip(value);
        if result.is_none() && self.checks.ensures.is_empty() && self.checks.notes.is_empty() && self.checks.variables.is_empty() {
            return Ok(());
        }
        // A `try` around the `return` has done its part, and it doesn't get a mistake in the result.
        for at in (0..self.tries.len()).rev() {
            self.leave_try(at, s)?;
        }
        if let Some((limits, value)) = result {
            self.check_result(self.cx.res.frames[self.id.0 as usize].owner, limits, value, s)?;
        }
        self.keeps_its_word(value, s)?;
        self.settle_notes(s)
    }
}
