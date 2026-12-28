//! The range of what is declared, `current: int in 0 to max`: whether it can hold what it is for, whether a number that
//! somebody writes lies in it, and whether finding out its ends does nothing else.
use super::*;
use crate::{
    gameplay::schema,
    limits::{self, Amount, Part, Range},
};

/// The functions of a list or a map that change it.
const CHANGE: [&str; 5] = ["push", "insert", "remove", "pop", "clear"];

/// Something in the end of a range that is more than a question.
struct Does {
    /// Where it stands, and what is written there.
    at: Span,
    what: String,
    why: &'static str,
}

const WAITS: &str = "waits";
const CHANGES: &str = "changes something";
const CHANCE: &str = "gives something else each time";
const OUTSIDE: &str = "reaches out of the program";
const MAKES: &str = "makes an object";
const ENDS_OF_A_CASE: &str = "The ends of a range in a union are numbers, or a `const` with one.";
const UNKNOWN: &str = "calls what a variable holds, and nobody knows what that does";

impl Fits<'_, '_> {
    fn amount(&self, place: Place) -> Option<Amount> {
        limits::known_amount(self.res, place, &|place| self.refs.get(&place).copied())
    }

    /// Looks at the range of what `place` declares, or of what a function gives.
    pub(super) fn ruled(&mut self, place: Place) {
        let ast = &self.of(place.0).ast;
        let Some(range) = self.res.limits(place) else { return };
        let node = &ast.nodes[place.1];
        let error = |id: NodeId, message: String| Site { file: place.0, span: ast.nodes[id].span }.error("T010", message);
        let Some(limits) = ast.limits(place.1) else {
            // It comes with a type alias, and what is wrong with the range itself is said there.
            let Some(ty) = children(ast, place.1, N::Type).next() else { return };
            let is_known = || self.range_of(place).is_some_and(|known| {
                let (first, last) = self.of(range.0).ast.ends(range.1);
                first.is_some() == known.first.is_some() && last.is_some() == known.last.is_some()
            });
            let message = match self.never_looked_at(place) {
                None if self.is_in_union(place) && !is_known() => Some(ENDS_OF_A_CASE.to_owned()),
                message => message,
            };
            if let Some(message) = message {
                let name = bases::text(ast, Some(ast.nodes[ty].span)).trim().to_owned();
                let own = self.written(place).map_or_else(String::new, |own| self.name(&own));
                self.found.push(error(ty, format!("`{name}` comes with a range. {message} Without one it is `{own}`.")));
            }
            return;
        };
        if let Some(message) = self.never_looked_at(place) {
            return self.found.push(error(limits, message));
        }
        let ty = match self.written(place) {
            Some(Maybe(some)) => (*some).clone(),
            ty => ty.unwrap_or(Any),
        };
        let is_ruled = |ty: &Ty| matches!(ty, One(name) if is_number(name));
        let measure = self.measure(place);
        if !is_ruled(&ty) && measure.is_none() {
            let what = match node.kind {
                N::Function => "what the function gives".to_owned(),
                _ => format!("'{}'", bases::text(ast, node.name)),
            };
            let holds = match &ty {
                List(item) | Map(item) => is_ruled(item),
                Tuple(items) => items.iter().any(is_ruled),
                _ => false,
            };
            let instead = if holds { " Make a struct with a field that has the range, and take a list of those." } else { "" };
            let message = format!("A range is for one number, and {what} is {}.{instead}", self.name(&ty));
            return self.found.push(error(limits, message));
        }
        let (first, last) = ast.ends(limits);
        for end in [first, last].into_iter().flatten() {
            self.fits(end, &ty);
            let unit = self.amount((place.0, end)).and_then(|amount| limits::type_of(amount.unit));
            if let Some(unit) = unit.filter(|&unit| measure != Some(unit)) {
                let own = measure.map_or_else(|| self.name(&ty), str::to_owned);
                return self.found.push(error(end, format!("Expected {own}, found {unit}.")));
            }
            if let Some((name, message)) = self.never_there(place, end) {
                return self.found.push(error(name, message));
            }
        }
        if let Some(range) = self.range_of(place).filter(|range| range.is_empty()) {
            let text = |end: Option<NodeId>| end.map_or("", |end| bases::text(ast, Some(ast.nodes[end].span)).trim());
            let (first, last) = (text(first), text(last));
            let sign = if range.takes_last { " to " } else { ".." };
            let message = format!("Nothing lies in `{first}{sign}{last}`. The smaller number stands in front.");
            let error = error(limits, message);
            let is_turned = range.first != range.last;
            self.found.push(match is_turned {
                true => error.instead(format!("in {last}{sign}{first}")),
                false => error,
            });
        }
    }

    /// Looks at a rule of a function or of a type, `requires amount > 0 when this.is_open`.
    pub(super) fn rule(&mut self, of: Place, id: NodeId) {
        let ast = self.ast();
        let Some(rule) = ast.rule(id) else { return };
        let word = ast.nodes[id].operator.unwrap_or(ast.nodes[id].span);
        let error = |span: Span, code, message: String| Site { file: of.0, span }.error(code, message);
        if rule.word == "requires" && let Some(message) = self.never_looked_at(of) {
            return self.found.push(error(word, "T010", message));
        }
        // Another class can only take over what doesn't need the function that it stands in.
        let is_replaced = rule.word != "invariant" && ["open", "abstract", "override"].iter().any(|word| bases::has_word(ast, &ast.nodes[of.1], word));
        if rule.word == "invariant" || is_replaced {
            for name in nulls::within(ast, id) {
                if let Some(message) = self.no_part_of(of.0, name, is_replaced) {
                    self.found.push(error(ast.nodes[name].span, "T025", message));
                    return;
                }
            }
        }
        if is_replaced
            && let Some(lambda) = nulls::within(ast, id).find(|&part| ast.nodes[part].kind == N::Lambda)
        {
            let message = format!(
                "The function that replaces `{}` has to keep this rule, and it can't take over a function that stands in it. Give \
                 that one a name of its own, and call it here.",
                bases::text(ast, ast.nodes[of.1].name)
            );
            self.found.push(error(ast.nodes[lambda].span, "T025", message));
        }
        let around = std::mem::replace(&mut self.promises, rule.word == "ensures");
        for part in rule.guard.into_iter().chain([rule.condition]) {
            self.fits(part, &BOOL);
        }
        self.promises = around;
    }

    /// Why a name in an `invariant` is none that an object of the type has. A rule of a function can name more.
    fn no_part_of(&self, file: usize, name: NodeId, is_of_function: bool) -> Option<String> {
        let ast = &self.of(file).ast;
        let (of, declared) = self.meant((file, name)).filter(|_| matches!(ast.nodes[name].kind, N::Name | N::Member))?;
        let home = &self.of(of).ast;
        let text = bases::text(ast, Some(ast.nodes[name].span)).trim();
        let node = &home.nodes[declared];
        if node.kind == N::Var && home.is_top(declared) && !is_of_function {
            return Some(format!("`{text}` is a variable that all share, and nobody looks at the object when it changes. An `invariant` only names what belongs to the object."));
        }
        let owner = || home.nodes.iter().position(|owner| owner.kind == N::Class && owner.children.contains(&declared));
        if node.kind == N::Parameter && owner().is_some_and(|owner| !home.is_behaviour(owner)) {
            return Some(format!(
                "`{text}` is only there while the object is made. Keep it in a field, as in `let its_{text} = {text};`, and write \
                 `this.its_{text}` here."
            ));
        }
        None
    }

    /// `old(count)`, the value from before. What the function could change in there would be the same thing afterwards.
    pub(super) fn from_before(&mut self, given: &[NodeId]) -> Ty {
        let Some(given) = given.first().and_then(|&given| self.node(given).children.last()) else { return Any };
        let ty = self.expr(*given, None);
        let text = bases::text(self.ast(), Some(self.node(*given).span)).trim();
        let is_object = |ty: &Ty| matches!(ty, Made(place, _) if self.kind(*place) == N::Class);
        let bare = match &ty {
            Maybe(some) => &**some,
            ty => ty,
        };
        let message = match bare {
            List(_) | Map(_) => format!("`old({text})` would be the same {} as afterwards. Take what you compare, as in `old({text}.length)`.", if matches!(bare, List(_)) { "list" } else { "map" }),
            ty if is_object(ty) => format!("`old({text})` would be the same object as afterwards. Take the value of it that you compare, as in `old({text}.count)`."),
            _ => return ty,
        };
        self.found.push(self.site(*given).error("T010", message));
        Any
    }

    /// The type of a number with a unit, if this holds one. The check knows nothing more about those.
    fn measure(&self, (file, id): Place) -> Option<&'static str> {
        let f = self.of(file);
        let ty = children(&f.ast, id, N::Type).next().map(|ty| f.type_text(f.ast.nodes[ty].span));
        let ty = ty?.trim_end_matches('?').trim_end();
        ["duration", "frames", "angle", "length", "percent"].into_iter().find(|measure| *measure == ty)
    }

    /// Whether this is a value of a case of a union.
    fn is_in_union(&self, (file, id): Place) -> bool {
        self.of(file).ast.nodes.iter().any(|owner| owner.kind == N::Variant && owner.children.contains(&id))
    }

    /// A name in the end of a range that means nothing where the range is looked at.
    fn never_there(&self, (file, id): Place, end: NodeId) -> Option<(NodeId, String)> {
        let ast = &self.of(file).ast;
        let owner = ast.nodes.iter().position(|owner| owner.children.contains(&id))?;
        match (ast.nodes[owner].kind, ast.nodes[id].kind) {
            // It is made and never changes, and a file that is read knows no names.
            (N::Variant, _) => self.amount((file, end)).is_none().then(|| {
                (end, ENDS_OF_A_CASE.to_owned())
            }),
            (N::Class, N::Let | N::Var | N::Const) if !ast.is_behaviour(owner) => {
                let named = nulls::within(ast, end).find(|&name| {
                    let of = self.meant((file, name));
                    of.is_some_and(|(of, parameter)| of == file && ast.nodes[owner].children.contains(&parameter) && ast.nodes[parameter].kind == N::Parameter)
                })?;
                let name = bases::text(ast, Some(ast.nodes[named].span)).trim();
                let message = format!(
                    "`{name}` is only there while the object is made. Keep it in a field, as in `let its_{name} = {name};`, and \
                     write `this.its_{name}` here."
                );
                Some((named, message))
            }
            _ => None,
        }
    }

    /// Why nobody would ever look at the range, if it is so.
    fn never_looked_at(&self, (file, id): Place) -> Option<String> {
        let ast = &self.of(file).ast;
        let node = &ast.nodes[id];
        let of = match node.kind {
            N::Parameter => (0..ast.nodes.len()).find(|&of| ast.nodes[of].children.contains(&id))?,
            _ => id,
        };
        let name = bases::text(ast, ast.nodes[of].name);
        let is_function = ast.nodes[of].kind == N::Function;
        if ast.nodes[of].kind == N::Event {
            return Some(format!("Nothing looks at the range of what `{name}` hands over. Give one to the parameter of a function that listens."));
        }
        if !is_function {
            return None;
        }
        let is_part = |&&child: &&NodeId| matches!(ast.nodes[child].kind, N::Parameter | N::Type | N::Limits | N::Rule | N::TypeParameter | N::Annotation);
        if ast.nodes[of].children.last().is_none_or(|last| is_part(&last)) {
            return Some(format!("`{name}` has no body here, so nothing looks at a range. The functions that stand for it can have one."));
        }
        let is_hook = bases::text(ast, ast.nodes[of].operator) == "on";
        let is_called = || schema::is_event(name) && ast.nodes.iter().any(|class| class.children.contains(&of) && class.kind == N::Class);
        (is_hook || is_called()).then(|| {
            let name = if is_hook { format!("on {name}") } else { name.to_owned() };
            format!("The engine calls `{name}`, and no script could be wrong about what it gives. Ask with an `if` in there.")
        })
    }

    /// The range of a declaration. An end that isn't known before the program runs is open here.
    fn range_of(&self, (file, id): Place) -> Option<Range> {
        let (file, limits) = self.res.limits((file, id))?;
        let ast = &self.of(file).ast;
        let (first, last) = ast.ends(limits);
        let amount = |end: Option<NodeId>| self.amount((file, end?));
        Some(Range { first: amount(first), last: amount(last), takes_last: ast.takes_last(limits) })
    }

    /// Says so if a number that stands at `id` lies outside of the range of `place`, which gets it.
    pub(super) fn lies_in(&mut self, id: NodeId, place: Place) {
        let (file, to) = place;
        let ast = &self.of(file).ast;
        let Some((home, limits)) = self.res.limits(place) else { return };
        let ruled = &self.of(home).ast;
        let (own, node) = (self.ast(), self.node(id));
        let c = nulls::parts(own, id);
        let ways: Vec<NodeId> = match node.kind {
            N::Group | N::Tail if c.len() == 1 => c.to_vec(),
            N::Block => {
                let last = c.last().copied();
                last.filter(|&last| matches!(self.node(last).kind, N::Tail | N::If | N::Switch)).into_iter().collect()
            }
            N::If | N::Conditional if c.len() == 3 => c[1..].to_vec(),
            N::Try if c.len() == 2 => c.to_vec(),
            N::Binary if self.text(node.operator) == "??" => c.to_vec(),
            N::Switch => c.iter().skip(1).filter_map(|&arm| Some(own.arm(arm)?.result)).collect(),
            _ => vec![],
        };
        for way in ways {
            self.lies_in(way, place);
        }
        let Some(value) = self.amount((self.file, id)).filter(|_| node.kind != N::Group) else { return };
        let Some(range) = self.range_of(place).filter(|range| !range.is_empty() && !range.has(value)) else { return };
        let (first, last) = ruled.ends(limits);
        let is_known = first.is_some() == range.first.is_some() && last.is_some() == range.last.is_some();
        // While nothing lies in the range, it may have what it begins with.
        if !is_known && ast.given(to).and_then(|given| self.amount((file, given))) == Some(value) {
            return;
        }
        let shown = |end: Option<NodeId>, amount: Option<Amount>| amount.filter(|_| end.is_some_and(|end| limits::amount(ruled, end).is_none()));
        let ends = [shown(first, range.first), shown(last, range.last)];
        let name = bases::text(ast, ast.nodes[to].name);
        let name = match ast.nodes[to].kind {
            N::Function if name.is_empty() => "What the function gives".to_owned(),
            N::Function => format!("The result of {name}"),
            _ => format!("'{name}'"),
        };
        let message = limits::told(limits::outside(ruled, limits, &name, ends, Part::Value(value)));
        let mut error = self.site(id).error("T010", message);
        if home != self.file || ast.given(to) != Some(id) {
            error.related.push(Site { file: home, span: ruled.nodes[limits].span });
        }
        self.found.push(error);
    }

    /// Looks through the ends of all ranges for one that does something. This comes behind everything else, once every call is
    /// known.
    pub(super) fn only_ask(&mut self) {
        let mut found = vec![];
        for (file, f) in self.res.files.iter().enumerate() {
            if self.res.part.as_ref().is_some_and(|part| part.file != file) || self.is_of_engine((file, 0)) {
                continue;
            }
            for (id, _) in f.ast.nodes.iter().enumerate().filter(|(_, node)| node.kind == N::Limits) {
                for &end in &f.ast.nodes[id].children {
                    let Some(does) = self.does((file, end), None, &mut BTreeSet::new()) else { continue };
                    let message = format!(
                        "The end of a range only asks, and `{}` {}. Put the number into a variable first, and name that here.",
                        does.what, does.why
                    );
                    found.push(Site { file, span: does.at }.error("T025", message));
                }
            }
            for (id, rule) in (0..f.ast.nodes.len()).filter_map(|id| Some((id, f.ast.rule(id)?))) {
                let does = f.ast.nodes[id].children.iter().find_map(|&part| self.does((file, part), None, &mut BTreeSet::new()));
                let Some(does) = does else { continue };
                let message = format!(
                    "Behind `{}` the program only asks, because a published game leaves it out, and `{}` {}. Ask for something that is \
                     there already.",
                    rule.word, does.what, does.why
                );
                found.push(Site { file, span: does.at }.error("T025", message));
            }
            for (id, node) in f.ast.nodes.iter().enumerate().filter(|(_, node)| node.kind == N::Assert) {
                // Only a test may do something there, as a published game has none.
                let Some(&condition) = nulls::parts(&f.ast, id).first().filter(|_| !crate::tests::is_in_one(&f.ast, node.span)) else { continue };
                let Some(does) = self.does((file, condition), None, &mut BTreeSet::new()) else { continue };
                if matches!(does.why, WAITS | CHANGES | CHANCE) {
                    let message = format!(
                        "What stands behind `assert` only asks, because a published game leaves the line out, and `{}` {}. Put what it \
                         gives into a variable first, and ask for that here.",
                        does.what, does.why
                    );
                    found.push(Site { file, span: does.at }.error("T025", message));
                }
            }
        }
        self.found.extend(found);
    }

    /// The first thing in there that does more than give a value, as far as that is sure. `within` is the function that it is
    /// a part of, whose own variables nobody else sees.
    fn does(&self, (file, id): Place, within: Option<Place>, seen: &mut BTreeSet<Place>) -> Option<Does> {
        let ast = &self.of(file).ast;
        let node = &ast.nodes[id];
        let c = nulls::parts(ast, id);
        let why = match node.kind {
            // It does something when it is called.
            N::Function => return None,
            N::Unary if bases::text(ast, node.operator) == "await" => Some(WAITS),
            N::Assignment => (!c.first().is_some_and(|&to| self.is_own((file, to), within))).then_some(CHANGES),
            N::Construction | N::Object => {
                let of = c.first().and_then(|&name| self.meant((file, name)));
                of.filter(|&of| self.kind(of) == N::Class).map(|_| MAKES)
            }
            N::Call => self.call_does((file, id), within, seen),
            _ => None,
        };
        if let Some(why) = why {
            let what = bases::text(ast, Some(node.span)).split_whitespace().collect::<Vec<_>>().join(" ");
            return Some(Does { at: node.span, what, why });
        }
        node.children.iter().find_map(|&child| self.does((file, child), within, seen))
    }

    fn meant(&self, place: Place) -> Option<Place> {
        let binding = self.res.binding(*self.refs.get(&place)?);
        Some((binding.site.file, binding.node))
    }

    /// Whether this is a variable of the function `within`, or a part of a list that the function made itself.
    fn is_own(&self, (file, id): Place, within: Option<Place>) -> bool {
        let ast = &self.of(file).ast;
        let (mut at, mut is_part) = (id, false);
        while matches!(ast.nodes[at].kind, N::Member | N::Index | N::Group) && !self.refs.contains_key(&(file, at)) {
            is_part |= ast.nodes[at].kind != N::Group;
            at = ast.nodes[at].children[0];
        }
        let (Some((of, declared)), Some((around, function))) = (self.meant((file, at)), within) else { return false };
        let ast = &self.of(of).ast;
        let (node, function) = (&ast.nodes[declared], &self.of(around).ast.nodes[function]);
        let is_inside = of == around && function.span.start <= node.span.start && node.span.end <= function.span.end;
        let is_new = || {
            let given = ast.given(declared).map(|given| ast.nodes[given].kind);
            matches!(node.kind, N::Let | N::Var) && matches!(given, Some(N::List | N::Object | N::Construction | N::Tuple | N::With))
        };
        is_inside && (!is_part || is_new())
    }

    fn call_does(&self, (file, call): Place, within: Option<Place>, seen: &mut BTreeSet<Place>) -> Option<&'static str> {
        let ast = &self.of(file).ast;
        let &callee = ast.nodes[call].children.first()?;
        let node = &ast.nodes[callee];
        if let Some(function) = self.calls.get(&(file, call)).copied().or_else(|| self.plainly_called((file, call))) {
            return self.function_does(function, seen);
        }
        if let Some(of) = self.meant((file, callee)) {
            return match self.kind(of) {
                N::Class => Some(MAKES),
                N::Let | N::Var | N::Const | N::Parameter | N::Field => Some(UNKNOWN),
                _ => None,
            };
        }
        let name = bases::text(ast, node.name.or(Some(node.span)));
        let of_engine = || schema::only_asks(name).filter(|asks| !asks).map(|_| CHANGES);
        if node.kind == N::Name {
            return match name {
                "read_line" => Some(OUTSIDE),
                "spawn" | "destroy" | "save" | "change_scene" | "quit" => Some(CHANGES),
                "load" => Some(OUTSIDE),
                _ => of_engine(),
            };
        }
        if node.kind != N::Member {
            return Some(UNKNOWN);
        }
        if let Some(path) = self.path_of_library((file, callee)) {
            return match path {
                path if path.starts_with("random.") => Some(CHANCE),
                path if library::is_outside(path) => Some(OUTSIDE),
                _ => None,
            };
        }
        // The type of what stands in front of the point isn't kept, so all that have the name have to agree.
        let named = self.res.files.iter().enumerate().flat_map(|(file, f)| {
            let is_it = move |id: &NodeId| f.ast.nodes[*id].kind == N::Function && bases::text(&f.ast, f.ast.nodes[*id].name) == name;
            (0..f.ast.nodes.len()).filter(is_it).map(move |id| (file, id))
        });
        let named: Vec<_> = named.filter(|&place| !self.is_of_engine(place)).collect();
        if !named.is_empty() {
            let does: Option<Vec<_>> = named.into_iter().map(|function| self.function_does(function, seen)).collect();
            return does.and_then(|does| does.first().copied());
        }
        if CHANGE.contains(&name) {
            return (!self.is_own((file, node.children[0]), within)).then_some(CHANGES);
        }
        of_engine()
    }

    /// `random.int` for `core.random.int`, if a member begins with a module of the library.
    pub(super) fn path_of_library(&self, (file, id): Place) -> Option<&str> {
        let ast = &self.of(file).ast;
        let mut head = id;
        while ast.nodes[head].kind == N::Member {
            head = ast.nodes[head].children[0];
        }
        let name = bases::text(ast, Some(ast.nodes[head].span)).trim();
        let is_one = ast.nodes[head].kind == N::Name
            && !self.refs.contains_key(&(file, head))
            && !self.res.effects.contains(&name)
            && (matches!(name, "core" | "std") || STD_MODULES.contains(&name));
        let path = bases::text(ast, Some(ast.nodes[id].span)).trim();
        is_one.then(|| path.strip_prefix("core.").or_else(|| path.strip_prefix("std.")).unwrap_or(path))
    }

    fn function_does(&self, function: Place, seen: &mut BTreeSet<Place>) -> Option<&'static str> {
        let ast = &self.of(function.0).ast;
        let node = &ast.nodes[function.1];
        if matches!(bases::text(ast, node.operator), "async" | "thread") {
            return Some(WAITS);
        }
        if self.is_of_engine(function) {
            return schema::only_asks(bases::text(ast, node.name)).filter(|asks| !asks).map(|_| CHANGES);
        }
        if node.kind == N::Class {
            return Some(MAKES);
        }
        if !seen.insert(function) {
            return None;
        }
        let does = node.children.iter().find_map(|&child| self.does((function.0, child), Some(function), seen));
        does.map(|does| does.why)
    }
}
