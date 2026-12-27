//! `assert condition, "what is wrong";`: what has to be so at this line. If it isn't, the program ends here with both sides of
//! the comparison. A published game leaves the line out.
use super::*;

/// The code for an `assert` that isn't so.
const NOT_SO: &str = "V013";

/// The text behind the condition, which is only worked out when it is needed.
pub(super) type Said = Option<NodeId>;

impl Body<'_, '_, '_> {
    pub(super) fn assert(&mut self, id: NodeId) -> Result<()> {
        let &[condition, ref said @ ..] = crate::nulls::parts(&self.file.ast, id) else {
            return Err("missing condition");
        };
        self.holds(condition, said.first().copied())
    }

    /// Goes on only if `id` is so. What is joined by `&&` is asked one after the other, so that the part is named that isn't.
    fn holds(&mut self, id: NodeId, said: Said) -> Result<()> {
        let ast = &self.file.ast;
        let node = &ast.nodes[id];
        let operator = node.operator.and_then(|op| op.text(self.file.source)).unwrap_or("");
        match (node.kind, operator) {
            (N::Group, _) if node.children.len() == 1 => return self.holds(node.children[0], said),
            (N::Binary, "&&") => return node.children.iter().try_for_each(|&part| self.holds(part, said)),
            _ if self.cx.is_published() && !tells(ast, id) => return Ok(()),
            (N::CompareChain, _) => return self.comparisons(id, Some(said)).map(|_| ()),
            _ => {}
        }
        let before = self.sides.replace((id, None));
        let is_so = self.expr(id, Some(Type::Bool));
        let sides = std::mem::replace(&mut self.sides, before).and_then(|(_, sides)| sides);
        let is_so = is_so?;
        let is_so = if self.builder.ty(is_so)? == Type::Bool { is_so } else { self.coerce(is_so, Type::Bool, node.span)? };
        let sides = sides.map(|[left, right]| [(node.children[0], left), (node.children[1], right)]);
        self.insist_on(is_so, node.span, sides, said)
    }

    /// Ends the program unless `is_so`. `part` is what is written for it.
    pub(super) fn insist_on(&mut self, is_so: Value, part: Span, sides: Option<[(NodeId, Value); 2]>, said: Said) -> Result<()> {
        let [fine, wrong] = std::array::from_fn(|_| self.builder.block());
        self.branch(is_so, fine, wrong, part)?;
        self.enter(wrong)?;
        let ast = &self.file.ast;
        let written = |span: Span| span.text(ast.source()).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let asked = written(part);
        let mut text = None;
        if let Some(said) = said {
            let own = self.expr(said, Some(Type::Str))?;
            let own = self.coerce(own, Type::Dynamic, part)?;
            text = Some(self.emit(Op::Format, &[own], Type::Str, part)?);
        }
        let sentence = match (&*asked, text.is_some()) {
            ("false", true) => String::new(),
            ("false", false) => "Nothing should get to this line".to_owned(),
            (asked, true) => format!("\n  `{asked}` isn't so"),
            (asked, false) => format!("`{asked}` isn't so"),
        };
        self.add(&mut text, sentence, part)?;
        let is_null = |&(side, _): &(NodeId, Value)| ast.nodes[side].span.text(ast.source()).map(str::trim) == Some("null");
        // Where one side is written as `null`, only the other can say something, and behind `!=` it is `null` as well.
        let with_null = sides.is_some_and(|sides| sides.iter().any(is_null));
        let is_told = !with_null || asked.contains("==");
        for (side, name) in sides.filter(|_| is_told).into_iter().flatten().zip(["left: ", "right:"]) {
            if is_null(&side) {
                continue;
            }
            let value = side.1;
            self.add(&mut text, format!("\n  {name} "), part)?;
            let value = self.coerce(value, Type::Dynamic, part)?;
            let value = self.emit(Op::Written, &[value], Type::Str, part)?;
            text = Some(self.binary("+", text.ok_or("missing sentence")?, value, part)?);
        }
        self.broken(NOT_SO, text.ok_or("missing sentence")?, None, part)?;
        self.enter(fine)
    }

    fn add(&mut self, text: &mut Option<Value>, more: String, s: Span) -> Result<()> {
        if more.is_empty() {
            return Ok(());
        }
        let more = self.emit(Op::Str(more), &[], Type::Str, s)?;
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
