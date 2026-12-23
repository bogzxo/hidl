mod classes;
mod collections;
mod expr;
mod host;
mod lists;
mod locals;
mod members;
mod records;
mod spatial;
mod variants;

use super::*;
use crate::{File, Resolution, Site, Slot};
use hidl_syntax::{NodeId, NodeKind as N, TokenKind as K};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerError {
    Resolution(Site),
    Unsupported(Site, &'static str),
    /// A value of the wrong type for a typed list, or a name its receiver does
    /// not have: the message to show, and what to write in place of the site.
    Element(Site, String, Option<String>),
    Invalid(VerifyError),
}
type Result<T> = std::result::Result<T, &'static str>;

/// What `list<T>` may name beyond the elements every file can have.
#[derive(Default)]
struct Items {
    /// Files checked under `typing: checked` or `strict`. The others keep the
    /// dynamic behaviour of every list `Element::parse` has no name for.
    typed: Vec<bool>,
    /// Classes whose instances are fully described by their layout: no
    /// subclass can stand in, and the host adds no members of its own.
    classes: BTreeSet<u32>,
}
impl Items {
    fn parse(&self, module: &Module, file: usize, name: &str) -> Option<Element> {
        if !self.typed[file] {
            return None;
        }
        Some(match name {
            "Vec2" | "vec2" => Element::Vec2,
            "Vec3" | "vec3" => Element::Vec3,
            "Vec4" | "vec4" => Element::Vec4,
            _ => {
                let class = single(module.classes.iter().filter(|c| c.name == name).map(|c| c.id));
                let cases = single(module.enums.iter().filter(|e| e.name == name).map(|e| e.id));
                match (class, cases) {
                    (Some(id), None) if self.classes.contains(&id) => Element::Class(id),
                    (None, Some(id)) => Element::Enum(id),
                    (None, None) if name == "quat" => Element::Quat,
                    (None, None) if name == "mat4" => Element::Mat4,
                    _ => return None,
                }
            }
        })
    }
}

struct Context<'r, 's> {
    items: Items,
    /// Set together with the "element type" error.
    mismatch: Option<String>,
    /// What to write instead of the source `mismatch` is about.
    suggestion: Option<String>,
    starts: Option<Vec<crate::bytecode::InitRange>>,
    constructors: Vec<Constructor>,
    symbols: Option<crate::bytecode::Symbols>,
    shapes: &'r crate::shapes::Analysis,
    res: &'r Resolution<'s>,
    world: Option<&'r crate::gameplay::WorldSchema>,
    module: Module,
    site: Site,
    owners: BTreeMap<(usize, NodeId), FnId>,
    slots: BTreeMap<(usize, NodeId), Slot>,
    refs: BTreeMap<(usize, NodeId), Slot>,
    builtins: BTreeMap<(usize, NodeId), &'static str>,
    /// Names that stand for themselves.
    words: BTreeSet<(usize, NodeId)>,
    functions: BTreeMap<Slot, FnId>,
    globals: BTreeMap<Slot, Global>,
    cells: BTreeMap<Slot, Cell>,
    known: BTreeSet<FnId>,
    inferring: BTreeSet<FnId>,
    class_cells: BTreeMap<FnId, Cell>,
    extensions: BTreeMap<FnId, Vec<FnId>>,
    extension_receivers: BTreeMap<FnId, Cell>,
    active_defaults: BTreeSet<(usize, NodeId)>,
    expanded_fields: usize,
    conversions: BTreeMap<u32, FnId>,
    thread_functions: BTreeSet<FnId>,
    par_loop_id: u32,
    warnings: Vec<crate::Diagnostic>,
    class_ids: BTreeMap<(usize, NodeId), u32>,
    class_fn_to_id: BTreeMap<FnId, u32>,
    class_events: BTreeMap<u32, BTreeSet<String>>,
    /// What a declaration with a `?` holds when it is not null.
    present: BTreeMap<(usize, NodeId), Option<Type>>,
    /// The classes that are behaviours.
    behaviours: BTreeSet<u32>,
    enum_ids: BTreeMap<(usize, NodeId), u32>,
}

impl Context<'_, '_> {
    pub(super) fn register_host_function(&mut self, name: &str) {
        if !name.is_empty() && !self.module.host_functions.iter().any(|n| n == name) {
            self.module.host_functions.push(name.to_owned());
        }
    }

    pub(super) fn class_field_slot(&self, class_id: u32, name: &str) -> Option<(u16, Type)> {
        let layout = self.module.classes.get(class_id as usize)?;
        layout
            .fields
            .iter()
            .enumerate()
            .find(|(_, (fname, _))| fname == name)
            .and_then(|(idx, (_, ty))| Some((u16::try_from(idx).ok()?, *ty)))
    }

    /// Whether a class of the program has a function of this name.
    pub(super) fn named_function(&self, name: &str) -> bool {
        self.res.files.iter().any(|file| {
            let nodes = &file.ast.nodes;
            let classes = nodes.iter().filter(|node| node.kind == N::Class);
            let mut functions = classes.flat_map(|class| &class.children);
            functions.any(|&id| {
                nodes[id].kind == N::Function
                    && nodes[id].name.and_then(|s| s.text(file.source)) == Some(name)
            })
        })
    }

    pub(super) fn class_has_event(&self, class_id: u32, name: &str) -> bool {
        self.class_events
            .get(&class_id)
            .is_some_and(|ev| ev.contains(name))
    }

    fn register_classes_and_enums(&mut self) -> Result<()> {
        let oop_meta = crate::oop::analyze(self.res);

        // Pass 1: register class and enum shells so cross-references resolve in `annotation`.
        for (file_idx, file) in self.res.files.iter().enumerate() {
            let nodes = &file.ast.nodes;
            for &id in &nodes[file.ast.root].children {
                let n = &nodes[id];
                let Some(name) = n.name.and_then(|s| s.text(file.source)) else {
                    continue;
                };
                match n.kind {
                    N::Class => {
                        let cid = self.module.classes.len() as u32;
                        let sealed = oop_meta
                            .classes
                            .get(name)
                            .is_none_or(|c| c.modifier == crate::oop::ClassModifier::Sealed);
                        self.class_ids.insert((file_idx, id), cid);
                        if classes::is_behaviour(file, id) {
                            self.behaviours.insert(cid);
                        } else if sealed {
                            self.items.classes.insert(cid);
                        }
                        self.module.classes.push(ClassLayout {
                            id: cid,
                            name: name.to_owned(),
                            fields: Vec::new(),
                            methods: Vec::new(),
                            sealed,
                        });
                    }
                    N::Enum | N::Union => {
                        let eid = self.module.enums.len() as u32;
                        self.enum_ids.insert((file_idx, id), eid);
                        self.module.enums.push(EnumLayout {
                            id: eid,
                            name: name.to_owned(),
                            variants: Vec::new(),
                        });
                    }
                    _ => {}
                }
            }
        }

        // Pass 2: populate field layouts, event sets, and enum variant tags/payload types.
        // Tags number every variant of the module, so a tag test on a dynamic
        // value never accepts a case of another enum.
        let mut next_tag = 0u32;
        for (file_idx, file) in self.res.files.iter().enumerate() {
            let nodes = &file.ast.nodes;
            for &id in &nodes[file.ast.root].children {
                let n = &nodes[id];
                match n.kind {
                    N::Class => {
                        let Some(&cid) = self.class_ids.get(&(file_idx, id)) else {
                            continue;
                        };
                        let mut fields = Vec::new();
                        let mut events = BTreeSet::new();
                        let behaviour = self.behaviours.contains(&cid);
                        for &child in &n.children {
                            let m = &nodes[child];
                            let Some(mname) = m.name.and_then(|s| s.text(file.source)) else {
                                continue;
                            };
                            match m.kind {
                                // A behaviour keeps its parameters like fields.
                                N::Parameter if !behaviour => {}
                                N::Parameter | N::Field | N::Let | N::Var | N::Const => {
                                    let fty = annotation(
                                        &mut self.module,
                                        self.shapes,
                                        &self.items,
                                        file_idx,
                                        file,
                                        child,
                                    )?
                                    .unwrap_or(Type::Dynamic);
                                    // A field that starts out null reads as
                                    // null until it is assigned, so its slot
                                    // can only promise a type that includes null.
                                    let starts_null = classes::default_value(file, child)
                                        .is_none_or(|init| {
                                            nodes[init].span.text(file.source) == Some("null")
                                        });
                                    let nullable = matches!(fty, Type::Class(_) | Type::Enum(_));
                                    // A parameter without a default always gets a value.
                                    let starts_null = starts_null
                                        && !(m.kind == N::Parameter
                                            && classes::default_value(file, child).is_none());
                                    let fty = if starts_null && !nullable
                                        || behaviour && !classes::fixed(fty)
                                    {
                                        Type::Dynamic
                                    } else {
                                        fty
                                    };
                                    fields.push((mname.to_owned(), fty));
                                }
                                N::Event => {
                                    events.insert(mname.to_owned());
                                }
                                _ => {}
                            }
                        }
                        if behaviour {
                            fields.extend(classes::HIDDEN.map(|name| (name.into(), Type::Dynamic)));
                        }
                        self.module.classes[cid as usize].fields = fields;
                        if !events.is_empty() {
                            self.class_events.insert(cid, events);
                        }
                    }
                    N::Enum | N::Union => {
                        let Some(&eid) = self.enum_ids.get(&(file_idx, id)) else {
                            continue;
                        };
                        let ty_name = n
                            .name
                            .and_then(|s| s.text(file.source))
                            .unwrap_or_default();
                        let mut variants = Vec::new();
                        for &child in &n.children {
                            let v = &nodes[child];
                            if v.kind != N::Variant {
                                continue;
                            }
                            let Some(vname) = v.name.and_then(|s| s.text(file.source)) else {
                                continue;
                            };
                            let mut payload_types = Vec::new();
                            for &p in &v.children {
                                if nodes[p].kind == N::Parameter {
                                    let pty = annotation(
                                        &mut self.module,
                                        self.shapes,
                                        &self.items,
                                        file_idx,
                                        file,
                                        p,
                                    )?
                                    .unwrap_or(Type::Dynamic);
                                    payload_types.push(pty);
                                }
                            }
                            let tag = next_tag;
                            next_tag += 1;
                            variants.push(EnumVariantLayout {
                                name: vname.to_owned(),
                                tag,
                                identity: format!("$hidl.case:{}::{ty_name}.{vname}", file.path),
                                payload_types,
                            });
                        }
                        self.module.enums[eid as usize].variants = variants;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

/// Lower the supported, error-free resolved subset. Never run a source hook.
pub fn lower(res: &Resolution<'_>) -> std::result::Result<Module, LowerError> {
    lower_checked(res, &crate::shapes::analyze(res))
}
pub(crate) fn lower_checked(
    res: &Resolution<'_>,
    shapes: &crate::shapes::Analysis,
) -> std::result::Result<Module, LowerError> {
    lower_with_buttons(res, shapes, &[])
}
pub(crate) fn lower_with_buttons(
    res: &Resolution<'_>,
    shapes: &crate::shapes::Analysis,
    buttons: &[&str],
) -> std::result::Result<Module, LowerError> {
    let mode = crate::bytecode::effective_typing_mode(res, None);
    Ok(lower_symbols(res, shapes, buttons, mode, false, false, None)?.0)
}
pub(crate) fn lower_symbols(
    res: &Resolution<'_>,
    shapes: &crate::shapes::Analysis,
    buttons: &[&str],
    mode: crate::types::TypingMode,
    debug: bool,
    reload: bool,
    world: Option<&crate::gameplay::WorldSchema>,
) -> std::result::Result<
    (
        Module,
        Option<crate::bytecode::Symbols>,
        crate::bytecode::Names,
        Vec<crate::Diagnostic>,
    ),
    LowerError,
> {
    if let Some(e) = res.errors.iter().find(|e| e.severity.is_error()) {
        return Err(LowerError::Resolution(e.site));
    }
    if let Some(project) = res.project.as_ref().or(res.scripts.as_ref())
        && let Some(parts) = project.parts.values().find(|parts| parts.len() > 1)
    {
        return Err(LowerError::Unsupported(
            res.binding(parts[0]).site,
            "partial type execution",
        ));
    }
    if let Some(e) = shapes.errors.iter().find(|e| e.severity.is_error()) {
        return Err(LowerError::Unsupported(e.site, e.code));
    }
    let strictly = mode != crate::types::TypingMode::Loose;
    let mut cx = Context {
        items: Items {
            typed: res
                .files
                .iter()
                .map(|f| strictly && !crate::types::has_loose_header(f.source))
                .collect(),
            classes: BTreeSet::new(),
        },
        mismatch: None,
        suggestion: None,
        starts: reload.then(Vec::new),
        constructors: vec![],
        symbols: debug.then(Default::default),
        shapes,
        res,
        world,
        module: Module::default(),
        site: Site {
            file: 0,
            span: Span::default(),
        },
        owners: BTreeMap::new(),
        slots: BTreeMap::new(),
        refs: BTreeMap::new(),
        builtins: BTreeMap::new(),
        words: BTreeSet::new(),
        functions: BTreeMap::new(),
        globals: BTreeMap::new(),
        cells: BTreeMap::new(),
        known: BTreeSet::new(),
        inferring: BTreeSet::new(),
        class_cells: BTreeMap::new(),
        extensions: BTreeMap::new(),
        extension_receivers: BTreeMap::new(),
        active_defaults: BTreeSet::new(),
        expanded_fields: 0,
        conversions: BTreeMap::new(),
        thread_functions: BTreeSet::new(),
        par_loop_id: 0,
        warnings: Vec::new(),
        class_ids: BTreeMap::new(),
        class_fn_to_id: BTreeMap::new(),
        class_events: BTreeMap::new(),
        present: BTreeMap::new(),
        behaviours: BTreeSet::new(),
        enum_ids: BTreeMap::new(),
    };
    cx.module.motion_buttons = buttons.iter().map(|name| (*name).to_owned()).collect();
    cx.module.records = shapes
        .shapes
        .iter()
        .map(crate::shapes::Shape::identity)
        .collect();
    if let Err(reason) = cx.build() {
        return Err(match cx.mismatch.take() {
            Some(message) => LowerError::Element(cx.site, message, cx.suggestion.take()),
            None => LowerError::Unsupported(cx.site, reason),
        });
    }
    cx.module.thread_functions = cx.thread_functions.iter().copied().collect();
    if reload {
        cx.reload_conversions()
            .map_err(|msg| LowerError::Unsupported(cx.site, msg))?;
    }
    verify(&cx.module).map_err(LowerError::Invalid)?;
    let mut cell_names: BTreeMap<Cell, String> = cx
        .cells
        .into_iter()
        .map(|(slot, id)| (id, res.binding(slot).name.clone()))
        .collect();
    for (&fn_id, &cell_id) in &cx.class_cells {
        cell_names
            .entry(cell_id)
            .or_insert_with(|| format!("<this:{}>", cx.module.functions[fn_id].name));
    }
    for (&fn_id, &cell_id) in &cx.extension_receivers {
        cell_names
            .entry(cell_id)
            .or_insert_with(|| format!("<ext_this:{}>", cx.module.functions[fn_id].name));
    }
    for cell_id in cx.module.cells.keys() {
        cell_names
            .entry(cell_id)
            // Its number is another one as soon as something is added before it.
            .or_insert_with(|| "<synth_cell>".into());
    }
    let names = crate::bytecode::Names {
        starts: cx.starts.unwrap_or_default(),
        globals: cx
            .globals
            .into_iter()
            .map(|(slot, id)| (id, (slot.frame, res.binding(slot).name.clone())))
            .collect(),
        cells: cell_names,
        constructors: cx.constructors,
    };
    Ok((cx.module, cx.symbols, names, cx.warnings))
}

/// The only item. A name two modules declare stays dynamic here: the
/// annotation text alone does not say which declaration it means.
fn single<T>(mut ids: impl Iterator<Item = T>) -> Option<T> {
    let first = ids.next()?;
    ids.next().is_none().then_some(first)
}

/// The type a declaration like `x: f32?` has without its mark, for the types
/// that do not have room for null themselves.
fn present(file: &File<'_>, id: NodeId) -> Option<Type> {
    let ast = &file.ast;
    let mut children = ast.nodes[id].children.iter();
    let &ty = children.find(|&&c| ast.nodes[c].kind == N::Type)?;
    let [name, mark] = ast.tokens_in(ast.nodes[ty].span) else {
        return None;
    };
    if mark.span.text(file.source) != Some("?") {
        return None;
    }
    match name.span.text(file.source)? {
        "vec2" => Some(Type::Vec2),
        "vec3" => Some(Type::Vec3),
        "vec4" => Some(Type::Vec4),
        name => Element::parse(name).filter(|el| *el != Element::U8).map(Element::ty),
    }
}

fn annotation(
    module: &mut Module,
    shapes: &crate::shapes::Analysis,
    items: &Items,
    index: usize,
    file: &File<'_>,
    id: NodeId,
) -> Result<Option<Type>> {
    let ast = &file.ast;
    for &child in &ast.nodes[id].children {
        let n = &ast.nodes[child];
        if n.kind == N::Type {
            if n.operator.and_then(|s| s.text(file.source)) == Some("frozen") {
                return Ok(Some(Type::Frozen));
            }
            if !shapes.shapes.is_empty()
                && let Some(ty) = shapes.nominal(index, &crate::shapes::spelling(file, n.span))
            {
                return Ok(Some(ty));
            }
            let tokens = ast.tokens_in(n.span);
            if tokens.first().and_then(|t| t.span.text(file.source)) == Some("(")
                && tokens.last().and_then(|t| t.span.text(file.source)) == Some(")")
            {
                let fields = n
                    .children
                    .iter()
                    .map(|&id| {
                        let name = crate::shapes::spelling(file, ast.nodes[id].span);
                        Element::parse(&name)
                            .map(Element::ty)
                            .or_else(|| shapes.nominal(index, &name))
                            .ok_or("unsupported tuple field")
                    })
                    .collect::<Result<Vec<_>>>()?;
                if fields.len() < 2 {
                    return Err("wrong tuple length");
                }
                let index = module
                    .products
                    .iter()
                    .position(|t| *t == fields)
                    .unwrap_or_else(|| {
                        module.products.push(fields);
                        module.products.len() - 1
                    });
                return Ok(Some(Type::Product(
                    index.try_into().map_err(|_| "too many tuple signatures")?,
                )));
            }
            if tokens.len() != 1 {
                // A trailing '>' may share its scanner token with the initializer '='.
                let token = |i: usize| {
                    let mut span = tokens.get(i)?.span;
                    span.end = span.end.min(n.span.end);
                    span.text(file.source)
                };
                if token(0) == Some("frozen") {
                    return Ok(Some(Type::Frozen));
                }
                if token(0) == Some("Task") {
                    return Ok(Some(Type::Task));
                }
                if tokens.len() == 4
                    && token(0) == Some("Buffer")
                    && token(1) == Some("<")
                    && token(3) == Some(">")
                    && let Some(kind) = token(2)
                        .and_then(Element::parse)
                        .filter(|e| e.to_buffer_elem().is_some())
                {
                    return Ok(Some(Type::Buffer(kind)));
                }
                if token(0) == Some("Buffer") {
                    return Ok(Some(Type::Dynamic));
                }
                if tokens.len() == 4
                    && token(0) == Some("list")
                    && token(1) == Some("<")
                    && token(3) == Some(">")
                    && let Some(kind) = token(2).and_then(|name| {
                        Element::parse(name).or_else(|| items.parse(module, index, name))
                    })
                {
                    return Ok(Some(Type::List(kind)));
                }
                if tokens.len() == 6
                    && token(0) == Some("map")
                    && token(1) == Some("<")
                    && token(2) == Some("text")
                    && token(3) == Some(",")
                    && token(5) == Some(">")
                    && let Some(kind) = token(4).and_then(Element::parse)
                {
                    return Ok(Some(Type::Map(kind)));
                }
                // An instance or a case may be null anyway, so the type says
                // as much with the mark as without.
                let nullable = tokens.len() == 2 && token(1) == Some("?");
                if let Some(ty) = token(0).filter(|_| nullable).and_then(|name| {
                    let classes = module.classes.iter().filter(|c| c.name == name);
                    let enums = module.enums.iter().filter(|e| e.name == name);
                    let class = classes.map(|c| Type::Class(c.id));
                    single(class.chain(enums.map(|e| Type::Enum(e.id))))
                }) {
                    return Ok(Some(ty));
                }
                return Ok(Some(Type::Dynamic));
            }
            return Ok(Some(match tokens[0].span.text(file.source).unwrap() {
                "int" => Type::Int,
                "float" | "f64" | "number" => Type::F64,
                "f32" => Type::F32,
                "Vec2" | "vec2" => Type::Vec2,
                "Vec3" | "vec3" => Type::Vec3,
                "Vec4" | "vec4" => Type::Vec4,
                "text" => Type::Str,
                "bool" => Type::Bool,
                "Task" => Type::Task,
                "frozen" => Type::Frozen,
                "dynamic" | "Buffer" => Type::Dynamic,
                "motion" => Type::Motion,
                name => {
                    if let Some(u) = Unit::parse(name) {
                        Type::Measure(u)
                    } else if let Some(id) =
                        single(module.classes.iter().filter(|c| c.name == name).map(|c| c.id))
                    {
                        Type::Class(id)
                    } else if let Some(id) =
                        single(module.enums.iter().filter(|e| e.name == name).map(|e| e.id))
                    {
                        Type::Enum(id)
                    } else if module.classes.iter().any(|c| c.name == name)
                        || module.enums.iter().any(|e| e.name == name)
                    {
                        Type::Dynamic
                    } else {
                        // A script's own type of this name comes first.
                        match name {
                            "quat" => Type::Quat,
                            "mat4" => Type::Mat4,
                            _ => Type::Dynamic,
                        }
                    }
                }
            }));
        }
    }
    Ok(None)
}
impl Context<'_, '_> {
    fn build(&mut self) -> Result<()> {
        for (i, file) in self.res.files.iter().enumerate() {
            let ast = &file.ast;
            self.site = Site {
                file: i,
                span: ast.nodes[ast.root].span,
            };
            if file.source.is_empty() {
                return Err("empty file has no instruction span");
            }
            self.module.files.push(SourceData {
                path: file.path.clone(),
                text: file.source.into(),
            });
            // C1 flattens long operator chains. Bound recursive lowering
            // separately before entering any expression or nested function.
            let mut depths = vec![];
            for n in &ast.nodes {
                let d = 1 + n
                    .children
                    .iter()
                    .map(|&c| depths[c])
                    .max()
                    .unwrap_or(0usize);
                if d > 48 {
                    self.site.span = n.span;
                    return Err("lowering depth limit");
                }
                depths.push(d);
            }
        }
        for r in &self.res.references {
            if let Some(slot) = self.res.target(r) {
                self.refs.insert((r.site.file, r.node), slot);
            } else if let crate::Access::Builtin(name) = r.access {
                self.builtins.insert((r.site.file, r.node), name);
            } else if r.access == crate::Access::Word {
                self.words.insert((r.site.file, r.node));
            }
        }
        self.register_classes_and_enums()?;
        for (i, frame) in self.res.frames.iter().enumerate() {
            let file = &self.res.files[frame.file];
            let ast = &file.ast;
            let node = &ast.nodes[frame.owner];
            let id = self.module.functions.next_key();
            self.site = Site {
                file: frame.file,
                span: node.span,
            };
            self.owners.insert((frame.file, frame.owner), id);
            for (index, b) in frame.slots.iter().enumerate() {
                self.slots
                    .insert((frame.file, b.node), Slot { frame: i, index });
            }
            let name =
                node.name
                    .and_then(|s| s.text(file.source))
                    .unwrap_or(if node.kind == N::File {
                        "<init>"
                    } else {
                        "<lambda>"
                    });
            let mut f = Function::new(name, Source(frame.file as u32), node.span);
            match node.kind {
                N::File => {
                    self.known.insert(id);
                }
                N::Function | N::Lambda => {
                    if node.operator.and_then(|s| s.text(file.source)) == Some("thread") {
                        self.thread_functions.insert(id);
                    }
                    if node.kind == N::Function
                        && ast.nodes[ast.root]
                            .children
                            .binary_search(&frame.owner)
                            .is_ok()
                    {
                        let slot = *self
                            .slots
                            .get(&(frame.file, frame.owner))
                            .ok_or("missing function slot")?;
                        self.functions.insert(slot, id);
                    } else {
                        f.parent = frame.parent.map(|n| FnId(n as u32));
                    }
                    if node.kind == N::Function
                        && ast
                            .tokens_in(node.span)
                            .iter()
                            .take_while(|t| t.span.text(file.source) != Some("func"))
                            .any(|t| t.span.text(file.source) == Some("comptime"))
                    {
                        return Err("staged function");
                    }
                    if node.kind == N::Lambda && node.name.is_some() {
                        f.params.push(Type::Dynamic);
                    }
                    for &c in &node.children {
                        let child = &ast.nodes[c];
                        match child.kind {
                            N::Parameter => {
                                if child
                                    .children
                                    .iter()
                                    .any(|&p| !matches!(ast.nodes[p].kind, N::Type | N::Annotation))
                                {
                                    return Err("default parameters");
                                }
                                f.params.push(
                                    annotation(&mut self.module, self.shapes, &self.items, frame.file, file, c)?
                                        .unwrap_or(Type::Dynamic),
                                );
                            }
                            N::Annotation | N::TypeParameter => {
                                // Erase generic type parameters / metadata annotations in MIR.
                            }
                            _ => {}
                        }
                    }
                    if let Some(ty) =
                        annotation(&mut self.module, self.shapes, &self.items, frame.file, file, frame.owner)?
                    {
                        f.result = ty;
                        self.known.insert(id);
                    }
                }
                N::Class => {
                    let slot = *self
                        .slots
                        .get(&(frame.file, frame.owner))
                        .ok_or("missing class slot")?;
                    self.functions.insert(slot, id);
                    let params = classes::parameters(file, frame.owner);
                    f.params.resize(params.len(), Type::Dynamic);
                    f.params.resize(
                        params.len()
                            + params
                                .iter()
                                .filter(|&&param| classes::default_value(file, param).is_some())
                                .count(),
                        Type::Bool,
                    );
                    let behaviour = classes::is_behaviour(file, frame.owner);
                    if behaviour {
                        f.params.push(Type::Dynamic);
                    }
                    let class_ty = match self.class_ids.get(&(frame.file, frame.owner)) {
                        Some(&cid) => {
                            self.class_fn_to_id.insert(id, cid);
                            Type::Class(cid)
                        }
                        None => Type::Dynamic,
                    };
                    // The host makes behaviours and holds them as dynamic values.
                    f.result = if behaviour { Type::Dynamic } else { class_ty };
                    self.known.insert(id);
                    let cell = self.module.cells.push(Storage {
                        owner: id,
                        ty: class_ty,
                        mutable: false,
                    });
                    self.class_cells.insert(id, cell);
                }
                N::Panel
                | N::Extend
                | N::Shape
                | N::Interface
                | N::Handler
                | N::Event
                | N::Construction
                | N::Property
                | N::Macro
                | N::Generator
                | N::Quote => {}
                _ => return Err("unsupported function owner"),
            }
            self.module.functions.push(f);
        }
        self.link_class_extensions();
        for &index in self.res.groups.iter().flatten() {
            let id = FnId(index as u32);
            self.module.initializers.push(id);
            self.compile(id)?;
        }
        for id in self.functions.values().copied().collect::<Vec<_>>() {
            self.compile(id)?;
        }
        self.compile_conversions()?;
        // Ensure non-callable owner frames (handlers, panels, classes, etc.) have a valid entry block.
        for index in 0..self.module.functions.len() {
            let id = FnId(index as u32);
            if self.module.functions[id].blocks.is_empty() {
                let span = self.module.functions[id].span;
                let mut f = self.module.functions[id].clone();
                f.params.clear();
                f.captures.clear();
                f.result = Type::Unit;
                let b = f.blocks.push(BlockData {
                    params: vec![],
                    insts: vec![],
                    end: Some(Terminator {
                        term: Term::Return(None),
                        span,
                        effects: Effects::PURE,
                    }),
                });
                let _ = b;
                self.module.functions[id] = f;
            }
        }
        Ok(())
    }
    fn compile(&mut self, id: FnId) -> Result<()> {
        if !self.module.functions[id].blocks.is_empty() {
            return Ok(());
        }
        if self.inferring.len() >= 32 || !self.inferring.insert(id) {
            return Err("call needs a result annotation before inference");
        }
        let frame = &self.res.frames[id.0 as usize];
        let file = &self.res.files[frame.file];
        let node = &file.ast.nodes[frame.owner];
        self.site = Site {
            file: frame.file,
            span: node.span,
        };
        let mut signature = self.module.functions[id].clone();
        let captures: Vec<_> = frame
            .captures
            .iter()
            .filter(|c| self.class_member(c.origin).is_none())
            .collect();
        for capture in &captures {
            let cell = *self
                .cells
                .get(&capture.origin)
                .ok_or("capture before binding or recursive closure")?;
            signature.captures.push(cell);
        }
        if let Some(cell) = self.inherited_receiver(id) {
            signature.captures.push(cell);
        }
        let result = self.known.contains(&id).then_some(signature.result);
        let argc = signature.params.len();
        let builder = Builder::new(signature)?;
        let mut body = Body {
            implicit: None,
            receiver_cell: None,
            receivers: vec![],
            cx: self,
            file,
            index: frame.file,
            id,
            builder,
            current: Some(Block(0)),
            locals: BTreeMap::new(),
            loops: vec![],
            result,
            present: BTreeMap::new(),
            tuples: BTreeMap::new(),
        };
        let params = body.builder.function().blocks[Block(0)].params.clone();
        if node.kind != N::Class {
            let parameters = (node.kind == N::Lambda && node.name.is_some())
                .then_some(frame.owner)
                .into_iter()
                .chain(classes::parameters(file, frame.owner));
            let timed = classes::is_tick(file, frame.owner)
                && body.cx.inherited_receiver(id).is_some();
            for (parameter, &value) in parameters.zip(&params[..argc]) {
                let slot = body.cx.slots[&(frame.file, parameter)];
                let mut value = value;
                // The host passes the length of a tick, which is a number, so
                // `on tick(dt)` needs no annotation to be typed.
                if timed && body.builder.ty(value)? == Type::Dynamic {
                    let span = body.cx.res.binding(slot).site.span;
                    value = body.emit(Op::CastNum, &[value], Type::F32, span)?;
                }
                body.bind(slot, value, body.cx.res.binding(slot).site.span)?;
            }
        }
        if let Some(&cell) = body.cx.extension_receivers.get(&id) {
            body.receiver_cell = Some(body.emit(
                Op::NewCell(cell),
                &[params[argc - 1]],
                Type::Cell(cell),
                node.span,
            )?);
        } else if body.cx.inherited_receiver(id).is_some() {
            body.receiver_cell = params.last().copied();
        }
        body.record_receiver()?;
        for (capture, &v) in captures.into_iter().zip(&params[argc..]) {
            body.locals.insert(capture.origin, Place::Cell(v));
            body.record_local(capture.origin, v)?;
        }
        let tail = if node.kind == N::File {
            if body.cx.starts.is_some() {
                for &child in &node.children {
                    let start = body.position()?;
                    let first = body.cx.module.globals.len();
                    body.statements(&[child], false)?;
                    let end = body.position()?;
                    if start != end {
                        let globals = first..body.cx.module.globals.len();
                        body.cx
                            .starts
                            .as_mut()
                            .unwrap()
                            .push(crate::bytecode::InitRange {
                                id,
                                start,
                                end,
                                globals,
                            });
                    }
                }
                None
            } else {
                body.statements(&node.children, false)?
            }
        } else if node.kind == N::Class {
            Some(body.class_body(frame.owner, &params[..argc])?)
        } else {
            let last = *node.children.last().ok_or("missing function body")?;
            if file.ast.nodes[last].kind == N::Block {
                body.statements(&file.ast.nodes[last].children, true)?
            } else {
                let value = body.given_back(last);
                body.arrived(value)?
            }
        };
        if body.current.is_some() {
            let mut exit = node.span;
            if body.cx.symbols.is_some()
                && node.kind != N::File
                && let Some(&last) = node.children.last()
            {
                let end = &file.ast.nodes[last];
                exit = if end.kind == N::Block {
                    end.children
                        .last()
                        .map(|&id| &file.ast.nodes[id])
                        .filter(|n| n.kind == N::Tail)
                        .map_or(
                            Span {
                                start: end.span.end.saturating_sub(1),
                                end: end.span.end,
                            },
                            |n| n.span,
                        )
                } else {
                    end.span
                };
            }
            body.ret(tail, exit)?;
        }
        let result = body.result.unwrap_or(Type::Unit);
        let mut function = body.finish()?;
        function.result = result;
        self.module.functions[id] = function;
        self.known.insert(id);
        self.inferring.remove(&id);
        Ok(())
    }
}

/// What lowering an expression ends with if none of its ways gets to its end.
const LEFT: &str = "nothing gets to the end of this expression";

#[derive(Clone, Copy)]
enum Place {
    Ssa(Var),
    Cell(Value),
}
struct Body<'a, 'r, 's> {
    implicit: Option<Value>,
    receiver_cell: Option<Value>,
    receivers: Vec<BTreeMap<String, Value>>,
    cx: &'a mut Context<'r, 's>,
    file: &'r File<'s>,
    index: usize,
    id: FnId,
    builder: Builder,
    current: Option<Block>,
    locals: BTreeMap<Slot, Place>,
    loops: Vec<(Block, Block)>,
    result: Option<Type>,
    /// The types of dynamic values that are null otherwise.
    present: BTreeMap<Value, Type>,
    /// What is in the tuples this body writes, which are vectors where one is expected.
    tuples: BTreeMap<Value, Args>,
}
impl Body<'_, '_, '_> {
    fn position(&self) -> Result<(Block, usize)> {
        let b = self.here()?;
        Ok((b, self.builder.function().blocks[b].insts.len()))
    }
    /// The function, and for a debugger where its variables are.
    fn finish(self) -> Result<Function> {
        let own = match self.cx.symbols {
            Some(_) => self.builder.own().clone(),
            None => BTreeMap::new(),
        };
        let mut function = self.builder.finish()?;
        let Some(symbols) = &mut self.cx.symbols else {
            return Ok(function);
        };
        let changes = symbols.pending.range((self.id, Block(0), 0)..(FnId(self.id.0 + 1), Block(0), 0));
        let changes: Vec<_> = changes
            .map(|(&(_, block, index), locals)| ((block, index), locals.as_slice()))
            .collect();
        let vars = |slot| match self.locals.get(&slot) {
            Some(&Place::Ssa(var)) => Some(var),
            _ => None,
        };
        for (block, start) in locals::settle(&mut function, &own, vars, &changes) {
            symbols.begins.insert((self.id, block), start);
        }
        Ok(function)
    }
    fn at(&mut self, span: Span) {
        self.cx.site = Site {
            file: self.index,
            span,
        };
    }
    fn here(&self) -> Result<Block> {
        self.current.ok_or("unreachable statement")
    }
    fn emit(&mut self, op: Op, args: &[Value], ty: Type, s: Span) -> Result<Value> {
        self.at(s);
        self.builder.emit(self.here()?, op, args, ty, s)
    }
    fn end(&mut self, term: Term, s: Span) -> Result<()> {
        self.at(s);
        self.builder.end(self.here()?, term, s)?;
        self.current = None;
        Ok(())
    }
    fn jump(&mut self, b: Block, args: &[Value], s: Span) -> Result<()> {
        self.end(Term::Jump(Edge::new(b, args)), s)
    }
    fn enter(&mut self, b: Block) -> Result<()> {
        self.builder.seal(b)?;
        self.current = Some(b);
        Ok(())
    }
    fn branch(&mut self, v: Value, yes: Block, no: Block, s: Span) -> Result<()> {
        self.end(
            Term::Branch(v, [Edge::new(yes, &[]), Edge::new(no, &[])]),
            s,
        )
    }
    fn ret(&mut self, value: Option<Value>, s: Span) -> Result<()> {
        let mut ty = value
            .map(|v| self.builder.ty(v))
            .transpose()?
            .unwrap_or(Type::Unit);
        let mut value = value.filter(|_| ty != Type::Unit);
        if let Some(expected) = self.result
            && ty != expected
        {
            if let Some(v) = value {
                value = Some(self.coerce(v, expected, s)?);
                ty = expected;
            } else {
                return Err("missing result");
            }
        }
        self.result = Some(ty);
        self.end(Term::Return(value), s)
    }
    fn target(&self, id: NodeId) -> Result<Slot> {
        self.cx
            .refs
            .get(&(self.index, id))
            .copied()
            .ok_or("missing lexical target")
    }
    fn record_local(&mut self, slot: Slot, v: Value) -> Result<()> {
        if self.cx.symbols.is_none() {
            return Ok(());
        }
        let block = self.here()?;
        let f = self.builder.function();
        let b = self.cx.res.binding(slot);
        let scope = if slot.frame != self.id.0 as usize {
            f.span
        } else {
            // Down from the function to the innermost block around it.
            let nodes = &self.file.ast.nodes;
            let around = |id: &NodeId| {
                let span = nodes[*id].span;
                span.start <= b.site.span.start && span.end >= b.site.span.end
            };
            let mut at = self.cx.res.frames.get(slot.frame).map(|frame| frame.owner);
            let mut scope = f.span;
            while let Some(id) = at {
                if matches!(nodes[id].kind, N::Block | N::For | N::Arm) {
                    scope = nodes[id].span;
                }
                at = nodes[id].children.iter().copied().find(around);
            }
            scope
        };
        self.cx
            .symbols
            .as_mut()
            .unwrap()
            .pending
            .entry((self.id, block, f.blocks[block].insts.len()))
            .or_default()
            .push(crate::bytecode::Local {
                name: b.name.clone(),
                slot,
                scope,
                reg: v.0,
            });
        Ok(())
    }
    /// `this` is no variable of the script, but a debugger shows it like one.
    fn record_receiver(&mut self) -> Result<()> {
        let Some(cell) = self.receiver_cell else {
            return Ok(());
        };
        let here = (self.id, self.here()?);
        let f = self.builder.function();
        let at = (here.0, here.1, f.blocks[here.1].insts.len());
        if let Some(symbols) = &mut self.cx.symbols {
            let slot = Slot {
                frame: self.id.0 as usize,
                index: usize::MAX,
            };
            let this = crate::bytecode::Local {
                name: "this".into(),
                slot,
                scope: f.span,
                reg: cell.0,
            };
            symbols.pending.entry(at).or_default().push(this);
        }
        Ok(())
    }
    fn bind(&mut self, slot: Slot, v: Value, s: Span) -> Result<()> {
        let binding = self.cx.res.binding(slot);
        let node = &self.file.ast.nodes[binding.node];
        let mutable = node.kind == N::Var;
        let ty = self.builder.ty(v)?;
        if !ty.public() {
            return Err("binding requires a value");
        }
        let storage = Storage {
            owner: self.id,
            ty,
            mutable,
        };
        if self.index == slot.frame
            && self.file.ast.nodes[self.file.ast.root]
                .children
                .binary_search(&binding.node)
                .is_ok()
        {
            let g = self.cx.module.globals.push(storage);
            self.cx.globals.insert(slot, g);
            if let Some(symbols) = &mut self.cx.symbols {
                symbols
                    .globals
                    .insert(g, (self.index, binding.name.clone()));
            }
            self.emit(Op::Init(g), &[v], Type::Unit, s)?;
        } else if binding.captured {
            let c = self.cx.module.cells.push(storage);
            self.cx.cells.insert(slot, c);
            let cell = self.emit(Op::NewCell(c), &[v], Type::Cell(c), s)?;
            self.locals.insert(slot, Place::Cell(cell));
            self.record_local(slot, cell)?;
        } else {
            let var = self.builder.var(ty);
            self.builder.write(self.here()?, var, v)?;
            self.locals.insert(slot, Place::Ssa(var));
            self.record_local(slot, v)?;
        }
        Ok(())
    }
    fn read(&mut self, slot: Slot, s: Span) -> Result<Value> {
        let value = self.read_slot(slot, s)?;
        if self.builder.ty(value)? == Type::Dynamic {
            let file = self.cx.res.frames[slot.frame].file;
            let node = self.cx.res.binding(slot).node;
            self.declared_present(value, file, node);
        }
        Ok(value)
    }
    fn read_slot(&mut self, slot: Slot, s: Span) -> Result<Value> {
        if let Some((name, _)) = self.cx.class_member(slot) {
            let receiver = self.this_value(s)?;
            if let Type::Class(cid) = self.builder.ty(receiver)?
                && let Some((slot_idx, field_ty)) = self.cx.class_field_slot(cid, &name)
            {
                return self.emit(
                    Op::LoadSlot {
                        class_id: cid,
                        slot: slot_idx,
                    },
                    &[receiver],
                    field_ty,
                    s,
                );
            }
            let receiver = self.coerce(receiver, Type::Dynamic, s)?;
            self.emit(Op::Member(name), &[receiver], Type::Dynamic, s)
        } else if let Some(&id) = self.cx.functions.get(&slot) {
            self.emit(Op::Function(id), &[], Type::Func(id), s)
        } else if let Some(&g) = self.cx.globals.get(&slot) {
            self.emit(Op::Load(g), &[], self.cx.module.globals[g].ty, s)
        } else {
            match self.locals.get(&slot).copied() {
                Some(Place::Ssa(var)) => self.builder.read(self.here()?, var),
                Some(Place::Cell(cell)) => {
                    let c = self.cx.cells[&slot];
                    self.emit(Op::ReadCell, &[cell], self.cx.module.cells[c].ty, s)
                }
                None => {
                    // Pattern payload bindings (e.g. union `switch` arms) default to dynamic null.
                    let n = self.emit(Op::Null, &[], Type::Null, s)?;
                    self.coerce(n, Type::Dynamic, s)
                }
            }
        }
    }
    fn closure(&mut self, id: NodeId, s: Span) -> Result<Value> {
        let target = self.cx.owners[&(self.index, id)];
        let mut args = Args::new();
        for c in &self.cx.res.frames[target.0 as usize].captures {
            if self.cx.class_member(c.origin).is_some() {
                continue;
            }
            let Some(Place::Cell(v)) = self.locals.get(&c.origin) else {
                return Err("capture before binding");
            };
            args.push(*v);
        }
        if self.cx.inherited_receiver(target).is_some() {
            args.push(self.receiver_cell.ok_or("missing class receiver capture")?);
        }
        self.cx.compile(target)?;
        self.emit(Op::Closure(target), &args, Type::Func(target), s)
    }
    fn statements(&mut self, list: &[NodeId], result_context: bool) -> Result<Option<Value>> {
        let mut tail = None;
        for (at, &id) in list.iter().enumerate() {
            if self.current.is_none() {
                return Err("unreachable statement");
            }
            let node = &self.file.ast.nodes[id];
            if result_context && at + 1 == list.len() && self.gives(id) {
                let value = self.given_back(id);
                tail = self.arrived(value)?;
            } else if node.kind == N::Tail {
                let value = match result_context {
                    true => self.given_back(node.children[0]),
                    false => self.expr(node.children[0], None),
                };
                let value = self.arrived(value)?;
                if result_context {
                    tail = value;
                }
            } else {
                self.statement(id)?;
            }
        }
        Ok(tail)
    }
    /// The value of an expression, or nothing if every way through it left, as in
    /// `match x { 1 => { return a; }, _ => { continue; } }`. Whoever lowers one
    /// of several ways asks for this. Everything else passes the error on.
    fn arrived<T>(&self, value: Result<T>) -> Result<Option<T>> {
        match value {
            Err(LEFT) if self.current.is_none() => Ok(None),
            value => value.map(Some),
        }
    }
    /// Whether no way through this node gets to its end.
    fn leaves(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        let c = &node.children;
        match node.kind {
            N::Return | N::Break | N::Continue => true,
            N::Block | N::Statement | N::Tail | N::Group => {
                c.last().is_some_and(|&last| self.leaves(last))
            }
            N::If => c.len() == 3 && self.leaves(c[1]) && self.leaves(c[2]),
            N::Switch => {
                let body = |&arm: &NodeId| self.file.ast.nodes[arm].children.last().copied();
                self.takes_all(c.last().copied())
                    && c[1..].iter().all(|arm| body(arm).is_some_and(|body| self.leaves(body)))
            }
            _ => false,
        }
    }
    /// Whether this is an `if … else …` whose blocks end with a value. At the end
    /// of a function it is what the function gives back.
    fn gives(&self, id: NodeId) -> bool {
        let node = &self.file.ast.nodes[id];
        let &[_, yes, no] = node.children.as_slice() else {
            return false;
        };
        let value = |id: NodeId| {
            let node = &self.file.ast.nodes[id];
            let last = node.children.last().filter(|_| node.kind == N::Block);
            last.is_some_and(|&last| self.file.ast.nodes[last].kind == N::Tail || self.gives(last))
        };
        let way = |id| self.gives(id) || value(id) || self.leaves(id);
        node.kind == N::If
            && self.result != Some(Type::Unit)
            && way(yes)
            && way(no)
            && !self.leaves(id)
    }
    /// Whether this is an arm `_ => …` without a condition.
    fn takes_all(&self, arm: Option<NodeId>) -> bool {
        let nodes = &self.file.ast.nodes;
        let arm = arm.map(|arm| nodes[arm].children.as_slice());
        let Some(&[pattern, _]) = arm else {
            return false;
        };
        nodes[pattern].span.text(self.file.source).map(str::trim) == Some("_")
    }
    fn statement(&mut self, id: NodeId) -> Result<()> {
        let done = self.lower_statement(id);
        self.arrived(done).map(|_| ())
    }
    fn lower_statement(&mut self, id: NodeId) -> Result<()> {
        let ast = &self.file.ast;
        let node = &ast.nodes[id];
        let s = node.span;
        self.at(s);
        let c = &node.children;
        match node.kind {
            N::Import => {}
            N::Using
            | N::Namespace
            | N::Header
            | N::Layout
            | N::Scene
            | N::Prefab
            | N::Style
            | N::Contract
            | N::Panel
            | N::Enum
            | N::Union
            | N::Interface
            | N::Class
            | N::Extend
            | N::Macro
            | N::Generator
            | N::Project
            | N::Migration
            | N::Shape => {}
            N::Block => {
                self.statements(c, false)?;
            }
            N::Function => {
                let slot = self.cx.slots[&(self.index, id)];
                if !self.cx.functions.contains_key(&slot) {
                    let v = self.closure(id, s)?;
                    self.bind(slot, v, s)?;
                }
            }
            // What runs before compiling writes the value of a constant into the
            // source. A game does without that, and gets the value as it starts.
            N::Let | N::Var | N::Const => {
                if node.name.is_none() {
                    return self.destructure(id);
                }
                if c.iter().any(|&i| ast.nodes[i].kind == N::Annotation) {
                    return Err("destructuring or annotations");
                }
                let init = *c.last().ok_or("missing initializer")?;
                let ty = annotation(
                    &mut self.cx.module,
                    self.cx.shapes,
                    &self.cx.items,
                    self.index,
                    self.file,
                    id,
                )?;
                let v = if ty.is_none() && self.typed() && ast.nodes[init].kind == N::List {
                    self.inferred_list(init)?
                } else {
                    self.lent(init, ty, (self.index, id))?
                };
                let slot = self.cx.slots[&(self.index, id)];
                self.bind(slot, v, s)?;
            }
            N::Assignment => self.assign(id)?,
            N::Statement => {
                self.expr(c[0], None)?;
            }
            N::Return => {
                let result = c.first().map(|&e| self.given_back(e)).transpose()?;
                self.ret(result, s)?;
            }
            N::If => {
                let cond = self.expr(c[0], Some(Type::Bool))?;
                let yes = self.builder.block();
                let no = self.builder.block();
                self.branch(cond, yes, no, ast.nodes[c[0]].span)?;
                self.enter(yes)?;
                self.statement(c[1])?;
                let yes_end = self.current;
                self.enter(no)?;
                if let Some(&other) = c.get(2) {
                    self.statement(other)?;
                }
                if let Some(prev) = yes_end {
                    if self.current.is_some() {
                        let join = self.builder.block();
                        self.jump(join, &[], s)?;
                        self.current = Some(prev);
                        self.jump(join, &[], s)?;
                        self.enter(join)?;
                    } else {
                        self.current = Some(prev);
                    }
                }
            }
            N::For => {
                if node.operator.and_then(|s| s.text(self.file.source)) == Some("par") {
                    return self.par_for(c, s);
                }
                let pattern = &ast.nodes[c[0]];
                let range = &ast.nodes[c[1]];
                if range.kind != N::Range {
                    return self.iterate(c, s);
                }
                if ast.tokens_in(pattern.span).len() != 1 || range.kind != N::Range {
                    return Err("only single-binding integer range iteration is supported");
                }
                // Evaluate both bounds exactly once. A successful test proves
                // the hidden next index fits, even for end == i64::MAX.
                let start = self.expr(range.children[0], Some(Type::Int))?;
                let bound = self.expr(range.children[1], Some(Type::Int))?;
                let cursor = self.builder.var(Type::Int);
                self.builder.write(self.here()?, cursor, start)?;
                let head = self.builder.block();
                let body = self.builder.block();
                let exit = self.builder.block();
                self.jump(head, &[], s)?;
                self.current = Some(head);
                let i = self.builder.read(head, cursor)?;
                let slot = *self
                    .cx
                    .slots
                    .get(&(self.index, c[0]))
                    .ok_or("missing iteration slot")?;
                self.record_local(slot, i)?;
                let test = self.binary("<", i, bound, range.span)?;
                self.branch(test, body, exit, range.span)?;
                self.enter(body)?;
                self.bind(slot, i, pattern.span)?;
                let one = self.emit(Op::Int(1), &[], Type::Int, range.span)?;
                let next = self.binary("+", i, one, range.span)?;
                self.builder.write(body, cursor, next)?;
                self.loops.push((head, exit));
                self.statement(c[2])?;
                self.loops.pop();
                if self.current.is_some() {
                    self.jump(head, &[], s)?;
                }
                self.builder.seal(head)?;
                self.enter(exit)?;
            }
            N::While => {
                let head = self.builder.block();
                let body = self.builder.block();
                let exit = self.builder.block();
                self.jump(head, &[], s)?;
                self.current = Some(head);
                let cond = self.expr(c[0], Some(Type::Bool))?;
                self.branch(cond, body, exit, ast.nodes[c[0]].span)?;
                self.enter(body)?;
                self.loops.push((head, exit));
                self.statement(c[1])?;
                self.loops.pop();
                if self.current.is_some() {
                    self.jump(head, &[], s)?;
                }
                self.builder.seal(head)?;
                self.enter(exit)?;
            }
            N::Break | N::Continue => {
                let &(head, exit) = self.loops.last().ok_or("outside loop")?;
                self.jump(if node.kind == N::Break { exit } else { head }, &[], s)?;
            }
            _ => return Err("unsupported statement or declaration"),
        }
        Ok(())
    }
    fn par_for(&mut self, c: &[NodeId], s: Span) -> Result<()> {
        let ast = &self.file.ast;
        let pattern = c[0];
        let iter_node = &ast.nodes[c[1]];
        let body_node_id = c[2];
        let body_span = ast.nodes[body_node_id].span;
        let iter_slot = *self
            .cx
            .slots
            .get(&(self.index, pattern))
            .ok_or("missing iteration slot")?;
        // Check if the `par for` body references outer local slots (e.g. loop-carried
        // accumulators like `dx += ...; out.push(...)`). Pure bodies dispatch across
        // deterministic 256-element chunks on the worker pool (`Op::ParMap`).
        let mut captures_outer = false;
        let mut stack = vec![body_node_id];
        while let Some(nid) = stack.pop() {
            if let Some(&slot) = self.cx.refs.get(&(self.index, nid))
                && slot != iter_slot
                && self.locals.contains_key(&slot)
            {
                captures_outer = true;
                break;
            }
            for &ch in &ast.nodes[nid].children {
                stack.push(ch);
            }
        }
        if captures_outer && iter_node.kind == N::Range {
            let site = Site {
                file: self.index,
                span: s,
            };
            self.cx.warnings.push(
                site.warning(
                    "P005",
                    "`par for` captures an outer local variable and falls back to a sequential loop",
                )
                .mark_hot()
                .with_cost("runs serially on 1 thread instead of worker pool")
                .with_help(
                    "Snapshot read-only outer values into a `let` binding or pass a `Buffer<T>` argument.",
                ),
            );
            let start = self.expr(iter_node.children[0], Some(Type::Int))?;
            let bound = self.expr(iter_node.children[1], Some(Type::Int))?;
            let cursor = self.builder.var(Type::Int);
            self.builder.write(self.here()?, cursor, start)?;
            let head = self.builder.block();
            let body = self.builder.block();
            let exit = self.builder.block();
            self.jump(head, &[], s)?;
            self.current = Some(head);
            let i = self.builder.read(head, cursor)?;
            self.record_local(iter_slot, i)?;
            let test = self.binary("<", i, bound, iter_node.span)?;
            self.branch(test, body, exit, iter_node.span)?;
            self.enter(body)?;
            self.bind(iter_slot, i, ast.nodes[pattern].span)?;
            let one = self.emit(Op::Int(1), &[], Type::Int, iter_node.span)?;
            let next = self.binary("+", i, one, iter_node.span)?;
            self.builder.write(body, cursor, next)?;
            self.loops.push((head, exit));
            self.statement(body_node_id)?;
            self.loops.pop();
            if self.current.is_some() {
                self.jump(head, &[], s)?;
            }
            self.builder.seal(head)?;
            self.enter(exit)?;
            return Ok(());
        }
        // Materialize the input list (`a..b` range or list expression).
        let list_val = if iter_node.kind == N::Range {
            let start = self.expr(iter_node.children[0], Some(Type::Int))?;
            let bound = self.expr(iter_node.children[1], Some(Type::Int))?;
            let list = self.emit(Op::List, &[], Type::Dynamic, iter_node.span)?;
            let cursor = self.builder.var(Type::Int);
            self.builder.write(self.here()?, cursor, start)?;
            let head = self.builder.block();
            let body = self.builder.block();
            let exit = self.builder.block();
            self.jump(head, &[], s)?;
            self.current = Some(head);
            let i = self.builder.read(head, cursor)?;
            let test = self.binary("<", i, bound, iter_node.span)?;
            self.branch(test, body, exit, iter_node.span)?;
            self.enter(body)?;
            let boxed = self.coerce(i, Type::Dynamic, iter_node.span)?;
            self.emit(Op::Push, &[list, boxed], Type::Unit, iter_node.span)?;
            let one = self.emit(Op::Int(1), &[], Type::Int, iter_node.span)?;
            let next = self.binary("+", i, one, iter_node.span)?;
            self.builder.write(body, cursor, next)?;
            self.jump(head, &[], s)?;
            self.builder.seal(head)?;
            self.enter(exit)?;
            list
        } else {
            self.expr(c[1], Some(Type::Dynamic))?
        };
        // Lower the `par for` body as a child function `(elem: Dynamic) -> Dynamic`
        // executed in deterministic fixed 256-element chunks on the worker pool.
        let mut child = Function::new("<par_for>", Source(self.index as u32), body_span);
        child.parent = Some(self.id);
        child.params = vec![Type::Dynamic];
        child.result = Type::Dynamic;
        let child_id = self.cx.module.functions.push(child.clone());
        self.cx.known.insert(child_id);
        let child_builder = Builder::new(child)?;
        let entry = Block(0);
        let param_v = child_builder.function().blocks[entry].params[0];
        let mut locals = BTreeMap::new();
        let mut child_body = Body {
            implicit: None,
            receiver_cell: None,
            receivers: vec![],
            cx: self.cx,
            file: self.file,
            index: self.index,
            id: child_id,
            builder: child_builder,
            current: Some(entry),
            locals: BTreeMap::new(),
            loops: vec![],
            result: Some(Type::Dynamic),
            present: BTreeMap::new(),
            tuples: BTreeMap::new(),
        };
        let var = child_body.builder.var(Type::Dynamic);
        child_body.builder.write(entry, var, param_v)?;
        locals.insert(iter_slot, Place::Ssa(var));
        child_body.locals = locals;
        let tail = if ast.nodes[body_node_id].kind == N::Block {
            child_body.statements(&ast.nodes[body_node_id].children, true)?
        } else {
            Some(child_body.expr(body_node_id, Some(Type::Dynamic))?)
        };
        if child_body.current.is_some() {
            let ret = match tail {
                Some(v) => child_body.coerce(v, Type::Dynamic, body_span)?,
                None => {
                    let n = child_body.emit(Op::Null, &[], Type::Null, body_span)?;
                    child_body.coerce(n, Type::Dynamic, body_span)?
                }
            };
            child_body.end(Term::Return(Some(ret)), body_span)?;
        }
        let finished = child_body.finish()?;
        self.cx.module.functions[child_id] = finished;
        let closure = self.emit(Op::Closure(child_id), &[], Type::Func(child_id), s)?;
        let closure_dyn = self.coerce(closure, Type::Dynamic, s)?;
        let loop_id = self.cx.par_loop_id;
        self.cx.par_loop_id = self.cx.par_loop_id.wrapping_add(1);
        self.emit(Op::ParMap(loop_id), &[list_val, closure_dyn], Type::Dynamic, s)?;
        Ok(())
    }
    fn assign(&mut self, id: NodeId) -> Result<()> {
        let ast = &self.file.ast;
        let n = &ast.nodes[id];
        let lhs = n.children[0];
        let rhs = n.children[1];
        let sign = n.operator.unwrap().text(self.file.source).unwrap_or("=");
        // `xs[i] += 1` reads the item first.
        let step = Some(&sign[..1]).filter(|sign| *sign != "=");
        if ast.nodes[lhs].kind == N::Index {
            let receiver = &ast.nodes[lhs];
            let target = self.expr(receiver.children[0], None)?;
            if self.typed()
                && let Type::List(el) = self.builder.ty(target)?
            {
                return self.set_element(target, el, receiver.children[1], id);
            }
            if let Type::Buffer(el) = self.builder.ty(target)?
                && let Some(elem) = el.to_buffer_elem()
            {
                let index = self.expr(receiver.children[1], Some(Type::Int))?;
                let value = if let Some(step) = step {
                    let load = Op::BufLoad { elem, unchecked: false };
                    let old = self.emit(load, &[target, index], elem.value_ty(), n.span)?;
                    let by = self.operand(rhs, elem.value_ty())?;
                    let value = self.binary(step, old, by, n.span)?;
                    self.coerce(value, elem.value_ty(), n.span)?
                } else {
                    self.expr(rhs, Some(elem.value_ty()))?
                };
                self.emit(
                    Op::BufStore {
                        elem,
                        unchecked: false,
                    },
                    &[target, index, value],
                    Type::Unit,
                    n.span,
                )?;
                return Ok(());
            }
            let expected = match self.builder.ty(target)? {
                Type::List(el) | Type::Map(el) => el.ty(),
                Type::Tuple | Type::Product(_) => return Err("immutable target"),
                _ => Type::Dynamic,
            };
            let target =
                self.coerce(target, Type::Dynamic, ast.nodes[receiver.children[0]].span)?;
            let index = self.expr(receiver.children[1], Some(Type::Dynamic))?;
            let value = if let Some(step) = step {
                let old = self.emit(Op::Index, &[target, index], Type::Dynamic, n.span)?;
                let old = self.coerce(old, expected, n.span)?;
                let by = self.operand(rhs, expected)?;
                let value = self.binary(step, old, by, n.span)?;
                let value = self.coerce(value, expected, n.span)?;
                self.coerce(value, Type::Dynamic, n.span)?
            } else {
                self.collection_item(rhs, expected)?
            };
            self.emit(Op::Put, &[target, index, value], Type::Unit, n.span)?;
            return Ok(());
        }
        if ast.nodes[lhs].kind == N::Member {
            return self.assign_member(lhs, rhs, n.operator.unwrap(), n.span);
        }
        if ast.nodes[lhs].kind != N::Name {
            return Err("nonlocal assignment target");
        }
        let slot = self.target(lhs)?;
        if let Some((name, kind)) = self.cx.class_member(slot) {
            let op = n.operator.unwrap();
            if kind != N::Var && !(kind == N::Event && op.text(self.file.source) == Some("+=")) {
                return Err("immutable target");
            }
            let receiver = self.this_value(n.span)?;
            return self.assign_object_field(receiver, &name, rhs, op, n.span);
        }
        let binding = self.cx.res.binding(slot);
        if self.cx.res.files[binding.site.file].ast.nodes[binding.node].kind != N::Var {
            return Err("immutable target");
        }
        let op = n.operator.unwrap().text(self.file.source).unwrap();
        let old = if op != "=" {
            Some(self.read(slot, ast.nodes[lhs].span)?)
        } else {
            None
        };
        let ty = self.slot_type(slot).ok_or("missing slot type")?;
        let v = if let Some(old) = old {
            let mut rhs = self.operand(rhs, ty)?;
            if self.builder.ty(rhs)? == Type::Dynamic && ty.number() {
                rhs = self.coerce(rhs, ty, n.span)?;
            }
            let result = self.binary(&op[..1], old, rhs, n.span)?;
            self.coerce(result, ty, n.span)?
        } else {
            let file = self.cx.res.frames[slot.frame].file;
            self.lent(rhs, Some(ty), (file, binding.node))?
        };
        if let Some(&g) = self.cx.globals.get(&slot) {
            self.emit(Op::Store(g), &[v], Type::Unit, n.span)?;
        } else {
            match self.locals[&slot] {
                Place::Ssa(var) => {
                    self.builder.write(self.here()?, var, v)?;
                    self.record_local(slot, v)?;
                }
                Place::Cell(cell) => {
                    self.emit(Op::WriteCell, &[cell, v], Type::Unit, n.span)?;
                }
            }
        }
        Ok(())
    }
}
