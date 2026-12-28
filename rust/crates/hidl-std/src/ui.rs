//! What stands behind `ui.run` and behind the layouts of a program.
//!
//! The functions that a script calls are written in HIDL, in `ui.hor` of the compiler. A `layout for Notebook` is a script too, see
//! `hidl_compiler::layouts`, which says here part by part what there is now. [`draw`] calls it and has all of it as a
//! [`Drawn`]. Who has windows, such as `horizon-app`, is a [`Host`]: the program lets it have the thread whenever it waits. So
//! nothing here knows how a window looks or what draws it.
use crate::support::*;
use hidl_runtime::vm::{Came, Vm, Waiter};
use hidl_runtime::{Closure, Coroutine, Handle, Root};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

/// A value of a layout, without the heap it came from.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Null,
    Bool(bool),
    Int(i64),
    F32(f32),
    F64(f64),
    Text(String),
    /// A case of an enum, by its name.
    Word(String),
    Vector(Vec<f32>),
    List(Vec<Shown>),
    Object(Vec<(String, Shown)>),
}

impl Shown {
    /// The value as a text shows it. Nothing for one that is no text.
    pub fn text(&self) -> Option<String> {
        Some(match self {
            Self::Null => String::new(),
            Self::Bool(value) => value.to_string(),
            Self::Int(value) => value.to_string(),
            Self::F32(value) => value.to_string(),
            Self::F64(value) => value.to_string(),
            Self::Text(text) | Self::Word(text) => text.clone(),
            Self::Vector(_) | Self::List(_) | Self::Object(_) => return None,
        })
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Int(value) => Some(*value as f64),
            Self::F32(value) => Some(f64::from(*value)),
            Self::F64(value) => Some(*value),
            _ => None,
        }
    }
}

/// A part of a layout as it is now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub kind: String,
    /// Empty if it has none.
    pub name: String,
    /// The same from one time to the next, and another one than those next to it have.
    pub key: String,
    /// The line of the layout that it begins in.
    pub line: usize,
    pub properties: Vec<(String, Shown)>,
    /// What somebody wants to hear of, `on_pressed` and the like, each with its place in [`Drawn::calls`].
    pub events: Vec<(String, usize)>,
    /// The properties that are a variable of the script, in the same way.
    pub held: Vec<(String, usize)>,
    pub children: Vec<Part>,
}

/// What a layout shows now.
#[derive(Default)]
pub struct Drawn {
    pub design: Vec<(String, Shown)>,
    pub root: Option<Part>,
    /// The functions of the script that are called for its events.
    pub calls: Vec<Root<Closure>>,
}

/// A window that a program wants.
pub struct Window {
    /// Which machine it belongs to.
    pub world: u32,
    /// What [`draw`] calls for what is in it.
    pub layout: Root<Closure>,
    pub title: String,
    pub size: [f32; 2],
    done: Handle<Coroutine>,
}

impl Window {
    /// It is closed, and the program goes on with this.
    pub fn close(&self, code: i64) {
        answer(self.world, self.done, Ok(Answer::Int(code)));
    }

    /// There is none, and that is why.
    pub fn fail(&self, why: impl Into<String>) {
        answer(self.world, self.done, Err(why.into()));
    }
}

/// Something that a program asks who sits before it.
pub struct Question {
    pub world: u32,
    pub kind: Asked,
    done: Handle<Coroutine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// `ui.confirm`
    Confirm { question: String, detail: String, yes: String, no: String, danger: bool },
    /// `ui.open_file`, with the endings that it shows, such as `txt`.
    Open { title: String, endings: Vec<String> },
    /// `ui.save_file`, with the name that stands there at the start.
    Save { title: String, name: String, endings: Vec<String> },
}

impl Question {
    pub fn agreed(&self, yes: bool) {
        answer(self.world, self.done, Ok(Answer::Bool(yes)));
    }

    pub fn file(&self, path: Option<String>) {
        answer(self.world, self.done, Ok(path.map_or(Answer::Nothing, Answer::Text)));
    }

    pub fn fail(&self, why: impl Into<String>) {
        answer(self.world, self.done, Err(why.into()));
    }
}

/// Whoever has windows for the programs of this thread.
pub trait Host {
    /// The program waits, for `most` at the longest. The host takes what is [wanted], draws, hears what somebody does and starts
    /// what is called for that. It gives the thread back at once if a script has something to do.
    fn rest(&mut self, vm: &mut Vm, most: Duration);
}

enum Answer {
    Nothing,
    Bool(bool),
    Int(i64),
    Text(String),
}

#[derive(Default)]
struct Desk {
    host: Option<Box<dyn Host>>,
    windows: VecDeque<Window>,
    questions: VecDeque<Question>,
    /// The exit code with which the program closes its window.
    closing: Option<(u32, i64)>,
    /// What has an answer that its script doesn't have yet.
    answers: VecDeque<(u32, Handle<Coroutine>, Result<Answer, String>)>,
    /// How many windows and questions of each machine are open.
    open: Vec<(u32, usize)>,
    drawing: Option<Drawing>,
}

/// A layout while it says what it has.
#[derive(Default)]
struct Drawing {
    drawn: Drawn,
    /// The parts around the one that comes next, the outermost first.
    around: Vec<Around>,
    /// How often each number has come outside of all parts, for a layout that was included as the outermost one.
    outside: HashMap<i64, usize>,
}

struct Around {
    part: Part,
    /// How often each number has come in it. Those of one `for` have the same, and are told apart by their order.
    seen: HashMap<i64, usize>,
}

impl Drawing {
    /// What a part is told apart by from those next to it.
    fn key(&mut self, id: i64) -> String {
        let seen = self.around.last_mut().map_or(&mut self.outside, |around| &mut around.seen);
        let count = seen.entry(id).or_default();
        *count += 1;
        match *count {
            1 => id.to_string(),
            count => format!("{id}#{count}"),
        }
    }
}

thread_local! {
    static DESK: RefCell<Desk> = RefCell::default();
}

fn with<R>(f: impl FnOnce(&mut Desk) -> R) -> R {
    DESK.with(|desk| f(&mut desk.borrow_mut()))
}

/// Who shows the windows of this thread from now on.
pub fn set_host(host: Option<Box<dyn Host>>) {
    let before = with(|desk| std::mem::replace(&mut desk.host, host));
    // It may let go of windows, and those come back here.
    drop(before);
}

/// Whether somebody shows the windows of this thread.
pub fn has_host() -> bool {
    with(|desk| desk.host.is_some())
}

/// A window that the program has asked for since the last time.
pub fn wanted() -> Option<Window> {
    with(|desk| desk.windows.pop_front())
}

/// Something that the program has asked since the last time.
pub fn asked() -> Option<Question> {
    with(|desk| desk.questions.pop_front())
}

/// The exit code of `ui.close`, if the program has called it.
pub fn closing(world: u32) -> Option<i64> {
    with(|desk| desk.closing.take_if(|(of, _)| *of == world)).map(|(_, code)| code)
}

/// Whether the machine has a window, or waits for an answer.
pub(crate) fn has_some(vm: &Vm) -> bool {
    let world = vm.heap().world();
    with(|desk| desk.open.iter().any(|&(of, count)| of == world && count > 0))
}

/// Whether a layout is worked out now. Nothing in there can wait.
pub(crate) fn is_drawing() -> bool {
    with(|desk| desk.drawing.is_some())
}

/// Has the host the thread while the program waits? Nobody else has to sleep then.
pub(crate) fn rest(vm: &mut Vm, most: Duration) -> bool {
    if !has_some(vm) {
        return false;
    }
    let Some(mut host) = with(|desk| desk.host.take()) else { return false };
    host.rest(vm, most);
    with(|desk| {
        desk.host.get_or_insert(host);
    });
    true
}

fn answer(world: u32, token: Handle<Coroutine>, given: Result<Answer, String>) {
    with(|desk| {
        desk.answers.push_back((world, token, given));
    });
}

/// The next script that has its answer.
pub(crate) fn next_waiter(vm: &mut Vm) -> Option<Came> {
    let world = vm.heap().world();
    loop {
        let paused = |vm: &Vm, token| vm.waiter_of(token) == Waiter::Paused;
        let next = with(|desk| {
            let at = desk.answers.iter().position(|&(of, token, _)| of == world && !paused(vm, token))?;
            if let Some((_, open)) = desk.open.iter_mut().find(|(of, _)| *of == world) {
                *open = open.saturating_sub(1);
            }
            desk.answers.remove(at)
        });
        let (_, token, given) = next?;
        let Waiter::There(waiter) = vm.waiter_of(token) else { continue };
        let given = given.map(|given| match given {
            Answer::Nothing => V::Null,
            Answer::Bool(value) => V::Bool(value),
            Answer::Int(value) => V::Int(value),
            Answer::Text(text) => V::Text(text.into()),
        });
        return Some((waiter, given));
    }
}

/// Calls the layout of a window, or any other function that a layout is, and gives what it shows. What went wrong in it is a
/// fault of the machine as anywhere else.
pub fn draw(vm: &mut Vm, layout: Handle<Closure>, args: &[V]) -> Result<Drawn, hidl_runtime::Trap> {
    let before = with(|desk| desk.drawing.replace(Drawing::default()));
    let called = vm.call_closure(layout, args);
    let drawing = with(|desk| std::mem::replace(&mut desk.drawing, before));
    called.map(|_| drawing.unwrap_or_default().drawn)
}

type Result<T, E = Error> = std::result::Result<T, E>;

/// Works on the layout that is drawn.
fn drawing<R>(f: impl FnOnce(&mut Drawing) -> Result<R>) -> Result<R> {
    with(|desk| desk.drawing.as_mut().map(f)).unwrap_or_else(|| {
        Err(Error::Failed("Layouts are shown by `ui.run` and can't be called".into()))
    })
}

fn part<R>(f: impl FnOnce(&mut Drawing, &mut Part) -> Result<R>) -> Result<R> {
    drawing(|drawing| {
        let mut around = drawing.around.pop().ok_or(Error::Data("this belongs in a part"))?;
        let done = f(drawing, &mut around.part);
        drawing.around.push(around);
        done
    })
}

fn shown(h: &Heap, value: &V) -> Shown {
    match value {
        V::Bool(value) => Shown::Bool(*value),
        V::Int(value) | V::Frames(value) => Shown::Int(*value),
        V::F32(value) => Shown::F32(*value),
        V::F64(value)
        | V::Px(value)
        | V::Pt(value)
        | V::Em(value)
        | V::Percent(value)
        | V::Degrees(value)
        | V::Milliseconds(value)
        | V::Seconds(value) => Shown::F64(*value),
        V::Text(text) | V::Motion(text) => Shown::Text(text.as_str().to_owned()),
        V::Vec2(lanes) => Shown::Vector(lanes.to_vec()),
        V::Vec3(lanes) => Shown::Vector(lanes.to_vec()),
        V::Vec4(lanes) | V::Quat(lanes) => Shown::Vector(lanes.to_vec()),
        V::Tuple(items) => {
            let items = h.list(*items).unwrap_or_default();
            let lanes: Option<Vec<f32>> = items.iter().map(|item| shown(h, item).number().map(|lane| lane as f32)).collect();
            lanes.map_or_else(|| Shown::List(items.iter().map(|item| shown(h, item)).collect()), Shown::Vector)
        }
        V::List(items) => Shown::List(h.list(*items).unwrap_or_default().iter().map(|item| shown(h, item)).collect()),
        V::Object(object) => match h.object(*object) {
            // A case of an enum that has no fields is its name.
            Ok(fields) if fields.variant_tag().is_some() && fields.slots().is_empty() => {
                let name = fields.shape().unwrap_or_default();
                Shown::Word(name.rsplit('.').next().unwrap_or_default().to_owned())
            }
            Ok(fields) => Shown::Object(fields.iter().map(|(name, value)| (name.as_str().to_owned(), shown(h, value))).collect()),
            Err(_) => Shown::Null,
        },
        V::Map(map) => match h.map(*map) {
            Ok(fields) => Shown::Object(fields.iter().map(|(name, value)| (name.as_str().to_owned(), shown(h, value))).collect()),
            Err(_) => Shown::Null,
        },
        _ => Shown::Null,
    }
}

/// `core.ui.part(kind, name, id, line)`: a part begins, and what follows is in it until `core.ui.end()`.
fn begins(_: &mut Heap, a: &[V]) -> Result<V> {
    let (kind, name, id, line) = (text(a, 0)?, text(a, 1)?, int(a, 2)?, int(a, 3)?);
    drawing(|drawing| {
        let key = drawing.key(id);
        let part = Part { kind: kind.into(), name: name.into(), key, line: line.max(0) as usize, ..Part::default() };
        drawing.around.push(Around { part, seen: HashMap::new() });
        Ok(V::Null)
    })
}

fn ends(_: &mut Heap, _: &[V]) -> Result<V> {
    drawing(|drawing| {
        let Around { part, .. } = drawing.around.pop().ok_or(Error::Data("no part has begun"))?;
        match drawing.around.last_mut() {
            Some(around) => around.part.children.push(part),
            None => drawing.drawn.root = Some(part),
        }
        Ok(V::Null)
    })
}

/// `core.ui.again(name, id)`: more about the part that has just ended, the outermost one of a layout that was included.
fn again(_: &mut Heap, a: &[V]) -> Result<V> {
    let (name, id) = (text(a, 0)?, int(a, 1)?);
    drawing(|drawing| {
        let last = match drawing.around.last_mut() {
            Some(around) => around.part.children.pop(),
            None => drawing.drawn.root.take(),
        };
        let mut part = last.ok_or(Error::Data("no part has ended"))?;
        if !name.is_empty() {
            part.name = name.into();
        }
        // The numbers of the other layout begin at 1 as well.
        part.key = format!("in{}", drawing.key(id));
        drawing.around.push(Around { part, seen: HashMap::new() });
        Ok(V::Null)
    })
}

/// What is written later counts, as a part has more to say than its styles.
fn put<T>(all: &mut Vec<(String, T)>, name: &str, value: T) {
    match all.iter_mut().find(|(own, _)| own == name) {
        Some((_, old)) => *old = value,
        None => all.push((name.to_owned(), value)),
    }
}

/// `core.ui.set(name, value)`, and `flag` and `number` for those whose type the compiler can look at.
fn set(h: &mut Heap, a: &[V]) -> Result<V> {
    let (name, value) = (text(a, 0)?, shown(h, &a[1]));
    part(|_, part| {
        put(&mut part.properties, name, value);
        Ok(V::Null)
    })
}

fn call(h: &mut Heap, value: &V) -> Result<Option<Root<Closure>>> {
    match value {
        V::Closure(closure) => Ok(Some(h.root(*closure)?)),
        V::Null => Ok(None),
        _ => Err(Error::Argument(1)),
    }
}

/// `core.ui.on("on_pressed", () => app.add())`
fn on(h: &mut Heap, a: &[V]) -> Result<V> {
    let name = text(a, 0)?;
    let Some(function) = call(h, &a[1])? else { return Ok(V::Null) };
    part(|drawing, part| {
        put(&mut part.events, name, drawing.drawn.calls.len());
        drawing.drawn.calls.push(function);
        Ok(V::Null)
    })
}

/// `core.ui.hold("text", app.query, value => { app.query = value; })`: a property that somebody changes who uses the part.
fn hold(h: &mut Heap, a: &[V]) -> Result<V> {
    let (name, value) = (text(a, 0)?, shown(h, &a[1]));
    let change = call(h, &a[2])?;
    part(|drawing, part| {
        put(&mut part.properties, name, value);
        part.held.retain(|(own, _)| own != name);
        if let Some(change) = change {
            part.held.push((name.to_owned(), drawing.drawn.calls.len()));
            drawing.drawn.calls.push(change);
        }
        Ok(V::Null)
    })
}

/// `core.ui.design("size", (1600, 900))`: the screen that the layout is made for.
fn design(h: &mut Heap, a: &[V]) -> Result<V> {
    let (name, value) = (text(a, 0)?, shown(h, &a[1]));
    drawing(|drawing| {
        // The one of a layout that is included doesn't count.
        if drawing.around.is_empty() {
            put(&mut drawing.drawn.design, name, value);
        }
        Ok(V::Null)
    })
}

const NOBODY: &str = "No window available. Start the app with `hidl run`";

/// Something that the program waits for until somebody answers.
fn asks(h: &mut Heap, begin: impl FnOnce(&mut Desk, u32, Handle<Coroutine>)) -> Result<V> {
    if with(|desk| desk.host.is_none()) && !with(|desk| desk.open.iter().any(|&(of, count)| of == h.world() && count > 0)) {
        return Err(Error::Failed(NOBODY.into()));
    }
    let (world, token) = (h.world(), h.alloc_token()?);
    with(|desk| {
        match desk.open.iter_mut().find(|(of, _)| *of == world) {
            Some((_, count)) => *count += 1,
            None => desk.open.push((world, 1)),
        }
        begin(desk, world, token);
    });
    Ok(V::Coroutine(token))
}

/// `core.ui.run(layout, title, size)`
fn run(h: &mut Heap, a: &[V]) -> Result<V> {
    let layout = call(h, &a[0])?.ok_or(Error::Argument(0))?;
    let title = text(a, 1)?.to_owned();
    let size = match shown(h, &a[2]) {
        Shown::Vector(lanes) if lanes.len() == 2 && lanes.iter().all(|lane| (1.0..32_768.0).contains(lane)) => [lanes[0], lanes[1]],
        _ => return Err(Error::Failed("ui.run: `size` must be (width, height), such as (900, 600)".into())),
    };
    asks(h, |desk, world, done| desk.windows.push_back(Window { world, layout, title, size, done }))
}

fn close(h: &mut Heap, a: &[V]) -> Result<V> {
    let code = int(a, 0)?;
    with(|desk| desk.closing = Some((h.world(), code)));
    Ok(V::Null)
}

fn question(h: &mut Heap, kind: Asked) -> Result<V> {
    asks(h, |desk, world, done| desk.questions.push_back(Question { world, kind, done }))
}

/// `core.ui.confirm(question, detail, yes, no, danger)`
fn confirm(h: &mut Heap, a: &[V]) -> Result<V> {
    let own = |i: usize| text(a, i).map(str::to_owned);
    let kind = Asked::Confirm { question: own(0)?, detail: own(1)?, yes: own(2)?, no: own(3)?, danger: a[4] == V::Bool(true) };
    question(h, kind)
}

/// `core.ui.open_file(title, endings)`
fn open_file(h: &mut Heap, a: &[V]) -> Result<V> {
    let kind = Asked::Open { title: text(a, 0)?.to_owned(), endings: text_list(h, &a[1])? };
    question(h, kind)
}

/// `core.ui.save_file(title, name, endings)`
fn save_file(h: &mut Heap, a: &[V]) -> Result<V> {
    let kind = Asked::Save { title: text(a, 0)?.to_owned(), name: text(a, 1)?.to_owned(), endings: text_list(h, &a[2])? };
    question(h, kind)
}

/// The compiler has the same list in `inside.txt`. Nobody but `ui.hor` and what a layout is made into can call them.
pub(crate) const GROUPS: &[Group] = &[(
    &[Capability::Ui],
    &[
        export!("ui.again"(name: "text", id: "int") -> "unit" => again),
        export!("ui.close"(code: "int") -> "unit" => close),
        export!("ui.confirm"(question: "text", detail: "text", yes: "text", no: "text", danger: "bool") -> "dynamic" => confirm),
        export!("ui.design"(name: "text", value: "dynamic") -> "unit" => design),
        export!("ui.end"() -> "unit" => ends),
        export!("ui.flag"(name: "text", value: "bool") -> "unit" => set),
        export!("ui.hold"(name: "text", value: "dynamic", change: "dynamic") -> "unit" => hold),
        export!("ui.number"(name: "text", value: "float") -> "unit" => set),
        export!("ui.on"(name: "text", call: "dynamic") -> "unit" => on),
        export!("ui.open_file"(title: "text", endings: "list") -> "dynamic" => open_file),
        export!("ui.part"(kind: "text", name: "text", id: "int", line: "int") -> "unit" => begins),
        export!("ui.run"(layout: "dynamic", title: "text", size: "dynamic") -> "dynamic" => run),
        export!("ui.save_file"(title: "text", name: "text", endings: "list") -> "dynamic" => save_file),
        export!("ui.set"(name: "text", value: "dynamic") -> "unit" => set),
    ],
)];

pub(crate) const DOCS: &[Doc] = &[];
