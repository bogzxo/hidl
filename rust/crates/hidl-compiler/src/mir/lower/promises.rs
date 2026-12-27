//! `requires amount > 0` and `ensures result >= 0`: what a function asks before its body runs and when it is done. A function
//! that replaces the one of another class keeps the rules of that one, since whoever calls it may only know those.
use super::*;
use rules::{GIVEN, OUTSIDE};

type Home = (usize, NodeId);

impl Context<'_, '_> {
    /// The functions with rules that this one replaces, the first of all in front.
    fn replaced(&self, id: FnId) -> Vec<Home> {
        let files = &self.res.files;
        let Some(frame) = self.res.frames.get(id.0 as usize) else { return vec![] };
        let ast = &files[frame.file].ast;
        let node = &ast.nodes[frame.owner];
        if node.kind != N::Function || !crate::bases::has_word(ast, node, "override") {
            return vec![];
        }
        let name = crate::bases::text(ast, node.name);
        let around = frame.parent.and_then(|parent| self.res.frames.get(parent));
        let Some(class) = around.filter(|class| files[class.file].ast.nodes[class.owner].kind == N::Class) else { return vec![] };
        let line = crate::bases::chain(files, (class.file, class.owner));
        let same = line.into_iter().flat_map(|class| crate::bases::members(files, class)).filter(|member| member.name == name);
        let mut found: Vec<Home> = same.map(|member| (member.of.0, member.node)).filter(|&home| self.has_rules(home)).collect();
        found.reverse();
        found
    }

    fn has_rules(&self, (file, function): Home) -> bool {
        let ast = &self.res.files[file].ast;
        let is_one = |&part: &NodeId| match ast.nodes[part].kind {
            N::Rule | N::Limits => true,
            N::Parameter => self.res.limits((file, part)).is_some(),
            _ => false,
        };
        ast.nodes[function].kind == N::Function && (ast.nodes[function].children.iter().any(is_one) || self.res.limits((file, function)).is_some())
    }

    /// Whether this is a parameter of a class, which its objects keep like a field if it is a behaviour.
    pub(super) fn is_of_class(&self, slot: Slot) -> bool {
        let frame = self.res.frames.get(slot.frame);
        frame.is_some_and(|frame| self.res.files[frame.file].ast.nodes[frame.owner].kind == N::Class)
    }
}

impl Body<'_, '_, '_> {
    /// Looks at what the function around requires and at the ranges of its parameters, and keeps what each `old(…)` is now.
    pub(super) fn before_body(&mut self, function: NodeId) -> Result<()> {
        if self.cx.is_published() {
            return self.required(function);
        }
        let replaced = self.cx.replaced(self.id);
        for &home in &replaced {
            self.lend_parameters(home, function);
            self.at_home(home, |body| {
                body.check_parameters(home.1)?;
                body.required(home.1)
            })?;
        }
        // Those of one that replaces another are the same.
        if replaced.is_empty() {
            self.check_parameters(function)?;
        }
        self.required(function)?;
        let own = (self.index, function);
        for home in replaced.into_iter().chain([own]) {
            if home == own {
                self.keep_values(function)?;
            } else {
                self.at_home(home, |body| body.keep_values(home.1))?;
            }
            let ast = &self.cx.res.files[home.0].ast;
            if ast.rules(home.1, "ensures").next().is_some() || home != own && self.cx.res.limits(home).is_some() {
                self.checks.ensures.push(home);
            }
        }
        Ok(())
    }

    /// The parameters of a function that this one replaces have the values of its own ones.
    fn lend_parameters(&mut self, home: Home, function: NodeId) {
        let theirs = classes::parameters(&self.cx.res.files[home.0], home.1);
        let own = classes::parameters(self.file, function);
        for (theirs, own) in theirs.into_iter().zip(own) {
            let [theirs, own] = [(home.0, theirs), (self.index, own)].map(|place| self.cx.slots.get(&place).copied());
            if let (Some(theirs), Some(place)) = (theirs, own.and_then(|own| self.locals.get(&own).copied())) {
                self.locals.insert(theirs, place);
            }
        }
    }

    /// Runs `work` where the names mean what they do in the file of that function. What it writes belongs to the name of the
    /// function around, as this one has no line over there.
    pub(super) fn at_home<T>(&mut self, (file, _): Home, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let res = self.cx.res;
        let own = res.frames.get(self.id.0 as usize).map(|frame| &self.file.ast.nodes[frame.owner]);
        let only = self.builder.only.or(Some(own.map_or(self.builder.function().span, |node| node.name.unwrap_or(node.span))));
        let before = (self.index, self.file, self.builder.only, std::mem::take(&mut self.held), self.checks.is_elsewhere);
        (self.index, self.file) = (file, &res.files[file]);
        (self.builder.only, self.checks.is_elsewhere) = (only, true);
        let done = work(self);
        (self.index, self.file, self.builder.only, self.held, self.checks.is_elsewhere) = before;
        done
    }

    fn name_of(&self, function: NodeId) -> &str {
        self.file.ast.nodes[function].name.and_then(|name| name.text(self.file.source)).unwrap_or("this function")
    }

    fn required(&mut self, function: NodeId) -> Result<()> {
        let ast = &self.file.ast;
        let begins = format!("{} requires", self.name_of(function));
        ast.rules(function, "requires").try_for_each(|(id, _)| self.rule(id, &begins, Some(GIVEN)))
    }

    /// Works out what stands in each `old(…)`.
    fn keep_values(&mut self, function: NodeId) -> Result<()> {
        let ast = &self.file.ast;
        for call in ast.rules(function, "ensures").flat_map(|(id, _)| crate::nulls::within(ast, id)) {
            let [callee, given] = ast.nodes[call].children[..] else { continue };
            if ast.nodes[call].kind != N::Call || ast.nodes[callee].span.text(self.file.source) != Some("old") {
                continue;
            }
            let given = *ast.nodes[given].children.last().ok_or("missing value")?;
            let value = self.expr(given, None)?;
            let var = self.builder.var(self.builder.ty(value)?);
            self.builder.write(self.here()?, var, value)?;
            self.checks.before.insert((self.index, call), var);
        }
        Ok(())
    }

    /// Looks at what the function ensures, once it is done and gives `value`.
    pub(super) fn keeps_its_word(&mut self, value: Option<Value>, s: Span) -> Result<()> {
        let own = self.cx.res.frames.get(self.id.0 as usize).map(|frame| (frame.file, frame.owner));
        for home in self.checks.ensures.clone() {
            if Some(home) == own {
                self.ensured(home.1, value, s)?;
                continue;
            }
            self.at_home(home, |body| {
                if let (Some(limits), Some(value)) = (body.cx.res.limits(home), value) {
                    body.check_result(home.1, limits, value, s)?;
                }
                body.ensured(home.1, value, s)
            })?;
        }
        Ok(())
    }

    fn ensured(&mut self, function: NodeId, value: Option<Value>, s: Span) -> Result<()> {
        let ast = &self.file.ast;
        let begins = format!("{} ensures", self.name_of(function));
        for (id, _) in ast.rules(function, "ensures") {
            // The word `result` in it.
            if let (Some(&slot), Some(value)) = (self.cx.slots.get(&(self.index, id)), value) {
                if self.checks.is_elsewhere {
                    let var = self.builder.var(self.builder.ty(value)?);
                    self.builder.write(self.here()?, var, value)?;
                    self.locals.insert(slot, Place::Ssa(var));
                } else {
                    self.bind(slot, value, s)?;
                }
            }
            self.rule(id, &begins, Some(OUTSIDE))?;
        }
        Ok(())
    }
}
