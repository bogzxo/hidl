//! Code that does nothing: a value that nobody takes, a name that nobody reads and a line that is never reached. A program
//! runs with them, so these are warnings.
use super::*;

/// The library's modules whose functions only work something out.
const CALCULATE: [&str; 4] = ["list", "text", "math", "color"];

/// What a declaration is needed for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Asked {
    Never,
    ToGetAValue,
    ForItsValue,
}

impl Fits<'_, '_> {
    /// Looks through the file.
    pub(super) fn idle(&mut self) {
        // Nobody can change what the engine adds itself.
        if self.is_of_engine((self.file, 0)) {
            return;
        }
        let ast = self.ast();
        let mut asked = vec![Asked::Never; ast.nodes.len()];
        let mut gets = vec![false; ast.nodes.len()];
        for node in ast.nodes.iter().filter(|node| node.kind == N::Assignment) {
            if let Some(&to) = node.children.first() {
                gets[to] = true;
            }
        }
        for (&(_, id), &slot) in self.refs.range((self.file, 0)..(self.file + 1, 0)) {
            let binding = self.res.binding(slot);
            if binding.site.file == self.file {
                let asked = &mut asked[binding.node];
                *asked = (*asked).max(if gets[id] { Asked::ToGetAValue } else { Asked::ForItsValue });
            }
        }
        for &id in &ast.nodes[ast.root].children {
            self.look(id, false, &asked);
        }
    }

    /// `gives` whether the function around has to give a value, and `asked` what is done with each declaration.
    fn look(&mut self, id: NodeId, gives: bool, asked: &[Asked]) {
        let ast = self.ast();
        let node = self.node(id);
        let gives = match node.kind {
            N::Function => self.written((self.file, id)).is_some(),
            N::Lambda => false,
            _ => gives,
        };
        match node.kind {
            N::Statement => {
                if let &[value] = nulls::parts(ast, id) {
                    self.goes_nowhere(value, None);
                }
            }
            N::Block => self.lines(&node.children, gives, asked),
            N::Try if let Some(name) = node.name
                && asked[id] == Asked::Never
                && !self.text(Some(name)).starts_with('_')
                && let [operand, _] = node.children[..] =>
            {
                let name = self.text(Some(name));
                let from = self.node(operand).span.end;
                let end = node.name.map_or(from, |name| name.end);
                let word = from + ast.source()[from..end].find("catch").unwrap_or(0);
                let close = end + ast.source()[end..].find(')').map_or(0, |at| at + 1);
                let site = Site { file: self.file, span: Span { start: word, end: close } };
                let message = format!("Nothing reads `{name}`. Write `else` in place of `catch ({name})`.");
                self.found.push(site.warning("W008", message).instead("else".into()));
            }
            N::For | N::While => {
                if let Some(&body) = node.children.last() {
                    self.ends_with_nothing(body, gives);
                }
            }
            _ => {}
        }
        for &child in &node.children {
            self.look(child, gives, asked);
        }
    }

    fn lines(&mut self, lines: &[NodeId], gives: bool, asked: &[Asked]) {
        let ast = self.ast();
        if let Some((_, rest)) = lines.split_last() {
            for &line in rest {
                if self.node(line).kind == N::If {
                    self.ends_with_nothing(line, gives);
                }
            }
        }
        // A function may stand behind the `return` of the one it belongs to.
        let mut behind = lines.iter().skip_while(|&&line| !leaves(ast, line)).skip(1);
        if let Some(&line) = behind.find(|&&line| self.node(line).kind != N::Function) {
            let message = "This line is never reached, because what stands above it always leaves.";
            self.found.push(self.site(line).warning("W009", message));
        } else if let Some(line) = self.behind_the_end(lines) {
            let message = "This line is never reached. `destroy(me)` ends the behaviour with this tick, and the `await` above waits \
                           for a later one. Wait first, or put this line in front of `destroy(me)`.";
            self.found.push(self.site(line).warning("W009", message));
        }
        for &line in lines {
            let node = self.node(line);
            let name = self.text(node.name);
            if !matches!(node.kind, N::Let | N::Var)
                || name.is_empty()
                || name.starts_with('_')
                || asked[line] == Asked::ForItsValue
            {
                continue;
            }
            let span = node.name.expect("it has a name");
            let site = Site { file: self.file, span };
            self.found.push(match asked[line] {
                Asked::Never => {
                    let message = format!("Nothing reads `{name}`. Take it away, or call it `_{name}` if that is meant.");
                    site.warning("W008", message).instead(format!("_{name}"))
                }
                _ => site.warning("W008", format!("`{name}` gets values, and nothing reads them.")),
            });
        }
    }

    /// The first line behind a `destroy(me)` and a wait, which the behaviour doesn't live to see.
    fn behind_the_end(&self, lines: &[NodeId]) -> Option<NodeId> {
        let ast = self.ast();
        let only = |line: NodeId| match nulls::parts(ast, line) {
            &[value] if self.node(line).kind == N::Statement => Some((value, nulls::parts(ast, value))),
            _ => None,
        };
        let ends = lines.iter().position(|&line| {
            let Some((call, &[callee, _])) = only(line) else { return false };
            let is_it = self.node(call).kind == N::Call && self.spelled(call).split_whitespace().collect::<String>() == "destroy(me)";
            is_it && self.target(callee).is_none()
        })?;
        // Other tasks may be over already, and then their `await` doesn't wait.
        let waits = lines[ends..].iter().position(|&line| {
            let Some((wait, &[time])) = only(line) else { return false };
            self.node(wait).kind == N::Unary && self.text(self.node(wait).operator) == "await" && self.is_time(time)
        })?;
        let mut behind = lines[ends + waits..].iter().skip(1);
        behind.find(|&&line| self.node(line).kind != N::Function).copied()
    }

    /// The blocks of an `if` or a loop whose value nobody takes.
    fn ends_with_nothing(&mut self, id: NodeId, gives: bool) {
        let ast = self.ast();
        match self.node(id).kind {
            N::If => nulls::parts(ast, id).iter().skip(1).for_each(|&way| self.ends_with_nothing(way, gives)),
            N::Block => match self.node(id).children.last() {
                Some(&last) if self.node(last).kind == N::Tail => {
                    if let &[value] = nulls::parts(ast, last) {
                        self.goes_nowhere(value, Some(gives));
                    }
                }
                Some(&last) if self.node(last).kind == N::If => self.ends_with_nothing(last, gives),
                _ => {}
            },
            _ => {}
        }
    }

    pub(super) fn site(&self, id: NodeId) -> Site {
        Site { file: self.file, span: self.node(id).span }
    }

    /// Says so if working out `id` does nothing else. `gives` is there at the end of a block, and says whether the function
    /// around has to give a value.
    fn goes_nowhere(&mut self, id: NodeId, gives: Option<bool>) {
        let c = nulls::parts(self.ast(), id);
        match self.node(id).kind {
            N::Group if c.len() == 1 => return self.goes_nowhere(c[0], gives),
            // Both may do something, or one of them.
            N::Conditional if c.len() == 3 => return c[1..].iter().for_each(|&way| self.goes_nowhere(way, gives)),
            // The first may be there to find out whether it fails.
            N::Try if c.len() == 2 => return,
            _ => {}
        }
        // The check of tests asks for an `assert` there.
        if crate::tests::is_question(self.ast(), id) && crate::tests::is_in_one(self.ast(), self.node(id).span) {
            return;
        }
        if self.is_time(id) {
            let time = self.spelled(id).trim();
            let message = format!("Without `await` this holds nothing up. `await {time}` waits.");
            let warning = self.site(id).warning("W007", message).instead(format!("await {time}"));
            return self.found.push(warning);
        }
        if !self.only_gives(id) {
            return;
        }
        let shown = self.spelled(id).trim();
        let is_short = shown.len() <= 40 && !shown.contains('\n');
        let warning = |message: String| self.site(id).warning("W007", message);
        let warning = match (self.node(id).kind, gives) {
            (N::Call, _) => {
                let name = self.spelled(c[0]).rsplit('.').next().unwrap_or_default();
                warning(format!("`{name}` changes nothing. It gives a value, and nothing takes that here."))
            }
            (N::With, _) => {
                let old = self.spelled(c[0]);
                let warning = warning("`with` makes a new value and leaves the old one as it is. Nothing takes the new one here.".into());
                match self.target(c[0]).is_some_and(|place| self.kind(place) == N::Var) {
                    true if is_short => warning.instead(format!("{old} = {shown}")),
                    _ => warning,
                }
            }
            (N::Binary, None) if self.text(self.node(id).operator) == "==" && self.can_change(c[0]) => {
                let (to, value) = (self.spelled(c[0]), self.spelled(c[1]));
                let message = format!("`==` compares, and nothing asks for the answer here. `{to} = {value}` gives `{to}` the value.");
                warning(message).instead(format!("{to} = {value}"))
            }
            (N::Name | N::Member, _) if self.is_function(id) => {
                warning(format!("`{shown}` is a function, and only `{shown}()` calls it.")).instead(format!("{shown}()"))
            }
            (_, Some(true)) if is_short => {
                let message = format!("Nothing takes this value, because more lines follow the block. `return {shown};` gives it back.");
                warning(message).instead(format!("return {shown};"))
            }
            _ => warning("Nothing takes this value, so the line does nothing.".into()),
        };
        self.found.push(warning);
    }

    /// Whether `id` is a time that is written there, such as `1s` or `30fr`.
    pub(super) fn is_time(&self, id: NodeId) -> bool {
        let spelled = self.spelled(id).trim();
        self.node(id).kind == N::Literal && spelled.ends_with(['s', 'r']) && spelled.starts_with(|c: char| c.is_ascii_digit())
    }

    fn can_change(&self, id: NodeId) -> bool {
        match self.node(id).kind {
            N::Name => self.target(id).is_some_and(|place| matches!(self.kind(place), N::Var | N::Field)),
            N::Member | N::Index => true,
            _ => false,
        }
    }

    fn is_function(&self, id: NodeId) -> bool {
        self.target(id).is_some_and(|place| self.kind(place) == N::Function)
    }

    /// Whether working it out changes nothing, reaches nothing and waits for nothing. What isn't certain does something.
    fn only_gives(&mut self, id: NodeId) -> bool {
        let node = self.node(id);
        let c = nulls::parts(self.ast(), id);
        match node.kind {
            // `_ => null` is how a `match` does nothing.
            N::Literal => self.spelled(id) != "null",
            N::Name
            | N::Member
            | N::Interpolation
            | N::Range
            | N::Index
            | N::Slice
            | N::Cast
            | N::Is
            | N::With
            | N::List
            | N::Tuple
            | N::Lambda => true,
            N::Unary => self.text(node.operator) != "await",
            // The right side runs or doesn't, by what the left one says.
            N::Binary if matches!(self.text(node.operator), "&&" | "||" | "??") => {
                c.last().is_some_and(|&right| self.only_gives(right))
            }
            // `total == add(3)` is a slip for `=`. In `add(3) > 0` the call does something.
            N::Binary if self.text(node.operator) == "==" && self.can_change(c[0]) => true,
            N::Binary | N::CompareChain => c.iter().all(|&side| self.only_gives(side)),
            // A class may do something when an object of it is made.
            N::Construction => c.first().and_then(|&name| self.target(name)).is_some_and(|place| self.kind(place) == N::Shape),
            N::Call => c.first().is_some_and(|&callee| self.only_calculates(callee)),
            _ => false,
        }
    }

    /// Whether a call of this works something out and does nothing else.
    fn only_calculates(&mut self, callee: NodeId) -> bool {
        if let Some(place) = self.target(callee) {
            return self.kind(place) == N::Shape;
        }
        let spelled = self.spelled(callee);
        if self.node(callee).kind == N::Name {
            return library::MATH.iter().any(|(name, _)| *name == spelled);
        }
        if self.node(callee).kind != N::Member {
            return false;
        }
        if self.is_library(callee) {
            let path = spelled.strip_prefix("core.").or_else(|| spelled.strip_prefix("std.")).unwrap_or(spelled);
            let is_one = path.split_once('.').is_some_and(|(module, _)| CALCULATE.contains(&module));
            return is_one && library::signature(path).is_some();
        }
        // What the function that they take does isn't looked at.
        let name = self.text(self.node(callee).name);
        let is_of_a_list = matches!(name, "sort_by" | "filter" | "min_by" | "max_by" | "any" | "all" | "find");
        let below = self.node(callee).children[0];
        is_of_a_list && {
            let of = self.quietly(self.file, |fits| Some(fits.expr(below, None)));
            matches!(of, List(_))
        }
    }
}
