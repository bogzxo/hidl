//! `item in all`, whether something is in a list, a map, a text or a range.
use super::*;

impl Body<'_, '_, '_> {
    /// Whether the name `id` is a word of the engine, such as a tag. One that stands beside a value of an enum is its case.
    pub(super) fn is_word(&self, id: NodeId) -> bool {
        let place = (self.index, id);
        self.cx.words.contains(&place) && !crate::fits::answers(self.cx.res).cases.contains_key(&place)
    }

    /// The cases that the word `id` can also be, if a script has an enum with one. In `me.mark.kind == stone` nothing says
    /// here whether `mark` is a component of the engine or of the scripts.
    fn cases_of_word(&self, mut id: NodeId) -> Vec<(Op, Type)> {
        let nodes = &self.file.ast.nodes;
        while nodes[id].kind == N::Group {
            id = nodes[id].children[0];
        }
        let name = nodes[id].span.text(self.file.source).filter(|_| nodes[id].kind == N::Name && self.is_word(id));
        let Some(name) = name else { return vec![] };
        let mut found: Vec<(Op, Type)> = vec![];
        for (_, slot) in self.cx.res.file_scopes[self.index].iter() {
            let binding = self.cx.res.binding(slot);
            let Some(case) = self.cx.variant_in(binding.site.file, binding.node, name) else { continue };
            let (made, _, ty) = case.make();
            if case.parameters.is_empty() && found.iter().all(|(known, _)| *known != made) {
                found.push((made, ty));
            }
        }
        found
    }

    /// `kind == stone` where only the running game knows whether `kind` holds a word of the engine or a case. No value is both,
    /// so it is equal if exactly one of the comparisons says so.
    pub(super) fn word_or_case(&mut self, op: &str, a: (NodeId, Value), b: (NodeId, Value), s: Span) -> Result<Option<Value>> {
        if !matches!(op, "==" | "!=") {
            return Ok(None);
        }
        for ((word, _), (_, other)) in [(a, b), (b, a)] {
            let cases = match self.builder.ty(other)? {
                Type::Dynamic => self.cases_of_word(word),
                _ => vec![],
            };
            if cases.is_empty() {
                continue;
            }
            let mut is_equal = self.binary("==", a.1, b.1, s)?;
            for (made, ty) in cases {
                let case = self.emit(made, &[], ty, s)?;
                let is_case = self.binary("==", other, case, s)?;
                is_equal = self.binary("!=", is_equal, is_case, s)?;
            }
            if op == "!=" {
                is_equal = self.emit(Op::Not, &[is_equal], Type::Bool, s)?;
            }
            return Ok(Some(is_equal));
        }
        Ok(None)
    }

    /// The list behind an `in`, with both of what each word in it can be.
    fn words_and_cases(&mut self, list: NodeId, wanted: Type) -> Result<Option<Value>> {
        let node = &self.file.ast.nodes[list];
        if node.kind != N::List || wanted != Type::Dynamic || node.children.iter().all(|&item| self.cases_of_word(item).is_empty()) {
            return Ok(None);
        }
        let mut items = Args::new();
        for &item in &node.children {
            let value = self.expr(item, None)?;
            items.push(self.coerce(value, Type::Dynamic, node.span)?);
            for (made, ty) in self.cases_of_word(item) {
                let case = self.emit(made, &[], ty, node.span)?;
                items.push(self.coerce(case, Type::Dynamic, node.span)?);
            }
        }
        self.emit(Op::List, &items, Type::Dynamic, node.span).map(Some)
    }

    pub(super) fn is_in(&mut self, item: NodeId, all: NodeId, s: Span) -> Result<Value> {
        let nodes = &self.file.ast.nodes;
        let mut inner = all;
        while nodes[inner].kind == N::Group {
            inner = nodes[inner].children[0];
        }
        if nodes[inner].kind == N::Range {
            let &[start, end] = &nodes[inner].children[..] else {
                return Err("unsupported expression");
            };
            return self.is_between(item, start, end, self.file.ast.takes_last(inner), s);
        }
        let item_span = nodes[item].span;
        let item = self.expr(item, None)?;
        let all_span = nodes[all].span;
        let wanted = self.builder.ty(item)?;
        // `one.mood in [calm, angry]` means the states of `Mood`, as `==` does.
        let states = matches!(wanted, Type::Enum(_)) && nodes[inner].kind == N::List;
        let expected = Element::of(wanted).filter(|_| states).map(Type::List);
        let all = match self.words_and_cases(inner, wanted)? {
            Some(list) => list,
            None => self.expr(all, expected)?,
        };
        let from = self.builder.ty(all)?;
        let key = matches!(wanted, Type::Str | Type::Dynamic);
        match from {
            Type::Dynamic | Type::Frozen | Type::Tuple | Type::Product(_) => {}
            Type::List(of) if never_equal(of.ty(), wanted) => {
                let message = format!(
                    "{} is never in a {}.",
                    self.spelled(wanted),
                    self.spelled(from)
                );
                return self.refuse(item_span, message);
            }
            Type::List(_) => {}
            Type::Map(_) if !key => {
                let message = format!(
                    "`in` asks a map for a key, which is a text, and this is {}.",
                    self.spelled(wanted)
                );
                return self.refuse(item_span, message);
            }
            Type::Str if !key => {
                let message = format!(
                    "Only a text can be in a text, and this is {}.",
                    self.spelled(wanted)
                );
                return self.refuse(item_span, message);
            }
            Type::Map(_) | Type::Str => {}
            _ => {
                let from = self.spelled(from);
                let message = format!(
                    "`in` looks into a list, a map, a text or a range, and this is {from}."
                );
                return self.refuse(all_span, message);
            }
        }
        let item = self.coerce(item, Type::Dynamic, s)?;
        let all = self.coerce(all, Type::Dynamic, s)?;
        self.emit(Op::In, &[item, all], Type::Bool, s)
    }

    /// The whole number behind `last`, where a loop over `1 to last` ends. The largest one has none behind it.
    pub(super) fn behind(&mut self, last: NodeId) -> Result<Value> {
        let node = &self.file.ast.nodes[last];
        let (s, spelled) = (node.span, |span: Span| span.text(self.file.source));
        // `0 to items.length - 1` ends at the length, so the loop knows that `items[i]` is in there.
        if node.kind == N::Binary
            && let &[all, one] = &node.children[..]
            && node.operator.and_then(spelled) == Some("-")
            && spelled(self.file.ast.nodes[one].span) == Some("1")
        {
            return self.expr(all, Some(Type::Int));
        }
        let last = self.expr(last, Some(Type::Int))?;
        if let Some(&Op::Int(last)) = self.builder.op(last)
            && let Some(behind) = last.checked_add(1)
        {
            return self.emit(Op::Int(behind), &[], Type::Int, s);
        }
        let largest = self.emit(Op::Int(i64::MAX), &[], Type::Int, s)?;
        let has_none = self.binary("==", last, largest, s)?;
        let [none, goes_on] = std::array::from_fn(|_| self.builder.block());
        self.branch(has_none, none, goes_on, s)?;
        self.enter(none)?;
        self.refused("A `for` can't go up to the largest int there is.".into(), s)?;
        self.enter(goes_on)?;
        let one = self.emit(Op::Int(1), &[], Type::Int, s)?;
        self.binary("+", last, one, s)
    }

    /// `item in start..end`, where the end isn't in it, as in a `for`, or `item in start to end`, where it is.
    fn is_between(&mut self, item: NodeId, start: NodeId, end: NodeId, takes_last: bool, s: Span) -> Result<Value> {
        let written = [item, start];
        let item = self.expr(item, None)?;
        let start = self.expr(start, None)?;
        let end = self.expr(end, None)?;
        if let Some((of, sides)) = &mut self.sides
            && self.file.ast.nodes[*of].children.first() == Some(&written[0])
        {
            *sides = Some(asserts::Compared { by: asserts::By::Range { takes_last }, values: [item, start, end].into(), written });
        }
        let above = self.binary("<=", start, item, s)?;
        let next = self.builder.block();
        let done = self.builder.block();
        let result = self.builder.param(done, Type::Bool)?;
        self.end(
            Term::Branch(above, [Edge::new(next, &[]), Edge::new(done, &[above])]),
            s,
        )?;
        self.enter(next)?;
        let below = self.binary(if takes_last { "<=" } else { "<" }, item, end, s)?;
        self.jump(done, &[below], s)?;
        self.enter(done)?;
        Ok(result)
    }
}

/// Whether no value of the one type equals one of the other.
fn never_equal(a: Type, b: Type) -> bool {
    let simple = |ty: Type| {
        ty.number() || matches!(ty, Type::Str | Type::Bool | Type::Record(_) | Type::Enum(_))
    };
    simple(a) && simple(b) && a != b && !(a.number() && b.number())
}
