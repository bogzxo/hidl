//! A debugger in a game that runs. The game calls many functions a tick, and a
//! stop in one of them must leave it as it would have been without.
use hidl_compiler::{
    Module, Resolution,
    bytecode::{Profile, try_compile},
    resolve,
};
use hidl_debug::dap::Guest;
use hidl_runtime::{Coroutine, Handle, Trap, Value, Vm};
use serde_json::{Value as Json, json};
use std::sync::Arc;
use std::time::Duration;

const PATH: &str = "game.hor";
const GAME: &str = r#"var log: int = 0;
class Unit(at: int) { public:
    var x: int = at;
    var turns: int = 0;
    func move(by: int): int {
        this.x += by;
        this.turns += 1;
        this.x
    }
}
let units: list<Unit> = [Unit(1), Unit(2), Unit(3)];
func gain(n: int): int {
    var sum = 0;
    for (i in 0..4) {
        sum += i * n;
    }
    sum
}
func update(id: int): int {
    let unit = units[id];
    let by = gain(id) % 7;
    let at = unit.move(by);
    log = (log * 31 + at) % 1000003;
    at
}
func patrol(id: int): int {
    var round = 0;
    let unit = units[id];
    while (round < 500) {
        unit.move(1);
        let before = unit.x;
        await 2fr;
        log = (log * 17 + unit.x - before) % 1000003;
        round += 1;
    }
    round
}
func risky(id: int): int {
    let row: list<int> = [1, 2, 3];
    let v = row[id];
    log += v;
    v
}
func careful(id: int): int {
    let got = try risky(id) catch (error) -error.line;
    log += got;
    got
}
"#;

fn line(text: &str) -> usize {
    let at = GAME.lines().position(|l| l.contains(text));
    at.unwrap_or_else(|| panic!("no line has {text}")) + 1
}
fn sources() -> Resolution<'static> {
    resolve(&[Module {
        path: PATH,
        source: GAME,
    }])
}

/// What a tick has left to do.
#[derive(Clone, Copy, Debug)]
enum Todo {
    Update(i64),
    Start(i64),
    Risky(i64),
    Careful(i64),
    Resume(Handle<Coroutine>),
}
struct Game {
    vm: Vm,
    guest: Option<Guest>,
    left: std::collections::VecDeque<Todo>,
    /// Whether some of its calls fail.
    risky: bool,
    /// Whether some fail and take care of it.
    careful: bool,
    tick: u64,
    /// What every call gave.
    results: Vec<String>,
    said: Vec<Json>,
    seq: u64,
}
impl Game {
    fn new() -> Self {
        let modules = [Module {
            path: PATH,
            source: GAME,
        }];
        let mut vm = Vm::load(try_compile(&modules, Profile::Dev).unwrap()).unwrap();
        hidl_std::install(&mut vm, hidl_std::Capabilities::desktop()).unwrap();
        vm.compile_with(Arc::new(hidl_native::Compiler));
        assert!(vm.await_native(Duration::from_secs(60)));
        vm.initialize().unwrap();
        vm.finish_tick().unwrap();
        Self {
            vm,
            guest: None,
            left: Default::default(),
            risky: false,
            careful: false,
            tick: 0,
            results: vec![],
            said: vec![],
            seq: 0,
        }
    }
    fn swap(&mut self, symbols: bool) {
        let next = self.vm.prepare_symbols(&sources(), symbols).unwrap();
        self.vm.apply_reload(next).unwrap();
        assert!(self.vm.await_native(Duration::from_secs(60)));
    }
    fn attach(&mut self) {
        let before = self.vm.shared_program().clone();
        self.swap(true);
        self.guest = Some(Guest::new(&mut self.vm, Some(before), &[]).unwrap());
        let body = self.ask("initialize", json!({}));
        assert_eq!(body["supportsStepBack"], false);
        self.ask("attach", json!({"cwd":"/games/one"}));
        self.ask("configurationDone", json!({}));
    }
    fn detach(&mut self) {
        self.ask("disconnect", json!({}));
        let on = self.guest.as_ref().unwrap();
        assert!(on.is_over());
        if on.may_go_on() {
            self.go_on();
        }
        self.guest = None;
        self.swap(false);
    }
    fn answer(&mut self, command: &str, arguments: Json) -> Json {
        self.seq += 1;
        let request =
            json!({"type":"request","seq":self.seq,"command":command,"arguments":arguments});
        let guest = self.guest.as_mut().unwrap();
        guest.receive(&mut self.vm, &request);
        self.said.extend(guest.take_messages());
        let mine = |m: &&Json| m["type"] == "response" && m["request_seq"] == self.seq;
        self.said.iter().find(mine).expect("an answer").clone()
    }
    fn ask(&mut self, command: &str, arguments: Json) -> Json {
        let answer = self.answer(command, arguments);
        assert_eq!(answer["success"], true, "{answer}");
        answer["body"].clone()
    }
    fn breakpoints(&mut self, list: Json) {
        let body = self.ask(
            "setBreakpoints",
            json!({"source":{"path":"/games/one/game.hor"},"breakpoints":list}),
        );
        for on in body["breakpoints"].as_array().unwrap() {
            assert_eq!(on["verified"], true, "{on}");
        }
    }

    /// One tick, or as much of it as runs until a script stops.
    fn tick(&mut self) {
        assert!(self.left.is_empty() && !self.stopped());
        self.tick += 1;
        self.vm
            .advance_timers(1, Duration::from_millis(16))
            .unwrap();
        let ready: Vec<_> = self.vm.ready_timers().collect();
        self.left.extend(ready.into_iter().map(Todo::Resume));
        if self.tick == 2 {
            self.left.extend([Todo::Start(0), Todo::Start(2)]);
        }
        self.left.extend((0..3).map(Todo::Update));
        if self.risky && self.tick.is_multiple_of(5) {
            self.left.push_back(Todo::Risky(self.tick as i64 / 5 % 5));
        }
        if self.careful && self.tick.is_multiple_of(5) {
            self.left.push_back(Todo::Careful(self.tick as i64 / 5 % 5));
        }
        self.rest();
    }
    fn stopped(&self) -> bool {
        self.guest.as_ref().is_some_and(Guest::is_stopped)
    }
    fn rest(&mut self) {
        while let Some(next) = self.left.pop_front() {
            let (name, id) = match next {
                Todo::Update(id) => ("update", id),
                Todo::Start(id) => ("patrol", id),
                Todo::Risky(id) => ("risky", id),
                Todo::Careful(id) => ("careful", id),
                Todo::Resume(_) => ("", 0),
            };
            let run = |vm: &mut Vm| match next {
                Todo::Resume(h) => vm.resume(h, Value::Null),
                _ => {
                    let function = vm.program().lookup(PATH, name).unwrap();
                    vm.call(function, &[Value::Int(id)])
                }
            };
            let result = match &mut self.guest {
                Some(guest) => {
                    if let Todo::Resume(h) = next {
                        guest.resumes(&mut self.vm, h);
                    }
                    guest.call(&mut self.vm, run)
                }
                None => Some(run(&mut self.vm)),
            };
            if !self.after(result) {
                return;
            }
        }
        if let Some(guest) = &mut self.guest {
            guest.finish_tick(&mut self.vm, self.tick);
            self.said.extend(guest.take_messages());
        }
        self.vm.finish_tick().unwrap();
    }
    fn after(&mut self, result: Option<Result<Value, Trap>>) -> bool {
        if let Some(guest) = &mut self.guest {
            self.said.extend(guest.take_messages());
        }
        let Some(result) = result else {
            return false;
        };
        self.results.push(match (self.vm.fault(), result) {
            (Some(fault), Ok(_) | Err(Trap::Fault)) => {
                let text = format!("{} {}", fault.reason.code(), fault.line);
                self.vm.abandon();
                text
            }
            (None, Ok(value)) => format!("{value:?}"),
            (None, Err(Trap::Suspended(_))) => "waits".into(),
            (_, other) => panic!("{other:?}"),
        });
        true
    }
    fn go_on(&mut self) {
        let guest = self.guest.as_mut().unwrap();
        assert!(guest.may_go_on());
        let result = guest.go_on(&mut self.vm);
        if self.after(result) {
            self.rest();
        }
    }
    fn control(&mut self, command: &str) {
        self.ask(command, json!({"threadId":1}));
        self.go_on();
    }
    /// The last stop: why, and in which line.
    fn stop(&self) -> (String, usize) {
        let mut stops = self.said.iter().rev();
        let stop = stops.find(|m| m["event"] == "stopped").expect("a stop");
        let line = stop["body"]["hidl"]["line"].as_u64().unwrap() as usize;
        (stop["body"]["reason"].as_str().unwrap().into(), line)
    }
    fn value(&mut self, expression: &str) -> String {
        let depth = self.vm.frames().len();
        let body = self.ask("evaluate", json!({"expression":expression,"frameId":depth}));
        body["result"].as_str().unwrap().into()
    }
    fn state(&mut self) -> (Vec<String>, String) {
        let id = self
            .vm
            .program()
            .global_names()
            .iter()
            .find(|(_, n)| n.1 == "log");
        let log = self.vm.global(*id.unwrap().0).unwrap().clone();
        (self.results.clone(), format!("{log:?} {}", self.tick))
    }
}

/// The game without a debugger.
fn undisturbed(ticks: u64) -> (Vec<String>, String) {
    without_debugger(ticks, false)
}
fn without_debugger(ticks: u64, risky: bool) -> (Vec<String>, String) {
    let mut game = Game::new();
    game.risky = risky;
    for _ in 0..ticks {
        game.tick();
    }
    game.state()
}

#[test]
fn a_game_goes_on_where_it_stopped() {
    let mut game = Game::new();
    for _ in 0..7 {
        game.tick();
    }
    game.attach();
    game.breakpoints(json!([{"line":line("sum += i * n"),"condition":"n == 2 && i == 1"}]));
    let mut stops = 0;
    for _ in 7..40 {
        game.tick();
        while game.stopped() {
            assert_eq!(game.stop(), ("breakpoint".into(), line("sum += i * n")));
            assert_eq!(game.value("n * 10 + i"), "21");
            let trace = game.ask("stackTrace", json!({"threadId":1}));
            assert_eq!(trace["totalFrames"], 2);
            assert_eq!(trace["stackFrames"][1]["name"], "update");
            assert_eq!(
                trace["stackFrames"][0]["source"]["path"],
                "/games/one/game.hor"
            );
            stops += 1;
            // Whatever is stopped keeps answering until it goes on.
            assert!(!game.guest.as_ref().unwrap().may_go_on());
            game.control("continue");
        }
    }
    assert_eq!(stops, 33);
    game.detach();
    for _ in 40..60 {
        game.tick();
    }
    assert_eq!(game.state(), undisturbed(60));
}

/// A game that waited long enough goes on without its debugger, which may
/// still set breakpoints while the game runs.
#[test]
fn nothing_stops_before_the_client_said_where() {
    let mut game = Game::new();
    let before = game.vm.shared_program().clone();
    game.swap(true);
    game.guest = Some(Guest::new(&mut game.vm, Some(before), &[]).unwrap());
    game.ask("initialize", json!({}));
    game.ask("attach", json!({"stopOnEntry":true}));
    let at = line("let at = unit.move(by);");
    game.breakpoints(json!([{"line":at}]));
    for _ in 0..3 {
        game.tick();
        assert!(!game.stopped());
    }
    game.ask("configurationDone", json!({}));
    game.tick();
    assert_eq!(game.stop().0, "entry");
    game.control("continue");
    assert_eq!(game.stop(), ("breakpoint".into(), at));
    game.breakpoints(json!([]));
    game.control("continue");
    for _ in 4..12 {
        game.tick();
    }
    assert_eq!(game.state(), undisturbed(12));
}

#[test]
fn steps_go_through_a_call_and_end_with_it() {
    let mut game = Game::new();
    game.attach();
    game.breakpoints(json!([{"line":line("let by = gain"),"condition":"id == 1"}]));
    game.tick();
    assert_eq!(game.stop(), ("breakpoint".into(), line("let by = gain")));
    game.control("stepIn");
    assert_eq!(game.stop(), ("step".into(), line("var sum = 0")));
    game.control("next");
    assert_eq!(game.stop().1, line("for (i in 0..4)"));
    game.control("stepOut");
    assert_eq!(game.stop().1, line("let by = gain"));
    game.control("next");
    assert_eq!(game.stop().1, line("let at = unit.move"));
    game.control("next");
    assert_eq!(game.stop().1, line("log = (log * 31 + at)"));
    game.control("next");
    assert_eq!(game.stop().1, line("log = (log * 31 + at)") + 1);
    // Behind the end nothing stops any more until the breakpoint.
    game.control("next");
    assert!(!game.stopped());
    game.tick();
    assert_eq!(game.stop(), ("breakpoint".into(), line("let by = gain")));
    game.breakpoints(json!([]));
    game.control("continue");
    for _ in 2..30 {
        game.tick();
    }
    assert_eq!(game.state(), undisturbed(30));
}

#[test]
fn a_step_over_a_wait_ends_behind_it() {
    let mut game = Game::new();
    game.attach();
    game.breakpoints(json!([{"line":line("await 2fr"),"condition":"id == 2"}]));
    game.tick();
    game.tick();
    assert_eq!(game.stop(), ("breakpoint".into(), line("await 2fr")));
    game.breakpoints(json!([]));
    game.control("next");
    assert!(!game.stopped());
    game.tick();
    assert!(!game.stopped());
    game.tick();
    assert_eq!(game.stop(), ("step".into(), line("log = (log * 17")));
    assert_eq!(game.value("id"), "2");
    game.control("continue");
    for _ in 4..30 {
        game.tick();
    }
    assert_eq!(game.state(), undisturbed(30));
}

#[test]
fn what_waited_before_the_debugger_came_stops_too() {
    let mut game = Game::new();
    for _ in 0..9 {
        game.tick();
    }
    game.attach();
    game.breakpoints(json!([{"line":line("log = (log * 17")}]));
    game.tick();
    assert_eq!(game.stop(), ("breakpoint".into(), line("log = (log * 17")));
    let trace = game.ask("stackTrace", json!({"threadId":1}));
    assert_eq!(trace["stackFrames"][0]["name"], "patrol");
    let told = |m: &Json| {
        m["body"]["output"]
            .as_str()
            .is_some_and(|s| s.contains("This routine started before the debugger was attached. Its"))
    };
    assert!(game.said.iter().any(told));
    // The globals are the same in both, its own variables have no names.
    let log = game.value("log");
    assert_ne!(log, "0");
    assert_eq!(
        game.answer("evaluate", json!({"expression":"round","frameId":1}))["success"],
        false
    );
    game.control("next");
    assert_eq!(game.stop().1, line("round += 1"));
    // Breakpoints that come now are those of the program, not of this routine.
    game.breakpoints(json!([{"line":line("let at = unit.move")}]));
    game.control("continue");
    assert_eq!(
        game.stop(),
        ("breakpoint".into(), line("let at = unit.move"))
    );
    assert_eq!(game.value("by"), "0");
    game.breakpoints(json!([]));
    game.control("continue");
    for _ in 10..40 {
        game.tick();
    }
    game.detach();
    for _ in 40..45 {
        game.tick();
    }
    assert_eq!(game.state(), undisturbed(45));
}

#[test]
fn a_fault_stops_and_the_game_hears_of_it_later() {
    let mut game = Game::new();
    game.attach();
    game.risky = true;
    let mut faults = 0;
    for _ in 0..30 {
        game.tick();
        if game.stopped() {
            assert_eq!(game.stop(), ("exception".into(), line("let v = row[id]")));
            assert_eq!(game.value("id"), if faults % 2 == 0 { "3" } else { "4" });
            let info = game.ask("exceptionInfo", json!({"threadId":1}));
            assert!(info["description"].is_string(), "{info}");
            game.control(["continue", "next"][faults % 2]);
            faults += 1;
            assert!(!game.stopped());
        }
    }
    assert_eq!(faults, 2);
    assert_eq!(game.state(), without_debugger(30, true));
}

/// An error that a `try` takes stops only for a client that chose it, and the game does what it does without one.
#[test]
fn a_caught_error_stops_if_that_was_chosen() {
    let mut alone = Game::new();
    alone.careful = true;
    (0..30).for_each(|_| alone.tick());
    for caught in [false, true] {
        let mut game = Game::new();
        game.attach();
        game.careful = true;
        let filters = if caught { json!(["uncaught", "caught"]) } else { json!(["uncaught"]) };
        game.ask("setExceptionBreakpoints", json!({"filters":filters}));
        assert_eq!(game.guest.as_ref().unwrap().wants_symbols(None), caught);
        let mut stops = 0;
        for _ in 0..30 {
            game.tick();
            while game.stopped() {
                assert_eq!(game.stop(), ("exception".into(), line("let v = row[id]")));
                assert_eq!(game.value("id"), if stops % 2 == 0 { "3" } else { "4" });
                assert_eq!(game.ask("exceptionInfo", json!({"threadId":1}))["breakMode"], "always");
                game.control(["continue", "next"][stops % 2]);
                // A step ends behind the line that called, as it does when the function returns.
                if stops % 2 == 1 {
                    assert_eq!(game.stop(), ("step".into(), line("log += got;")));
                    game.control("continue");
                }
                stops += 1;
            }
        }
        assert_eq!(stops, if caught { 2 } else { 0 });
        assert_eq!(game.state(), alone.state());
    }
}

/// Who doesn't want to stop at faults has the game go on as without a debugger.
#[test]
fn a_fault_passes_a_client_that_did_not_choose_it() {
    let mut game = Game::new();
    game.attach();
    let body = game.ask("initialize", json!({}));
    let filters = body["exceptionBreakpointFilters"].as_array().unwrap().iter();
    let filters: Vec<_> = filters.map(|filter| (filter["filter"].as_str().unwrap(), filter["default"] == true)).collect();
    assert_eq!(filters, [("uncaught", true), ("caught", false)]);
    assert!(!game.guest.as_ref().unwrap().lets_faults_pass());
    game.ask("setExceptionBreakpoints", json!({"filters":[]}));
    assert!(game.guest.as_ref().unwrap().lets_faults_pass());
    game.risky = true;
    let fails = line("let v = row[id]");
    game.breakpoints(json!([{"line":fails,"condition":"id == 3"}]));
    let mut stops = 0;
    for _ in 0..30 {
        game.tick();
        while game.stopped() {
            assert_eq!(game.stop(), ("breakpoint".into(), fails));
            // One step further is the fault, and the call is over.
            game.control("next");
            stops += 1;
        }
    }
    assert!(stops > 0);
    assert_eq!(game.state(), without_debugger(30, true));
}

/// The client leaves at a line of the function that then fails. Nobody is there
/// to let it go on, so it must not stop.
#[test]
fn a_fault_after_the_client_left_ends_the_call() {
    let mut game = Game::new();
    game.risky = true;
    game.attach();
    let fails = line("let v = row[id]");
    game.breakpoints(json!([{"line":fails,"condition":"id == 3"}]));
    for _ in 0..15 {
        game.tick();
    }
    assert_eq!(game.stop(), ("breakpoint".into(), fails));
    game.detach();
    assert!(!game.stopped());
    for _ in 15..30 {
        game.tick();
    }
    assert_eq!(game.state(), without_debugger(30, true));
}

#[test]
fn another_value_repairs_a_fault() {
    let mut game = Game::new();
    game.risky = true;
    game.attach();
    for _ in 0..15 {
        game.tick();
    }
    assert_eq!(game.stop().0, "exception");
    game.ask("hidl/patch", json!({"expression":"id * 7"}));
    game.go_on();
    assert!(!game.stopped());
    assert_eq!(game.results.last().unwrap(), "Int(21)");
}

#[test]
fn a_pause_stops_at_the_next_line_that_runs() {
    let mut game = Game::new();
    game.attach();
    game.tick();
    game.ask("pause", json!({"threadId":1}));
    assert!(!game.stopped());
    game.tick();
    assert_eq!(game.stop().0, "pause");
    game.control("next");
    assert_eq!(game.stop().0, "step");
    game.control("continue");
    for _ in 2..20 {
        game.tick();
    }
    assert_eq!(game.state(), undisturbed(20));
}

#[test]
fn variables_change_and_data_is_watched() {
    let mut game = Game::new();
    game.attach();
    game.breakpoints(json!([{"line":line("log = (log * 31"),"condition":"id == 0"}]));
    game.tick();
    let scopes = game.ask("scopes", json!({"frameId":1}));
    let globals = scopes["scopes"][1]["variablesReference"].clone();
    game.ask(
        "setVariable",
        json!({"variablesReference":globals,"name":"log","value":"100"}),
    );
    let info = game.ask(
        "dataBreakpointInfo",
        json!({"variablesReference":globals,"name":"log"}),
    );
    game.ask(
        "setDataBreakpoints",
        json!({"breakpoints":[{"dataId":info["dataId"]}]}),
    );
    game.breakpoints(json!([]));
    game.control("continue");
    assert_eq!(game.stop().0, "data breakpoint");
    assert_eq!(game.value("log"), "3101");
    // It outlives the call it was made in.
    game.control("continue");
    assert_eq!(game.stop().0, "data breakpoint");
    game.control("continue");
    game.control("continue");
    assert!(!game.stopped());
    game.tick();
    assert_eq!(game.stop().0, "data breakpoint");
    game.ask("setDataBreakpoints", json!({"breakpoints":[]}));
    game.control("continue");
    game.tick();
    assert!(!game.stopped());
}

#[test]
fn what_only_a_script_alone_can_do_is_refused() {
    let mut game = Game::new();
    game.attach();
    game.breakpoints(json!([{"line":line("let by = gain")}]));
    game.tick();
    for command in [
        "stepBack",
        "reverseContinue",
        "hidl/timeline",
        "hidl/fixAndResume",
    ] {
        let answer = game.answer(command, json!({}));
        assert_eq!(answer["success"], false);
        assert!(answer["message"].as_str().unwrap().contains("running game"));
    }
    // This one only has to begin first.
    let early = game.answer("hidl/functionCosts", json!({}));
    assert!(early["message"].as_str().unwrap().contains("hidl/countCosts"), "{early}");
    // Leaving lets it go on.
    game.detach();
    assert!(game.left.is_empty());
    for _ in 1..20 {
        game.tick();
    }
    assert_eq!(game.state(), undisturbed(20));
}

#[test]
fn a_method_shows_its_object() {
    let mut game = Game::new();
    game.attach();
    game.breakpoints(json!([{"line":line("this.turns += 1;"),"condition":"this.turns == 2"}]));
    while !game.stopped() {
        game.tick();
    }
    assert_eq!(game.value("this.turns"), "2");
    assert_eq!(game.value("this.x == units[0].x"), "true");
    let frame = game.vm.frames().len();
    let scopes = game.ask("scopes", json!({"frameId":frame}));
    let locals = scopes["scopes"][0]["variablesReference"].clone();
    let shown = game.ask("variables", json!({"variablesReference":locals}));
    let shown = shown["variables"].as_array().unwrap();
    let names: Vec<_> = shown.iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["by", "this"]);
    let change = json!({"variablesReference":locals,"name":"this","value":"units[1]"});
    assert_eq!(game.answer("setVariable", change)["success"], false);
}

/// A breakpoint on a function stops where each call of it starts, whatever its
/// lines are, and leaves the breakpoints on lines alone.
#[test]
fn a_breakpoint_on_a_function_stops_where_it_starts() {
    let mut game = Game::new();
    game.attach();
    let set = json!({"breakpoints":[{"name":"gain","condition":"n > 0"},{"name":"Unit.move","hitCondition":"2"},{"name":"nothing"}]});
    let body = game.ask("setFunctionBreakpoints", set);
    let found: Vec<_> = (0..3)
        .map(|i| body["breakpoints"][i]["verified"] == true)
        .collect();
    assert_eq!(found, [true, true, false], "{body}");
    assert_eq!(
        body["breakpoints"][2]["message"],
        "Unknown function 'nothing'"
    );
    game.breakpoints(json!([]));
    let mut stops = vec![];
    game.tick();
    while game.stopped() {
        stops.push(game.stop().1);
        game.control("continue");
    }
    let (gain, movement) = (line("var sum = 0"), line("this.x += by"));
    assert_eq!(stops, [gain, movement, gain]);

    game.ask("setFunctionBreakpoints", json!({"breakpoints":[]}));
    game.tick();
    assert!(!game.stopped());
    game.detach();
    game.tick();
    assert_eq!(game.state(), undisturbed(3));
}

/// Which function costs what is asked about a stretch of a game, because one call of one tick says little.
#[test]
fn the_costs_of_many_ticks_are_counted_on_demand() {
    let mut game = Game::new();
    game.attach();
    let ticks = |game: &mut Game, n: u64| (0..n).for_each(|_| game.tick());
    ticks(&mut game, 5);
    assert_eq!(game.ask("hidl/countCosts", json!({})), json!({"on":true,"tick":5}));
    ticks(&mut game, 40);
    let costs = |game: &mut Game| {
        let body = game.ask("hidl/functionCosts", json!({}));
        let rows = body["functions"].as_array().unwrap().clone();
        assert!(rows.iter().all(|row| row["path"].as_str().unwrap().ends_with("game.hor")), "{body}");
        let of = |name: &str| rows.iter().find(|row| row["name"] == name).cloned().unwrap_or_default();
        (body["since"].clone(), of("update"), of("gain"), of("patrol"))
    };
    let (since, update, gain, patrol) = costs(&mut game);
    assert_eq!((since, &update["calls"], &gain["calls"]), (json!(5), &json!(120), &json!(120)));
    assert_eq!(update["line"], line("func update"));
    // Its loop makes `gain` the dearer one, and the two that wait began before.
    assert!(gain["steps"].as_u64() > update["steps"].as_u64(), "{gain} {update}");
    assert!(patrol["steps"].as_u64() > Some(100) && patrol["calls"] == 0, "{patrol}");

    let inner = line("sum += i * n;");
    let hits = |game: &mut Game| {
        let body = game.ask("hidl/heatmap", json!({"format":"lineHits"}));
        let files = body["lineHits"].as_object().unwrap().clone();
        files.values().next().map(|lines| lines[inner.to_string()].clone())
    };
    assert_eq!(hits(&mut game), Some(json!(480)));
    let rows = game.ask("hidl/heatmap", json!({}));
    let at = rows["columns"].as_array().unwrap().iter().position(|c| c == "steps").unwrap();
    let rows = rows["files"].as_object().unwrap().values().next().unwrap().as_array().unwrap().clone();
    let steps = |of: &Json| of[at].as_u64().unwrap();
    let dearest = rows.iter().max_by_key(|row| steps(row)).unwrap();
    assert!(dearest[0] == inner || dearest[0] == line("for (i in 0..4)"), "{dearest}");
    let nobody = game.ask("hidl/functionCosts", json!({"path":"/games/one/other.hor"}));
    assert_eq!(nobody["functions"], json!([]));

    // A game that goes back in time gets another machine with the same program. That keeps the numbers.
    let kept = game.vm.checkpoint().unwrap();
    game.vm.restore(&kept).unwrap();
    let mut guest = game.guest.take().unwrap();
    guest.relink(&mut game.vm, None);
    game.guest = Some(guest);
    let (since, update, ..) = costs(&mut game);
    assert_eq!((since, &update["calls"]), (json!(5), &json!(120)));

    // Another program has other functions, so it begins again there and goes on.
    let before = game.vm.shared_program().clone();
    game.swap(true);
    let mut guest = game.guest.take().unwrap();
    guest.relink(&mut game.vm, Some(before));
    game.guest = Some(guest);
    ticks(&mut game, 3);
    let (since, update, ..) = costs(&mut game);
    assert_eq!((since, &update["calls"]), (json!(45), &json!(9)));

    // Asked once more it begins from there, and with `false` it ends.
    game.ask("hidl/countCosts", json!({"on":true}));
    assert_eq!(hits(&mut game), None);
    ticks(&mut game, 1);
    assert_eq!(hits(&mut game), Some(json!(12)));
    game.ask("hidl/countCosts", json!({"on":false}));
    assert!(!game.vm.counters_enabled() && !game.guest.as_ref().unwrap().is_counting());
    assert_eq!(game.answer("hidl/heatmap", json!({}))["success"], false);

    // Somebody else's counting goes on when the client leaves, and its own doesn't.
    game.ask("hidl/countCosts", json!({}));
    game.detach();
    assert!(!game.vm.counters_enabled());
    game.attach();
    game.vm.enable_counters();
    game.ask("hidl/countCosts", json!({}));
    game.detach();
    assert!(game.vm.counters_enabled());
    ticks(&mut game, 1);
    assert_eq!(game.state(), undisturbed(50));
}
