//! The blocks `run` and `build` of a `project.hor`: how its scripts are compiled and run while somebody works on it, and
//! in what is given away.

use super::*;
use crate::build::OptionSpec;
use crate::chosen::Data;
use hidl_syntax::{NodeKind as N, ParseOptions, Span, parse};
use std::time::Duration;

/// The longest time a game can go back.
const LONGEST: Duration = Duration::from_secs(600);
/// The most memory that may take, in megabytes.
const MOST: u32 = 65_536;
/// The longest time a test can ask for.
const LONGEST_TEST: Duration = Duration::from_secs(3600);

/// Which of the two blocks counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    /// Playing in Hex, `hidl run`, `hidl test`, `hidl check` and `hidl debug`.
    #[default]
    Run,
    /// Publishing in Hex and `hidl build`.
    Build,
}

/// How scripts are run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Code {
    #[default]
    Machine,
    Interpreted,
}

impl Code {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "machine" => Some(Self::Machine),
            "interpreted" => Some(Self::Interpreted),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Interpreted => "interpreted",
        }
    }
}

/// What one of the blocks says. What isn't written there has its usual value, [`Settings::usual`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub code: Code,
    /// How far a game can go back. Zero keeps nothing. Only in `run`, like the two below: a published game records only for
    /// a debugger.
    pub history: Duration,
    /// The most memory that may take, in megabytes. Whichever of the two is reached first counts.
    pub history_memory: u32,
    /// Whether snapshots of a game can be saved and loaded.
    pub snapshots: bool,
    /// A build for people who test. Only `build` can say it, `run` always has it.
    pub debug: bool,
    /// A warning ends the build. Only in `build`.
    pub deny_warnings: bool,
    /// How long one test may take. Only in `run`.
    pub test_limit: Duration,
    /// Other values for the options of the project, as `-D` takes them.
    pub options: Vec<String>,
}

impl Settings {
    pub fn usual(purpose: Purpose) -> Self {
        let is_worked_on = purpose == Purpose::Run;
        Self {
            code: Code::Machine,
            history: Duration::from_secs(if is_worked_on { 30 } else { 0 }),
            history_memory: 256,
            snapshots: is_worked_on,
            debug: is_worked_on,
            deny_warnings: false,
            test_limit: Duration::from_secs(60),
            options: vec![],
        }
    }
}

/// The fields of each block, for messages. The editor has its own list with what they do.
pub(super) const RUN: [&str; 6] = ["code", "history", "history_memory", "snapshots", "test_limit", "options"];
pub(super) const BUILD: [&str; 4] = ["code", "debug", "deny_warnings", "options"];

/// Whether one of the blocks has a field of this name.
pub(super) fn is_known(field: &str) -> bool {
    RUN.contains(&field) || BUILD.contains(&field)
}

/// Reads both blocks. `props` are the fields of the project.
pub(super) fn read(f: &File<'_>, props: &BTreeMap<String, NodeId>) -> Result<[Settings; 2], ManifestError> {
    let read = |purpose| {
        let block = Block::read(f, purpose, props);
        match block.wrong.into_iter().next() {
            Some((_, wrong)) => Err(wrong),
            None => Ok(block.settings),
        }
    };
    Ok([read(Purpose::Run)?, read(Purpose::Build)?])
}

/// What an editor shows of one of the blocks. It can be read as long as the syntax of the file is right.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// What counts. A field that isn't written, or whose value means nothing, has its usual value here.
    pub settings: Settings,
    /// The values that stand in the file, by their field, those in `options` as `options.cheats`.
    pub written: BTreeMap<String, Span>,
    /// The fields whose values mean nothing, named like those, each with the message of the check. What is wrong with
    /// the block as a whole has no name.
    pub wrong: Vec<(String, ManifestError)>,
}

/// Both blocks of a `project.hor`, and the options of the project, for an editor.
pub fn blocks(input: Module<'_>) -> Result<([Block; 2], BTreeMap<String, OptionSpec>), ManifestError> {
    let parsed = parse(input.source, ParseOptions::default());
    if let Some(e) = parsed.errors.first() {
        return Err(manifest::error(input.path, e.span, e.code, &e.message));
    }
    let f = File { source: input.source, path: input.path.into(), ast: parsed.ast, aliased: Default::default() };
    let props = manifest::fields(&f, manifest::project(&f).ok_or_else(|| manifest::no_block(&f))?)?;
    let nodes = &f.ast.nodes;
    let options = props.get("options").filter(|&&id| nodes[id].kind == N::Object);
    let options = options.and_then(|&id| nodes[id].children.last()).map_or(&[][..], |&body| &nodes[body].children[..]);
    let options = options.iter().filter_map(|&id| {
        let (name, value) = (nodes[id].name?, *nodes[id].children.last()?);
        let default = Data::read(nodes[value].span.text(f.source)?)?;
        let doc = crate::build::docs(f.source, name.start);
        Some((name.text(f.source)?.to_owned(), OptionSpec { default, doc }))
    });
    let options = options.collect();
    Ok(([Block::read(&f, Purpose::Run, &props), Block::read(&f, Purpose::Build, &props)], options))
}

impl Block {
    fn read(f: &File<'_>, purpose: Purpose, props: &BTreeMap<String, NodeId>) -> Self {
        let mut block = Self { settings: Settings::usual(purpose), written: BTreeMap::new(), wrong: vec![] };
        let (name, example) = match purpose {
            Purpose::Run => ("run", "run: { history: 30s }"),
            Purpose::Build => ("build", "build: { debug: true }"),
        };
        let Some(&id) = props.get(name) else { return block };
        let fields = of_object(f, id, || format!("`{name}` requires fields in braces, for example `{example}`"));
        let fields = match fields {
            Ok(fields) => fields,
            Err(wrong) => {
                block.wrong.push((String::new(), wrong));
                return block;
            }
        };
        let own = if purpose == Purpose::Run { &RUN[..] } else { &BUILD[..] };
        let unknown = manifest::unknown_in(f, *f.ast.nodes[id].children.last().unwrap(), Some(name), own);
        for (field, value) in fields {
            if field == "options" {
                block.options(f, value, props);
                continue;
            }
            block.written.insert(field.clone(), f.ast.nodes[value].span);
            // What only the other block has is known, and `set` says more about it.
            let unknown = unknown.iter().find(|one| one.path[1] == field && !is_known(&field));
            if let Some(unknown) = unknown {
                block.wrong.push((field, unknown.error.clone()));
            } else if let Err(message) = block.settings.set(name, &field, text(f, value)) {
                block.wrong.push((field, wrong(f, value, message)));
            }
        }
        block
    }

    fn options(&mut self, f: &File<'_>, id: NodeId, props: &BTreeMap<String, NodeId>) {
        self.written.insert("options".into(), f.ast.nodes[id].span);
        let message = "`options` requires values for the options of the project: `options: { cheats: true }`";
        let known = props.get("options").filter(|&&id| f.ast.nodes[id].kind == N::Object);
        let known = known.map_or_else(|| Ok(BTreeMap::new()), |&id| of_object(f, id, String::new));
        let both = known.and_then(|known| Ok((known, of_object(f, id, || message.into())?)));
        let (known, own) = match both {
            Ok(both) => both,
            Err(wrong) => return self.wrong.push(("options".into(), wrong)),
        };
        for (name, value) in own {
            let field = format!("options.{name}");
            self.written.insert(field.clone(), f.ast.nodes[value].span);
            let read = match known.get(&name) {
                Some(&usual) => option(&name, text(f, value), text(f, usual)),
                None => {
                    let hint = hidl_syntax::layouts::hint(&name, known.keys().map(String::as_str));
                    Err(format!("Unknown project option '{name}'{hint}"))
                }
            };
            match read {
                Ok(read) => self.settings.options.push(read),
                Err(message) => self.wrong.push((field, wrong(f, value, message))),
            }
        }
    }
}

fn text<'a>(f: &File<'a>, id: NodeId) -> &'a str {
    f.ast.nodes[id].span.text(f.source).unwrap_or_default()
}
fn wrong(f: &File<'_>, id: NodeId, message: String) -> ManifestError {
    manifest::error(&f.path, f.ast.nodes[id].span, "C005", message)
}
/// The fields of a value in braces. `message` says what it should be if it is something else.
fn of_object(f: &File<'_>, id: NodeId, message: impl FnOnce() -> String) -> Result<BTreeMap<String, NodeId>, ManifestError> {
    let node = &f.ast.nodes[id];
    match node.kind {
        N::Object => manifest::fields(f, *node.children.last().unwrap()),
        _ => Err(wrong(f, id, message())),
    }
}

impl Settings {
    /// Takes the value `raw` for the `field` of `block`, or says what is wrong with it.
    fn set(&mut self, block: &str, field: &str, raw: &str) -> Result<(), String> {
        let yes_or_no = || match raw {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(format!("`{field}` must be true or false, not '{raw}'")),
        };
        match (block, field) {
            (_, "code") => {
                let message = || format!("`code` must be machine or interpreted, not '{raw}'");
                self.code = Code::parse(raw).ok_or_else(message)?;
            }
            ("build", "history" | "history_memory" | "snapshots") => {
                return Err(format!("`{field}` is only available in `run`. A published game only records for a debugger"));
            }
            (_, "history") => {
                let time = time(raw).ok_or("`history` must be a duration such as `30s`")?;
                if time > LONGEST {
                    return Err(format!("`history` can be at most {}s", LONGEST.as_secs()));
                }
                self.history = time;
            }
            (_, "history_memory") => {
                let message = || format!("`history_memory` must be a number of megabytes from 1 to {MOST}, for example 256");
                let memory = raw.parse().ok().filter(|memory| (1..=MOST).contains(memory));
                self.history_memory = memory.ok_or_else(message)?;
            }
            (_, "snapshots") => self.snapshots = yes_or_no()?,
            ("build", "debug") => self.debug = yes_or_no()?,
            ("build", "deny_warnings") => self.deny_warnings = yes_or_no()?,
            ("run", "debug") => return Err("`debug` is only available in `build`. Local runs always include debug information".into()),
            ("run", "deny_warnings") => {
                return Err("`deny_warnings` is only available in `build`. Warnings don't prevent local runs".into());
            }
            ("run", "test_limit") => {
                self.test_limit = test_limit(raw).map_err(|why| format!("`test_limit` {why}"))?;
            }
            ("build", "test_limit") => return Err("`test_limit` is only available in `run`".into()),
            // Those that aren't known are told by whoever goes through them.
            _ => {}
        }
        Ok(())
    }
}

/// How long a test may take, as `project.hor` and `@scene(…)` write it.
pub fn test_limit(raw: &str) -> Result<Duration, String> {
    let time = time(raw).ok_or("must be a duration such as `60s`")?;
    match time.is_zero() || time > LONGEST_TEST {
        true => Err(format!("must be more than 0s and at most {}s", LONGEST_TEST.as_secs())),
        false => Ok(time),
    }
}

/// A time as a script writes it.
fn time(raw: &str) -> Option<Duration> {
    let (number, unit) = match raw.strip_suffix("ms") {
        Some(number) => (number, 0.001),
        None => (raw.strip_suffix('s')?, 1.0),
    };
    let number: f64 = number.trim().parse().ok()?;
    Duration::try_from_secs_f64(number * unit).ok()
}

/// `name=value`, if the value is of the kind the project gives the option.
fn option(name: &str, raw: &str, usual: &str) -> Result<String, String> {
    // What is wrong with the project's own value is said there.
    let Some(usual) = Data::read(usual) else { return Ok(format!("{name}={raw}")) };
    match (Data::read(raw), &usual) {
        (Some(Data::Text(text)), Data::Text(_)) => Ok(format!("{name}={text}")),
        (Some(Data::Int(_)), Data::Float(_)) => Ok(format!("{name}={raw}")),
        (Some(value), _) if !matches!(value, Data::Text(_)) && value.ty() == usual.ty() => Ok(format!("{name}={raw}")),
        _ => Err(format!("Option '{name}' has the type {}, but '{raw}' doesn't match", usual.ty())),
    }
}
