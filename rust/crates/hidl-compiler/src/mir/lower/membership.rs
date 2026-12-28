//! `item in all`, whether something is in a list, a map, a text or a range.
use super::*;

impl Body<'_, '_, '_> {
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
        let all = self.expr(all, expected)?;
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
