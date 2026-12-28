//! What stands behind `ws.connect` and `WebSocket`.
//!
//! The class and its functions are written in HIDL, in `ws.hor` of the compiler, and call the functions here with the number
//! of a connection. [`links`](crate::links) does the work on a thread of its own. What came from it waits in a mailbox and
//! gets to the scripts in [`deliver`], at the start of a round. So a message is never there in the middle of a tick.
//!
//! A script waits for a token. [`deliver`] gives it what came, and forgets the tokens of those who don't wait any more.
//!
//! What the scripts [know](Known) of a connection and its [line] to the network are two things. When a game goes back in time, the
//! first goes back with it, and each tick that is played again gets from the [past](World::past) what came in it the first time. The
//! line stays, and what comes meanwhile waits. Whoever goes on from an earlier tick may find that it leads nowhere any more, see
//! [`World::go_on`].
use crate::links::{Address, Caps, Data, End, How, Link, Load, News, Office, size};
use crate::support::*;
use hidl_runtime::vm::{Reach, Waiter};
#[cfg(feature = "server")]
use hidl_runtime::TaskId;
use hidl_runtime::{Closure, Coroutine, Handle, Object, Trap, Vm};
use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How many messages the scripts get in one round. What came beyond that is there in the next one, so that somebody who sends
/// faster than a script reads doesn't stop everything else.
const ROUND: usize = 1024;
/// How long a program that ends waits until all have heard its goodbye.
const FAREWELL: Duration = Duration::from_secs(2);
/// How much memory the past of a machine may take. A tick whose messages are forgotten isn't what it was when it is played again,
/// which the engine sees and says.
const PAST: usize = 64 << 20;
/// What an entry of the past takes beside its text.
const ENTRY: usize = 64;

/// A message that the script hasn't got yet. Only the first one counts for the network, and no copy of it.
struct Letter {
    data: Data,
    _load: Option<Load>,
}

impl Clone for Letter {
    fn clone(&self) -> Self {
        Self { data: self.data.clone(), _load: None }
    }
}

/// What the scripts know of a connection.
#[derive(Clone)]
struct Connection {
    address: Rc<str>,
    end: Option<End>,
    came: VecDeque<Letter>,
    /// Who waits until the connection is there.
    opens: Option<Handle<Coroutine>>,
    /// Who waits for a message, in the order in which they asked.
    asks: VecDeque<Handle<Coroutine>>,
    /// The `WebSocket` of the script. If nobody holds that, nobody needs the connection either.
    held: Option<Handle<Object>>,
}

/// A moment, as a tick and which of its rounds it is.
type Moment = (u64, u32);

/// What the scripts of a machine know of all their connections. It goes back in time with them.
#[derive(Clone, Default)]
struct Known {
    /// The last round that has begun.
    at: Moment,
    /// How many connections there were up to now. Each has the next number.
    made: i64,
    all: BTreeMap<i64, Connection>,
    /// The connections with something new, in the order in which it came.
    news: VecDeque<i64>,
    /// Those whose script is paused. They are looked at again in the next round.
    later: Vec<i64>,
    /// How many messages the scripts got in this round.
    given: usize,
    /// How often the scripts did something that the other side notices.
    effects: u64,
    /// How many of the [`World::forks`] there were.
    forks: usize,
}

/// The way to the other side of a connection.
struct Line {
    /// Its number for the network. No other one ever has it, also not one that takes the place of this one after going back.
    number: i64,
    link: Link,
    caps: Caps,
    /// The server it came to, if the program didn't open it itself.
    #[cfg_attr(not(feature = "server"), expect(dead_code))]
    server: Option<i64>,
}

/// What came in a round, to come once more when that is played again.
struct Past {
    at: Moment,
    id: i64,
    news: News,
}

/// Everything that belongs to one machine. There may be several on this thread.
#[derive(Default)]
struct World {
    known: Known,
    /// `greet` of `ws.hor`, which a variable there holds.
    greeter: Option<Handle<Closure>>,
    /// By the number of the connection. One that is over has none.
    lines: BTreeMap<i64, Line>,
    /// What came for the scripts and waits for the next round, or until they are back where they were.
    waiting: VecDeque<(i64, News)>,
    /// Whether somebody may want to go back. Nothing is noted for a machine that can't.
    is_kept: bool,
    past: VecDeque<Past>,
    /// What `past` takes.
    bytes: usize,
    /// How much of `past` the scripts know. All of it, unless they are back.
    heard: usize,
    /// Whether the scripts were further than they are now.
    is_back: bool,
    /// Whether they came back to a moment that no longer belongs to the past, because the game went on from one before it.
    is_elsewhere: bool,
    /// From where the scripts went on after they were further.
    forks: Vec<Moment>,
    /// How far they have been, and how much the other sides have noticed by then.
    present: Moment,
    effects: u64,
}

#[derive(Default)]
struct Links {
    office: Office,
    worlds: BTreeMap<u32, World>,
    /// Which connection a line belongs to, by the number that the network has for it.
    lines: BTreeMap<i64, (u32, i64)>,
    /// What clients said whose handler hasn't begun yet, by the number that the network has for them.
    early: BTreeMap<i64, Vec<News>>,
    /// Whether the next round has something to hand out although nothing new comes, so that nobody rests before it. A handler
    /// that has just begun finds what its client said before, or this round has given all that a round may give.
    is_due: bool,
}

thread_local! {
    static LINKS: RefCell<Links> = RefCell::default();
}

fn with<R>(work: impl FnOnce(&mut Links) -> R) -> R {
    LINKS.with(|links| work(&mut links.borrow_mut()))
}

/// What a script gets that waited.
enum Given {
    Opened(i64),
    Refused(String),
    Message(Data),
    Over,
}

impl Connection {
    fn new(address: String, opens: Option<Handle<Coroutine>>) -> Self {
        let (came, asks) = Default::default();
        Self { address: address.into(), end: None, came, opens, asks, held: None }
    }
    /// Ends it. What already came is still there for the script.
    fn over(&mut self, end: End) {
        if self.end.is_none() {
            self.end = Some(end);
        }
    }
}

impl Known {
    fn add(&mut self, connection: Connection) -> i64 {
        self.made += 1;
        self.all.insert(self.made, connection);
        self.made
    }

    fn begin(&mut self, tick: u64) {
        self.at = if self.at.0 == tick { (tick, self.at.1 + 1) } else { (tick, 0) };
        self.given = 0;
        self.news.extend(self.later.drain(..));
    }

    fn hear(&mut self, id: i64, news: News) {
        let Some(connection) = self.all.get_mut(&id) else { return };
        match news {
            News::Open => {}
            News::Refused(why) => connection.over(End::lost(why)),
            News::Message(data, _load) => connection.came.push_back(Letter { data, _load }),
            News::End(end) => connection.over(end),
            #[cfg(feature = "server")]
            News::Asked(_) => return,
        }
        self.news.push_back(id);
    }

    /// Lets go of the connections that nobody holds any more.
    fn forget(&mut self, vm: &Vm) {
        self.all.retain(|_, connection| match connection.held {
            Some(held) => vm.heap().object(held).is_ok(),
            // It opens. Then somebody waits for it, or it isn't wanted any more.
            None => connection.opens.is_none_or(|token| vm.waiter_of(token) != Waiter::Gone),
        });
    }

    /// Whether this round is full and the next one goes on with the rest.
    fn has_more(&self) -> bool {
        self.given >= ROUND && !self.news.is_empty()
    }

    /// The next one who gets something, and what it is.
    fn next(&mut self, vm: &Vm) -> Option<(Handle<Coroutine>, Given)> {
        while self.given < ROUND {
            let id = self.news.pop_front()?;
            let Some(connection) = self.all.get_mut(&id) else { continue };
            if let Some(token) = connection.opens {
                match vm.waiter_of(token) {
                    Waiter::Paused => self.later.push(id),
                    Waiter::Gone => drop(self.all.remove(&id)),
                    Waiter::There(waiter) => {
                        connection.opens = None;
                        let given = match &connection.end {
                            // It may have ended right after its beginning. Then the script hears of that from its state.
                            Some(End { how: How::Lost, code: None, reason }) if connection.came.is_empty() => Given::Refused(reason.clone()),
                            _ => Given::Opened(id),
                        };
                        if matches!(given, Given::Refused(_)) {
                            self.all.remove(&id);
                        }
                        return Some((waiter, given));
                    }
                }
                continue;
            }
            while let Some(&token) = connection.asks.front() {
                if connection.came.is_empty() && connection.end.is_none() {
                    break;
                }
                match vm.waiter_of(token) {
                    Waiter::Gone => _ = connection.asks.pop_front(),
                    Waiter::Paused => {
                        self.later.push(id);
                        break;
                    }
                    Waiter::There(waiter) => {
                        connection.asks.pop_front();
                        let given = connection.came.pop_front().map_or(Given::Over, |letter| Given::Message(letter.data));
                        self.given += 1;
                        // Another one may wait for the message behind it.
                        self.news.push_front(id);
                        return Some((waiter, given));
                    }
                }
            }
        }
        None
    }
}

impl World {
    /// Keeps what came for a connection until the next round.
    fn arrive(&mut self, id: i64, news: News) {
        if matches!(news, News::End(_) | News::Refused(_)) {
            self.lines.remove(&id);
        }
        self.waiting.push_back((id, news));
    }

    /// Gives the scripts what came since the last round, or what came in this one the first time.
    fn begin(&mut self, vm: &Vm) {
        let is_live = vm.heap().how_far() == Reach::Outside;
        self.known.begin(vm.current_tick());
        let at = self.known.at;
        if !is_live {
            while let Some(past) = self.past.get(self.heard).filter(|past| past.at <= at) {
                if let Some(news) = past.news.again() {
                    self.known.hear(past.id, news);
                }
                self.heard += 1;
            }
            if self.is_back && !self.is_elsewhere && at >= self.present {
                self.is_back = false;
                self.known.forks = self.forks.len();
            }
        } else {
            self.go_on();
            for (id, news) in std::mem::take(&mut self.waiting) {
                self.note(at, id, &news);
                self.known.hear(id, news);
            }
            self.present = at;
        }
        self.known.forget(vm);
        if !self.is_back {
            self.lines.retain(|id, _| self.known.all.contains_key(id));
        }
    }

    fn note(&mut self, at: Moment, id: i64, news: &News) {
        let Some(news) = news.again().filter(|_| self.is_kept) else { return };
        self.bytes += weight(&news);
        self.past.push_back(Past { at, id, news });
        while self.bytes > PAST
            && let Some(oldest) = self.past.pop_front()
        {
            self.bytes -= weight(&oldest.news);
        }
        self.heard = self.past.len();
    }

    /// The scripts go on from here, and maybe they were further before. If nobody outside has noticed anything of that, what
    /// came since then comes again. Otherwise no connection is worth anything, as the other side can't go back too.
    fn go_on(&mut self) {
        if !std::mem::take(&mut self.is_back) {
            return;
        }
        self.forks.push(self.known.at);
        self.known.forks = self.forks.len();
        let undone: Vec<_> = self.past.drain(self.heard..).collect();
        self.bytes = self.past.iter().map(|past| weight(&past.news)).sum();
        if !std::mem::take(&mut self.is_elsewhere) && self.effects == self.known.effects {
            for past in undone.into_iter().rev() {
                self.waiting.push_front((past.id, past.news));
            }
            return;
        }
        self.effects = self.known.effects;
        for (_, line) in std::mem::take(&mut self.lines) {
            line.link.goodbye(1001, "the game went back in time");
        }
        let there = self.known.all.iter().filter(|(_, connection)| connection.end.is_none());
        let lost = || News::End(End::lost("The game went back in time and goes on from there, which the other side can't do"));
        self.waiting = there.map(|(&id, _)| (id, lost())).collect();
    }

    /// Says that a script does something that the other side notices. Gives whether that has to get there.
    fn acts(&mut self, reach: Reach) -> bool {
        if reach == Reach::Outside {
            self.go_on();
        }
        self.known.effects += 1;
        let is_live = reach == Reach::Outside;
        if is_live {
            self.effects = self.known.effects;
        }
        is_live
    }

    /// Ends a connection from this side at once. The script hears of it as of everything else, at the start of the next round.
    fn cut(&mut self, id: i64, why: String) {
        if let Some(line) = self.lines.remove(&id) {
            line.link.cut();
            self.waiting.push_back((id, News::End(End::failed(1008, why))));
        }
    }
}

fn weight(news: &News) -> usize {
    ENTRY + match news {
        News::Message(data, _) => data.len(),
        _ => 0,
    }
}

impl Links {
    /// Puts what came to the machines it is for.
    fn sort(&mut self) {
        for (number, news) in self.office.mailbox.take() {
            #[cfg(feature = "server")]
            let news = match news {
                News::Asked(asked) => {
                    if let crate::server::Wanted::Socket(socket) = &asked.wants {
                        self.early.insert(socket.id, Vec::new());
                    }
                    crate::http_server::arrive(number, *asked);
                    continue;
                }
                news => match self.early.get_mut(&number) {
                    Some(early) => {
                        early.push(news);
                        continue;
                    }
                    None => news,
                },
            };
            if let Some((world, id)) = self.lines.get(&number)
                && let Some(world) = self.worlds.get_mut(world)
                && world.lines.get(id).is_some_and(|line| line.number == number)
            {
                world.arrive(*id, news);
            }
        }
        // Whoever has no server any more needs no handler.
        #[cfg(feature = "server")]
        self.early.retain(|&number, _| crate::http_server::is_asked_by(number));
        let worlds = &self.worlds;
        let is_there = |number: &i64, (world, id): &(u32, i64)| {
            let line = worlds.get(world).and_then(|world| world.lines.get(id));
            line.is_some_and(|line| line.number == *number)
        };
        self.lines.retain(|number, of| is_there(number, of));
    }

    fn connect(&mut self, world: u32, id: i64, line: Line) {
        let early = self.early.remove(&line.number);
        self.lines.insert(line.number, (world, id));
        let world = self.worlds.entry(world).or_default();
        world.lines.insert(id, line);
        for news in early.into_iter().flatten() {
            world.arrive(id, news);
            self.is_due = true;
        }
    }
}

/// Goes on with the scripts that wait for something that came. `begins` says that a round begins, see
/// [`Outside`](hidl_runtime::vm::Outside).
pub(crate) fn deliver(vm: &mut Vm, begins: bool) -> std::result::Result<bool, Trap> {
    let world = vm.heap().world();
    if begins {
        with(|links| {
            links.sort();
            if let Some(world) = links.worlds.get_mut(&world) {
                world.begin(vm);
            }
        });
    }
    let mut any = false;
    while let Some((waiter, given)) = with(|links| links.worlds.get_mut(&world)?.known.next(vm)) {
        any = true;
        let given = match given {
            Given::Opened(id) => Ok(V::Int(id)),
            Given::Refused(why) => Err(format!("ws.connect: {why}")),
            Given::Message(data) => message(vm.heap_mut(), data).map_err(|why| format!("WebSocket.receive: {why:?}")),
            Given::Over => Ok(V::Null),
        };
        vm.give(waiter, given)?;
    }
    with(|links| links.is_due |= links.worlds.get(&world).is_some_and(|world| world.known.has_more()));
    Ok(any)
}

/// Whether the machine has a connection, or one that opens.
pub(crate) fn has_some(vm: &Vm) -> bool {
    with(|links| links.worlds.get(&vm.heap().world()).is_some_and(|world| !world.known.all.is_empty()))
}

/// What the scripts of this machine know now, for a checkpoint of it.
pub(crate) fn keep(vm: &Vm) -> Rc<dyn Any> {
    with(|links| {
        let world = links.worlds.entry(vm.heap().world()).or_default();
        world.is_kept = true;
        Rc::new(world.known.clone())
    })
}

/// The machine is back where [`keep`] gave `kept`.
pub(crate) fn back(vm: &mut Vm, kept: &dyn Any) {
    let Some(kept) = kept.downcast_ref::<Known>() else { return };
    with(|links| {
        let world = links.worlds.entry(vm.heap().world()).or_default();
        world.known = kept.clone();
        world.heard = world.past.partition_point(|past| past.at <= kept.at);
        world.is_elsewhere = world.forks.iter().skip(kept.forks).any(|&fork| kept.at > fork);
        world.is_back = world.is_elsewhere || kept.at < world.present || kept.effects != world.effects;
    });
}

/// Ends the connections of a machine when it is dropped.
pub(crate) fn guard(vm: &Vm) -> Rc<dyn Any> {
    struct Guard(u32);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = LINKS.try_with(|links| links.try_borrow_mut().map(|mut links| links.worlds.remove(&self.0)));
        }
    }
    Rc::new(Guard(vm.heap().world()))
}

/// Waits until something comes from the network, but no longer than this.
pub(crate) fn rest(at_most: Duration) {
    /// By so much Windows may be late when a thread waits for a bell. It is exact when it only sleeps.
    const LATE: Duration = Duration::from_millis(16);
    const NAP: Duration = Duration::from_micros(200);
    let (mailbox, is_due) = with(|links| (links.office.mailbox.clone(), std::mem::take(&mut links.is_due)));
    if is_due {
        return;
    }
    let until = Instant::now() + at_most;
    if at_most > LATE && mailbox.wait(at_most - LATE) {
        return;
    }
    while !mailbox.has_some() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left.min(NAP));
    }
}

/// Says goodbye on all connections of this thread, for a program that ends. What was sent before still goes out.
pub(crate) fn leave() {
    with(|links| links.worlds.clear());
    settle();
}

/// Waits until all that was said on this thread is out.
pub(crate) fn settle() {
    with(|links| links.office.clone()).settle(FAREWELL);
}

/// Looks at what came, without going on with any script.
#[cfg(feature = "server")]
pub(crate) fn sort() {
    with(Links::sort);
}

#[cfg(feature = "server")]
pub(crate) fn office() -> Office {
    with(|links| links.office.clone())
}

/// Says goodbye to those who came to this server.
#[cfg(feature = "server")]
pub(crate) fn close_server(server: i64) {
    const WHY: &str = "the server closed";
    with(|links| {
        for world in links.worlds.values_mut() {
            for (id, line) in world.lines.extract_if(.., |_, line| line.server == Some(server)) {
                line.link.goodbye(1001, WHY);
                if let Some(connection) = world.known.all.get_mut(&id) {
                    connection.over(End::closed(1001, WHY));
                    world.known.news.push_back(id);
                }
            }
        }
    });
}

/// Starts the handler of a route with a web socket. Its class is written in HIDL, and so is what stands around the handler.
#[cfg(feature = "server")]
pub(crate) fn greet(
    vm: &mut Vm,
    server: i64,
    socket: crate::server::Socket,
    handler: Handle<Closure>,
    request: V,
    name: &str,
) -> std::result::Result<TaskId, String> {
    let greeter = with(|links| links.worlds.get(&vm.heap().world())?.greeter);
    let greeter = greeter.ok_or("this program has no web sockets")?;
    let crate::server::Socket { id: number, link, caps, address, .. } = socket;
    let of = vm.heap().world();
    let id = with(|links| {
        let id = links.worlds.entry(of).or_default().known.add(Connection::new(address, None));
        links.connect(of, id, Line { number, link, caps, server: Some(server) });
        id
    });
    let started = vm.start(name, greeter, &[V::Closure(handler), V::Int(id), request]);
    if started.is_err() {
        with(|links| {
            let world = links.worlds.entry(of).or_default();
            world.known.all.remove(&id);
            world.lines.remove(&id);
        });
    }
    started
}

/// `ws.hor` calls this at its start with the function that greets the clients of a server, and holds what it gives. A root
/// here would keep the machine from being taken back to an earlier moment.
fn greets(h: &mut Heap, a: &[V]) -> Result<V> {
    let V::Closure(greeter) = &a[0] else { return Err(Error::Argument(0)) };
    with(|links| links.worlds.entry(h.world()).or_default().greeter = Some(*greeter));
    Ok(a[0].clone())
}

/// `WebSocketMessage` with its parts.
fn message(h: &mut Heap, data: Data) -> Result<V> {
    let (bytes, is_binary) = match &data {
        Data::Text(text) => (text.as_bytes(), false),
        Data::Bytes(bytes) => (&bytes[..], true),
    };
    let text = match &data {
        Data::Text(text) => string(&text[..])?,
        Data::Bytes(bytes) => string(String::from_utf8_lossy(bytes))?,
    };
    let bytes = buffer(h, bytes.to_vec())?;
    let made = object_of(h, vec![("text", text), ("bytes", bytes), ("is_binary", V::Bool(is_binary))])?;
    bind_method(h, &made, "json", "core.http.response_json")?;
    Ok(made)
}

fn open(h: &mut Heap, a: &[V]) -> Result<V> {
    const CTX: &str = "ws.connect";
    arity(a, 1, 2)?;
    let headers = match a.get(1) {
        Some(value) if *value != V::Null => text_pairs(h, value)?,
        _ => Vec::new(),
    };
    let address = Address::read(text(a, 0)?, headers).map_err(|why| fail(CTX, why))?;
    let (of, reach) = (h.world(), h.how_far());
    let token = h.alloc_token()?;
    if reach == Reach::Nowhere {
        // Nobody will ever answer that, and whoever only looks at another machine doesn't wait for it.
        return Ok(V::Coroutine(token));
    }
    with(|links| {
        let world = links.worlds.entry(of).or_default();
        let is_live = world.acts(reach);
        let id = world.known.add(Connection::new(address.shown.clone(), Some(token)));
        if !is_live {
            return;
        }
        let (number, caps) = (next_id(), Caps::default());
        match links.office.call(number, caps, address) {
            Ok(link) => links.connect(of, id, Line { number, link, caps, server: None }),
            Err(why) => world.waiting.push_back((id, News::Refused(why))),
        }
    });
    Ok(V::Coroutine(token))
}

/// Looks at what the scripts of this machine know of a connection.
fn of<R>(h: &Heap, id: i64, look: impl FnOnce(&mut Connection) -> R) -> Option<R> {
    with(|links| links.worlds.get_mut(&h.world())?.known.all.get_mut(&id).map(look))
}

fn address(h: &mut Heap, a: &[V]) -> Result<V> {
    let address = of(h, int(a, 0)?, |connection| connection.address.clone());
    string(address.as_deref().unwrap_or_default().to_owned())
}

fn hold(h: &mut Heap, a: &[V]) -> Result<V> {
    let (id, V::Object(held)) = (int(a, 0)?, &a[1]) else { return Err(Error::Argument(1)) };
    if h.how_far() != Reach::Nowhere {
        of(h, id, |connection| connection.held = Some(*held));
    }
    Ok(V::Null)
}

/// What the connection with this number ended with, `None` while it is there.
fn end_of(h: &Heap, id: i64) -> Option<End> {
    of(h, id, |connection| connection.end.clone()).unwrap_or_else(|| Some(End::closed(1000, "")))
}

fn state(h: &mut Heap, a: &[V]) -> Result<V> {
    Ok(V::Int(match end_of(h, int(a, 0)?).map(|end| end.how) {
        None => 0,
        Some(How::Closed) => 1,
        Some(How::Lost) => 2,
        Some(How::Failed) => 3,
    }))
}

fn reason(h: &mut Heap, a: &[V]) -> Result<V> {
    string(end_of(h, int(a, 0)?).map(|end| end.reason).unwrap_or_default())
}

fn code(h: &mut Heap, a: &[V]) -> Result<V> {
    Ok(end_of(h, int(a, 0)?).and_then(|end| end.code).map_or(V::Null, |code| V::Int(i64::from(code))))
}

fn send(h: &mut Heap, a: &[V]) -> Result<V> {
    let id = int(a, 0)?;
    // Nothing is made into JSON for a connection that is over.
    if end_of(h, id).is_some() {
        return Ok(V::Bool(false));
    }
    let data = match &a[1] {
        V::Text(text) => Data::Text(text.as_str().into()),
        V::Buffer(_) => Data::Bytes(bytes(h, a, 1)?.into()),
        value => Data::Text(crate::json::to_json(h, value, false)?.into()),
    };
    let (world, reach) = (h.world(), h.how_far());
    if reach != Reach::Nowhere {
        with(|links| links.send(world, id, data, reach));
    }
    Ok(V::Bool(true))
}

impl Links {
    /// Sends it if the line is still there. If it isn't, the script hears of that at the start of the next round.
    fn send(&mut self, of: u32, id: i64, data: Data, reach: Reach) {
        let Some(world) = self.worlds.get_mut(&of) else { return };
        if !world.acts(reach) {
            return;
        }
        let Some(line) = world.lines.get(&id) else { return };
        line.link.send(data);
        let Caps { each, all, .. } = line.caps;
        if line.link.waiting() > each {
            world.cut(id, format!("The other side reads too slowly, {} waited for it", size(each)));
        } else if self.office.waiting() > all {
            // The slowest one goes, so that it takes nothing from the others.
            let lines = self.worlds.iter().flat_map(|(&of, world)| world.lines.iter().map(move |(&id, line)| (line.link.waiting(), of, id)));
            if let Some((_, of, slowest)) = lines.max()
                && let Some(world) = self.worlds.get_mut(&of)
            {
                world.cut(slowest, format!("The other side reads too slowly, and {} waited at all connections", size(all)));
            }
        }
    }
}

fn next(h: &mut Heap, a: &[V]) -> Result<V> {
    let id = int(a, 0)?;
    enum Has {
        Now(Data),
        Nothing,
        Later { news: bool },
    }
    if h.how_far() == Reach::Nowhere {
        return Ok(V::Coroutine(h.alloc_token()?));
    }
    let world = h.world();
    let has = with(|links| {
        let Some(known) = links.worlds.get_mut(&world).map(|world| &mut world.known) else { return Has::Nothing };
        let Some(connection) = known.all.get_mut(&id) else { return Has::Nothing };
        if known.given >= ROUND {
            return Has::Later { news: true };
        }
        // Somebody else may have asked before.
        match connection.asks.is_empty().then(|| connection.came.pop_front()).flatten() {
            Some(letter) => {
                known.given += 1;
                Has::Now(letter.data)
            }
            None if connection.end.is_some() && connection.came.is_empty() => Has::Nothing,
            None => Has::Later { news: false },
        }
    });
    match has {
        Has::Now(data) => message(h, data),
        Has::Nothing => Ok(V::Null),
        Has::Later { news } => {
            let token = h.alloc_token()?;
            with(|links| {
                let Some(known) = links.worlds.get_mut(&world).map(|world| &mut world.known) else { return };
                if let Some(connection) = known.all.get_mut(&id) {
                    connection.asks.push_back(token);
                }
                if news {
                    known.later.push(id);
                    links.is_due = true;
                }
            });
            Ok(V::Coroutine(token))
        }
    }
}

fn close(h: &mut Heap, a: &[V]) -> Result<V> {
    let (id, code, reason) = (int(a, 0)?, int(a, 1)?, text(a, 2)?);
    // 1011 says that a route of a server failed.
    let Some(code) = u16::try_from(code).ok().filter(|code| matches!(code, 1000 | 1011 | 3000..=4999)) else {
        return Err(fail("WebSocket.close", format!("{code} is no number for a goodbye. Take 1000, or one of your own from 3000 to 4999")));
    };
    let reach = h.how_far();
    if reach == Reach::Nowhere || end_of(h, id).is_some() {
        return Ok(V::Null);
    }
    with(|links| {
        let Some(world) = links.worlds.get_mut(&h.world()) else { return };
        if world.acts(reach)
            && let Some(line) = world.lines.remove(&id)
        {
            line.link.goodbye(code, reason);
        }
        if let Some(connection) = world.known.all.get_mut(&id) {
            connection.over(End::closed(code, crate::links::short(reason)));
            // Whoever says goodbye doesn't want to hear any more.
            connection.came.clear();
            world.known.news.push_back(id);
        }
    });
    Ok(V::Null)
}

/// The compiler has the same list in `inside.txt`. Nobody but `ws.hor` can call them.
const FUNCTIONS: &[Export] = &[
    export!("ws.address"(id: "int") -> "text" => address),
    export!("ws.close"(id: "int", code: "int", reason: "text") -> "unit" => close),
    export!("ws.code"(id: "int") -> "int?" => code),
    export!("ws.greets"(greeter: "dynamic") -> "dynamic" => greets),
    export!("ws.hold"(id: "int", socket: "dynamic") -> "unit" => hold),
    export!("ws.next"(id: "int") -> "dynamic" => next),
    export!("ws.open"(url: "text", headers: "map?") -> "dynamic" => open),
    export!("ws.reason"(id: "int") -> "text" => reason),
    export!("ws.send"(id: "int", value: "dynamic") -> "bool" => send),
    export!("ws.state"(id: "int") -> "int" => state),
];

/// What a message has in common with the answer of a server.
const JSON: &[Export] = &[export!("http.response_json"(response: "dynamic") -> "dynamic" => json)];

/// Reads what stands in a response, a request of a server or a message as JSON.
fn json(h: &mut Heap, a: &[V]) -> Result<V> {
    let (body, context) = match (field(h, &a[0], "body")?, field(h, &a[0], "text")?) {
        (Some(V::Text(body)), _) => (body.clone(), "http.response_json"),
        (_, Some(V::Text(text))) => (text.clone(), "WebSocketMessage.json"),
        _ => return Err(fail("http.response_json", "the body is not text")),
    };
    if body.as_str().is_empty()
        && let Some(V::Buffer(data)) = field(h, &a[0], "bytes")?
        && !h.buffer(*data)?.bytes.is_empty()
    {
        return Err(fail(context, "the body is longer than a text may be"));
    }
    crate::json::from_json(h, context, body.as_str())
}

pub(crate) const GROUPS: &[Group] = &[(&[Capability::Net], JSON), (&[Capability::Net], FUNCTIONS)];
pub(crate) const DOCS: &[Doc] = &[("http.response_json", "Parse the body of a response, a request or a message as JSON; the same as its json() method.")];
