//! Static zero-data-race isolation checker for `thread func`, `thread` lambdas,
//! `par map` (C1).
//!
//! Two rules, zero lifetimes, zero mutexes:
//! - Rule 1 (Boundary Sendability): live `class`/`behaviour` instances, ambient
//!   `me`/`nodes`/`scene`/`world`, and `var`-capturing closures cannot cross a
//!   thread boundary. Plain mutable shapes/lists/maps are implicitly frozen via
//!   snapshot copy (surfaced as [`FreezeHint`] inlay hints by `hidl-services`).
//! - Rule 2 (Body Isolation): inside a `thread func`, `thread` lambda, or `par`
//!   body, calling any `engine`-category host binding, referencing ambient
//!   simulation state, or reading/writing mutable module `var` globals is a
//!   compile error. Ordinary helper `func`s require zero annotations: reachability
//!   is inferred transitively over the call graph.

mod objects;

use crate::{Diagnostic, File, Resolution, Site, Slot};
use hidl_syntax::{NodeId, NodeKind as N, TokenKind};
use std::collections::{BTreeMap, BTreeSet};

/// Host binding names / prefixes that mutate engine, scene, world, or UI state
/// and may therefore never execute on a worker isolate.
/// `effect` I/O bindings (`fs.*`, `net.*`, `time.*`, `env.*`, `log.*`, etc.)
/// remain allowed inside `thread func`.
const ENGINE_EXACT: &[&str] = &[
    "spawn",
    "destroy",
    "quit",
    "change_scene",
    "save",
    "load",
    "instantiate",
    "despawn",
    "add_child",
    "remove_child",
    "set_parent",
    "emit_signal",
    "play_sound",
    "tween",
    "play_anim",
];

const ENGINE_PREFIXES: &[&str] = &[
    "ui.",
    "world.",
    "scene.",
    "nodes.",
    "entity.",
    "core.ui.",
    "core.world.",
    "core.scene.",
    "core.entity.",
    "core.spawn",
    "core.destroy",
    "me.",
    "debug.",
    "physics2d.",
    "physics3d.",
    "pipeline3d.",
    "environment.",
    "weather.",
    "water3d.",
    "cutscene.",
];

const AMBIENT_ROOTS: &[&str] = &["me", "nodes", "scene", "world"];

/// Modules of the library that belong to the thread of the program: open connections, loaded plugins, windows and
/// what the host brings itself.
const OWN_MODULES: &[&str] = &["net", "ws", "ffi", "ui", "sys"];

/// Whether a function of the library belongs to the thread of the program, so that no worker can call it. All others
/// run on a worker as they do elsewhere.
pub fn stays(name: &str) -> bool {
    let mut parts = name.split('.');
    let mut module = parts.next().unwrap_or_default();
    if matches!(module, "core" | "std") {
        module = parts.next().unwrap_or_default();
    }
    let Some(function) = parts.next() else {
        return false;
    };
    match module {
        "net" => function != "resolve",
        "http" => {
            function.starts_with("server_") || matches!(function, "listen" | "serve" | "stop_all" | "request_respond")
        }
        module => OWN_MODULES.contains(&module),
    }
}

/// As [`stays`], unless a declaration shadows the first name of
/// the callee, such as a local variable called `net`.
fn is_own_call(
    res: &Resolution<'_>,
    ref_by_node: &BTreeMap<(usize, NodeId), &crate::Reference>,
    file_idx: usize,
    mut callee: NodeId,
    name: &str,
) -> bool {
    if !stays(name) {
        return false;
    }
    let nodes = &res.files[file_idx].ast.nodes;
    while nodes[callee].kind == N::Member {
        let Some(&next) = nodes[callee].children.first() else {
            break;
        };
        callee = next;
    }
    ref_by_node
        .get(&(file_idx, callee))
        .and_then(|r| res.target(r))
        .is_none()
}

/// The C003 message for a call that may not run on a worker.
fn worker_call_message(name: &str) -> String {
    if stays(name) {
        format!(
            "`{name}` belongs to the thread that runs the program and can't run in a `thread func`. Call it there and hand over what it gives."
        )
    } else {
        format!(
            "`{name}` is an engine call and cannot run on a worker. Return data and apply it after `await`."
        )
    }
}

/// The C003 message for an `async func`.
fn starts_message(name: &str) -> String {
    format!("`{name}` is an `async func`, which runs on the thread of the program, and no `thread func` can start it. Call it there.")
}

/// The C003 message for what is done only once or only when something becomes true.
fn remembers_message(word: &str) -> String {
    format!("A `thread func` works with copies and remembers nothing, so it can't have a `{word}`. Ask for it where it is called.")
}

/// The C003 message for an object that something goes on for beside whoever sets one of its variables.
fn hook_message((class, variable): &(String, String)) -> String {
    format!(
        "`on change {variable}` of `{class}` waits, and nothing goes on beside a `thread func`. Work out in there what the \
         object needs, and make it where the `thread func` is called."
    )
}

/// The C003 message for a time or a number of frames that somebody waits for.
fn pauses_message(time: &str) -> String {
    format!("Nothing goes on beside a `thread func`, so it can't wait for `{time}`. Wait where it is called.")
}

/// The `5ms` of `await 5ms`.
fn pause<'s>(file: &File<'s>, id: NodeId) -> Option<&'s str> {
    let node = &file.ast.nodes[id];
    let waited = &file.ast.nodes[*node.children.last().filter(|_| node.kind == N::Unary && word_of(file, id) == Some("await"))?];
    let is_time = file.ast.tokens_in(waited.span).first().is_some_and(|token| token.kind == TokenKind::Measure);
    waited.span.text(file.source).filter(|_| waited.kind == N::Literal && is_time)
}

/// Inlay-hint metadata noting an implicit snapshot freeze copy when passing a
/// mutable shape, list, or map into a `thread func` or `thread` lambda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreezeHint {
    pub site: Site,
    pub label: String,
}

#[derive(Clone, Default)]
struct FnSummary {
    is_thread: bool,
    /// `engine` host calls made directly or transitively.
    engine_calls: BTreeMap<String, Site>,
    /// Module-level mutable `var`s read or written directly or transitively.
    module_vars: BTreeMap<String, Site>,
    /// Ambient simulation roots (`me`, `nodes`, `scene`, `world`) touched.
    ambient: BTreeMap<String, Site>,
    /// Mutable local `var` bindings captured by this lambda/function.
    var_captures: BTreeMap<String, Site>,
    /// What it uses of the function around it, whether or not it can change.
    around: BTreeMap<String, Site>,
    /// Each `async func` it calls, directly or transitively.
    starts: BTreeMap<String, Site>,
    /// Each time it waits for, directly or transitively.
    pauses: BTreeMap<String, Site>,
    /// Each `once`, `when` and `once func` it gets to, directly or transitively.
    remembers: BTreeMap<String, Site>,
    /// Each class it names that has a hook with an `await`, and the variable, directly or transitively.
    hooks: BTreeMap<(String, String), Site>,
    /// Direct callees (resolved `Slot` pointing to a `N::Function` / `N::Lambda`).
    callees: BTreeSet<Slot>,
    /// The functions of structs it names, as frames.
    of_structs: BTreeSet<usize>,
}

/// Returns `true` if `name` is an `engine`-category call forbidden on workers.
pub fn is_engine_call_name(name: &str) -> bool {
    ENGINE_EXACT.contains(&name) || ENGINE_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn word_of<'s>(file: &File<'s>, id: NodeId) -> Option<&'s str> {
    file.ast.nodes[id].operator.and_then(|word| word.text(file.source))
}

fn is_thread_node(file: &File<'_>, id: NodeId) -> bool {
    word_of(file, id) == Some("thread")
}

fn is_par_node(file: &File<'_>, id: NodeId) -> bool {
    file.ast.nodes[id]
        .operator
        .and_then(|s| s.text(file.source))
        == Some("par")
}

fn is_frozen_type(file: &File<'_>, ty_id: NodeId) -> bool {
    let n = &file.ast.nodes[ty_id];
    n.kind == N::Type && n.operator.and_then(|s| s.text(file.source)) == Some("frozen")
}

fn is_buffer_type(file: &File<'_>, ty_id: NodeId) -> bool {
    let n = &file.ast.nodes[ty_id];
    n.kind == N::Type
        && n.span
            .text(file.source)
            .is_some_and(|t| t.trim_start().starts_with("Buffer"))
}

fn callee_dotted_name(file: &File<'_>, mut id: NodeId) -> Option<String> {
    let ast = &file.ast;
    let mut parts = Vec::new();
    loop {
        let n = &ast.nodes[id];
        match n.kind {
            N::Member => {
                let member = n.name?.text(file.source)?;
                parts.push(member);
                id = *n.children.first()?;
            }
            N::Name => {
                parts.push(n.span.text(file.source)?);
                break;
            }
            _ => return None,
        }
    }
    parts.reverse();
    Some(parts.join("."))
}

/// A node by its file.
type Place = (usize, NodeId);

/// Whether a function has an `await`, or one that it calls by its name.
fn waits(res: &Resolution<'_>, refs: &BTreeMap<Place, &crate::Reference>, function: Place, seen: &mut BTreeSet<Place>) -> bool {
    let file = &res.files[function.0];
    let mut open = file.ast.nodes[function.1].children.to_vec();
    while let Some(id) = open.pop() {
        let node = &file.ast.nodes[id];
        match node.kind {
            N::Lambda | N::Function => continue,
            N::Unary if word_of(file, id) == Some("await") => return true,
            N::Call => {
                let called = refs.get(&(function.0, node.children[0])).and_then(|r| res.target(r)).map(|slot| res.binding(slot));
                if let Some(called) = called.map(|binding| (binding.site.file, binding.node))
                    && res.files[called.0].ast.nodes[called.1].kind == N::Function
                    && word_of(&res.files[called.0], called.1).is_none()
                    && seen.insert(called)
                    && waits(res, refs, called, seen)
                {
                    return true;
                }
            }
            _ => {}
        }
        open.extend(&node.children);
    }
    false
}

/// The variables of a class that have a hook with an `await`, those of the classes below with it.
fn waiting_hooks(res: &Resolution<'_>, refs: &BTreeMap<Place, &crate::Reference>, class: Place) -> Vec<String> {
    let mut found = vec![];
    for (file, class) in std::iter::once(class).chain(crate::bases::chain(&res.files, class)) {
        let source = &res.files[file];
        for &member in &source.ast.nodes[class].children {
            if let Some(name) = source.ast.on_change(member)
                && let Some(name) = source.ast.nodes[name].name.and_then(|name| name.text(source.source))
                && waits(res, refs, (file, member), &mut BTreeSet::new())
            {
                found.push(name.to_owned());
            }
        }
    }
    found
}

/// Check Rule 1 & Rule 2 across the resolved program graph.
pub fn check(res: &Resolution<'_>) -> Vec<Diagnostic> {
    check_with_engine(res, &[])
}

/// Check Rule 1 & Rule 2 with an additional host-supplied list of `engine` binding names.
pub fn check_with_engine(res: &Resolution<'_>, extra_engine: &[&str]) -> Vec<Diagnostic> {
    let (errors, _) = analyze(res, extra_engine);
    errors
}

/// Collect non-intrusive implicit-freeze copy hints for `hidl-services` inlay hints.
pub fn implicit_freeze_hints(res: &Resolution<'_>) -> Vec<FreezeHint> {
    analyze(res, &[]).1
}

/// Whether something in this file runs on a worker.
pub(crate) fn works(file: &File<'_>) -> bool {
    (0..file.ast.nodes.len()).any(|id| is_thread_node(file, id) || is_par_node(file, id))
}

/// The files that can have a part in what is wrong with a worker: those with workers, those that call them,
/// and all that they refer to. `None` without any worker.
fn concerned(res: &Resolution<'_>) -> Option<Vec<bool>> {
    // Whoever resolves one file alone has made sure that the project has no worker.
    if res.part.is_some() {
        return None;
    }
    let mut concerned: Vec<_> = res.files.iter().map(works).collect();
    if !concerned.contains(&true) {
        return None;
    }
    let mut edges = vec![vec![]; res.files.len()];
    let mut callers = vec![];
    for r in &res.references {
        if let Some(slot) = res.target(r) {
            let (from, to) = (r.site.file, res.frames[slot.frame].file);
            if from != to {
                edges[from].push(to);
                if concerned[to] && !concerned[from] {
                    callers.push(from);
                }
            }
        }
    }
    callers.extend((0..res.files.len()).filter(|&file| concerned[file]));
    let mut todo = callers;
    while let Some(file) = todo.pop() {
        concerned[file] = true;
        todo.extend(std::mem::take(&mut edges[file]));
    }
    Some(concerned)
}

fn analyze(res: &Resolution<'_>, extra_engine: &[&str]) -> (Vec<Diagnostic>, Vec<FreezeHint>) {
    let mut errors = Vec::new();
    let mut hints = Vec::new();
    let Some(concerned) = concerned(res) else {
        return (errors, hints);
    };
    let frames = || res.frames.iter().enumerate().filter(|(_, frame)| concerned[frame.file]);
    let files = || res.files.iter().enumerate().filter(|&(file, _)| concerned[file]);

    // 1. Collect all declared `class` / `behaviour` type names (non-sendable live instances).
    let mut class_names: BTreeSet<String> = BTreeSet::new();
    for file in &res.files {
        for n in &file.ast.nodes {
            if n.kind == N::Class
                && let Some(name) = n.name.and_then(|s| s.text(file.source))
            {
                class_names.insert(name.to_owned());
            }
        }
    }

    // 2. Map every function/lambda declaration node to its frame slot if named, and its frame index.
    let mut node_to_frame: BTreeMap<(usize, NodeId), usize> = BTreeMap::new();
    for (frame_idx, frame) in frames() {
        node_to_frame.insert((frame.file, frame.owner), frame_idx);
    }

    // Map binding Slot -> node kind & declared type name (if known).
    let mut slot_to_fn_frame: BTreeMap<Slot, usize> = BTreeMap::new();
    let mut thread_fn_slots: BTreeSet<Slot> = BTreeSet::new();
    let mut var_slots: BTreeSet<Slot> = BTreeSet::new();
    let mut module_var_slots: BTreeSet<Slot> = BTreeSet::new();
    let mut class_slots: BTreeSet<Slot> = BTreeSet::new();
    let mut mutable_container_slots: BTreeSet<Slot> = BTreeSet::new();

    for (frame_idx, frame) in frames() {
        let is_module_frame = frame.parent.is_none();
        let file = &res.files[frame.file];
        for (index, b) in frame.slots.iter().enumerate() {
            let slot = Slot {
                frame: frame_idx,
                index,
            };
            let file = if b.inherited { &res.files[b.site.file] } else { file };
            let n = &file.ast.nodes[b.node];
            match n.kind {
                N::Function => {
                    if let Some(&target_frame) = node_to_frame.get(&(b.site.file, b.node)) {
                        slot_to_fn_frame.insert(slot, target_frame);
                    }
                    if is_thread_node(file, b.node) {
                        thread_fn_slots.insert(slot);
                    }
                }
                N::Var => {
                    var_slots.insert(slot);
                    if is_module_frame {
                        module_var_slots.insert(slot);
                    }
                    if let Some(ty) = n
                        .children
                        .iter()
                        .copied()
                        .find(|&c| file.ast.nodes[c].kind == N::Type)
                        && let Some(t) = file.ast.nodes[ty].span.text(file.source)
                    {
                        let trimmed = t.trim();
                        if class_names.contains(trimmed) {
                            class_slots.insert(slot);
                        } else if !is_frozen_type(file, ty)
                            && !is_buffer_type(file, ty)
                            && (trimmed.starts_with("list") || trimmed.starts_with("map"))
                        {
                            mutable_container_slots.insert(slot);
                        }
                    }
                }
                N::Let | N::Parameter => {
                    if let Some(ty) = n
                        .children
                        .iter()
                        .copied()
                        .find(|&c| file.ast.nodes[c].kind == N::Type)
                        && let Some(t) = file.ast.nodes[ty].span.text(file.source)
                    {
                        let trimmed = t.trim();
                        if class_names.contains(trimmed) {
                            class_slots.insert(slot);
                        } else if !is_frozen_type(file, ty)
                            && !is_buffer_type(file, ty)
                            && (trimmed.starts_with("list") || trimmed.starts_with("map"))
                        {
                            mutable_container_slots.insert(slot);
                        }
                    }
                }
                _ => {}
            }
            // Check initializer for `new ClassName { ... }` or `ClassName(...)` or `thread (...) =>` or list/map literal.
            if matches!(n.kind, N::Let | N::Var)
                && let Some(&rhs) = n.children.last()
            {
                let rhs_node = &file.ast.nodes[rhs];
                if rhs_node.kind == N::Lambda {
                    if let Some(&target_frame) = node_to_frame.get(&(frame.file, rhs)) {
                        slot_to_fn_frame.insert(slot, target_frame);
                    }
                    if is_thread_node(file, rhs) {
                        thread_fn_slots.insert(slot);
                    }
                }
                if matches!(rhs_node.kind, N::List | N::Object) {
                    mutable_container_slots.insert(slot);
                }
                if rhs_node.kind == N::Construction
                    && let Some(cname) = rhs_node
                        .children
                        .first()
                        .and_then(|&c| file.ast.nodes[c].span.text(file.source))
                    && class_names.contains(cname)
                {
                    class_slots.insert(slot);
                }
                if rhs_node.kind == N::Call
                    && let Some(cname) = rhs_node
                        .children
                        .first()
                        .and_then(|&c| file.ast.nodes[c].span.text(file.source))
                    && class_names.contains(cname)
                {
                    class_slots.insert(slot);
                }
            }
        }
    }

    // 3. Index references by (file, node) for quick lookup.
    let mut ref_by_node: BTreeMap<(usize, NodeId), &crate::Reference> = BTreeMap::new();
    for r in res.references.iter().filter(|r| concerned[r.site.file]) {
        ref_by_node.insert((r.site.file, r.node), r);
    }

    // 4. Build direct summaries for every frame (function/lambda).
    let mut summaries = vec![FnSummary::default(); res.frames.len()];
    for (frame_idx, frame) in frames() {
        let file = &res.files[frame.file];
        let owner = &file.ast.nodes[frame.owner];
        if matches!(owner.kind, N::Function | N::Lambda) && is_thread_node(file, frame.owner) {
            summaries[frame_idx].is_thread = true;
        }
        // Check var captures for this frame.
        for cap in &frame.captures {
            let around = &res.frames[cap.origin.frame];
            let in_function =
                matches!(res.files[around.file].ast.nodes[around.owner].kind, N::Function | N::Lambda);
            if in_function {
                let b = res.binding(cap.origin);
                summaries[frame_idx].around.insert(b.name.clone(), b.site);
            }
            // A thread gets the values it is called with and nothing else.
            if in_function && summaries[frame_idx].is_thread
                || var_slots.contains(&cap.origin) && !module_var_slots.contains(&cap.origin)
            {
                let b = res.binding(cap.origin);
                summaries[frame_idx]
                    .var_captures
                    .entry(b.name.clone())
                    .or_insert(b.site);
            }
        }
    }

    let is_engine = |name: &str| -> bool {
        is_engine_call_name(name) || extra_engine.iter().any(|&e| e == name)
    };

    // Walk every reference in the program to populate direct module_vars, ambient, and callees.
    for r in res.references.iter().filter(|r| concerned[r.site.file]) {
        let file = &res.files[r.site.file];
        let node = &file.ast.nodes[r.node];
        let summary = &mut summaries[r.frame];

        if let Some(target) = res.target(r) {
            if module_var_slots.contains(&target) {
                let name = res.binding(target).name.clone();
                summary.module_vars.entry(name).or_insert(r.site);
            }
            if let Some(&called) = slot_to_fn_frame.get(&target) {
                let called = &res.frames[called];
                if word_of(&res.files[called.file], called.owner) == Some("async") {
                    summary.starts.entry(res.binding(target).name.clone()).or_insert(r.site);
                } else {
                    summary.callees.insert(target);
                }
            }
            let class = res.binding(target);
            if res.files[class.site.file].ast.nodes[class.node].kind == N::Class {
                let of = waiting_hooks(res, &ref_by_node, (class.site.file, class.node));
                summary.hooks.extend(of.into_iter().map(|variable| ((class.name.clone(), variable), r.site)));
            }
        } else if node.kind == N::Name
            && let Some(text) = node.span.text(file.source)
            && AMBIENT_ROOTS.contains(&text)
        {
            summary.ambient.entry(text.to_owned()).or_insert(r.site);
        }
    }

    // Walk every Call node in every file to record direct engine calls.
    // Assign each AST node its owning frame index by walking from each frame owner.
    let mut node_frame: Vec<Vec<Option<usize>>> = res
        .files
        .iter()
        .map(|f| vec![None; f.ast.nodes.len()])
        .collect();
    // Process parent frames before children so nested functions override their owner.
    for (frame_idx, frame) in frames() {
        let file = &res.files[frame.file];
        let mut stack = vec![frame.owner];
        while let Some(nid) = stack.pop() {
            if nid != frame.owner && node_to_frame.contains_key(&(frame.file, nid)) {
                continue;
            }
            node_frame[frame.file][nid] = Some(frame_idx);
            for &c in &file.ast.nodes[nid].children {
                stack.push(c);
            }
        }
    }

    for (file_idx, file) in files() {
        let ast = &file.ast;
        for (nid, n) in ast.nodes.iter().enumerate() {
            let Some(frame_idx) = node_frame[file_idx][nid] else {
                continue;
            };
            // Catch ambient `me`/`nodes`/`scene`/`world` even when unresolved in standalone files.
            if n.kind == N::Name
                && let Some(text) = n.span.text(file.source)
                && AMBIENT_ROOTS.contains(&text)
                && ref_by_node
                    .get(&(file_idx, nid))
                    .and_then(|r| res.target(r))
                    .is_none()
            {
                let site = Site {
                    file: file_idx,
                    span: n.span,
                };
                summaries[frame_idx]
                    .ambient
                    .entry(text.to_owned())
                    .or_insert(site);
            }
            if n.kind != N::Call {
                continue;
            }
            let Some(&callee_id) = n.children.first() else {
                continue;
            };
            if let Some(dotted) = callee_dotted_name(file, callee_id)
                && (is_engine(&dotted)
                    || is_own_call(res, &ref_by_node, file_idx, callee_id, &dotted))
            {
                let site = Site {
                    file: file_idx,
                    span: n.span,
                };
                summaries[frame_idx]
                    .engine_calls
                    .entry(dotted)
                    .or_insert(site);
            }
        }
        // One that is only named could be called later.
        for (nid, n) in ast.nodes.iter().enumerate().filter(|(_, n)| n.kind == N::Member) {
            if let Some(frame_idx) = node_frame[file_idx][nid]
                && let Some(dotted) = callee_dotted_name(file, nid)
                && is_own_call(res, &ref_by_node, file_idx, nid, &dotted)
            {
                let site = Site { file: file_idx, span: n.span };
                summaries[frame_idx].engine_calls.entry(dotted).or_insert(site);
            }
        }
    }

    // Which struct a value is of isn't known here, so every function of that name counts.
    let mut of_structs: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (file_idx, file) in files() {
        let nodes = &file.ast.nodes;
        for &id in nodes.iter().filter(|n| n.kind == N::Shape).flat_map(|n| &n.children) {
            if let Some(&frame) = node_to_frame.get(&(file_idx, id))
                && let Some(name) = nodes[id].name.and_then(|name| name.text(file.source))
                && word_of(file, id) != Some("async")
            {
                of_structs.entry(name).or_default().push(frame);
            }
        }
    }
    for (file_idx, file) in files() {
        for (nid, n) in file.ast.nodes.iter().enumerate() {
            let name = match n.kind {
                N::Member => n.name,
                N::Name if ref_by_node.get(&(file_idx, nid)).and_then(|r| res.target(r)).is_none() => Some(n.span),
                _ => None,
            };
            if let Some(frame_idx) = node_frame[file_idx][nid]
                && let Some(named) = name.and_then(|name| name.text(file.source)).and_then(|name| of_structs.get(name))
            {
                summaries[frame_idx].of_structs.extend(named);
            }
        }
    }

    for (file_idx, file) in files() {
        for (nid, node) in file.ast.nodes.iter().enumerate() {
            let word = file.ast.remembers(nid).or_else(|| file.ast.is_once(nid).then_some("once func"));
            if let Some(word) = word && let Some(frame_idx) = node_frame[file_idx][nid] {
                let span = node.operator.filter(|_| node.kind == N::If).or(node.name).unwrap_or(node.span);
                summaries[frame_idx].remembers.entry(word.to_owned()).or_insert(Site { file: file_idx, span });
            }
            if let Some(time) = pause(file, nid) && let Some(frame_idx) = node_frame[file_idx][nid] {
                summaries[frame_idx].pauses.entry(time.to_owned()).or_insert(Site { file: file_idx, span: node.span });
            }
        }
    }

    // 5. Fixed-point transitive propagation over the call graph (zero annotations on helpers!).
    let mut changed = true;
    while changed {
        changed = false;
        for frame_idx in 0..summaries.len() {
            let named = summaries[frame_idx].callees.iter().filter_map(|slot| slot_to_fn_frame.get(slot));
            let callees: Vec<usize> = named.chain(&summaries[frame_idx].of_structs).copied().collect();
            for callee_frame in callees {
                if callee_frame == frame_idx {
                    continue;
                }
                let (eng, vars, amb, starts, remembers, hooks, pauses) = {
                    let cs = &summaries[callee_frame];
                    (
                        cs.engine_calls.clone(),
                        cs.module_vars.clone(),
                        cs.ambient.clone(),
                        cs.starts.clone(),
                        cs.remembers.clone(),
                        cs.hooks.clone(),
                        cs.pauses.clone(),
                    )
                };
                let s = &mut summaries[frame_idx];
                for (k, v) in pauses {
                    if !s.pauses.contains_key(&k) {
                        s.pauses.insert(k, v);
                        changed = true;
                    }
                }
                for (k, v) in remembers {
                    if !s.remembers.contains_key(&k) {
                        s.remembers.insert(k, v);
                        changed = true;
                    }
                }
                for (k, v) in hooks {
                    if !s.hooks.contains_key(&k) {
                        s.hooks.insert(k, v);
                        changed = true;
                    }
                }
                for (k, v) in starts {
                    if !s.starts.contains_key(&k) {
                        s.starts.insert(k, v);
                        changed = true;
                    }
                }
                for (k, v) in eng {
                    if !s.engine_calls.contains_key(&k) {
                        s.engine_calls.insert(k, v);
                        changed = true;
                    }
                }
                for (k, v) in vars {
                    if !s.module_vars.contains_key(&k) {
                        s.module_vars.insert(k, v);
                        changed = true;
                    }
                }
                for (k, v) in amb {
                    if !s.ambient.contains_key(&k) {
                        s.ambient.insert(k, v);
                        changed = true;
                    }
                }
            }
        }
    }

    let objects = objects::find(&res.files, &concerned, &|place| ref_by_node.get(&place).and_then(|r| res.target(r)).is_some());
    errors.extend(objects.errors);

    // 6. Enforce Rule 2 on every `thread func` and `thread` lambda.
    for (frame_idx, frame) in frames() {
        let s = &summaries[frame_idx];
        if !s.is_thread {
            continue;
        }
        let owner_site = Site {
            file: frame.file,
            span: res.files[frame.file].ast.nodes[frame.owner].span,
        };
        for (name, &site) in &s.engine_calls {
            let at = if site.file == frame.file {
                site
            } else {
                owner_site
            };
            errors.push(
                at.error("C003", worker_call_message(name))
                    .with_related_msg(owner_site, "inside this worker function")
                .with_help("Return data and apply it on the simulation thread after `await`."),
            );
        }
        for (name, &site) in &s.starts {
            let at = if site.file == frame.file { site } else { owner_site };
            errors.push(at.error("C003", starts_message(name)).with_related_msg(owner_site, "inside this worker function"));
        }
        for (word, &site) in &s.remembers {
            let at = if site.file == frame.file { site } else { owner_site };
            errors.push(at.error("C003", remembers_message(word)).with_related_msg(owner_site, "inside this worker function"));
        }
        for (time, &site) in &s.pauses {
            let at = if site.file == frame.file { site } else { owner_site };
            errors.push(at.error("C003", pauses_message(time)).with_related_msg(owner_site, "inside this worker function"));
        }
        for (hook, &site) in &s.hooks {
            let at = if site.file == frame.file { site } else { owner_site };
            errors.push(at.error("C003", hook_message(hook)).with_related_msg(owner_site, "inside this worker function"));
        }
        for (name, &site) in &s.module_vars {
            let at = if site.file == frame.file {
                site
            } else {
                owner_site
            };
            errors.push(
                at.error(
                    "C004",
                    format!(
                        "`{name}` is a mutable module `var` and cannot be accessed from a worker. Pass a value parameter or `frozen` snapshot instead."
                    ),
                )
                .with_related_msg(owner_site, "inside this worker function")
                .with_help("Pass a parameter or `freeze(...)` snapshot to the worker."),
            );
        }
        for (name, &site) in &s.ambient {
            let at = if site.file == frame.file {
                site
            } else {
                owner_site
            };
            errors.push(
                at.error(
                    "C005",
                    format!(
                        "`{name}` is ambient simulation state and cannot be accessed from a worker. Pass data as a parameter and apply results after `await`."
                    ),
                )
                .with_related_msg(owner_site, "inside this worker function")
                .with_help("Extract pure data on the simulation thread and pass it in."),
            );
        }
        for (name, &site) in &s.var_captures {
            errors.push(
                owner_site
                    .error(
                        "C002",
                        format!(
                            "A `thread` function can't use `{name}` from the function around it. Give it a parameter for that."
                        ),
                    )
                    .with_related_msg(site, "declared here")
                    .with_help("`thread (n: int) => n * 2` takes its value when it is called."),
            );
        }
    }

    // 7. Enforce Rule 2 for the function of a `par map(list, fn)`.
    for (file_idx, file) in files() {
        let ast = &file.ast;
        for (nid, n) in ast.nodes.iter().enumerate() {
            if n.kind == N::Call && is_par_node(file, nid) {
                // `par map(list_expr, fn_expr)` — check the callback argument if it's a lambda or fn ref.
                if let Some(&arg_id) = n.children.get(2) {
                    let arg_expr = if ast.nodes[arg_id].kind == N::Argument {
                        ast.nodes[arg_id].children.last().copied().unwrap_or(arg_id)
                    } else {
                        arg_id
                    };
                    if let Some(&fn_frame) = node_to_frame.get(&(file_idx, arg_expr)) {
                        let site = Site {
                            file: file_idx,
                            span: n.span,
                        };
                        report_summary_violations(
                            &summaries[fn_frame],
                            site,
                            "a `par map` worker",
                            &mut errors,
                        );
                        report_around(&summaries[fn_frame], site, &mut errors);
                    } else if let Some(r) = ref_by_node.get(&(file_idx, arg_expr))
                        && let Some(target) = res.target(r)
                        && let Some(&fn_frame) = slot_to_fn_frame.get(&target)
                    {
                        let site = Site {
                            file: file_idx,
                            span: n.span,
                        };
                        report_summary_violations(
                            &summaries[fn_frame],
                            site,
                            "a `par map` worker",
                            &mut errors,
                        );
                        report_around(&summaries[fn_frame], site, &mut errors);
                    }
                }
            }
        }
    }

    // 8. Enforce Rule 1 (Boundary Sendability) at call sites of `thread func`s.
    for (file_idx, file) in files() {
        let ast = &file.ast;
        for n in &ast.nodes {
            if n.kind != N::Call {
                continue;
            }
            let Some(&callee_id) = n.children.first() else {
                continue;
            };
            let called = ref_by_node.get(&(file_idx, callee_id)).and_then(|r| res.target(r)).filter(|slot| thread_fn_slots.contains(slot));
            let Some(called) = called else { continue };
            let function = slot_to_fn_frame.get(&called).map(|&frame| (res.frames[frame].file, res.frames[frame].owner));
            if function.is_some_and(|function| objects.refused.contains(&function)) {
                continue;
            }
            for &arg_id in &n.children[1..] {
                let expr_id = if ast.nodes[arg_id].kind == N::Argument {
                    match ast.nodes[arg_id].children.last() {
                        Some(&id) => id,
                        None => continue,
                    }
                } else {
                    arg_id
                };
                let expr = &ast.nodes[expr_id];
                let arg_site = Site {
                    file: file_idx,
                    span: expr.span,
                };
                // Reject ambient roots (`me`, `nodes`, `scene`, `world`) and `me.*`.
                if let Some(root_name) = expr.span.text(file.source)
                    && AMBIENT_ROOTS.contains(&root_name)
                    && ref_by_node
                        .get(&(file_idx, expr_id))
                        .and_then(|r| res.target(r))
                        .is_none()
                {
                    errors.push(
                        arg_site
                            .error(
                                "C001",
                                format!(
                                    "`{root_name}` is ambient simulation state and cannot be sent to a `thread func`."
                                ),
                            )
                            .with_help("Pass a plain data value or `freeze(...)` snapshot instead."),
                    );
                    continue;
                }
                if objects.this.contains(&(file_idx, expr_id)) {
                    let message = "`this` is an object, and a `thread func` gets copies of values and no object. Give it what it needs of this one.";
                    errors.push(arg_site.error("C001", message));
                    continue;
                }
                if expr.kind == N::Lambda {
                    if let Some(&lf) = node_to_frame.get(&(file_idx, expr_id))
                        && let Some((vname, &vsite)) = summaries[lf].var_captures.iter().next()
                    {
                        errors.push(
                            arg_site
                                .error(
                                    "C002",
                                    format!(
                                        "Closure captures mutable `var` `{vname}` and cannot be sent to a `thread func`."
                                    ),
                                )
                                .with_related_msg(vsite, "mutable `var` declared here")
                                .with_help("Capture an immutable `let` value instead."),
                        );
                    }
                    continue;
                }
                if let Some(r) = ref_by_node.get(&(file_idx, expr_id))
                    && let Some(target) = res.target(r)
                {
                    if class_slots.contains(&target) {
                        let name = &res.binding(target).name;
                        errors.push(
                            arg_site
                                .error(
                                    "C001",
                                    format!(
                                        "`{name}` is a live class/behaviour instance and cannot be sent to a `thread func`."
                                    ),
                                )
                                .with_related_msg(res.binding(target).site, "class instance declared here")
                                .with_help("Copy the needed fields into a struct."),
                        );
                        continue;
                    }
                    if let Some(&lf) = slot_to_fn_frame.get(&target)
                        && let Some((vname, &vsite)) = summaries[lf].var_captures.iter().next()
                    {
                        let name = &res.binding(target).name;
                        errors.push(
                            arg_site
                                .error(
                                    "C002",
                                    format!(
                                        "Closure `{name}` captures mutable `var` `{vname}` and cannot be sent to a `thread func`."
                                    ),
                                )
                                .with_related_msg(vsite, "mutable `var` declared here")
                                .with_help("Pass pure data instead of a mutable closure."),
                        );
                        continue;
                    }
                    if mutable_container_slots.contains(&target) {
                        hints.push(FreezeHint {
                            site: arg_site,
                            label: "/* implicit freeze copy */".into(),
                        });
                    }
                } else if matches!(expr.kind, N::List | N::Object) {
                    hints.push(FreezeHint {
                        site: arg_site,
                        label: "/* implicit freeze copy */".into(),
                    });
                } else if expr.kind == N::Construction
                    && let Some(cname) = expr
                        .children
                        .first()
                        .and_then(|&c| file.ast.nodes[c].span.text(file.source))
                    && class_names.contains(cname)
                {
                    errors.push(
                        arg_site
                            .error(
                                "C001",
                                format!(
                                    "Live `{cname}` instance cannot be sent to a `thread func`."
                                ),
                            )
                            .with_help("Pass a plain struct instead."),
                    );
                }
            }
        }
    }

    (errors, hints)
}

/// The function of a `par map` gets one item and nothing else.
fn report_around(summary: &FnSummary, site: Site, errors: &mut Vec<Diagnostic>) {
    for (name, &declared) in summary.around.iter().filter(|(name, _)| !summary.var_captures.contains_key(*name)) {
        errors.push(
            site.error("C002", format!("The function of a `par map` can't use `{name}` from around it."))
                .with_related_msg(declared, "declared here")
                .with_help("Put the value into the items."),
        );
    }
}

fn report_summary_violations(
    s: &FnSummary,
    site: Site,
    context: &str,
    errors: &mut Vec<Diagnostic>,
) {
    for name in s.engine_calls.keys() {
        errors.push(
            site.error("C003", worker_call_message(name))
                .with_help(format!("Remove the engine call before running inside {context}.")),
        );
    }
    for name in s.starts.keys() {
        errors.push(site.error("C003", starts_message(name)));
    }
    for word in s.remembers.keys() {
        errors.push(site.error("C003", remembers_message(word)));
    }
    for time in s.pauses.keys() {
        errors.push(site.error("C003", pauses_message(time)));
    }
    for hook in s.hooks.keys() {
        errors.push(site.error("C003", hook_message(hook)));
    }
    for name in s.module_vars.keys() {
        errors.push(
            site.error(
                "C004",
                format!(
                    "`{name}` is a mutable module `var` and cannot be accessed from {context}."
                ),
            )
            .with_help("Pass a parameter or `frozen` snapshot instead."),
        );
    }
    for name in s.ambient.keys() {
        errors.push(
            site.error(
                "C005",
                format!(
                    "`{name}` is ambient simulation state and cannot be accessed from {context}."
                ),
            )
            .with_help("Snapshot data before entering the worker."),
        );
    }
}
