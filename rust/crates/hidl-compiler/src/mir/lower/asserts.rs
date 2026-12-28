//! `assert condition, "what is wrong";`: what has to be so at this line. If it isn't, the program ends here with both sides of
//! the comparison. A published game leaves the line out.
use super::*;
use crate::tests::NOT_SO;

/// Who asks, and so what the sentence says and where it goes.
#[derive(Clone, Copy)]
pub(super) enum Asks<'t> {
    /// `assert`, with the text behind the condition, which is only worked out when it is needed.
    Assert(Option<NodeId>),
    /// A rule, `requires amount > 0 when this.is_open`.
    Rule {
        /// What the sentence begins with, `take requires`.
        begins: &'t str,
        /// What is written behind `when`.
        guard: Option<&'t str>,
        /// The code of the fault. Without one the function gives the sentence back, as one that looks at a type does.
        code: Option<&'static str>,
    },
}

/// What compared the two sides that a failed condition tells.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum By {
    /// `<`, `!=`, `in` and the like, where both sides say enough.
    Order,
    /// `==`.
    Equal,
    /// `core.list.equal` or `core.map.equal`.
    Contents,
    /// `in` with a range, which has two ends.
    Range { takes_last: bool },
}

pub(super) struct Compared {
    pub(super) by: By,
    pub(super) values: Vec<Value>,
    /// What stands there for the left and the right side.
    pub(super) written: [NodeId; 2],
}

impl Body<'_, '_, '_> {
    pub(super) fn assert(&mut self, id: NodeId) -> Result<()> {
        let &[condition, ref said @ ..] = crate::nulls::parts(&self.file.ast, id) else {
            return Err("missing condition");
        };
        self.holds(condition, Asks::Assert(said.first().copied()))
    }

    /// Looks at the rule at `id`, see [`Asks::Rule`].
    pub(super) fn rule(&mut self, id: NodeId, begins: &str, code: Option<&'static str>) -> Result<()> {
        let ast = &self.file.ast;
        let rule = ast.rule(id).ok_or("missing rule")?;
        // Of data from outside a published game asks as well.
        if self.cx.is_published() && code.is_some() && (rule.word != "requires" || rule.guard.is_some()) {
            return Ok(());
        }
        let written = rule.guard.map(|guard| self.in_one_line(ast.nodes[guard].span));
        let mut after = None;
        if let Some(guard) = rule.guard {
            let s = ast.nodes[guard].span;
            let counts = self.expr(guard, Some(Type::Bool))?;
            let counts = self.coerce(counts, Type::Bool, s)?;
            let [asks, goes] = std::array::from_fn(|_| self.builder.block());
            self.branch(counts, asks, goes, s)?;
            self.enter(asks)?;
            after = Some((goes, s));
        }
        self.holds(rule.condition, Asks::Rule { begins, guard: written.as_deref(), code })?;
        if let Some((goes, s)) = after {
            self.jump(goes, &[], s)?;
            self.enter(goes)?;
        }
        Ok(())
    }

    /// What stands there, in one line.
    fn in_one_line(&self, span: Span) -> String {
        span.text(self.file.source).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Goes on only if `id` is so. What is joined by `&&` is asked one after the other, so that the part is named that isn't.
    fn holds(&mut self, id: NodeId, asks: Asks<'_>) -> Result<()> {
        let ast = &self.file.ast;
        let node = &ast.nodes[id];
        let operator = node.operator.and_then(|op| op.text(self.file.source)).unwrap_or("");
        match (node.kind, operator) {
            (N::Group, _) if node.children.len() == 1 => return self.holds(node.children[0], asks),
            (N::Binary, "&&") => return node.children.iter().try_for_each(|&part| self.holds(part, asks)),
            _ if self.cx.is_published() && !matches!(asks, Asks::Rule { code: None, .. }) && !tells(ast, id) => return Ok(()),
            (N::CompareChain, _) => return self.comparisons(id, Some(asks)).map(|_| ()),
            _ => {}
        }
        let before = self.sides.replace((id, None));
        let is_so = self.expr(id, Some(Type::Bool));
        let sides = std::mem::replace(&mut self.sides, before).and_then(|(_, sides)| sides);
        let is_so = is_so?;
        let is_so = if self.builder.ty(is_so)? == Type::Bool { is_so } else { self.coerce(is_so, Type::Bool, node.span)? };
        let sides = sides.or_else(|| self.asked_of(id, is_so));
        self.insist_on(is_so, node.span, sides, asks)
    }

    /// The two sides if `is_so` came from `in`, `core.list.equal` or `core.map.equal`.
    fn asked_of(&self, id: NodeId, mut is_so: Value) -> Option<Compared> {
        loop {
            let (by, values) = match self.builder.made(is_so)? {
                (Op::Guard | Op::GuardType(_), args) => {
                    is_so = args[0];
                    continue;
                }
                (Op::In, args) => (By::Order, args.to_vec()),
                (Op::CallDyn, args) => match self.library_function(args[0])?.0.as_str() {
                    "list.equal" | "map.equal" => (By::Contents, args[1..].to_vec()),
                    _ => return None,
                },
                _ => return None,
            };
            return (values.len() == 2).then_some(Compared { by, values, written: [id; 2] });
        }
    }

    /// Ends the program unless `is_so`. `part` is what is written for it.
    pub(super) fn insist_on(&mut self, is_so: Value, part: Span, sides: Option<Compared>, asks: Asks<'_>) -> Result<()> {
        let [fine, wrong] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_so, fine, wrong, part)?;
        self.enter(wrong)?;
        self.rare(part)?;
        let asked = self.in_one_line(part);
        let mut text = None;
        if let Asks::Assert(Some(said)) = asks {
            let own = self.expr(said, Some(Type::Str))?;
            let own = self.coerce(own, Type::Dynamic, part)?;
            text = Some(self.emit(Op::Format, &[own], Type::Str, part)?);
        }
        let sentence = match (asks, &*asked, text.is_some()) {
            (Asks::Rule { begins, guard, .. }, asked, _) => {
                let guard = guard.map_or(String::new(), |guard| format!(" when `{guard}`"));
                format!("{begins} `{asked}`{guard}, and that isn't so")
            }
            (_, "false", true) => String::new(),
            (_, "false", false) => "Nothing should get to this line".to_owned(),
            (_, asked, true) => format!("\n  `{asked}` isn't so"),
            (_, asked, false) => format!("`{asked}` isn't so"),
        };
        self.add(&mut text, sentence, part)?;
        if let Some(sides) = sides {
            self.show_sides(&mut text, &asked, sides, part)?;
        }
        let text = text.ok_or("missing sentence")?;
        match asks {
            Asks::Assert(_) => self.broken(NOT_SO, text, None, part)?,
            Asks::Rule { code: Some(code), .. } => self.broken(code, text, None, part)?,
            Asks::Rule { code: None, .. } => self.ret(Some(text), part)?,
        }
        self.enter(fine)
    }

    /// Adds both sides of what was compared, each on a line of its own.
    fn show_sides(&mut self, text: &mut Option<Value>, asked: &str, Compared { by, values, written }: Compared, part: Span) -> Result<()> {
        let ast = &self.file.ast;
        let nulls = written.map(|side| ast.nodes[side].span.text(ast.source()).map(str::trim) == Some("null"));
        // Where one side is written as `null`, only the other can say something, and behind `!=` it is `null` as well.
        let with_null = nulls != [false; 2];
        if with_null && !asked.contains("==") {
            return Ok(());
        }
        if let (By::Equal | By::Contents, &[left, right], false) = (by, &values[..], with_null) {
            let both = [self.coerce(left, Type::Dynamic, part)?, self.coerce(right, Type::Dynamic, part)?];
            let both = self.emit(Op::Sides(by == By::Contents), &both, Type::Str, part)?;
            return self.put_behind(text, both, part);
        }
        let before = match by {
            By::Range { takes_last } => ["\n  left:  ", "\n  right: ", if takes_last { " to " } else { ".." }],
            _ => ["\n  left:  ", "\n  right: ", ""],
        };
        for (at, value) in values.into_iter().enumerate() {
            if nulls.get(at) == Some(&true) {
                continue;
            }
            self.add(text, before[at].to_owned(), part)?;
            let value = self.coerce(value, Type::Dynamic, part)?;
            let value = self.emit(Op::Written, &[value], Type::Str, part)?;
            self.put_behind(text, value, part)?;
        }
        Ok(())
    }

    fn add(&mut self, text: &mut Option<Value>, more: String, s: Span) -> Result<()> {
        if more.is_empty() {
            return Ok(());
        }
        let more = self.emit(Op::Str(more), &[], Type::Str, s)?;
        self.put_behind(text, more, s)
    }

    fn put_behind(&mut self, text: &mut Option<Value>, more: Value, s: Span) -> Result<()> {
        *text = Some(match *text {
            Some(text) => self.binary("+", text, more, s)?,
            None => more,
        });
        Ok(())
    }
}

/// Whether the lines behind it know more because of this, so that it has to stay: that something isn't `null`, or what it is.
fn tells(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    let operator = node.operator.and_then(|op| op.text(ast.source())).unwrap_or("");
    let is_null = |id: NodeId| ast.nodes[id].span.text(ast.source()).map(str::trim) == Some("null");
    match node.kind {
        N::Is => true,
        N::Binary => operator == "in" || matches!(operator, "==" | "!=") && node.children.iter().any(|&side| is_null(side)),
        N::Unary if operator == "!" => tells(ast, node.children[0]),
        N::Group => node.children.iter().any(|&part| tells(ast, part)),
        _ => false,
    }
}
