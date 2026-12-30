use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Context {
    pub stop_body: bool,
    guard: bool,
    stop_range: bool,
    stop_colon: bool,
    stop_bar: bool,
    /// A statement begins here. A `match` ends one with its brace, as an `if` does, and so does the block of a `try`.
    begins: bool,
}

impl Parser<'_> {
    pub(super) fn expr(&mut self) {
        self.expression(0, Context::default());
    }
    /// The expression a statement begins with. Says whether it ends with the brace of a `match` or of a `try`.
    pub(super) fn begin_statement(&mut self) -> bool {
        let begins = self.at("match") || self.at("try");
        self.expression(0, Context { begins, ..Context::default() });
        let is_braced = begins && self.src[..self.last].ends_with('}');
        is_braced && self.latest().is_some_and(|n| matches!(n.kind, N::Switch | N::Try))
    }
    pub(super) fn table_cell(&mut self) {
        self.expression(
            0,
            Context {
                stop_bar: true,
                ..Context::default()
            },
        );
    }
    pub(super) fn before_body(&mut self) {
        self.expression(
            0,
            Context {
                stop_body: true,
                ..Context::default()
            },
        );
    }
    /// The condition of a rule. It is over in front of a body and in front of an arrow.
    pub(super) fn before_arrow(&mut self) {
        self.expression(0, Context { stop_body: true, guard: true, ..Context::default() });
    }
    fn expression(&mut self, min: u8, ctx: Context) {
        let m = self.mark();
        self.nested(|p| p.pratt(m, min, ctx));
        if self.pending.len() == m.children {
            self.end(m, N::Error);
        }
    }
    fn pratt(&mut self, m: Mark, min: u8, ctx: Context) {
        let before = self.pos;
        self.primary(m, ctx);
        if self.pos == before {
            return;
        }
        // What could begin the next statement does so.
        if ctx.begins && matches!(self.word(), "(" | "[" | "-" | "+") {
            return;
        }
        let mut turn = None;
        while self.goes_on(&mut turn) {
            let kind = match self.word() {
                "(" => {
                    let callee = self
                        .latest()
                        .filter(|n| n.kind == N::Name)
                        .and_then(|n| n.name.span());
                    if let Some(vec) = callee.filter(|n| n.text(self.src) == Some("vec")) {
                        self.old(vec, Some(""), "Use '(1, 2)' instead of 'vec(1, 2)'");
                    }
                    self.arguments();
                    N::Call
                }
                "[" => match self.index() {
                    (kind, None) => kind,
                    (kind, to) => {
                        self.finish(m, kind, None, to);
                        continue;
                    }
                },
                "." if self.place_from_habit() => N::Index,
                "." | "?." => {
                    let op = self.bump();
                    let name = self.ident();
                    self.finish(m, N::Member, name, Some(op));
                    continue;
                }
                "!" if self.look(1) == "(" => {
                    let sign = self.bump();
                    self.old(sign, Some(""), "Remove the '!' from the call");
                    continue;
                }
                "!" if self.sure_from_habit() => continue,
                "<" if self.latest().is_some_and(|n| n.kind == N::Name)
                    && self.starts_type_args() =>
                {
                    self.parts_from_habit();
                    continue;
                }
                "as" => {
                    self.bump();
                    self.ty();
                    N::Cast
                }
                "with" => {
                    self.bump();
                    self.body();
                    N::With
                }
                "switch" if self.look(1) == "{" => {
                    let word = self.bump();
                    self.old(word, None, "Use 'match x { }' instead of 'x switch { }'");
                    self.arms();
                    N::Switch
                }
                _ => break,
            };
            self.end(m, kind);
        }
        let mut range = false;
        let mut relation = false;
        let mut turn = None;
        while self.goes_on(&mut turn) {
            if self.step_from_habit() {
                break;
            }
            if self.power_from_habit() {
                self.expression(10, ctx);
                self.finish(m, N::Binary, None, None);
                continue;
            }
            if min <= 7 && self.bits_from_habit(ctx.stop_bar) {
                self.expression(8, ctx);
                self.finish(m, N::Binary, None, None);
                continue;
            }
            if self.at("not") && self.look(1) == "in" {
                self.old_word(None, "Use '!(x in list)' instead of 'x not in list'");
                self.bump();
            }
            let logic = self.logic_from_habit();
            let power = match logic.unwrap_or(self.word()) {
                "?" => 1,
                "??" => 2,
                "||" if !ctx.stop_bar => 3,
                "&&" => 4,
                "==" | "!=" => 5,
                "<" | "<=" | ">" | ">=" | "in" => 6,
                "is" if self.token(1).kind == K::Word => 6,
                ".." if !ctx.stop_range => 7,
                "to" if !ctx.stop_range && self.at_to() => 7,
                "+" | "-" => 8,
                "*" | "/" | "%" => 9,
                _ => break,
            };
            if power < min {
                break;
            }
            let op = self.span();
            let word = logic.unwrap_or(self.word());
            // Comparisons form a single chain. Membership and pattern
            // matching each occupy the entire relation production.
            if power == 6 {
                if relation {
                    self.error("P003", "Chained comparisons require parentheses, for example '(a in b) == c'");
                }
                relation = true;
            }
            if logic.is_some() {
                let form = format!("Use '{word}' instead of '{}'", self.word());
                self.old_word(logic, &form);
            }
            let is_assigned = self.fallback_from_habit();
            self.bump();
            if is_assigned {
                self.bump();
            }
            let kind = match word {
                "is" => {
                    if self.at("not") && self.token(1).kind == K::Word {
                        self.old_word(None, "Use '!(x is Dog)' instead of 'x is not Dog'");
                        self.bump();
                    }
                    // A `?` behind it asks something and belongs to no type.
                    let ty = self.mark();
                    // The compiler says that `is null` is written `== null`.
                    if self.at("null") {
                        self.bump();
                    } else {
                        self.path();
                    }
                    self.end(ty, N::Type);
                    N::Is
                }
                "?" => {
                    self.expression(
                        0,
                        Context {
                            stop_colon: true,
                            ..ctx
                        },
                    );
                    self.require(":");
                    self.expression(0, ctx);
                    N::Conditional
                }
                "<" | "<=" | ">" | ">=" => {
                    self.expression(7, ctx);
                    while matches!(self.word(), "<" | "<=" | ">" | ">=") {
                        self.bump();
                        self.expression(7, ctx);
                    }
                    N::CompareChain
                }
                ".." | "to" => {
                    if range {
                        self.errors
                            .push(Diagnostic::new("P003", op, "A range has one start and one end, for example '0..10'"));
                    }
                    range = true;
                    if word == "to" {
                        self.last_of_range(ctx);
                    } else {
                        self.last_from_habit();
                        self.expression(8, ctx);
                    }
                    N::Range
                }
                _ => {
                    self.expression(if word == "??" { power } else { power + 1 }, ctx);
                    N::Binary
                }
            };
            self.finish(m, kind, None, Some(op));
        }
    }

    /// Whether `to` stands between the two ends of a range here. It is a name everywhere else, and no name stands behind a
    /// value in the same line.
    fn at_to(&self) -> bool {
        self.at("to") && !self.begins_line() && !matches!(self.look(1), ":" | "=" | "=>" | "." | ",")
    }
    /// What stands behind `to`. Whoever is still writing has nothing there yet, and the next line or a block is no part of it.
    fn last_of_range(&mut self, ctx: Context) {
        if !self.begins_line() && !self.boundary() && !matches!(self.word(), "=" | "=>") && !(ctx.stop_body && self.at("{")) {
            return self.expression(8, ctx);
        }
        let m = self.mark();
        self.errors.push(Diagnostic::new("P003", Span::new(self.last, self.last), "Expected the last value of the range after 'to', for example '1 to 6'"));
        self.end(m, N::Error);
    }

    /// The two ends of the range of a declaration, `0 to 100`, and what stands between them. One of them may be open. In
    /// front of a body and of an arrow the range is over.
    pub(super) fn both_ends(&mut self) -> Option<Span> {
        let ctx = Context { stop_body: true, guard: true, ..Context::default() };
        let is_over = |p: &Self| p.begins_line() || p.boundary() || matches!(p.word(), "=" | "=>" | "{");
        let missing = |p: &mut Self| {
            let place = Span::new(p.last, p.last);
            let message = "Expected a range after 'in', for example 'int in 0 to 100', or 'int in 0..' without an upper limit";
            p.errors.push(Diagnostic::new("P003", place, message));
        };
        if is_over(self) {
            missing(self);
            return None;
        }
        let is_open = self.at("..");
        if !is_open {
            self.expression(8, ctx);
        }
        if self.at("to") && !self.begins_line() {
            let sign = self.bump();
            self.last_of_range(ctx);
            return Some(sign);
        }
        if !self.at("..") {
            missing(self);
            return None;
        }
        let sign = self.bump();
        if self.at("=") && self.span().start == self.last && !is_open {
            let message = "Ambiguous range. Use '0 to 5' for a range up to 5, or '0.. = 5' with a space for an open range with the default 5";
            self.old(Span::new(sign.start, self.span().end), None, message);
        } else if !is_over(self) {
            self.expression(8, ctx);
        } else if is_open {
            missing(self);
        }
        Some(sign)
    }

    fn primary(&mut self, m: Mark, ctx: Context) {
        match self.kind() {
            K::Decimal | K::Real | K::Hex | K::Size | K::Version | K::Measure | K::String => {
                self.bump();
                self.end(m, N::Literal);
                return;
            }
            K::InterpolationStart => {
                self.interpolation();
                return;
            }
            K::Invalid => {
                self.bump();
                self.end(m, N::Error);
                return;
            }
            _ => {}
        }
        match self.word() {
            "true" | "false" | "null" => {
                self.bump();
                self.end(m, N::Literal);
            }
            "-" | "+" | "!" | "await" => {
                let op = self.bump();
                let is_await = &self.src[op.start..op.end] == "await";
                self.expression(10, ctx);
                if is_await {
                    self.unit_from_habit();
                }
                if is_await && self.eat("within") {
                    self.expression(10, ctx);
                }
                self.finish(m, N::Unary, None, Some(op));
            }
            "not" | "new" if self.token(1).kind == K::Word => {
                self.front_from_habit();
                self.primary(m, ctx);
            }
            "comptime" => {
                self.once();
                self.primary(m, ctx);
            }
            "match" => {
                self.bump();
                self.before_body();
                self.arms();
                self.end(m, N::Switch);
            }
            // In a layout it is the part of another toolkit, `switch sound { label: "Sound" }`, unless arms are in it.
            "switch"
                if !(self.layout && matches!(self.look(2), "{" | ":") && self.look(4) != "=>")
                    && matches!(self.token(1).kind, K::Word | K::Decimal)
                    && self.look(1) != "with"
                    || self.look(1) == "("
                        && self
                            .closing(self.pos + 1)
                            .is_some_and(|i| self.look(i + 1 - self.pos) == "{") =>
            {
                self.old_word(Some("match"), "Use 'match' instead of 'switch'");
                self.bump();
                self.before_body();
                self.arms();
                self.end(m, N::Switch);
            }
            "try" => {
                self.bump();
                self.way(ctx);
                let name = match self.word() {
                    "else" => {
                        self.bump();
                        None
                    }
                    "catch" => self.caught(),
                    word => {
                        // The message about it says it all.
                        if word != "finally" {
                            self.error("P003", "Expected 'else' and a value, or 'catch (error)' and a block");
                        }
                        self.end(m, N::Try);
                        return;
                    }
                };
                self.way(ctx);
                self.named(m, N::Try, name);
            }
            // Behind the end of a line the next statement begins, and the value is missing.
            word @ ("return" | "throw" | "break" | "continue")
                if !self.src[self.last..self.span().start].contains('\n') =>
            {
                self.statement_in_value(word);
                if !self.boundary() {
                    self.expression(0, ctx);
                }
                self.end(m, N::Error);
            }
            "if" => {
                self.bump();
                self.condition(false);
                self.block(false, true);
                let mut begun = vec![];
                while self.eat("else") {
                    if !self.at("if") {
                        self.block(false, true);
                        break;
                    }
                    begun.push(self.mark());
                    self.bump();
                    self.condition(false);
                    self.block(false, true);
                }
                for m in begun.into_iter().rev() {
                    self.end(m, N::If);
                }
                self.end(m, N::If);
            }
            "async" | "thread" if !ctx.guard && self.look(1) == "(" && self.is_lambda_at(1) => {
                let op = self.bump();
                self.params();
                self.arrow_of_lambda();
                self.in_function(|p| p.result());
                self.finish(m, N::Lambda, None, Some(op));
            }
            "par" if self.look(1) == "map" && self.look(2) == "(" => {
                let op = self.bump();
                let callee = self.mark();
                let name = self.bump();
                self.named(callee, N::Name, Some(name));
                self.arguments();
                self.finish(m, N::Call, None, Some(op));
            }
            "Buffer" if self.is_generic_call() => {
                let callee = self.mark();
                let name = self.bump();
                self.named(callee, N::Name, Some(name));
                self.type_args(false);
                self.arguments();
                self.finish(m, N::Call, Some(name), None);
            }
            "func" | "function" | "fn" if self.is_function_from_habit(ctx.stop_body) => {
                self.function_from_habit();
                self.end(m, N::Lambda);
            }
            "|" if !ctx.stop_bar && self.token(1).kind == K::Word && matches!(self.look(2), "|" | "," | ":") => {
                self.bars_from_habit();
                self.end(m, N::Lambda);
            }
            "(" if !ctx.guard && (self.is_lambda() || self.is_lambda_from_habit()) => {
                self.params();
                self.result_type_from_habit();
                self.arrow_of_lambda();
                self.in_function(|p| p.result());
                self.end(m, N::Lambda);
            }
            "(" => {
                let open = self.bump();
                self.expr();
                let tuple = self.eat(",");
                if tuple {
                    self.expr();
                    while self.eat(",") && !self.at(")") {
                        self.expr();
                    }
                }
                self.close(")", open);
                self.end(m, if tuple { N::Tuple } else { N::Group });
            }
            "[" => {
                self.sequence("]", |p| {
                    if p.at("...") {
                        p.error("P004", "Spreading isn't supported in lists. Add the items of the other list in a `for`");
                        p.bump();
                    }
                    p.expr();
                });
                self.end(m, N::List);
            }
            "new" => {
                self.bump();
                self.body();
                self.end(m, N::Object);
            }
            "{" => {
                self.body();
                self.end(m, N::Object);
            }
            // In front of a body it is a name, unless its first row follows.
            "table" if self.look(1) == "{" && (!ctx.stop_body || self.look(2).starts_with('|')) => {
                self.table();
            }
            "$" => {
                self.bump();
                let relative = self.eat(".");
                if !relative || self.kind() == K::Word {
                    self.path();
                }
                if self.at("(") {
                    self.arguments();
                }
                self.end(m, N::Location);
            }
            "ref" => {
                self.error(
                    "P007",
                    "`ref` isn't needed. Names are references",
                );
                self.bump();
                self.path();
                self.end(m, N::Reference);
            }
            "`" => self.backticks(m),
            "f" if matches!(self.token(1).kind, K::String)
                && self.span().end == self.token(1).span().start =>
            {
                self.old_word(
                    Some("$"),
                    "A text with inserted values requires a '$' prefix: $\"{name}\"",
                );
                self.bump();
                self.bump();
                self.end(m, N::Literal);
            }
            "this" => {
                let n = self.bump();
                self.named(m, N::Name, Some(n));
            }
            _ if self.kind() == K::Word && !self.reserved() => {
                let n = self.bump();
                if !ctx.guard && matches!(self.word(), "=>" | "->") {
                    self.arrow_of_lambda();
                    self.in_function(|p| p.result());
                    self.named(m, N::Lambda, Some(n));
                    return;
                }
                // A qualified path is a member chain until a construction body follows.
                self.named(m, N::Name, Some(n));
                while self.at(".") && self.token(1).kind == K::Word {
                    let op = self.bump();
                    let member = self.bump();
                    self.finish(m, N::Member, Some(member), Some(op));
                }
                if !ctx.stop_body {
                    // In a scene or prefab, `Type switch {}` names a component: its body is
                    // empty or holds `key: value` entries, which no switch arm looks like.
                    let component_name =
                        self.in_world && (self.look(2) == "}" || self.look(3) == ":");
                    let named = self.names(0)
                        && (component_name
                            || !matches!(
                                self.word(),
                                "switch" | "with" | "when" | "else" | "catch" | "as" | "in" | "at"
                            ))
                        && (self.look(1) == "{" || (self.look(1) == ":" && self.style_ahead(2)));
                    let styled = !ctx.stop_colon && self.at(":") && self.style_ahead(1);
                    if self.at("{") || named || styled {
                        let name = named.then(|| self.bump());
                        if self.at(":") {
                            // A preset has the one there that it builds on, `environment Storm: environments.rain { }`
                            // and `material Coat: materials.wool { }`.
                            let is_file = |kind: &&str| self.src[m.start..].starts_with(*kind);
                            let is_preset = name.is_some() && ["environment ", "material "].iter().any(is_file);
                            if !self.layout && !is_preset {
                                self.error("P004", "Styles are only supported on layout elements");
                            }
                            self.bump();
                            self.path();
                        }
                        self.body();
                        self.named(m, N::Construction, name);
                    }
                }
            }
            _ => {
                self.error("P003", "Expected an expression");
                if !self.boundary() && !matches!(self.word(), "else" | ":" | "=>") {
                    self.bump();
                }
                self.end(m, N::Error);
            }
        }
    }
    fn style_ahead(&self, mut i: usize) -> bool {
        if self.token(i).kind != K::Word {
            return false;
        }
        i += 1;
        while self.look(i) == "." && self.token(i + 1).kind == K::Word {
            i += 2;
        }
        self.look(i) == "{"
    }
    fn is_lambda(&self) -> bool {
        self.is_lambda_at(0)
    }
    fn is_lambda_at(&self, offset: usize) -> bool {
        let pos = self.pos + offset;
        self.closing(pos)
            .is_some_and(|i| matches!(self.look(i + 1 - self.pos), "=>" | "->"))
    }
    fn is_generic_call(&self) -> bool {
        self.generic_call(1)
    }
    /// Whether `<int>(` stands here, behind the name of a type.
    fn starts_type_args(&self) -> bool {
        let before = self.src[..self.last].bytes().rev();
        let first = before
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .last();
        first.is_some_and(|b| b.is_ascii_uppercase()) && self.generic_call(0)
    }
    fn generic_call(&self, from: usize) -> bool {
        if self.look(from) != "<" {
            return false;
        }
        let mut depth = 0usize;
        let mut i = from;
        loop {
            match self.look(i) {
                "<" => depth += 1,
                ">" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return self.look(i + 1) == "(";
                    }
                }
                "," | "." | "?" => {}
                // Anything but a name stands in a comparison, as in `N < 3 && 4 > (2)`.
                word if word.starts_with(|c: char| c.is_alphabetic() || c == '_') => {}
                _ => return false,
            }
            i += 1;
            if i > 16 {
                return false;
            }
        }
    }
    /// One of the two sides of a `try`, a value or a block.
    fn way(&mut self, ctx: Context) {
        if self.at("{") {
            self.block(false, true);
        } else {
            self.expression(0, Context { begins: false, ..ctx });
        }
    }
    /// `catch (error)`, and the name in it.
    fn caught(&mut self) -> Option<Span> {
        if self.look(1) != "(" {
            let form = "'catch' requires a name for the error, for example 'catch (error)'. Use 'else' to ignore it";
            self.old_word(Some("else"), form);
            self.bump();
            return None;
        }
        self.bump();
        let open = self.bump();
        let form = "Omit the type in 'catch (error)'. It is always 'Error'";
        // `catch (Exception e)` and `catch (e: Error)`.
        if self.kind() == K::Word && self.token(1).kind == K::Word {
            self.old_word(Some(""), form);
            self.bump();
        }
        let name = self.declaration_name();
        if self.at(":") {
            let start = self.span().start;
            while !self.boundary() {
                self.bump();
            }
            self.old(Span::new(start, self.last), Some(""), form);
        }
        self.close(")", open);
        name
    }
    pub(super) fn result(&mut self) {
        if self.at("{") {
            self.block(false, true);
        } else {
            let start = self.span().start;
            self.expr();
            self.assignment_from_habit(start);
        }
    }
    pub(super) fn arguments(&mut self) {
        if !self.at("(") {
            self.error("P003", "Expected arguments");
            return;
        }
        self.sequence(")", |p| {
            let m = p.mark();
            let name = if p.kind() == K::Word && p.look(1) == ":" {
                let n = p.bump();
                p.bump();
                Some(n)
            } else {
                None
            };
            p.expr();
            p.named(m, N::Argument, name);
        });
    }
    /// What stands in brackets behind a value, and the `to` in it.
    fn index(&mut self) -> (N, Option<Span>) {
        let open = self.bump();
        if !self.at("..") {
            self.bound();
        }
        let to = self.at_to().then(|| self.bump());
        let slice = to.is_some() || self.eat("..");
        if to.is_some() && (self.at("]") || self.begins_line()) {
            self.last_of_range(Context::default());
        } else if slice && !self.at("]") {
            self.bound();
        }
        self.close("]", open);
        (if slice { N::Slice } else { N::Index }, to)
    }
    fn bound(&mut self) {
        let m = self.mark();
        let caret = self.eat("^");
        self.expression(
            0,
            Context {
                stop_range: true,
                ..Context::default()
            },
        );
        if caret {
            self.end(m, N::FromEnd);
        }
    }
    fn arms(&mut self) {
        if !self.at("{") {
            self.error(
                "P003",
                "Expected the cases of the 'match' in braces, for example 'calm => 1,'",
            );
            return;
        }
        if self.look(1) == "}" {
            self.error(
                "P003",
                "A 'match' requires at least one case, for example 'calm => 1,'",
            );
        }
        self.sequence("}", |p| {
            let arm = p.mark();
            let has_arrow = p.case_from_habit();
            let mut patterns = 0;
            let mut turn = None;
            while p.goes_on(&mut turn) {
                p.arm_pattern();
                patterns += 1;
                if !(p.eat(",") || p.or_from_habit()) {
                    break;
                }
            }
            if patterns > 1 {
                p.nameless(arm.children);
            }
            if p.eat("when") || p.guard_from_habit() {
                p.expression(
                    0,
                    Context {
                        guard: true,
                        ..Context::default()
                    },
                );
            }
            if has_arrow {
                p.bump();
            } else if !p.arrow_of_arm_from_habit() {
                p.require("=>");
            }
            p.result();
            p.end(arm, N::Arm);
        });
    }
    /// What the value of a `match` is compared with.
    fn arm_pattern(&mut self) {
        let pattern = self.mark();
        if self.kind() == K::Word {
            self.path();
            if self.at("(") {
                self.sequence(")", |p| {
                    let m = p.mark();
                    let n = p.ident();
                    p.named(m, N::Name, n);
                });
            }
        } else {
            self.expression(
                10,
                Context {
                    guard: true,
                    ..Context::default()
                },
            );
            self.plain_value(pattern.children);
        }
        self.end(pattern, N::Pattern);
    }
    /// Says so if a case is worked out, or put together from others. Only what is written as one value is compared.
    fn plain_value(&mut self, first: usize) {
        let of = |id: u32| &self.nodes.list[id as usize];
        let Some(value) = self.pending.get(first).map(|&id| of(id)) else {
            return;
        };
        let below = || self.nodes.links.get(value.first as usize).map(|&id| of(id).kind);
        let is_plain = match value.kind {
            N::Literal | N::Interpolation | N::Error => true,
            N::Unary => value.operator.span().and_then(|span| span.text(self.src)) == Some("-") && below() == Some(N::Literal),
            _ => false,
        };
        if !is_plain {
            self.errors.push(Diagnostic::new(
                "P004",
                value.span(),
                "A pattern must be a value such as `3` or `\"a\"`, a name or `_`. Use `_ when …` for a condition",
            ));
        }
    }
    /// Which of several cases it was isn't known behind the arrow, so none can name what it holds.
    fn nameless(&mut self, first: usize) {
        let nodes = &self.nodes;
        let of = |id: u32| {
            let node = &nodes.list[id as usize];
            nodes.links[node.first as usize..][..node.count as usize]
                .iter()
                .copied()
        };
        let names = self.pending[first..]
            .iter()
            .flat_map(|&pattern| of(pattern).skip(1));
        let spans = names.filter_map(|id| nodes.list[id as usize].name.span());
        let named = spans
            .into_iter()
            .find(|span| span.text(self.src) != Some("_"));
        if let Some(span) = named {
            self.errors.push(Diagnostic::new(
                "P004",
                span,
                "Several cases in one arm can't bind values. Use `_`, or a separate arm for each case",
            ));
        }
    }
    fn interpolation(&mut self) {
        let m = self.mark();
        self.bump();
        while matches!(self.kind(), K::Text | K::HoleStart) {
            let h = self.mark();
            let token = self.token(0);
            self.bump();
            if token.kind == K::HoleStart {
                self.expr();
                self.format_from_habit();
                if self.kind() == K::HoleEnd {
                    self.bump();
                } else if !self.eof() {
                    self.missing("}", Some(token.span()));
                }
                self.end(h, N::Hole);
            }
        }
        if self.kind() == K::InterpolationEnd {
            self.bump();
        }
        self.end(m, N::Interpolation);
    }
}
