//! Whether what stands somewhere has the type that is written down for it,
//! with all of it: the `int` in a `Stack<int>`, the inner lists of a
//! `list<list<int>>`, what a `func(int): text` takes and gives, and the `T` of
//! a `T?`. The compiled program only knows the outside of these types.
//!
//! It reports what is certain. Whatever it can't work out is [`Ty::Any`], and
//! that fits everywhere, as a `dynamic` does. A value that may be `null` is told
//! too, wherever it has to be something.
use crate::mir::{gives, gives_nothing};
use crate::narrow::{Narrowing, leaves};
use crate::nulls::{self, Sure};
use crate::packages::{Visibility, make_public, of_static};
use crate::room::with_room;
use crate::shapes::spelling;
use crate::types::Unit;
use crate::{Access, Diagnostic, File, Resolution, STD_MODULES, Site, Slot, bases, library, limits};
use hidl_syntax::{Ast, Node, NodeId, NodeKind as N, Span, TokenKind as K};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

mod begins;
mod change;
mod cutscenes;
mod empty;
mod endless;
mod flags;
mod idle;
mod limited;
mod lost;
mod once;
mod ranges;

/// A declaration, by its file.
type Place = (usize, NodeId);
/// What type parameters stand for.
type Given = BTreeMap<Place, Ty>;

#[derive(Clone, Debug, PartialEq)]
enum Ty {
    Any,
    Null,
    /// One that has no parts, by its name.
    One(&'static str),
    List(Rc<Ty>),
    Map(Rc<Ty>),
    Tuple(Vec<Ty>),
    Func(Vec<Ty>, Rc<Ty>),
    Task(Rc<Ty>),
    /// A struct, a class, an interface, an enum or a union, and what its type parameters stand for.
    Made(Place, Vec<Ty>),
    Param(Place),
    Maybe(Rc<Ty>),
}
use Ty::*;

/// The fields of all components and classes by their name, with their types.
type Named = HashMap<String, Vec<(Place, Ty)>>;

const INT: Ty = One("int");
const TEXT: Ty = One("text");
const BOOL: Ty = One("bool");
const ERROR: Ty = One(library::ERROR);

pub(crate) fn counted(values: usize) -> String {
    match values {
        0 => "no value".into(),
        1 => "1 value".into(),
        _ => format!("{values} values"),
    }
}
fn is_number(name: &str) -> bool {
    matches!(name, "int" | "f32" | "float")
}
/// The type of a number with a unit that `name` is.
fn unit_type(name: &str) -> Option<&'static str> {
    ["duration", "frames", "angle", "length", "percent"].into_iter().find(|unit| *unit == name)
}
fn lanes(name: &str) -> Option<usize> {
    match name {
        "vec2" => Some(2),
        "vec3" => Some(3),
        "vec4" => Some(4),
        _ => None,
    }
}

/// `int,list<text>` in two parts.
fn split(text: &str) -> Vec<&str> {
    let (mut depth, mut from, mut parts) = (0, 0, vec![]);
    for (at, c) in text.char_indices() {
        match c {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts.retain(|part| !part.is_empty());
    parts
}

/// A parameter of something that can be called.
#[derive(Clone)]
struct Takes {
    name: String,
    /// The parameter itself.
    place: Place,
    ty: Ty,
    /// It has a value if the call gives none.
    optional: bool,
}
/// What can be called.
struct Callable {
    takes: Vec<Takes>,
    gives: Ty,
    /// The type parameters that each call works out anew.
    own: Vec<Place>,
    given: Given,
}

/// What happens to an item of a list or a map.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Read,
    /// It gets another value, whatever it was.
    Set,
    /// The new value is made out of the old one, as with `+=`.
    Change,
}

struct Fits<'r, 's> {
    res: &'r Resolution<'s>,
    file: usize,
    refs: BTreeMap<Place, Slot>,
    /// The declarations with type parameters: where they stand, the name of one of these, and that one.
    generics: Vec<Vec<(Span, &'r str, Place)>>,
    /// The variables without a type that get another value.
    changed: BTreeSet<Place>,
    /// The values that they get, each with its file.
    given: BTreeMap<Place, Vec<Place>>,
    /// The type of what declarations name. `None` while it is worked out.
    known: BTreeMap<Place, Option<Ty>>,
    /// The same for the names of a `for` and of a `let (a, b) = …`, which have one node together, by where each begins.
    handed: BTreeMap<Place, Ty>,
    /// The classes of the functions that may replace one of another class.
    replacing: BTreeMap<Place, Place>,
    /// The names of what an `extend` gives to a class or a struct, whichever that is.
    added: BTreeSet<&'r str>,
    /// The part of a vector that was read last, as in `velocity.x`.
    lane: Option<NodeId>,
    /// The member that was read last, and what it is.
    last: Option<(NodeId, Place)>,
    /// The class or struct in which a `this` was read last, with its file.
    around: Option<(usize, Span, Ty)>,
    /// What an `is` says about the names behind it, by the file and what the name means.
    narrowings: BTreeMap<(usize, Slot), Vec<Narrowing>>,
    members: BTreeMap<Place, Rc<Members<'r>>>,
    /// Those of `members` that their class keeps for itself, with that class.
    private: BTreeMap<Place, Place>,
    /// What a function without a written result gives. `None` while it is worked out.
    worked_out: BTreeMap<Place, Option<Ty>>,
    answers: Answers,
    named: Option<Rc<Named>>,
    /// What the functions around give back.
    results: Vec<Ty>,
    /// These functions.
    functions: Vec<Place>,
    /// Whether this is behind an `ensures`, where `old(count)` is a value from before.
    promises: bool,
    /// Whether anybody wants to know about `null`.
    asks_null: bool,
    /// Of each file that was looked into, where a name was asked whether it is `null`.
    sure: Vec<OnceCell<Sure>>,
    /// Members, items and calls that may be `null` themselves, also if a `?.` in front of them finds something.
    may_lack: BTreeSet<Place>,
    /// The values that names got and that certainly aren't `null`.
    there: BTreeSet<Place>,
    /// Which function each call means.
    calls: BTreeMap<Place, Place>,
    /// The calls behind an `await` that give a time which nobody uses, with the place of that `await`.
    timed: Vec<(Place, Span)>,
    found: Vec<Diagnostic>,
}
type Members<'r> = BTreeMap<&'r str, (Place, Given)>;

/// What has another type than the one that stands there.
pub(crate) fn check(res: &Resolution<'_>) -> Vec<Diagnostic> {
    all(res).0.clone()
}

fn all<'r>(res: &'r Resolution<'_>) -> &'r (Vec<Diagnostic>, Answers) {
    res.fits.get_or_init(|| {
        with_room(res, || {
            let mut fits = Fits::new(res);
            fits.asks_null = true;
            fits.sure = res.files.iter().map(|_| OnceCell::new()).collect();
            let mut done = fits.of_all();
            // Something of another type is one mistake, whether it may be `null` as well or not.
            let wrong: BTreeSet<_> = done.found.iter().filter(|one| one.code == "T010").map(|one| spot(one)).collect();
            done.found.retain(|one| one.code != "T016" || !wrong.contains(&spot(one)));
            (done.found, done.answers)
        })
    })
}

/// The file, the beginning and the end of what `one` is about.
fn spot(one: &Diagnostic) -> (usize, usize, usize) {
    (one.site.file, one.site.span.start, one.site.span.end)
}

/// What lowering asks, because it doesn't keep types such as `Row?` or that of the items in a map.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Answers {
    /// The function that a call with `name: value` in it means, by the first argument of the call. Only those of members.
    pub named_calls: BTreeMap<Place, Place>,
    /// The struct in front of a `with`.
    pub structs: BTreeMap<Place, Place>,
    /// The function of the library that a call such as `answer.json()` stands for, by the call.
    pub parts: BTreeMap<Place, &'static str>,
    /// The enum of the case that a name alone means, as in `known["window"] == Left`, by the name.
    pub cases: BTreeMap<Place, Place>,
    /// The type that a value has to get, by the value, where the types say another one or nothing about it: `P` for the
    /// `{ x: 1 }` that goes to a `P?`, and `float` for each number in `let rows: list<list<float>> = [[1], [2]]`.
    pub becomes: HashMap<Place, Written>,
    /// The kind of number in the field of a component that an assignment changes, by what stands on the left.
    pub numbers: HashMap<Place, &'static str>,
    /// What a list, a map, a struct or a tuple that is written out becomes in a field of an object that nobody knows here, as
    /// in `scene.Door.lock.codes = [1, 2]`, by what stands on the left.
    pub perhaps: HashMap<Place, Vec<Way>>,
    /// The `once func` that a call such as `boil.reset()` lets run again, by the call. Nothing if the function runs each time,
    /// which is a mistake.
    pub resets: BTreeMap<Place, Option<Place>>,
}

/// What a value becomes if the object is one with one of these fields, which are declared with the same type.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Way {
    pub fields: Vec<Place>,
    /// As in [`Answers::becomes`].
    pub becomes: HashMap<Place, Written>,
}

/// A type as it is written down, without a `?` of its own.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Written {
    One(&'static str),
    /// A struct, a class, an enum or a union.
    Made(Place),
    List(Box<Written>),
    /// Nothing if what is in there can be `null` or anything.
    Map(Option<Box<Written>>),
    Tuple(Vec<Option<Written>>),
}

/// Whether a value is written out here in brackets, or one of the ways to it is.
fn is_written_out(ast: &Ast, id: NodeId) -> bool {
    let c = &ast.nodes[id].children;
    match ast.nodes[id].kind {
        N::Object | N::List | N::Table | N::Tuple => true,
        N::Group | N::Tail | N::Block => c.last().is_some_and(|&last| is_written_out(ast, last)),
        N::If | N::Conditional => c.iter().skip(1).any(|&way| is_written_out(ast, way)),
        N::Binary => bases::text(ast, ast.nodes[id].operator) == "??" && c.iter().any(|&way| is_written_out(ast, way)),
        N::Switch => c.iter().skip(1).any(|&arm| ast.arm(arm).is_some_and(|arm| is_written_out(ast, arm.result))),
        _ => false,
    }
}

/// `ty` for lowering, or nothing if that keeps such a value as it is.
fn written(ty: &Ty) -> Option<Written> {
    Some(match ty {
        One(name) => Written::One(name),
        Made(place, _) => Written::Made(*place),
        List(item) => Written::List(written(item)?.into()),
        Map(item) => Written::Map(written(item).map(Box::new)),
        Tuple(items) => Written::Tuple(items.iter().map(written).collect()),
        Any | Null | Func(..) | Task(_) | Param(_) | Maybe(_) => return None,
    })
}

pub(crate) fn answers<'r>(res: &'r Resolution<'_>) -> &'r Answers {
    &all(res).1
}

fn children(ast: &Ast, id: NodeId, kind: N) -> impl Iterator<Item = NodeId> + '_ {
    ast.nodes[id]
        .children
        .iter()
        .copied()
        .filter(move |&c| ast.nodes[c].kind == kind)
}

impl<'r, 's> Fits<'r, 's> {
    /// Goes through all files, or through the one that is asked for.
    fn of_all(mut self) -> Self {
        for file in 0..self.res.files.len() {
            if self.res.part.as_ref().is_none_or(|part| part.file == file) {
                self.file(file);
            }
        }
        self.begin_again();
        self.unused_times();
        self.remembering();
        self.changes();
        self.flags();
        self.endless();
        self.lost();
        self.empty();
        self.only_ask();
        self
    }

    fn new(res: &'r Resolution<'s>) -> Self {
        let mut refs = BTreeMap::new();
        for reference in &res.references {
            if !matches!(reference.access, Access::Builtin(_) | Access::Word)
                && let Some(slot) = res.target(reference)
            {
                refs.insert((reference.site.file, reference.node), slot);
            }
        }
        let mut generics = vec![];
        let mut changed = BTreeSet::new();
        let mut given: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut replacing = BTreeMap::new();
        let mut added = BTreeSet::new();
        let mut narrowings: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (file, f) in res.files.iter().enumerate() {
            for one in crate::narrow::narrowings(&f.ast) {
                if let Some(&slot) = refs.get(&(file, one.name)) {
                    narrowings.entry((file, slot)).or_default().push(one);
                }
            }
            let mut own = vec![];
            for (id, node) in f.ast.nodes.iter().enumerate() {
                if node.kind == N::Class {
                    // `enemy.hp = 2.5` can stand anywhere, and it doesn't say which class it means.
                    changed.extend(children(&f.ast, id, N::Var).map(|var| (file, var)));
                    if bases::base(&res.files, (file, id)).is_some() {
                        let own = children(&f.ast, id, N::Function);
                        replacing.extend(own.map(|function| ((file, function), (file, id))));
                    }
                }
                match node.kind {
                    N::Extend => {
                        added.extend(node.children.iter().map(|&own| bases::text(&f.ast, f.ast.nodes[own].name)));
                    }
                    N::Function | N::Class | N::Shape | N::Union | N::Interface => {
                        for param in children(&f.ast, id, N::TypeParameter) {
                            own.push((
                                node.span,
                                bases::text(&f.ast, f.ast.nodes[param].name),
                                (file, param),
                            ));
                        }
                    }
                    N::Assignment => {
                        if let Some(slot) =
                            node.children.first().and_then(|&to| refs.get(&(file, to)))
                        {
                            let binding = res.binding(*slot);
                            let place = (binding.site.file, binding.node);
                            changed.insert(place);
                            // A sum is never `null`.
                            if bases::text(&f.ast, node.operator) == "=" {
                                given.entry(place).or_default().extend(node.children.last().map(|&value| (file, value)));
                            }
                        }
                    }
                    _ => {}
                }
            }
            generics.push(own);
        }
        Self {
            res,
            file: 0,
            refs,
            generics,
            changed,
            given,
            known: BTreeMap::new(),
            handed: BTreeMap::new(),
            replacing,
            added,
            lane: None,
            last: None,
            around: None,
            narrowings,
            members: BTreeMap::new(),
            private: BTreeMap::new(),
            worked_out: BTreeMap::new(),
            answers: Answers::default(),
            named: None,
            results: vec![],
            functions: vec![],
            promises: false,
            asks_null: false,
            sure: vec![],
            may_lack: BTreeSet::new(),
            there: BTreeSet::new(),
            calls: BTreeMap::new(),
            timed: vec![],
            found: vec![],
        }
    }

    fn of(&self, file: usize) -> &'r File<'s> {
        &self.res.files[file]
    }
    fn ast(&self) -> &'r Ast {
        &self.of(self.file).ast
    }
    fn node(&self, id: NodeId) -> &'r Node {
        &self.ast().nodes[id]
    }
    fn text(&self, span: Option<Span>) -> &'r str {
        bases::text(self.ast(), span)
    }
    fn spelled(&self, id: NodeId) -> &'r str {
        self.text(Some(self.node(id).span))
    }
    fn kind(&self, (file, id): Place) -> N {
        self.of(file).ast.nodes[id].kind
    }

    /// Whether a declaration is a type.
    fn is_type(&self, place: Place) -> bool {
        matches!(
            self.kind(place),
            N::Shape | N::Class | N::Interface | N::Enum | N::Union
        )
    }

    // ---- types ----------------------------------------------------------------

    /// The type that stands at `id`.
    fn read(&self, file: usize, id: NodeId) -> Ty {
        let f = self.of(file);
        let span = f.ast.nodes[id].span;
        let first = f.ast.tokens_in(span).first();
        if first.is_some_and(|token| token.span.text(f.source) == Some("frozen")) {
            return Any;
        }
        self.parse(file, span.start, &spelling(f, span))
    }

    fn parse(&self, file: usize, at: usize, text: &str) -> Ty {
        let of = |text: &str| self.parse(file, at, text);
        if let Some(of_func) = text.strip_prefix("func(") {
            // Behind the bracket that closes this one.
            let mut depth = 1;
            let end = of_func.char_indices().find(|(_, c)| {
                depth += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                depth == 0
            });
            let Some((end, _)) = end else { return Any };
            let takes = split(&of_func[..end]).into_iter().map(of).collect();
            let gives = of_func[end + 1..].strip_prefix(':').map_or(Any, of);
            return Func(takes, gives.into());
        }
        if let Some(text) = text.strip_suffix('?') {
            return Maybe(of(text).into());
        }
        if let Some(all) = text
            .strip_prefix('(')
            .and_then(|text| text.strip_suffix(')'))
        {
            return Tuple(split(all).into_iter().map(of).collect());
        }
        let (name, args) = match text.split_once('<') {
            Some((name, args)) => (name, split(args.strip_suffix('>').unwrap_or(args))),
            None => (text, vec![]),
        };
        let around = self.generics[file].iter().rev();
        let mut around =
            around.filter(|(span, param, _)| *param == name && span.start <= at && at < span.end);
        if let Some(&(_, _, place)) = around.next() {
            return Param(place);
        }
        if let Some(slot) = self.res.file_scopes[file].get(name) {
            let binding = self.res.binding(slot);
            let place = (binding.site.file, binding.node);
            if self.is_type(place) {
                let count = children(&self.of(place.0).ast, place.1, N::TypeParameter).count();
                let mut args: Vec<_> = args.into_iter().map(of).collect();
                args.resize(count, Any);
                return Made(place, args);
            }
        }
        match (name, &args[..]) {
            ("list", []) => List(Any.into()),
            ("list", [item]) => List(of(item).into()),
            ("map", []) => Map(Any.into()),
            ("map", ["text", item]) => Map(of(item).into()),
            ("Task", [gives]) => Task(of(gives).into()),
            ("Task", []) => Task(Any.into()),
            ("int", []) => INT,
            ("f32", []) => One("f32"),
            ("float" | "f64", []) => One("float"),
            ("bool", []) => BOOL,
            ("text", []) => TEXT,
            ("vec2", []) => One("vec2"),
            ("vec3", []) => One("vec3"),
            ("vec4", []) => One("vec4"),
            ("quat", []) => One("quat"),
            ("mat4", []) => One("mat4"),
            (name, []) => unit_type(name).or_else(|| library::made(name).map(|made| made.name)).map_or(Any, One),
            _ => Any,
        }
    }

    /// A type in the words of the library, which don't mean a script's own type with the same name.
    fn of_library(word: &'static str) -> Ty {
        let of = Self::of_library;
        if let Some(some) = word.strip_suffix('?') {
            return Self::with(&Maybe(of(some).into()), &Given::new());
        }
        let inside = |head| word.strip_prefix(head).and_then(|word| word.strip_suffix('>'));
        if let Some(item) = inside("list<") {
            return List(of(item).into());
        }
        if let Some(item) = inside("map<text, ") {
            return Map(of(item).into());
        }
        match word {
            "text" => TEXT,
            "int" => INT,
            "bool" => BOOL,
            _ => library::made(word).map_or(Any, |made| One(made.name)),
        }
    }

    /// `ty` with what its type parameters stand for.
    fn with(ty: &Ty, given: &Given) -> Ty {
        let of = |ty: &Ty| Self::with(ty, given);
        match ty {
            Param(place) => given.get(place).cloned().unwrap_or(Param(*place)),
            List(item) => List(of(item).into()),
            Map(item) => Map(of(item).into()),
            Task(gives) => Task(of(gives).into()),
            Maybe(some) => match of(some) {
                Maybe(some) => Maybe(some),
                Any => Any,
                some => Maybe(some.into()),
            },
            Tuple(items) => Tuple(items.iter().map(of).collect()),
            Func(takes, gives) => Func(takes.iter().map(of).collect(), of(gives).into()),
            Made(place, args) => Made(*place, args.iter().map(of).collect()),
            ty => ty.clone(),
        }
    }

    /// What is taken out of a list or a map of these, if there is one. It may be missing also where nobody knows what it is.
    fn or_none(item: &Rc<Ty>) -> Ty {
        match Self::with(&Maybe(item.clone()), &Given::new()) {
            Any => Maybe(Any.into()),
            ty => ty,
        }
    }

    /// Whether something of type `got` can never stand where `want` is written.
    fn clash(&self, want: &Ty, got: &Ty) -> bool {
        let each = |a: &[Ty], b: &[Ty]| a.iter().zip(b).any(|(a, b)| self.clash(a, b));
        match (want, got) {
            // Whether there may be `null` is asked in `needs`.
            (Any | Param(_) | Null, _) | (_, Any | Param(_) | Null) => false,
            (Maybe(want), Maybe(got)) => self.clash(want, got),
            (Maybe(want), got) => self.clash(want, got),
            (want, Maybe(got)) => self.clash(want, got),
            // A number with a point is no whole number. The other way round it becomes one.
            (One(want), One(got)) if is_number(want) && is_number(got) => {
                *want == "int" && *got != "int"
            }
            // `50%` is a length as well.
            (One("length" | "percent"), One("length" | "percent")) => false,
            (One(want), One(got)) => want != got,
            // It is an object like one from a file, so it can become a struct.
            (Made(..) | Map(_), One(made)) if library::made(made).is_some() => false,
            (One(want), Tuple(got)) if lanes(want).is_some() => {
                lanes(want) != Some(got.len())
                    || got.iter().any(|item| self.clash(&One("float"), item))
            }
            (One(vector), List(_)) | (Tuple(_), One(vector)) if lanes(vector).is_some() => false,
            (List(want), List(got)) | (Map(want), Map(got)) | (Task(want), Task(got)) => {
                self.clash(want, got)
            }
            (Tuple(want), Tuple(got)) => want.len() != got.len() || each(want, got),
            (Func(want, gives), Func(takes, given)) => {
                // It is handed what is wanted, an `int` where it takes a `float`.
                takes.len() != want.len() || each(takes, want) || self.clash(gives, given)
            }
            (Made(a, of_a), Made(b, of_b)) if a == b => each(of_a, of_b),
            (Made(a, _), Made(b, _)) => {
                let is_interface = |place: &Place| self.kind(*place) == N::Interface;
                let builds_on =
                    |a: &Place, b: &Place| bases::chain(&self.res.files, *a).contains(b);
                !is_interface(a) && !is_interface(b) && !builds_on(a, b) && !builds_on(b, a)
            }
            (Made(place, _), _) | (_, Made(place, _)) if self.kind(*place) == N::Interface => false,
            (Map(_), Made(..)) => false,
            _ => true,
        }
    }

    fn name(&self, ty: &Ty) -> String {
        let all = |all: &[Ty]| {
            all.iter()
                .map(|ty| self.name(ty))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match ty {
            Any => "dynamic".into(),
            Null => "null".into(),
            One(name) => (*name).into(),
            List(item) => format!("list<{}>", self.name(item)),
            Map(item) => format!("map<text, {}>", self.name(item)),
            Task(gives) => format!("Task<{}>", self.name(gives)),
            Tuple(items) => format!("({})", all(items)),
            Func(takes, gives) if **gives == Any => format!("func({})", all(takes)),
            Func(takes, gives) => format!("func({}): {}", all(takes), self.name(gives)),
            Made(place, args) if args.is_empty() || args.iter().all(|arg| *arg == Any) => {
                bases::name(&self.res.files, *place).into()
            }
            Made(place, args) => format!("{}<{}>", bases::name(&self.res.files, *place), all(args)),
            Param(place) => bases::name(&self.res.files, *place).into(),
            Maybe(some) => format!("{}?", self.name(some)),
        }
    }

    // ---- declarations -----------------------------------------------------------

    fn written(&self, (file, id): Place) -> Option<Ty> {
        let ast = &self.of(file).ast;
        if let Some(ty) = children(ast, id, N::Type).next() {
            return Some(self.read(file, ty));
        }
        let class = *self.replacing.get(&(file, id))?;
        let (file, ty) = bases::left_out(&self.res.files, class, id)?;
        Some(self.read(file, ty))
    }

    /// The value a declaration has from the start.
    fn initial(&self, (file, id): Place) -> Option<NodeId> {
        let nodes = &self.of(file).ast.nodes;
        let is_value =
            |&&c: &&NodeId| !matches!(nodes[c].kind, N::Type | N::Limits | N::Annotation | N::Pattern);
        nodes[id].children.last().filter(is_value).copied()
    }

    /// The type of what `place` declares, read as a value.
    fn declared(&mut self, place: Place) -> Ty {
        if let Some(known) = self.known.get(&place) {
            return known.clone().unwrap_or(Any);
        }
        self.known.insert(place, None);
        let ty = match self.kind(place) {
            // Each name in brackets has a part, which is known where they are handed out.
            _ if children(&self.of(place.0).ast, place.1, N::Pattern)
                .next()
                .is_some() =>
            {
                Any
            }
            N::Let | N::Var | N::Const | N::Field | N::Parameter => match self.written(place) {
                Some(ty) => ty,
                None if self.kind(place) == N::Parameter => Any,
                None if self.changed.contains(&place) => self.may_get_null(place),
                None => self.quietly(place.0, |fits| {
                    let initial = fits.initial(place)?;
                    let ty = fits.expr(initial, None);
                    Some(fits.kept(initial, ty))
                }),
            },
            // The `result` behind an `ensures`.
            N::Rule => {
                let nodes = &self.of(place.0).ast.nodes;
                let function = nodes.iter().position(|node| node.kind == N::Function && node.children.contains(&place.1));
                function.map_or(Any, |function| match self.written((place.0, function)) {
                    Some(ty) => ty,
                    None => self.works_out((place.0, function)),
                })
            }
            N::Function => self.callable(place).map_or(Any, |callable| {
                // One that can leave something out fits in several places.
                if callable.takes.iter().any(|takes| takes.optional) {
                    return Any;
                }
                let own = callable.own.iter().map(|&own| (own, Any)).collect();
                let takes = callable
                    .takes
                    .iter()
                    .map(|takes| Self::with(&takes.ty, &own))
                    .collect();
                Func(takes, Self::with(&callable.gives, &own).into())
            }),
            _ => Any,
        };
        self.known.insert(place, Some(ty.clone()));
        ty
    }

    /// A variable without a type that gets another value can hold anything, unless all of them are of the same class or
    /// struct. It may be `null` if one of its values may be.
    fn may_get_null(&mut self, place: Place) -> Ty {
        let Some(given) = self.given.get(&place).cloned().filter(|_| self.asks_null) else {
            return Any;
        };
        let values = self.initial(place).map(|value| (place.0, value)).into_iter().chain(given);
        let types: Vec<Ty> = values
            .map(|(file, value)| {
                self.quietly(file, |fits| {
                    let ty = fits.expr(value, None);
                    Some(fits.asked(value, ty))
                })
            })
            .collect();
        let bare = |ty: &Ty| match ty {
            Maybe(some) => (**some).clone(),
            ty => ty.clone(),
        };
        let mut known = types.iter().filter(|ty| **ty != Null).map(bare);
        let first = known.next().filter(|first| matches!(first, Made(..)));
        let ty = first.filter(|first| known.all(|ty| ty == *first)).unwrap_or(Any);
        if types.iter().any(|ty| matches!(ty, Maybe(_) | Null)) { Maybe(ty.into()) } else { ty }
    }

    /// Works something out in another file and keeps what is wrong there for the visit to that place.
    fn quietly(&mut self, file: usize, work: impl FnOnce(&mut Self) -> Option<Ty>) -> Ty {
        let (before, count) = (std::mem::replace(&mut self.file, file), self.found.len());
        let ty = work(self);
        self.file = before;
        self.found.truncate(count);
        ty.unwrap_or(Any)
    }

    /// The type a variable has from the value it starts with. Anything can get into a list or a map that says nothing.
    fn kept(&self, value: NodeId, ty: Ty) -> Ty {
        match ty {
            Null => Any,
            List(_) if self.node(value).kind == N::List => List(Any.into()),
            Map(_) if self.node(value).kind == N::Object => Map(Any.into()),
            Tuple(_) if self.node(value).kind == N::Tuple => Any,
            ty => ty,
        }
    }

    fn takes(&self, file: usize, of: NodeId) -> Vec<Takes> {
        let ast = &self.of(file).ast;
        let below = self.optional_below((file, of));
        let parameters = children(ast, of, N::Parameter).enumerate();
        let takes = parameters.map(|(at, id)| Takes {
            name: bases::text(ast, ast.nodes[id].name).into(),
            place: (file, id),
            ty: self.written((file, id)).unwrap_or(Any),
            optional: self.initial((file, id)).is_some() || below.get(at) == Some(&true),
        });
        takes.collect()
    }

    /// Which parameters have a value in the function that `function` replaces. It writes none itself.
    fn optional_below(&self, function: Place) -> Vec<bool> {
        let Some(&class) = self.replacing.get(&function) else {
            return vec![];
        };
        let files = &self.res.files;
        let name = bases::name(files, function);
        let of_class = |below: Place| {
            let mut functions = children(&files[below.0].ast, below.1, N::Function);
            let replaced = functions.find(|&one| bases::name(files, (below.0, one)) == name)?;
            let takes = children(&files[below.0].ast, replaced, N::Parameter);
            let takes = takes.map(|parameter| self.initial((below.0, parameter)).is_some());
            Some(takes.collect::<Vec<_>>()).filter(|takes| takes.contains(&true))
        };
        let chain = bases::chain(files, class);
        chain.into_iter().find_map(of_class).unwrap_or_default()
    }

    fn parameters_of(&self, (file, id): Place) -> Vec<Place> {
        children(&self.of(file).ast, id, N::TypeParameter)
            .map(|param| (file, param))
            .collect()
    }

    /// A function, or a class that is called to make an object.
    fn callable(&mut self, place: Place) -> Option<Callable> {
        let node = &self.of(place.0).ast.nodes[place.1];
        let own = self.parameters_of(place);
        let gives = match node.kind {
            N::Class => Made(place, own.iter().map(|&param| Param(param)).collect()),
            N::Function if node.is_computed(self.of(place.0).source) => return None,
            N::Function => {
                let gives = self.written(place).unwrap_or_else(|| self.works_out(place));
                match bases::text(&self.of(place.0).ast, node.operator) {
                    "async" | "thread" => Task(gives.into()),
                    "on" => return None,
                    _ => gives,
                }
            }
            _ => return None,
        };
        let takes = self.takes(place.0, place.1);
        Some(Callable {
            takes,
            gives,
            own,
            given: Given::new(),
        })
    }

    /// The type of the value behind the arrow of a function or a member that says none. Not of one that another class can
    /// replace, because that one may give something else.
    fn works_out(&mut self, place: Place) -> Ty {
        if let Some(known) = self.worked_out.get(&place) {
            return known.clone().unwrap_or(Any);
        }
        let ast = &self.of(place.0).ast;
        let node = &ast.nodes[place.1];
        let is_value = |&&c: &&NodeId| {
            !matches!(ast.nodes[c].kind, N::Parameter | N::Type | N::Limits | N::Rule | N::TypeParameter | N::Annotation | N::Block)
        };
        let Some(&value) = node.children.last().filter(is_value) else { return Any };
        if ["open", "abstract", "override"].iter().any(|word| bases::has_word(ast, node, word)) {
            return Any;
        }
        self.worked_out.insert(place, None);
        let ty = self.quietly(place.0, |fits| {
            let ty = fits.expr(value, None);
            Some(fits.kept(value, ty))
        });
        self.worked_out.insert(place, Some(ty.clone()));
        ty
    }

    /// What a class, a struct or an interface has, with what the type parameters of the classes below stand for.
    fn members(&mut self, of: Place) -> Rc<Members<'r>> {
        if let Some(members) = self.members.get(&of) {
            return members.clone();
        }
        let files: &'r [File<'s>] = &self.res.files;
        let mut found = Members::new();
        let mut given = Given::new();
        let mut at = of;
        let mut seen = vec![];
        loop {
            seen.push(at);
            for member in bases::members(files, at) {
                if member.visibility == Visibility::Private {
                    self.private.insert((at.0, member.node), at);
                }
                found
                    .entry(member.name)
                    .or_insert(((at.0, member.node), given.clone()));
            }
            for (id, name) in bases::given(files, at) {
                found.entry(name).or_insert(((at.0, id), given.clone()));
            }
            let base = Some(at)
                .filter(|&at| self.kind(at) == N::Class)
                .and_then(|at| bases::base(files, at));
            let Some((ty, Some(below))) = base.map(|base| (base.ty, base.place)) else {
                break;
            };
            if seen.contains(&below) {
                break;
            }
            let args = match self.read(at.0, ty) {
                Made(_, args) => args,
                _ => vec![],
            };
            let args = args.iter().map(|arg| Self::with(arg, &given));
            given = self.parameters_of(below).into_iter().zip(args).collect();
            at = below;
        }
        let found = Rc::new(found);
        self.members.insert(of, found.clone());
        found
    }

    fn given(&self, place: Place, args: &[Ty]) -> Given {
        self.parameters_of(place)
            .into_iter()
            .zip(args.iter().cloned())
            .collect()
    }

    /// The member `name` of something with the type `of`, and what the type parameters stand for in it.
    fn member(&mut self, of: &Ty, name: &str) -> Option<(Place, Given)> {
        let Made(place, args) = of else { return None };
        if !matches!(self.kind(*place), N::Shape | N::Class | N::Interface) {
            return None;
        }
        let outer = self.given(*place, args);
        let (member, given) = self.members(*place).get(name)?.clone();
        let mut given: Given = given
            .into_iter()
            .map(|(param, ty)| (param, Self::with(&ty, &outer)))
            .collect();
        given.extend(outer);
        Some((member, given))
    }

    /// Says that nothing of the type `of` has the member that `id` asks it for, where it is sure what it has. The host
    /// and an `extend` can add to some of them.
    fn known_member(&mut self, id: NodeId, of: &Ty) {
        let files: &'r [File<'s>] = &self.res.files;
        let node = self.node(id);
        let name = self.text(node.name);
        if name.is_empty() || self.added.contains(name) {
            return;
        }
        let Made(place, _) = of else {
            // Lowering looks at all others, and has no type for a function.
            let (message, suggestion) = match of {
                List(_) if !crate::names::LIST.contains(&name) => {
                    let list = node.children.first().map(|&list| self.text(Some(self.node(list).span)));
                    match crate::names::asked("list", list, name) {
                        Some(how) => (format!("{} has no member '{name}'. {how}", self.name(of)), None),
                        None => crate::names::no_member(&self.name(of), name, crate::names::LIST),
                    }
                }
                Func(..) => (format!("{} has no members. It can only be called.", self.name(of)), None),
                Task(_) if !crate::names::TASK.contains(&name) => {
                    let of = node.children.first().map(|&of| self.text(Some(self.node(of).span)));
                    crate::names::no_member_of_task(of, name)
                }
                // The fields of what the library gives, as in `error.message`, have no type in lowering.
                One("text") if name != "length" => {
                    let of = node.children.first().map(|&of| self.text(Some(self.node(of).span)));
                    crate::names::no_member_of_text(of, name)
                }
                One("bool" | "int" | "float" | "f32") => {
                    (format!("{} has no members. Use `$\"{{value}}\"` to convert it to text.", self.name(of)), None)
                }
                _ => return,
            };
            return self.no_member(id, message, suggestion);
        };
        if !matches!(self.kind(*place), N::Shape | N::Class | N::Interface) {
            return;
        }
        let mut names = vec![];
        let mut line = vec![*place];
        let mut at = 0;
        while let Some(&place) = line.get(at) {
            at += 1;
            let ast = &files[place.0].ast;
            let node = &ast.nodes[place.1];
            // `component` has a word there, and what the engine declares is a part of what it has.
            let mut statics = ast.statics(place.1).flat_map(|id| crate::names::bindings(&files[place.0], id));
            let more = !bases::is_behaviour(files, place) && !bases::text(ast, node.operator).is_empty()
                || self.is_of_engine(place)
                || bases::has_word(ast, node, "partial")
                || children(ast, place.1, N::Spread).next().is_some()
                || statics.any(|span| bases::text(ast, Some(span)) == name);
            if more {
                return;
            }
            names.extend(bases::given(files, place).map(|(_, name)| name));
            names.extend(bases::members(files, place).into_iter().map(|member| member.name));
            for base in bases::bases(files, place) {
                let Some(below) = base.place else { return };
                if !line.contains(&below) {
                    line.push(below);
                }
            }
        }
        if names.contains(&name) {
            return;
        }
        let ast = &files[place.0].ast;
        let is_it = |&id: &NodeId| ast.nodes[id].kind == N::Parameter && bases::text(ast, ast.nodes[id].name) == name;
        if self.kind(*place) == N::Class && ast.nodes[place.1].children.iter().any(is_it) {
            let class = bases::name(files, *place);
            let is_own = node.children.first().is_some_and(|&object| self.text(Some(self.node(object).span)) == "this");
            let message = match is_own {
                true => format!("'{name}' is a constructor parameter of {class}, not a member. Use `{name}` without `this.`."),
                false => format!(
                    "'{name}' is a private constructor parameter of {class}. Expose it with a member: `public: let its_{name} = {name};`."
                ),
            };
            return self.no_member(id, message, None);
        }
        let mut seen = BTreeSet::new();
        names.retain(|name| seen.insert(*name));
        // What is called was most likely meant to be a function.
        let is_called = self.ast().nodes.iter().any(|call| call.kind == N::Call && call.children.first() == Some(&id));
        let is_function = |member: &bases::Member| files[member.of.0].ast.nodes[member.node].kind == N::Function;
        let of_line = line.iter().filter(|_| is_called).flat_map(|&place| bases::members(files, place));
        let functions: Vec<_> = of_line.filter(is_function).map(|member| member.name).collect();
        let what = self.name(of);
        let (mut message, suggestion) = crate::names::no_member_called(&what, name, &functions, &names);
        if let (None, Some(&object)) = (&suggestion, node.children.first()) {
            message.push_str(&crate::narrow::advice(self.ast(), object).unwrap_or_default());
        }
        self.no_member(id, message, suggestion);
    }

    /// The member that `id` asks something of the type `of` for.
    fn asked_member(&mut self, id: NodeId, of: &Ty, name: &str) -> Option<(Place, Given)> {
        let found = self.member(of, name)?;
        self.may_use(id, found.0);
        Some(found)
    }

    /// Says so if `id` asks something for a member that only its own class can use.
    fn may_use(&mut self, id: NodeId, member: Place) {
        let Some(&class) = self.private.get(&member).filter(|_| !self.is_of_engine(member)) else { return };
        let files: &'r [File<'s>] = &self.res.files;
        let (ast, node) = (self.ast(), self.node(id));
        let is_partial = |place: Place| bases::has_word(&files[place.0].ast, &files[place.0].ast.nodes[place.1], "partial");
        // A class can stand in several files.
        let is_class = |own: Place| {
            own == class || bases::name(files, own) == bases::name(files, class) && is_partial(own) && is_partial(class)
        };
        let mut around = ast.nodes[ast.root].children.iter().filter(|&&one| {
            let one = &ast.nodes[one];
            one.kind == N::Class && one.span.start <= node.span.start && node.span.end <= one.span.end
        });
        if around.any(|&one| is_class((self.file, one))) {
            return;
        }
        let span = node.name.unwrap_or(node.span);
        let message = crate::names::private(self.text(Some(span)), bases::name(files, class));
        let mut found = Site { file: self.file, span }.error("R002", message);
        let declared = &files[member.0].ast.nodes[member.1];
        let site = Site { file: member.0, span: declared.name.unwrap_or(declared.span) };
        found.related.push(site);
        found.fixes.extend(make_public(files, site));
        self.found.push(found);
    }

    /// The same for `Hero.most`, which belongs to the class itself.
    fn may_use_static(&mut self, id: NodeId, member: Place) {
        if self.node(id).kind != N::Member || self.private.contains_key(&member) {
            return self.may_use(id, member);
        }
        if !matches!(self.kind(member), N::Function | N::Let | N::Var | N::Const) {
            return;
        }
        let of = self.of(member.0);
        if of_static(of, member.1) == Some(Visibility::Private) {
            let nodes = &of.ast.nodes;
            let mut classes = nodes[of.ast.root].children.iter();
            if let Some(&class) = classes.find(|&&class| of.ast.statics(class).any(|one| one == member.1)) {
                self.private.insert(member, (member.0, class));
                self.may_use(id, member);
            }
        }
    }

    /// What a type of the library has under the name that `id` asks it for.
    fn part_of(&mut self, id: NodeId, made: &'static library::Made) -> Option<&'static library::Part> {
        let name = self.text(self.node(id).name);
        let found = made.parts.iter().find(|part| part.name == name);
        if found.is_none() && !name.is_empty() && !self.added.contains(name) {
            let names: Vec<_> = made.parts.iter().map(|part| part.name).collect();
            let (message, suggestion) = crate::names::no_member(made.name, name, &names);
            self.no_member(id, message, suggestion);
        }
        found
    }

    /// A call of what a type of the library has.
    fn call_part(&mut self, id: NodeId, made: &'static library::Made, given: &[NodeId]) -> Ty {
        let callee = self.node(id).children[0];
        let Some(part) = self.part_of(callee, made) else {
            self.arguments(given);
            return Any;
        };
        let Some(function) = part.calls().and_then(library::signature) else {
            let ty = part.ty().map_or(Any, Self::of_library);
            return self.call_value(&ty, given);
        };
        self.answers.parts.extend(part.calls().map(|path| ((self.file, id), path)));
        // The first one is the value itself.
        let takes = &function.params[1..];
        let least = takes.iter().filter(|word| !word.ends_with('?')).count();
        self.count_given(id, part.name, least, takes.len());
        for (at, &argument) in given.iter().enumerate() {
            match (self.value_of(argument), takes.get(at)) {
                (Some(value), Some(&word)) if word != "dynamic" => self.fits(value, &Self::of_library(word)),
                _ => self.arguments(&[argument]),
            }
        }
        Self::of_library(function.result)
    }

    /// Whether a `try` stands around it, which says what counts if it doesn't work.
    fn is_tried(&self, id: NodeId) -> bool {
        let (ast, at) = (self.ast(), self.node(id).span);
        let holds = |&first: &NodeId| ast.nodes[first].span.start <= at.start && at.end <= ast.nodes[first].span.end;
        ast.nodes.iter().any(|node| node.kind == N::Try && node.children.first().is_some_and(holds))
    }

    fn no_member(&mut self, id: NodeId, message: String, suggestion: Option<String>) {
        let node = self.node(id);
        let span = node.name.unwrap_or(node.span);
        // What it doesn't have anyway needs no question first.
        let site = Site { file: self.file, span: node.span };
        self.found.retain(|one| one.code != "T016" || one.site != site);
        let mut found = Site { file: self.file, span }.error("T010", message);
        found.suggestion = suggestion;
        self.found.push(found);
    }

    /// The type of the name `id`, which is an `own`, with what an `is` around it says.
    fn narrowed(&mut self, id: NodeId, own: Ty) -> Ty {
        let span = self.node(id).span;
        let all = self.refs.get(&(self.file, id)).and_then(|&slot| self.narrowings.get(&(self.file, slot)));
        let mut around = all.into_iter().flatten().rev();
        let Some(one) = around.find(|one| one.within.start <= span.start && span.end <= one.within.end) else {
            return own;
        };
        let asked = children(self.ast(), one.question, N::Type).next();
        let asked = asked.map(|ty| self.read(self.file, ty));
        // Something else can be in a variable by now, then nobody knows.
        if self.target(id).is_some_and(|place| self.kind(place) == N::Var) {
            return Any;
        }
        match (&asked, &own) {
            // It is one of these already, and more is known about it.
            (Some(Made(wide, _)), Made(known, _))
                if known == wide || bases::chain(&self.res.files, *known).contains(wide) =>
            {
                own
            }
            (Some(Made(..)), _) => asked.unwrap_or(Any),
            _ => own,
        }
    }

    // ---- statements ---------------------------------------------------------------

    fn file(&mut self, file: usize) {
        self.file = file;
        let ast = self.ast();
        let top = &ast.nodes[ast.root].children;
        // Scenes, prefabs, layouts and projects have checks of their own.
        let other = |&id: &NodeId| {
            matches!(
                ast.nodes[id].kind,
                N::Scene | N::Prefab | N::Layout | N::Project | N::Style
            )
        };
        if !top.iter().any(other) {
            self.found.extend(crate::arguments::mistakes(self.res, file));
            self.found.extend(crate::tests::mistakes(self.res, file));
            self.all(top);
            if self.asks_null {
                self.idle();
            }
        }
    }

    fn all(&mut self, ids: &[NodeId]) {
        for &id in ids {
            self.visit(id);
        }
    }

    fn visit(&mut self, id: NodeId) {
        let node = self.node(id);
        let place = (self.file, id);
        match node.kind {
            N::Type
            | N::TypeParameter
            | N::Annotation
            | N::Access
            | N::Contract
            | N::Using
            | N::Import
            | N::Namespace => {}
            N::Enum | N::Union => {
                for case in children(self.ast(), id, N::Variant) {
                    children(self.ast(), case, N::Parameter).for_each(|value| self.ruled((self.file, value)));
                }
            }
            N::Alias => self.ruled(place),
            N::Let | N::Var | N::Const | N::Field | N::Parameter => {
                self.ruled(place);
                let Some(initial) = self.initial(place) else {
                    return;
                };
                self.lies_in(initial, place);
                let ty = match self.written(place) {
                    Some(want) => {
                        self.fits(initial, &want);
                        want
                    }
                    None => {
                        let mut ty = self.expr(initial, None);
                        let is_taken_apart = children(self.ast(), id, N::Pattern).next().is_some();
                        if is_taken_apart {
                            ty = self.needs(initial, ty);
                        }
                        self.remember(initial, &ty);
                        if !self.changed.contains(&place) && !is_taken_apart && node.kind != N::Parameter {
                            // So nobody who asks for it has to look at the value again.
                            let kept = self.kept(initial, ty.clone());
                            self.known.entry(place).or_insert(Some(kept));
                        }
                        ty
                    }
                };
                self.take_apart(id, &ty);
            }
            N::Function => {
                for parameter in children(self.ast(), id, N::Parameter) {
                    self.visit(parameter);
                }
                self.hands_before(id);
                self.ruled(place);
                let mut result = self.written(place).unwrap_or(Any);
                if let Some(gives) = self.gives_a_task(id, &result) {
                    result = gives;
                }
                let is_body = |&&c: &&NodeId| {
                    !matches!(
                        self.node(c).kind,
                        N::Parameter | N::Type | N::Limits | N::Rule | N::TypeParameter | N::Annotation
                    )
                };
                let body = node.children.last().filter(is_body).copied();
                for rule in children(self.ast(), id, N::Rule) {
                    self.rule(place, rule);
                }
                if let Some(body) = body {
                    if self.text(node.operator) == "on" {
                        self.gives_back(body, self.text(node.name));
                    }
                    self.functions.push(place);
                    self.body(body, result);
                    self.functions.pop();
                    self.lies_in(body, place);
                }
            }
            N::Return => {
                let result = self.results.last().cloned().unwrap_or(Any);
                let is_value = |&&c: &&NodeId| self.node(c).kind != N::Annotation;
                if let Some(&value) = node.children.iter().find(is_value) {
                    self.fits(value, &result);
                    if let Some(&function) = self.functions.last() {
                        self.lies_in(value, function);
                    }
                }
            }
            N::Throw => {
                for &value in nulls::parts(self.ast(), id) {
                    let got = self.some(value);
                    let is_object = self.node(value).kind == N::Object;
                    if is_object || self.clash(&TEXT, &got) && self.clash(&ERROR, &got) {
                        let found = if is_object { "an object".into() } else { self.name(&got) };
                        let message = format!("`throw` requires text or an Error, got {found}.");
                        self.found.push(Site { file: self.file, span: self.node(value).span }.error("T010", message));
                    }
                }
            }
            // An `invariant` of a type. A function sees to its own.
            N::Rule => self.rule(place, id),
            N::Assert => {
                let c = nulls::parts(self.ast(), id);
                if let Some(&condition) = c.first() {
                    self.fits(condition, &BOOL);
                }
                if let Some(&said) = c.get(1) {
                    self.fits(said, &TEXT);
                }
            }
            // In an editor an `@if` may stand in front of these two.
            N::Assignment => {
                let [.., to, value] = node.children[..] else {
                    return self.all(&node.children);
                };
                let replaces = self.text(node.operator) == "=";
                (self.lane, self.last) = (None, None);
                let mut want = match self.node(to).kind {
                    N::Index if self.node(to).children.len() == 2 => self.item(to, if replaces { Use::Set } else { Use::Change }),
                    _ => self.expr(to, None),
                };
                // What the variable holds behind this line is no question here.
                if replaces && self.node(to).kind == N::Name && let ty @ Maybe(_) = self.named(to) {
                    want = ty;
                }
                self.pauses(to);
                let member = self.last.filter(|(id, _)| *id == to).map(|(_, member)| member);
                if let Some(place) = self.target(to).or(member).filter(|_| replaces) {
                    self.lies_in(value, place);
                }
                let is_known = self.target(to).or(member).is_some();
                if let Some(ty) = member.and_then(|member| self.keeps_as(to, member)) {
                    want = ty;
                }
                // A part of a vector takes any number.
                if self.lane == Some(to) {
                    want = One("float");
                }
                match replaces {
                    true if !is_known && want == Any && self.node(to).kind == N::Member => {
                        self.fits(value, &want);
                        self.perhaps(to, value);
                    }
                    true => self.fits(value, &want),
                    false => {
                        self.needs(to, want);
                        self.some(value);
                    }
                }
            }
            N::For => {
                let [.., names, items, body] = node.children[..] else {
                    return self.all(&node.children);
                };
                let of = match self.node(items).kind {
                    N::Range => {
                        self.expr(items, None);
                        List(INT.into())
                    }
                    _ => self.some(items),
                };
                self.loops_over(items, &of);
                self.each(names, &of);
                self.visit(body);
                if self.node(items).kind == N::Range {
                    self.ends_one_off(names, items, body);
                }
            }
            N::Class => {
                // With this it is known which members of its base are private, before one of them is asked for.
                self.members((self.file, id));
                self.all(&node.children);
            }
            N::Shape
            | N::Interface
            | N::Extend
            | N::Static
            | N::Break
            | N::Continue => {
                self.all(&node.children);
            }
            N::Statement => {
                for &value in &node.children {
                    let gives = self.expr(value, None);
                    let waits = self.node(self.bare(value));
                    if !matches!(gives, One("duration" | "frames")) || waits.kind != N::Unary || self.text(waits.operator) != "await" {
                        continue;
                    }
                    if let [call] = waits.children[..] {
                        self.timed.push(((self.file, self.bare(call)), waits.span));
                    }
                }
            }
            N::While => {
                if let Some((&condition, body)) = nulls::parts(self.ast(), id).split_first() {
                    self.some(condition);
                    self.all(body);
                }
            }
            // `expr` gives what stands above back to this function, so each of these has to end here.
            _ => {
                self.expr(id, None);
            }
        }
    }

    /// Tells of a value behind a `return` in the hook `name`, which nobody would get.
    fn gives_back(&mut self, id: NodeId, name: &str) {
        let node = self.node(id);
        match (node.kind, nulls::parts(self.ast(), id)) {
            (N::Lambda | N::Function, _) => {}
            (N::Return, &[value]) => {
                let message = format!("`on {name}` can't return a value. Use `return;`.");
                self.found.push(self.site(value).error("T010", message));
            }
            _ => node.children.iter().for_each(|&child| self.gives_back(child, name)),
        }
    }

    /// The names in a `let (a, b) = …`, `let [a, b] = …` or `let {x, y} = …`.
    fn take_apart(&mut self, id: NodeId, of: &Ty) {
        let pattern = children(self.ast(), id, N::Pattern).next();
        if let Some(pattern) = pattern {
            // One that gets another value may get any.
            let changes = self.changed.contains(&(self.file, id));
            self.parts(pattern, if changes { &Any } else { of });
        }
    }

    /// Gives each name in brackets its part of something with the type `of`.
    fn parts(&mut self, pattern: NodeId, of: &Ty) {
        let node = self.node(pattern);
        let by_name = self.spelled(pattern).starts_with('{');
        if let Tuple(items) = of
            && !by_name
            && node.children.len() > items.len()
        {
            let message = format!(
                "{} names for a value with {} parts.",
                node.children.len(),
                items.len()
            );
            let site = Site {
                file: self.file,
                span: node.span,
            };
            self.found.push(site.error("T010", message));
        }
        for (at, &part) in node.children.iter().enumerate() {
            let inner = self.node(part);
            let ty = match of {
                Tuple(items) if !by_name => items.get(at).cloned(),
                List(item) if !by_name => Some((**item).clone()),
                Made(..) if by_name => {
                    let member = self.member(of, self.text(inner.name));
                    member.map(|(member, given)| Self::with(&self.member_type(member), &given))
                }
                _ => None,
            };
            match (inner.kind, inner.name, ty) {
                (N::Name, Some(name), Some(ty)) => {
                    self.handed.insert((self.file, name.start), ty);
                }
                (N::Pattern, _, Some(ty)) => self.parts(part, &ty),
                _ => {}
            }
        }
    }

    /// Whether a loop can go over the value at `items`.
    fn loops_over(&mut self, items: NodeId, of: &Ty) {
        let fits = match of {
            One(name) => !(is_number(name) || matches!(*name, "bool" | "quat" | "mat4") || lanes(name).is_some()),
            Func(..) | Task(_) => false,
            _ => true,
        };
        if fits {
            return;
        }
        let mut message = format!("A loop requires a list, a map, text or a range, got {}.", self.name(of));
        let site = Site { file: self.file, span: self.node(items).span };
        let range = (*of == INT).then(|| format!("0..{}", self.spelled(items)));
        if let Some(range) = &range {
            message.push_str(&format!(" Use `for i in {range}` to count."));
        }
        let found = site.error("T010", message);
        self.found.push(match range {
            Some(range) => found.instead(range),
            None => found,
        });
    }

    /// Tells of an index below 0, as other languages count from the end.
    fn counts_from_the_end(&mut self, at: NodeId) {
        let back = self.spelled(at).strip_prefix('-').and_then(|number| number.trim().parse::<u32>().ok());
        let Some(back) = back.filter(|&back| back > 0) else { return };
        let message = format!("An index can't be negative. Use `[^{back}]` to count from the end.");
        self.found.push(Site { file: self.file, span: self.node(at).span }.error("T010", message).instead(format!("^{back}")));
    }

    /// The names of a `for`.
    fn each(&mut self, pattern: NodeId, of: &Ty) {
        // One that gets another value may get any.
        if self.changed.contains(&(self.file, pattern)) {
            return;
        }
        let (first, item) = match of {
            List(item) => (INT, &**item),
            Map(item) => (TEXT, &**item),
            _ => return,
        };
        let ast = self.ast();
        let words = ast
            .tokens_in(self.node(pattern).span)
            .iter()
            .filter(|token| token.kind == K::Word);
        let places: Vec<_> = words.map(|word| (self.file, word.span.start)).collect();
        let apart = ast.taken_apart(pattern);
        let (whole, parts) = places.split_at(places.len() - apart);
        let mut whole = whole.iter().rev();
        if apart == 0 {
            self.handed
                .extend(whole.next().map(|&last| (last, item.clone())));
        }
        self.handed
            .extend(whole.next().map(|&place| (place, first)));
        let item = match item {
            Maybe(some) => &**some,
            item => item,
        };
        let Tuple(items) = item else {
            if apart > 0
                && !matches!(item, Any | Param(_) | List(_))
                && !matches!(item, One(name) if lanes(name).is_some())
            {
                let mut message = format!(
                    "{apart} names in parentheses, but each item is a single {}.",
                    self.name(item)
                );
                if apart == 2 && places.len() == 2 {
                    let first = if matches!(of, Map(_)) { "key" } else { "index" };
                    message.push_str(&format!(" Without parentheses (`for a, b in …`), the first name is the {first}."));
                }
                let site = Site {
                    file: self.file,
                    span: self.node(pattern).span,
                };
                self.found.push(site.error("T010", message));
            }
            return;
        };
        if apart > items.len() {
            let message = format!(
                "{apart} names in parentheses, but each item has {} parts.",
                items.len()
            );
            let site = Site {
                file: self.file,
                span: self.node(pattern).span,
            };
            self.found.push(site.error("T010", message));
        }
        self.handed
            .extend(parts.iter().copied().zip(items.iter().cloned()));
    }

    /// What a function does, which gives back a `result`.
    fn body(&mut self, id: NodeId, result: Ty) {
        self.results.push(result.clone());
        self.fits(id, &result);
        self.results.pop();
    }

    // ---- values ---------------------------------------------------------------------

    /// Says so if the value at `id` isn't a `want`.
    fn fits(&mut self, id: NodeId, want: &Ty) {
        self.fitted(id, want);
    }

    /// The same, and the type it has.
    fn fitted(&mut self, id: NodeId, want: &Ty) -> Ty {
        let got = self.fitting(id, want, matches!(want, Any | Null | Param(_) | Maybe(_)));
        self.remember(id, &got);
        got
    }

    /// The same, where `null` may be a value or not. One of several ways to a value is looked at by itself.
    fn fitting(&mut self, id: NodeId, want: &Ty, null: bool) -> Ty {
        let node = self.node(id);
        let c = nulls::parts(self.ast(), id);
        match node.kind {
            N::Group | N::Tail if c.len() == 1 => return self.fitting(c[0], want, null),
            N::Block => {
                let Some((&last, before)) = c.split_last() else {
                    return Any;
                };
                self.all(before);
                if self.node(last).kind == N::Tail || gives(self.ast(), last) {
                    return self.fitting(last, want, null);
                }
                self.visit(last);
                return Any;
            }
            N::If | N::Conditional if c.len() >= 2 => {
                self.some(c[0]);
                let ty = self.ways(&c[1..], want, null);
                return if c.len() == 3 { ty } else { Any };
            }
            N::Try if c.len() == 2 => {
                self.caught(id);
                return self.ways(c, want, null);
            }
            N::Switch if c.len() > 1 => {
                let of = self.expr(c[0], None);
                let mut all = None;
                self.others(id, want, &of);
                for &arm in &c[1..] {
                    if let Some(result) = self.arm(arm, &of) {
                        self.gives_something(result, want);
                        let ty = self.fitting(result, want, null);
                        all = Some(self.also(all, ty));
                    }
                }
                return all.unwrap_or(Any);
            }
            N::Binary if self.text(node.operator) == "??" && c.len() == 2 => {
                let (a, b) = (self.fitting(c[0], want, true), self.fitting(c[1], want, null));
                return match a {
                    Maybe(some) if *some == b => b,
                    _ => Any,
                };
            }
            _ => {}
        }
        let got = self.expr(id, Some(want));
        self.compare(id, want, &got);
        match null {
            true => got,
            false => self.needs(id, got),
        }
    }

    /// Says so if a `match` that has to give a `want` has nothing for a value that no arm names. What it leaves out of an
    /// enum is said by `absent`. The value it looks at is an `of`.
    fn others(&mut self, id: NodeId, want: &Ty, of: &Ty) {
        if matches!(want, Any | Null | Param(_) | Maybe(_)) {
            return;
        }
        let node = self.node(id);
        // A name is a case of an enum or a union, but only a text beside a text.
        let has_cases = !matches!(of, One(_)) && !matches!(of, Maybe(some) if matches!(**some, One(_)));
        let mut names_cases = false;
        let mut covered = BTreeSet::new();
        for arm in node.children[1..].iter().filter_map(|&arm| self.ast().arm(arm)) {
            for &pattern in arm.patterns {
                let said = self.spelled(pattern).trim();
                let is_name = said.starts_with(|c: char| c.is_alphabetic() || c == '_');
                names_cases |= has_cases && is_name && !matches!(said, "_" | "true" | "false" | "null");
                if arm.guard.is_none() {
                    covered.insert(said);
                }
            }
        }
        if covered.contains("_") {
            return;
        }
        let covers_all = names_cases || covered.contains("true") && covered.contains("false");
        let lacks_null = self.asks_null && matches!(of, Maybe(_)) && !covered.contains("null");
        let (left_out, pattern) = match covers_all {
            true if lacks_null => ("`null`", "null"),
            true => return,
            false => ("other values", "_"),
        };
        let word = Span { end: node.span.start + "match".len(), ..node.span };
        let message = format!("No arm for {left_out}. It must return {}. Add `{pattern} => …`.", self.name(want));
        self.found.push(Site { file: self.file, span: word }.error("T006", message));
    }

    /// Says so if a way through what stands behind an arrow ends without a value or with `null`, and a `want` is needed.
    fn gives_something(&mut self, id: NodeId, want: &Ty) {
        if matches!(want, Any | Null | Param(_) | Maybe(_)) {
            return;
        }
        let node = self.node(id);
        let c = nulls::parts(self.ast(), id);
        let found = match node.kind {
            N::Group | N::Tail if c.len() == 1 => return self.gives_something(c[0], want),
            N::If | N::Conditional if c.len() == 3 => {
                self.gives_something(c[1], want);
                return self.gives_something(c[2], want);
            }
            N::Block => match c.last() {
                Some(_) if leaves(self.ast(), id) => return,
                Some(&last) if matches!(self.node(last).kind, N::Tail | N::If) => {
                    return self.gives_something(last, want);
                }
                last => return self.lacks(last.copied().unwrap_or(id), want, "nothing"),
            },
            N::If => "nothing",
            N::Literal if self.literal(id) == Null => "null",
            _ => return,
        };
        self.lacks(id, want, found);
    }

    fn lacks(&mut self, id: NodeId, want: &Ty, found: &str) {
        let site = Site { file: self.file, span: self.node(id).span };
        let message = format!("Expected {}, found {found}.", self.name(want));
        self.found.push(site.error("T010", message));
    }

    /// What the name in `catch (error)` stands for.
    fn caught(&mut self, id: NodeId) {
        if let Some(name) = self.node(id).name {
            self.handed.insert((self.file, name.start), ERROR);
        }
    }

    fn ways(&mut self, ways: &[NodeId], want: &Ty, null: bool) -> Ty {
        let mut all = None;
        for &way in ways {
            let ty = self.fitting(way, want, null);
            all = Some(self.also(all, ty));
        }
        all.unwrap_or(Any)
    }

    /// The type of the ways so far and of one more.
    fn also(&self, before: Option<Ty>, ty: Ty) -> Ty {
        match before {
            Some(before) => self.either(before, ty),
            None => ty,
        }
    }

    /// The type of a value that has to be something.
    fn some(&mut self, id: NodeId) -> Ty {
        let ty = self.expr(id, None);
        self.needs(id, ty)
    }

    /// Says so if the value at `id`, which has the type `of`, may be `null`, and gives the type it has otherwise.
    fn needs(&mut self, id: NodeId, of: Ty) -> Ty {
        let Maybe(some) = of else { return of };
        let what = self.spelled(id);
        let other = match &*some {
            One("int") => "0",
            One("float" | "f32") => "0.0",
            One("text") => "\"\"",
            One("bool") => "false",
            List(_) => "[]",
            _ => "",
        };
        let is_short = what.len() < 40 && !what.contains('\n') && !other.is_empty();
        let instead = is_short.then(|| match self.node(id).kind {
            N::Name | N::Member | N::Call | N::Index | N::Group => format!("{what} ?? {other}"),
            _ => format!("({what}) ?? {other}"),
        });
        self.may_be_null(id, what, instead);
        (*some).clone()
    }

    /// Says so if the value at `id` is a task where what comes of it is wanted, and gives the type of that.
    fn waited(&mut self, id: NodeId, of: Ty) -> Ty {
        let Task(gives) = &of else { return of };
        let site = Site { file: self.file, span: self.node(id).span };
        self.found.push(site.error("T010", format!("This is {}, not its result. Add `await` before it.", self.name(&of))));
        (**gives).clone()
    }

    fn may_be_null(&mut self, id: NodeId, what: &str, instead: Option<String>) {
        if self.asks_null {
            let site = Site { file: self.file, span: self.node(id).span };
            self.found.push(site.error("T016", nulls::message(what, instead)));
        }
    }

    /// A name that gets the value at `id` isn't `null` behind that. A value of which nothing is known counts as one.
    fn remember(&mut self, id: NodeId, of: &Ty) {
        if self.asks_null && (!matches!(of, Maybe(_) | Null) || nulls::is_something(self.ast(), id)) {
            self.there.insert((self.file, id));
        }
    }

    /// The type of the name or path at `id`, which has the type `of` as long as nobody asked whether it is `null`.
    fn asked(&self, id: NodeId, of: Ty) -> Ty {
        let Maybe(some) = &of else { return of };
        if !self.asks_null {
            return of;
        }
        let sure = self.sure[self.file].get_or_init(|| nulls::sure(self.ast()));
        match sure.get(&id) {
            Some(values) if values.iter().all(|&value| self.there.contains(&(self.file, value))) => (**some).clone(),
            _ => of,
        }
    }

    fn compare(&mut self, id: NodeId, want: &Ty, got: &Ty) {
        if !self.clash(want, got) {
            return;
        }
        let mut message = format!("Expected {}, found {}.", self.name(want), self.name(got));
        let want = if let Maybe(some) = want { some } else { want };
        if let (One(unit), One(got)) = (want, got)
            && unit_type(unit).is_some()
        {
            // A number that is written out counts frames, pixels or a part of a hundred. An angle and a time say their unit.
            let is_plain = is_number(got) && limits::amount(self.ast(), id).is_some_and(|amount| amount.unit.is_empty());
            if is_plain && !matches!(*unit, "angle" | "duration") && (*unit != "frames" || *got == "int") {
                return;
            }
            let number = self.spelled(id);
            message.push_str(&match (*unit, *got) {
                ("angle", got) if is_number(got) => crate::gameplay::in_degrees(number),
                ("duration", got) if is_number(got) => crate::gameplay::in_seconds(number),
                ("frames", "int") => " Multiply it by `1fr`.".into(),
                ("length", got) if is_number(got) => " Multiply it by `1px`.".into(),
                ("percent", got) if is_number(got) => " Multiply it by `1%`.".into(),
                ("duration", "frames") => " Frames have no fixed duration. Use a time, for example `200ms`.".into(),
                ("frames", "duration") => " Use a number of frames, for example `12fr`.".into(),
                _ => String::new(),
            });
        }
        if let Task(gives) = got
            && !self.clash(want, gives)
        {
            message.push_str(" Add `await` before it.");
        }
        let site = Site {
            file: self.file,
            span: self.node(id).span,
        };
        self.found.push(site.error("T010", message));
    }

    /// Visits the condition of a case and gives what stands behind its arrow.
    fn arm(&mut self, arm: NodeId, of: &Ty) -> Option<NodeId> {
        let arm = self.ast().arm(arm)?;
        self.patterns(arm.patterns, of);
        // Several cases name nothing.
        let pattern = arm.patterns[0];
        let names = &self.node(pattern).children;
        if let Made(union, args) = of
            && self.kind(*union) == N::Union
        {
            let case = self.spelled(pattern).split('(').next().unwrap_or("").trim();
            let case = case.rsplit('.').next().unwrap_or("");
            let given = self.given(*union, args);
            let takes = self.case(*union, case).unwrap_or_default();
            // The first is the case itself.
            for (&name, takes) in names.iter().skip(1).zip(takes) {
                if self.node(name).kind == N::Name {
                    self.known
                        .insert((self.file, name), Some(Self::with(&takes.ty, &given)));
                }
            }
        }
        if let Some(guard) = arm.guard {
            self.some(guard);
        }
        Some(arm.result)
    }

    /// Says so if an `of` can never be what stands in front of an arrow.
    fn patterns(&mut self, patterns: &'r [NodeId], of: &Ty) {
        let of = match of {
            Maybe(some) => &**some,
            of => of,
        };
        for &pattern in patterns {
            let Some(&head) = self.node(pattern).children.first() else { continue };
            if self.node(head).kind != N::Path {
                let got = self.expr(head, Some(of));
                self.compare(head, of, &got);
                continue;
            }
            let said = self.spelled(head).trim();
            let name = said.rsplit('.').next().unwrap_or(said).trim();
            if matches!(name, "" | "_" | "true" | "false" | "null") {
                continue;
            }
            let start = self.node(head).span.start + said.len() - name.len();
            let span = Span { start, end: start + name.len() };
            match of {
                Made(place, _) => self.known_case(span, *place, name),
                One(ty) if *ty == "bool" || is_number(ty) => {
                    let message = format!(
                        "An arm can only be a case or text, but the type is {ty}. Use `_ when … == {said} => …`."
                    );
                    self.found.push(Site { file: self.file, span }.error("T010", message));
                }
                _ => {}
            }
        }
    }

    /// Says so if an enum or a union has no case called `name`.
    fn known_case(&mut self, span: Span, of: Place, name: &str) {
        let what = match self.kind(of) {
            N::Enum | N::Union => self.name(&Made(of, vec![])),
            _ => return,
        };
        let ast = &self.of(of.0).ast;
        let cases: Vec<_> = children(ast, of.1, N::Variant).map(|case| bases::text(ast, ast.nodes[case].name)).collect();
        if name.is_empty() || cases.contains(&name) || self.added.contains(name) {
            return;
        }
        let (message, suggestion) = crate::names::no_member(&what, name, &cases);
        let mut found = Site { file: self.file, span }.error("T010", message.replacen(" member ", " case ", 1));
        found.suggestion = suggestion;
        self.found.push(found);
    }

    fn has_case(&self, of: Place, name: &str) -> bool {
        let ast = &self.of(of.0).ast;
        self.kind(of) == N::Enum && children(ast, of.1, N::Variant).any(|case| bases::text(ast, ast.nodes[case].name) == name)
    }

    /// Notes for lowering that the name `id` is a case of the enum `of`, beside which it stands. Lowering keeps no type of
    /// something that may be `null`.
    fn case_alone(&mut self, id: NodeId, of: &Ty) {
        let of = if let Maybe(some) = of { some } else { of };
        if let Made(place, _) = of
            && self.node(id).kind == N::Name
            && !self.refs.contains_key(&(self.file, id))
            && matches!(self.kind(*place), N::Enum | N::Union)
        {
            self.answers.cases.insert((self.file, id), *place);
        }
    }

    /// What stands in the brackets of a case of a union.
    fn case(&mut self, union: Place, name: &str) -> Option<Vec<Takes>> {
        let ast = &self.of(union.0).ast;
        let case = children(ast, union.1, N::Variant)
            .find(|&case| bases::text(ast, ast.nodes[case].name) == name)?;
        Some(self.takes(union.0, case))
    }

    /// What is known of a value that has to be a `want` and is a `got`. If it is something else, that has been said.
    fn surer(&self, want: &Ty, got: Ty) -> Ty {
        fn is_open(ty: &Ty) -> bool {
            match ty {
                Any => true,
                List(of) | Map(of) | Task(of) | Maybe(of) => is_open(of),
                Tuple(items) | Made(_, items) => items.iter().any(is_open),
                Func(takes, gives) => takes.iter().any(is_open) || is_open(gives),
                _ => false,
            }
        }
        match is_open(want) && !self.clash(want, &got) {
            true => got,
            false => want.clone(),
        }
    }

    /// The type of several ways to one value.
    fn either(&self, a: Ty, b: Ty) -> Ty {
        match (a, b) {
            (Null, Null) => Null,
            (Null, Maybe(some)) | (Maybe(some), Null) => Maybe(some),
            (Null, Any) | (Any, Null) => Any,
            (Null, some) | (some, Null) => Maybe(some.into()),
            (a, b) if a == b => a,
            (Maybe(a), b) | (b, Maybe(a)) if *a == b => Maybe(a),
            _ => Any,
        }
    }

    /// The type of the value at `id`, where a `want` is needed. Visits everything in it.
    fn expr(&mut self, id: NodeId, want: Option<&Ty>) -> Ty {
        let got = self.value(id, want);
        if let Some(want) = want {
            self.becomes(id, want, &got);
        }
        got
    }

    /// Notes for lowering that the value at `id`, a `got`, has to become a `want`.
    fn becomes(&mut self, id: NodeId, want: &Ty, got: &Ty) {
        let want = if let Maybe(some) = want { some } else { want };
        let is_new = match self.node(id).kind {
            // The ways to a value are looked at one by one.
            N::Group | N::Tail | N::Block | N::If | N::Conditional | N::Try | N::Switch => return,
            N::Object | N::List | N::Table | N::Tuple => true,
            _ => match got {
                Null => false,
                Maybe(some) => **some != *want,
                got => got != want,
            },
        };
        if is_new && let Some(want) = written(want) {
            self.answers.becomes.insert((self.file, id), want);
        }
    }

    fn value(&mut self, id: NodeId, want: Option<&Ty>) -> Ty {
        let node = self.node(id);
        let c = nulls::parts(self.ast(), id);
        let wanted = match want {
            Some(Maybe(some)) => Some(&**some),
            want => want,
        };
        match node.kind {
            N::Literal => self.literal(id),
            N::Interpolation => {
                self.all(c);
                TEXT
            }
            N::Name => {
                let ty = self.named(id);
                self.asked(id, ty)
            }
            N::Group | N::Tail if c.len() == 1 => self.expr(c[0], want),
            N::Block => {
                let Some((&last, before)) = c.split_last() else {
                    return Any;
                };
                self.all(before);
                if self.node(last).kind == N::Tail {
                    return self.expr(last, want);
                }
                self.visit(last);
                Any
            }
            N::If if c.len() == 2 => {
                self.some(c[0]);
                self.visit(c[1]);
                Any
            }
            N::If | N::Conditional if c.len() == 3 => {
                self.some(c[0]);
                let (a, b) = (self.expr(c[1], want), self.expr(c[2], want));
                self.either(a, b)
            }
            N::Try if c.len() == 2 => {
                self.caught(id);
                let (a, b) = (self.expr(c[0], want), self.expr(c[1], want));
                self.either(a, b)
            }
            N::Switch if c.len() > 1 => {
                let of = self.expr(c[0], None);
                let mut all = None;
                for &arm in &c[1..] {
                    let Some(result) = self.arm(arm, &of) else {
                        continue;
                    };
                    let ty = self.expr(result, want);
                    all = Some(self.also(all, ty));
                }
                all.unwrap_or(Any)
            }
            N::Unary if !c.is_empty() => {
                let mut of = self.expr(c[0], None);
                self.all(&c[1..]);
                if matches!(self.text(node.operator), "!" | "-" | "+") {
                    of = self.needs(c[0], of);
                    of = self.waited(c[0], of);
                }
                match (self.text(node.operator), of) {
                    ("!", _) => BOOL,
                    ("await", Task(gives)) => (*gives).clone(),
                    // Without a task there is nothing to wait for, and nothing comes out.
                    ("await", Maybe(some)) if c.len() == 1 && matches!(*some, Task(_)) => match &*some {
                        Task(gives) if matches!(**gives, Maybe(_) | Any) => (**gives).clone(),
                        Task(gives) => Maybe(gives.clone()),
                        _ => Any,
                    },
                    // Whoever calls a function that waits waits with it, and gets what it gives, with a limit as well.
                    ("await", gives) if self.node(self.bare(c[0])).kind == N::Call => gives,
                    ("-" | "+", One(name)) if is_number(name) || unit_type(name).is_some() => One(name),
                    _ => Any,
                }
            }
            N::Binary if c.len() == 2 => {
                let (mut a, mut b) = (self.expr(c[0], None), self.expr(c[1], None));
                let operator = self.text(node.operator);
                if operator == "+" {
                    c.iter().for_each(|&side| self.kept_braces(side));
                }
                if !matches!(operator, "==" | "!=" | "??" | "in") {
                    a = self.needs(c[0], a);
                    a = self.waited(c[0], a);
                }
                if !matches!(operator, "==" | "!=" | "??") {
                    b = self.needs(c[1], b);
                    b = self.waited(c[1], b);
                }
                if matches!(operator, "==" | "!=") {
                    // A task is the same as another one or `null`, and never what it gives.
                    let is_result = |other: &Ty| !matches!(other, Task(_) | Null | Any | Maybe(_) | Param(_));
                    if is_result(&b) {
                        a = self.waited(c[0], a);
                    } else if is_result(&a) {
                        b = self.waited(c[1], b);
                    }
                    self.case_alone(c[0], &b);
                    self.case_alone(c[1], &a);
                }
                let list = self.bare(c[1]);
                if operator == "in" && self.node(list).kind == N::List {
                    self.node(list).children.iter().for_each(|&item| self.case_alone(item, &a));
                }
                // What has the key has an item for it.
                if operator == "in" && matches!(&b, Map(item) if !matches!(**item, Maybe(_) | Null)) {
                    self.there.insert((self.file, id));
                }
                if matches!(operator, "/" | "%") && (&a, &b) == (&INT, &INT) && self.spelled(c[1]) == "0" && !self.is_tried(id) {
                    self.found.push(Site { file: self.file, span: self.node(c[1]).span }.error("T010", "Division by zero."));
                }
                match (operator, a, b) {
                    ("==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" | "in", ..) => BOOL,
                    ("??", Maybe(some), b) if *some == b => b,
                    ("+" | "-" | "*" | "/" | "%", One(a), One(b)) if a == b && is_number(a) => {
                        One(a)
                    }
                    ("+" | "-" | "%", One(a), One(b)) if a == b && unit_type(a).is_some() => One(a),
                    ("*" | "/", One(unit), One(by)) if unit_type(unit).is_some() && is_number(by) => One(unit),
                    ("*", One(by), One(unit)) if unit_type(unit).is_some() && is_number(by) => One(unit),
                    // How many times the one goes into the other.
                    ("/", One(a), One(b)) if a == b && unit_type(a).is_some() => One("float"),
                    ("+", TEXT, TEXT) => TEXT,
                    _ => Any,
                }
            }
            N::CompareChain => {
                for &one in c {
                    let ty = self.some(one);
                    self.waited(one, ty);
                }
                BOOL
            }
            N::Is => {
                self.expr(c[0], None);
                BOOL
            }
            N::Range => {
                for &end in c {
                    self.some(end);
                }
                Any
            }
            N::Cast if c.len() == 2 => {
                let of = self.expr(c[0], None);
                let ty = self.read(self.file, c[1]);
                if !matches!(ty, Maybe(_) | Any | Param(_)) {
                    self.needs(c[0], of);
                }
                ty
            }
            N::Lambda => self.lambda(id, wanted),
            N::List => {
                let item = match wanted {
                    Some(List(item)) => (**item).clone(),
                    _ => Any,
                };
                let mut all = None;
                for &id in c {
                    let ty = self.fitted(id, &item);
                    all = Some(match all {
                        Some(before) if before == ty => ty,
                        Some(_) => Any,
                        None => ty,
                    });
                }
                List(self.surer(&item, all.unwrap_or(Any)).into())
            }
            N::Tuple => {
                if let Some(Tuple(items)) = wanted
                    && items.len() == c.len()
                {
                    let items = c.iter().zip(items);
                    let items = items.map(|(&id, item)| {
                        let got = self.fitted(id, item);
                        self.surer(item, got)
                    });
                    return Tuple(items.collect());
                }
                Tuple(c.iter().map(|&id| self.expr(id, None)).collect())
            }
            N::Object if c.len() == 1 => self.object(id, c[0], wanted),
            N::Construction if c.len() == 2 => self.construction(c[0], c[1], wanted),
            N::With if c.len() == 2 => {
                let of = self.expr(c[0], want);
                let of = self.needs(c[0], of);
                match &of {
                    Made(place, args) if self.kind(*place) == N::Shape => {
                        self.answers.structs.insert((self.file, c[0]), *place);
                        let given = self.given(*place, args);
                        self.entries(c[1], *place, &given);
                    }
                    _ => self.values(c[1]),
                }
                of
            }
            N::Index if c.len() == 2 => self.item(id, Use::Read),
            N::Slice => {
                let (of, is_left_out) = self.before(c[0]);
                for &end in &c[1..] {
                    self.some(end);
                    if matches!(of, List(_) | TEXT) {
                        self.counts_from_the_end(end);
                    }
                }
                if let &[_, start, end] = &c[..] {
                    self.adds_one(id, start, end);
                }
                match of {
                    List(_) | TEXT => self.or_null(id, of, is_left_out),
                    _ => Any,
                }
            }
            N::Member => {
                let ty = self.read_member(id);
                self.asked(id, ty)
            }
            N::Call => self.call(id, wanted),
            N::Assignment
            | N::Return
            | N::Throw
            | N::Assert
            | N::For
            | N::Let
            | N::Var
            | N::Const
            | N::Function
            | N::Statement
            | N::While => {
                self.visit(id);
                Any
            }
            _ => {
                self.all(c);
                Any
            }
        }
    }

    fn literal(&self, id: NodeId) -> Ty {
        match self.spelled(id) {
            "true" | "false" => return BOOL,
            "null" => return Null,
            _ => {}
        }
        match self
            .ast()
            .tokens_in(self.node(id).span)
            .first()
            .map(|token| token.kind)
        {
            Some(K::Decimal) => INT,
            Some(K::Real) => One("float"),
            Some(K::String) => TEXT,
            Some(K::Measure) => {
                let unit = Unit::ALL.into_iter().find(|unit| self.spelled(id).ends_with(unit.suffix()));
                One(match unit {
                    Some(Unit::Ms | Unit::Seconds) => "duration",
                    Some(Unit::Frames) => "frames",
                    Some(Unit::Deg) => "angle",
                    Some(Unit::Percent) => "percent",
                    Some(_) => "length",
                    None => return Any,
                })
            }
            _ => Any,
        }
    }

    /// What a name or a path means.
    fn target(&self, id: NodeId) -> Option<Place> {
        let binding = self.res.binding(*self.refs.get(&(self.file, id))?);
        Some((binding.site.file, binding.node))
    }

    fn named(&mut self, id: NodeId) -> Ty {
        let ty = self.named_first(id);
        self.narrowed(id, ty)
    }

    /// The same without the questions around it.
    fn named_first(&mut self, id: NodeId) -> Ty {
        let binding = self
            .refs
            .get(&(self.file, id))
            .map(|&slot| self.res.binding(slot));
        if let Some(ty) =
            binding.and_then(|one| self.handed.get(&(one.site.file, one.site.span.start)))
        {
            return ty.clone();
        }
        if binding.is_none() && self.spelled(id) == "this" {
            return self.this(id);
        }
        self.target(id).map_or(Any, |place| self.declared(place))
    }

    /// The class or struct that the `this` at `id` stands in.
    fn this(&mut self, id: NodeId) -> Ty {
        let (ast, at) = (self.ast(), self.node(id).span.start);
        if let Some((file, around, ty)) = &self.around
            && *file == self.file
            && around.start <= at
            && at < around.end
        {
            return ty.clone();
        }
        let mut top = ast.nodes[ast.root].children.iter().copied();
        let own = top.find(|&one| {
            let one = &ast.nodes[one];
            matches!(one.kind, N::Class | N::Shape) && one.span.start <= at && at < one.span.end
        });
        let Some(own) = own else { return Any };
        let place = (self.file, own);
        let ty = Made(place, self.parameters_of(place).into_iter().map(Param).collect());
        self.around = Some((self.file, ast.nodes[own].span, ty.clone()));
        ty
    }

    fn lambda(&mut self, id: NodeId, want: Option<&Ty>) -> Ty {
        let node = self.node(id);
        let Some((&body, before)) = node.children.split_last() else {
            return Any;
        };
        let (wanted, result) = match want {
            Some(Func(takes, gives)) => (&takes[..], (**gives).clone()),
            _ => (&[][..], Any),
        };
        let own = match node.name {
            // `x => x + 1`
            Some(_) => vec![id],
            None => before
                .iter()
                .copied()
                .filter(|&id| self.node(id).kind == N::Parameter)
                .collect(),
        };
        let mut takes = vec![];
        for (at, &parameter) in own.iter().enumerate() {
            let place = (self.file, parameter);
            let written = Some(place)
                .filter(|_| parameter != id)
                .and_then(|place| self.written(place));
            let wanted = wanted.get(at).filter(|_| !self.changed.contains(&place));
            let ty = written.unwrap_or_else(|| wanted.cloned().unwrap_or(Any));
            self.known.insert(place, Some(ty.clone()));
            takes.push(ty);
            if parameter != id {
                self.ruled(place);
            }
        }
        self.ruled((self.file, id));
        self.functions.push((self.file, id));
        if result != Any {
            if self.node(body).kind == N::Block {
                self.gives_something(body, &result);
            }
            self.body(body, result.clone());
            self.functions.pop();
        } else {
            self.results.push(Any);
            let ty = self.expr(body, None);
            self.results.pop();
            self.functions.pop();
            if self.node(body).kind != N::Block {
                return Func(takes, ty.into());
            }
        }
        Func(takes, result.into())
    }

    /// `{ … }`, a struct or a map where one of them is wanted.
    fn object(&mut self, id: NodeId, body: NodeId, want: Option<&Ty>) -> Ty {
        if self.spelled(id).starts_with('{') {
            match want {
                Some(want @ Made(place, args)) if self.kind(*place) == N::Shape => {
                    let given = self.given(*place, args);
                    self.entries(body, *place, &given);
                    return want.clone();
                }
                Some(Map(item)) => {
                    let mut all = None;
                    for &entry in &self.node(body).children {
                        let ty = match self.node(entry).kind {
                            N::Property if let Some(&value) = self.node(entry).children.last() => {
                                self.fitted(value, item)
                            }
                            _ => {
                                self.visit(entry);
                                Any
                            }
                        };
                        all = Some(match all {
                            Some(before) if before == ty => ty,
                            Some(_) => Any,
                            None => ty,
                        });
                    }
                    return Map(self.surer(item, all.unwrap_or(Any)).into());
                }
                _ => {}
            }
        }
        self.values(body);
        Any
    }

    /// Visits what stands in braces, of something that isn't known here.
    fn values(&mut self, body: NodeId) {
        for &entry in &self.node(body).children {
            self.all(&self.node(entry).children);
        }
    }

    /// The fields of a struct that is made or changed.
    fn entries(&mut self, body: NodeId, place: Place, given: &Given) {
        let members = self.members(place);
        for &entry in &self.node(body).children {
            let node = self.node(entry);
            let field = members
                .get(self.text(node.name))
                .filter(|(field, _)| self.kind(*field) == N::Field);
            let want = field.map_or(Any, |&(field, _)| self.written(field).unwrap_or(Any));
            let want = Self::with(&want, given);
            // The name is in front of the value.
            match (node.kind, node.children.last()) {
                (N::Property, Some(&value)) => {
                    self.fits(value, &want);
                    if let Some(&(field, _)) = field {
                        self.lies_in(value, field);
                    }
                }
                _ => self.all(&node.children),
            }
        }
    }

    /// `Item { … }`.
    fn construction(&mut self, name: NodeId, body: NodeId, want: Option<&Ty>) -> Ty {
        let place = self
            .target(name)
            .filter(|&place| self.kind(place) == N::Shape);
        let Some(place) = place else {
            self.values(body);
            return Any;
        };
        let own = self.parameters_of(place);
        if own.is_empty() {
            self.entries(body, place, &Given::new());
            return Made(place, vec![]);
        }
        if let Some(Made(wanted, args)) = want
            && *wanted == place
        {
            let given = self.given(place, args);
            self.entries(body, place, &given);
            return Made(place, args.clone());
        }
        // The values say what the parameters are.
        let members = self.members(place);
        let mut given = Given::new();
        for &entry in &self.node(body).children {
            let node = self.node(entry);
            let field = members
                .get(self.text(node.name))
                .map(|&(field, _)| (field, self.written(field).unwrap_or(Any)));
            match (node.kind, node.children.last(), field) {
                (N::Property, Some(&value), Some((place, field))) => {
                    self.argument(value, &field, &own, &mut given);
                    self.lies_in(value, place);
                }
                _ => self.all(&node.children),
            }
        }
        Made(
            place,
            own.iter()
                .map(|param| given.get(param).cloned().unwrap_or(Any))
                .collect(),
        )
    }

    /// Checks a value for a parameter, and works out from it what the type parameters stand for.
    fn argument(&mut self, value: NodeId, takes: &Ty, own: &[Place], given: &mut Given) {
        // Those that aren't known yet fit everything.
        let mut now = given.clone();
        for param in own {
            now.entry(*param).or_insert(Any);
        }
        let mut got = self.fitted(value, &Self::wanted(takes, own, &now));
        if matches!(takes, Param(_)) {
            got = self.kept(value, got);
        }
        self.bind(takes, &got, own, given);
    }

    /// `max(1, 2.5)`: one value alone doesn't say what `T` is, so it is only used for what a function is handed.
    fn wanted(takes: &Ty, own: &[Place], given: &Given) -> Ty {
        let of = |ty: &Ty| Self::wanted(ty, own, given);
        match takes {
            Param(param) if own.contains(param) => Any,
            Func(takes, gives) => {
                let takes = takes.iter().map(|ty| Self::with(ty, given)).collect();
                Func(takes, of(gives).into())
            }
            List(item) => List(of(item).into()),
            Map(item) => Map(of(item).into()),
            Task(gives) => Task(of(gives).into()),
            Maybe(some) => match of(some) {
                Any => Any,
                some => Maybe(some.into()),
            },
            Tuple(items) => Tuple(items.iter().map(of).collect()),
            Made(place, args) => Made(*place, args.iter().map(of).collect()),
            ty => ty.clone(),
        }
    }

    fn bind(&self, takes: &Ty, got: &Ty, own: &[Place], given: &mut Given) {
        match (takes, got) {
            (_, Any | Null) => {}
            (Param(param), got) if own.contains(param) => {
                let same = given.get(param).is_none_or(|before| before == got);
                given.insert(*param, if same { got.clone() } else { Any });
            }
            (Maybe(takes), Maybe(got)) => self.bind(takes, got, own, given),
            (Maybe(takes), got) => self.bind(takes, got, own, given),
            (List(takes), List(got)) | (Map(takes), Map(got)) | (Task(takes), Task(got)) => {
                self.bind(takes, got, own, given);
            }
            (Tuple(takes), Tuple(got)) => {
                for (takes, got) in takes.iter().zip(got) {
                    self.bind(takes, got, own, given);
                }
            }
            (Func(takes, gives), Func(got, given_back)) => {
                for (takes, got) in takes.iter().zip(got) {
                    self.bind(takes, got, own, given);
                }
                self.bind(gives, given_back, own, given);
            }
            (Made(a, takes), Made(b, got)) if a == b => {
                for (takes, got) in takes.iter().zip(got) {
                    self.bind(takes, got, own, given);
                }
            }
            _ => {}
        }
    }

    /// `of[at]`. A map may have nothing for a key, so what is read there may be `null`.
    fn item(&mut self, id: NodeId, used: Use) -> Ty {
        let node = self.node(id);
        let (of, at) = (node.children[0], node.children[1]);
        let mut is_text = false;
        let (before, is_left_out) = self.before(of);
        let (ty, result) = match before {
            List(item) => (INT, (*item).clone()),
            Map(item) if used == Use::Set => (TEXT, (*item).clone()),
            Map(item) => (TEXT, Self::with(&Maybe(item), &Given::new())),
            Tuple(items) if used == Use::Read && let Ok(place) = self.spelled(at).parse::<usize>() => {
                self.expr(at, None);
                let Some(item) = items.get(place) else {
                    let count = items.len();
                    let message = format!("Index {place} is out of range. The value has {count}, from `[0]` to `[{}]`.", count.saturating_sub(1));
                    self.found.push(Site { file: self.file, span: self.node(at).span }.error("T010", message));
                    return Any;
                };
                let item = item.clone();
                return self.or_null(id, item, is_left_out);
            }
            TEXT => {
                is_text = true;
                (INT, TEXT)
            }
            One(vector) if let Some(lanes) = lanes(vector).or((vector == "quat").then_some(4)) => {
                self.expr(at, None);
                let names = &["x", "y", "z", "w"][..lanes];
                let of = self.spelled(of);
                let error = |message: String| Site { file: self.file, span: node.span }.error("T010", message);
                let meant = self.spelled(at).parse().ok().and_then(|at: usize| names.get(at));
                self.found.push(match meant {
                    Some(name) => error(format!("The components of a {vector} have names: `{of}.{name}`.")).instead(format!("{of}.{name}")),
                    None => error(format!("The components of a {vector} have names: {}.", names.join(", "))),
                });
                return One("f32");
            }
            One("mat4") => {
                self.expr(at, None);
                let message = "A mat4 has no accessible components. Use `transform_point` or `*`.";
                self.found.push(Site { file: self.file, span: node.span }.error("T010", message));
                return Any;
            }
            Made(place, _) if matches!(self.kind(place), N::Shape | N::Class | N::Interface) => {
                self.expr(at, None);
                let written = self.spelled(at);
                let name = written.strip_prefix('"').and_then(|name| name.strip_suffix('"')).filter(|name| hidl_syntax::is_name(name));
                let member = format!("{}.{}", self.spelled(of), name.unwrap_or("name"));
                let made = bases::name(&self.res.files, place);
                let message = format!("{made} isn't a list or map. Access members by name: `{member}`.");
                let found = Site { file: self.file, span: node.span }.error("T010", message);
                self.found.push(if name.is_some() { found.instead(member) } else { found });
                return Any;
            }
            _ => {
                self.expr(at, None);
                return Any;
            }
        };
        self.fits(at, &ty);
        if ty == INT {
            self.counts_from_the_end(at);
        }
        if used != Use::Read && is_text {
            let message = "Texts are immutable. Assign a new text.";
            self.found.push(Site { file: self.file, span: node.span }.error("T010", message));
        }
        let result = self.or_null(id, result, is_left_out);
        if used == Use::Set { result } else { self.asked(id, result) }
    }

    fn read_member(&mut self, id: NodeId) -> Ty {
        if let Some(member) = self.target(id) {
            self.may_use_static(id, member);
            return self.named(id);
        }
        let node = self.node(id);
        // `Color.red` is a `Color`.
        if let Some(of) = self.target(node.children[0]) {
            self.known_case(node.name.unwrap_or(node.span), of, self.text(node.name));
            if self.kind(of) == N::Enum {
                return Made(of, vec![]);
            }
        }
        let name = self.text(node.name);
        let (of, maybe) = self.receiver(id);
        if let One(made) = of
            && let Some(made) = library::made(made)
        {
            let ty = self.part_of(id, made).and_then(library::Part::ty).map_or(Any, Self::of_library);
            return self.or_null(id, ty, maybe);
        }
        let ty = match (&of, name) {
            (List(_) | Map(_) | One("text"), "length") => INT,
            (One(vector), "x" | "y" | "z" | "w") if lanes(vector).is_some() => {
                self.lane = Some(id);
                One("f32")
            }
            (Tuple(items), "x" | "y" | "z" | "w") => {
                "xyzw".find(name).and_then(|at| items.get(at)).cloned().unwrap_or(Any)
            }
            _ => match self.asked_member(id, &of, name) {
                Some((member, given)) => {
                    let ty = Self::with(&self.member_type(member), &given);
                    self.last = Some((id, member));
                    ty
                }
                None => {
                    self.known_member(id, &of);
                    self.expected(id).unwrap_or(Any)
                }
            },
        };
        self.or_null(id, ty, maybe)
    }

    /// The component that `me.health` is in a behaviour with `expects { health: Health }`.
    fn expected(&mut self, id: NodeId) -> Option<Ty> {
        let node = self.node(id);
        let of = node.children[0];
        if self.spelled(of) != "me" || self.target(of).is_some() || self.text(node.operator) != "." {
            return None;
        }
        let Made(class, _) = self.this(id) else { return None };
        let ast = self.ast();
        let name = self.text(node.name);
        let mut all = children(ast, class.1, N::Contract).flat_map(|contract| &ast.nodes[contract].children);
        let &field = all.find(|&&field| bases::text(ast, ast.nodes[field].name) == name)?;
        let ty = self.read(self.file, children(ast, field, N::Type).next()?);
        self.is_component(&ty).then_some(ty)
    }

    fn is_component(&self, ty: &Ty) -> bool {
        let Made(place, _) = ty else { return false };
        let node = &self.of(place.0).ast.nodes[place.1];
        node.kind == N::Shape && bases::text(&self.of(place.0).ast, node.operator) == "component"
    }

    /// The type of `member`, a field of a component that the assignment to `to` changes. A number is noted for lowering.
    fn keeps_as(&mut self, to: NodeId, member: Place) -> Option<Ty> {
        let ast = &self.of(member.0).ast;
        let is_of = |&id: &NodeId| ast.nodes[id].kind == N::Shape && ast.nodes[id].children.contains(&member.1);
        let shape = ast.nodes[ast.root].children.iter().copied().find(is_of)?;
        if !self.is_component(&Made((member.0, shape), vec![])) {
            return None;
        }
        let ty = self.declared(member);
        if let One(number) = ty
            && is_number(number)
        {
            self.answers.numbers.insert((self.file, to), number);
        }
        Some(ty)
    }

    /// Notes what `value` becomes in each field of the name that `to` ends in, where nobody knows here whose it is.
    fn perhaps(&mut self, to: NodeId, value: NodeId) {
        let word = (self.node(value).kind == N::Name && self.target(value).is_none()).then(|| self.spelled(value));
        if word.is_none() && !is_written_out(self.ast(), value) {
            return;
        }
        let name = self.text(self.node(to).name);
        let Some(all) = self.fields_by_name().get(name).cloned() else { return };
        let mut types: Vec<(Ty, Vec<Place>)> = vec![];
        for (field, ty) in all {
            match types.iter_mut().find(|(known, _)| *known == ty) {
                Some((_, fields)) => fields.push(field),
                None => types.push((ty, vec![field])),
            }
        }
        for (ty, fields) in types {
            // What is wrong in there was said by the first look at it.
            let count = self.found.len();
            let before = std::mem::take(&mut self.answers.becomes);
            self.fits(value, &Maybe(ty.clone().into()));
            self.found.truncate(count);
            let mut becomes = std::mem::replace(&mut self.answers.becomes, before);
            if let (Some(word), Made(of, _)) = (word, &ty)
                && self.has_case(*of, word)
            {
                becomes.insert((self.file, value), Written::Made(*of));
            }
            if !becomes.is_empty() {
                self.answers.perhaps.entry((self.file, to)).or_default().push(Way { fields, becomes });
            }
        }
    }

    /// The fields that an object can have, by their name. A `?` of a type is left out.
    fn fields_by_name(&mut self) -> Rc<Named> {
        if let Some(named) = &self.named {
            return named.clone();
        }
        let files: &'r [File<'s>] = &self.res.files;
        let mut all = Named::new();
        for (index, file) in files.iter().enumerate() {
            for &id in &file.ast.nodes[file.ast.root].children {
                let kind = file.ast.nodes[id].kind;
                if kind != N::Class && !(kind == N::Shape && self.is_component(&Made((index, id), vec![]))) {
                    continue;
                }
                let takes = kind == N::Shape || bases::is_behaviour(files, (index, id));
                for &member in &file.ast.nodes[id].children {
                    let node = &file.ast.nodes[member];
                    let is_kept = matches!(node.kind, N::Var | N::Field) || takes && node.kind == N::Parameter;
                    let Some(ty) = self.written((index, member)).filter(|_| is_kept) else { continue };
                    let ty = match ty {
                        Maybe(some) => (*some).clone(),
                        ty => ty,
                    };
                    let name = bases::text(&file.ast, node.name);
                    all.entry(name.to_owned()).or_default().push(((index, member), ty));
                }
            }
        }
        self.named.insert(all.into()).clone()
    }

    /// The type of what stands in front of the point of a member, and whether nothing comes out if that is `null`.
    fn receiver(&mut self, member: NodeId) -> (Ty, bool) {
        let node = self.node(member);
        let below = node.children[0];
        let some = match self.expr(below, None) {
            Maybe(some) => (*some).clone(),
            of => return (of, false),
        };
        let is_asked = self.text(node.operator) == "?.";
        let maybe = is_asked || self.is_left_out(below);
        if !maybe || !is_asked && self.may_lack.contains(&(self.file, below)) {
            let what = self.spelled(below);
            let instead = format!("{what}?.{}", self.text(node.name));
            self.may_be_null(member, what, Some(instead).filter(|instead| instead.len() < 40));
        }
        (some, maybe)
    }

    fn is_left_out(&self, id: NodeId) -> bool {
        nulls::is_left_out(self.ast(), id)
    }

    /// The same for what isn't a member, `a?.b[0]`.
    fn before(&mut self, id: NodeId) -> (Ty, bool) {
        let is_left_out = self.is_left_out(id);
        match self.expr(id, None) {
            Maybe(some) if is_left_out && !self.may_lack.contains(&(self.file, id)) => ((*some).clone(), true),
            of @ Maybe(_) => (self.needs(id, of), is_left_out),
            of => (of, false),
        }
    }

    /// The type of what is at `id`, `of` or `null` if a chain is left out.
    fn or_null(&mut self, id: NodeId, of: Ty, is_left_out: bool) -> Ty {
        // Also where what stands in front was asked for, because a `?.` can stand there all the same.
        if matches!(of, Maybe(_)) {
            self.may_lack.insert((self.file, id));
        }
        match is_left_out {
            true => Self::with(&Maybe(of.into()), &Given::new()),
            false => of,
        }
    }

    /// The type of a field, or of a member that is worked out.
    fn member_type(&mut self, member: Place) -> Ty {
        let f = self.of(member.0);
        match f.ast.nodes[member.1].is_computed(f.source) {
            true => self.written(member).unwrap_or_else(|| self.works_out(member)),
            false => self.declared(member),
        }
    }

    fn call(&mut self, id: NodeId, want: Option<&Ty>) -> Ty {
        let node = self.node(id);
        let (&callee, given) = node
            .children
            .split_first()
            .expect("a call has something it calls");
        if self.node(callee).kind == N::Member && self.target(callee).is_none() {
            return self.call_member(id, want);
        }
        let place = self.target(callee);
        if let Some(place) = place {
            self.may_use_static(callee, place);
        }
        if let Some(place) = place
            && let Some(callable) = self.callable(place)
        {
            if self.is_of_engine(place) {
                self.arguments(given);
                return Any;
            }
            self.calls.insert((self.file, id), place);
            self.count(id, &callable);
            return self.call_known(&callable, given, want);
        }
        if place.is_none() && self.node(callee).kind == N::Name {
            if self.promises && self.spelled(callee) == "old" {
                return self.value_before(given);
            }
            if let name @ ("race" | "all") = self.spelled(callee) {
                return self.together(name == "race", given);
            }
            return self.call_library(id);
        }
        let (ty, is_left_out) = self.before(callee);
        let gives = self.call_value(&ty, given);
        self.or_null(id, gives, is_left_out)
    }

    /// `async func walk(): Task<int>`, as other languages write it, would give a task of a task. Gives what is meant.
    fn gives_a_task(&mut self, function: NodeId, result: &Ty) -> Option<Ty> {
        let word = self.text(self.node(function).operator);
        let written = children(self.ast(), function, N::Type).next()?;
        let (Task(gives), "async" | "thread") = (result, word) else { return None };
        let instead = match &**gives {
            Any => "Remove the type".to_owned(),
            gives => format!("Use the type of the result: ': {}'", self.name(gives)),
        };
        let a = if word == "async" { "an" } else { "a" };
        let message = format!("A call of {a} `{word} func` already returns a task. {instead}.");
        self.found.push(Site { file: self.file, span: self.node(written).span }.error("T010", message));
        Some((**gives).clone())
    }

    /// `task.paused = …` of a task that a `thread func` gave, which no other thread can hold, and what of a task can't be set.
    fn pauses(&mut self, to: NodeId) {
        let node = self.node(to);
        if node.kind != N::Member {
            return;
        }
        let name = self.text(node.name).to_owned();
        if matches!(&*name, "running" | "stop") && matches!(self.before(node.children[0]).0, Task(_)) {
            let message = match &*name {
                "running" => "'running' is read-only. Use `stop()` to end a task and `paused = true` to pause it.",
                _ => "'stop' is a function and can't be assigned.",
            };
            self.found.push(Site { file: self.file, span: node.name.unwrap_or(node.span) }.error("T010", message));
        }
        if name != "paused" {
            return;
        }
        let mut of = self.bare(node.children[0]);
        if let Some((file, declared)) = self.target(of)
            && file == self.file
            && self.node(declared).kind == N::Let
            && let Some(&value) = self.node(declared).children.last()
        {
            of = self.bare(value);
        }
        let started = self.calls.get(&(self.file, of));
        if started.is_some_and(|&(file, function)| bases::text(&self.of(file).ast, self.of(file).ast.nodes[function].operator) == "thread") {
            let message = "A `thread func` runs on another core and can't be paused. Pause the `async func` that awaits it.";
            self.found.push(Site { file: self.file, span: self.node(to).span }.error("T010", message));
        }
    }

    /// `id` without the brackets around it.
    fn bare(&self, mut id: NodeId) -> NodeId {
        while self.node(id).kind == N::Group {
            id = self.node(id).children[0];
        }
        id
    }

    /// The task that `race` or `all` gives. A call that stands in there is started as a task, so it counts with what it gives,
    /// and a time gives null once it is over.
    fn together(&mut self, is_race: bool, given: &[NodeId]) -> Ty {
        let mut parts = vec![];
        for &argument in given {
            let &[value] = &self.node(argument).children[..] else {
                self.arguments(&[argument]);
                parts.push(Any);
                continue;
            };
            let is_call = self.node(self.bare(value)).kind == N::Call;
            parts.push(match self.expr(value, None) {
                Task(gives) => (*gives).clone(),
                gives if is_call => gives,
                _ if self.is_time(self.bare(value)) => Null,
                _ => Any,
            });
        }
        Task(match is_race {
            true => {
                let first = parts.pop().unwrap_or(Any);
                parts.into_iter().fold(first, |all, one| self.also(Some(all), one))
            }
            false => Tuple(parts),
        }.into())
    }

    /// Says so if a call gives too many values, or not all that are needed.
    fn count(&mut self, call: NodeId, callable: &Callable) {
        let node = self.node(call);
        let (&callee, given) = node
            .children
            .split_first()
            .expect("a call has something it calls");
        let takes = &callable.takes;
        let named = |argument: NodeId| {
            Some(self.text(self.node(argument).name)).filter(|name| !name.is_empty())
        };
        // Names that nobody knows and values given twice are said elsewhere.
        if given.iter().any(|&argument| {
            named(argument).is_some_and(|name| takes.iter().all(|one| one.name != name))
        }) {
            return;
        }
        let first: Vec<_> = given
            .iter()
            .take_while(|&&argument| named(argument).is_none())
            .collect();
        let missing = takes.iter().skip(first.len()).find(|one| {
            !one.optional
                && !given
                    .iter()
                    .any(|&argument| named(argument) == Some(&one.name))
        });
        let too_many = (given.len() > takes.len()).then(|| given[takes.len()]);
        if too_many.is_none() && missing.is_none() {
            return;
        }
        let shown = takes.iter().map(|one| {
            let ty = if one.ty == Any {
                String::new()
            } else {
                format!(": {}", self.name(&one.ty))
            };
            format!("{}{ty}{}", one.name, if one.optional { " = …" } else { "" })
        });
        let shown = shown.collect::<Vec<_>>().join(", ");
        let name = self
            .spelled(callee)
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .trim();
        let (span, message) = match (too_many, missing) {
            (None, Some(one)) => {
                let message = format!(
                    "Missing argument for '{}' of '{name}'. Signature: `{name}({shown})`.",
                    one.name
                );
                (node.span, message)
            }
            _ => {
                let takes = counted(takes.len());
                let message = format!(
                    "`{name}({shown})` expects {takes}, got {}.",
                    given.len()
                );
                (
                    too_many.map_or(node.span, |extra| self.node(extra).span),
                    message,
                )
            }
        };
        self.found.push(
            Site {
                file: self.file,
                span,
            }
            .error("T010", message),
        );
    }

    /// A text that is shown and holds the name of a value in braces, but has no `$` in front of it. Only what is printed
    /// or put together is looked at. A pattern that something is put into later may look the same.
    fn kept_braces(&mut self, id: NodeId) {
        let node = self.node(id);
        let shown = self.text(Some(node.span));
        if node.kind != N::Literal || !shown.starts_with('"') || !shown.contains('{') {
            return;
        }
        let ast = &self.of(self.file).ast;
        let is_known = |name: &str| {
            ast.nodes.iter().any(|one| {
                matches!(one.kind, N::Let | N::Var | N::Const | N::Field | N::Parameter)
                    && one.span.start < node.span.start
                    && self.text(one.name) == name
            })
        };
        let mut inside = shown.split('{').skip(1).filter_map(|rest| Some(rest.split_once('}')?.0));
        let Some(name) = inside.find(|name| is_known(name.split('.').next().unwrap_or(name))) else {
            return;
        };
        let message = format!("`{{{name}}}` is printed literally. Add `$` before the text to insert the value.");
        let site = Site { file: self.file, span: node.span };
        self.found.push(site.warning("W006", message).instead(format!("${shown}")));
    }

    /// The same for a function that isn't written in HIDL, which takes from `least` to `most` values.
    fn count_given(&mut self, call: NodeId, shown: &str, least: usize, most: usize) {
        let node = self.node(call);
        let given = &node.children[1..];
        if (least..=most).contains(&given.len()) {
            return;
        }
        let takes = match least == most {
            true => counted(most),
            false => format!("{least} to {most} values"),
        };
        let more = match shown {
            "print" | "println" if given.len() > 1 => {
                ". To print several values, use `$\"{a} {b}\"`"
            }
            _ => "",
        };
        let message = format!(
            "`{shown}` expects {takes}, got {}{more}.",
            given.len()
        );
        let span = given
            .get(most)
            .map_or(node.span, |&extra| self.node(extra).span);
        self.found.push(
            Site {
                file: self.file,
                span,
            }
            .error("T010", message),
        );
    }

    /// Calls a function that a variable has.
    fn call_value(&mut self, of: &Ty, given: &[NodeId]) -> Ty {
        let Func(takes, gives) = of else {
            self.arguments(given);
            return Any;
        };
        if takes.len() != given.len() {
            let count = counted(takes.len());
            let message = format!(
                "{} expects {count}, got {}.",
                self.name(of),
                given.len()
            );
            let span = given
                .first()
                .map_or(Span::default(), |&first| self.node(first).span);
            if !given.is_empty() {
                self.found.push(
                    Site {
                        file: self.file,
                        span,
                    }
                    .error("T010", message),
                );
            }
            self.arguments(given);
            return (**gives).clone();
        }
        for (&argument, takes) in given.iter().zip(takes) {
            match self.value_of(argument) {
                Some(value) if self.node(argument).name.is_none() => self.fits(value, takes),
                _ => self.arguments(&[argument]),
            }
        }
        (**gives).clone()
    }

    fn value_of(&self, argument: NodeId) -> Option<NodeId> {
        let node = self.node(argument);
        match node.kind {
            N::Argument => node.children.last().copied(),
            _ => None,
        }
    }

    fn arguments(&mut self, given: &[NodeId]) {
        for &argument in given {
            self.all(&self.node(argument).children);
        }
    }

    fn call_known(&mut self, callable: &Callable, given: &[NodeId], want: Option<&Ty>) -> Ty {
        let mut own = callable.own.clone();
        let mut known = callable.given.clone();
        // `let s: Stack<int> = Stack()`
        if let (Made(place, _), Some(Made(wanted, args))) = (&callable.gives, want)
            && place == wanted
            && !args.is_empty()
            && self.parameters_of(*place) == own
        {
            known.extend(self.given(*place, args));
            own.clear();
        }
        for (at, &argument) in given.iter().enumerate() {
            let name = self.text(self.node(argument).name);
            let takes = match name {
                "" => callable.takes.get(at),
                name => callable.takes.iter().find(|takes| takes.name == name),
            };
            if let (Some(takes), Some(value)) = (takes, self.value_of(argument)) {
                self.lies_in(value, takes.place);
            }
            match (takes, self.value_of(argument)) {
                (Some(takes), Some(value)) if own.is_empty() => {
                    let want = Self::with(&takes.ty, &known);
                    self.fits(value, &want);
                }
                (Some(takes), Some(value)) => {
                    let takes = Self::with(&takes.ty, &callable.given);
                    self.argument(value, &takes, &own, &mut known);
                }
                _ => self.arguments(&[argument]),
            }
        }
        for param in own {
            known.entry(param).or_insert(Any);
        }
        Self::with(&callable.gives, &known)
    }

    fn call_member(&mut self, id: NodeId, want: Option<&Ty>) -> Ty {
        let (&callee, given) = self
            .node(id)
            .children
            .split_first()
            .expect("a call has something it calls");
        if self.resets(id) {
            return Any;
        }
        if let Some(gives) = self.plays(id) {
            return gives;
        }
        let node = self.node(callee);
        let name = self.text(node.name);
        // `Opt.some(3)`
        let below = node.children[0];
        if let Some(union) = self.target(below)
            && self.kind(union) == N::Union
            && let Some(takes) = self.case(union, name)
        {
            let own = self.parameters_of(union);
            let gives = Made(union, own.iter().map(|&param| Param(param)).collect());
            let callable = Callable {
                takes,
                gives,
                own,
                given: Given::new(),
            };
            self.count(id, &callable);
            return self.call_known(&callable, given, want);
        }
        if self.is_library(callee) {
            return self.call_library(id);
        }
        if let Some(of) = self.target(below) {
            self.known_case(node.name.unwrap_or(node.span), of, name);
        }
        let (of, maybe) = self.receiver(callee);
        if let One(made) = of
            && let Some(made) = library::made(made)
        {
            let gives = self.call_part(id, made, given);
            return self.or_null(id, gives, maybe);
        }
        let values: Vec<_> = given
            .iter()
            .filter_map(|&argument| self.value_of(argument))
            .collect();
        let gives = match (&of, name, &values[..]) {
            (List(item), "push", &[value]) => {
                self.fits(value, item);
                Any
            }
            (List(item), "pop", []) => (**item).clone(),
            (List(item), "map", &[value]) => {
                match self.expr(value, Some(&Func(vec![(**item).clone()], Any.into()))) {
                    Func(_, gives) => List(gives),
                    _ => List(Any.into()),
                }
            }
            (List(item), "filter", &[value]) => {
                self.expr(value, Some(&Func(vec![(**item).clone()], Any.into())));
                List(item.clone())
            }
            (List(item), "sort_by" | "find" | "min_by" | "max_by" | "any" | "all", &[value]) => {
                self.expr(value, Some(&Func(vec![(**item).clone()], Any.into())));
                match name {
                    "sort_by" => List(item.clone()),
                    "find" | "min_by" | "max_by" => Self::or_none(item),
                    _ => BOOL,
                }
            }
            (List(item), "sum", []) => match &**item {
                One("int" | "u8" | "byte") => INT,
                One("f32" | "float") => (**item).clone(),
                Any | Param(_) => Any,
                other => {
                    let message = format!("`sum` requires a list of numbers, got a list of {}.", self.name(other));
                    self.found.push(Site { file: self.file, span: self.node(callee).span }.error("T010", message));
                    Any
                }
            },
            (List(item), "remove", &[at]) => {
                self.fits(at, &INT);
                (**item).clone()
            }
            (List(item), "insert", &[at, value]) => {
                self.fits(at, &INT);
                self.fits(value, item);
                Any
            }
            (List(_), "insert", _) => {
                self.count_given(id, name, 2, 2);
                self.arguments(given);
                Any
            }
            (Map(item), "remove", &[key]) => {
                self.fits(key, &TEXT);
                Self::or_none(item)
            }
            (Map(_), "remove", _)
            | (List(_), "push" | "remove" | "map" | "filter" | "sort_by" | "min_by" | "max_by" | "find" | "any" | "all", _) => {
                self.count_given(id, name, 1, 1);
                self.arguments(given);
                Any
            }
            (List(_) | Map(_), "clear", _) | (List(_), "sum", _) => {
                self.count_given(id, name, 0, 0);
                self.arguments(given);
                Any
            }
            (List(item), "pop", _) => {
                self.count_given(id, name, 0, 0);
                self.arguments(given);
                (**item).clone()
            }
            _ => match self.asked_member(callee, &of, name) {
                Some((member, stand)) => match self.callable(member) {
                    Some(_) if self.is_of_engine(member) => {
                        self.arguments(given);
                        Any
                    }
                    Some(callable) => {
                        let callable = Callable {
                            given: stand,
                            ..callable
                        };
                        if given.iter().any(|&argument| self.node(argument).name.is_some()) {
                            self.answers.named_calls.insert((self.file, given[0]), member);
                        }
                        self.calls.insert((self.file, id), member);
                        self.count(id, &callable);
                        self.call_known(&callable, given, None)
                    }
                    None => {
                        let ty = Self::with(&self.member_type(member), &stand);
                        self.call_value(&ty, given)
                    }
                },
                None => {
                    self.known_member(callee, &of);
                    self.arguments(given);
                    Any
                }
            },
        };
        self.or_null(id, gives, maybe)
    }

    /// Whether the host adds this. Lowering knows what a call of it can leave out, and gives the rest itself, so what
    /// stands in the host's script isn't what a call has to look like.
    fn is_of_engine(&self, place: Place) -> bool {
        self.of(place.0).path == crate::gameplay::ENGINE
    }

    /// Whether a path begins with `core` or a module of the library.
    fn is_library(&self, id: NodeId) -> bool {
        let mut head = id;
        while self.node(head).kind == N::Member {
            head = self.node(head).children[0];
        }
        let name = self.spelled(head);
        self.node(head).kind == N::Name
            && self.target(head).is_none()
            && !self.res.effects.contains(&name)
            && (matches!(name, "core" | "std") || STD_MODULES.contains(&name))
    }

    fn call_library(&mut self, id: NodeId) -> Ty {
        let (&callee, given) = self
            .node(id)
            .children
            .split_first()
            .expect("a call has something it calls");
        let spelled = self.spelled(callee);
        if !spelled.contains('.')
            && (self.target(callee).is_some() || self.res.effects.contains(&spelled))
        {
            self.arguments(given);
            return Any;
        }
        let path = spelled;
        let path = path
            .strip_prefix("core.")
            .or_else(|| path.strip_prefix("std."))
            .unwrap_or(path);
        let signature = library::signature(path);
        let calculates = signature.is_none() && library::MATH.iter().any(|(name, _)| *name == path);
        let mut first = Any;
        for (at, &argument) in given.iter().enumerate() {
            let &[value] = &self.node(argument).children[..] else {
                self.arguments(&[argument]);
                continue;
            };
            let mut ty = self.expr(value, None);
            let takes = signature.as_ref().and_then(|signature| signature.params.get(at));
            if calculates || lanes(path).is_some() || takes.is_some_and(|&takes| takes != "dynamic" && !takes.ends_with('?')) {
                ty = self.needs(value, ty);
            }
            if at == 0 {
                first = ty;
            }
        }
        let values = given.iter().map(|&argument| Some(&self.node(argument).children[..]).filter(|values| values.len() == 1 && self.node(argument).name.is_none()));
        if let Some(values) = values.map(|value| Some(value?[0])).collect::<Option<Vec<_>>>()
            && let Some((at, message)) = library::never_works(path, &values.iter().map(|&value| self.spelled(value)).collect::<Vec<_>>())
            && !self.is_tried(values[at])
        {
            let site = Site { file: self.file, span: self.node(values[at]).span };
            self.found.push(site.error("T010", message));
        }
        if matches!(path, "print" | "println")
            && let Some(&shown) = given.first().and_then(|&given| self.node(given).children.last())
        {
            self.kept_braces(shown);
        }
        if let Some(signature) = signature {
            let least = signature
                .params
                .iter()
                .filter(|word| !word.ends_with('?'))
                .count();
            let most = if signature.open {
                usize::MAX
            } else {
                signature.params.len()
            };
            self.count_given(id, spelled, least, most);
        } else if let Some(&(_, count)) = library::MATH.iter().find(|(name, _)| *name == path) {
            self.count_given(id, spelled, count, count);
        }
        if path == "read_line" {
            return Maybe(TEXT.into());
        }
        match path {
            "vec2" => return One("vec2"),
            "vec3" => return One("vec3"),
            "vec4" => return One("vec4"),
            "quat" => return One("quat"),
            "mat4" => return One("mat4"),
            _ if !path.contains('.') => return Any,
            _ => {}
        }
        match (path, &first) {
            // A part of a list or its items in another order are what they were.
            ("list.slice" | "list.reverse" | "list.sort" | "random.shuffle", List(_)) => return first.clone(),
            ("map.values", Map(item)) => return List(item.clone()),
            ("map.without", Map(_)) => return first.clone(),
            ("random.pick", List(item)) => return (**item).clone(),
            _ => {}
        }
        library::signature(path).map_or(Any, |signature| Self::of_library(signature.result))
    }
}
