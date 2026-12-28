mod asserts;
mod becoming;
mod changes;
mod classes;
mod collections;
mod computed;
mod expr;
mod given;
mod host;
mod in_place;
mod library;
mod lists;
mod locals;
mod made_up;
mod members;
mod membership;
mod parts;
mod promises;
mod reading;
mod fields;
mod records;
mod remembering;
mod rules;
mod saves;
mod scenes;
mod spatial;
mod structs;
mod tweens;
mod variants;
mod waiting;

use super::*;
use crate::narrow::leaves;
use crate::room::with_room;
use crate::{File, Resolution, Site, Slot};
use hidl_syntax::{Ast, NodeId, NodeKind as N, TokenKind as K};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerError {
    Resolution(Site),
    Unsupported(Site, &'static str),
    /// A value of the wrong type for a typed list, or a name its receiver does
    /// not have: the message to show, what to write in place of the site, and
    /// the code of it.
    Element(Site, String, Option<String>, &'static str),
    Invalid(VerifyError),
}
type Result<T> = std::result::Result<T, &'static str>;

/// What `list<T>` may name beyond the elements every file can have.
#[derive(Default)]
struct Items {
    /// Files checked under `typing: checked` or `strict`. The others keep the
    /// dynamic behaviour of every list `Element::parse` has no name for.
    typed: Vec<bool>,
    /// Classes whose instances are described by their layout. The host adds
    /// members of its own to the others.
    classes: BTreeSet<u32>,
    /// The classes and enums by their names.
    named: HashMap<String, Named>,
}

/// What has a name.
#[derive(Clone, Copy, Default)]
struct Named {
    class: Known,
    cases: Known,
}

#[derive(Clone, Copy, Default)]
enum Known {
    #[default]
    Nothing,
    One(u32),
    /// Two modules declare it. A name alone does not say which of them it means, so it stays dynamic.
    Several,
}
impl Known {
    fn add(&mut self, id: u32) {
        *self = match self {
            Self::Nothing => Self::One(id),
            _ => Self::Several,
        };
    }
}
impl Named {
    /// The class or enum, if there is only one with the name.
    fn only(self) -> Option<Type> {
        match (self.class, self.cases) {
            (Known::One(id), Known::Nothing) => Some(Type::Class(id)),
            (Known::Nothing, Known::One(id)) => Some(Type::Enum(id)),
            _ => None,
        }
    }
}
impl Items {
    fn named(&self, name: &str) -> Named {
        self.named.get(name).copied().unwrap_or_default()
    }
    fn parse(&self, file: usize, name: &str) -> Option<Element> {
        if !self.typed[file] {
            return None;
        }
        Some(match name {
            "Vec2" | "vec2" => Element::Vec2,
            "Vec3" | "vec3" => Element::Vec3,
            "Vec4" | "vec4" => Element::Vec4,
            _ => {
                let Named { class, cases } = self.named(name);
                match (class, cases) {
                    (Known::One(id), Known::Nothing | Known::Several) if self.classes.contains(&id) => Element::Class(id),
                    (Known::Nothing | Known::Several, Known::One(id)) => Element::Enum(id),
                    (Known::Nothing | Known::Several, Known::Nothing | Known::Several) if name == "quat" => Element::Quat,
                    (Known::Nothing | Known::Several, Known::Nothing | Known::Several) if name == "mat4" => Element::Mat4,
                    _ => return None,
                }
            }
        })
    }

    /// What `map<text, name>` holds, if that is one of the types a map has for its values.
    fn entry(&self, file: usize, name: &str) -> Option<Element> {
        let case = || self.parse(file, name).filter(|element| matches!(element, Element::Enum(_)));
        Element::parse(name).or_else(case)
    }
}

struct Context<'r, 's> {
    items: Items,
    /// Set together with the "element type" error.
    mismatch: Option<String>,
    /// The code of `mismatch`.
    code: &'static str,
    /// What to write instead of the source `mismatch` is about.
    suggestion: Option<String>,
    starts: Vec<crate::bytecode::InitRange>,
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
    /// See [`Body::task`].
    apart: waiting::Apart,
    class_cells: BTreeMap<FnId, Cell>,
    /// What gives an object of a class that builds on this one what it has from there.
    begins: BTreeMap<FnId, FnId>,
    /// The functions that a class calls with `base.`, and the class that has them.
    called: BTreeSet<(u32, String)>,
    extensions: BTreeMap<FnId, Vec<FnId>>,
    extension_receivers: BTreeMap<FnId, Cell>,
    /// The functions of structs by their name, each with the number of its struct.
    struct_functions: BTreeMap<String, Vec<(u32, FnId)>>,
    /// The fields and functions of structs, by where they are declared.
    struct_members: BTreeSet<(usize, NodeId)>,
    active_defaults: BTreeSet<(usize, NodeId)>,
    expanded_fields: usize,
    /// What a value becomes for the kind of object that it is worked out for, see [`fields`].
    way: Option<&'r crate::fits::Way>,
    conversions: BTreeMap<u32, FnId>,
    /// What makes up a struct or a case of an enum for a test.
    makers: BTreeMap<(usize, NodeId), FnId>,
    reading: reading::Reading,
    /// The functions that take only some of the values of another one.
    filled: Vec<given::Filled>,
    fronts: Vec<structs::Front>,
    thread_functions: BTreeSet<FnId>,
    /// The functions declared with `async`, each with the type of what it gives if one is written there. A call gives a task.
    async_functions: BTreeMap<FnId, Option<Type>>,
    par_loop_id: u32,
    class_ids: BTreeMap<(usize, NodeId), u32>,
    /// The other way round, by the number of the class. One that is gone since the first program has no place.
    class_places: Vec<Option<(usize, NodeId)>>,
    /// Which numbers are given already, and to what.
    numbers: crate::bytecode::Numbers,
    /// The names of all functions that classes and structs have, once somebody asked.
    methods: std::cell::OnceCell<BTreeSet<&'s str>>,
    class_fn_to_id: BTreeMap<FnId, u32>,
    class_events: BTreeMap<u32, BTreeSet<String>>,
    /// What a declaration with a `?` holds when it is not null.
    present: BTreeMap<(usize, NodeId), Option<Type>>,
    /// What the `is` of each file say about names.
    narrowings: BTreeMap<usize, Vec<crate::narrow::Narrowing>>,
    /// The classes that are behaviours.
    behaviours: BTreeSet<u32>,
    enum_ids: BTreeMap<(usize, NodeId), u32>,
    /// The names of members that are worked out, each with the classes that say so first.
    computed: BTreeMap<String, Vec<u32>>,
    /// The mistakes so far, if all of them are wanted.
    gathered: Option<Vec<LowerError>>,
    /// What has no value or no type because its declaration has a mistake.
    broken: BTreeSet<Slot>,
    /// The functions without a declared result that have a mistake.
    unclear: BTreeSet<FnId>,
    /// Functions that plainly give nothing, though it isn't written down, so that they can call themselves and each other.
    silent: BTreeSet<FnId>,
    /// What nobody asks for a value: a `match` that stands as a statement, and what its arms do.
    unasked: BTreeSet<(usize, NodeId)>,
    /// The variables from outside of a `try` that are changed in it, by the `try` and by each loop around it. When something
    /// in it fails they have to be what they were just then, so each is in a cell while the `try` runs.
    kept: BTreeMap<(usize, NodeId), Vec<Slot>>,
    /// Where each `once` and `when` keeps what it did.
    memories: BTreeMap<(usize, NodeId), remembering::Memory>,
    /// Each `on change` of the program.
    hooks: Vec<changes::Hook>,
    /// What is declared by its name, once somebody asked.
    declared: std::cell::OnceCell<BTreeMap<&'s str, Vec<(usize, NodeId)>>>,
    rules: rules::Rules,
    /// The functions of the scripts' classes that others can call, by their name.
    own_methods: BTreeMap<&'r str, Vec<(usize, NodeId)>>,
}

/// The functions that others can call of all classes but those of the engine, by their name.
fn own_methods<'r>(res: &'r Resolution<'_>) -> BTreeMap<&'r str, Vec<(usize, NodeId)>> {
    let mut all = BTreeMap::<_, Vec<_>>::new();
    for (index, file) in res.files.iter().enumerate().filter(|(_, file)| file.path != saves::ENGINE) {
        let nodes = &file.ast.nodes;
        let classes = nodes.iter().enumerate().filter(|(_, node)| node.kind == N::Class);
        for member in classes.flat_map(|(class, _)| crate::packages::seen(file, class)) {
            if nodes[member].kind == N::Function
                && let Some(name) = nodes[member].name.and_then(|name| name.text(file.source))
            {
                all.entry(name).or_default().push((index, member));
            }
        }
    }
    all
}

impl<'r, 's> Context<'r, 's> {
    fn new(
        res: &'r Resolution<'s>,
        shapes: &'r crate::shapes::Analysis,
        buttons: &[&str],
        mode: crate::types::TypingMode,
        world: Option<&'r crate::gameplay::WorldSchema>,
    ) -> Self {
        let strictly = mode != crate::types::TypingMode::Loose;
        let mut cx = Self {
            items: Items {
                typed: res
                    .files
                    .iter()
                    .map(|f| strictly && !crate::types::has_loose_header(f.source))
                    .collect(),
                classes: BTreeSet::new(),
                named: HashMap::new(),
            },
            mismatch: None,
            code: "T010",
            suggestion: None,
            starts: vec![],
            constructors: vec![],
            symbols: None,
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
            apart: Default::default(),
            class_cells: BTreeMap::new(),
            begins: BTreeMap::new(),
            called: BTreeSet::new(),
            extensions: BTreeMap::new(),
            extension_receivers: BTreeMap::new(),
            struct_functions: BTreeMap::new(),
            struct_members: BTreeSet::new(),
            active_defaults: BTreeSet::new(),
            expanded_fields: 0,
            way: None,
            conversions: BTreeMap::new(),
            makers: BTreeMap::new(),
            reading: reading::Reading::default(),
            filled: vec![],
            fronts: vec![],
            thread_functions: BTreeSet::new(),
            async_functions: BTreeMap::new(),
            par_loop_id: 0,
            class_ids: BTreeMap::new(),
            class_places: vec![],
            numbers: Default::default(),
            methods: Default::default(),
            class_fn_to_id: BTreeMap::new(),
            class_events: BTreeMap::new(),
            present: BTreeMap::new(),
            narrowings: BTreeMap::new(),
            behaviours: BTreeSet::new(),
            enum_ids: BTreeMap::new(),
            computed: BTreeMap::new(),
            gathered: None,
            broken: BTreeSet::new(),
            unclear: BTreeSet::new(),
            silent: BTreeSet::new(),
            unasked: BTreeSet::new(),
            kept: BTreeMap::new(),
            memories: BTreeMap::new(),
            hooks: vec![],
            declared: Default::default(),
            rules: Default::default(),
            own_methods: own_methods(res),
        };
        cx.module.motion_buttons = buttons.iter().map(|name| (*name).to_owned()).collect();
        cx.module.records = shapes
            .shapes
            .iter()
            .map(crate::shapes::Shape::identity)
            .collect();
        cx
    }
}

impl<'r, 's> Context<'r, 's> {
    /// What went wrong, for the one who asked for the scripts to be lowered.
    fn error(&mut self, reason: &'static str) -> LowerError {
        match self.mismatch.take() {
            Some(message) => LowerError::Element(self.site, message, self.suggestion.take(), self.code),
            None => LowerError::Unsupported(self.site, reason),
        }
    }

    /// Keeps a mistake, where all of them are wanted.
    fn note(&mut self, reason: &'static str) {
        let error = self.error(reason);
        self.code = "T010";
        self.active_defaults.clear();
        if reason != BROKEN && let Some(gathered) = &mut self.gathered {
            gathered.push(error);
        }
    }
    pub(super) fn register_host_function(&mut self, name: &str) {
        if !name.is_empty() && !self.module.host_functions.iter().any(|n| n == name) {
            self.module.host_functions.push(name.to_owned());
        }
    }

    /// Where a class is declared.
    pub(super) fn class_place(&self, class: u32) -> Option<(usize, NodeId)> {
        self.class_places.get(class as usize).copied().flatten()
    }

    /// What a function says it gives back. One that replaces another and leaves it out gives back what that one does.
    fn gives_back(&mut self, (index, function): crate::bases::Place, parent: Option<usize>) -> Result<Option<Type>> {
        let files = &self.res.files;
        let said = annotation(&mut self.module, self.shapes, &self.items, index, &files[index], function)?;
        let class = parent.map(|parent| &self.res.frames[parent]).map(|frame| (frame.file, frame.owner));
        let class = class.filter(|&(file, owner)| said.is_none() && files[file].ast.nodes[owner].kind == N::Class);
        match class.and_then(|class| crate::bases::left_out(files, class, function)) {
            Some((file, ty)) => written_type(&mut self.module, self.shapes, &self.items, file, &files[file], ty),
            None => Ok(said),
        }
    }

    /// The member of this name that a class declares, or the nearest one below it.
    pub(super) fn declared(&self, class: u32, name: &str) -> Option<(usize, NodeId)> {
        self.module.line(class).find_map(|class| {
            let (file, node) = self.class_place(class)?;
            let source = &self.res.files[file];
            let nodes = &source.ast.nodes;
            let named = |&&c: &&NodeId| nodes[c].name.and_then(|s| s.text(source.source)) == Some(name);
            nodes[node].children.iter().find(named).map(|&c| (file, c))
        })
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
        let all = self.methods.get_or_init(|| {
            let of = |file: &'r File<'s>| {
                let nodes = &file.ast.nodes;
                let classes = nodes.iter().filter(|node| matches!(node.kind, N::Class | N::Shape));
                let functions = classes.flat_map(|class| &class.children).map(|&id| &nodes[id]);
                functions.filter(|n| n.kind == N::Function).filter_map(|n| n.name?.text(file.source))
            };
            self.res.files.iter().flat_map(of).collect()
        });
        all.contains(name)
    }

    pub(super) fn class_has_event(&self, class_id: u32, name: &str) -> bool {
        self.class_events
            .get(&class_id)
            .is_some_and(|ev| ev.contains(name))
    }

    fn register_classes_and_enums(&mut self) -> Result<()> {
        // Pass 1: register class and enum shells so cross-references resolve in `annotation`. What the program before
        // this one had keeps its number, also if it is gone, and what is new gets one behind them.
        let gone = |(_, name): &(String, String)| format!("{}{name}", crate::shapes::GONE);
        let shells = self.numbers.classes.iter().zip(0..);
        self.module.classes = shells.map(|(own, id)| class_shell(id, gone(own), true)).collect();
        self.class_places = vec![None; self.numbers.classes.len()];
        let shells = self.numbers.enums.iter().zip(0..);
        self.module.enums = shells.map(|(own, id)| EnumLayout { id, name: gone(own), variants: vec![] }).collect();
        let known = |numbers: &[(String, String)]| -> HashMap<(String, String), u32> { numbers.iter().cloned().zip(0..).collect() };
        let (mut classes, mut enums) = (known(&self.numbers.classes), known(&self.numbers.enums));
        for (file_idx, file) in self.res.files.iter().enumerate() {
            let nodes = &file.ast.nodes;
            for &id in &nodes[file.ast.root].children {
                let n = &nodes[id];
                let Some(name) = n.name.and_then(|s| s.text(file.source)) else {
                    continue;
                };
                match n.kind {
                    N::Class => {
                        let own = (file.path.to_owned(), name.to_owned());
                        let cid = classes.remove(&own).unwrap_or_else(|| {
                            self.numbers.classes.push(own);
                            self.class_places.push(None);
                            self.module.classes.push(class_shell(self.module.classes.len() as u32, String::new(), true));
                            self.module.classes.len() as u32 - 1
                        });
                        let can_be_built_on = ["open", "abstract"];
                        let sealed = !can_be_built_on.iter().any(|w| crate::bases::has_word(&file.ast, n, w));
                        self.class_ids.insert((file_idx, id), cid);
                        self.class_places[cid as usize] = Some((file_idx, id));
                        self.items.named.entry(name.to_owned()).or_default().class.add(cid);
                        if classes::is_behaviour(file, id) {
                            self.behaviours.insert(cid);
                        } else {
                            self.items.classes.insert(cid);
                        }
                        self.module.classes[cid as usize] = class_shell(cid, name.to_owned(), sealed);
                    }
                    N::Enum | N::Union => {
                        let own = (file.path.to_owned(), name.to_owned());
                        let eid = enums.remove(&own).unwrap_or_else(|| {
                            let id = self.module.enums.len() as u32;
                            self.numbers.enums.push(own);
                            self.module.enums.push(EnumLayout { id, name: String::new(), variants: vec![] });
                            id
                        });
                        self.enum_ids.insert((file_idx, id), eid);
                        self.items.named.entry(name.to_owned()).or_default().cases.add(eid);
                        self.module.enums[eid as usize].name = name.to_owned();
                    }
                    _ => {}
                }
            }
        }

        for (&place, &id) in &self.class_ids {
            let base = crate::bases::chain(&self.res.files, place).first().copied();
            self.module.classes[id as usize].base = base.and_then(|base| self.class_ids.get(&base)).copied();
        }

        // Pass 2: populate field layouts, event sets, and enum variant tags/payload types.
        // Tags number every variant of the module, so a tag test on a dynamic
        // value never accepts a case of another enum.
        let mut tags: HashMap<String, u32> = self.numbers.cases.iter().cloned().zip(0..).collect();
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
                        fields.extend(self.remembered_by((file_idx, id)));
                        fields.extend(self.hooked_by((file_idx, id)));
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
                            let identity = format!("$hidl.case:{}::{ty_name}.{vname}", file.path);
                            let tag = tags.remove(&identity).unwrap_or_else(|| {
                                self.numbers.cases.push(identity.clone());
                                self.numbers.cases.len() as u32 - 1
                            });
                            variants.push(EnumVariantLayout {
                                name: vname.to_owned(),
                                tag,
                                identity,
                                payload_types,
                            });
                        }
                        self.module.enums[eid as usize].variants = variants;
                    }
                    _ => {}
                }
            }
        }
        // The slots of a class begin with those of the one it builds on, so code for that one fits both.
        let own: Vec<_> = self.module.classes.iter().map(|class| class.fields.clone()).collect();
        let events = self.class_events.clone();
        for id in 0..own.len() as u32 {
            let below: Vec<u32> = self.module.line(id).skip(1).collect();
            for &base in &below {
                let fields = own[base as usize].iter().cloned();
                self.module.classes[id as usize].fields.splice(0..0, fields);
                if let Some(events) = events.get(&base) {
                    self.class_events.entry(id).or_default().extend(events.iter().cloned());
                }
            }
        }
        self.declare_fields()
    }
}

/// A class of which only the name is known yet.
fn class_shell(id: u32, name: String, sealed: bool) -> ClassLayout {
    ClassLayout { id, name, fields: vec![], methods: vec![], sealed, base: None }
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
    Ok(lower_symbols(res, shapes, buttons, mode, false, None, None)?.0)
}
/// The module, what a debugger asks for, and names for a reload.
type Lowered = (Module, Option<crate::bytecode::Symbols>, crate::bytecode::Names);

/// Everything lowering has to say about the scripts, where [`lower_symbols`] says the first of it. After a mistake
/// it goes on with the next statement. What only fails because something else did is left out.
pub(crate) fn all_errors(
    res: &Resolution<'_>,
    shapes: &crate::shapes::Analysis,
    mode: crate::types::TypingMode,
) -> Vec<LowerError> {
    with_room(res, || {
        let mut cx = Context::new(res, shapes, &[], mode, None);
        cx.gathered = Some(vec![]);
        if let Err(reason) = cx.build() {
            cx.note(reason);
        }
        cx.gathered.unwrap_or_default()
    })
}
pub(crate) fn lower_symbols(
    res: &Resolution<'_>,
    shapes: &crate::shapes::Analysis,
    buttons: &[&str],
    mode: crate::types::TypingMode,
    debug: bool,
    before: Option<&crate::bytecode::Numbers>,
    world: Option<&crate::gameplay::WorldSchema>,
) -> std::result::Result<Lowered, LowerError> {
    with_room(res, || lower_all(res, shapes, buttons, mode, debug, before, world))
}
fn lower_all(
    res: &Resolution<'_>,
    shapes: &crate::shapes::Analysis,
    buttons: &[&str],
    mode: crate::types::TypingMode,
    debug: bool,
    before: Option<&crate::bytecode::Numbers>,
    world: Option<&crate::gameplay::WorldSchema>,
) -> std::result::Result<Lowered, LowerError> {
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
    let mut cx = Context::new(res, shapes, buttons, mode, world);
    cx.symbols = debug.then(Default::default);
    cx.numbers = before.cloned().unwrap_or_default();
    if let Err(reason) = cx.build() {
        return Err(cx.error(reason));
    }
    cx.module.thread_functions = cx.thread_functions.iter().copied().collect();
    if before.is_some() {
        cx.reload_conversions()
            .map_err(|msg| LowerError::Unsupported(cx.site, msg))?;
    }
    cx.module.in_place = in_place::find(&cx.module);
    verify(&cx.module).map_err(LowerError::Invalid)?;
    let of_scripts = cx.globals.iter().map(|(slot, &id)| (id, (slot.frame, res.binding(*slot).name.clone())));
    let globals = of_scripts.chain(cx.remembered_names()).collect();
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
        numbers: cx.numbers,
        starts: cx.starts,
        globals,
        cells: cell_names,
        constructors: cx.constructors,
    };
    Ok((cx.module, cx.symbols, names))
}

/// The type a declaration like `x: f32?` has without its mark, for the types
/// that do not have room for null themselves.
fn present(file: &File<'_>, id: NodeId) -> Option<Type> {
    let ast = &file.ast;
    let mut children = ast.nodes[id].children.iter();
    let &ty = children.find(|&&c| ast.nodes[c].kind == N::Type)?;
    file.read_without(ast.nodes[ty].span, present_type).unwrap_or_else(|| present_type(file, ty))
}

fn present_type(file: &File<'_>, ty: NodeId) -> Option<Type> {
    let ast = &file.ast;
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
    let written = ast.nodes[id].children.iter().find(|&&child| ast.nodes[child].kind == N::Type);
    written.map_or(Ok(None), |&ty| written_type(module, shapes, items, index, file, ty))
}

/// Whether a function plainly gives nothing: no `return` has a value, and what stands at the end is no value either.
/// Whatever `main` ends with is no value, since only `func main(): int` hands a number to whoever started the program. A test
/// gives nothing either.
pub(crate) fn gives_nothing(ast: &Ast, function: NodeId) -> bool {
    fn returns(ast: &Ast, id: NodeId) -> bool {
        let node = &ast.nodes[id];
        match node.kind {
            N::Function | N::Lambda | N::Class => false,
            N::Return => !node.children.is_empty(),
            _ => node.children.iter().any(|&child| returns(ast, child)),
        }
    }
    let node = &ast.nodes[function];
    let body = node.children.last().filter(|&&body| ast.nodes[body].kind == N::Block);
    let thread = node.operator.and_then(|word| word.text(ast.source())) == Some("thread");
    let main = node.name.and_then(|name| name.text(ast.source())) == Some("main") || ast.test_name(function).is_some();
    !thread && body.is_some_and(|&body| (main || is_silent(ast, body)) && !returns(ast, body))
}
/// Whether nothing comes out of this by its form alone. What a call gives isn't known here.
fn is_silent(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    let c = &node.children;
    match node.kind {
        N::Block => c.last().is_none_or(|&last| is_silent(ast, last)),
        N::Tail | N::Group => is_silent(ast, c[0]),
        N::Switch => c[1..].iter().all(|&arm| ast.arm(arm).is_some_and(|arm| is_silent(ast, arm.result))),
        N::If => c[1..].iter().all(|&way| is_silent(ast, way)),
        N::Statement | N::Assignment | N::While | N::For | N::Let | N::Var | N::Const => true,
        N::Return | N::Throw | N::Break | N::Continue | N::Assert => true,
        N::Try => c.iter().all(|&way| is_silent(ast, way)),
        _ => false,
    }
}
/// Whether this is a `match` or a `try` in which every way is a call or gives nothing, so that it may be there for what it
/// does.
fn only_does(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    let does = |way: NodeId| {
        let node = &ast.nodes[way];
        // The call may stand at the end of a block.
        let last = node.children.last().filter(|_| node.kind == N::Block).map(|&last| &ast.nodes[last]);
        let end = last.filter(|last| last.kind == N::Tail).map_or(way, |last| last.children[0]);
        is_silent(ast, way) || ast.nodes[end].kind == N::Call || only_does(ast, end)
    };
    match node.kind {
        N::Switch => node.children[1..].iter().all(|&arm| ast.arm(arm).is_some_and(|arm| does(arm.result))),
        N::Try => node.children.iter().all(|&way| does(way)),
        _ => false,
    }
}
/// Whether this is an `if … else …` whose blocks end with a value.
pub(crate) fn gives(ast: &Ast, id: NodeId) -> bool {
    let node = &ast.nodes[id];
    let &[_, yes, no] = node.children.as_slice() else {
        return false;
    };
    let value = |id: NodeId| {
        let node = &ast.nodes[id];
        let last = node.children.last().filter(|_| node.kind == N::Block);
        last.is_some_and(|&last| ast.nodes[last].kind == N::Tail || gives(ast, last))
    };
    let way = |id| gives(ast, id) || value(id) || leaves(ast, id);
    node.kind == N::If && way(yes) && way(no) && !leaves(ast, id)
}

/// The type that a node of the kind `Type` says.
/// The type of a tuple with these values.
fn product(module: &mut Module, fields: Vec<Type>) -> Result<Type> {
    let known = module.products.iter().position(|known| *known == fields);
    let index = known.unwrap_or_else(|| {
        module.products.push(fields);
        module.products.len() - 1
    });
    Ok(Type::Product(index.try_into().map_err(|_| "too many tuple signatures")?))
}

fn written_type(
    module: &mut Module,
    shapes: &crate::shapes::Analysis,
    items: &Items,
    index: usize,
    file: &File<'_>,
    id: NodeId,
) -> Result<Option<Type>> {
    let ast = &file.ast;
    let n = &ast.nodes[id];
    if file.without_aliases(n.span).is_some() {
        let read = file.read_without(n.span, |file, id| written_type(module, shapes, items, index, file, id));
        return read.unwrap_or(Ok(Some(Type::Dynamic)));
    }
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
        let mut fields = vec![];
        for &part in &n.children {
            let known = Element::parse(&crate::shapes::spelling(file, ast.nodes[part].span)).map(Element::ty);
            fields.push(match known {
                Some(ty) => ty,
                // A vector, a list, another tuple. What has no type of its own here is looked at when it is used.
                None => written_type(module, shapes, items, index, file, part)?.unwrap_or(Type::Dynamic),
            });
        }
        if fields.len() < 2 {
            return Err("wrong tuple length");
        }
        return product(module, fields).map(Some);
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
            let may_be_null = token(tokens.len() - 1) == Some("?");
            return Ok(Some(if may_be_null { Type::Dynamic } else { Type::Task }));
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
                Element::parse(name).or_else(|| items.parse(index, name))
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
            && let Some(kind) = token(4).and_then(|name| items.entry(index, name))
        {
            return Ok(Some(Type::Map(kind)));
        }
        // Of whatever else, `{}` is a map there and no object.
        let end = tokens.len().checked_sub(1).and_then(token);
        if [token(0), token(1), token(2), token(3)] == [Some("map"), Some("<"), Some("text"), Some(",")]
            && end.is_some_and(|end| end.ends_with('>'))
        {
            return Ok(Some(Type::Map(Element::Any)));
        }
        // An instance or a case may be null anyway, so the type says
        // as much with the mark as without.
        let nullable = tokens.len() == 2 && token(1) == Some("?");
        if let Some(ty) = token(0).filter(|_| nullable).and_then(|name| items.named(name).only()) {
            return Ok(Some(ty));
        }
        return Ok(Some(Type::Dynamic));
    }
    Ok(Some(match tokens[0].span.text(file.source).unwrap() {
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
        name => match (Unit::parse(name), items.named(name)) {
            (Some(unit), _) => Type::Measure(unit),
            (_, Named { class: Known::One(id), .. }) => Type::Class(id),
            (_, Named { cases: Known::One(id), .. }) => Type::Enum(id),
            // A script's own type of this name comes first.
            (_, Named { class: Known::Nothing, cases: Known::Nothing }) => match name {
                "quat" => Type::Quat,
                "mat4" => Type::Mat4,
                // `{}` is a map there and no object, as with the types of its values.
                "map" => Type::Map(Element::Any),
                _ => Type::Dynamic,
            },
            _ => Type::Dynamic,
        },
    }))
}
impl Context<'_, '_> {
    /// Fills in `kept`.
    fn keep_what_tries_change(&mut self) {
        for (index, file) in self.res.files.iter().enumerate() {
            let nodes = &file.ast.nodes;
            let all = |kinds: &'static [N]| nodes.iter().enumerate().filter(|(_, node)| kinds.contains(&node.kind));
            for (id, node) in all(&[N::Try]) {
                let Some(&operand) = node.children.first() else { continue };
                let mut changed = BTreeSet::new();
                let mut open = vec![operand];
                while let Some(id) = open.pop() {
                    let node = &nodes[id];
                    open.extend(&node.children);
                    let mut to = node.children.first().filter(|_| node.kind == N::Assignment);
                    // In `at.x = 3` it is `at` that changes.
                    while let Some(part) = to.filter(|to| !self.refs.contains_key(&(index, **to))) {
                        to = nodes[*part].children.first();
                    }
                    changed.extend(to.and_then(|&to| self.refs.get(&(index, to))));
                }
                if changed.is_empty() {
                    continue;
                }
                let around = |(_, of): &(NodeId, &hidl_syntax::Node)| of.span.start <= node.span.start && node.span.end <= of.span.end;
                let loops = all(&[N::For, N::While]).filter(around).map(|(id, of)| (id, of.span));
                for (id, within) in loops.chain([(id, nodes[operand].span)]) {
                    let is_from_outside = |slot: &&Slot| {
                        let declared = self.res.binding(**slot).site;
                        declared.file != index || declared.span.start < within.start || within.end <= declared.span.start
                    };
                    let kept = self.kept.entry((index, id)).or_default();
                    for &slot in changed.iter().filter(is_from_outside) {
                        if !kept.contains(&slot) {
                            kept.push(slot);
                        }
                    }
                }
            }
        }
    }
    fn build(&mut self) -> Result<()> {
        for (i, file) in self.res.files.iter().enumerate() {
            let ast = &file.ast;
            self.site = Site {
                file: i,
                span: ast.nodes[ast.root].span,
            };
            self.module.files.push(SourceData {
                path: file.path.clone(),
                text: file.source.into(),
            });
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
        self.keep_what_tries_change();
        self.find_memories();
        self.find_hooks();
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
            for (index, b) in frame.slots.iter().enumerate().filter(|(_, b)| !b.inherited) {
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
            let hook = changes::spelled(file, frame.owner);
            let mut f = Function::new(hook.as_deref().unwrap_or(name), Source(frame.file as u32), node.span);
            match node.kind {
                N::File => {
                    self.known.insert(id);
                }
                N::Function | N::Lambda => {
                    if node.operator.and_then(|s| s.text(file.source)) == Some("thread") {
                        self.thread_functions.insert(id);
                    }
                    if node.kind == N::Function && ast.is_top(frame.owner) {
                        let slot = *self
                            .slots
                            .get(&(frame.file, frame.owner))
                            .ok_or("missing function slot")?;
                        // A static one has the name of its class with it.
                        f.name.clone_from(&self.res.binding(slot).name);
                        self.functions.insert(slot, id);
                    } else {
                        f.parent = frame.parent.map(|n| FnId(n as u32));
                    }
                    if node.kind == N::Lambda && node.name.is_some() {
                        f.params.push(Type::Dynamic);
                    }
                    for &c in &node.children {
                        let child = &ast.nodes[c];
                        match child.kind {
                            // A test makes them up itself.
                            N::Parameter if ast.test_name(frame.owner).is_some() => {}
                            N::Parameter => {
                                let written = annotation(&mut self.module, self.shapes, &self.items, frame.file, file, c)?;
                                // What a variable held before is of its type.
                                let of_hook = || self.changes((frame.file, frame.owner));
                                f.params.push(written.or_else(of_hook).unwrap_or(Type::Dynamic));
                            }
                            N::Annotation | N::TypeParameter => {
                                // Erase generic type parameters / metadata annotations in MIR.
                            }
                            _ => {}
                        }
                    }
                    if let Some(ty) = self.gives_back((frame.file, frame.owner), frame.parent)? {
                        let is_started = matches!(node.operator.and_then(|word| word.text(file.source)), Some("async" | "thread"));
                        // The check refuses an `async func` that says it gives a task, and one mistake is enough.
                        f.result = match ty {
                            Type::Task if is_started => {
                                let mut written = node.children.iter().map(|&c| &ast.nodes[c]).filter(|c| c.kind == N::Type);
                                let is_bare = written.any(|ty| file.type_text(ty.span) == "Task");
                                if is_bare { Type::Unit } else { Type::Dynamic }
                            }
                            ty => ty,
                        };
                        self.known.insert(id);
                    } else if node.kind == N::Function && ast.is_top(frame.owner) && gives_nothing(ast, frame.owner) {
                        f.result = Type::Unit;
                        self.known.insert(id);
                        self.silent.insert(id);
                    }
                    if node.operator.and_then(|word| word.text(file.source)) == Some("async") {
                        let gives = std::mem::replace(&mut f.result, Type::Dynamic);
                        self.async_functions.insert(id, self.known.contains(&id).then_some(gives));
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
                N::Limits | N::Rule => {
                    // What it belongs to is only found later, see `find_rules`.
                    f.name = "<rule>".into();
                    f.result = Type::Dynamic;
                    self.known.insert(id);
                }
                N::Extend
                | N::Shape
                | N::Interface
                | N::Handler
                | N::Event
                | N::Construction
                | N::Property
                => {}
                _ => return Err("unsupported function owner"),
            }
            self.module.functions.push(f);
        }
        self.link_class_extensions();
        self.link_struct_functions();
        self.link_computed();
        self.find_rules();
        self.find_called();
        for &index in self.res.groups.iter().flatten() {
            let id = FnId(index as u32);
            self.module.initializers.push(id);
            self.compile_one(id)?;
        }
        for id in self.functions.values().copied().collect::<Vec<_>>() {
            self.compile_one(id)?;
        }
        for (_, id) in self.struct_functions.values().flatten().copied().collect::<Vec<_>>() {
            self.compile_one(id)?;
        }
        self.compile_rules()?;
        self.compile_makers()?;
        // Each of them can ask for more of the others.
        loop {
            self.fill()?;
            self.compile_conversions()?;
            if !self.compile_readers()? {
                break;
            }
        }
        self.compile_look()?;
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
    /// [`Self::compile`] for whoever needs nothing of the function.
    fn compile_one(&mut self, id: FnId) -> Result<()> {
        match self.compile(id) {
            Err(BROKEN) => Ok(()),
            done => done,
        }
    }
    fn compile(&mut self, id: FnId) -> Result<()> {
        if !self.module.functions[id].blocks.is_empty() {
            return match self.unclear.contains(&id) {
                true => Err(BROKEN),
                false => Ok(()),
            };
        }
        if self.inferring.len() >= 32 || !self.inferring.insert(id) {
            return Err("call needs a result annotation before inference");
        }
        let failed = match self.compile_body(id) {
            Err(reason) if self.gathered.is_some() => {
                self.note(reason);
                true
            }
            done => done?,
        };
        if !failed {
            return Ok(());
        }
        // Nobody runs it. The others only have to see that it was looked at.
        let f = &mut self.module.functions[id];
        f.blocks = PrimaryMap::new();
        f.blocks.push(BlockData {
            params: vec![],
            insts: vec![],
            end: None,
        });
        self.inferring.remove(&id);
        if self.known.contains(&id) {
            return Ok(());
        }
        self.unclear.insert(id);
        Err(BROKEN)
    }
    /// Whether there were mistakes, where all of them are wanted.
    fn compile_body(&mut self, id: FnId) -> Result<bool> {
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
            .filter(|c| !self.needs_no_cell(c.origin) && !self.is_kept_parameter(id, c.origin))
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
        let result = match self.async_functions.get(&id) {
            Some(&gives) => gives,
            None => self.known.contains(&id).then_some(signature.result),
        };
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
            tries: vec![],
            homes: vec![],
            result,
            present: BTreeMap::new(),
            held: BTreeMap::new(),
            tuples: BTreeMap::new(),
            failed: false,
            checks: Default::default(),
            sides: None,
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
        if body.cx.extension_receivers.contains_key(&id) {
            body.receiver_cell = Some(params[argc - 1]);
        } else if body.cx.inherited_receiver(id).is_some() {
            body.receiver_cell = params.last().copied();
        }
        body.record_receiver()?;
        for (capture, &v) in captures.into_iter().zip(&params[argc..]) {
            body.locals.insert(capture.origin, Place::Cell(v));
            body.record_local(capture.origin, v)?;
        }
        let tail = if node.kind == N::File {
            body.begin_memories()?;
            for child in file.ast.top() {
                if body.current.is_none() {
                    // Behind a loop that never ends. What is declared there would never have a value.
                    let child = &file.ast.nodes[child];
                    if matches!(child.kind, N::Let | N::Var | N::Const) {
                        body.at(child.span);
                        return Err("nothing gets here, the loop before it never ends");
                    }
                    continue;
                }
                let start = body.position()?;
                let first = body.cx.module.globals.len();
                let span = file.ast.nodes[child].span;
                body.begin_checks(None, &[child], span)?;
                body.statements(&[child], false)?;
                if body.current.is_none() {
                    continue;
                }
                body.settle_notes(span)?;
                body.checks = Default::default();
                let end = body.position()?;
                if start != end {
                    let globals = first..body.cx.module.globals.len();
                    let child = &file.ast.nodes[child];
                    let fixed = matches!(child.kind, N::Let | N::Const);
                    let written = child.span.text(file.source).filter(|_| fixed).map(str::to_owned);
                    body.cx.starts.push(crate::bytecode::InitRange { id, start, end, globals, written });
                }
            }
            None
        } else if node.kind == N::Class {
            Some(body.class_body(frame.owner, &params[..argc])?)
        } else if matches!(node.kind, N::Limits | N::Rule) {
            body.rules_body()?
        } else {
            let last = *node.children.last().ok_or("missing function body")?;
            body.begin_checks(Some(frame.owner), &[last], file.ast.nodes[last].span)?;
            let is_test = file.ast.test_name(frame.owner).is_some();
            if is_test && !body.cx.is_published() {
                body.make_up(frame.owner)?;
            }
            body.before_body(frame.owner)?;
            if is_test && body.cx.is_published() {
                // Nobody who plays a game runs its tests.
                None
            } else if file.ast.nodes[last].kind == N::Block {
                body.statements(&file.ast.nodes[last].children, true)?
            } else {
                let value = body.given_back(last);
                body.arrived(value)?
            }
        };
        if body.failed {
            return Ok(true);
        }
        let tail = tail.filter(|_| !body.cx.silent.contains(&id));
        if body.current.is_some() {
            let mut exit = node.span;
            if body.cx.symbols.is_some()
                && node.kind != N::File
                && let Some(&last) = node.children.last()
            {
                let end = &file.ast.nodes[last];
                exit = if node.kind == N::Class {
                    // The bracket behind its members.
                    Span { start: node.span.end.saturating_sub(1), end: node.span.end }
                } else if end.kind == N::Block {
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
        if self.async_functions.contains_key(&id) {
            self.start_as_task(id)?;
        } else if file.ast.is_once(frame.owner) {
            self.run_once(id)?;
        }
        self.known.insert(id);
        self.inferring.remove(&id);
        self.shorten(id);
        Ok(false)
    }
}

/// What lowering an expression ends with if none of its ways gets to its end.
const LEFT: &str = "nothing gets to the end of this expression";
/// What it ends with if it needs something that has a mistake itself. Nobody is told about it.
const BROKEN: &str = "something this needs has a mistake";

#[derive(Clone, Copy)]
enum Place {
    Ssa(Var),
    Cell(Value),
}
/// A variable that is in `cell` while a `try` runs that changes it, and is `var` around that.
struct Moved {
    slot: Slot,
    var: Var,
    cell: Value,
}
/// See [`Body::around`].
type Around = (Option<Value>, usize, usize, usize, usize);
struct Body<'a, 'r, 's> {
    implicit: Option<Value>,
    /// What `this` is, in a cell unless the function got it as one of its values.
    receiver_cell: Option<Value>,
    receivers: Vec<BTreeMap<String, Value>>,
    cx: &'a mut Context<'r, 's>,
    file: &'r File<'s>,
    index: usize,
    id: FnId,
    builder: Builder,
    current: Option<Block>,
    locals: BTreeMap<Slot, Place>,
    /// Where each of the loops around goes on and ends, and in how many `try` it stands.
    loops: Vec<(Block, Block, usize)>,
    /// The `try` that are open here, each with what it changes.
    tries: Vec<Vec<Moved>>,
    /// The cells that the loops around made for what a `try` in them changes, so that not every round makes one.
    homes: Vec<(Slot, Value)>,
    result: Option<Type>,
    /// The comparison of an `assert` that is worked out now, and both of its sides once they are there.
    sides: Option<(NodeId, Option<asserts::Compared>)>,
    /// The types of dynamic values that are null otherwise.
    present: BTreeMap<Value, Type>,
    /// What was worked out already and stands for the expression there.
    held: BTreeMap<NodeId, Value>,
    /// What is in the tuples this body writes, which are vectors where one is expected.
    tuples: BTreeMap<Value, Args>,
    /// Whether there was a mistake and the others are wanted too.
    failed: bool,
    checks: rules::Checks,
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
                let text = s.text(self.file.source).unwrap_or("");
                if text.starts_with("return") {
                    self.at(s);
                    return Err("return without a value");
                }
                // The end of the function is where it gets to without one.
                let start = s.end - usize::from(text.ends_with('}'));
                self.at(if start < s.end { Span { start, ..s } } else { s });
                return Err("missing result");
            }
        }
        self.result = Some(ty);
        self.before_leaving(value, s)?;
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
        if self.index == slot.frame && self.file.ast.is_top(binding.node) {
            let g = self.cx.module.globals.push(storage);
            self.cx.globals.insert(slot, g);
            if let Some(symbols) = &mut self.cx.symbols {
                symbols
                    .globals
                    .insert(g, (self.index, binding.name.clone()));
            }
            self.emit(Op::Init(g), &[v], Type::Unit, s)?;
        } else if binding.captured {
            // The `result` behind an `ensures` gets its value at each end of the function.
            let known = self.cx.cells.get(&slot).copied().filter(|&cell| self.cx.module.cells[cell] == storage);
            let c = known.unwrap_or_else(|| self.cx.module.cells.push(storage));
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
            let binding = self.cx.res.binding(slot);
            self.declared_present(value, binding.site.file, binding.node);
        }
        Ok(value)
    }
    fn read_slot(&mut self, slot: Slot, s: Span) -> Result<Value> {
        if self.cx.broken.contains(&slot) {
            return Err(BROKEN);
        }
        if self.cx.is_kept_parameter(self.id, slot) || self.checks.is_elsewhere && self.cx.is_of_class(slot) {
            return self.parameter_of_class(slot, s);
        }
        if let Some((name, _)) = self.cx.class_member(slot) {
            if let Some(value) = self.own_computed(&name, s)? {
                return Ok(value);
            }
            if self.cx.of_struct(slot)
                && let Some(value) = self.own_struct_member(&name, s)?
            {
                return Ok(value);
            }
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
            if self.cx.needs_no_cell(c.origin) {
                continue;
            }
            let Some(Place::Cell(v)) = self.locals.get(&c.origin) else {
                return Err("capture before binding");
            };
            args.push(*v);
        }
        if let Some(cell) = self.cx.inherited_receiver(target) {
            let this = self.receiver_cell.ok_or("missing class receiver capture")?;
            args.push(match self.builder.ty(this)? {
                Type::Cell(_) => this,
                _ => self.emit(Op::NewCell(cell), &[this], Type::Cell(cell), s)?,
            });
        }
        self.cx.compile(target)?;
        self.emit(Op::Closure(target), &args, Type::Func(target), s)
    }
    fn statements(&mut self, list: &[NodeId], result_context: bool) -> Result<Option<Value>> {
        let mut tail = None;
        let around = self.around();
        for (at, &id) in list.iter().enumerate() {
            // Nobody gets here, as behind a `return` that somebody put in to try something.
            if self.current.is_none() {
                break;
            }
            let node = &self.file.ast.nodes[id];
            if result_context && at + 1 == list.len() && self.gives(id) {
                let value = self.given_back(id);
                let value = self.arrived(value);
                tail = self.go_on(value, id, around)?.flatten();
            } else if node.kind == N::Tail {
                let last = node.children[0];
                let does = only_does(&self.file.ast, last);
                // Nobody gets the value of a `match` at the end of a function that gives nothing.
                let is_silent = self.cx.silent.contains(&self.id) || self.result == Some(Type::Unit) && does;
                let is_result = result_context && !is_silent;
                if !is_result || self.result.is_none() && does {
                    self.unasked(last);
                }
                let value = match is_result {
                    true => self.given_back(last),
                    false => self.expr(last, None),
                };
                let value = self.arrived(value);
                let value = self.go_on(value, id, around)?.flatten();
                if is_result {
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
    /// Whether this is what the function gives back, an `if … else …` at its end whose blocks end with a value.
    fn gives(&self, id: NodeId) -> bool {
        self.result != Some(Type::Unit) && gives(&self.file.ast, id)
    }
    /// Notes that nobody asks this for a value. In a `match` and a `try` that goes for each way too.
    fn unasked(&mut self, id: NodeId) {
        let ast = &self.file.ast;
        let c = &ast.nodes[id].children;
        match ast.nodes[id].kind {
            N::Switch => {
                self.cx.unasked.insert((self.index, id));
                for arm in c[1..].iter().filter_map(|&arm| ast.arm(arm)) {
                    self.unasked(arm.result);
                }
            }
            N::Try => {
                self.cx.unasked.insert((self.index, id));
                c.iter().for_each(|&way| self.unasked(way));
            }
            N::Call => {
                self.cx.unasked.insert((self.index, id));
            }
            N::Group => self.unasked(c[0]),
            N::Block => {
                if let Some(&last) = c.last().filter(|&&last| ast.nodes[last].kind == N::Tail) {
                    self.unasked(ast.nodes[last].children[0]);
                }
            }
            _ => {}
        }
    }
    fn statement(&mut self, id: NodeId) -> Result<()> {
        let around = self.around();
        let ast = &self.file.ast;
        let is_declaration = matches!(
            ast.nodes[id].kind,
            N::Function | N::Class | N::Extend | N::Shape | N::Enum | N::Union | N::Interface | N::Alias | N::Import
        );
        // Which of these a build has isn't chosen here, and lowering never meets an `@if`. `fits` looks at them.
        let is_open = self.cx.gathered.is_some() && !is_declaration && crate::chosen::is_guarded(ast, id);
        let done = if is_open { Err(BROKEN) } else { self.lower_statement(id) };
        let done = self.arrived(done);
        self.go_on(done, id, around).map(|_| ())
    }
    /// What a statement is in: the item of a list, and the numbers of receivers, of loops, of `try` and of cells for those.
    fn around(&self) -> Around {
        (self.implicit, self.receivers.len(), self.loops.len(), self.tries.len(), self.homes.len())
    }
    /// Keeps the mistake in a statement or a member where all of them are wanted, so that whatever comes next is
    /// looked at too.
    fn go_on<T>(&mut self, done: Result<T>, id: NodeId, around: Around) -> Result<Option<T>> {
        let reason = match done {
            Err(reason) if self.cx.gathered.is_some() => reason,
            done => return done.map(Some),
        };
        self.cx.note(reason);
        self.failed = true;
        self.implicit = around.0;
        self.receivers.truncate(around.1);
        self.loops.truncate(around.2);
        for moved in self.tries.drain(around.3..).flatten() {
            self.locals.insert(moved.slot, Place::Ssa(moved.var));
        }
        self.checks.outside.truncate(around.3);
        self.homes.truncate(around.4);
        if self.current.is_some_and(|block| self.builder.function().blocks[block].end.is_some()) {
            self.current = None;
        }
        // What it declares has at least a type if one is written there.
        let node = &self.file.ast.nodes[id];
        if matches!(node.kind, N::Let | N::Var | N::Const)
            && node.name.is_some()
            && let Some(&slot) = self.cx.slots.get(&(self.index, id))
        {
            let (shapes, items) = (self.cx.shapes, &self.cx.items);
            let ty = annotation(&mut self.cx.module, shapes, items, self.index, self.file, id);
            let value = match (ty, self.current) {
                (Ok(Some(ty)), Some(_)) => self.emit(Op::Null, &[], ty, node.span),
                _ => Err(BROKEN),
            };
            if value.and_then(|value| self.bind(slot, value, node.span)).is_ok() {
                return Ok(None);
            }
        }
        let mut within = vec![id];
        while let Some(id) = within.pop() {
            within.extend(&self.file.ast.nodes[id].children);
            if let Some(&slot) = self.cx.slots.get(&(self.index, id))
                && !self.cx.functions.contains_key(&slot)
            {
                self.cx.broken.insert(slot);
            }
        }
        Ok(None)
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
            | N::Enum
            | N::Union
            | N::Interface
            | N::Class
            | N::Extend
            | N::Project
            | N::Alias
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
                let mut v = if ty.is_none() && self.typed() && ast.nodes[init].kind == N::List {
                    self.inferred_list(init)?
                } else {
                    self.lent(init, ty, (self.index, id))?
                };
                // A variable has the type of its first value. Which function that is says nothing about the ones to come,
                // and neither does `null`.
                if node.kind == N::Var && ty.is_none() && matches!(self.builder.ty(v)?, Type::Null | Type::Func(_)) {
                    v = self.coerce(v, Type::Dynamic, ast.nodes[init].span)?;
                }
                let slot = self.cx.slots[&(self.index, id)];
                if self.index == slot.frame && ast.is_top(id) {
                    self.bind(slot, v, s)?;
                    self.declared_variable(slot, s)?;
                } else {
                    self.check_variable(id, v, s)?;
                    self.bind(slot, v, s)?;
                }
            }
            N::Assignment => self.assign(id)?,
            N::Statement => {
                self.unasked(c[0]);
                self.expr(c[0], None)?;
            }
            N::Return => {
                let result = c.first().map(|&e| self.given_back(e)).transpose()?;
                self.ret(result, s)?;
            }
            N::If => {
                if let Some(word) = ast.remembers(id) {
                    return self.remembering(id, word);
                }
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
                let homes = self.make_homes(id, s)?;
                let pattern = &ast.nodes[c[0]];
                let range = &ast.nodes[c[1]];
                if range.kind != N::Range {
                    self.iterate(c, s)?;
                    self.homes.truncate(homes);
                    return Ok(());
                }
                if ast.tokens_in(pattern.span).len() != 1 || range.kind != N::Range {
                    return Err("only single-binding integer range iteration is supported");
                }
                // Evaluate both bounds exactly once. A successful test proves
                // the hidden next index fits, even for end == i64::MAX.
                let start = self.expr(range.children[0], Some(Type::Int))?;
                let bound = if ast.takes_last(c[1]) {
                    self.behind(range.children[1])?
                } else {
                    self.expr(range.children[1], Some(Type::Int))?
                };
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
                self.loops.push((head, exit, self.tries.len()));
                self.statement(c[2])?;
                self.loops.pop();
                if self.current.is_some() {
                    self.jump(head, &[], s)?;
                }
                self.builder.seal(head)?;
                self.enter(exit)?;
                self.homes.truncate(homes);
            }
            N::While => {
                let homes = self.make_homes(id, s)?;
                let head = self.builder.block();
                let body = self.builder.block();
                // Nothing comes behind `while true` without a `break`.
                let endless = leaves(&self.file.ast, id);
                let exit = if endless { head } else { self.builder.block() };
                self.jump(head, &[], s)?;
                self.current = Some(head);
                if endless {
                    self.jump(body, &[], ast.nodes[c[0]].span)?;
                } else {
                    let cond = self.expr(c[0], Some(Type::Bool))?;
                    self.branch(cond, body, exit, ast.nodes[c[0]].span)?;
                }
                self.enter(body)?;
                self.loops.push((head, exit, self.tries.len()));
                self.statement(c[1])?;
                self.loops.pop();
                if self.current.is_some() {
                    self.jump(head, &[], s)?;
                }
                self.homes.truncate(homes);
                self.builder.seal(head)?;
                if endless {
                    self.current = None;
                } else {
                    self.enter(exit)?;
                }
            }
            N::Throw => {
                let value = self.expr(c[0], Some(Type::Dynamic))?;
                let value = self.coerce(value, Type::Dynamic, s)?;
                self.emit(Op::Throw, &[value], Type::Unit, s)?;
                self.end(Term::Trap(TrapKind::TypeCheck), s)?;
            }
            N::Assert => self.assert(id)?,
            N::Break | N::Continue => {
                let &(head, exit, tries) = self.loops.last().ok_or("outside loop")?;
                // What is behind the loop isn't in the `try` that this leaves. A `return` needs none of this, because
                // the handlers of a function go with it.
                for at in (tries..self.tries.len()).rev() {
                    self.leave_try(at, s)?;
                    let moved = std::mem::take(&mut self.tries[at]);
                    self.read_back(&moved, s)?;
                    self.tries[at] = moved;
                }
                self.jump(if node.kind == N::Break { exit } else { head }, &[], s)?;
            }
            _ => return Err("unsupported statement or declaration"),
        }
        Ok(())
    }
    fn assign(&mut self, id: NodeId) -> Result<()> {
        let n = &self.file.ast.nodes[id];
        let sign = n.operator.and_then(|op| op.text(self.file.source)).unwrap_or("=");
        self.store(n.children[0], n.children[1], sign, n.span)
    }
    /// `lhs = rhs`, or `lhs += rhs` and its like.
    fn store(&mut self, lhs: NodeId, rhs: NodeId, sign: &str, span: Span) -> Result<()> {
        self.writing(lhs, |body| body.store_in(lhs, rhs, sign, span))
    }
    fn store_in(&mut self, lhs: NodeId, rhs: NodeId, sign: &str, span: Span) -> Result<()> {
        let ast = &self.file.ast;
        // `xs[i] += 1` reads the item first.
        let step = Some(&sign[..1]).filter(|sign| *sign != "=");
        if ast.nodes[lhs].kind == N::Index {
            let receiver = &ast.nodes[lhs];
            let target = self.expr(receiver.children[0], None)?;
            if self.typed()
                && let Type::List(el) = self.builder.ty(target)?
            {
                return self.set_element(target, el, receiver.children[1], rhs, sign, span);
            }
            if let Type::Buffer(el) = self.builder.ty(target)?
                && let Some(elem) = el.to_buffer_elem()
            {
                let index = self.expr(receiver.children[1], Some(Type::Int))?;
                let value = if let Some(step) = step {
                    let load = Op::BufLoad { elem, unchecked: false };
                    let old = self.emit(load, &[target, index], elem.value_ty(), span)?;
                    let by = self.operand(rhs, elem.value_ty())?;
                    let value = self.binary(step, old, by, span)?;
                    self.coerce(value, elem.value_ty(), span)?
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
                    span,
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
            let index = self.key_of(target, receiver.children[1])?;
            let value = if let Some(step) = step {
                let old = self.emit(Op::Index, &[target, index], Type::Dynamic, span)?;
                let old = self.coerce(old, expected, span)?;
                let by = self.operand(rhs, expected)?;
                let value = self.binary(step, old, by, span)?;
                let value = self.coerce(value, expected, span)?;
                self.coerce(value, Type::Dynamic, span)?
            } else {
                self.collection_item(rhs, expected)?
            };
            self.emit(Op::Put, &[target, index, value], Type::Unit, span)?;
            return Ok(());
        }
        let named = self.cx.refs.contains_key(&(self.index, lhs));
        if ast.nodes[lhs].kind == N::Member && !named {
            return self.assign_member(lhs, rhs, sign, span);
        }
        if ast.nodes[lhs].kind != N::Name && !named {
            return Err("nonlocal assignment target");
        }
        let slot = self.target(lhs)?;
        if let Some((name, kind)) = self.cx.class_member(slot) {
            if self.cx.computed.contains_key(&name) {
                let this = self.this_value(span)?;
                self.sets_computed(this, &name, span)?;
            }
            if self.cx.of_struct(slot) {
                return self.keeps(&name, span);
            }
            if kind != N::Var && !(kind == N::Event && sign == "+=") {
                return Err("immutable target");
            }
            let receiver = self.this_value(span)?;
            return self.assign_object_field(receiver, &name, rhs, sign, span);
        }
        let binding = self.cx.res.binding(slot);
        if self.cx.res.files[binding.site.file].ast.nodes[binding.node].kind != N::Var {
            return Err("immutable target");
        }
        let old = if step.is_some() {
            Some(self.read(slot, ast.nodes[lhs].span)?)
        } else {
            None
        };
        if self.cx.broken.contains(&slot) {
            return Err(BROKEN);
        }
        let ty = self.slot_type(slot).ok_or("missing slot type")?;
        let v = if let Some(old) = old {
            let mut rhs = self.operand(rhs, ty)?;
            if self.builder.ty(rhs)? == Type::Dynamic && ty.number() {
                rhs = self.coerce(rhs, ty, span)?;
            }
            let result = self.binary(&sign[..1], old, rhs, span)?;
            self.coerce(result, ty, span)?
        } else {
            let file = self.cx.res.frames[slot.frame].file;
            self.lent(rhs, Some(ty), (file, binding.node))?
        };
        if let Some(&g) = self.cx.globals.get(&slot) {
            self.emit(Op::Store(g), &[v], Type::Unit, span)?;
            self.wrote_variable(slot, Some(v), span)?;
        } else {
            self.check_variable(binding.node, v, span)?;
            match self.locals[&slot] {
                Place::Ssa(var) => {
                    self.builder.write(self.here()?, var, v)?;
                    self.record_local(slot, v)?;
                }
                Place::Cell(cell) => {
                    self.emit(Op::WriteCell, &[cell, v], Type::Unit, span)?;
                }
            }
        }
        Ok(())
    }
}
