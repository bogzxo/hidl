//! Headless test client. Run in the generated scratch root with the
//! baseline log, bridge binary and original game content already present.
use fighter2d_v1::{Dummy, PATH};
use hidl_debug::dap::{Pump, State};
use serde_json::{Value as J, json};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs,
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::sync_channel,
    time::Duration,
};
pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn frames(bytes: &[u8]) -> Result<Vec<J>> {
    let mut s = std::str::from_utf8(bytes)?;
    let mut messages = vec![];
    while !s.is_empty() {
        let (header, rest) = s.split_once("\r\n\r\n").ok_or("bad header")?;
        let n: usize = header
            .strip_prefix("Content-Length: ")
            .ok_or("missing length")?
            .parse()?;
        let row: J = serde_json::from_str(rest.get(..n).ok_or("bad length")?)?;
        if row["command"] != "source" {
            println!("dap {row}");
        }
        messages.push(row);
        s = &rest[n..];
    }
    Ok(messages)
}
#[derive(Default)]
struct Client {
    seq: u64,
    hits: u32,
}
impl Client {
    fn request(&mut self, pump: &mut Pump, command: &str, args: J) -> Result<J> {
        self.seq += 1;
        let body =
            json!({"seq":self.seq,"type":"request","command":command,"arguments":args}).to_string();
        println!("dap {body}");
        let bytes =
            pump.receive(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())?;
        let mut rows = frames(&bytes)?;
        let response = rows.first_mut().ok_or("no response")?;
        if response["success"] != true || response["request_seq"] != self.seq {
            return Err("request rejected".into());
        }
        Ok(response["body"].take())
    }
    fn setup(&mut self, p: &mut Pump) -> Result<()> {
        self.request(p, "initialize", json!({"adapterID":"hidl"}))?;
        self.request(p, "attach", json!({}))?;
        let b=self.request(p,"setBreakpoints",json!({"source":{"path":PATH},"breakpoints":[{"line":74,"condition":"view.tick == 2 && view.in_control"}]}))?;
        assert_eq!(b["breakpoints"][0]["verified"], true);
        self.request(p, "configurationDone", json!({}))?;
        Ok(())
    }
    fn tick(&mut self, game: &mut Dummy, view: &J) -> Result<Vec<String>> {
        game.begin(view)?;
        let p = &mut game.debugger;
        let mut stepped = false;
        for _ in 0..2048 {
            let rows = frames(&p.poll(128)?)?;
            match p.state() {
                State::Running => continue,
                State::Returned => return game.finish(),
                State::Stopped => {
                    let stop = rows
                        .iter()
                        .find(|r| r["event"] == "stopped")
                        .ok_or("missing stopped")?;
                    assert_eq!(view["tick"], 2);
                    let trace = self.request(p, "stackTrace", json!({"threadId":1}))?;
                    let frame = &trace["stackFrames"][0];
                    assert_eq!(frame["source"]["path"], PATH);
                    let id = &frame["id"];
                    if stepped {
                        assert_eq!(stop["body"]["reason"], "step");
                        assert_eq!(frame["line"], 76);
                        self.request(p, "continue", json!({"threadId":1}))?;
                    } else {
                        self.hits += 1;
                        assert_eq!(stop["body"]["reason"], "breakpoint");
                        assert_eq!(frame["line"], 74);
                        let src = self.request(
                            p,
                            "source",
                            json!({"sourceReference":frame["source"]["sourceReference"]}),
                        )?;
                        assert_eq!(src["content"], game.source);
                        println!("source_sha256 {:x}", Sha256::digest(game.source.as_bytes()));
                        let scopes = self.request(p, "scopes", json!({"frameId":id}))?;
                        let vars = self.request(
                            p,
                            "variables",
                            json!({"variablesReference":scopes["scopes"][0]["variablesReference"]}),
                        )?;
                        let locals = vars["variables"].as_array().ok_or("no locals")?;
                        let reference = &locals
                            .iter()
                            .find(|v| v["name"] == "view")
                            .ok_or("no view")?["variablesReference"];
                        assert!(
                            locals
                                .iter()
                                .any(|v| v["name"] == "poke" && v["value"] == "\"none\"")
                        );
                        let members =
                            self.request(p, "variables", json!({"variablesReference":reference}))?;
                        let fields = members["variables"].as_array().ok_or("missing fields")?;
                        assert!(fields.iter().any(|v| v["name"] == "tick"
                            && v["value"].as_str().and_then(|v| v.parse::<i64>().ok())
                                == view["tick"].as_i64()));
                        assert!(fields.iter().any(|v| v["name"] == "distance"
                            && v["value"].as_str().and_then(|v| v.parse::<f32>().ok())
                                == view["distance"].as_f64().map(|n| n as f32)));
                        let result = self.request(
                            p,
                            "evaluate",
                            json!({"frameId":id,"expression":"view.tick + 10"}),
                        )?;
                        assert_eq!(result["result"], "12");
                        self.request(p, "next", json!({"threadId":1}))?;
                        stepped = true;
                    }
                }
                _ => return Err("unexpected session state".into()),
            }
        }
        Err("instruction slice cap".into())
    }
}

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Session {
    client: Client,
    game: Dummy,
    reload: bool,
}
impl Session {
    pub fn new() -> Result<Self> {
        let original = fs::read_to_string(format!("bridge/{PATH}"))?;
        let mut game = Dummy::load(&original, "Turtle")?;
        assert_eq!(original.lines().count(), game.source.lines().count());
        for line in [74, 76] {
            assert_eq!(
                original.lines().nth(line - 1),
                game.source.lines().nth(line - 1)
            );
        }
        println!("original_sha256 {:x}", Sha256::digest(original.as_bytes()));
        let mut client = Client::default();
        client.setup(&mut game.debugger)?;
        Ok(Self {
            client,
            game,
            reload: reload_requested(),
        })
    }
    pub fn tick(&mut self, view: &J) -> Result<Vec<String>> {
        let buttons = self.client.tick(&mut self.game, view)?;
        if self.reload {
            let game = &mut self.game;
            let tick = view["tick"].as_u64().ok_or("missing tick")?;
            if tick == 3 {
                assert_eq!(buttons, ["block"]);
                let before = game.global("behaviours")?;
                let bytes = game.debugger.vm().heap().snapshot().to_bytes();
                assert!(game.reload("func invalid(".into()).is_err());
                assert_eq!(bytes, game.debugger.vm().heap().snapshot().to_bytes());
                assert_eq!(game.version()?, 1);
                let rule = r#"return view.facing_away ? "towards" : "block";"#;
                assert_eq!(game.source.matches(rule).count(), 1);
                let changed = game
                    .source
                    .replace(rule, r#"return view.facing_away ? "towards" : "crouch";"#)
                    + "\nstruct TrainingState{start:int,obsolete:int=5} let history=TrainingState{start:3}; var reloads=0; func on_reload(old:dynamic){reloads+=1;}";
                let report = game.reload(changed)?;
                assert!(report.hook);
                assert_eq!(game.global("behaviours")?, before);
                assert_eq!(game.global("reloads")?, hidl_runtime::Value::Int(1));
                assert_eq!(game.version()?, 2);
                println!(
                    "reload after 3 rejected invalid source, retained behaviours and closure, version 2 {report:?} source_sha256 {:x}",
                    Sha256::digest(game.source.as_bytes())
                );
            }
            if tick == 4 {
                assert_eq!(buttons, ["crouch"]);
                let before = game.global("history")?;
                let changed = game
                    .source
                    .replace("obsolete:int=5", "next:int=this.start+1")
                    .replace("start:3", "start:99");
                let report = game.reload(changed)?;
                assert!(report.hook);
                assert_eq!(report.migrated, 1);
                assert_eq!(game.global("reloads")?, hidl_runtime::Value::Int(2));
                assert_eq!(game.global("history")?, before);
                let hidl_runtime::Value::Object(h) = before else {
                    panic!()
                };
                let fields = game.debugger.vm().heap().object(h)?;
                assert_eq!(fields.get("start"), Some(&hidl_runtime::Value::Int(3)));
                assert_eq!(fields.get("next"), Some(&hidl_runtime::Value::Int(4)));
                assert_eq!(fields.get("obsolete"), None);
                println!(
                    "reload after 4 history identity retained, start=3 next=4 obsolete removed, reloads=2 {report:?} source_sha256 {:x}",
                    Sha256::digest(game.source.as_bytes())
                );
            }
        }
        Ok(buttons)
    }
    pub fn finish(&mut self) -> Result<()> {
        assert_eq!(self.client.hits, 1);
        self.client
            .request(&mut self.game.debugger, "disconnect", json!({}))?;
        if self.reload {
            println!("120 ticks, one conditional hit, two swaps, first divergence on tick 4");
        } else {
            println!("120 matching controller inputs and state rows, one conditional hit");
        }
        Ok(())
    }
}

fn reload_requested() -> bool {
    std::env::args().nth(1).as_deref() == Some("--reload")
}
pub fn compare(mut tick: impl FnMut(&J) -> Result<Vec<String>>) -> Result<()> {
    let reload = reload_requested();
    let baseline = fs::read_to_string("baseline-run1.out")?;
    let ticks: Vec<_> = baseline
        .lines()
        .filter(|s| s.starts_with("@tick "))
        .collect();
    assert_eq!(ticks.len(), 120);
    let mut cmd = Command::new("dotnet");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut game_process = Guard(
        cmd.current_dir("bridge")
            .arg("Driver/bin/Debug/net11.0/Fighter2D.Tests.dll")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?,
    );
    let mut stdin = game_process.0.stdin.take().unwrap();
    let stdout = game_process.0.stdout.take().unwrap();
    let (tx, rx) = sync_channel(4);
    std::thread::spawn(move || {
        use std::io::Read;
        for row in BufReader::new(stdout.take(1 << 20)).lines().take(512) {
            if tx.send(row).is_err() {
                break;
            }
        }
    });
    let mut views = 0;
    let mut observed = 0;
    loop {
        let line = match rx.recv_timeout(Duration::from_secs(8)) {
            Ok(line) => line?,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => return Err("game process stalled".into()),
        };
        if let Some(data) = line.strip_prefix("@view ") {
            let view: J = serde_json::from_str(data)?;
            views += 1;
            assert_eq!(views, observed + 1);
            assert_eq!(view["tick"], views);
            let buttons = tick(&view)?;
            let reply = serde_json::to_string(&buttons)?;
            println!("input {data} {reply}");
            writeln!(stdin, "{reply}")?;
            stdin.flush()?;
        } else if line.starts_with("@tick ") {
            assert_eq!(views, observed + 1);
            if !reload || observed < 3 {
                assert_eq!(line, ticks[observed]);
            } else if observed == 3 {
                assert!(ticks[observed].starts_with("@tick 4 256 "));
                assert!(line.starts_with("@tick 4 32 "));
            }
            println!("{line}");
            observed += 1;
        } else if !line.starts_with("[Info]") {
            return Err(format!("unexpected output {line}").into());
        }
    }
    drop(stdin);
    assert!(game_process.0.wait()?.success());
    assert_eq!((views, observed), (120, 120));
    Ok(())
}
