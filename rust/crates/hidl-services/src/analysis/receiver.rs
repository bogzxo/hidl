//! What stands before a dot, and the members it has. It reads syntax trees alone, so that the list is there
//! before anything of the file is resolved, and in the middle of an expression that isn't finished.
use super::*;
use hidl_compiler::gameplay::schema::{
    self, D2, D3, EngineSchema, Member as EngineMember, MemberKind,
};
use hidl_compiler::library;
use hidl_syntax::{Ast, NodeId, TokenKind as K};
use semantic::Symbol;
use std::rc::Rc;
use world::WorldKind;

/// How many steps from one declaration to the next a type is followed. They can go in a circle.
const MOST_STEPS: u8 = 24;

#[derive(Clone)]
enum Ty {
    /// A value of the type spelled like this.
    Value(String),
    /// Something to call, and what that returns.
    Function(Option<String>),
    /// The name of a `once func`, behind which `reset()` can stand.
    Once(Option<String>),
    /// A type itself, by its name.
    Name(String),
    /// `this`, in the declaration at a node of the file.
    This(NodeId),
    /// `base`, in the class at a node of the file.
    Base(NodeId),
    /// An object without a type, by the node of its body.
    Object(NodeId),
    World(world::Member),
    /// A namespace, or the first words of one.
    Space(String),
}

/// Where the members of a declaration are asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    Inside,
    /// In the class, of another object of it.
    Beside,
    Outside,
    /// In a class that builds on it.
    Above,
}

/// A member of a type of the language.
struct Builtin {
    name: &'static str,
    /// `T` is the type of the items.
    ty: &'static str,
    /// With the brackets, for what can be called.
    params: Option<&'static str>,
    doc: &'static str,
}

const fn field(name: &'static str, ty: &'static str, doc: &'static str) -> Builtin {
    Builtin {
        name,
        ty,
        params: None,
        doc,
    }
}

const fn method(
    name: &'static str,
    params: &'static str,
    ty: &'static str,
    doc: &'static str,
) -> Builtin {
    Builtin {
        name,
        ty,
        params: Some(params),
        doc,
    }
}

const LIST: &[Builtin] = &[
    field("length", "int", "How many items the list has."),
    method(
        "push",
        "(item: T)",
        "void",
        "Adds an item at the end.\n\n```hidl\nscores.push(3);\n```",
    ),
    method(
        "pop",
        "()",
        "T",
        "Takes the last item out of the list and returns it. It is an error if the list is empty.",
    ),
    method(
        "insert",
        "(index: int, item: T)",
        "void",
        "Puts an item in front of the one at an index. Those from there on move back. At `length` it is put at the end.\n\n\
         ```hidl\nscores.insert(0, 3);\n```",
    ),
    method(
        "remove",
        "(index: int)",
        "T",
        "Takes the item at an index out of the list and returns it. Those after it move up. It is an error if \
         there is no item at the index.",
    ),
    method(
        "clear",
        "()",
        "void",
        "Takes everything out of the list. A loop that is going over it still visits what it had at the beginning.\n\n\
         ```hidl\nhits.clear();\n```",
    ),
    method(
        "map",
        "(value)",
        "list",
        "A new list with a value for every item. `it` is the item.\n\n```hidl\nlet doubled = scores.map(it * 2);\n```",
    ),
    method(
        "filter",
        "(test)",
        "list<T>",
        "A new list with the items the test is true for. `it` is the item.\n\n```hidl\nlet high = \
         scores.filter(it > 10);\n```",
    ),
    method(
        "find",
        "(test)",
        "T?",
        "The first item the test is true for, or `null` if there is none.\n\n```hidl\nlet lamp = \
         items.find(item => item.name == \"lamp\");\n```",
    ),
    method(
        "any",
        "(test)",
        "bool",
        "Whether the test is true for one of the items. It ends at the first of them.",
    ),
    method(
        "all",
        "(test)",
        "bool",
        "Whether the test is true for every item. An empty list has none for which it isn't.",
    ),
    method(
        "sort_by",
        "(key)",
        "list<T>",
        "A new list in the order of what the function gives for each item, the smallest first. `-item.price` turns it \
         round for a number.\n\n```hidl\nlet cheap_first = items.sort_by(item => item.price);\n```",
    ),
    method(
        "min_by",
        "(key)",
        "T?",
        "The item for which the function gives the smallest number or text, or `null` if the list is empty.\n\n\
         ```hidl\nlet nearest = enemies.min_by(enemy => distance(enemy.position, me.position));\n```",
    ),
    method(
        "max_by",
        "(key)",
        "T?",
        "The item for which the function gives the largest number or text, or `null` if the list is empty.\n\n\
         ```hidl\nlet best = players.max_by(player => player.score);\n```",
    ),
    method(
        "sum",
        "()",
        "T",
        "The numbers of the list added together, and 0 for an empty one.\n\n```hidl\nlet total = players.map(player => \
         player.score).sum();\n```",
    ),
];
const MAP: &[Builtin] = &[
    field("length", "int", "How many keys the map has."),
    method(
        "remove",
        "(key: text)",
        "T?",
        "Takes a key out of the map and returns what stood there, or `null` if there was no such key.\n\n\
         ```hidl\nlet price = prices.remove(\"rope\");\n```",
    ),
    method(
        "clear",
        "()",
        "void",
        "Takes everything out of the map. A loop that is going over it still visits what it had at the beginning.\n\n\
         ```hidl\nprices.clear();\n```",
    ),
];
const TEXT: &[Builtin] = &[
    field("length", "int", "How many characters the text has."),
];
const TASK: &[Builtin] = &[
    field(
        "running",
        "bool",
        "Whether it goes on still. A paused one does as well. `await` it for its result.",
    ),
    field(
        "paused",
        "bool",
        "Set it to `true` and the task stands still, with all that it began itself. The times it waits for have as much \
         left afterwards as they had. The work of a `thread func` can't be paused.",
    ),
    method(
        "stop",
        "()",
        "void",
        "Ends it at the `await` where it is, with all that it began itself. Whoever waits for it can say what counts then, \
         as in `try await task else null`.\n\n```hidl\nif input.pressed(cancel) { this.scene.stop(); }\n```",
    ),
];
/// Behind the name of a `once func`.
const RESET: Builtin = method(
    "reset",
    "()",
    "void",
    "Lets this `once func` run again at its next call, for this object alone. A task that it began and that still runs is \
     stopped first.",
);
const BUFFER: &[Builtin] = &[
    field("length", "int", "How many numbers the buffer holds."),
];
const LANES: &[Builtin] = &[
    field("x", "float", "The first number."),
    field("y", "float", "The second number."),
    field("z", "float", "The third number."),
    field("w", "float", "The fourth number."),
];
const CELLS: &[Builtin] = &[
    field("x", "int", "The first number."),
    field("y", "int", "The second number."),
];
const QUAT: &[Builtin] = &[
    field("identity", "quat", "The rotation that turns nothing."),
    method(
        "from_euler",
        "(pitch: angle, yaw: angle, roll: angle)",
        "quat",
        "The rotation with these three angles.\n\n```hidl\nlet half_turn = quat.from_euler(0deg, 180deg, 0deg);\n```",
    ),
    method(
        "axis_angle",
        "(axis: vec3, turn: angle)",
        "quat",
        "A turn about an axis by an angle. The axis can have any length. If it is zero nothing is turned.",
    ),
    method(
        "look_at",
        "(from: vec3, to: vec3, up: vec3)",
        "quat",
        "The rotation that looks from one point to another, with `up` as near to the top as that allows. Forward \
         is -Z. If both points are the same nothing is turned.",
    ),
    method(
        "rotate_toward",
        "(from: quat, to: quat, most: angle)",
        "quat",
        "Turns the first rotation towards the second by at most this angle, and stops exactly there.",
    ),
];
const MAT4: &[Builtin] = &[
    method(
        "trs",
        "(at: vec3, orientation: quat, scale: vec3)",
        "mat4",
        "The matrix that scales first, then rotates, then moves.",
    ),
    method(
        "perspective",
        "(fov: angle, aspect: float, near: float)",
        "mat4",
        "The projection of a camera that looks along -Z. `fov` is the whole vertical angle and `aspect` \
         the width over the height. The depth is one at `near` and falls to zero far away.",
    ),
];
const EULER: Builtin = field(
    "euler",
    "vec3",
    "The same rotation as pitch, yaw and roll in degrees.",
);

/// What every component of a script has besides its own fields.
const OF_COMPONENT: Builtin = field("entity", "Entity", "The entity it is on.");

/// The functions that are there without a module, as `(name, parameters, result, help)`.
pub(crate) fn globals() -> impl Iterator<Item = [&'static str; 4]> {
    GLOBALS
        .iter()
        .map(|g| [g.name, g.params.unwrap_or_default(), g.ty, g.doc])
}

/// What a value of the language itself has behind its point, as `(name, type, help)` for each kind of value. A name that
/// can be called has its parameters behind it.
#[cfg(test)]
pub(crate) fn of_values() -> impl Iterator<Item = (&'static str, Vec<[String; 3]>)> {
    let kinds = [("list<T>", LIST), ("map<text, T>", MAP), ("text", TEXT), ("Task<T>", TASK), ("Buffer<T>", BUFFER)];
    kinds.into_iter().map(|(kind, members)| {
        let of = |member: &Builtin| {
            let name = format!("{}{}", member.name, member.params.unwrap_or_default());
            [name, member.ty.to_owned(), member.doc.to_owned()]
        };
        (kind, members.iter().map(of).collect())
    })
}

/// What can be called without anything before it.
const GLOBALS: &[Builtin] = &[
    method(
        "abs",
        "(x: number)",
        "number",
        "The number without its sign. An `int` stays an `int`.",
    ),
    method(
        "min",
        "(a: number, b: number)",
        "number",
        "The smaller of two numbers.",
    ),
    method(
        "max",
        "(a: number, b: number)",
        "number",
        "The larger of two numbers.",
    ),
    method(
        "clamp",
        "(x: number, lo: number, hi: number)",
        "number",
        "The number, but no smaller than `lo` and no larger than `hi`. Limits the wrong way round are swapped.\n\n```hidl\nhealth = clamp(health - damage, 0, 100);\n```",
    ),
    method(
        "lerp",
        "(a: number, b: number, t: number)",
        "number",
        "The number between `a` and `b` at `t`, where 0 is `a` and 1 is `b`. A `t` outside of that goes on past them. `a` and `b` can be two vectors.\n\n```hidl\nlet half = lerp(10.0, 20.0, 0.5);\n```",
    ),
    method(
        "move_toward",
        "(current: number, target: number, delta: number)",
        "number",
        "A step from `current` to `target` by at most `delta`, which stops exactly there. Two vectors move along the line between them.\n\n```hidl\nspeed = move_toward(speed, 0.0, friction * dt);\n```",
    ),
    method(
        "floor",
        "(x: number)",
        "number",
        "The next whole number down.",
    ),
    method("ceil", "(x: number)", "number", "The next whole number up."),
    method(
        "round",
        "(x: number)",
        "number",
        "The nearest whole number. A half goes away from zero.",
    ),
    method("sqrt", "(x: number)", "number", "The square root."),
    method(
        "sin",
        "(x: number)",
        "number",
        "The sine of an angle such as `90deg`. A number without a unit is in radians.",
    ),
    method(
        "cos",
        "(x: number)",
        "number",
        "The cosine of an angle such as `90deg`. A number without a unit is in radians.",
    ),
    method(
        "tan",
        "(x: number)",
        "number",
        "The tangent of an angle such as `90deg`. A number without a unit is in radians.",
    ),
    method(
        "asin",
        "(x: number)",
        "angle",
        "The angle that has this sine, from `-90deg` to `90deg`. Takes -1 to 1.",
    ),
    method(
        "acos",
        "(x: number)",
        "angle",
        "The angle that has this cosine, from `0deg` to `180deg`. Takes -1 to 1.",
    ),
    method(
        "atan",
        "(x: number)",
        "angle",
        "The angle that has this tangent, from `-90deg` to `90deg`.",
    ),
    method(
        "atan2",
        "(y: number, x: number)",
        "angle",
        "The angle of the direction `(x, y)`, from `-180deg` to `180deg`. `y` comes first.\n\n```hidl\nlet to = target - me.position;\nme.rotation = atan2(to.y, to.x);\n```",
    ),
    field(
        "pi",
        "float",
        "Half a turn in radians, 3.14159265. An angle such as `180deg` needs none.",
    ),
    method(
        "vec2",
        "(x: float, y: float)",
        "vec2",
        "A vector of two numbers.",
    ),
    method(
        "vec3",
        "(x: float, y: float, z: float)",
        "vec3",
        "A vector of three numbers.",
    ),
    method(
        "vec4",
        "(x: float, y: float, z: float, w: float)",
        "vec4",
        "A vector of four numbers.",
    ),
    method(
        "ivec2",
        "(x: int, y: int)",
        "ivec2",
        "A vector of two whole numbers.",
    ),
    method(
        "slerp",
        "(from: quat, to: quat, t: float)",
        "quat",
        "The rotation between two at `t`, which turns at an even speed.",
    ),
    method(
        "nlerp",
        "(from: quat, to: quat, t: float)",
        "quat",
        "The rotation between two at `t`. It costs less than `slerp`, and its speed isn't quite even.",
    ),
    method(
        "rotate_vec3",
        "(rotation: quat, v: vec3)",
        "vec3",
        "The vector turned by a rotation. The same as `rotation * v`.",
    ),
    method(
        "transform_point",
        "(m: mat4, point: vec3)",
        "vec3",
        "The point moved, turned and scaled by a matrix.",
    ),
    method(
        "transform_vector",
        "(m: mat4, v: vec3)",
        "vec3",
        "The vector turned and scaled by a matrix, but not moved.",
    ),
    method(
        "transpose",
        "(m: mat4)",
        "mat4",
        "The matrix with its rows as columns.",
    ),
    method(
        "inverse",
        "(of)",
        "dynamic",
        "What undoes a `quat` or a `mat4`.",
    ),
    method(
        "normalize",
        "(v)",
        "dynamic",
        "The same direction with a length of one, of a vector or a `quat`.",
    ),
    method(
        "dot",
        "(a, b)",
        "f32",
        "The dot product of two vectors of one size, or of two `quat`.",
    ),
    method(
        "cross",
        "(a: vec3, b: vec3)",
        "vec3",
        "The cross product of two `vec3`. For two `vec2` it is one number, the Z of that.",
    ),
    method("length", "(v)", "f32", "How long a vector is."),
    method(
        "distance",
        "(a, b)",
        "f32",
        "How far two points are from each other.",
    ),
];

/// One row of the list.
struct Entry {
    label: String,
    kind: CompletionKind,
    ty: Option<String>,
    detail: Option<String>,
    documentation: Option<String>,
    symbol: Option<Symbol>,
    definition: Option<Location>,
    value: Option<Ty>,
}

/// What a way through a value has instead of one.
#[derive(Clone, Copy, PartialEq)]
enum Never {
    /// It has one, or something that isn't known.
    Gives,
    Null,
    /// It leaves the function or the loop.
    Ends,
}

struct Reader<'a> {
    app: &'a Analysis,
    file: Source,
    ast: &'a Ast,
    /// The node each node is in.
    parents: Rc<[NodeId]>,
    steps: u8,
    /// Whether a value was read that can be of several types, or of one that nobody knows here. What was found then is good
    /// enough to offer names, and too little to say it to somebody.
    is_unsure: bool,
}

/// A type with what the aliases in it stand for. Which one of two with a name is meant isn't known here.
fn without_aliases(ty: &str, aliases: &BTreeMap<String, String>, left: usize) -> String {
    if aliases.is_empty() || left == 0 {
        return ty.to_owned();
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let (mut all, mut rest) = (String::new(), ty);
    while let Some(start) = rest.find(is_word) {
        let end = rest[start..].find(|c| !is_word(c)).map_or(rest.len(), |end| start + end);
        all.push_str(&rest[..start]);
        let word = &rest[start..end];
        rest = &rest[end..];
        match aliases.get(word).filter(|_| !all.ends_with('.')) {
            Some(meant) => {
                all.push_str(&without_aliases(meant, aliases, left - 1));
                if all.ends_with('?') {
                    rest = rest.strip_prefix('?').unwrap_or(rest);
                }
            }
            None => all.push_str(word),
        }
    }
    all + rest
}

fn plain(ty: &str) -> &str {
    let ty = ty.trim();
    ty.strip_prefix("frozen ")
        .unwrap_or(ty)
        .trim_end_matches('?')
        .trim()
}

/// `T` of `list<T>`, and the last one of `map<K, V>`.
fn item(ty: &str) -> Option<&str> {
    let ty = plain(ty);
    let inner = ty.strip_suffix('>')?;
    let (head, inner) = inner.split_once('<')?;
    match head.trim() {
        "list" | "Task" => Some(inner.trim()),
        "map" => Some(inner.split_once(',')?.1.trim()),
        _ => None,
    }
}

/// The type at a place of `(int, text)`.
fn part(ty: &str, place: usize) -> Option<&str> {
    let inner = plain(ty).strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 0i32;
    let mut parts = inner.split(|c: char| {
        depth += match c {
            '(' | '<' | '[' | '{' => 1,
            ')' | '>' | ']' | '}' => -1,
            _ => 0,
        };
        c == ',' && depth == 0
    });
    let part = parts.nth(place)?.trim();
    (!part.is_empty()).then_some(part)
}

fn is_type(kind: N) -> bool {
    matches!(
        kind,
        N::Class | N::Shape | N::Interface | N::Enum | N::Union
    )
}

impl<'a> Reader<'a> {
    fn new(app: &'a Analysis, file: Source, steps: u8) -> Self {
        Self::over(app, file, &queries::parse(&app.db, file).ast, steps)
    }

    /// Reads a tree that has a little more in it than the file does.
    fn over(app: &'a Analysis, file: Source, ast: &'a Ast, steps: u8) -> Self {
        let mut parents = vec![ast.root; ast.nodes.len()];
        for (id, node) in ast.nodes.iter().enumerate() {
            for &child in &node.children {
                parents[child] = id;
            }
        }
        Self {
            app,
            file,
            ast,
            parents: parents.into(),
            steps,
            is_unsure: false,
        }
    }

    fn text(&self, span: Option<Span>) -> Option<&'a str> {
        span?.text(self.ast.source())
    }

    fn name(&self, id: NodeId) -> Option<&'a str> {
        self.text(self.ast.nodes[id].name)
    }

    fn spelled(&self, id: NodeId) -> &'a str {
        self.text(Some(self.ast.nodes[id].span))
            .unwrap_or("")
            .trim()
    }

    fn operator(&self, id: NodeId) -> &'a str {
        self.text(self.ast.nodes[id].operator).unwrap_or("")
    }

    fn children(&self, id: NodeId) -> impl DoubleEndedIterator<Item = (NodeId, N)> + '_ {
        self.ast.nodes[id]
            .children
            .iter()
            .map(|&child| (child, self.ast.nodes[child].kind))
    }

    fn outside(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let up = |&id: &NodeId| (id != self.ast.root).then(|| self.parents[id]);
        std::iter::successors(Some(id), up).skip(1)
    }

    /// Where a name is declared, `(left, right)` for one of the two in `let (left, right) = …`.
    fn names(&self, symbol: &Symbol) -> NodeId {
        let is_around = |&(id, kind): &(NodeId, N)| {
            let span = self.ast.nodes[id].span;
            kind == N::Pattern && span.start <= symbol.span.start && symbol.span.end <= span.end
        };
        self.children(symbol.node).find(is_around).map_or(symbol.node, |(id, _)| id)
    }

    /// The type that a declaration is written with, and for a type alias what that stands for.
    fn written_type(&self, id: NodeId) -> Option<String> {
        let (ty, _) = self.children(id).find(|&(_, kind)| kind == N::Type)?;
        Some(without_aliases(self.spelled(ty), queries::aliases(&self.app.db, self.app.workspace), 16))
    }

    /// The declaration a name means at a byte: the one in the innermost scope around it, and there the last
    /// one before it.
    fn declaration(&self, name: &str, byte: usize) -> Option<NodeId> {
        let nodes = &self.ast.nodes;
        let mut best: Option<(usize, usize, NodeId)> = None;
        for (id, node) in nodes.iter().enumerate() {
            let matches = match node.kind {
                N::Let | N::Var | N::Const | N::Parameter | N::Function | N::Lambda | N::Try => {
                    self.text(node.name) == Some(name)
                }
                N::Pattern => {
                    let tokens = self.ast.tokens_in(node.span);
                    tokens
                        .iter()
                        .any(|t| t.kind == K::Word && self.text(Some(t.span)) == Some(name))
                }
                N::Rule => name == "result" && self.ast.rule(id).is_some_and(|rule| rule.word == "ensures"),
                kind => is_type(kind) && self.text(node.name) == Some(name),
            };
            if !matches {
                continue;
            }
            // `item => …` has its parameter itself, and it is there in what it gives. The name in `catch (error)` is
            // there in what stands behind it, and `result` in its `ensures`.
            let own = match node.kind {
                N::Lambda | N::Rule => Some(id),
                N::Try => node.children.get(1).copied(),
                _ => None,
            };
            let scope = own.into_iter().chain(self.outside(id)).find(|&at| {
                matches!(
                    nodes[at].kind,
                    N::File
                        | N::Function
                        | N::Lambda
                        | N::Block
                        | N::For
                        | N::Arm
                        | N::Handler
                        | N::Event
                ) || is_type(nodes[at].kind)
                    || Some(at) == own
            })?;
            let around = nodes[scope].span;
            let top = scope == self.ast.root;
            // The fields of a class are only there under `this`, its own names inside of it are not lost.
            let local = matches!(node.kind, N::Try | N::Rule)
                || matches!(
                    nodes[scope].kind,
                    N::Block | N::For | N::Lambda | N::Arm | N::Function | N::Handler
                );
            let ends = if self.ast.source()[around.end..].trim().is_empty() {
                usize::MAX
            } else {
                around.end
            };
            if !(top || around.start <= byte && byte <= ends) || (local && node.span.start > byte) {
                continue;
            }
            let size = if top {
                usize::MAX
            } else {
                around.end - around.start
            };
            if best.is_none_or(|(least, start, _)| {
                size < least || (size == least && node.span.start > start)
            }) {
                best = Some((size, node.span.start, id));
            }
        }
        best.map(|(_, _, id)| id)
    }

    /// Where a type is declared: in this file, or else anywhere in the workspace.
    fn type_declaration(&self, name: &str) -> Option<(Source, NodeId)> {
        let name = plain(name).split('<').next()?.rsplit('.').next()?.trim();
        let find = |file: Source| {
            let ast = &queries::parse(&self.app.db, file).ast;
            let named = |&&id: &&NodeId| {
                let node = &ast.nodes[id];
                is_type(node.kind) && node.name.and_then(|s| s.text(ast.source())) == Some(name)
            };
            ast.nodes[ast.root]
                .children
                .iter()
                .find(named)
                .map(|&id| (file, id))
        };
        let files = self.app.workspace.files(&self.app.db);
        find(self.file).or_else(|| {
            files
                .values()
                .copied()
                .filter(|&file| file != self.file)
                .find_map(find)
        })
    }

    /// The type of what a function gives.
    fn given_by(&mut self, function: NodeId) -> Option<String> {
        self.written_type(function).or_else(|| {
            let (body, kind) = self.children(function).next_back()?;
            if matches!(kind, N::Parameter | N::Block | N::Limits | N::Rule | N::Annotation) {
                return None;
            }
            self.spell(self.clone_expr(body)?)
        })
    }

    fn declared(&mut self, id: NodeId, name: &str) -> Option<Ty> {
        self.steps = self.steps.checked_sub(1)?;
        let node = &self.ast.nodes[id];
        match node.kind {
            kind if is_type(kind) => return Some(Ty::Name(self.name(id)?.to_owned())),
            N::Lambda => return self.implicit(id).or_else(|| self.handed(id, 0)),
            N::Try => return Some(Ty::Value(library::ERROR.into())),
            // The `result` behind an `ensures`.
            N::Rule => return Some(Ty::Value(self.given_by(self.parents[id])?)),
            N::Function => {
                let result = self.given_by(id);
                let result = match self.text(node.operator) {
                    Some("async" | "thread") => Some(result.map_or_else(|| "Task".to_owned(), |ty| format!("Task<{ty}>"))),
                    _ => result,
                };
                return match node.is_computed(self.ast.source()) {
                    true => result.map(Ty::Value),
                    false if self.ast.is_once(id) => Some(Ty::Once(result)),
                    false => Some(Ty::Function(result)),
                };
            }
            // A case is a value of its enum, and one that holds something is called for it.
            N::Variant => {
                let of = self.name(self.parents[id])?.to_owned();
                let holds = self.children(id).any(|(_, kind)| kind != N::Annotation);
                return Some(if holds { Ty::Function(Some(of)) } else { Ty::Value(of) });
            }
            N::Pattern => {
                let around = self.parents[id];
                let tokens = self.ast.tokens_in(node.span).iter();
                let words: Vec<_> = tokens
                    .filter(|t| t.kind == K::Word)
                    .map(|t| self.text(Some(t.span)))
                    .collect();
                let place = words.iter().position(|word| *word == Some(name))?;
                if self.ast.nodes[around].kind != N::For {
                    let written = self.written_type(around);
                    let (value, _) = self.children(around).next_back()?;
                    let ty = written.or_else(|| self.spell(self.clone_expr(value)?))?;
                    return Some(Ty::Value(match self.text(Some(node.span))?.as_bytes().first()? {
                        b'(' => part(&ty, place)?.to_owned(),
                        b'[' => item(&ty)?.to_owned(),
                        _ => return None,
                    }));
                }
                let (list, _) = self.children(around).nth(1)?;
                let Some(Ty::Value(ty)) = self.expr(list) else {
                    return None;
                };
                let apart = self.ast.taken_apart(id);
                let whole = words.len() - apart;
                if place >= whole {
                    return Some(Ty::Value(part(item(&ty)?, place - whole)?.to_owned()));
                }
                let first = place == 0 && whole + usize::from(apart > 0) == 2;
                return Some(Ty::Value(match plain(&ty) {
                    _ if first && !ty.starts_with("map") => "int".into(),
                    _ if first => "text".into(),
                    "range" => "int".into(),
                    "text" => "text".into(),
                    ty => item(ty)?.to_owned(),
                }));
            }
            _ => {}
        }
        if let Some(ty) = self.written_type(id) {
            return Some(Ty::Value(ty));
        }
        let value = self
            .children(id)
            .rfind(|&(_, kind)| !matches!(kind, N::Type | N::Limits | N::Annotation | N::Path));
        if let Some((value, _)) = value {
            return self.expr(value);
        }
        if node.kind == N::Parameter {
            let around = self.parents[id];
            if self.ast.nodes[around].kind == N::Lambda {
                let is_param = |&(_, kind): &(NodeId, N)| kind == N::Parameter;
                let at = self.children(around).filter(is_param).position(|(param, _)| param == id)?;
                return self.implicit(around).or_else(|| self.handed(around, at));
            }
            // `old` in `on change health(old)` is what the variable had.
            if let Some(variable) = self.ast.on_change(around) {
                let (of, name) = (self.this(around)?, self.spelled(variable));
                return self.member_of(&of, name)?.value;
            }
            if matches!(self.name(around), Some("tick" | "fixed_tick"))
                && self.operator(around) == "on"
            {
                return Some(Ty::Value("float".into()));
            }
            let (called, own) = (self.name(around)?, self.name(id)?);
            let mut params = self.children(around).filter(|&(_, kind)| kind == N::Parameter);
            let at = params.position(|(param, _)| param == id)?;
            let of = |is_3d| schema::handed(called, own, at, is_3d);
            return of(false)
                .or_else(|| of(true))
                .map(|ty| Ty::Value(ty.into()));
        }
        None
    }

    fn clone_expr(&self, id: NodeId) -> Option<Ty> {
        Reader {
            parents: self.parents.clone(),
            ..*self
        }
        .expr(id)
    }

    /// The type of a value that is one of two, `on ? 3 : null` or `try load() catch 0`.
    fn either(&mut self, one: NodeId, other: NodeId) -> Option<Ty> {
        match (self.never(one), self.never(other)) {
            (Never::Null, Never::Null) => return None,
            (Never::Null, _) => return self.expr(other).map(|ty| self.or_null(ty)),
            (_, Never::Null) => return self.expr(one).map(|ty| self.or_null(ty)),
            (Never::Ends, _) => return self.expr(other),
            (_, Never::Ends) => return self.expr(one),
            (Never::Gives, Never::Gives) => {}
        }
        let (one, other) = (self.expr(one), self.expr(other));
        let (Some(Ty::Value(a)), Some(Ty::Value(b))) = (&one, &other) else {
            self.is_unsure = true;
            return one.or(other);
        };
        match () {
            () if a == b || a.strip_suffix('?') == Some(b) => one,
            () if b.strip_suffix('?') == Some(a) => other,
            () => {
                self.is_unsure = true;
                one
            }
        }
    }

    /// What comes out of a way through a value, besides a value.
    fn never(&self, id: NodeId) -> Never {
        let last = self.ast.nodes[id].children.last();
        match (self.ast.nodes[id].kind, last) {
            (N::Block | N::Tail | N::Group, Some(&last)) => self.never(last),
            (N::Return | N::Throw | N::Break | N::Continue, _) => Never::Ends,
            _ if self.spelled(id) == "null" => Never::Null,
            _ => Never::Gives,
        }
    }

    fn or_null(&mut self, ty: Ty) -> Ty {
        match ty {
            // `func(): int?` would be a function that gives `null`.
            Ty::Value(ty) if !ty.starts_with("func(") => Ty::Value(format!("{}?", ty.trim_end_matches('?'))),
            ty => {
                self.is_unsure = true;
                ty
            }
        }
    }

    /// The type of `a + b`, `a ?? b` and what else is worked out from two values.
    fn worked_out(&mut self, sign: &str, one: NodeId, other: NodeId) -> Option<Ty> {
        let left = self.expr(one);
        let Some(Ty::Value(a)) = &left else {
            self.is_unsure = true;
            return left;
        };
        let number = |ty: &str| matches!(ty, "int" | "float" | "f32");
        let (a, is_number) = (plain(a).to_owned(), number(plain(a)));
        if sign == "??" {
            if self.never(other) != Never::Ends {
                match self.expr(other) {
                    _ if self.never(other) == Never::Null => return Some(Ty::Value(format!("{a}?"))),
                    Some(Ty::Value(b)) if plain(&b) == a => return Some(Ty::Value(b)),
                    _ => self.is_unsure = true,
                }
            }
            return Some(Ty::Value(a));
        }
        // A vector stays one beside a number, whichever comes first, and what is turned by a rotation stays what it is.
        if !is_number && !matches!((a.as_str(), sign), ("quat" | "mat4", "*")) {
            return Some(Ty::Value(a));
        }
        match self.expr(other) {
            Some(Ty::Value(b)) if is_number && plain(&b) == "int" => Some(Ty::Value(a)),
            Some(Ty::Value(b)) => Some(Ty::Value(plain(&b).to_owned())),
            right => {
                self.is_unsure = true;
                right.or(left)
            }
        }
    }

    /// The type of what `map` makes of each item with a function, or with a value in which `it` stands for the item.
    fn made_by(&mut self, handed: NodeId) -> Option<String> {
        let (ast, node) = (self.ast, &self.ast.nodes[handed]);
        let is_lambda = node.kind == N::Lambda;
        let inside = |other: &hidl_syntax::Node| node.span.start <= other.span.start && other.span.end <= node.span.end;
        if is_lambda && (node.operator.is_some_and(|sign| self.text(Some(sign)) != Some("=>")) || ast.nodes.iter().any(|one| one.kind == N::Return && inside(one))) {
            return None;
        }
        let was_unsure = std::mem::replace(&mut self.is_unsure, false);
        let ty = match self.expr(if is_lambda { *node.children.last()? } else { handed }) {
            Some(Ty::Function(result) | Ty::Once(result)) if !is_lambda => result,
            Some(ty) => self.spell(ty),
            None => None,
        };
        let is_unsure = std::mem::replace(&mut self.is_unsure, was_unsure);
        ty.filter(|ty| !is_unsure && !matches!(plain(ty), "" | "dynamic" | "null" | "void"))
    }

    /// How a type is written, for what has a spelling.
    fn spell(&self, ty: Ty) -> Option<String> {
        match ty {
            Ty::Value(ty) => Some(ty),
            Ty::World(member) => Some(member.ty),
            _ => None,
        }
    }

    /// What a function without a name is called with, by the type of the place it stands in, `func(text, int): bool`.
    fn handed(&mut self, lambda: NodeId, at: usize) -> Option<Ty> {
        let wanted = self.wanted(lambda)?;
        let inside = plain(&wanted).strip_prefix("func(")?;
        let mut depth = 1;
        let end = inside.find(|c: char| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })?;
        Some(Ty::Value(part(&format!("({})", &inside[..end]), at)?.to_owned()))
    }

    /// The item of the list whose `filter` or `map` the node is an argument of.
    fn implicit(&mut self, id: NodeId) -> Option<Ty> {
        let mut inside = id;
        let around: Vec<_> = self.outside(id).collect();
        for at in around {
            let children = &self.ast.nodes[at].children;
            if self.ast.nodes[at].kind == N::Call
                && let Some(&callee) = children.first()
                && callee != inside
                && self.ast.nodes[callee].kind == N::Member
                && matches!(self.name(callee), Some("map" | "filter" | "find" | "any" | "all" | "sort_by" | "min_by" | "max_by"))
            {
                let list = *self.ast.nodes[callee].children.first()?;
                let ty = self.expr(list).and_then(|ty| self.spell(ty))?;
                return Some(Ty::Value(item(&ty)?.to_owned()));
            }
            inside = at;
        }
        None
    }

    /// Whether the braces are those of a new struct, where `this` goes on meaning what it means outside, or of a
    /// project.
    fn is_of_struct(&self, body: NodeId) -> bool {
        let around = self.parents[body];
        match self.ast.nodes[around].kind {
            N::Project => true,
            N::Construction => self
                .children(around)
                .next()
                .is_some_and(|(name, _)| self.type_declaration(self.spelled(name)).is_some()),
            _ => false,
        }
    }

    /// What `this` means at a node: the innermost thing around it with fields of its own.
    fn this(&self, id: NodeId) -> Option<Ty> {
        self.outside(id)
            .find_map(|at| match self.ast.nodes[at].kind {
                N::Class | N::Shape | N::Interface | N::Extend => Some(Ty::This(at)),
                N::Body if !self.is_of_struct(at) => Some(Ty::Object(at)),
                _ => None,
            })
    }

    /// The class that the one at a node builds on.
    fn base(&self, class: NodeId) -> Option<(Source, NodeId)> {
        let written = self.children(class).filter(|&(_, kind)| kind == N::Type);
        written
            .filter_map(|(ty, _)| self.type_declaration(self.spelled(ty)))
            .find(|&(file, id)| queries::parse(&self.app.db, file).ast.nodes[id].kind == N::Class)
    }

    /// The class that an `is` around it found for a name that can't change in between.
    fn narrowed(&self, declaration: NodeId, name: &str, byte: usize) -> Option<String> {
        if self.ast.nodes[declaration].kind == N::Var {
            return None;
        }
        let mut known = hidl_compiler::narrow::narrowings(self.ast).into_iter();
        let one = known.rfind(|one| {
            let within = one.within.start <= byte && byte <= one.within.end;
            within
                && self.spelled(one.name) == name
                && self.declaration(name, self.ast.nodes[one.name].span.start) == Some(declaration)
        })?;
        self.written_type(one.question)
    }

    fn named(&mut self, name: &str, id: NodeId) -> Option<Ty> {
        let byte = self.ast.nodes[id].span.start;
        match name {
            "this" => return self.this(id),
            "base" => {
                let class = self.this(id);
                if let Some(Ty::This(class)) = class
                    && self.base(class).is_some()
                {
                    return Some(Ty::Base(class));
                }
            }
            "it" => return self.implicit(id),
            _ => {}
        }
        if let Some(declaration) = self.declaration(name, byte) {
            if let Some(ty) = self.narrowed(declaration, name, byte) {
                return Some(Ty::Value(ty.to_owned()));
            }
            let declared = self.declared(declaration, name);
            return match declared {
                // What a variable holds is a function like any other.
                Some(Ty::Once(result)) if self.ast.nodes[declaration].kind != N::Function => Some(Ty::Function(result)),
                _ => declared,
            };
        }
        if queries::space(&self.app.db, self.file, name).is_some() {
            return Some(Ty::Space(name.to_owned()));
        }
        if let Some(member) = self
            .app
            .world_root(self.file.path(&self.app.db), byte, name)
        {
            return Some(Ty::World(member));
        }
        let known = matches!(name, "quat" | "mat4") || self.type_declaration(name).is_some();
        known.then(|| Ty::Name(name.to_owned()))
    }

    /// The type of an expression, as far as it can be told without running or checking anything.
    fn expr(&mut self, id: NodeId) -> Option<Ty> {
        self.steps = self.steps.checked_sub(1)?;
        let ast = self.ast;
        let node = &ast.nodes[id];
        let value = |ty: &str| Some(Ty::Value(ty.to_owned()));
        let first = node.children.first().copied();
        match node.kind {
            N::Name => self.named(self.name(id)?, id),
            N::Literal => match ast.tokens_in(node.span).first()?.kind {
                K::String => value("text"),
                K::Real => value("float"),
                K::Decimal | K::Hex => value("int"),
                _ if matches!(self.spelled(id), "true" | "false") => value("bool"),
                _ => None,
            },
            N::Interpolation => value("text"),
            N::Range => value("range"),
            N::Tuple => {
                let mut parts = vec![];
                for &part in &node.children {
                    let mut one = Reader { parents: self.parents.clone(), ..*self };
                    let ty = one.expr(part).and_then(|ty| one.spell(ty));
                    self.is_unsure |= one.is_unsure;
                    parts.push(ty.unwrap_or_else(|| "dynamic".into()));
                }
                Some(Ty::Value(format!("({})", parts.join(", "))))
            }
            N::Group | N::With | N::Tail => self.expr(first?),
            N::Try => match node.children[..] {
                [first, other, ..] => self.either(first, other),
                _ => self.expr(first?),
            },
            N::Block => self.expr(*node.children.last()?),
            N::Construction => value(self.spelled(first?)),
            N::Object => Some(Ty::Object(*node.children.last()?)),
            N::Cast => value(&self.written_type(id)?),
            N::Is => value("bool"),
            N::Conditional | N::If => {
                let [_, yes, rest @ ..] = &node.children[..] else {
                    return None;
                };
                match rest.first() {
                    Some(&no) => self.either(*yes, no),
                    None => self.expr(*yes),
                }
            }
            N::List => {
                let ty = first
                    .and_then(|first| self.expr(first))
                    .and_then(|ty| self.spell(ty));
                for &other in node.children.iter().skip(1) {
                    let sign = |id: NodeId| ast.tokens_in(ast.nodes[id].span).first().map(|token| token.kind);
                    let is_alike = |&first: &NodeId| [first, other].iter().all(|&id| ast.nodes[id].kind == N::Literal) && sign(first) == sign(other);
                    // Long lists are written out numbers and texts.
                    if self.is_unsure || first.as_ref().is_some_and(is_alike) {
                        continue;
                    }
                    self.is_unsure = self.expr(other).and_then(|ty| self.spell(ty)) != ty;
                }
                Some(Ty::Value(
                    ty.map_or_else(|| "list".into(), |ty| format!("list<{ty}>")),
                ))
            }
            N::CompareChain => value("bool"),
            N::Unary if self.operator(id) == "!" => value("bool"),
            N::Unary if self.operator(id) == "await" => match self.expr(first?)? {
                // A call of a plain `func` that waits gives its value itself.
                Ty::Value(ty) if ty == "Task" => None,
                Ty::Value(ty) => value(ty.strip_prefix("Task<").and_then(|ty| ty.strip_suffix('>')).unwrap_or(&ty)),
                other => Some(other),
            },
            N::Unary => self.expr(first?),
            N::Binary => match self.operator(id) {
                "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" | "in" => value("bool"),
                sign => self.worked_out(sign, first?, *node.children.get(1)?),
            },
            N::Index => {
                let ty = self.expr(first?).and_then(|ty| self.spell(ty))?;
                match plain(&ty) {
                    "text" => value("text"),
                    ty => value(item(ty)?),
                }
            }
            N::Slice => self.expr(first?),
            N::Call => {
                let callee = first?;
                // `old(count)` behind an `ensures` is what `count` was.
                if self.spelled(callee) == "old" && self.outside(id).any(|around| ast.rule(around).is_some_and(|rule| rule.word == "ensures")) {
                    return self.expr(*ast.nodes[*node.children.get(1)?].children.last()?);
                }
                match self.expr(callee) {
                    // It gives a list of the components it is asked for.
                    Some(Ty::Function(_)) if self.spelled(callee) == "world.all" => {
                        let kind = *ast.nodes[*node.children.get(1)?].children.last()?;
                        return Some(Ty::Value(format!("list<{}>", self.spelled(kind))));
                    }
                    // A new list with what the function makes of each item.
                    Some(Ty::Function(Some(ty))) if ty == "list" && self.name(callee) == Some("map") => {
                        let handed = node.children.get(1).and_then(|&argument| ast.nodes[argument].children.last());
                        let item = handed.and_then(|&handed| self.made_by(handed));
                        return Some(Ty::Value(item.map_or(ty, |item| format!("list<{item}>"))));
                    }
                    Some(Ty::Function(result) | Ty::Once(result)) => return Some(Ty::Value(result?)),
                    Some(Ty::Name(name)) => return Some(Ty::Value(name)),
                    Some(_) => return None,
                    None => {}
                }
                let name = self.spelled(callee);
                match name {
                    "vec2" | "vec3" | "vec4" | "ivec2" | "quat" | "mat4" | "text" | "int"
                    | "f32" | "Buffer" => value(name),
                    "race" | "all" => value("Task"),
                    _ if let Some(global) = global(name) => {
                        let ty = global.ty?;
                        if !matches!(ty.as_str(), "number" | "dynamic") {
                            return Some(Ty::Value(ty));
                        }
                        // It gives what it is given, a number with a part behind the point if that isn't known.
                        let first = *ast.nodes[*node.children.get(1)?].children.last()?;
                        let first = self.expr(first).and_then(|ty| self.spell(ty));
                        let kept = matches!(
                            name,
                            "abs" | "min" | "max" | "clamp" | "normalize" | "inverse" | "lerp" | "move_toward"
                        );
                        match first {
                            Some(first) if kept || first != "int" => Some(Ty::Value(first)),
                            _ => value("float"),
                        }
                    }
                    _ => {
                        let name = std_library::canonical(name)?;
                        let function = std_library::bindings().iter().find(|b| b.name == name)?;
                        // A part of a list or its items in another order are what they were.
                        let kept = matches!(
                            name.as_str(),
                            "core.list.slice" | "core.list.concat" | "core.list.reverse" | "core.list.sort"
                                | "core.map.values" | "core.map.with" | "core.map.without"
                                | "core.random.pick"
                        );
                        if !kept {
                            return value(&function.result);
                        }
                        let first = *ast.nodes[*node.children.get(1)?].children.last()?;
                        let of = self.expr(first).and_then(|ty| self.spell(ty))?;
                        match name.as_str() {
                            "core.random.pick" => value(item(&of)?),
                            "core.map.values" => Some(Ty::Value(format!("list<{}>", item(&of)?))),
                            _ => value(plain(&of)),
                        }
                    }
                }
            }
            N::Member => {
                let name = self.name(id)?;
                let of = self.expr(first?)?;
                if let Ty::Value(ty) = &of
                    && let "vec2" | "vec3" | "vec4" | "quat" = plain(ty)
                    && (2..=4).contains(&name.len())
                    && name.bytes().all(|c| b"xyzw".contains(&c))
                {
                    return value(["vec2", "vec3", "vec4"][name.len() - 2]);
                }
                self.member_of(&of, name)?.value
            }
            _ => None,
        }
    }

    /// The type a value at this node has to have, when what stands around it says so.
    fn wanted(&mut self, id: NodeId) -> Option<String> {
        self.steps = self.steps.checked_sub(1)?;
        let ast = self.ast;
        let parent = (id != ast.root).then(|| self.parents[id])?;
        let node = &ast.nodes[parent];
        let at = node.children.iter().position(|&child| child == id)?;
        match node.kind {
            N::Group | N::Tail | N::Try => self.wanted(parent),
            N::Throw => Some("text".into()),
            N::Rule => Some("bool".into()),
            // The last of a block is the value of an `if`, as in `if most > 1 { word } else { "" }`.
            N::Block if at + 1 == node.children.len() && ast.nodes[id].kind == N::Tail => {
                let around = self.parents[parent];
                matches!(ast.nodes[around].kind, N::If | N::Try).then(|| self.wanted(parent)).flatten()
            }
            N::If | N::While | N::Conditional if at == 0 => Some("bool".into()),
            N::If | N::Conditional => self.wanted(parent),
            N::Arm if at + 1 == node.children.len() => self.wanted(self.parents[parent]),
            N::Unary if self.operator(parent) == "!" => Some("bool".into()),
            N::Unary => self.wanted(parent),
            N::Range => Some("int".into()),
            N::Binary if matches!(self.operator(parent), "&&" | "||") => Some("bool".into()),
            N::Binary if matches!(self.operator(parent), "in" | "is" | "as") => None,
            N::Binary | N::Assignment | N::CompareChain if at > 0 => {
                let left = self.expr(node.children[0]).and_then(|ty| self.spell(ty))?;
                let scales = matches!(self.operator(parent), "*" | "/" | "*=" | "/=");
                // A vector is made longer by a number.
                Some(match plain(&left) {
                    "vec2" | "vec3" | "vec4" | "ivec2" | "angle" if scales => "float".into(),
                    _ => left,
                })
            }
            N::Index if at > 0 => {
                let of = self.expr(node.children[0]).and_then(|ty| self.spell(ty))?;
                Some(match plain(&of).strip_prefix("map<") {
                    Some(inner) => inner.split_once(',')?.0.trim().to_owned(),
                    None => "int".into(),
                })
            }
            N::List => Some(item(&self.wanted(parent)?)?.to_owned()),
            N::Lambda if at + 1 == node.children.len() => {
                let around = self.parents[parent];
                let call = if ast.nodes[around].kind == N::Argument {
                    self.parents[around]
                } else {
                    around
                };
                let callee = *ast.nodes[call].children.first()?;
                let tests = matches!(self.name(callee), Some("filter" | "find" | "any" | "all"));
                (tests && ast.nodes[callee].kind == N::Member).then(|| "bool".into())
            }
            N::Function if ast.nodes[id].kind != N::Parameter => {
                self.written_type(parent)
            }
            N::Property => {
                let made = self.parents[self.parents[parent]];
                let (ty, _) = self.children(made).next()?;
                if ast.nodes[made].kind != N::Construction {
                    return None;
                }
                let (file, of) = self.type_declaration(self.spelled(ty))?;
                let there = Reader::new(self.app, file, self.steps);
                let field = there.children(of).find(|&(field, _)| there.name(field) == self.name(parent));
                there.written_type(field?.0)
            }
            N::Let | N::Var | N::Const | N::Field => self.written_type(parent),
            N::Return => {
                let inside = |&id: &NodeId| {
                    matches!(ast.nodes[id].kind, N::Function | N::Lambda | N::Computed)
                };
                let function = self.outside(parent).find(inside)?;
                self.written_type(function)
            }
            N::Argument => {
                let call = self.parents[parent];
                let place = ast.nodes[call]
                    .children
                    .iter()
                    .position(|&child| child == parent)?;
                self.parameter(call, place.checked_sub(1)?, self.name(parent))
            }
            N::Call if at > 0 => self.parameter(parent, at - 1, None),
            _ => None,
        }
    }

    /// What the name at `byte` is, for the names that aren't declared in the project.
    fn at(&mut self, byte: usize) -> Option<(Entry, bool)> {
        let ast = self.ast;
        let here = |span: Span| span.start <= byte && byte < span.end;
        let mut nodes = ast.nodes.iter();
        let id = nodes.position(|n| match n.kind {
            N::Name => here(n.span),
            N::Member => n.name.is_some_and(here),
            _ => false,
        })?;
        Some((self.callee(id)?, ast.nodes[id].kind == N::Member))
    }

    /// The declaration of the user that the name of a node means, or is.
    fn meant(&mut self, id: NodeId) -> Option<Symbol> {
        self.steps = MOST_STEPS;
        let node = &self.ast.nodes[id];
        match node.kind {
            N::Name | N::Member => self.callee(id)?.symbol,
            N::Argument => {
                let call = &self.ast.nodes[self.parents[id]];
                self.callee(*call.children.first()?)?.symbol?.parameter(&self.app.db, self.name(id)?)
            }
            N::Field
            | N::Let
            | N::Var
            | N::Const
            | N::Computed
            | N::Function
            | N::Event
            | N::Parameter
            | N::Variant => Some(Symbol::new(self.file, self.ast, id, node.name?)),
            _ => None,
        }
    }

    /// The innermost call with `byte` between its brackets.
    fn call_around(&self, byte: usize) -> Option<NodeId> {
        let nodes = &self.ast.nodes;
        let around = nodes.iter().enumerate().filter(|(_, node)| {
            let callee = node.children.first().map(|&callee| nodes[callee].span.end);
            node.kind == N::Call && callee.is_some_and(|end| end < byte) && byte <= node.span.end
        });
        Some(
            around
                .min_by_key(|(_, node)| node.span.end - node.span.start)?
                .0,
        )
    }

    /// What is known about the function at a node that is called.
    fn callee(&mut self, id: NodeId) -> Option<Entry> {
        let label = self.name(id)?;
        if self.ast.nodes[id].kind == N::Member {
            let of = self.expr(*self.ast.nodes[id].children.first()?)?;
            self.member_of(&of, label)
        } else {
            match self.declaration(label, self.ast.nodes[id].span.start) {
                Some(id) => self.entry(id),
                None => global(label).or_else(|| engine_function(label, self.app.is_3d())),
            }
        }
    }

    /// The type of a parameter of what is called there.
    fn parameter(&mut self, call: NodeId, place: usize, name: Option<&str>) -> Option<String> {
        let detail = self
            .callee(*self.ast.nodes[call].children.first()?)?
            .detail?;
        let (parameters, _) = completion::split_signature(&detail)?;
        let mut all = completion::parameters_of(parameters);
        let (_, ty, _) = match name {
            Some(name) => all.find(|(known, ..)| *known == name),
            None => all.nth(place),
        }?;
        Some(ty.to_owned())
    }

    /// The one of this name that can stand after the dot. What else a namespace has is not looked at, as every value in it
    /// may lead to more.
    fn member_of(&mut self, of: &Ty, name: &str) -> Option<Entry> {
        let entries = match of {
            Ty::Space(path) => {
                self.steps = self.steps.checked_sub(1)?;
                let mut out = Vec::new();
                self.of_space(path, Some(name), &mut out);
                out
            }
            _ => self.members(of, usize::MAX)?,
        };
        entries.into_iter().find(|entry| entry.label == name)
    }

    /// Everything that can stand after the dot. `None` when nobody knows what stands before it.
    fn members(&mut self, of: &Ty, byte: usize) -> Option<Vec<Entry>> {
        self.steps = self.steps.checked_sub(1)?;
        let mut out = Vec::new();
        match of {
            Ty::Function(_) => {}
            Ty::Once(_) => out.push(builtin_entry(&RESET, "")),
            Ty::World(member) => {
                out.extend(
                    member
                        .children()
                        .iter()
                        // A document can call an entity `My Thing`, but no script can say that.
                        .filter(|(label, _)| world::identifier(label))
                        .map(|(label, member)| self.world_entry(label, member)),
                );
                if out.is_empty() && member.kind != WorldKind::Namespace {
                    return self.members(&Ty::Value(member.ty.clone()), byte);
                }
            }
            &Ty::Object(body) => {
                let fields: Vec<_> = self.children(body).collect();
                for (id, kind) in fields {
                    // Values are read in order, a later one isn't there yet.
                    if matches!(kind, N::Property | N::Computed)
                        && self.ast.nodes[id].span.end < byte
                    {
                        out.extend(self.entry(id));
                    }
                }
            }
            &Ty::This(id) => {
                if self.ast.nodes[id].kind == N::Extend
                    && let Some(ty) = self.written_type(id)
                {
                    out = self.members(&Ty::Value(ty), byte)?;
                } else {
                    self.fields(id, From::Inside, &mut out);
                }
            }
            &Ty::Base(class) => {
                let (file, id) = self.base(class)?;
                Reader::new(self.app, file, self.steps).fields(id, From::Above, &mut out);
                let computed = |entry: &Entry| {
                    entry
                        .symbol
                        .as_ref()
                        .is_some_and(|symbol| symbol.kind == N::Computed)
                };
                out.retain(|entry| entry.kind == CompletionKind::Function || computed(entry));
            }
            Ty::Name(name) if matches!(name.as_str(), "quat" | "mat4") => {
                let table = if name == "quat" { QUAT } else { MAT4 };
                out.extend(table.iter().map(|member| builtin_entry(member, "")));
            }
            Ty::Name(name) => {
                let (file, id) = self.type_declaration(name)?;
                let mut there = Reader::new(self.app, file, self.steps);
                let parts: Vec<_> = there.children(id).collect();
                let of = there.ast.nodes[id].span;
                let inside = file == self.file && of.start <= byte && byte <= of.end || byte == usize::MAX;
                let mut public = inside || !there.is_closed(id);
                for (id, kind) in parts {
                    match kind {
                        N::Access => public = inside || !there.spelled(id).starts_with("private"),
                        N::Variant => out.extend(there.entry(id)),
                        N::Static if public => {
                            let own = there.children(id).next();
                            out.extend(own.and_then(|(own, _)| there.entry(own)));
                        }
                        _ => {}
                    }
                }
            }
            Ty::Space(path) => self.of_space(path, None, &mut out),
            Ty::Value(ty) => return self.of_type(ty, byte),
        }
        Some(out)
    }

    fn of_type(&mut self, ty: &str, byte: usize) -> Option<Vec<Entry>> {
        let name = plain(ty);
        let builtin = |table: &[Builtin]| {
            let element = item(name).unwrap_or("dynamic");
            Some(
                table
                    .iter()
                    .map(|member| builtin_entry(member, element))
                    .collect::<Vec<_>>(),
            )
        };
        match name {
            "int" | "float" | "f32" | "f64" | "bool" | "void" | "range" | "number" => {
                return Some(vec![]);
            }
            "text" => return builtin(TEXT),
            _ if name == "map" || name.starts_with("map<") => return builtin(MAP),
            "vec2" => return builtin(&LANES[..2]),
            "vec3" => return builtin(&LANES[..3]),
            "vec4" => return builtin(LANES),
            "ivec2" => return builtin(CELLS),
            "quat" => {
                let mut out = builtin(LANES)?;
                out.push(builtin_entry(&EULER, ""));
                return Some(out);
            }
            _ if name == "list" || name.starts_with("list<") => return builtin(LIST),
            _ if name == "Buffer" || name.starts_with("Buffer<") => return builtin(BUFFER),
            _ if name == "Task" || name.starts_with("Task<") => return builtin(TASK),
            _ => {}
        }
        if let Some((file, id)) = self.type_declaration(name) {
            let ast = &queries::parse(&self.app.db, file).ast;
            let node = &ast.nodes[id];
            if node.kind == N::Enum {
                return Some(vec![]);
            }
            let inside = file == self.file && node.span.start <= byte && byte <= node.span.end;
            let from = if inside || byte == usize::MAX { From::Beside } else { From::Outside };
            let mut out = Vec::new();
            Reader::new(self.app, file, self.steps).fields(id, from, &mut out);
            // The engine gives every component its entity.
            let is_component = node.operator.and_then(|word| word.text(ast.source())) == Some("component");
            if is_component && out.iter().all(|entry| entry.label != "entity") {
                out.push(builtin_entry(&OF_COMPONENT, ""));
            }
            return Some(out);
        }
        if let Some(made) = library::made(name) {
            return Some(made.parts.iter().filter_map(library_entry).collect());
        }
        let is_3d = self.app.is_3d();
        let engine: &EngineSchema = if is_3d { &D3 } else { &D2 };
        let members = engine.shape(name).or_else(|| {
            (name == "Entity")
                .then(|| engine.root("me"))?
                .map(|me| me.members)
        });
        let mut out: Vec<_> = members?.iter().map(engine_entry).collect();
        if name == "Entity" {
            // Which one it is shows only when the game runs, so it can have what any of them has.
            let parts = self.app.world_parts();
            out.extend(
                parts
                    .iter()
                    .map(|(label, part)| self.world_entry(label, part)),
            );
        }
        Some(out)
    }

    /// Whether a declaration keeps for itself what stands there without a word like `public:` above it.
    fn is_closed(&self, id: NodeId) -> bool {
        self.ast.nodes[id].kind == N::Class && !matches!(self.operator(id), "behaviour" | "component")
    }

    /// The members a declaration has, its bases and what `extend` adds to it. The nearest one of a name counts.
    fn fields(&mut self, id: NodeId, from: From, out: &mut Vec<Entry>) {
        let Some(left) = self.steps.checked_sub(1) else {
            return;
        };
        self.steps = left;
        let parts: Vec<_> = self.children(id).collect();
        let closed = self.is_closed(id);
        let mut public = !closed;
        let mut bases = Vec::new();
        for (part, kind) in parts {
            match kind {
                N::Access => {
                    let word = self.spelled(part);
                    public = word.starts_with("public")
                        || from == From::Above && word.starts_with("internal");
                }
                N::Parameter if from == From::Above || from == From::Beside && closed => {}
                N::Type => bases.push(self.spelled(part)),
                N::Function if self.operator(part) == "on" => {}
                N::Field
                | N::Let
                | N::Var
                | N::Const
                | N::Computed
                | N::Function
                | N::Event
                | N::Parameter
                    if public || matches!(from, From::Inside | From::Beside) =>
                {
                    let known = self.name(part);
                    if out.iter().all(|entry| Some(entry.label.as_str()) != known) {
                        out.extend(self.entry(part));
                    }
                }
                _ => {}
            }
        }
        let name = self.name(id).unwrap_or("");
        for &file in self.app.workspace.files(&self.app.db).values() {
            let ast = &queries::parse(&self.app.db, file).ast;
            let extends = |&&id: &&NodeId| ast.nodes[id].kind == N::Extend;
            for &extend in ast.nodes[ast.root].children.iter().filter(extends) {
                let mut there = Reader::new(self.app, file, self.steps);
                if there.written_type(extend).as_deref().map(plain) != Some(name) {
                    continue;
                }
                let added: Vec<_> = there
                    .children(extend)
                    .filter(|&(_, kind)| kind == N::Function)
                    .collect();
                for (function, _) in added {
                    if out
                        .iter()
                        .all(|entry| Some(entry.label.as_str()) != there.name(function))
                    {
                        out.extend(there.entry(function));
                    }
                }
            }
        }
        for base in bases {
            let Some((file, id)) = self.type_declaration(base) else {
                continue;
            };
            Reader::new(self.app, file, self.steps).fields(id, From::Above, out);
        }
    }

    /// What a script finds behind a namespace: the ones below it, and what its files declare for others. With `only` it is
    /// what has this name.
    fn of_space(&self, path: &str, only: Option<&str>, out: &mut Vec<Entry>) {
        let Some(space) = queries::space(&self.app.db, self.file, path) else {
            return;
        };
        let is_asked = |name: &str| only.is_none_or(|only| only == name);
        out.extend(space.below.iter().filter(|name| is_asked(name)).map(|name| Entry {
            label: (*name).to_owned(),
            kind: CompletionKind::Module,
            ty: None,
            detail: None,
            documentation: None,
            symbol: None,
            definition: None,
            value: Some(Ty::Space(if path.is_empty() { (*name).to_owned() } else { format!("{path}.{name}") })),
        }));
        for &file in space.files {
            let mut there = Reader::new(self.app, file, self.steps);
            let parts: Vec<_> = there.children(there.ast.root).collect();
            for (id, kind) in parts {
                let names = is_type(kind) || matches!(kind, N::Function | N::Let | N::Var | N::Const);
                if !names || !there.name(id).is_some_and(is_asked) {
                    continue;
                }
                let first = there.ast.tokens_in(there.ast.nodes[id].span).first();
                let is_seen = match first.and_then(|word| there.text(Some(word.span))) {
                    Some("private") => file == self.file,
                    Some("public") => true,
                    // Another project sees only what is `public`.
                    _ => space.is_own,
                };
                if is_seen {
                    // One long value in there leaves the steps of the others alone.
                    there.steps = self.steps;
                    out.extend(there.entry(id));
                }
            }
        }
    }

    /// The row for a declaration of the user.
    fn entry(&mut self, id: NodeId) -> Option<Entry> {
        let node = &self.ast.nodes[id];
        let span = node.name?;
        let label = self.text(Some(span))?.to_owned();
        let symbol = Symbol::new(self.file, self.ast, id, span);
        let value = Reader {
            parents: self.parents.clone(),
            ..*self
        }
        .declared(id, &label);
        let ty = match &value {
            Some(Ty::Function(result) | Ty::Once(result)) => result.clone(),
            Some(value) => self.spell(value.clone()),
            None => None,
        };
        let is = if node.is_computed(self.ast.source()) {
            N::Computed
        } else {
            node.kind
        };
        let kind = match is {
            N::Function => CompletionKind::Function,
            N::Event => CompletionKind::Event,
            N::Const => CompletionKind::Constant,
            N::Variant => CompletionKind::EnumMember,
            N::Shape | N::Union => CompletionKind::Struct,
            N::Class => CompletionKind::Class,
            N::Interface => CompletionKind::Interface,
            N::Enum => CompletionKind::Enum,
            _ => CompletionKind::Field,
        };
        let parameters = || {
            let parameters = self.children(id).filter(|&(_, kind)| kind == N::Parameter);
            parameters
                .map(|(id, _)| self.spelled(id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let detail = match is {
            N::Function => Some(match &ty {
                Some(ty) => signature(&format!("({})", parameters()), ty),
                None => format!("({})", parameters()),
            }),
            N::Event => Some(format!("event({})", parameters())),
            N::Variant => self
                .children(id)
                .next()
                .map(|_| format!("({})", parameters())),
            _ => ty.clone(),
        };
        Some(Entry {
            label,
            kind,
            ty,
            detail,
            documentation: None,
            symbol: Some(symbol),
            definition: None,
            value,
        })
    }

    fn world_entry(&self, label: &str, member: &world::Member) -> Entry {
        let value = match member.kind {
            WorldKind::Method => {
                Ty::Function(Some(member.ty.trim_start_matches("func → ").to_owned()))
            }
            _ => Ty::World(member.clone()),
        };
        Entry {
            label: label.to_owned(),
            kind: world_kind(member.kind),
            ty: Some(member.ty.clone()),
            detail: Some(if member.partial {
                format!(
                    "{} · some attachment sites; declare expects to require it",
                    member.ty
                )
            } else {
                member.signature()
            }),
            documentation: self.app.world_documentation(member),
            symbol: None,
            definition: member.location(&self.app.db, self.app.workspace),
            value: Some(value),
        }
    }
}

/// Parameters in their brackets and what comes back, the way a function is declared.
pub(super) fn signature(parameters: &str, result: &str) -> String {
    match result {
        "" | "void" => parameters.to_owned(),
        result => format!("{parameters}: {result}"),
    }
}

pub(super) fn world_kind(kind: WorldKind) -> CompletionKind {
    match kind {
        WorldKind::Entity => CompletionKind::Reference,
        WorldKind::Component => CompletionKind::Struct,
        WorldKind::Prefab | WorldKind::Asset => CompletionKind::File,
        WorldKind::Event => CompletionKind::Event,
        WorldKind::Method => CompletionKind::Function,
        WorldKind::Field => CompletionKind::Field,
        WorldKind::Namespace => CompletionKind::Module,
    }
}

fn builtin_entry(member: &Builtin, element: &str) -> Entry {
    let with = |text: &str| match text {
        "T" => element.to_owned(),
        text => text
            .replace("<T>", &format!("<{element}>"))
            .replace(": T)", &format!(": {element})")),
    };
    let ty = with(member.ty);
    Entry {
        label: member.name.to_owned(),
        kind: if member.params.is_some() {
            CompletionKind::Function
        } else {
            CompletionKind::Field
        },
        detail: Some(
            member
                .params
                .map_or_else(|| ty.clone(), |params| signature(&with(params), &ty)),
        ),
        documentation: Some(member.doc.to_owned()),
        symbol: None,
        definition: None,
        value: Some(match member.params {
            Some(_) => Ty::Function(Some(ty.clone())),
            None => Ty::Value(ty.clone()),
        }),
        ty: Some(ty),
    }
}

/// What a type of the library has, such as `status` of an `HttpResponse`.
fn library_entry(part: &library::Part) -> Option<Entry> {
    let (kind, ty, detail, doc) = match part.calls() {
        Some(path) => {
            let function = std_library::bindings().iter().find(|one| one.name.strip_prefix("core.") == Some(path))?;
            // The first one is the value itself.
            let given = function.params[1..].iter().map(|(name, ty)| format!("{name}: {ty}"));
            let given = format!("({})", given.collect::<Vec<_>>().join(", "));
            let result = if function.result == "unit" { "void" } else { &function.result };
            (CompletionKind::Function, result.to_owned(), signature(&given, result), function.doc.clone())
        }
        None => {
            let ty = part.ty()?.to_owned();
            (CompletionKind::Field, ty.clone(), ty, Some(part.doc.to_owned()))
        }
    };
    Some(Entry {
        label: part.name.to_owned(),
        value: Some(match kind {
            CompletionKind::Function => Ty::Function(Some(ty.clone())),
            _ => Ty::Value(ty.clone()),
        }),
        kind,
        detail: Some(detail),
        documentation: doc,
        symbol: None,
        definition: None,
        ty: Some(ty),
    })
}

fn candidate(entry: Entry) -> (Candidate, Option<Symbol>, Option<Location>) {
    let mut candidate = Candidate::new(entry.label);
    candidate.kind = entry.kind;
    candidate.ty = entry.ty;
    candidate.detail = entry.detail;
    candidate.documentation = entry.documentation;
    (candidate, entry.symbol, entry.definition)
}

fn global(name: &str) -> Option<Entry> {
    let found = GLOBALS.iter().find(|global| global.name == name)?;
    Some(builtin_entry(found, ""))
}

/// A function of the engine that every script of a game has, such as `spawn`.
fn engine_function(name: &str, is_3d: bool) -> Option<Entry> {
    if let Some(function) = if is_3d { &D3 } else { &D2 }.function(name) {
        return Some(engine_entry(function));
    }
    let &(name, params, doc) = world::places::IN_GAME
        .iter()
        .find(|(known, ..)| *known == name)?;
    Some(Entry {
        label: name.to_owned(),
        kind: CompletionKind::Function,
        detail: Some(params.to_owned()),
        documentation: Some(doc.to_owned()),
        symbol: None,
        definition: None,
        value: Some(Ty::Function(None)),
        ty: None,
    })
}

fn engine_entry(member: &'static EngineMember) -> Entry {
    let ty = member.ty.to_owned();
    Entry {
        label: member.name.to_owned(),
        kind: match member.kind {
            MemberKind::Field => CompletionKind::Field,
            MemberKind::Method => CompletionKind::Function,
            MemberKind::Event => CompletionKind::Event,
        },
        detail: Some(member.signature()),
        documentation: world::engine_documentation(member),
        symbol: None,
        definition: None,
        value: Some(match member.kind {
            MemberKind::Method => Ty::Function(Some(ty.clone())),
            _ => Ty::Value(ty.clone()),
        }),
        ty: Some(ty),
    }
}

impl Analysis {
    /// Name, signature and documentation of what is called around `byte`, when the project or the engine's world has it.
    pub(super) fn called_at(
        &self,
        file: Source,
        byte: usize,
    ) -> Option<(String, String, Option<String>)> {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        let call = reader.call_around(byte)?;
        let entry = reader.callee(reader.ast.nodes[call].children[0])?;
        let documentation = match &entry.symbol {
            Some(symbol) => symbol.hover(&self.db).documentation,
            None => entry.documentation,
        };
        Some((entry.label, entry.detail?, documentation))
    }

    /// What the language and its types have at `byte`, as the card of the list says it.
    pub(super) fn builtin_hover(&self, file: Source, byte: usize) -> Option<Hover> {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        let (entry, member) = reader.at(byte)?;
        if entry.symbol.is_some() {
            return None;
        }
        let definition = entry.definition.unwrap_or_else(|| {
            queries::location(
                &self.db,
                file,
                Span {
                    start: byte,
                    end: byte,
                },
            )
        });
        Some(Hover {
            declaration: completion::declaration_of(
                &entry.label,
                entry.detail.as_deref(),
                entry.kind,
                member,
            ),
            name: entry.label,
            documentation: entry.documentation,
            definition,
        })
    }

    /// The declaration a name at `byte` means, for the ones the resolver leaves open because they
    /// depend on the type before the dot.
    pub(super) fn member_symbol(&self, file: Source, byte: usize) -> Option<Symbol> {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        let here = |span: Span| span.start <= byte && byte <= span.end;
        let nodes = &reader.ast.nodes;
        let named: Vec<_> = (0..nodes.len())
            .filter(|&id| nodes[id].name.is_some_and(here))
            .collect();
        named.into_iter().find_map(|id| reader.meant(id))
    }

    /// Where a file writes the name of `symbols` and means one of them, apart from the places in `known`.
    pub(super) fn member_references(
        &self,
        file: Source,
        symbols: &[Symbol],
        known: &semantic::Links,
        out: &mut Vec<Location>,
    ) {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        for id in 0..reader.ast.nodes.len() {
            if reader.name(id) != Some(&symbols[0].name) {
                continue;
            }
            let Some(span) = reader.ast.nodes[id].name else {
                continue;
            };
            if !known.starts_at(span.start)
                && reader.meant(id).is_some_and(|found| {
                    let same = |one: &Symbol| found.file == one.file && found.span == one.span;
                    symbols.iter().any(same)
                })
            {
                out.push(queries::location(&self.db, file, span));
            }
        }
    }

    /// The functions of the language that need no module.
    pub(super) fn globals() -> impl Iterator<Item = Candidate> {
        GLOBALS
            .iter()
            .map(|global| candidate(builtin_entry(global, "")).0)
    }

    /// The type of the value that has to stand where the word at `start` is, when anything says so.
    pub(super) fn wanted_at(&self, file: Source, start: usize, end: usize) -> Option<String> {
        let ast = &queries::parse(&self.db, file).ast;
        let word = |ast: &Ast| {
            let mut nodes = ast.nodes.iter();
            nodes.position(|n| n.kind == N::Name && n.span.start == start)
        };
        let wanted = match word(ast) {
            Some(id) => Reader::new(self, file, MOST_STEPS).wanted(id),
            None => {
                // Nothing is written there yet, so the question is asked for a name that stands there.
                let text = ast.source();
                let text = format!("{}wanted{}", text.get(..start)?, text.get(end..)?);
                let ast = hidl_syntax::parse(&text, Default::default()).ast;
                Reader::over(self, file, &ast, MOST_STEPS).wanted(word(&ast)?)
            }
        };
        wanted.filter(|ty| !matches!(plain(ty), "" | "dynamic"))
    }

    /// The types of these names that only their values say, as far as a look at the file tells.
    pub(super) fn types_of<'s>(
        &self,
        file: Source,
        symbols: impl Iterator<Item = &'s Symbol>,
    ) -> BTreeMap<&'s str, String> {
        let reader = Reader::new(self, file, MOST_STEPS);
        let open = symbols.filter(|symbol| symbol.ty.is_none() && symbol.file == file);
        open.filter_map(|symbol| {
            let mut one = Reader {
                parents: reader.parents.clone(),
                ..reader
            };
            let ty = match one.declared(one.names(symbol), &symbol.name)? {
                Ty::Function(result) | Ty::Once(result) => result?,
                ty @ (Ty::Value(_) | Ty::World(_)) => one.spell(ty)?,
                _ => return None,
            };
            (!one.is_unsure).then_some((symbol.name.as_str(), ty))
        })
        .collect()
    }

    /// What a declaration says, with the type of a variable that only its value tells, `let first: Star = stars[0];`.
    /// One of several names stands alone, `let left: int` for `let (left, right) = (1, "two");`.
    pub(super) fn said(&self, symbol: &Symbol) -> Hover {
        let mut hover = symbol.hover(&self.db);
        if !matches!(symbol.kind, N::Let | N::Var | N::Const | N::Field | N::Parameter | N::Pattern | N::Lambda | N::Rule) {
            return hover;
        }
        // What a list is made of is followed for each of its items, and this is asked for one name at a time.
        let mut reader = Reader::new(self, symbol.file, 8 * MOST_STEPS);
        let (id, declared) = (reader.names(symbol), &reader.ast.nodes[symbol.node]);
        let ty = match reader.written_type(id) {
            Some(_) => None,
            // A function is no value whose type has a short name.
            None => reader.declared(id, &symbol.name).and_then(|ty| reader.spell(ty)),
        };
        let ty = ty.filter(|ty| !reader.is_unsure && !matches!(plain(ty), "" | "dynamic" | "null"));
        let ty = ty.map_or_else(String::new, |ty| format!(": {ty}"));
        if matches!(reader.ast.nodes[id].kind, N::Pattern | N::Lambda | N::Rule) {
            let word = match declared.kind {
                N::Let => "let ",
                N::Var => "var ",
                N::Const => "const ",
                _ => "",
            };
            hover.declaration = format!("{word}{}{ty}", symbol.name);
        } else if let Some(at) = symbol.span.end.checked_sub(declared.span.start)
            && hover.declaration.get(..at).is_some_and(|front| front.ends_with(&symbol.name))
        {
            hover.declaration.insert_str(at, &ty);
        }
        hover
    }

    /// What the function that is called around `byte` takes, when its arguments can be given by their names.
    pub(super) fn named_parameters(&self, file: Source, byte: usize) -> Option<String> {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        let call = reader.call_around(byte)?;
        let callee = *reader.ast.nodes[call].children.first()?;
        let entry = reader.callee(callee)?;
        let detail = entry.symbol.is_some().then_some(entry.detail?)?;
        Some(completion::split_signature(&detail)?.0.to_owned())
    }

    /// The type of the value that ends at `end`.
    pub(super) fn type_ending_at(&self, file: Source, end: usize) -> Option<String> {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        let kinds = [N::Name, N::Member, N::Call, N::Index, N::Group];
        let nodes = reader.ast.nodes.iter().enumerate();
        let value = nodes.filter(|(_, node)| node.span.end == end && kinds.contains(&node.kind));
        let (id, _) = value.min_by_key(|(_, node)| node.span.start)?;
        let ty = reader.expr(id)?;
        reader.spell(ty)
    }

    /// The values of an enum in their order, each with its comment.
    pub(super) fn enum_values(&self, file: Source, name: &str) -> Vec<(String, Option<String>)> {
        let reader = Reader::new(self, file, MOST_STEPS);
        let Some((file, id)) = reader.type_declaration(name) else {
            return Vec::new();
        };
        let ast = &queries::parse(&self.db, file).ast;
        let children = ast.nodes[id]
            .children
            .iter()
            .map(|&child| &ast.nodes[child]);
        children
            .filter(|child| child.kind == N::Variant)
            .filter_map(|child| child.name)
            .filter_map(|span| {
                let name = span.text(ast.source())?.to_owned();
                Some((name, semantic::declared(&self.db, file, span).0))
            })
            .collect()
    }

    /// The variables that can still get an `on change` in the class around `byte`, its own and those of its bases.
    pub(super) fn without_a_hook(&self, file: Source, byte: usize) -> Vec<Candidate> {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        let ast = reader.ast;
        let around = |id: &NodeId| {
            let node = &ast.nodes[*id];
            node.kind == N::Class && node.span.start < byte && byte <= node.span.end
        };
        let Some(class) = (0..ast.nodes.len()).filter(around).min_by_key(|&id| ast.nodes[id].span.end - ast.nodes[id].span.start) else {
            return vec![];
        };
        let hooks = ast.nodes[class].children.iter().filter_map(|&member| ast.on_change(member));
        let have: Vec<_> = hooks.map(|name| reader.spelled(name)).collect();
        let takes = reader.operator(class) == "behaviour";
        let can_change = |entry: &Entry| match entry.symbol.as_ref().map(|symbol| symbol.kind) {
            Some(N::Var) => true,
            // What a behaviour takes is a variable of it.
            Some(N::Parameter) => takes,
            _ => false,
        };
        let members = reader.members(&Ty::This(class), byte).unwrap_or_default().into_iter();
        let open = members.filter(|entry| can_change(entry) && !have.contains(&entry.label.as_str()));
        open.map(|entry| candidate(entry).0).collect()
    }

    /// The members of what stands before the dot at `dot`, and the type that is wanted of them.
    /// `None` when nobody knows what stands there.
    pub(super) fn member_completions(
        &self,
        file: Source,
        dot: usize,
        byte: usize,
    ) -> Option<(
        Vec<(Candidate, Option<Symbol>, Option<Location>)>,
        Option<String>,
    )> {
        let mut reader = Reader::new(self, file, MOST_STEPS);
        let nodes = &reader.ast.nodes;
        let id = nodes
            .iter()
            .position(|n| n.kind == N::Member && n.operator.is_some_and(|s| s.start == dot))?;
        let member = &nodes[id];
        let of = reader.expr(*member.children.first()?)?;
        reader.steps = MOST_STEPS;
        let entries = reader.members(&of, byte)?;
        reader.steps = MOST_STEPS;
        let wanted = reader.wanted(id);
        let mut out: Vec<_> = entries.into_iter().map(candidate).collect();
        if let Some(ty) = reader.spell(of) {
            let value = reader.ast.nodes[*member.children.first()?].span;
            let ends = member.name.map_or(byte, |name| name.start).min(byte);
            for (own, edits) in self.library_of(file, plain(&ty), value, dot, ends) {
                if out.iter().all(|(known, ..)| known.label != own.label) {
                    let mut own = own;
                    own.additional_edits = edits;
                    out.push((own, None, None));
                }
            }
        }
        Some((out, wanted))
    }

    /// What a layout for `class` can name: its members and the variables of the loops around, or what the last name of `chain` has
    /// that stands in front of the dot. A loop has the names in front of its `in` and what stands behind it, if that is one
    /// name after the other. `made` is the script of the layout.
    pub(super) fn named_in_layout(&self, made: Source, class: &str, loops: &[(Vec<&str>, Vec<&str>)], chain: &[&str]) -> Vec<(Candidate, Option<Location>)> {
        let mut reader = Reader::new(self, made, MOST_STEPS);
        let mut members = |ty: &str| {
            reader.steps = MOST_STEPS;
            let mut entries = reader.of_type(ty, 0).unwrap_or_default();
            for entry in &mut entries {
                if entry.ty.is_none() {
                    entry.ty = entry.value.take().and_then(|value| reader.spell(value));
                }
            }
            entries
        };
        let mut locals: Vec<(&str, Option<String>)> = vec![];
        let mut type_of = |chain: &[&str], locals: &[(&str, Option<String>)]| -> Option<String> {
            let (first, rest) = chain.split_first()?;
            let local = locals.iter().rev().find(|(name, _)| name == first);
            let (mut ty, rest) = match local {
                Some((_, ty)) => (ty.clone()?, rest),
                None => (class.to_owned(), chain),
            };
            for name in rest {
                ty = members(&ty).into_iter().find(|entry| entry.label == *name)?.ty?;
            }
            Some(ty)
        };
        for (names, list) in loops {
            let one = type_of(list, &locals).and_then(|ty| item(&ty).map(str::to_owned));
            match names[..] {
                [one_name] => locals.push((one_name, one)),
                [at, one_name] => locals.extend([(at, Some("int".into())), (one_name, one)]),
                _ => {}
            }
        }
        let found = match chain.is_empty() {
            true => Some(class.to_owned()),
            false => type_of(chain, &locals),
        };
        let found = found.map(|ty| members(&ty)).unwrap_or_default();
        let locals = locals.into_iter().rev().filter(|_| chain.is_empty()).map(|(name, ty)| {
            let mut candidate = Candidate::new(name);
            candidate.kind = CompletionKind::Variable;
            (Candidate { detail: ty.clone(), ty, ..candidate }, None)
        });
        let found = found.into_iter().map(|entry| {
            let (candidate, symbol, definition) = candidate(entry);
            (candidate, definition.or_else(|| Some(symbol?.location(&self.db))))
        });
        locals.chain(found).collect()
    }

    /// What a namespace has where no value stands before the dot: in a type and behind `using`. `None` anywhere else.
    pub(super) fn space_completions(
        &self,
        file: Source,
        start: usize,
    ) -> Option<Vec<(Candidate, Option<Symbol>, Option<Location>)>> {
        let ast = &queries::parse(&self.db, file).ast;
        let count = ast.tokens.partition_point(|t| t.span.end <= start && t.kind != K::Eof);
        let word = |at: usize| ast.tokens[at].span.text(ast.source()).unwrap_or("");
        let from = (0..count).rfind(|&at| matches!(word(at), ";" | "}")).map_or(0, |at| at + 1);
        let using = from < count && word(from) == "using";
        let (path, listed) = if using {
            let rest: Vec<_> = (from + 1..count).map(word).collect();
            let listed = rest.iter().position(|&word| word == "{");
            (rest[..listed.unwrap_or(rest.len())].concat(), listed.is_some())
        } else {
            let mut first = count;
            while first >= from + 2 && word(first - 1) == "." && ast.tokens[first - 2].kind == K::Word {
                first -= 2;
            }
            ((first..count).map(word).collect(), false)
        };
        let path = path.trim_end_matches('.');
        if path.is_empty() && !using {
            return None;
        }
        queries::space(&self.db, file, path)?;
        let reader = Reader::new(self, file, MOST_STEPS);
        let mut found = Vec::new();
        reader.of_space(path, None, &mut found);
        let is_type = |kind| {
            use CompletionKind as C;
            matches!(kind, C::Struct | C::Class | C::Interface | C::Enum)
        };
        found.retain(|entry| match entry.kind {
            CompletionKind::Module => !listed,
            kind => listed || !using && is_type(kind),
        });
        Some(found.into_iter().map(candidate).collect())
    }

    /// What the library does with a value of this type. It is written `core.text.upper(name)`, so choosing it behind
    /// `name.` puts the value into the brackets.
    fn library_of(
        &self,
        file: Source,
        ty: &str,
        value: Span,
        dot: usize,
        word: usize,
    ) -> Vec<(Candidate, Vec<(Range, String)>)> {
        let head = ty.split('<').next().unwrap_or(ty);
        let path = file.path(&self.db);
        let place = |byte: usize| self.position(path, byte).ok();
        let (Some(start), Some(from), Some(to)) = (place(value.start), place(dot), place(word)) else {
            return Vec::new();
        };
        let modules = ["core.text.", "core.list.", "core.map."];
        let found = std_library::bindings().iter().filter_map(|binding| {
            let module = modules.iter().find(|module| binding.name.starts_with(**module))?;
            let (_, first) = binding.params.first()?;
            let takes = first == head || first == "float" && matches!(head, "int" | "f32");
            let label = binding.name.strip_prefix(module)?;
            if !takes || label.contains('$') {
                return None;
            }
            let more = &binding.params[1..];
            let written = more.iter().map(|(name, ty)| format!("{name}: {ty}"));
            let mut own = Candidate::new(label);
            own.kind = CompletionKind::Function;
            own.ty = Some(binding.result.clone());
            own.detail = Some(signature(
                &format!("({})", written.collect::<Vec<_>>().join(", ")),
                &binding.result,
            ));
            let doc = binding.doc.as_deref().unwrap_or_default();
            own.documentation = Some(format!("{doc}\n\nIt is written `{}(…)`.", binding.name));
            let needed = more.iter().filter(|(_, ty)| !ty.ends_with('?')).enumerate();
            let given = needed.map(|(at, (name, _))| format!(", ${{{}:{name}}}", at + 1));
            own.insert_text = Some(format!("{})$0", given.collect::<String>()));
            own.snippet = true;
            let edits = vec![
                (Range { start, end: start }, format!("{}(", binding.name)),
                (Range { start: from, end: to }, String::new()),
            ];
            Some((own, edits))
        });
        found.collect()
    }

    /// A name the engine puts into a script, with everything below it.
    fn world_root(&self, path: &str, byte: usize, name: &str) -> Option<world::Member> {
        let found = (name != "world" || self.is_3d())
            .then(|| self.world_namespace(path, byte, name))
            .flatten();
        found
            .filter(|member| !member.children().is_empty())
            .or_else(|| {
                // The host of a 2D project has fewer of them, and the table leaves out what they can do.
                if self.is_3d() || schema::is_host_name(name) {
                    return None;
                }
                let members = match name {
                    "input" | "world" => D2.root(name)?.members,
                    "pipeline" => D2.component("RenderPipeline2D")?.members,
                    _ => return None,
                };
                Some(world::Member::of_engine(members.iter()))
            })
    }
}
