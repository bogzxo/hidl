//! Goes through the scripts of a scene with the entities they are about in place of all other values.
//!
//! Every behaviour is gone through once for each entity it is on, from its hooks into the functions it calls. A value here is a
//! set of entities and components, so `nodes.Lamp` is one of them and `world.query(lamp)` several. What a field holds is kept
//! for all of them together, and all of it is gone through again until nothing new comes in.
//!
//! A movement is sure only if the script does it to this very entity whenever the game gets there. It is not if a list was
//! asked for one of its elements, if a field can hold different ones, or if a condition asks which entity it is or what the
//! scene gave it. A condition on anything else, such as a key or a time, says only when it happens.
use super::scene::Scene;
use super::{Project, Spot, What, text};
use crate::conditions;
use crate::gameplay::schema::{D2, D3, Member, rules::COLLIDERS};
use crate::narrow::leaves;
use hidl_syntax::{Ast, NodeId, NodeKind as N};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// How an entity moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Way {
    Place,
    Turn,
    Scale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Verb {
    /// A script sets this field of the entity.
    Sets(String),
    /// A script calls this.
    Calls(String),
    /// It has this component.
    Has(String),
    /// This field of the environment goes on by itself, or a script sets it.
    Day(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cause {
    pub at: Spot,
    pub verb: Verb,
}

/// The first place that moves something, and the first that only may.
#[derive(Clone, Debug, Default)]
pub(super) struct Found {
    pub sure: Option<Cause>,
    pub maybe: Option<Cause>,
}

impl Found {
    fn add(&mut self, cause: Cause, is_sure: bool) {
        let place = if is_sure { &mut self.sure } else { &mut self.maybe };
        if place.as_ref().is_none_or(|known| cause.at.is_before(known.at)) {
            *place = Some(cause);
        }
    }
}

#[derive(Default)]
pub(super) struct Motions {
    pub of: BTreeMap<(usize, Way), Found>,
    /// What moves the sun by the time of the day.
    pub day: Found,
    /// Whether there was more than [`MOST_STEPS`] to go through.
    pub gave_up: bool,
}

/// A project that needs more is one where a scene has thousands of scripts with thousands of entities each. It ends within
/// about a second.
const MOST_STEPS: usize = 4_000_000;
/// The functions that can be in each other. A function that calls itself is gone through once.
const DEEPEST: usize = 24;
/// How often all of it is gone through at most, until every field holds what it can.
const MOST_ROUNDS: usize = 8;

/// The fields of an entity and of its `transform` that move it.
fn ways(field: &str) -> &'static [Way] {
    match field {
        "position" | "world_position" => &[Way::Place],
        "rotation" | "orientation" => &[Way::Turn],
        "scale" => &[Way::Scale],
        "transform" | "pose" => &[Way::Place, Way::Turn, Way::Scale],
        _ => &[],
    }
}

const PLACE: &[Way] = &[Way::Place];
const TURN: &[Way] = &[Way::Turn];
const BOTH: &[Way] = &[Way::Place, Way::Turn];

/// The components that move their entity when a script sets a field or calls a function of theirs.
const MOVERS: &[(&str, &str, &[Way])] = &[
    ("CharacterBody3D", "velocity", PLACE),
    ("CharacterBody2D", "velocity", PLACE),
    ("RigidBody3D", "kind", BOTH),
    ("RigidBody2D", "kind", BOTH),
    ("NavMeshAgent3D", "move_to", BOTH),
    ("NavMeshAgent3D", "follow", BOTH),
    ("Locomotion3D", "walk_to", BOTH),
    ("Locomotion3D", "run_to", BOTH),
    ("Locomotion3D", "turn_to", TURN),
    ("Locomotion3D", "face", TURN),
    ("Camera3D", "look_at", TURN),
];

/// The components that move their entity by themselves, and whether that is sure.
const BY_THEMSELVES: &[(&str, bool)] = &[
    ("RigidBody3D", true),
    ("RigidBody2D", true),
    ("BoneAttachment3D", true),
    ("CharacterBody3D", false),
    ("CharacterBody2D", false),
    ("NavMeshAgent3D", false),
    ("Locomotion3D", false),
];

/// The components that move the bones of a model.
const ANIMATED: [&str; 3] = ["Animator3D", "Ragdoll3D", "Locomotion3D"];

/// The fields of the environment that move its sun.
pub(super) const DAY: [&str; 2] = ["time_of_day", "day_length"];

/// The names of the engine that hold no entity by themselves.
const ROOTS: [&str; 16] = [
    "world", "prefabs", "scenes", "layers", "tags", "actions", "input", "cutscene", "physics2d", "physics3d", "environment", "environments",
    "materials", "garments", "weather", "water3d",
];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Thing {
    Entity(usize),
    /// The `transform` or the `pose` of an entity.
    Pose(usize),
    /// A component or a behaviour by its name on the entity.
    Part(usize, Rc<str>),
    /// What tells of a contact or of what a ray hit.
    Touched,
    Function(usize, NodeId),
}

/// What a value depends on. The later ones win where two come together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    /// It is written there.
    #[default]
    Script,
    /// The scene can give each entity another one.
    Scene,
    /// It changes while the game runs.
    Play,
    /// It belongs to one of several entities.
    Each,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Value {
    things: Rc<BTreeSet<Thing>>,
    is_list: bool,
    /// Whether only some of them are meant.
    is_loose: bool,
    origin: Origin,
}

impl Value {
    fn one(thing: Thing) -> Self {
        Self { things: Rc::new([thing].into()), origin: Origin::Play, ..Self::default() }
    }

    fn many(things: impl IntoIterator<Item = Thing>) -> Self {
        Self { things: Rc::new(things.into_iter().collect()), is_list: true, origin: Origin::Play, ..Self::default() }
    }

    fn of(origin: Origin) -> Self {
        Self { origin, ..Self::default() }
    }

    /// The same without the entities, for what is only worked out from them.
    fn only_from(&self) -> Self {
        let is_each = !self.is_list && self.things.len() > 1;
        Self::of(if is_each { Origin::Each } else { self.origin })
    }

    fn loose(mut self) -> Self {
        self.is_loose |= !self.things.is_empty();
        self
    }

    /// Either of the two.
    fn or(self, other: Self) -> Self {
        let origin = self.origin.max(other.origin);
        let mut result = match (self.things.is_empty(), other.things.is_empty()) {
            (_, true) => Self { is_list: self.is_list || other.is_list, ..self },
            (true, false) => Self { is_list: self.is_list || other.is_list, ..other },
            (false, false) => {
                let is_list = self.is_list || other.is_list;
                let is_same = self.things == other.things;
                let things = if is_same { self.things } else { Rc::new(self.things.union(&other.things).cloned().collect()) };
                Self { things, is_list, is_loose: self.is_loose || other.is_loose || !is_same && !is_list, origin }
            }
        };
        result.origin = origin;
        result
    }

    /// One of the list, or in a `for` each of them in turn.
    fn item(mut self, is_each: bool) -> Self {
        self.is_list = false;
        self.is_loose |= !is_each && self.things.len() > 1;
        self
    }
}

/// What a condition says of the statements behind it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    Never,
    /// At some time in the game, or always.
    Surely,
    /// Perhaps not for this entity.
    Maybe,
}

/// A function that is gone through.
struct Frame<'a> {
    file: usize,
    ast: &'a Ast,
    this: Value,
    me: Option<usize>,
    /// The part of `me` that this is the script of.
    part: Option<Rc<str>>,
    locals: Vec<(&'a str, Value)>,
    result: Value,
}

/// A function with everything that makes a difference in it.
type Key = (usize, NodeId, Value, Option<usize>, Vec<Value>, bool);
type Things = Rc<BTreeSet<Thing>>;
/// So many entities or more are worth it to keep what was found for them.
const MANY: usize = 8;

struct Run<'a> {
    project: &'a Project<'a>,
    scene: &'a Scene,
    motions: Motions,
    /// The behaviours, components, classes and structs by name.
    classes: BTreeMap<&'a str, Vec<(usize, NodeId)>>,
    /// The functions of all classes that are no behaviours, by name.
    methods: BTreeMap<&'a str, Vec<(usize, NodeId)>>,
    /// Those that `extend` adds to an entity.
    of_entities: BTreeMap<&'a str, (usize, NodeId)>,
    functions: BTreeMap<&'a str, Vec<(usize, NodeId)>>,
    /// The names of all fields that a script sets.
    sets: BTreeSet<&'a str>,
    /// What the fields hold, those of a part of an entity by that and all others by their name alone.
    fields: BTreeMap<(Option<(usize, Rc<str>)>, &'a str), Value>,
    /// What the functions get that are handed on as values.
    passed: BTreeMap<(usize, NodeId, usize), Value>,
    /// What each function gave in the round before, and in this one with whether it asked for the entity that it is on.
    results: BTreeMap<Key, (Value, bool)>,
    done: BTreeMap<Key, (Value, bool)>,
    /// The functions that didn't. They do the same for every entity, so a hundred lamps with one script are one lamp.
    shared: BTreeMap<(usize, NodeId, Vec<Value>, bool), Value>,
    asks_own: bool,
    /// The names in `fields`.
    kept: BTreeSet<&'a str>,
    /// The members of many entities at once and the movements noted for them, by the set of the entities. The set is kept
    /// beside them, so no other one gets its place in memory.
    members: BTreeMap<(*const BTreeSet<Thing>, &'a str), (Things, Things)>,
    noted: BTreeMap<(*const BTreeSet<Thing>, usize, usize, bool), Things>,
    enums: BTreeSet<&'a str>,
    /// The cases of all enums.
    cases: Vec<&'a str>,
    /// What a script can touch.
    touched: Value,
    by_tag: BTreeMap<&'a str, Value>,
    /// Whether what is gone through now may not happen to these entities.
    is_maybe: bool,
    is_new: bool,
    depth: usize,
    steps: usize,
}

pub(super) fn motions(project: &Project<'_>, scene: &Scene) -> Motions {
    let touched = scene.entities.iter().enumerate().filter(|(id, _)| COLLIDERS.iter().any(|one| scene.has(*id, one)));
    let mut run = Run {
        project,
        scene,
        motions: Motions::default(),
        classes: BTreeMap::new(),
        methods: BTreeMap::new(),
        of_entities: BTreeMap::new(),
        functions: BTreeMap::new(),
        sets: BTreeSet::new(),
        fields: BTreeMap::new(),
        passed: BTreeMap::new(),
        results: BTreeMap::new(),
        done: BTreeMap::new(),
        shared: BTreeMap::new(),
        asks_own: false,
        kept: BTreeSet::new(),
        members: BTreeMap::new(),
        noted: BTreeMap::new(),
        enums: BTreeSet::new(),
        cases: vec![],
        touched: Value { is_loose: true, ..Value::many(touched.map(|(id, _)| Thing::Entity(id))) },
        by_tag: BTreeMap::new(),
        is_maybe: false,
        is_new: true,
        depth: 0,
        steps: 0,
    };
    run.declared();
    let mut rounds = 0;
    while run.is_new && rounds < MOST_ROUNDS {
        run.is_new = false;
        run.motions.of.clear();
        run.motions.day = Found::default();
        run.results = std::mem::take(&mut run.done);
        run.shared.clear();
        run.noted.clear();
        run.by_themselves();
        run.behaviours();
        rounds += 1;
    }
    run.motions.gave_up |= run.is_new;
    run.motions
}

impl<'a> Run<'a> {
    fn declared(&mut self) {
        for (file, one) in self.project.files.iter().enumerate() {
            let What::Script(ast) = &one.what else { continue };
            let ast: &'a Ast = ast;
            for id in ast.top() {
                let node = &ast.nodes[id];
                let name = text(ast, node.name);
                match node.kind {
                    N::Function => self.functions.entry(name).or_default().push((file, id)),
                    N::Enum => drop(self.enums.insert(name)),
                    N::Class | N::Shape | N::Extend => {
                        let is_behaviour = node.operator.is_some();
                        let of = node.children.first().filter(|_| node.kind == N::Extend).map(|&ty| text(ast, Some(ast.nodes[ty].span)));
                        for member in ast.members(id).filter(|&member| ast.nodes[member].kind == N::Function) {
                            let name = text(ast, ast.nodes[member].name);
                            if of == Some("Entity") {
                                self.of_entities.insert(name, (file, member));
                            } else if !is_behaviour {
                                self.methods.entry(name).or_default().push((file, member));
                            }
                        }
                        if node.kind != N::Extend {
                            self.classes.entry(name).or_default().push((file, id));
                        }
                    }
                    _ => {}
                }
            }
            for node in &ast.nodes {
                if node.kind == N::Variant {
                    self.cases.push(text(ast, node.name));
                }
                let to = match (node.kind, &node.children[..]) {
                    (N::Assignment, [to, ..]) => *to,
                    (N::Call, [callee, first, ..]) if text(ast, Some(ast.nodes[*callee].span)) == "tween" => {
                        ast.nodes[*first].children.first().copied().unwrap_or(*first)
                    }
                    _ => continue,
                };
                self.sets.insert(text(ast, ast.nodes[to].name));
            }
        }
    }

    /// Notes that something moves the entity.
    fn moves(&mut self, id: usize, ways: &[Way], cause: &Cause, is_sure: bool) {
        for way in ways {
            self.motions.of.entry((id, *way)).or_default().add(cause.clone(), is_sure && !self.is_maybe);
        }
    }

    /// What the components of the engine do without a script.
    fn by_themselves(&mut self) {
        for (id, entity) in self.scene.entities.iter().enumerate() {
            for part in entity.parts.values() {
                let is_off = part.value("enabled") == Some("false");
                if part.kind == "Environment3D" && !entity.is_spawned {
                    let goes_on = part.value("time_of_day").is_some_and(|hours| hours != "null")
                        && part.value("day_length").and_then(|length| length.parse::<f64>().ok()).is_some_and(|length| length > 0.0);
                    if goes_on && !is_off {
                        let at = part.fields["day_length"].1;
                        self.motions.day.add(Cause { at, verb: Verb::Day("day_length".into()) }, true);
                    }
                }
                let Some((kind, is_sure)) = BY_THEMSELVES.iter().find(|(kind, _)| *kind == part.kind) else { continue };
                let is_still = match *kind {
                    "RigidBody3D" | "RigidBody2D" => part.value("kind").is_some_and(|kind| kind != "dynamic"),
                    "BoneAttachment3D" => !self.scene.way_up(id).skip(1).any(|above| ANIMATED.iter().any(|one| self.scene.has(above, one))),
                    _ => false,
                };
                if is_still || is_off && !self.sets.contains("enabled") {
                    continue;
                }
                let cause = Cause { at: part.at, verb: Verb::Has((*kind).into()) };
                self.moves(id, BOTH, &cause, *is_sure && !is_off);
            }
        }
    }

    fn behaviours(&mut self) {
        for (id, entity) in self.scene.entities.iter().enumerate() {
            for (name, part) in &entity.parts {
                let Some(&(file, class)) = self.classes.get(part.kind.as_str()).and_then(|all| all.first()) else { continue };
                let is_off = part.value("enabled") == Some("false");
                if is_off && !self.sets.contains("enabled") {
                    continue;
                }
                let Some(ast) = self.project.script(file) else { continue };
                let name: Rc<str> = name.as_str().into();
                let this = Value::one(Thing::Part(id, name.clone()));
                self.is_maybe = is_off;
                for member in ast.members(class) {
                    let node = &ast.nodes[member];
                    match node.kind {
                        N::Field | N::Let | N::Var | N::Const => {
                            let Some(&value) = node.children.last() else { continue };
                            let mut frame = self.frame(file, this.clone(), Some(id), Some(name.clone()));
                            let value = self.eval(&mut frame, value);
                            self.keep(Some((id, name.clone())), text(ast, node.name), value);
                        }
                        N::Function if !node.is_computed(ast.source()) => {
                            let of = text(ast, node.name);
                            let is_hook = text(ast, node.operator) == "on";
                            if is_hook || call_of_engine(of).is_some() {
                                self.function((file, member), this.clone(), (Some(id), Some(name.clone())), vec![]);
                            }
                        }
                        _ => {}
                    }
                }
                self.is_maybe = false;
            }
        }
    }

    fn frame(&self, file: usize, this: Value, me: Option<usize>, part: Option<Rc<str>>) -> Frame<'a> {
        let ast = self.project.script(file).expect("a function stands in a script");
        Frame { file, ast, this, me, part, locals: vec![], result: Value::default() }
    }

    /// Notes what a field can hold.
    fn keep(&mut self, of: Option<(usize, Rc<str>)>, field: &'a str, value: Value) {
        // That a script sets it says as much already.
        if value.things.is_empty() && (value.origin == Origin::Script || value.origin == Origin::Play && self.sets.contains(field)) {
            return;
        }
        self.kept.insert(field);
        let value = if self.is_maybe { value.loose() } else { value };
        let known = self.fields.entry((of, field)).or_default();
        let both = known.clone().or(value);
        if both != *known {
            *known = both;
            self.is_new = true;
        }
    }

    /// Goes through a function. `args` stand in the order of its parameters.
    fn function(&mut self, (file, id): (usize, NodeId), this: Value, (me, part): (Option<usize>, Option<Rc<str>>), args: Vec<Value>) -> Value {
        let same = (file, id, args.clone(), self.is_maybe);
        if let Some(known) = self.shared.get(&same) {
            return known.clone();
        }
        let key = (file, id, this.clone(), me, args.clone(), self.is_maybe);
        if let Some((known, asks_own)) = self.done.get(&key) {
            self.asks_own |= asks_own;
            return known.clone();
        }
        // Whoever comes back here while it is gone through gets what was known in the round before.
        let (before, _) = self.results.get(&key).cloned().unwrap_or_default();
        self.done.insert(key.clone(), (before.clone(), true));
        if self.depth == DEEPEST {
            self.motions.gave_up = true;
            self.asks_own = true;
            return before;
        }
        let asked_before = std::mem::replace(&mut self.asks_own, false);
        self.depth += 1;
        let mut frame = self.frame(file, this, me, part);
        let ast = frame.ast;
        let node = &ast.nodes[id];
        let own = ast.on_change(id).map(|name| text(ast, Some(ast.nodes[name].span)));
        let mut at = 0;
        for &child in &node.children {
            if ast.nodes[child].kind != N::Parameter {
                continue;
            }
            let name = text(ast, ast.nodes[child].name);
            let mut value = args.get(at).cloned().unwrap_or_else(|| Value::of(Origin::Play));
            if let Some(passed) = self.passed.get(&(file, id, at)) {
                value = value.or(passed.clone());
            }
            if let Some(field) = own {
                self.asks_own = true;
                value = value.or(self.field(&frame.this.clone(), field));
            } else if call_of_engine(text(ast, node.name)).and_then(|call| call.params.first()).is_some_and(|param| is_told(param.ty)) {
                value = Value::one(Thing::Touched);
            }
            frame.locals.push((name, value));
            at += 1;
        }
        let mut result = Value::default();
        if let Some(&body) = node.children.last()
            && !matches!(ast.nodes[body].kind, N::Parameter | N::Type | N::Limits | N::Rule)
        {
            result = self.eval(&mut frame, body);
        }
        self.depth -= 1;
        let result = result.or(frame.result);
        if result != before {
            self.is_new = true;
        }
        if !self.asks_own {
            self.shared.insert(same, result.clone());
        }
        self.done.insert(key, (result.clone(), self.asks_own));
        self.asks_own |= asked_before;
        result
    }

    fn eval(&mut self, f: &mut Frame<'a>, id: NodeId) -> Value {
        self.steps += 1;
        if self.steps > MOST_STEPS {
            self.motions.gave_up = true;
            return Value::default();
        }
        let ast = f.ast;
        let node = &ast.nodes[id];
        let c = &node.children[..];
        match node.kind {
            N::Name => self.name(f, id),
            N::Member => self.member(f, id),
            N::Call => self.call(f, id),
            N::Assignment => {
                if let &[to, value] = c {
                    let value = self.eval(f, value);
                    if !self.moved(f, to, None) {
                        self.assign(f, to, value);
                    }
                }
                Value::default()
            }
            N::Let | N::Var | N::Const => {
                let value = c.last().map_or_else(Value::default, |&value| self.eval(f, value));
                match node.name {
                    Some(name) => f.locals.push((text(ast, Some(name)), value)),
                    None => self.take_apart(f, c[0], &value),
                }
                Value::default()
            }
            N::Function if node.name.is_some() => {
                f.locals.push((text(ast, node.name), Value::one(Thing::Function(f.file, id))));
                self.inside(f, id);
                Value::default()
            }
            N::Lambda => {
                self.inside(f, id);
                Value::one(Thing::Function(f.file, id))
            }
            N::Block => self.block(f, c),
            N::Return => {
                let value = c.first().map_or_else(Value::default, |&value| self.eval(f, value));
                let value = if self.is_maybe { value.loose() } else { value };
                f.result = std::mem::take(&mut f.result).or(value);
                Value::default()
            }
            N::If | N::Conditional => {
                let Some((&condition, ways)) = c.split_first() else { return Value::default() };
                self.eval(f, condition);
                let mut result = Value::default();
                let before = f.locals.clone();
                let mut after: Option<Vec<(&str, Value)>> = None;
                for (at, &way) in ways.iter().enumerate() {
                    f.locals = before.clone();
                    let holds = self.holds(f, condition, at == 0);
                    result = result.or(self.under(holds, |run| run.eval(f, way)).unwrap_or_default());
                    after = Some(both(after, std::mem::take(&mut f.locals)));
                }
                // Without an `else` the way past it counts too.
                f.locals = if ways.len() == 1 { both(after, before) } else { after.unwrap_or(before) };
                result
            }
            N::While => {
                let &[condition, body] = c else { return Value::default() };
                for _ in 0..2 {
                    let before = f.locals.clone();
                    self.eval(f, condition);
                    let holds = self.holds(f, condition, true);
                    self.under(holds, |run| run.eval(f, body));
                    f.locals = both(Some(before), std::mem::take(&mut f.locals));
                }
                Value::default()
            }
            N::For => {
                let &[names, all, body] = c else { return Value::default() };
                let list = self.eval(f, all);
                // How often it happens can be up to the scene, and never is one of the answers.
                let holds = if list.things.is_empty() && list.origin == Origin::Scene { Holds::Maybe } else { Holds::Surely };
                for _ in 0..2 {
                    let before = f.locals.clone();
                    let mut one = list.clone().item(true);
                    // It is another number each time.
                    one.origin = one.origin.max(Origin::Play);
                    match ast.nodes[names].name {
                        Some(name) if ast.tokens_in(ast.nodes[names].span).iter().filter(|token| !token.kind.is_trivia()).count() == 1 => {
                            f.locals.push((text(ast, Some(name)), one));
                        }
                        _ => {
                            for token in ast.tokens_in(ast.nodes[names].span) {
                                f.locals.push((text(ast, Some(token.span)), one.clone()));
                            }
                        }
                    }
                    self.under(holds, |run| run.eval(f, body));
                    f.locals.truncate(before.len());
                    f.locals = both(Some(before), std::mem::take(&mut f.locals));
                }
                Value::default()
            }
            N::Switch => self.choice(f, c),
            N::Try => {
                let count = f.locals.len();
                let mut result = Value::default();
                for &way in c {
                    result = result.or(self.eval(f, way));
                }
                f.locals.truncate(count);
                result
            }
            N::List | N::Tuple => {
                let parts: Vec<_> = c.iter().map(|&part| self.eval(f, part)).collect();
                let list = |value: Value| Value { is_list: true, ..value };
                parts.into_iter().map(list).fold(Value { is_list: true, ..Value::default() }, Value::or)
            }
            N::Index | N::Slice => {
                let parts: Vec<_> = c.iter().map(|&part| self.eval(f, part)).collect();
                let Some(list) = parts.into_iter().next() else { return Value::default() };
                if node.kind == N::Slice { list.loose() } else { list.item(false) }
            }
            N::Unary => {
                let value = c.first().map_or_else(Value::default, |&value| self.eval(f, value));
                for &rest in c.iter().skip(1) {
                    self.eval(f, rest);
                }
                match text(ast, node.operator) {
                    "await" => Value { origin: value.origin.max(Origin::Play), ..value },
                    _ => value.only_from(),
                }
            }
            N::Binary | N::CompareChain | N::Range => {
                let parts: Vec<_> = c.iter().map(|&part| self.eval(f, part)).collect();
                self.together(text(ast, node.operator), &parts)
            }
            N::Group | N::Argument | N::Tail | N::Statement | N::Cast | N::With => {
                let mut values = c.iter().filter(|&&child| ast.nodes[child].kind != N::Type).map(|&child| self.eval(f, child));
                let first = values.next().unwrap_or_default();
                values.for_each(drop);
                first
            }
            N::Is => c.first().map_or_else(Value::default, |&value| self.eval(f, value).only_from()),
            N::Property => {
                let value = c.last().map_or_else(Value::default, |&value| self.eval(f, value));
                self.keep(None, text(ast, node.name), value);
                Value::default()
            }
            N::Literal | N::Type | N::Limits | N::Rule | N::TypeParameter | N::Annotation | N::Pattern | N::Parameter => Value::default(),
            _ => {
                let mut from = Origin::Script;
                for &child in c {
                    from = from.max(self.eval(f, child).only_from().origin);
                }
                Value::of(from)
            }
        }
    }

    /// Two values with a sign between them.
    fn together(&self, sign: &str, parts: &[Value]) -> Value {
        if sign == "??" {
            return parts.iter().cloned().fold(Value::default(), Value::or);
        }
        let from = parts.iter().map(|part| part.only_from().origin);
        if matches!(sign, "==" | "!=") && parts.iter().all(|part| !part.things.is_empty()) {
            return Value::of(Origin::Each);
        }
        // `a && b` is up to the scene if one of them is.
        let is_logic = matches!(sign, "&&" | "||");
        let each = from.clone().find(|from| *from == Origin::Each);
        let scene = from.clone().find(|from| is_logic && *from == Origin::Scene);
        Value::of(each.or(scene).or(from.max()).unwrap_or_default())
    }

    /// The body of a function that stands in another one, with the names around it.
    fn inside(&mut self, f: &mut Frame<'a>, id: NodeId) {
        let ast = f.ast;
        let node = &ast.nodes[id];
        let (count, result) = (f.locals.len(), std::mem::take(&mut f.result));
        // `it => …` has its only parameter as its name.
        let single = node.name.filter(|_| node.kind == N::Lambda);
        let parameters = node.children.iter().filter(|&&child| ast.nodes[child].kind == N::Parameter).map(|&child| ast.nodes[child].name);
        for (at, name) in single.map(Some).into_iter().chain(parameters).enumerate() {
            let value = self.passed.get(&(f.file, id, at)).cloned().unwrap_or_else(|| Value::of(Origin::Play));
            f.locals.push((text(ast, name), value));
        }
        let mut value = Value::default();
        if let Some(&body) = node.children.last() {
            value = self.eval(f, body);
        }
        let value = value.or(std::mem::replace(&mut f.result, result));
        f.locals.truncate(count);
        let key = (f.file, id, usize::MAX);
        self.pass(key, value);
    }

    /// Notes what a function gets that is handed on as a value. Behind its last parameter stands what it gives back.
    fn pass(&mut self, key: (usize, NodeId, usize), value: Value) {
        if value.things.is_empty() {
            return;
        }
        let known = self.passed.entry(key).or_default();
        let both = known.clone().or(value);
        if both != *known {
            *known = both;
            self.is_new = true;
        }
    }

    fn block(&mut self, f: &mut Frame<'a>, statements: &[NodeId]) -> Value {
        let ast = f.ast;
        let (count, was_maybe) = (f.locals.len(), self.is_maybe);
        let mut result = Value::default();
        for &statement in statements {
            let node = &ast.nodes[statement];
            result = self.eval(f, statement);
            if node.kind != N::Tail {
                result = Value::default();
            }
            if leaves(ast, statement) {
                break;
            }
            // Behind an `if` that leaves, its condition didn't hold.
            if node.kind == N::If && ast.remembers(statement).is_none() && node.children.len() == 2 && leaves(ast, node.children[1]) {
                match self.holds(f, node.children[0], false) {
                    Holds::Never => break,
                    Holds::Maybe => self.is_maybe = true,
                    Holds::Surely => {}
                }
            }
        }
        self.is_maybe = was_maybe;
        f.locals.truncate(count);
        result
    }

    /// From here on nothing is sure if `is_maybe` is so. Gives what was so before, to go back to.
    fn now_maybe(&mut self, is_maybe: bool) -> bool {
        let before = self.is_maybe;
        self.is_maybe |= is_maybe;
        before
    }

    /// Goes through what stands behind a condition.
    fn under<T>(&mut self, holds: Holds, go: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if holds == Holds::Never {
            return None;
        }
        let was_maybe = self.now_maybe(holds == Holds::Maybe);
        let result = go(self);
        self.is_maybe = was_maybe;
        Some(result)
    }

    /// Whether the condition comes out as `truth`.
    fn holds(&mut self, f: &mut Frame<'a>, condition: NodeId, truth: bool) -> Holds {
        let ast = f.ast;
        let node = &ast.nodes[condition];
        let sign = text(ast, node.operator);
        match (node.kind, &node.children[..]) {
            (N::Group, &[inner]) => return self.holds(f, inner, truth),
            (N::Unary, &[inner]) if sign == "!" => return self.holds(f, inner, !truth),
            (N::Binary, &[one, other]) if matches!(sign, "&&" | "||") => {
                let two = [self.holds(f, one, truth), self.holds(f, other, truth)];
                // Both have to be so, or one of them is enough.
                let first = if (sign == "&&") == truth { [Holds::Never, Holds::Maybe] } else { [Holds::Surely, Holds::Maybe] };
                return first.into_iter().find(|one| two.contains(one)).unwrap_or(two[0]);
            }
            _ => {}
        }
        match self.eval(f, condition).only_from().origin {
            Origin::Play => Holds::Surely,
            Origin::Each => Holds::Maybe,
            Origin::Script | Origin::Scene => {
                let written = bare(text(ast, Some(node.span)));
                self.asks_own = true;
                let value = |name: &str| {
                    let value = self.given(f, name)?;
                    let is_case = self.cases.contains(&value.trim_matches('"').rsplit('.').next().unwrap_or(""));
                    Some((value, is_case.then_some(&self.cases[..])))
                };
                match conditions::holds(&written, &value).or(written.trim().parse().ok()) {
                    Some(so) if so == truth => Holds::Surely,
                    Some(_) => Holds::Never,
                    None => Holds::Maybe,
                }
            }
        }
    }

    /// What a parameter of the behaviour is on this entity, if no script changes it.
    fn given(&self, f: &Frame<'a>, name: &str) -> Option<&'a str> {
        let entity = &self.scene.entities[f.me?];
        let part = entity.parts.get(&**f.part.as_ref()?)?;
        let (file, class) = *self.classes.get(part.kind.as_str())?.first()?;
        let ast = self.project.script(file)?;
        // What is spawned gets them from the script, and so can the behaviour of a scene.
        let is_for_scene = ast.nodes[class].children.iter().any(|&child| {
            ast.nodes[child].kind == N::Reference && text(ast, Some(ast.nodes[child].span)).contains("scenes.")
        });
        if entity.is_spawned || is_for_scene || self.sets.contains(name) {
            return None;
        }
        let own = ast.nodes[class].children.iter().map(|&child| &ast.nodes[child]);
        let own = own.filter(|node| matches!(node.kind, N::Parameter | N::Let)).find(|node| text(ast, node.name) == name)?;
        let default = own.children.last().map(|&value| &ast.nodes[value]).filter(|value| matches!(value.kind, N::Literal | N::Name | N::Unary));
        part.value(name).or_else(|| default.map(|value| text(ast, Some(value.span))))
    }

    /// Whether the scene gives this field of the behaviour its value for good.
    fn is_given(&self, f: &Frame<'a>, name: &str) -> bool {
        let part = f.me.zip(f.part.as_ref()).and_then(|(me, part)| self.scene.entities[me].parts.get(&**part));
        let class = part.and_then(|part| self.classes.get(part.kind.as_str())).and_then(|all| all.first());
        class.is_some_and(|&(file, class)| {
            let is_it = |ast: &Ast| {
                let own = ast.nodes[class].children.iter().map(|&child| &ast.nodes[child]);
                own.filter(|node| node.kind == N::Parameter).any(|node| text(ast, node.name) == name)
            };
            !self.sets.contains(name) && self.project.script(file).is_some_and(is_it)
        })
    }

    fn choice(&mut self, f: &mut Frame<'a>, c: &[NodeId]) -> Value {
        let ast = f.ast;
        let Some((&asked, arms)) = c.split_first() else { return Value::default() };
        let value = self.eval(f, asked);
        let from = value.only_from().origin;
        let known = match from {
            Origin::Script | Origin::Scene => self.given(f, text(ast, Some(ast.nodes[asked].span)).trim_start_matches("this.")),
            _ => None,
        };
        let is = |pattern: NodeId, word: &str| text(ast, Some(ast.nodes[pattern].span)).rsplit('.').next() == Some(word);
        let fits = |arm: &hidl_syntax::Arm<'_>| {
            let word = known.unwrap_or("").rsplit('.').next().unwrap_or("");
            arm.guard.is_none() && arm.patterns.iter().any(|&pattern| is(pattern, word))
        };
        let is_met = known.is_some() && arms.iter().filter_map(|&arm| ast.arm(arm)).any(|arm| fits(&arm));
        let before = f.locals.clone();
        let mut after: Option<Vec<(&str, Value)>> = None;
        let mut result = Value::default();
        for arm in arms.iter().filter_map(|&arm| ast.arm(arm)) {
            f.locals = before.clone();
            for &pattern in arm.patterns {
                for &name in ast.nodes[pattern].children.iter().skip(1) {
                    f.locals.push((text(ast, ast.nodes[name].name), value.clone().item(false).loose()));
                }
            }
            let is_rest = !is_met && arm.patterns.iter().any(|&pattern| is(pattern, "_"));
            let holds = match (known, from) {
                (Some(_), _) if is_rest || fits(&arm) => Holds::Surely,
                (Some(_), _) => Holds::Never,
                (None, Origin::Play) => Holds::Surely,
                _ => Holds::Maybe,
            };
            if let Some(guard) = arm.guard {
                self.eval(f, guard);
            }
            let holds = match arm.guard.map(|guard| self.holds(f, guard, true)) {
                Some(Holds::Never) => Holds::Never,
                Some(Holds::Maybe) if holds != Holds::Never => Holds::Maybe,
                _ => holds,
            };
            result = result.or(self.under(holds, |run| run.eval(f, arm.result)).unwrap_or_default());
            f.locals.truncate(before.len());
            after = Some(both(after, std::mem::take(&mut f.locals)));
        }
        f.locals = after.unwrap_or(before);
        result
    }

    /// `let (a, b) = pair;`
    fn take_apart(&mut self, f: &mut Frame<'a>, pattern: NodeId, value: &Value) {
        let node = &f.ast.nodes[pattern];
        if node.kind == N::Name {
            f.locals.push((text(f.ast, node.name), value.clone().item(false)));
        }
        for &child in &node.children {
            self.take_apart(f, child, value);
        }
    }

    fn name(&mut self, f: &mut Frame<'a>, id: NodeId) -> Value {
        let name = text(f.ast, f.ast.nodes[id].name.or(Some(f.ast.nodes[id].span)));
        if let Some((_, value)) = f.locals.iter().rev().find(|(own, _)| *own == name) {
            let is_set = value.origin == Origin::Script && self.sets.contains(name);
            return Value { origin: if is_set { Origin::Play } else { value.origin }, ..value.clone() };
        }
        let is_own = matches!(name, "this" | "me") || self.kept.contains(name) || self.sets.contains(name) || self.is_given(f, name);
        self.asks_own |= is_own;
        match name {
            "this" => return f.this.clone(),
            "me" => return f.me.map_or_else(Value::default, |me| Value::one(Thing::Entity(me))),
            _ => {}
        }
        // Whoever gets it calls it.
        if let Some(function) = self.top(f.file, name) {
            self.function(function, Value::default(), (None, None), vec![]);
            return Value::one(Thing::Function(function.0, function.1));
        }
        let known = self.field(&f.this, name);
        let origin = match name {
            _ if self.sets.contains(name) => Origin::Play,
            _ if self.is_given(f, name) => Origin::Scene,
            _ => known.origin,
        };
        Value { origin: known.origin.max(origin), ..known }
    }

    /// The function `name` at the top of a file, that of this file before those of others.
    fn top(&self, file: usize, name: &str) -> Option<(usize, NodeId)> {
        let all = self.functions.get(name)?;
        all.iter().find(|one| one.0 == file).or(all.first()).copied()
    }

    /// The name of the engine that stands in front of a point, unless the script has a variable of that name.
    fn root(f: &Frame<'a>, id: NodeId) -> Option<&'a str> {
        let node = &f.ast.nodes[id];
        let name = text(f.ast, node.name);
        let is_own = f.locals.iter().any(|(own, _)| *own == name);
        (node.kind == N::Name && !is_own).then_some(name)
    }

    /// What the field of `of` can hold.
    fn field(&self, of: &Value, name: &'a str) -> Value {
        let parts = of.things.iter().filter_map(|thing| match thing {
            Thing::Part(id, part) => Some(Some((*id, part.clone()))),
            _ => None,
        });
        if !self.kept.contains(name) {
            return Value::default();
        }
        let values = parts.chain([None]).filter_map(|of| self.fields.get(&(of, name)));
        values.fold(Value::default(), |all, value| all.or(value.clone()))
    }

    fn member(&mut self, f: &mut Frame<'a>, id: NodeId) -> Value {
        let node = &f.ast.nodes[id];
        let (&of, name) = (&node.children[0], text(f.ast, node.name));
        match Self::root(f, of) {
            Some("scene") => {
                return self.scene.top.get(name).map_or_else(Value::default, |&id| Value::one(Thing::Entity(id)));
            }
            Some("nodes") => {
                self.asks_own = true;
                let below = f.me.and_then(|me| self.scene.below(me, name));
                return below.map_or_else(Value::default, |id| Value::one(Thing::Entity(id)));
            }
            Some(root) if ROOTS.contains(&root) => return Value::of(Origin::Play),
            Some(root) if self.enums.contains(root) && self.cases.contains(&name) => return Value::default(),
            _ => {}
        }
        let value = self.eval(f, of);
        if value.things.is_empty() {
            let own = self.fields.get(&(None, name)).cloned().unwrap_or_default();
            return Value { origin: own.origin.max(value.origin).max(Origin::Play), ..own };
        }
        let mut found = Value::default();
        let is_many = value.things.len() >= MANY && value.things.iter().all(|thing| matches!(thing, Thing::Entity(_)));
        let many = (Rc::as_ptr(&value.things), name);
        let known = self.members.get(&many).filter(|_| is_many).map(|(_, known)| known.clone());
        let is_of_engine = D3.root("me").is_some_and(|me| me.members.iter().any(|member| member.name == name));
        let mut things = BTreeSet::new();
        for thing in value.things.iter().filter(|_| known.is_none()) {
            self.steps += 1;
            match thing {
                Thing::Entity(id) if matches!(name, "transform" | "pose") => {
                    things.insert(Thing::Pose(*id));
                }
                Thing::Entity(id) => {
                    let entity = &self.scene.entities[*id];
                    if is_of_engine {
                        continue;
                    }
                    if entity.parts.contains_key(name) {
                        things.insert(Thing::Part(*id, name.into()));
                    } else if let Some(&child) = entity.children.get(name) {
                        things.insert(Thing::Entity(child));
                    }
                }
                Thing::Part(id, _) if name == "entity" => {
                    things.insert(Thing::Entity(*id));
                }
                Thing::Part(id, part) => {
                    if let Some(function) = self.method(*id, part, name) {
                        let of = Value::one(thing.clone());
                        let is_maybe = self.now_maybe(value.is_loose);
                        let given = self.function(function, of, (Some(*id), Some(part.clone())), vec![]);
                        self.is_maybe = is_maybe;
                        found = found.or(given);
                    }
                }
                Thing::Touched if matches!(name, "entity" | "source") => found = found.or(self.touched.clone().item(false)),
                Thing::Touched | Thing::Pose(_) | Thing::Function(..) => {}
            }
        }
        let things = known.unwrap_or_else(|| Rc::new(things));
        if is_many {
            self.members.insert(many, (value.things.clone(), things.clone()));
        }
        found = found.or(self.field(&value, name));
        let is_own = value == f.this;
        let from = match name {
            _ if value.only_from().origin == Origin::Each => Origin::Each,
            "name" | "tags" | "id" if value.things.iter().any(|thing| matches!(thing, Thing::Entity(_))) => Origin::Scene,
            _ if is_own && self.is_given(f, name) => Origin::Scene,
            _ if is_own && !self.sets.contains(name) => found.origin,
            _ => found.origin.max(Origin::Play),
        };
        if things.is_empty() {
            let is_loose = found.is_loose || value.is_loose && !found.things.is_empty();
            return Value { origin: from, is_loose, ..found };
        }
        Value { things, is_list: value.is_list, is_loose: value.is_loose, origin: from }
    }

    /// The function `name` of a behaviour or component on an entity.
    fn method(&self, id: usize, part: &str, name: &str) -> Option<(usize, NodeId)> {
        let kind = &self.scene.entities[id].parts.get(part)?.kind;
        let &(file, class) = self.classes.get(kind.as_str())?.first()?;
        let ast = self.project.script(file)?;
        let is_it = |&member: &NodeId| ast.nodes[member].kind == N::Function && text(ast, ast.nodes[member].name) == name;
        ast.members(class).find(is_it).map(|member| (file, member))
    }

    /// Notes a movement if `target` is a field that moves an entity. `call` is what does it if that isn't a `=`.
    fn moved(&mut self, f: &mut Frame<'a>, target: NodeId, call: Option<&str>) -> bool {
        let (ast, mut at) = (f.ast, target);
        let spot = Spot { file: f.file, span: ast.nodes[target].span };
        loop {
            let node = &ast.nodes[at];
            let Some(&of) = node.children.first() else { return false };
            if node.kind == N::Member {
                let name = text(ast, node.name);
                if Self::root(f, of) == Some("environment") {
                    if DAY.contains(&name) {
                        self.motions.day.add(Cause { at: spot, verb: Verb::Day(name.into()) }, !self.is_maybe);
                    }
                    return true;
                }
                // Most fields move nothing.
                if ways(name).is_empty() && !DAY.contains(&name) && !MOVERS.iter().any(|(_, mover, _)| *mover == name) {
                    at = of;
                    continue;
                }
                let value = self.eval(f, of);
                let is_sure = !value.is_loose && !value.is_list;
                let note = (Rc::as_ptr(&value.things), spot.file, spot.span.start, is_sure && !self.is_maybe);
                if self.noted.contains_key(&note) {
                    return true;
                }
                let cause = Cause { at: spot, verb: call.map_or(Verb::Sets(name.into()), |call| Verb::Calls(call.into())) };
                let mut is_moved = false;
                for thing in value.things.iter() {
                    is_moved |= match thing {
                        Thing::Entity(id) | Thing::Pose(id) if !ways(name).is_empty() => {
                            self.moves(*id, ways(name), &cause, is_sure);
                            true
                        }
                        Thing::Part(id, part) => self.by_part(*id, part, name, &cause, is_sure),
                        _ => false,
                    };
                }
                if is_moved {
                    if value.things.len() >= MANY {
                        self.noted.insert(note, value.things);
                    }
                    return true;
                }
            } else if node.kind != N::Index {
                return false;
            }
            at = of;
        }
    }

    /// Notes a movement if it is one to set the field `name` of a component, or to call the function.
    fn by_part(&mut self, id: usize, part: &str, name: &str, cause: &Cause, is_sure: bool) -> bool {
        let Some(kind) = self.scene.entities[id].parts.get(part).map(|part| part.kind.as_str()) else { return false };
        if kind == "Environment3D" && DAY.contains(&name) {
            self.motions.day.add(Cause { verb: Verb::Day(name.into()), ..cause.clone() }, is_sure && !self.is_maybe);
            return true;
        }
        let mover = MOVERS.iter().find(|(of, field, _)| *of == kind && *field == name);
        if let Some((_, _, ways)) = mover {
            self.moves(id, ways, cause, is_sure);
        }
        mover.is_some()
    }

    /// Gives a variable or a field another value.
    fn assign(&mut self, f: &mut Frame<'a>, to: NodeId, value: Value) {
        let ast = f.ast;
        let node = &ast.nodes[to];
        match node.kind {
            N::Name => {
                let name = text(ast, node.name);
                match f.locals.iter_mut().rev().find(|(own, _)| *own == name) {
                    Some((_, known)) => *known = value,
                    None => self.keep(None, name, value),
                }
            }
            N::Member => {
                let name = text(ast, node.name);
                let of = self.eval(f, node.children[0]);
                let parts = of.things.iter().filter_map(|thing| match thing {
                    Thing::Part(id, part) => Some((*id, part.clone())),
                    _ => None,
                });
                let parts = parts.collect::<Vec<_>>();
                if parts.is_empty() {
                    self.keep(None, name, value);
                    return;
                }
                for part in parts {
                    self.keep(Some(part), name, if of.is_loose { value.clone().loose() } else { value.clone() });
                }
            }
            N::Index => self.add_to(f, node.children[0], value),
            _ => {}
        }
    }

    /// Puts a value into the list that stands there.
    fn add_to(&mut self, f: &mut Frame<'a>, list: NodeId, value: Value) {
        let known = self.eval(f, list);
        self.assign(f, list, Value { is_list: true, ..known }.or(Value { is_list: true, ..value }));
    }

    fn call(&mut self, f: &mut Frame<'a>, id: NodeId) -> Value {
        let ast = f.ast;
        let Some((&callee, given)) = ast.nodes[id].children.split_first() else { return Value::default() };
        let given: Vec<_> = given.iter().copied().filter(|&arg| ast.nodes[arg].kind == N::Argument).collect();
        let inner = |arg: NodeId| ast.nodes[arg].children.first().copied().unwrap_or(arg);
        let args: Vec<_> = given.iter().map(|&arg| (text(ast, ast.nodes[arg].name), self.eval(f, arg))).collect();
        let node = &ast.nodes[callee];
        let name = text(ast, node.name);
        let from = args.iter().map(|(_, value)| value.only_from().origin).max().unwrap_or_default();
        if node.kind == N::Name {
            if let Some((_, own)) = f.locals.iter().rev().find(|(own, _)| *own == name) {
                let own = own.clone();
                return self.handed(&own, &args.into_iter().map(|(_, value)| value).collect::<Vec<_>>());
            }
            if name == "load" {
                return Value::of(Origin::Play);
            }
            if name == "tween" {
                if let Some(&target) = given.first()
                    && !self.moved(f, inner(target), Some("tween"))
                {
                    let to = args.get(1).map(|(_, value)| value.clone()).unwrap_or_default();
                    self.assign(f, inner(target), Value::of(to.origin.max(Origin::Play)));
                }
                return Value::of(Origin::Play);
            }
            // A function of the class can stand there without its `this.`.
            let own = f.me.zip(f.part.clone()).and_then(|(me, part)| Some((self.method(me, &part, name)?, me, part)));
            if let Some((function, me, part)) = own {
                return self.with_args(function, f.this.clone(), (Some(me), Some(part)), &args);
            }
            return match self.top(f.file, name) {
                Some(function) => self.with_args(function, Value::default(), (None, None), &args),
                // A function of the library works something out of what it gets.
                None if args.is_empty() => Value::of(Origin::Play),
                None => args.iter().fold(Value::default(), |all, (_, value)| all.or(value.clone())).only_from(),
            };
        }
        if node.kind != N::Member {
            let own = self.eval(f, callee);
            return self.handed(&own, &args.into_iter().map(|(_, value)| value).collect::<Vec<_>>());
        }
        let of = node.children[0];
        match (Self::root(f, of), name) {
            (Some("world"), "query") => {
                let tag = given.first().map_or("", |&tag| text(ast, Some(ast.nodes[inner(tag)].span)));
                return self.tagged(tag.rsplit('.').next().unwrap_or(""));
            }
            (Some("world"), "all") => {
                let kind = given.first().map_or("", |&kind| text(ast, Some(ast.nodes[inner(kind)].span)));
                let kind = kind.rsplit('.').next().unwrap_or("");
                let all = self.scene.entities.iter().enumerate().flat_map(|(id, entity)| {
                    let parts = entity.parts.iter().filter(|(_, part)| part.kind == kind);
                    parts.map(move |(name, _)| Thing::Part(id, name.as_str().into()))
                });
                return Value::many(all);
            }
            (Some("physics3d" | "physics2d"), "overlap") => return self.touched.clone(),
            (Some("physics3d" | "physics2d"), _) => return Value::one(Thing::Touched),
            (Some("environment"), "blend_to") => {
                // A storm without an hour of its own leaves the sun where it is.
                let preset = given.first().map(|&preset| text(ast, Some(ast.nodes[inner(preset)].span)));
                let hour = preset.and_then(|preset| preset.strip_prefix("environments.")).and_then(|name| self.project.hour_of(name));
                let (field, is_sure) = match hour {
                    Some(None) => return Value::of(Origin::Play),
                    Some(Some(field)) => (field, !self.is_maybe),
                    None => (DAY[0], false),
                };
                let at = Spot { file: f.file, span: node.span };
                self.motions.day.add(Cause { at, verb: Verb::Day(field.into()) }, is_sure);
                return Value::of(Origin::Play);
            }
            (Some(root), _) if ROOTS.contains(&root) || matches!(root, "random" | "time" | "core") => return Value::of(Origin::Play),
            _ => {}
        }
        let value = self.eval(f, of);
        self.steps += value.things.len();
        let (mut result, mut is_known) = (Value::of(Origin::Play), false);
        let was_maybe = self.now_maybe(value.is_loose);
        for thing in value.things.iter() {
            match thing {
                Thing::Part(id, part) => {
                    let at = Spot { file: f.file, span: node.span };
                    let cause = Cause { at, verb: Verb::Calls(name.into()) };
                    if name == "look_at" && args.is_empty() {
                        is_known = true;
                    } else if self.by_part(*id, part, name, &cause, true) {
                        is_known = true;
                    } else if let Some(function) = self.method(*id, part, name) {
                        let of = Value::one(thing.clone());
                        result = result.or(self.with_args(function, of, (Some(*id), Some(part.clone())), &args));
                        is_known = true;
                    } else {
                        // One of the engine's.
                        is_known |= D3.component(&self.scene.entities[*id].parts[part.as_ref()].kind).is_some();
                    }
                }
                Thing::Entity(_) if !value.is_list => {
                    if let Some(&function) = self.of_entities.get(name) {
                        result = result.or(self.with_args(function, Value::one(thing.clone()), (None, None), &args));
                        is_known = true;
                    }
                }
                _ => {}
            }
        }
        self.is_maybe = was_maybe;
        if is_known {
            return result;
        }
        if matches!(name, "push" | "insert" | "add" | "set") {
            let all = args.iter().fold(Value::default(), |all, (_, value)| all.or(Value { is_list: true, ..value.clone() }));
            if !all.things.is_empty() {
                self.add_to(f, of, all);
            }
            return Value::of(Origin::Play);
        }
        // Functions of objects, and those of another file with its name in front.
        if value.things.is_empty() {
            let own = self.methods.get(name).cloned().unwrap_or_default();
            let all = if own.is_empty() { self.top(f.file, name).into_iter().collect() } else { own };
            let was_maybe = self.now_maybe(all.len() > 1);
            for &function in &all {
                result = result.or(self.with_args(function, Value::default(), (f.me, None), &args));
            }
            self.is_maybe = was_maybe;
            if !all.is_empty() {
                return result;
            }
        }
        // Anything else, such as `filter` of a list. What comes out of it is something of what went in.
        for (_, arg) in &args {
            for thing in arg.things.iter() {
                if let Thing::Function(file, id) = thing {
                    self.pass((*file, *id, 0), value.clone().item(false).loose());
                }
            }
        }
        let entities = |value: &Value| value.things.iter().any(|thing| !matches!(thing, Thing::Function(..)));
        let all = args.iter().filter(|(_, value)| entities(value)).fold(value.clone(), |all, (_, value)| all.or(value.clone()));
        let from = from.max(all.only_from().origin).max(Origin::Play);
        match name {
            "length" => Value::of(Origin::Play),
            "sort_by" => all,
            "find" | "min_by" | "max_by" | "pop" | "first" | "last" | "pick" => Value { origin: from, ..all.item(false) },
            _ => Value { origin: from, ..all }.loose(),
        }
    }

    /// Calls a function with what stands in the brackets, by place and by name.
    fn with_args(&mut self, (file, id): (usize, NodeId), this: Value, on: (Option<usize>, Option<Rc<str>>), args: &[(&str, Value)]) -> Value {
        let Some(ast) = self.project.script(file) else { return Value::default() };
        let parameters = ast.nodes[id].children.iter().filter(|&&child| ast.nodes[child].kind == N::Parameter);
        let names: Vec<_> = parameters.map(|&child| text(ast, ast.nodes[child].name)).collect();
        let mut values = vec![Value::default(); names.len()];
        for (at, (name, value)) in args.iter().enumerate() {
            let place = if name.is_empty() { Some(at) } else { names.iter().position(|own| own == name) };
            if let Some(place) = place.and_then(|place| values.get_mut(place)) {
                *place = value.clone();
            }
        }
        self.function((file, id), this, on, values)
    }

    /// Calls a function that is in a variable.
    fn handed(&mut self, function: &Value, args: &[Value]) -> Value {
        let mut result = Value::of(Origin::Play);
        for thing in function.things.iter() {
            if let Thing::Function(file, id) = thing {
                for (at, value) in args.iter().enumerate() {
                    self.pass((*file, *id, at), value.clone());
                }
                result = result.or(self.passed.get(&(*file, *id, usize::MAX)).cloned().unwrap_or_default());
            }
        }
        result
    }

    fn tagged(&mut self, tag: &'a str) -> Value {
        let scene = self.scene;
        let all = || {
            let all = scene.entities.iter().enumerate().filter(|(_, entity)| entity.tags.contains(tag));
            Value::many(all.map(|(id, _)| Thing::Entity(id)))
        };
        self.by_tag.entry(tag).or_insert_with(all).clone()
    }
}

/// A condition as [`conditions`] reads it: without `this.`, and `Kind.lamp` as `lamp`.
fn bare(condition: &str) -> String {
    let is_word = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '.');
    let mut words = String::new();
    let mut rest = condition;
    while !rest.is_empty() {
        let end = rest.find(|ch| !is_word(ch)).unwrap_or(rest.len());
        let word = &rest[..end];
        let is_number = word.starts_with(|ch: char| ch.is_ascii_digit());
        words.push_str(if is_number { word } else { word.rsplit('.').next().unwrap_or(word) });
        let sign = rest[end..].chars().next();
        words.extend(sign);
        rest = &rest[end + sign.map_or(0, char::len_utf8)..];
    }
    words
}

/// The function `name` that the engine calls on a behaviour.
fn call_of_engine(name: &str) -> Option<&'static Member> {
    D3.calls.iter().chain(D2.calls).find(|call| call.name == name)
}

/// Whether a function of the engine is told something with an entity in it.
fn is_told(ty: &str) -> bool {
    let shape = D3.shape(ty).or_else(|| D2.shape(ty));
    shape.is_some_and(|members| members.iter().any(|member| member.ty.trim_end_matches('?') == "Entity"))
}

/// The variables behind two ways, of which the game goes one.
fn both<'a>(one: Option<Vec<(&'a str, Value)>>, other: Vec<(&'a str, Value)>) -> Vec<(&'a str, Value)> {
    let Some(one) = one else { return other };
    one.into_iter().zip(other).map(|((name, one), (_, other))| (name, one.or(other))).collect()
}
