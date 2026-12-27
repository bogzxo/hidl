//! What a class builds on, and what it has from there.
use crate::packages::{Visibility, access};
use crate::{Diagnostic, File, Site, graph, shapes};
use hidl_syntax::{Ast, Node, NodeId, NodeKind as N, Span};
use std::collections::{BTreeMap, BTreeSet};

/// A declaration, by its file.
pub(crate) type Place = (usize, NodeId);

/// One of the names behind the `:` of a class.
pub(crate) struct Base {
    pub ty: NodeId,
    /// What stands in brackets behind it.
    pub values: Vec<NodeId>,
    pub place: Option<Place>,
}

/// A member that a class or an interface declares.
#[derive(Clone, Copy)]
pub(crate) struct Member<'a> {
    /// The class.
    pub of: Place,
    pub node: NodeId,
    pub name: &'a str,
    pub visibility: Visibility,
}

pub(crate) fn text(ast: &Ast, span: Option<Span>) -> &str {
    span.and_then(|span| span.text(ast.source())).unwrap_or("").trim()
}

fn node<'a>(files: &'a [File<'_>], (file, id): Place) -> &'a Node {
    &files[file].ast.nodes[id]
}

pub(crate) fn name<'a>(files: &'a [File<'_>], place: Place) -> &'a str {
    text(&files[place.0].ast, node(files, place).name)
}

pub(crate) fn is_behaviour(files: &[File<'_>], place: Place) -> bool {
    files[place.0].ast.is_behaviour(place.1)
}

/// Whether `word` stands before the declaration of a class or a member.
pub(crate) fn has_word(ast: &Ast, member: &Node, word: &str) -> bool {
    let head = Span { end: member.name.map_or(member.span.start, |name| name.start), ..member.span };
    ast.tokens_in(head).iter().any(|token| token.span.text(ast.source()) == Some(word))
}

pub(crate) fn is_open(files: &[File<'_>], place: Place) -> bool {
    let class = node(files, place);
    ["open", "abstract"].iter().any(|word| has_word(&files[place.0].ast, class, word))
}

pub(crate) fn has_body(ast: &Ast, function: NodeId) -> bool {
    let mut parts = ast.nodes[function].children.iter().map(|&c| ast.nodes[c].kind);
    parts.any(|kind| !matches!(kind, N::Parameter | N::Type | N::Limits | N::Rule | N::TypeParameter | N::Annotation))
}

/// The class or the interface that a type names where it stands in `file`.
fn meant(files: &[File<'_>], file: usize, ty: &str) -> Option<Place> {
    let path: String = ty.split('<').next()?.split_whitespace().collect();
    let (before, name) = path.rsplit_once('.').unwrap_or(("", &path));
    let mut found = vec![];
    for (index, f) in files.iter().enumerate() {
        for &id in &f.ast.nodes[f.ast.root].children {
            let node = &f.ast.nodes[id];
            if matches!(node.kind, N::Class | N::Interface) && text(&f.ast, node.name) == name {
                found.push((index, id));
            }
        }
    }
    if let &[one] = &found[..] {
        return Some(one);
    }
    // The nearest one, as for every other name.
    let namespace = |file: usize| named_by(&files[file], N::Namespace).into_iter().next().unwrap_or_default();
    let mut places: Vec<Box<dyn Fn(usize) -> bool>> = vec![];
    if before.is_empty() {
        places.push(Box::new(|of| of == file));
        let own = namespace(file);
        places.push(Box::new(move |of| !own.is_empty() && namespace(of) == own));
        let used = named_by(&files[file], N::Using);
        places.push(Box::new(move |of| used.contains(&namespace(of))));
        let imported = imports(&files[file]);
        places.push(Box::new(move |of| imported.contains(&files[of].path)));
    } else {
        places.push(Box::new(|of| {
            let whole = namespace(of);
            whole == before || whole.strip_suffix(before).is_some_and(|rest| rest.ends_with('.'))
        }));
    }
    places.iter().find_map(|fits| found.iter().copied().find(|&(of, _)| fits(of)))
}

/// The namespaces in the declarations of this kind.
fn named_by(f: &File<'_>, kind: N) -> Vec<String> {
    let of_kind = f.ast.nodes[f.ast.root].children.iter().map(|&id| &f.ast.nodes[id]).filter(|n| n.kind == kind);
    of_kind.filter_map(|n| Some(shapes::spelling(f, f.ast.nodes[*n.children.first()?].span))).collect()
}

fn imports(f: &File<'_>) -> Vec<String> {
    let nodes = f.ast.nodes[f.ast.root].children.iter().map(|&id| &f.ast.nodes[id]);
    let tokens = nodes.filter(|n| n.kind == N::Import).flat_map(|n| f.ast.tokens_in(n.span));
    let quoted = tokens.filter(|t| t.kind == hidl_syntax::TokenKind::String);
    quoted.filter_map(|t| graph::canonical(&f.path, &graph::decode(t.span.text(f.source)?)?)).collect()
}

/// Everything behind the `:` of a class or an interface.
pub(crate) fn bases(files: &[File<'_>], class: Place) -> Vec<Base> {
    let ast = &files[class.0].ast;
    let mut found: Vec<Base> = vec![];
    for &child in &node(files, class).children {
        match (ast.nodes[child].kind, found.last_mut()) {
            (N::Type, _) => {
                let place = meant(files, class.0, files[class.0].type_text(ast.nodes[child].span));
                found.push(Base { ty: child, values: vec![], place });
            }
            (N::Argument, Some(base)) => base.values.push(child),
            _ => {}
        }
    }
    found
}

/// The class that this one builds on.
pub(crate) fn base(files: &[File<'_>], class: Place) -> Option<Base> {
    let is_class = |base: &Base| {
        let class = |&place: &Place| node(files, place).kind == N::Class && !is_behaviour(files, place);
        base.place.as_ref().is_some_and(class)
    };
    bases(files, class).into_iter().find(is_class).filter(|_| !is_behaviour(files, class))
}

/// The classes below this one, the nearest first.
pub(crate) fn chain(files: &[File<'_>], class: Place) -> Vec<Place> {
    let mut found = vec![];
    let mut at = class;
    while let Some(next) = base(files, at).and_then(|base| base.place) {
        if next == class || found.contains(&next) {
            break;
        }
        found.push(next);
        at = next;
    }
    found
}

/// What a class or an interface declares itself.
pub(crate) fn members<'a>(files: &'a [File<'_>], of: Place) -> Vec<Member<'a>> {
    let f = &files[of.0];
    // Whoever has an entity reads what its behaviours have.
    let closed = node(files, of).kind == N::Class && !is_behaviour(files, of);
    let mut visibility = if closed { Visibility::Private } else { Visibility::Public };
    let mut found = vec![];
    for &child in &node(files, of).children {
        let member = &f.ast.nodes[child];
        match member.kind {
            N::Access => visibility = access(f, child),
            N::Field | N::Let | N::Var | N::Const | N::Function | N::Event => {
                let name = text(&f.ast, member.name);
                if !name.is_empty() && text(&f.ast, member.operator) != "on" {
                    found.push(Member { of, node: child, name, visibility });
                }
            }
            _ => {}
        }
    }
    found
}

/// What stands in the brackets behind the name of a behaviour. It is a field like the others, and of a class it isn't.
pub(crate) fn given<'a>(files: &'a [File<'_>], of: Place) -> impl Iterator<Item = (NodeId, &'a str)> {
    let ast = &files[of.0].ast;
    let children = node(files, of).children.iter().copied().filter(move |_| is_behaviour(files, of));
    let given = children.filter(|&child| ast.nodes[child].kind == N::Parameter);
    given.map(|child| (child, text(ast, ast.nodes[child].name))).filter(|(_, name)| !name.is_empty())
}

/// What a class has from the classes it builds on. Of a function that was replaced this is the last one.
pub(crate) fn inherited<'a>(files: &'a [File<'_>], class: Place) -> BTreeMap<&'a str, Member<'a>> {
    let mut found = BTreeMap::new();
    for class in chain(files, class) {
        for member in members(files, class) {
            found.entry(member.name).or_insert(member);
        }
    }
    found
}

/// What the interfaces of a class ask for, those of the interfaces among them.
fn asked<'a>(files: &'a [File<'_>], class: Place) -> Vec<(Place, Member<'a>)> {
    let mut found = vec![];
    let mut seen = BTreeSet::new();
    let interface = |base: &Base| base.place.filter(|&place| node(files, place).kind == N::Interface);
    let mut todo: Vec<Place> = bases(files, class).iter().filter_map(interface).collect();
    while let Some(place) = todo.pop() {
        if seen.insert(place) {
            found.extend(members(files, place).into_iter().map(|member| (place, member)));
            todo.extend(bases(files, place).iter().filter_map(interface));
        }
    }
    found
}

/// What is wrong with what a class builds on and with what it has in common with it.
pub(crate) fn mistakes(files: &[File<'_>], class: Place) -> Vec<Diagnostic> {
    let ast = &files[class.0].ast;
    let own_name = name(files, class);
    let site = |span| Site { file: class.0, span };
    let mut found = vec![];
    let mut on: Option<&str> = None;
    let all = bases(files, class);
    for base in &all {
        let Some(place) = base.place else { continue };
        let at = site(ast.nodes[base.ty].span);
        let base_name = name(files, place);
        let mut say = |message: String| {
            let mut error = at.error("T010", message);
            error.related.push(Site { file: place.0, span: node(files, place).name.unwrap_or_default() });
            found.push(error);
        };
        if node(files, place).kind == N::Interface {
            if !base.values.is_empty() {
                say(format!("{base_name} is an interface, which takes no values."));
            }
        } else if is_behaviour(files, class) && is_behaviour(files, place) {
            say(format!("A behaviour can't build on another one. Put what both need in a class, or give the object {base_name} too."));
        } else if is_behaviour(files, class) {
            say(format!("A behaviour can't build on a class. Keep an object of {base_name} in it."));
        } else if is_behaviour(files, place) {
            say(format!("{base_name} is a behaviour, and no class can build on one."));
        } else if place == class || chain(files, place).contains(&class) {
            say(format!("{own_name} would build on itself."));
        } else if let Some(first) = on {
            say(format!("A class builds on one class, and {own_name} has {first} already. {base_name} could be an `interface`."));
        } else {
            on = Some(base_name);
            if !is_open(files, place) {
                say(format!("Nothing can build on {base_name} yet. Write `open class {base_name}` there."));
            }
        }
    }
    let from = inherited(files, class);
    let own = members(files, class);
    let can_be_built_on = is_open(files, class);
    let is_abstract = has_word(ast, node(files, class), "abstract");
    for member in &own {
        let declared = &ast.nodes[member.node];
        let at = site(declared.name.unwrap_or(declared.span));
        let word = |word| has_word(ast, declared, word);
        let name = member.name;
        if declared.kind != N::Function {
            if let Some(word) = ["open", "abstract", "override"].into_iter().find(|w| word(w)) {
                found.push(at.error("T010", format!("Only a function can be replaced, or a member that is worked out with `=>`. Leave out `{word}`.")));
            }
            if let Some(before) = from.get(name) {
                let message = format!("{} has '{name}' already. Give this one another name.", self::name(files, before.of));
                found.push(at.error("T010", message));
            }
            continue;
        }
        let body = has_body(ast, member.node);
        let message = if word("abstract") && !is_abstract {
            Some(format!("Only an `abstract class` can leave out what a function does. Write one, or give '{name}' a body."))
        } else if word("abstract") && body {
            Some(format!("'{name}' has a body, so it isn't abstract. Write `open func {name}`, which other classes can replace."))
        } else if !body && !word("abstract") {
            let or = if is_abstract { format!(", or `abstract func {name}`") } else { String::new() };
            Some(format!("'{name}' has no body. Write what it does{or}."))
        } else if word("open") && !can_be_built_on {
            Some(format!("Nothing can build on {own_name}, so nothing replaces '{name}'. Write `open class {own_name}`, or leave out `open`."))
        } else {
            None
        };
        found.extend(message.map(|message| at.error("T010", message)));
        let Some(before) = from.get(name) else {
            if word("override") {
                let asks = asked(files, class).iter().any(|(_, member)| member.name == name);
                let why = if asks { "An interface only asks for it, there is nothing to replace." } else { "There is nothing to replace." };
                found.push(at.error("T010", format!("{why} Leave out `override`.")));
            }
            continue;
        };
        if let Some(message) = replaced(files, *before, *member) {
            let mut error = at.error("T010", message);
            let span = node(files, (before.of.0, before.node)).name.unwrap_or_default();
            error.related.push(Site { file: before.of.0, span });
            found.push(error);
        }
    }
    // Whether it is read or called is seen where somebody does it, so it has to be the same in both.
    for (place, wanted) in asked(files, class) {
        let own = own.iter().find(|member| member.name == wanted.name);
        let Some(has) = own.or_else(|| from.get(wanted.name)) else { continue };
        let (asks, is) = (node(files, (wanted.of.0, wanted.node)), node(files, (has.of.0, has.node)));
        let (name, base) = (wanted.name, self::name(files, place));
        let message = match (asks.kind, is.kind) {
            (N::Function, N::Function) if is.is_computed(files[has.of.0].ast.source()) => {
                format!("{base} asks for a function '{name}', and this one is read without brackets. Write `func {name}(…)`.")
            }
            (N::Field, N::Function) if !is.is_computed(files[has.of.0].ast.source()) => {
                format!("{base} asks for a '{name}' to read, and this is a function. Write `{name} => …`.")
            }
            (N::Function, N::Function) if started(&files[wanted.of.0].ast, asks) != started(&files[has.of.0].ast, is) => {
                let form = started_as(&files[wanted.of.0].ast, asks);
                format!("{base} asks for {form} '{name}', and has to get one.")
            }
            _ => continue,
        };
        let at = if own.is_some() { is.name } else { ast.nodes[class.1].name };
        found.push(site(at.unwrap_or_default()).error("T010", message));
    }
    if !is_abstract {
        let has = |name: &str| {
            let kept = |member: &&Member<'_>| {
                let ast = &files[member.of.0].ast;
                ast.nodes[member.node].kind != N::Function || has_body(ast, member.node)
            };
            own.iter().any(|member| member.name == name) || from.get(name).filter(kept).is_some()
        };
        for base in &all {
            let Some(place) = base.place else { continue };
            let mut wanted: BTreeSet<&str> = BTreeSet::new();
            let mut classes = vec![place];
            classes.extend(chain(files, place));
            for &class in &classes {
                let abstracts = members(files, class).into_iter().filter(|member| {
                    let ast = &files[class.0].ast;
                    ast.nodes[member.node].kind == N::Function && !has_body(ast, member.node)
                });
                if node(files, class).kind == N::Class {
                    wanted.extend(abstracts.map(|member| member.name));
                } else {
                    wanted.extend(members(files, class).iter().map(|member| member.name));
                }
                wanted.extend(asked(files, class).iter().map(|(_, member)| member.name));
            }
            wanted.retain(|name| !has(name));
            if !wanted.is_empty() {
                let message =
                    format!("{} asks for {}, which {own_name} doesn't have.", self::name(files, place), listed(&wanted));
                found.push(site(ast.nodes[base.ty].span).error("T010", message));
            }
        }
    }
    found
}

/// What an interface has that it can't have.
pub(crate) fn interface_mistakes(files: &[File<'_>], place: Place) -> Vec<Diagnostic> {
    let ast = &files[place.0].ast;
    let bodies = members(files, place).into_iter().filter(|member| {
        ast.nodes[member.node].kind == N::Function && has_body(ast, member.node)
    });
    let error = |member: Member<'_>| {
        let node = &ast.nodes[member.node];
        let message = format!(
            "An interface only says what a class has. Write what '{}' does in the class, or use an `abstract class`.",
            member.name
        );
        Site { file: place.0, span: node.name.unwrap_or(node.span) }.error("T010", message)
    };
    bodies.map(error).collect()
}

/// The word of a function whose call gives a task.
fn started(ast: &Ast, node: &Node) -> Option<&'static str> {
    ["async", "thread"].into_iter().find(|word| text(ast, node.operator) == *word)
}

/// What a message calls such a function, and any other.
fn started_as(ast: &Ast, node: &Node) -> &'static str {
    match started(ast, node) {
        Some("async") => "an `async func`",
        Some(_) => "a `thread func`",
        None => "a plain `func`",
    }
}

/// Why `after` can't be there instead of `before`.
fn replaced(files: &[File<'_>], before: Member<'_>, after: Member<'_>) -> Option<String> {
    let (old, new) = (&files[before.of.0].ast, &files[after.of.0].ast);
    let (was, is) = (&old.nodes[before.node], &new.nodes[after.node]);
    let (name, base) = (before.name, self::name(files, before.of));
    if was.kind != N::Function {
        return Some(format!("{base} has '{name}' already. Give this one another name."));
    }
    // With brackets it is called, and without them it is worked out.
    let computed = was.is_computed(old.source());
    if computed != is.is_computed(new.source()) {
        let form = if computed { format!("{name} => …") } else { format!("func {name}(…)") };
        return Some(format!("{base} has '{name}' already, as `{form}`. Write it like that here, or give this one another name."));
    }
    if computed && !["open", "override"].iter().any(|word| has_word(old, was, word)) {
        return Some(format!(
            "{base} has '{name}' already. Give this one another name, or write `open {name}` in {base} and \
             `override {name}` here to replace it."
        ));
    }
    if computed && !has_word(new, is, "override") {
        return Some(format!("{base} has '{name}' already. Write `override {name}` to replace it."));
    }
    if !["open", "abstract", "override"].iter().any(|word| has_word(old, was, word)) {
        return Some(format!(
            "{base} has a function '{name}' already. Give this one another name, or write `open func {name}` in {base} \
             and `override func {name}` here to replace it."
        ));
    }
    if !has_word(new, is, "override") {
        return Some(format!("{base} has a function '{name}' already. Write `override func {name}` to replace it."));
    }
    // What a call gives and whether it waits has to be the same whichever object it is.
    if started(old, was) != started(new, is) {
        return Some(format!("'{name}' is {} in {base}, and has to be one here too.", started_as(old, was)));
    }
    if old.is_once(before.node) != new.is_once(after.node) {
        return Some(match old.is_once(before.node) {
            true => format!("'{name}' is a `once func` in {base}, and has to be one here too."),
            false => format!("'{name}' runs each time in {base}, so it can't be a `once func` here."),
        });
    }
    let generic = |place: Place| {
        let ast = &files[place.0].ast;
        node(files, place).children.iter().any(|&c| ast.nodes[c].kind == N::TypeParameter)
    };
    let takes = |file: usize, function: &Node| -> Vec<Option<String>> {
        let f = &files[file];
        let nodes = function.children.iter().map(|&c| &f.ast.nodes[c]);
        nodes.filter(|n| n.kind == N::Parameter).map(|n| ty(f, n)).collect()
    };
    let (wants, has) = (takes(before.of.0, was), takes(after.of.0, is));
    let same = |(a, b): (&Option<String>, &Option<String>)| a == b || a.is_none() || b.is_none();
    let same_types = generic(before.of) || wants.iter().zip(&has).all(same);
    if wants.len() != has.len() || !same_types {
        let written: Vec<String> = {
            let nodes = was.children.iter().map(|&c| &old.nodes[c]).filter(|n| n.kind == N::Parameter);
            nodes.map(|n| text(old, Some(n.span)).to_owned()).collect()
        };
        return Some(format!("'{name}' takes `({})` in {base}, and has to take the same here.", written.join(", ")));
    }
    if new.rules(after.node, "requires").next().is_some() {
        return Some(format!(
            "Who calls '{name}' may have an object of {base}, and sees only what that one requires. So `requires` stands there and \
             counts here too."
        ));
    }
    // The same goes for the range of a parameter. It can be left out here, as the one from there counts.
    let ranges = |place: Place, function: &Node| -> Vec<Option<String>> {
        let ast = &files[place.0].ast;
        let parameters = function.children.iter().filter(|&&c| ast.nodes[c].kind == N::Parameter);
        parameters.map(|&c| ast.limits(c).map(|limits| text(ast, Some(ast.nodes[limits].span)).split_whitespace().collect())).collect()
    };
    let (wanted, own) = (ranges(before.of, was), ranges(after.of, is));
    if let Some(at) = own.iter().zip(&wanted).position(|(own, wanted)| own.is_some() && own != wanted) {
        let parameter = is.children.iter().filter(|&&c| new.nodes[c].kind == N::Parameter).nth(at);
        let parameter = parameter.map_or("", |&c| text(new, new.nodes[c].name));
        return Some(format!(
            "Who calls '{name}' may have an object of {base}, and sees only the ranges that stand there. So '{parameter}' has the \
             same one here or none, and the one from there counts."
        ));
    }
    let gives = [ty(&files[before.of.0], was), ty(&files[after.of.0], is)];
    match gives {
        [Some(before_), Some(after_)] if before_ != after_ && !generic(before.of) => {
            // An object of a class can stand for one of its base.
            let class = |file: usize, ty: &str| meant(files, file, ty.trim_end_matches('?'));
            let (wide, narrow) = (class(before.of.0, &before_), class(after.of.0, &after_));
            let fits = wide.zip(narrow).is_some_and(|(wide, narrow)| {
                wide == narrow || chain(files, narrow).contains(&wide)
                    || asked(files, narrow).iter().any(|(place, _)| *place == wide)
            });
            (!fits).then(|| format!("'{name}' gives back `{before_}` in {base}, and has to do the same here."))
        }
        _ => None,
    }
}

/// Where the type stands that a function of `class` gives back, if it replaces one and leaves that out. Only a number, a
/// text and a `bool` are taken over, since instead of an object it can give back one of a class that builds on that.
pub(crate) fn left_out(files: &[File<'_>], class: Place, function: NodeId) -> Option<Place> {
    let ast = &files[class.0].ast;
    let own = &ast.nodes[function];
    let said = |ast: &Ast, node: &Node| node.children.iter().copied().find(|&c| ast.nodes[c].kind == N::Type);
    if !has_word(ast, own, "override") || said(ast, own).is_some() {
        return None;
    }
    let name = text(ast, own.name);
    let mut line = chain(files, class).into_iter().flat_map(|class| members(files, class));
    let (file, ty) = line.find_map(|member| {
        let ast = &files[member.of.0].ast;
        let ty = said(ast, &ast.nodes[member.node]).filter(|_| member.name == name)?;
        Some((member.of.0, ty))
    })?;
    let plain = ["int", "f32", "float", "f64", "text", "bool"];
    plain.contains(&&*shapes::spelling(&files[file], files[file].ast.nodes[ty].span)).then_some((file, ty))
}

/// The type a parameter or a function is written with.
fn ty(f: &File<'_>, node: &Node) -> Option<String> {
    let mut children = node.children.iter().map(|&c| &f.ast.nodes[c]);
    children.find(|n| n.kind == N::Type).map(|n| shapes::spelling(f, n.span))
}

pub(crate) fn listed(names: &BTreeSet<&str>) -> String {
    let quoted: Vec<_> = names.iter().map(|name| format!("'{name}'")).collect();
    match &quoted[..] {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => quoted.concat(),
    }
}
