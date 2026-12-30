use super::*;
use crate::gameplay::{
    Finding,
    schema::{self, D2, D3},
};
use crate::scopes::Found;
use hidl_syntax::NodeKind as N;
use std::collections::{BTreeSet, HashMap};

/// The types of the language.
pub const TYPES: &[&str] = &[
    "int", "float", "f32", "f64", "bool", "text", "list", "map", "dynamic", "vec2", "vec3", "vec4", "ivec2", "quat", "mat4",
    "duration", "frames", "angle", "length", "percent", "color", "size", "motion", "Task", "Buffer", "u8", "frozen",
];

/// What people write for one of them.
const TYPES_ELSEWHERE: &[(&str, &str)] = &[
    ("number", "float"),
    ("i64", "int"),
    ("byte", "u8"),
    ("s", "duration"),
    ("ms", "duration"),
    ("fr", "frames"),
    ("deg", "angle"),
    ("px", "length"),
    ("pt", "length"),
    ("em", "length"),
];

/// The types a script can name: those in [`TYPES`], those of the library and those of the engine, the 3D ones only in a
/// 3D project.
pub(crate) fn type_name(name: &str, is_3d: bool) -> Option<&'static str> {
    let of_engine = || D3.type_name(name).filter(|_| is_3d).or_else(|| D2.type_name(name));
    let of_library = || crate::library::made(name).map(|made| made.name);
    TYPES.iter().copied().find(|&t| t == name).or_else(of_engine).or_else(of_library)
}

// Built-in prelude values, constructors, and standard library modules.
pub(crate) const BUILTINS: &[&str] = &[
    "layer",
    "core",
    "math",
    "typeof",
    "color",
    "oklch",
    "gradient",
    "curve",
    "size",
    "motion",
    "list",
    "map",
    "text",
    "int",
    "f32",
    "f64",
    "bool",
    "number",
    "dynamic",
    "json",
    "random",
    "fs",
    "path",
    "env",
    "process",
    "time",
    "net",
    "task",
    "log",
    // Standard-library aliases (see `STD_MODULES`).
    "std",
    "print",
    "println",
    "read_line",
    "hor",
    "hidl",
    "toml",
    "csv",
    "archive",
    "compress",
    "http",
    "regex",
    "crypto",
    "ffi",
    "ui",
    "window",
    "app",
    "next_tick",
    "freeze",
    "all",
    "race",
    "Buffer",
    // Horizon 2D engine prelude constructors and math helpers.
    // Note: ambient world roots (`me`, `nodes`, `scene`, `world`, `prefabs`,
    // `layers`, `tags`, `actions`, `input`) are resolved contextually
    // in `lookup` (deferred inside behaviours so `WorldSchema::validate` and
    // semantic `worldScope` highlighting observe them).
    "vec2",
    "vec3",
    "vec4",
    "ivec2",
    "spawn",
    "destroy",
    "quit",
    "change_scene",
    "save",
    "load",
    "play_sound",
    "simulate_ahead",
    "set_fullscreen",
    "is_fullscreen",
    "tween",
    // The gameplay host imports them into the scripts that name them.
    "scenes",
    "pipeline",
    "abs",
    "sin",
    "cos",
    "tan",
    "sqrt",
    "min",
    "max",
    "clamp",
    "floor",
    "ceil",
    "round",
    "lerp",
    "move_toward",
    "atan2",
    "asin",
    "acos",
    "atan",
    "pi",
    "plural",
];

/// Rotations, matrices and the vector functions that go with them (see
/// `mir::SpatialOp`). They have the last word: whatever a script, its imports
/// or its host calls by one of these names is found first.
pub(crate) const SPATIAL: &[&str] = &[
    "quat",
    "mat4",
    "slerp",
    "nlerp",
    "rotate_vec3",
    "transform_point",
    "transform_vector",
    "transpose",
    "inverse",
    "normalize",
    "dot",
    "cross",
    "length",
    "distance",
];

// Horizon.UI layout primitives and common layout enum values available in `layout` files.
const LAYOUT_BUILTINS: &[&str] = &[
    "stack",
    "row",
    "column",
    "panel",
    "scroll",
    "label",
    "button",
    "textbox",
    "checkbox",
    "slider",
    "image",
    "horizontal",
    "vertical",
    "left",
    "right",
    "center",
    "top",
    "bottom",
];

/// What a behaviour knows because it belongs to an entity.
const OF_BEHAVIOURS: [&str; 12] =
    ["me", "nodes", "scene", "world", "prefabs", "environments", "materials", "garments", "layers", "tags", "actions", "input"];

/// What only a game that runs has, beside the names above and those of the host.
const OF_A_GAME: [&str; 11] = [
    "spawn",
    "destroy",
    "quit",
    "change_scene",
    "save",
    "load",
    "play_sound",
    "simulate_ahead",
    "set_fullscreen",
    "is_fullscreen",
    "tween",
];

/// The names of the host, and those with a `.` once more by what stands behind the last one.
pub(crate) struct Effects<'a> {
    names: &'a [&'static str],
    ends: HashMap<&'static str, Vec<&'static str>>,
    is_3d: bool,
}

impl<'a> Effects<'a> {
    pub fn new(names: &'a [&'static str]) -> Self {
        let mut ends: HashMap<_, Vec<_>> = HashMap::new();
        for name in names {
            if let Some((_, end)) = name.rsplit_once('.') {
                ends.entry(end).or_default().push(*name);
            }
        }
        Self { names, ends, is_3d: schema::is_for_3d(names) }
    }
}

/// The frames of a file whose names are looked up. Those of the other files are only there with what they declare.
/// The frames inside of the file have the numbers behind all files, as if no other file had any.
struct Frames<'a> {
    tops: &'a [Frame],
    file: usize,
    /// That of the file and then those inside of it.
    own: Vec<Frame>,
}

impl<'a> Frames<'a> {
    fn new(tops: &'a [Frame], file: usize) -> Self {
        Self { tops, file, own: vec![tops[file].clone()] }
    }

    /// Adds a frame and says its number.
    fn push(&mut self, frame: Frame) -> usize {
        self.own.push(frame);
        self.tops.len() + self.own.len() - 2
    }
}

impl std::ops::Index<usize> for Frames<'_> {
    type Output = Frame;

    fn index(&self, frame: usize) -> &Frame {
        match frame.checked_sub(self.tops.len()) {
            Some(inside) => &self.own[inside + 1],
            None if frame == self.file => &self.own[0],
            None => &self.tops[frame],
        }
    }
}

impl std::ops::IndexMut<usize> for Frames<'_> {
    fn index_mut(&mut self, frame: usize) -> &mut Frame {
        match frame.checked_sub(self.tops.len()) {
            Some(inside) => &mut self.own[inside + 1],
            None if frame == self.file => &mut self.own[0],
            None => unreachable!("a file changes no other"),
        }
    }
}

/// Whether this is an enum or a union with the case `name`.
fn has_case(file: &File<'_>, owner: &hidl_syntax::Node, name: &str) -> bool {
    let is_it = |&case: &NodeId| {
        let case = &file.ast.nodes[case];
        case.kind == N::Variant && case.name.and_then(|name| name.text(file.source)) == Some(name)
    };
    matches!(owner.kind, N::Enum | N::Union) && owner.children.iter().any(is_it)
}

/// What the names in a file mean. The frames have the numbers of [`Frames`].
pub(crate) struct Walked {
    frames: Vec<Frame>,
    references: Vec<Reference>,
    errors: Vec<Diagnostic>,
    deferred: Vec<Site>,
    scope: FileScope,
}

impl Walked {
    /// Adds it to what is known of the files before.
    pub fn join(self, out: &mut Resolution<'_>, file: usize) {
        let (files, all) = (out.files.len(), out.frames.len());
        let number = |frame: usize| if frame < files { frame } else { frame - files + all };
        let mut frames = self.frames.into_iter().map(|mut frame| {
            frame.parent = frame.parent.map(number);
            for capture in &mut frame.captures {
                capture.origin.frame = number(capture.origin.frame);
            }
            frame
        });
        out.frames[file] = frames.next().expect("the frame of the file");
        out.frames.extend(frames);
        let references = self.references.into_iter().map(|r| Reference { frame: number(r.frame), ..r });
        out.references.extend(references);
        out.errors.extend(self.errors);
        out.deferred.extend(self.deferred);
        out.file_scopes[file] = self.scope;
    }
}

pub(crate) fn resolve_files(
    out: &mut Resolution<'_>,
    mut scopes: Vec<graph::LinkedScope>,
    effects: &[&'static str],
) {
    let globals: Vec<_> = out.frames.iter().map(|f| f.slots.len()).collect();
    let mut pending = BTreeSet::new();
    for (i, frame) in out.frames.iter().enumerate() {
        for (index, b) in frame.slots.iter().enumerate() {
            if names::variable(out.files[i].ast.nodes[b.node].kind) {
                pending.insert(Slot { frame: i, index });
            }
        }
    }
    let effects = Effects::new(effects);
    for i in out.groups.iter().flatten().copied().collect::<Vec<_>>() {
        let walked = resolve_file(out, i, std::mem::take(&mut scopes[i]), &globals, &mut pending, &effects);
        walked.join(out, i);
        // Those inside of a file are of no use to the next.
        pending.split_off(&Slot { frame: out.files.len(), index: 0 });
    }
}

/// `globals` says how many slots of each file belong to its top, `pending` has the variables without a value yet.
pub(crate) fn resolve_file(
    out: &Resolution<'_>,
    i: usize,
    scope: graph::LinkedScope,
    globals: &[usize],
    pending: &mut BTreeSet<Slot>,
    effects: &Effects<'_>,
) -> Walked {
    let file = &out.files[i];
    let mut implicit = BTreeSet::new();
    for n in &file.ast.nodes {
        match n.kind {
            // Bare enum variants in scope when a field/binding targets the enum (SD22).
            N::Variant => {
                if let Some(s) = n.name.and_then(|sp| sp.text(file.source)) {
                    implicit.insert(s.to_owned());
                }
            }
            // The keys of `@preview { ... }` and the names of events.
            N::Annotation if n.name.and_then(|sp| sp.text(file.source)) == Some("preview") => {
                for &body in &n.children {
                    if file.ast.nodes[body].kind == N::Body {
                        for &prop in &file.ast.nodes[body].children {
                            if let Some(s) = file.ast.nodes[prop]
                                .name
                                .and_then(|sp| sp.text(file.source))
                            {
                                implicit.insert(s.to_owned());
                            }
                        }
                    }
                }
            }
            N::Event => {
                if let Some(s) = n.name.and_then(|sp| sp.text(file.source)) {
                    implicit.insert(s.to_owned());
                }
            }
            // `plural(n, ...)` placeholder parameter.
            N::Call => {
                if let Some(&callee) = n.children.first()
                    && file.ast.nodes[callee].span.text(file.source) == Some("plural")
                    && let Some(&first_arg) = n.children.get(1)
                    && let Some(s) = file.ast.nodes[first_arg].span.text(file.source)
                {
                    implicit.insert(s.trim().to_owned());
                }
            }
            // Standalone single-file `using Namespace.{A, B};` names.
            N::Using if scope.package.is_none() => {
                for &c in n.children.iter().skip(1) {
                    if let Some(s) = file.ast.nodes[c].span.text(file.source) {
                        implicit.insert(s.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    let mut walk = Walk {
        effects,
        files: &out.files,
        file,
        index: i,
        unseen: BTreeMap::new(),
        builds_on: false,
        current: i,
        globals,
        pending,
        frames: Frames::new(&out.frames[..out.files.len()], i),
        references: vec![],
        errors: vec![],
        deferred: vec![],
        imports: &out.imports,
        top: scope.names,
        scopes: vec![],
        invalid: &scope.invalid,
        package: scope.package.as_ref(),
        implicit,
        loops: 0,
        arguments: 0,
        receivers: 0,
        captures: BTreeMap::new(),
        jobs: vec![Job::Visit(file.ast.root)],
        rule: None,
        words: None,
        bare: BTreeSet::new(),
        layout: is_layout(file),
    };
    walk.run();
    let Walk { frames, references, mut errors, deferred, top, .. } = walk;
    crate::absent::check(&out.files, i, &mut errors);
    // Only the engine runs a behaviour.
    let game = crate::gameplay::words::is_game(&file.ast);
    // The library itself calls functions that nobody else is told of.
    if !crate::packages::written::is_ours(file) && !crate::layouts::is_made(file.source) {
        errors.extend(crate::library::mistakes(&file.ast, i, &references, game));
    }
    Walked { frames: frames.own, references, errors, deferred, scope: top }
}

enum Job {
    Visit(NodeId),
    Rules(NodeId),
    Ends(NodeId),
    Class(NodeId),
    Branch(NodeId),
    Initialize(NodeId),
    Bind(NodeId, Span),
    Loop(NodeId),
    Caught(NodeId, Span),
    EndLoop,
    EndArgument,
    EndReceiver,
    EndRule(Option<(&'static str, usize)>),
    EndScope,
    EndFunction(usize, usize),
}

struct Walk<'a, 's> {
    effects: &'a Effects<'a>,
    files: &'a [File<'s>],
    file: &'a File<'s>,
    index: usize,
    /// What the class around has or builds on and doesn't see here, and why.
    unseen: BTreeMap<String, (&'static str, Site, String)>,
    /// Whether the class around has a class that it builds on.
    builds_on: bool,
    current: usize,
    globals: &'a [usize],
    frames: Frames<'a>,
    references: Vec<Reference>,
    errors: Vec<Diagnostic>,
    deferred: Vec<Site>,
    imports: &'a [Import],
    /// What the file sees at its top, below all `scopes`.
    top: FileScope,
    scopes: Vec<Scope>,
    invalid: &'a BTreeSet<String>,
    package: Option<&'a packages::Lookups>,
    implicit: BTreeSet<String>,
    loops: usize,
    arguments: usize,
    receivers: usize,
    captures: BTreeMap<(usize, Slot), usize>,
    pending: &'a mut BTreeSet<Slot>,
    jobs: Vec<Job>,
    /// The word of the rule that is read now, and the frame of the function that it belongs to.
    rule: Option<(&'static str, usize)>,
    words: Option<BTreeMap<NodeId, crate::gameplay::words::Kind>>,
    /// The tests that have been told that they need a scene.
    bare: BTreeSet<NodeId>,
    /// Whether the file is a layout.
    layout: bool,
}

/// Whether a function says no type and has a body that nothing comes out of.
fn gives_nothing(ast: &hidl_syntax::Ast, function: NodeId) -> bool {
    fn gives(ast: &hidl_syntax::Ast, id: NodeId) -> bool {
        let node = &ast.nodes[id];
        match node.kind {
            N::Function | N::Lambda | N::Class => false,
            N::Return => !node.children.is_empty(),
            _ => node.children.iter().any(|&child| gives(ast, child)),
        }
    }
    let children = &ast.nodes[function].children;
    let Some(&body) = children.last().filter(|&&body| ast.nodes[body].kind == N::Block) else { return false };
    let has_end = ast.nodes[body].children.last().is_some_and(|&last| matches!(ast.nodes[last].kind, N::Tail | N::If | N::Switch));
    children.iter().all(|&child| ast.nodes[child].kind != N::Type) && !has_end && !gives(ast, body)
}

fn is_layout(file: &File<'_>) -> bool {
    let nodes = &file.ast.nodes;
    let headers = nodes[file.ast.root].children.iter().map(|&id| &nodes[id]);
    let mut headers = headers.filter(|node| node.kind == N::Header);
    headers.any(|node| node.span.text(file.source).is_some_and(|text| text.starts_with("layout")))
}

impl Walk<'_, '_> {
    /// The names that stand for themselves where the script has nothing by that name.
    fn words(&mut self) -> &BTreeMap<NodeId, crate::gameplay::words::Kind> {
        let file = self.file;
        self.words.get_or_insert_with(|| crate::gameplay::words::words(&file.ast))
    }

    /// Whether this is in a test in a scene, and in no class of its own there.
    fn scoped_test(&self) -> bool {
        let nodes = &self.file.ast.nodes;
        let frames = std::iter::successors(Some(self.current), |&id| self.frames[id].parent);
        let class = frames.map(|id| self.frames[id].owner).find(|&owner| nodes[owner].kind == N::Class);
        class.is_some_and(|class| self.file.ast.scene_test(class).is_some())
    }

    /// The test around this that names no scene.
    fn bare_test(&self) -> Option<NodeId> {
        let ast = &self.file.ast;
        let mut frames = std::iter::successors(Some(self.current), |&id| self.frames[id].parent);
        let test = frames.find_map(|id| Some(self.frames[id].owner).filter(|&owner| ast.nodes[owner].kind == N::Function && ast.test_name(owner).is_some()));
        test.filter(|_| !self.scoped_test())
    }

    /// Whether `name` is in a test without a scene, which has to have one for it. It is told once for each test, as whatever
    /// else is missing in there has the same reason.
    fn needs_scene(&mut self, site: Site, name: &str) -> bool {
        let Some(test) = self.bare_test() else { return false };
        if self.bare.insert(test) {
            let mut error = site.error("R001", crate::tests::needs_scene(name));
            error.suggestion = Some(crate::tests::A_SCENE.to_owned());
            self.errors.push(error);
        }
        true
    }

    fn scoped_behaviour(&self) -> bool {
        let mut frame = Some(self.current);
        while let Some(id) = frame {
            let scope = &self.frames[id];
            let node = &self.file.ast.nodes[scope.owner];
            if node.kind == N::Class {
                return self.file.ast.is_behaviour(scope.owner);
            }
            frame = scope.parent;
        }
        false
    }

    fn site(&self, span: Span) -> Site {
        Site {
            file: self.index,
            span,
        }
    }
    fn bind(&mut self, node: NodeId, span: Span, pending: bool) {
        let name = span.text(self.file.source).unwrap();
        let site = self.site(span);
        // Only the engine calls a hook. `destroy(x)` next to an `on destroy`
        // is the function of that name.
        let on = &self.file.ast.nodes[node];
        let on = on.operator.and_then(|s| s.text(self.file.source)) == Some("on");
        let owner = self.frames[self.current].owner;
        let in_class = self.file.ast.nodes[owner].kind == N::Class;
        let hook = in_class.then(|| format!("on {name}"));
        let get = |name: &str| match self.scopes.last() {
            Some(scope) => scope.get(name).copied(),
            None => self.top.get(name),
        };
        // `_` is for what nobody needs, so there may be several.
        let before = get(name).filter(|_| name != "_");
        if let Some(prev) = before.or_else(|| get(hook.as_ref()?)) {
            // In an editor both sides of an `@if` are there.
            let before = self.frames[prev.frame].slots[prev.index].node;
            let guarded = |id| crate::chosen::is_guarded(&self.file.ast, id);
            // A parameter of the class hides what the class has from another one.
            let hidden = self.frames[prev.frame].slots[prev.index].inherited;
            if !hidden && (guarded(node) || self.frames[prev.frame].file == self.site(span).file && guarded(before))
            {
                return;
            }
            if !hidden {
                self.errors.push(names::duplicate(site, &self.frames[prev.frame].slots[prev.index]));
                return;
            }
        }
        let frame = &mut self.frames[self.current];
        let slot = Slot {
            frame: self.current,
            index: frame.slots.len(),
        };
        let key = hook.filter(|_| on).unwrap_or_else(|| name.to_owned());
        self.scopes.last_mut().unwrap_or(&mut self.top.own).insert(key, slot);
        frame.slots.push(Binding {
            name: name.to_owned(),
            site,
            node,
            exported: false,
            captured: false,
            per_iteration: self.loops > 0,
            is_type: names::is_type(self.file.ast.nodes[node].kind),
            inherited: false,
        });
        if pending {
            self.pending.insert(slot);
        }
    }
    fn declare(&mut self, id: NodeId) {
        let n = &self.file.ast.nodes[id];
        if names::declaration(n.kind)
            || (self.package.is_some() && matches!(n.kind, N::Event | N::Field))
            || (self.file.ast.nodes[self.frames[self.current].owner].kind == N::Class
                && matches!(n.kind, N::Event | N::Field))
        {
            for span in names::bindings(self.file, id) {
                self.bind(id, span, names::variable(n.kind));
            }
        }
    }
    fn access(&mut self, slot: Slot) -> Access {
        if self
            .globals
            .get(slot.frame)
            .is_some_and(|&n| slot.index < n)
        {
            return Access::Global(slot);
        }
        if slot.frame == self.current {
            return Access::Local(slot.index);
        }
        self.frames[slot.frame].slots[slot.index].captured = true;
        let mut chain = vec![];
        let mut parent = self.current;
        let mut via = Access::Local(slot.index);
        while parent != slot.frame {
            if let Some(&index) = self.captures.get(&(parent, slot)) {
                via = Access::Capture(index);
                break;
            }
            chain.push(parent);
            parent = self.frames[parent].parent.unwrap();
        }
        for child in chain.into_iter().rev() {
            let captures = &mut self.frames[child].captures;
            let index = captures.len();
            captures.push(Capture {
                origin: slot,
                source: via,
            });
            self.captures.insert((child, slot), index);
            via = Access::Capture(index);
        }
        via
    }
    /// Whether an enum of another file that can be named here has the case `name`. What it belongs to turns out where
    /// the types are known.
    fn is_case(&self, name: &str) -> bool {
        self.top.iter().any(|(_, slot)| {
            let binding = &self.frames[slot.frame].slots[slot.index];
            let Some(file) = self.files.get(binding.site.file) else { return false };
            let Some(owner) = file.ast.nodes.get(binding.node) else { return false };
            if owner.kind != N::Alias {
                return has_case(file, owner, name);
            }
            // The file may not see the enum behind an alias, and what its name means over there isn't known yet.
            let of = owner.children.iter().map(|&child| &file.ast.nodes[child]).find(|child| child.kind == N::Type);
            let Some(of) = of.and_then(|ty| ty.span.text(file.source)) else { return false };
            self.files.iter().any(|file| {
                let mut top = file.ast.top().map(|id| &file.ast.nodes[id]);
                top.any(|owner| owner.name.and_then(|own| own.text(file.source)) == Some(of) && has_case(file, owner, name))
            })
        })
    }
    fn lookup(&mut self, node: NodeId, span: Span) {
        let site = self.site(span);
        let name = span.text(self.file.source).unwrap();
        let wants_type = self.file.ast.nodes[node].kind == N::Path && type_name(name, self.effects.is_3d).is_some();
        let fits = |slot: &Slot| !wants_type || self.frames[slot.frame].slots[slot.index].is_type;
        let inner = self.scopes.iter().rev().find_map(|s| s.get(name).copied().filter(fits));
        let top = || self.top.find(name).filter(|found| !matches!(found, Found::One(slot) if !fits(slot)));
        let mut found = inner.map(Found::One).or_else(top);
        // In `let jump = input.pressed(jump)` the second one is the action.
        let pending = matches!(found, Some(Found::One(slot)) if self.pending.contains(&slot) && slot.frame == self.current);
        // A function is no name of anything. The `crouch` in `input.held(crouch)` is the action.
        let function = matches!(found, Some(Found::One(slot)) if {
            let binding = &self.frames[slot.frame].slots[slot.index];
            let file = self.files.get(binding.site.file);
            file.and_then(|file| file.ast.nodes.get(binding.node)).is_some_and(|node| node.kind == N::Function)
        });
        // `world.all(SpawnPoint)` means the component, whether or not this file sees its declaration.
        let shape = matches!(found, Some(Found::One(slot)) if self.frames[slot.frame].slots[slot.index].is_type);
        let word = (found.is_none() || pending || function) && self.words().contains_key(&node)
            || shape && self.words().get(&node).is_some_and(|kind| kind.ty == "component");
        if word {
            found = None;
        }
        let access = if let Some(Found::One(slot)) = found {
            let delayed = self.current != self.index && self.current != slot.frame;
            if !delayed
                && self.pending.contains(&slot)
                && !(self.package.is_some()
                    && self
                        .globals
                        .get(slot.frame)
                        .is_some_and(|&len| slot.index < len))
            {
                let mut err = site.error("R004", crate::names::too_early(name));
                if let Some(import) = self.imports.iter().find(|e| {
                    e.site.file == self.index && e.selections.iter().any(|(_, s)| *s == slot)
                }) {
                    err.related.push(import.site);
                }
                err.related
                    .push(self.frames[slot.frame].slots[slot.index].site);
                self.errors.push(err);
            }
            self.access(slot)
        } else if let Some(Found::Ambiguous(slots)) = found {
            let mut error = site.error("R001", format!("'{name}' is ambiguous. Qualify it with its owner"));
            let place = |s: &Slot| self.frames[s.frame].slots[s.index].site;
            error.related = slots.iter().map(place).collect();
            self.errors.push(error);
            return;
        } else if word {
            Access::Word
        } else if self.invalid.contains(name) {
            return;
        } else if let Some(Found::Hidden(slot)) = found {
            let binding = &self.frames[slot.frame].slots[slot.index];
            self.errors.push(packages::denied(site, binding));
            return;
        } else if self.file.ast.nodes[node].kind == N::Name
            && !self.layout
            && (OF_BEHAVIOURS.contains(&name) || OF_A_GAME.contains(&name) || self.effects.names.contains(&name) || name == "this")
            && self.needs_scene(site, name)
        {
            return;
        } else if matches!(self.file.ast.nodes[node].kind, N::Name)
            && let Some(t) = BUILTINS.iter().copied().find(|&t| t == name)
        {
            Access::Builtin(t)
        } else if matches!(self.file.ast.nodes[node].kind, N::Name | N::Path)
            && self.layout
            && let Some(t) = LAYOUT_BUILTINS.iter().copied().find(|&t| t == name)
        {
            Access::Builtin(t)
        } else if self.file.ast.nodes[node].kind == N::Name
            && let Some(t) = self.effects.names.iter().find(|&&t| t == name)
        {
            Access::Builtin(t)
        } else if self.file.ast.nodes[node].kind == N::Path
            && let Some(t) = type_name(name, self.effects.is_3d)
        {
            if let Some(message) = crate::gameplay::schema::not_yet(t) {
                self.errors.push(site.error("R001", message));
            }
            Access::Builtin(t)
        } else if matches!(name, "me" | "nodes" | "this") && self.scoped_test() {
            let message = format!("A test has no entity, so `{name}` isn't available. Access an entity through the scene, for example `scene.Hero`");
            self.errors.push(site.error("R001", message));
            return;
        } else if OF_BEHAVIOURS.contains(&name) && self.scoped_behaviour() {
            self.deferred.push(site);
            return;
        } else if (name == "this" && self.receivers > 0)
            || (name == "it" && self.arguments > 0)
            || (name == "base" && self.builds_on)
        {
            // Contextual receivers and target-typed lambdas need typed context.
            self.deferred.push(site);
            return;
        } else if self.implicit.contains(name) {
            self.deferred.push(site);
            return;
        } else if self.file.ast.nodes[node].kind == N::Name
            && let Some(t) = SPATIAL.iter().find(|&&t| t == name)
        {
            Access::Builtin(t)
        } else if let Some((code, declared, message)) = self.unseen.get(name) {
            let mut error = site.error(code, message.clone());
            error.related.push(*declared);
            self.errors.push(error);
            return;
        } else if OF_BEHAVIOURS.contains(&name) && self.file.ast.nodes[node].kind == N::Name && !self.layout {
            let message = format!("Unknown name '{name}'. `{name}` is only available in a behaviour and in a scene test. Pass the value as a parameter, for example `func hurt(who: Entity)`");
            self.errors.push(site.error("R001", message));
            return;
        } else if name == "vec" && self.file.source[site.span.end..].starts_with('(') {
            // The parser has said how that is written.
            return;
        } else if self.file.ast.nodes[node].kind == N::Name && self.is_case(name) {
            self.deferred.push(site);
            return;
        } else {
            if let Some(error) = self.lacks_function(node) {
                self.errors.push(error);
                return;
            }
            // The `jump` in `input.press(jump)` is known where there is an `input`.
            if self.bare_test().is_some_and(|test| self.bare.contains(&test)) {
                return;
            }
            let is_type = self.file.ast.nodes[node].kind == N::Path;
            if !is_type && (D3.component(name).is_some() || D2.component(name).is_some()) {
                let own = "is a component. Access it through the entity by its name in the scene, for example `me.body`";
                self.errors.push(site.error("R001", format!("'{name}' {own}")));
                return;
            }
            let candidates = self
                .scopes
                .iter()
                .flat_map(|s| s.keys().map(String::as_str))
                .chain(self.top.iter().map(|(name, _)| name))
                .filter(|name| !name.starts_with("on ") && !name.contains('.'))
                .chain(TYPES.iter().copied())
                .chain(crate::library::MADE.iter().map(|made| made.name).filter(|_| is_type))
                .chain(BUILTINS.iter().copied());
            let mut error = names::unknown(site, name, candidates);
            if let ("result" | "old", Some(("requires", _))) = (name, self.rule) {
                let message = match name {
                    "old" => "`requires` is evaluated before the function runs, so all values are already the old ones. Remove `old`",
                    _ => "`requires` is evaluated before the function runs, so `result` isn't available. Use `ensures` to check the result",
                };
                self.errors.push(site.error("R001", message.to_owned()));
                return;
            }
            if let Some(&(_, own)) = TYPES_ELSEWHERE.iter().find(|(other, _)| is_type && *other == name) {
                error.suggestion = Some(own.to_owned());
            }
            let of_games = names::IN_A_BEHAVIOUR.iter().find(|(other, _)| !is_type && *other == name);
            let of_games = of_games.filter(|_| self.scoped_behaviour());
            if let Some((_, own)) = of_games {
                error.message.push_str(&format!(". {own}"));
                error.suggestion = None;
            }
            let (before, after) = (&self.file.source[..span.start], &self.file.source[span.end..]);
            let set = after.trim_start().strip_prefix('=').is_some_and(|rest| !rest.starts_with(['=', '>']));
            let parts = self.file.ast.nodes.iter().filter(|n| n.kind == N::Contract).flat_map(|n| &n.children);
            let mut parts = parts.filter_map(|&part| self.file.ast.nodes[part].name?.text(self.file.source));
            if parts.any(|part| part == name) && self.scoped_behaviour() {
                error.suggestion = Some(format!("me.{name}"));
            } else if error.suggestion.is_none() && of_games.is_none() && set && before.trim_end().ends_with([';', '{', '}']) {
                error.message.push_str(&format!(". Declare it with 'let {name} = …', or 'var {name} = …' if it changes"));
            } else if error.suggestion.is_none() && of_games.is_none() && !is_type && after.starts_with('.') && self.scoped_behaviour() {
                // `sprite.tint` and `Game.rules.score`, which other engines have as names of their own.
                if !names::meant_components(name, self.effects.is_3d).is_empty() {
                    error.message.push_str(&format!(". Access a component of the entity with `me.{name}`"));
                } else if name.starts_with(|c: char| c.is_ascii_uppercase()) && !error.message.contains(". ") {
                    error.message.push_str(&format!(". Access an entity of the scene with `scene.{name}`"));
                }
            }
            self.errors.push(error);
            return;
        };
        self.references.push(Reference {
            site,
            node,
            frame: self.current,
            access,
        });
    }
    /// In `input.is_pressed(jump)` the name of the action is right, and the function is what there isn't.
    fn lacks_function(&self, given: NodeId) -> Option<Diagnostic> {
        let ast = &self.file.ast;
        let gets = |&id: &NodeId| id == given || ast.nodes[id].kind == N::Argument && ast.nodes[id].children.last() == Some(&given);
        let call = ast.nodes.iter().find(|call| call.kind == N::Call && call.children.iter().skip(1).any(gets))?;
        let callee = &ast.nodes[*call.children.first()?];
        let root = &ast.nodes[*callee.children.first().filter(|_| callee.kind == N::Member)?];
        let (root, span) = (bases::text(ast, Some(root.span).filter(|_| root.kind == N::Name)), callee.name?);
        let name = bases::text(ast, Some(span));
        // What a project adds to the others isn't known here.
        if !matches!(root, "input" | "physics2d" | "physics3d" | "debug") || self.binds(root) {
            return None;
        }
        let members = D3.root(root).or_else(|| D2.root(root))?.members;
        if members.iter().any(|member| member.name == name) {
            return None;
        }
        let found = Finding::missing_member(&format!("'{root}'"), root, name, members.iter().map(|member| member.name));
        let mut error = self.site(span).error(found.code, found.message);
        error.suggestion = found.suggestion;
        Some(error)
    }
    /// Whether a declaration has this name here.
    fn binds(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains_key(name)) || self.top.get(name).is_some()
    }
    fn children(&mut self, ids: &[NodeId]) {
        self.jobs.extend(ids.iter().rev().copied().map(Job::Visit));
    }
    /// The range of what stays is looked at in a function of its own, see [`Self::rules`].
    fn without_limits(&mut self, ids: &[NodeId]) {
        let nodes = &self.file.ast.nodes;
        self.jobs.extend(ids.iter().rev().copied().filter(|&id| nodes[id].kind != N::Limits).map(Job::Visit));
    }
    /// The function that looks at the ranges of a type or of a variable of the file, see [`crate::limits::rules`].
    fn rules(&mut self, id: NodeId) {
        let rules = crate::limits::rules(&self.file.ast, id);
        let Some(&first) = rules.first() else { return };
        self.current = self.frames.push(Frame::new(self.index, first, Some(self.current)));
        self.jobs.push(Job::EndFunction(std::mem::take(&mut self.loops), std::mem::take(&mut self.arguments)));
        self.open();
        for &rule in rules.iter().rev() {
            self.children(&self.file.ast.nodes[rule].children);
        }
    }
    /// A function that sets a variable of the one around it works out the ends of its range as well.
    fn ends(&mut self, set: NodeId) {
        let is_it = |r: &&Reference| r.node == set && r.frame == self.current;
        let Some(Access::Capture(index)) = self.references.last().filter(is_it).map(|r| r.access) else { return };
        let slot = self.frames[self.current].captures[index].origin;
        let ast = &self.file.ast;
        let variable = &self.frames[slot.frame].slots[slot.index];
        if variable.site.file != self.index || !names::variable(ast.nodes[variable.node].kind) {
            return;
        }
        let Some(limits) = ast.limits(variable.node) else { return };
        let mut todo = ast.nodes[limits].children.to_vec();
        while let Some(id) = todo.pop() {
            todo.extend(&ast.nodes[id].children);
            let slot = self.references.iter().find(|r| r.node == id).and_then(|r| match r.access {
                Access::Local(index) => Some(Slot { frame: r.frame, index }),
                Access::Capture(index) => Some(self.frames[r.frame].captures[index].origin),
                _ => None,
            });
            if let Some(slot) = slot {
                self.access(slot);
            }
        }
    }
    fn is_named(&self, id: NodeId, name: &str) -> bool {
        let node = &self.file.ast.nodes[id];
        node.kind == N::Name && node.span.text(self.file.source) == Some(name)
    }
    /// `requires amount > 0` and `ensures result >= 0`. Behind the second one `result` is what the function gives.
    fn rule_of_function(&mut self, id: NodeId, word: &'static str) {
        let around = self.rule.replace((word, self.current));
        self.jobs.push(Job::EndRule(around));
        let ast = &self.file.ast;
        let mentions = crate::nulls::within(ast, id).filter(|&name| self.is_named(name, "result")).map(|name| ast.nodes[name].span);
        if let Some(mention) = mentions.min_by_key(|span| span.start).filter(|_| word == "ensures") {
            let function = self.frames[self.current].owner;
            let name = bases::text(ast, ast.nodes[function].name);
            if gives_nothing(ast, function) {
                let message = format!("{name} has no return value, so `result` isn't available");
                self.errors.push(self.site(mention).error("R001", message));
            }
            if let Some(&taken) = self.scopes.last().and_then(|scope| scope.get("result")).filter(|slot| slot.frame == self.current) {
                let message = format!("`result` is reserved for the return value of {name} in `ensures`. Rename this");
                let mut error = self.frames[taken.frame].slots[taken.index].site.error("R003", message);
                error.related.push(self.site(mention));
                self.errors.push(error);
            }
            self.open();
            self.bind(id, mention, false);
        }
        self.children(&ast.nodes[id].children);
    }
    /// `old(amount)`, what something was before the function ran.
    fn value_before(&mut self, call: NodeId) {
        let ast = &self.file.ast;
        let [callee, given @ ..] = &ast.nodes[call].children[..] else { return };
        let is_inside = self.rule.is_some_and(|(_, frame)| frame != self.current);
        let named = |name: &str| given.iter().flat_map(|&id| crate::nulls::within(ast, id)).find(|&id| self.is_named(id, name));
        let wrong = if is_inside {
            Some((*callee, "`old(…)` is evaluated once before the function runs and can't be used in a nested function"))
        } else if given.len() != 1 {
            Some((call, "`old` takes one value, for example `old(count)`"))
        } else if let Some(name) = named("result") {
            Some((name, "`result` isn't available before the function runs"))
        } else {
            named("old").map(|name| (name, "Values in `old(…)` are already the old ones"))
        };
        if let Some((id, message)) = wrong {
            self.errors.push(self.site(ast.nodes[id].span).error("R001", message.to_owned()));
            return;
        }
        let site = self.site(ast.nodes[*callee].span);
        self.references.push(Reference { site, node: *callee, frame: self.current, access: Access::Builtin("old") });
        self.children(given);
    }
    fn open(&mut self) {
        self.scopes.push(Scope::new());
        self.jobs.push(Job::EndScope);
    }
    fn function(&mut self, id: NodeId) {
        self.current = self.frames.push(Frame::new(self.index, id, Some(self.current)));
        self.jobs.push(Job::EndFunction(
            std::mem::take(&mut self.loops),
            std::mem::take(&mut self.arguments),
        ));
        self.open();
        let node = &self.file.ast.nodes[id];
        if node.kind == N::Class {
            self.receivers += 1;
            self.jobs.push(Job::EndReceiver);
            if let Some(scope) = self.package.and_then(|p| p.partial.get(&id)) {
                self.scopes.last_mut().unwrap().clone_from(scope);
            } else {
                for &child in &node.children {
                    self.declare(child);
                }
            }
            self.inherit(id);
            for (name, slot) in self.own_statics(id) {
                let own = self.scopes.last_mut().unwrap().entry(name).or_insert(slot);
                if *own != slot && !self.frames[own.frame].slots[own.index].inherited {
                    let member = &self.frames[own.frame].slots[own.index];
                    let site = Site { file: slot.frame, span: self.frames[slot.frame].slots[slot.index].site.span };
                    self.errors.push(names::duplicate(site, member));
                }
                *own = slot;
            }
            self.hooked_twice(id);
            self.jobs.push(Job::Rules(id));
        }
        if node.kind == N::Lambda
            && let Some(span) = node.name
        {
            self.bind(id, span, false);
        }
        self.children(&node.children);
    }
    /// The variable that a hook `on change health(old) { }` belongs to. It is one of the class that the hook stands in.
    fn hooked(&mut self, node: NodeId) {
        let source = self.file.source;
        let Some((span, name)) = self.file.ast.nodes[node].name.and_then(|span| Some((span, span.text(source)?))) else { return };
        let is_class = |frame: usize| self.file.ast.nodes[self.frames[frame].owner].kind == N::Class;
        let Some(class) = self.frames[self.current].parent.filter(|&frame| is_class(frame)) else { return };
        let site = self.site(span);
        // Around the function itself, which has its parameter.
        let members = &self.scopes[self.scopes.len() - 2];
        let found = members.get(name).copied();
        let kind = |slot: Slot| {
            let binding = &self.frames[slot.frame].slots[slot.index];
            self.files[binding.site.file].ast.nodes[binding.node].kind
        };
        let Some(slot) = found.filter(|slot| self.frames[slot.frame].parent.is_some()) else {
            let error = if found.is_some() {
                site.error("T010", format!("'{name}' is static. Hooks require an instance variable."))
            } else if let Some((code, declared, message)) = self.unseen.get(name) {
                let mut error = site.error(code, message.clone());
                error.related.push(*declared);
                error
            } else {
                let of = bases::text(&self.file.ast, self.file.ast.nodes[self.frames[class].owner].name);
                let mut error = site.error("R001", format!("{of} has no variable '{name}'"));
                let variables = members.iter().filter(|(_, slot)| kind(**slot) == N::Var).map(|(name, _)| name.as_str());
                error.suggestion = names::typo(name, variables);
                error
            };
            self.errors.push(error);
            return;
        };
        let binding = &self.frames[slot.frame].slots[slot.index];
        let source = &self.files[binding.site.file];
        let wrong = match kind(slot) {
            N::Var | N::Field => None,
            N::Parameter if self.scoped_behaviour() => None,
            N::Parameter => Some(format!("'{name}' only exists during construction. Assign it to a `var` and hook that one.")),
            N::Let | N::Const => Some(format!("'{name}' never changes. Declare it with `var` to hook it.")),
            N::Function if source.ast.nodes[binding.node].is_computed(source.source) => {
                Some(format!("'{name}' is computed on each read. Hook a variable that it depends on."))
            }
            _ => Some(format!("'{name}' isn't a variable. Only a `var` can have a hook.")),
        };
        if let Some(message) = wrong {
            let mut error = site.error("T010", message);
            error.related.push(binding.site);
            self.errors.push(error);
        }
        let access = if slot.frame == class { Access::Local(slot.index) } else { Access::Global(slot) };
        self.references.push(Reference { site, node, frame: class, access });
    }
    fn hooked_twice(&mut self, class: NodeId) {
        let ast = &self.file.ast;
        let mut seen = BTreeMap::new();
        for name in ast.nodes[class].children.iter().filter_map(|&member| ast.nodes[ast.on_change(member)?].name) {
            let of = bases::text(ast, Some(name));
            if let Some(&first) = seen.get(of) {
                let mut error = self.site(name).error("R003", format!("Duplicate hook for '{of}'. Combine both."));
                error.related.push(self.site(first));
                self.errors.push(error);
            } else {
                seen.insert(of, name);
            }
        }
    }
    /// The static members of a class, which its own functions name without the class.
    fn own_statics(&self, class: NodeId) -> Scope {
        let node = &self.file.ast.nodes[class];
        let prefix = format!("{}.", bases::text(&self.file.ast, node.name));
        let names = |&(name, slot): &(&str, Slot)| Some((name.strip_prefix(&prefix)?.to_owned(), slot));
        // The other parts of it are in other files.
        if bases::has_word(&self.file.ast, node, "partial") {
            return self.top.iter().filter_map(|found| names(&found)).collect();
        }
        if self.file.ast.statics(class).next().is_none() {
            return Scope::new();
        }
        let own = self.frames[self.index].slots.iter().take(self.globals[self.index]).enumerate();
        own.filter_map(|(index, b)| names(&(&b.name, Slot { frame: self.index, index }))).collect()
    }
    /// The static functions and the first values of a class. They have no object.
    fn without_object(&mut self, class: NodeId) {
        let statics: Vec<_> = self.file.ast.statics(class).collect();
        self.jobs.push(Job::Class(class));
        if statics.is_empty() {
            return;
        }
        let place = (self.index, class);
        let name = bases::name(self.files, place);
        let mut unseen = BTreeMap::new();
        for member in bases::members(self.files, place).into_iter().chain(bases::inherited(self.files, place).into_values()) {
            let node = &self.files[member.of.0].ast.nodes[member.node];
            let site = Site { file: member.of.0, span: node.name.unwrap_or(node.span) };
            let message = format!("'{}' is an instance member of {name} and isn't available in a static member", member.name);
            unseen.entry(member.name.to_owned()).or_insert(("R001", site, message));
        }
        let behaviour = bases::is_behaviour(self.files, place);
        let known = OF_BEHAVIOURS.iter().take(if behaviour { OF_BEHAVIOURS.len() } else { 0 });
        for word in ["this", "base"].iter().chain(known) {
            let site = Site { file: self.index, span: self.file.ast.nodes[class].name.unwrap_or_default() };
            unseen.insert((*word).to_owned(), ("R001", site, format!("`{word}` isn't available in a static member")));
        }
        let nodes = &self.file.ast.nodes;
        for span in nodes[class].children.iter().filter(|&&c| nodes[c].kind == N::TypeParameter).filter_map(|&c| nodes[c].name) {
            let ty = bases::text(&self.file.ast, Some(span));
            let message = format!("'{ty}' is a type parameter of {name} and isn't available in a static member. Give the function its own, for example `static func f<{ty}>()`");
            unseen.insert(ty.to_owned(), ("R001", self.site(span), message));
        }
        self.unseen = unseen;
        self.scopes.push(self.own_statics(class));
        self.jobs.push(Job::EndScope);
        self.children(&statics);
    }
    /// The static member of a class that `Hero.most` means. Says so itself if there is a class and no such member.
    fn static_member(&mut self, id: NodeId) {
        let node = &self.file.ast.nodes[id];
        let (Some(&of), Some(span)) = (node.children.first(), node.name) else { return };
        let below = &self.file.ast.nodes[of];
        let slot = match below.kind {
            N::Name => {
                let name = bases::text(&self.file.ast, Some(below.span));
                let inner = self.scopes.iter().rev().find_map(|scope| scope.get(name).copied());
                inner.or_else(|| self.top.get(name))
            }
            N::Member => {
                let path = self.package.and_then(|package| package.qualified.get(&of));
                path.filter(|path| !self.binds(&path.root)).and_then(|path| path.result.as_ref().ok()).copied()
            }
            _ => None,
        };
        let Some(slot) = slot else { return };
        let class = &self.frames[slot.frame].slots[slot.index];
        let place = (class.site.file, class.node);
        if self.files[place.0].ast.nodes[place.1].kind != N::Class {
            return;
        }
        let member = bases::text(&self.file.ast, Some(span));
        let site = self.site(span);
        if let Some(found) = self.static_of(place, member) {
            let access = Access::Global(found);
            if self.current == self.index && self.pending.contains(&found) && self.package.is_none() {
                let binding = &self.frames[found.frame].slots[found.index];
                let mut error = site.error("R004", crate::names::too_early(&binding.name));
                error.related.push(binding.site);
                self.errors.push(error);
            }
            self.references.push(Reference { site, node: id, frame: self.current, access });
            return;
        }
        let name = bases::name(self.files, place);
        let above = bases::chain(self.files, place);
        let from = above.iter().find(|&&above| self.static_of(above, member).is_some());
        let instance = bases::members(self.files, place).into_iter().find(|found| found.name == member);
        let instance = instance.or_else(|| bases::inherited(self.files, place).remove(member));
        let mut error = if let Some(&above) = from {
            let above = bases::name(self.files, above);
            site.error("R001", format!("'{member}' is a static member of {above}. Use `{above}.{member}`."))
        } else if let Some(instance) = instance {
            let class = &self.files[place.0].ast;
            let message = match bases::text(class, class.nodes[place.1].operator) {
                "behaviour" | "component" => format!(
                    "'{member}' belongs to the {name} of an entity. Specify the entity by its name in the scene, for example `scene.Hero.{}.{member}`.",
                    names::field_for(name)
                ),
                _ => format!("'{member}' is an instance member of {name}. Use an instance, or declare '{member}' as `static`."),
            };
            let mut error = site.error("R001", message);
            let node = &self.files[instance.of.0].ast.nodes[instance.node];
            error.related.push(Site { file: instance.of.0, span: node.name.unwrap_or(node.span) });
            error
        } else {
            let mut error = site.error("R001", format!("{name} has no static member '{member}'"));
            let own = format!("{name}.");
            let known = self.frames[place.0].slots.iter().filter_map(|slot| slot.name.strip_prefix(&own));
            error.suggestion = names::typo(member, known);
            error
        };
        error.related.push(self.frames[slot.frame].slots[slot.index].site);
        self.errors.push(error);
    }
    fn static_of(&self, class: bases::Place, member: &str) -> Option<Slot> {
        let name = names::static_name(bases::name(self.files, class), member);
        let mut own = self.frames[class.0].slots.iter().take(self.globals[class.0]);
        let index = own.position(|slot| slot.name == name);
        index.map(|index| Slot { frame: class.0, index }).or_else(|| self.top.get(&name))
    }
    /// The names that a class has from the ones it builds on.
    fn inherit(&mut self, class: NodeId) {
        let files = self.files;
        let place = (self.index, class);
        self.unseen.clear();
        self.builds_on = bases::base(files, place).is_some();
        if !self.builds_on {
            return;
        }
        for (name, member) in bases::inherited(files, place) {
            let node = &files[member.of.0].ast.nodes[member.node];
            let site = Site { file: member.of.0, span: node.name.unwrap_or(node.span) };
            let scope = self.scopes.last_mut().unwrap();
            if scope.contains_key(name) {
                continue;
            }
            if member.visibility == packages::Visibility::Private {
                let class = bases::name(files, member.of);
                self.unseen.insert(name.to_owned(), ("R002", site, names::private(name, class)));
                continue;
            }
            let slots = &mut self.frames[self.current].slots;
            scope.insert(name.to_owned(), Slot { frame: self.current, index: slots.len() });
            slots.push(Binding {
                name: name.to_owned(),
                site,
                node: member.node,
                exported: false,
                captured: false,
                per_iteration: false,
                is_type: false,
                inherited: true,
            });
        }
        for above in bases::chain(files, place) {
            for id in files[above.0].ast.statics(above.1) {
                for span in names::bindings(&files[above.0], id) {
                    let (class, name) = (bases::name(files, above), span.text(files[above.0].source).unwrap());
                    let message = format!("'{name}' is a static member of {class}. Use `{class}.{name}`.");
                    self.unseen.entry(name.to_owned()).or_insert(("R001", Site { file: above.0, span }, message));
                }
            }
        }
    }
    fn run(&mut self) {
        while let Some(job) = self.jobs.pop() {
            match job {
                Job::Visit(id) => self.visit(id),
                Job::Rules(id) => self.rules(id),
                Job::Ends(set) => self.ends(set),
                Job::Class(id) => self.function(id),
                Job::Branch(id) => {
                    if names::declaration(self.file.ast.nodes[id].kind) {
                        self.open();
                        self.declare(id);
                    }
                    self.visit(id);
                }
                Job::Initialize(id) => {
                    for span in names::bindings(self.file, id) {
                        let name = span.text(self.file.source).unwrap();
                        let slot = match self.scopes.last() {
                            Some(scope) => scope.get(name).copied(),
                            None => self.top.get(name),
                        };
                        if let Some(slot) = slot
                            && self.frames[slot.frame].slots[slot.index].node == id
                        {
                            self.pending.remove(&slot);
                        }
                    }
                }
                Job::Bind(id, span) => self.bind(id, span, false),
                Job::Loop(id) => {
                    self.loops += 1;
                    self.jobs.push(Job::EndLoop);
                    self.open();
                    let node = &self.file.ast.nodes[id];
                    if let Some((&pattern, body)) = node.children.split_first() {
                        for span in names::words(self.file, self.file.ast.nodes[pattern].span) {
                            self.bind(pattern, span, false);
                        }
                        self.jobs
                            .extend(body.iter().skip(1).rev().copied().map(Job::Branch));
                    }
                }
                Job::Caught(id, name) => {
                    self.open();
                    self.bind(id, name, false);
                    self.children(&self.file.ast.nodes[id].children[1..]);
                }
                Job::EndLoop => self.loops -= 1,
                Job::EndReceiver => self.receivers -= 1,
                Job::EndArgument => self.arguments -= 1,
                Job::EndRule(around) => self.rule = around,
                Job::EndScope => {
                    self.scopes.pop();
                }
                Job::EndFunction(loops, arguments) => {
                    let owner = self.frames[self.current].owner;
                    if self.file.ast.nodes[owner].kind == N::Class {
                        self.unseen.clear();
                        self.builds_on = false;
                    }
                    self.current = self.frames[self.current].parent.unwrap();
                    self.loops = loops;
                    self.arguments = arguments;
                }
            }
        }
    }
    // Match only declared dotted names. Never reinterpret a receiver, an
    // optional chain or a locally shadowed root as a host capability.
    fn qualified_effect(&self, id: NodeId, path: &str) -> bool {
        let mut node = &self.file.ast.nodes[id];
        let mut segments = path.rsplit('.').peekable();
        while let Some(segment) = segments.next() {
            match node.kind {
                N::Member
                    if node.operator.and_then(|s| s.text(self.file.source)) == Some(".")
                        && node.name.and_then(|s| s.text(self.file.source)) == Some(segment) =>
                {
                    node = &self.file.ast.nodes[node.children[0]];
                }
                N::Name => {
                    return segments.peek().is_none()
                        && node.span.text(self.file.source) == Some(segment)
                        && !self.binds(segment);
                }
                _ => return false,
            }
        }
        false
    }
    fn visit(&mut self, id: NodeId) {
        let ast = &self.file.ast;
        let n = &ast.nodes[id];
        let children = &n.children;
        if let Some(pkg) = self.package {
            if matches!(n.kind, N::Using | N::Namespace) {
                return;
            }
            if let Some(q) = pkg.qualified.get(&id)
                && !self.binds(&q.root)
            {
                match &q.result {
                    Ok(slot) => self.references.push(Reference {
                        site: self.site(q.span),
                        node: id,
                        frame: self.current,
                        access: Access::Global(*slot),
                    }),
                    Err(e) => self.errors.push(e.clone()),
                }
                return;
            }
        }
        match n.kind {
            N::Import | N::Header | N::HeaderRow | N::Error | N::Flag => {}
            // It is no code, and so its names are none of the script's.
            N::Layout if !self.layout && hidl_syntax::data::is_data(&self.file.ast) => {
                for wrong in hidl_syntax::data::mistakes(&self.file.ast) {
                    let site = self.site(wrong.span);
                    self.errors.push(site.error(wrong.code, wrong.message));
                }
            }
            N::Using
            | N::Namespace
            | N::Project
            | N::Scene
            | N::Prefab
            | N::Annotation => {
                self.deferred.push(self.site(n.span));
            }
            N::Block => {
                self.open();
                for &c in children {
                    self.declare(c);
                }
                self.children(children);
            }
            N::Function | N::Lambda | N::Handler => self.function(id),
            N::Reference
                if n.span
                    .text(self.file.source)
                    .is_some_and(|text| text.starts_with("for ")) => {}
            N::Reference if ast.on_change(self.frames[self.current].owner).is_some_and(|of| children.first() == Some(&of)) => {
                self.hooked(children[0]);
            }
            N::Parameter | N::TypeParameter => {
                if let Some(span) = n.name {
                    self.jobs.push(Job::Bind(id, span));
                }
                let owner = self.frames[self.current].owner;
                match ast.nodes[owner].kind == N::Class && ast.is_behaviour(owner) {
                    true => self.without_limits(children),
                    false => self.children(children),
                }
            }
            N::Field => self.without_limits(children),
            N::Alias => {
                self.jobs.push(Job::Rules(id));
                self.without_limits(children);
            }
            N::Rule => match ast.rule(id) {
                // It belongs to the function that looks at the type, see [`Self::rules`].
                Some(rule) if rule.word == "invariant" => {}
                Some(rule) => self.rule_of_function(id, rule.word),
                None => self.children(children),
            },
            N::Call if self.rule.is_some_and(|(word, _)| word == "ensures") && children.first().is_some_and(|&callee| self.is_named(callee, "old")) => {
                self.value_before(id);
            }
            N::Let | N::Var | N::Const => {
                let is_top = self.current == self.index && ast.is_top(id);
                if is_top {
                    self.jobs.push(Job::Rules(id));
                }
                self.jobs.push(Job::Initialize(id));
                match is_top || ast.nodes[self.frames[self.current].owner].kind == N::Class {
                    true => self.without_limits(children),
                    false => self.children(children),
                }
            }
            N::Assignment => {
                // In an editor an `@if` may stand in front of what is set.
                let set = children.len().saturating_sub(2);
                self.children(&children[set + 1..]);
                self.jobs.push(Job::Ends(children[set]));
                self.children(&children[..=set]);
            }
            N::For => {
                self.jobs.push(Job::Loop(id));
                if let Some(&expr) = children.get(1) {
                    self.jobs.push(Job::Visit(expr));
                }
            }
            N::If | N::While => {
                if n.kind == N::While {
                    self.loops += 1;
                    self.jobs.push(Job::EndLoop);
                }
                if let Some((&condition, body)) = children.split_first() {
                    self.jobs
                        .extend(body.iter().rev().copied().map(Job::Branch));
                    self.jobs.push(Job::Visit(condition));
                }
            }
            // The name in `catch (error)` is only there for what comes behind it.
            N::Try if let (Some(name), [operand, _]) = (n.name, &children[..]) => {
                self.jobs.push(Job::Caught(id, name));
                self.jobs.push(Job::Visit(*operand));
            }
            N::Arm => {
                self.open();
                let patterns = ast.arm(id).map_or(0, |arm| arm.patterns.len());
                for &pattern in &children[..patterns] {
                    let pat_node = &ast.nodes[pattern];
                    if pat_node.kind == N::Call {
                        // Tagged union pattern `variant(arg1, arg2)`: skip child 0 (the tag name)
                        // and recursively bind payload `N::Name` nodes inside each argument.
                        let mut todo: Vec<NodeId> =
                            pat_node.children.iter().skip(1).copied().collect();
                        while let Some(nid) = todo.pop() {
                            let b = &ast.nodes[nid];
                            if b.kind == N::Name {
                                let span = b.name.unwrap_or(b.span);
                                if span.text(self.file.source) != Some("_") {
                                    self.bind(nid, span, false);
                                }
                            } else {
                                todo.extend(b.children.iter().copied());
                            }
                        }
                    } else {
                        for &c in &pat_node.children {
                            let b = &ast.nodes[c];
                            if b.kind == N::Name
                                && let Some(s) = b.name
                            {
                                self.bind(c, s, false);
                            }
                        }
                    }
                    self.deferred.push(self.site(pat_node.span));
                }
                self.children(&children[patterns..]);
            }
            N::Pattern => {}
            N::Argument => {
                self.arguments += 1;
                self.jobs.push(Job::EndArgument);
                self.children(children);
            }
            N::Name | N::Path => {
                if let Some(s) = n.name {
                    self.lookup(id, s);
                }
                self.children(children);
            }
            N::Property | N::Binding | N::Computed => {
                for &c in children.iter().rev() {
                    let child = &ast.nodes[c];
                    if child.kind != N::Path || child.name != n.name {
                        self.jobs.push(Job::Visit(c));
                    }
                }
            }
            N::Location => {
                self.deferred.push(self.site(n.span));
                for &c in children.iter().rev() {
                    if ast.nodes[c].kind == N::Argument {
                        self.jobs.push(Job::Visit(c));
                    }
                }
            }
            N::Class => self.without_object(id),
            // The class has seen to it.
            N::Static => {}
            N::Contract if self.scoped_behaviour() => self.deferred.push(self.site(n.span)),
            N::Shape | N::Interface | N::Extend | N::Union | N::Enum | N::Contract => {
                self.deferred.push(self.site(n.span));
                self.receivers += 1;
                self.jobs.push(Job::EndReceiver);
                self.open();
                if let Some(scope) = self.package.and_then(|p| p.partial.get(&id)) {
                    self.scopes.last_mut().unwrap().clone_from(scope);
                } else {
                    for &c in children {
                        if n.kind == N::Shape && self.file.ast.nodes[c].kind == N::Field {
                            for span in names::bindings(self.file, c) {
                                self.bind(c, span, false);
                            }
                        } else {
                            self.declare(c);
                        }
                    }
                }
                self.jobs.push(Job::Rules(id));
                self.children(children);
            }
            N::Variant | N::Event => {
                self.open();
                self.children(children);
            }
            N::Member => {
                let ends = n.name.and_then(|name| self.effects.ends.get(name.text(self.file.source)?));
                if let Some(name) = ends.and_then(|of| of.iter().find(|name| self.qualified_effect(id, name))) {
                    self.references.push(Reference {
                        site: self.site(n.span),
                        node: id,
                        frame: self.current,
                        access: Access::Builtin(name),
                    });
                    return;
                }
                let known = self.references.len();
                self.static_member(id);
                if let Some(s) = n.name
                    && known == self.references.len()
                {
                    self.deferred.push(self.site(s));
                }
                self.children(children);
            }
            _ => self.children(children),
        }
    }
}
