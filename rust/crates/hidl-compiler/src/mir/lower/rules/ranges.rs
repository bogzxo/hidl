//! Compares a value with the range of what gets it, and words what is wrong.
use super::*;

impl Body<'_, '_, '_> {
    /// The number that a declaration takes, if its type is written there.
    fn number_of(&mut self, node: NodeId) -> Result<Option<Type>> {
        let (shapes, items) = (self.cx.shapes, &self.cx.items);
        let ty = annotation(&mut self.cx.module, shapes, items, self.index, self.file, node)?;
        let is_number = |ty: &Type| ty.number() || matches!(ty, Type::Measure(_));
        Ok(ty.filter(is_number).or_else(|| present(self.file, node)).filter(is_number))
    }

    /// Works out the ends of a range of this file and compares a value with them, see [`Self::misses`].
    pub(super) fn outside(&mut self, what: &What<'_>, value: Value, s: Span) -> Result<(Block, Value)> {
        let of = self.builder.ty(value)?;
        let ty = match self.number_of(what.node)? {
            Some(ty) => Some(ty),
            None => Some(of).filter(|ty| ty.number() || matches!(ty, Type::Measure(_))),
        };
        if !self.is_own(what.node) {
            return self.outside_alias(what, value, ty, s);
        }
        let ends = self.ends_here(what.limits.1, ty, s)?;
        self.misses(what, value, ends, s)
    }

    /// Works out the ends of a range that stands in this file.
    fn ends_here(&mut self, limits: NodeId, ty: Option<Type>, s: Span) -> Result<[Option<Value>; 2]> {
        let (first, last) = self.file.ast.ends(limits);
        let mut ends = [None; 2];
        for (end, id) in ends.iter_mut().zip([first, last]) {
            let Some(id) = id else { continue };
            *end = Some(match limits::amount(&self.file.ast, id) {
                Some(amount) => self.amount(amount, ty, s)?,
                None => self.expr(id, ty)?,
            });
        }
        Ok(ends)
    }

    fn known_ends(&mut self, range: limits::Range, ty: Option<Type>, s: Span) -> Result<[Option<Value>; 2]> {
        let mut ends = [None; 2];
        for (end, amount) in ends.iter_mut().zip([range.first, range.last]) {
            *end = amount.map(|amount| self.amount(amount, ty, s)).transpose()?;
        }
        Ok(ends)
    }

    /// Works out the ends of the range that a declaration of this file has, wherever the range stands.
    pub(in crate::mir::lower) fn ends(&mut self, declaration: NodeId, limits: (usize, NodeId), s: Span) -> Result<[Option<Value>; 2]> {
        let ty = self.number_of(declaration)?;
        match self.cx.known_range(limits) {
            Some(range) => self.known_ends(range, ty, s),
            None if self.is_own(declaration) => self.ends_here(limits.1, ty, s),
            None => self.at_home(limits, |body| body.ends_here(limits.1, ty, s)),
        }
    }

    /// The same for a range that comes with a type alias. The names in it are those of its own file.
    fn outside_alias(&mut self, what: &What<'_>, value: Value, ty: Option<Type>, s: Span) -> Result<(Block, Value)> {
        if let Some(range) = self.cx.known_range(what.limits) {
            let ends = self.known_ends(range, ty, s)?;
            return self.misses(what, value, ends, s);
        }
        let all = Rc::clone(&self.cx.rules.all);
        let is_it = |ruled: &&Ruled| ruled.of == Of::Alias && ruled.rules.first().is_some_and(|rule| rule.limits == what.limits);
        let function = all.iter().find(is_it).ok_or("missing rules of a type alias")?.function;
        let begins = match self.begins(what).and_then(|(_, amount)| amount) {
            Some(amount) => self.amount(amount, ty, s)?,
            None => self.emit(Op::Null, &[], Type::Null, s)?,
        };
        let name = self.emit(Op::Str(what.name.to_owned()), &[], Type::Str, s)?;
        let mut args = Args::new();
        args.push(self.emit(Op::Function(function), &[], Type::Func(function), s)?);
        for given in [value, name, begins] {
            args.push(self.coerce(given, Type::Dynamic, s)?);
        }
        let said = self.emit(Op::Call, &args, Type::Dynamic, s)?;
        let [fits, miss] = std::array::from_fn(|_| self.builder.block());
        let is_fine = self.emit(Op::IsNull, &[said], Type::Bool, s)?;
        self.branch(is_fine, fits, miss, s)?;
        self.enter(miss)?;
        self.rare(s)?;
        Ok((fits, said))
    }

    /// What a declaration begins with, if that is a number or null: how it is written, and the number.
    fn begins(&self, what: &What<'_>) -> Option<(&str, Option<Amount>)> {
        let ast = &self.cx.res.files[what.file].ast;
        let given = ast.given(what.node).filter(|_| ast.nodes[what.node].kind != N::Parameter || self.is_kept(what))?;
        let (text, amount) = (ast.nodes[given].span.text(ast.source())?, limits::amount(ast, given));
        (text == "null" || amount.is_some()).then_some((text, amount))
    }

    /// A number that stands in a range, as it is compared with something of this type.
    pub(super) fn amount(&mut self, amount: Amount, ty: Option<Type>, s: Span) -> Result<Value> {
        let number = amount.number;
        let written = match amount.unit {
            "" => None,
            unit => Some(Unit::ALL.into_iter().find(|own| own.suffix() == unit).ok_or("incompatible units")?),
        };
        // Without a unit it has that of the type, as everywhere.
        let of_type = match ty {
            Some(Type::Measure(Unit::Length)) => Some(Unit::Px),
            Some(Type::Measure(unit)) => Some(unit),
            _ => None,
        };
        let (op, ty) = match (written.or(of_type), ty) {
            (Some(Unit::Frames), _) => (Op::Measure(number as i64 as u64), Type::Measure(Unit::Frames)),
            (Some(unit), _) => (Op::Measure(number.to_bits()), Type::Measure(unit)),
            (None, Some(Type::F32)) => (Op::F32((number as f32).to_bits()), Type::F32),
            (None, Some(Type::F64)) => (Op::F64(number.to_bits()), Type::F64),
            (None, _) if number.fract() == 0.0 && number.abs() < 9e15 => (Op::Int(number as i64), Type::Int),
            (None, _) => (Op::F64(number.to_bits()), Type::F64),
        };
        self.emit(op, &[], ty, s)
    }

    /// Goes on in a block for a value that lies outside of its range, with the sentence that says so. The other block is for
    /// everything else, and the caller enters it once that is told.
    fn misses(&mut self, what: &What<'_>, value: Value, ends: [Option<Value>; 2], s: Span) -> Result<(Block, Value)> {
        let (ast, limits) = (&self.cx.res.files[what.limits.0].ast, what.limits.1);
        let takes_last = ast.takes_last(limits);
        let fits = self.builder.block();
        self.compare(value, ends, takes_last, fits, s)?;
        self.rare(s)?;
        if self.is_real(value)? {
            // It may miss an end by next to nothing.
            let miss = self.builder.block();
            let is_inside = self.is_inside(value, ends, takes_last, s)?;
            self.branch(is_inside, fits, miss, s)?;
            self.enter(miss)?;
        }
        // An end that is a number says it itself.
        let (first, last) = ast.ends(limits);
        let said = |id: Option<NodeId>, end: Option<Value>| end.filter(|_| id.is_some_and(|id| limits::amount(ast, id).is_none()));
        let shown = [said(first, ends[0]), said(last, ends[1])];
        let outside = limits::outside(ast, limits, what.name, shown, Said::Value(value));
        let ([Some(first), Some(last)], true) = (ends, shown.iter().any(Option::is_some)) else {
            return Ok((fits, self.sentence(what, outside, s)?));
        };
        // There may be no number in it just now, as in `0..items.length` without an item. Only what it begins with is fine then.
        let begins = self.begins(what).map(|(text, amount)| (text.to_owned(), amount));
        let [empty, other, told] = std::array::from_fn(|_| self.builder.block());
        let text = self.builder.param(told, Type::Str)?;
        let is_empty = self.binary(if takes_last { ">" } else { ">=" }, first, last, s)?;
        self.branch(is_empty, empty, other, s)?;
        self.enter(empty)?;
        let start = match (what.asked, &begins) {
            (Some([_, begins]), _) => Some(begins),
            (None, Some((_, Some(amount)))) => {
                let ty = self.builder.ty(value)?;
                Some(self.amount(*amount, Some(ty), s)?)
            }
            _ => None,
        };
        if let Some(start) = start {
            let is_start = self.binary("==", value, start, s)?;
            let wrong = self.builder.block();
            self.branch(is_start, fits, wrong, s)?;
            self.enter(wrong)?;
        }
        let nothing = limits::nothing_fits(ast, limits, what.name, shown, begins.as_ref().map(|(text, _)| &**text));
        let nothing = self.sentence(what, nothing, s)?;
        self.jump(told, &[nothing], s)?;
        self.enter(other)?;
        let outside = self.sentence(what, outside, s)?;
        self.jump(told, &[outside], s)?;
        self.enter(told)?;
        Ok((fits, text))
    }

    /// Whether a parameter is one of a behaviour, which stays.
    fn is_kept(&self, what: &What<'_>) -> bool {
        self.cx.rules.all.iter().any(|ruled| ruled.function == self.id && ruled.rules.iter().any(|rule| rule.node == what.node))
    }

    fn sentence(&mut self, what: &What<'_>, parts: Vec<Said<Value>>, s: Span) -> Result<Value> {
        let mut all = None;
        let name = what.asked.map(|[name, _]| Said::Value(name));
        for part in name.into_iter().chain(parts) {
            let part = match part {
                Said::Text(text) => self.emit(Op::Str(text), &[], Type::Str, s)?,
                Said::Value(value) => {
                    let value = match self.builder.ty(value)? {
                        ty if ty.number() || matches!(ty, Type::Measure(_)) => value,
                        _ => self.coerce(value, Type::Dynamic, s)?,
                    };
                    self.emit(Op::Format, &[value], Type::Str, s)?
                }
            };
            all = Some(match all {
                Some(before) => self.binary("+", before, part, s)?,
                None => part,
            });
        }
        all.ok_or("missing sentence")
    }

    /// Whether a value is a number that can have digits behind the point.
    pub(super) fn is_real(&self, value: Value) -> Result<bool> {
        let ty = self.builder.ty(value)?;
        Ok(matches!(ty, Type::F32 | Type::F64 | Type::Measure(_)) && ty != Type::Measure(Unit::Frames))
    }

    /// Leaves for `fits` if a value lies between the ends that are there, one at least, and goes on here if it doesn't. One
    /// with digits behind the point may come here although it misses an end by next to nothing.
    pub(super) fn compare(&mut self, value: Value, ends: [Option<Value>; 2], takes_last: bool, fits: Block, s: Span) -> Result<()> {
        let ty = self.builder.ty(value)?;
        let mut is_typed = matches!(ty, Type::Int | Type::F32 | Type::F64 | Type::Measure(_));
        for end in ends.into_iter().flatten() {
            is_typed &= self.builder.ty(end)? == ty;
        }
        let miss = self.builder.block();
        if !is_typed {
            let is_inside = self.is_inside(value, ends, takes_last, s)?;
            self.branch(is_inside, fits, miss, s)?;
            return self.enter(miss);
        }
        for (sign, end) in [">=", if takes_last { "<=" } else { "<" }].into_iter().zip(ends) {
            let Some(end) = end else { continue };
            let next = self.builder.block();
            let is_fine = self.binary(sign, value, end, s)?;
            self.branch(is_fine, next, miss, s)?;
            self.enter(next)?;
        }
        self.jump(fits, &[], s)?;
        self.enter(miss)
    }

    fn is_inside(&mut self, value: Value, ends: [Option<Value>; 2], takes_last: bool, s: Span) -> Result<Value> {
        let mut args = Args::new();
        args.push(self.coerce(value, Type::Dynamic, s)?);
        for end in ends {
            let end = match end {
                Some(end) => end,
                None => self.emit(Op::Null, &[], Type::Null, s)?,
            };
            args.push(self.coerce(end, Type::Dynamic, s)?);
        }
        self.emit(Op::Inside(takes_last), &args, Type::Bool, s)
    }

    /// Compares a field of a struct whose range is known with the value that it gets, where one is made.
    pub(in crate::mir::lower) fn check_range(&mut self, shape: u32, name: &str, value: Value, s: Span) -> Result<()> {
        let shape = &self.cx.shapes.shapes[shape as usize];
        let Some(field) = shape.field(name) else { return Ok(()) };
        let (Some(range), Some(limits)) = (field.range, field.limits) else { return Ok(()) };
        let name = quoted(name);
        self.check_known(&What { file: field.site.file, node: field.node, limits, name: &name, asked: None }, range, value, s)
    }

    /// Compares a value of a case of a union with its range, where the case is made. Nothing can change it later.
    pub(in crate::mir::lower) fn check_case(&mut self, (file, node): (usize, NodeId), value: Value, s: Span) -> Result<()> {
        let of = &self.cx.res.files[file];
        let Some(limits) = self.cx.res.limits((file, node)).filter(|_| !self.cx.is_published()) else { return Ok(()) };
        let Some(range) = self.cx.known_range(limits) else { return Ok(()) };
        let name = quoted(of.ast.nodes[node].name.and_then(|name| name.text(of.source)).unwrap_or_default());
        self.check_known(&What { file, node, limits, name: &name, asked: None }, range, value, s)
    }

    fn check_known(&mut self, what: &What<'_>, range: limits::Range, value: Value, s: Span) -> Result<()> {
        let ty = self.builder.ty(value)?;
        let ends = self.known_ends(range, Some(ty), s)?;
        let (fits, said) = self.misses(what, value, ends, s)?;
        self.broken(OUTSIDE, said, None, s)?;
        self.enter(fits)
    }

    /// Compares the parameters of a function with their ranges. Whoever called it is wrong if one is outside.
    pub(in crate::mir::lower) fn check_parameters(&mut self, function: NodeId) -> Result<()> {
        if self.cx.is_published() {
            return Ok(());
        }
        let ast = &self.file.ast;
        for parameter in classes::parameters(self.file, function) {
            let (Some(limits), Some(name)) = (self.cx.res.limits((self.index, parameter)), ast.nodes[parameter].name) else { continue };
            let text = |span: Span| span.text(self.file.source).unwrap_or_default();
            let mut name = quoted(text(name));
            if let Some(of) = ast.nodes[function].name.filter(|_| ast.nodes[function].kind != N::Lambda) {
                name.push_str(&format!(" of {}", text(of)));
            }
            let s = if self.is_own(parameter) { ast.nodes[limits.1].span } else { ast.nodes[parameter].span };
            let value = self.read(self.cx.slots[&(self.index, parameter)], s)?;
            let what = What { file: self.index, node: parameter, limits, name: &name, asked: None };
            let (fits, said) = self.outside(&what, value, s)?;
            self.broken(GIVEN, said, None, s)?;
            self.enter(fits)?;
        }
        Ok(())
    }

    /// Compares a value with the range of the local variable that gets it.
    pub(in crate::mir::lower) fn check_variable(&mut self, node: NodeId, value: Value, s: Span) -> Result<()> {
        let ast = &self.file.ast;
        let Some(limits) = self.cx.res.limits((self.index, node)).filter(|_| !self.cx.is_published()) else { return Ok(()) };
        let name = quoted(ast.nodes[node].name.and_then(|name| name.text(self.file.source)).unwrap_or_default());
        let what = What { file: self.index, node, limits, name: &name, asked: None };
        let (fits, said) = self.outside(&what, value, s)?;
        self.broken(OUTSIDE, said, None, s)?;
        self.enter(fits)
    }

    /// Compares what a function gives with the range behind its type.
    pub(in crate::mir::lower) fn check_result(&mut self, node: NodeId, limits: (usize, NodeId), value: Value, s: Span) -> Result<()> {
        let of = self.file.ast.nodes[node].name.and_then(|name| name.text(self.file.source));
        let name = format!("The result of {}", of.unwrap_or("this function"));
        let what = What { file: self.index, node, limits, name: &name, asked: None };
        let (fits, said) = self.outside(&what, value, s)?;
        self.broken(OUTSIDE, said, None, s)?;
        self.enter(fits)
    }
}
