//! The blocks `run` and `build` of a `project.hor`: how its scripts are compiled and run while somebody works on it, and
//! in what is given away.

use super::*;
use crate::chosen::Data;
use hidl_syntax::NodeKind as N;
use std::time::Duration;

/// The longest time a game can go back.
const LONGEST: Duration = Duration::from_secs(600);
/// The most memory that may take, in megabytes.
const MOST: u32 = 65_536;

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
    /// How far a game can go back. Zero keeps nothing.
    pub history: Duration,
    /// The most memory that may take, in megabytes. Whichever of the two is reached first counts.
    pub history_memory: u32,
    /// Whether states of a game can be saved and loaded.
    pub states: bool,
    /// A build for people who test. Only `build` can say it, `run` always has it.
    pub debug: bool,
    /// A warning ends the build. Only in `build`.
    pub deny_warnings: bool,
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
            states: is_worked_on,
            debug: is_worked_on,
            deny_warnings: false,
            options: vec![],
        }
    }
}

/// The fields of each block, for messages. The editor has its own list with what they do.
const RUN: [&str; 5] = ["code", "history", "history_memory", "states", "options"];
const BUILD: [&str; 7] = ["code", "history", "history_memory", "states", "debug", "deny_warnings", "options"];

/// Reads both blocks. `props` are the fields of the project.
pub(super) fn read(f: &File<'_>, props: &BTreeMap<String, NodeId>) -> Result<[Settings; 2], ManifestError> {
    Ok([one(f, "run", Purpose::Run, props)?, one(f, "build", Purpose::Build, props)?])
}

fn one(f: &File<'_>, block: &str, purpose: Purpose, props: &BTreeMap<String, NodeId>) -> Result<Settings, ManifestError> {
    let mut settings = Settings::usual(purpose);
    let Some(&id) = props.get(block) else { return Ok(settings) };
    let nodes = &f.ast.nodes;
    let wrong = |id: NodeId, message: String| manifest::error(&f.path, nodes[id].span, "C005", message);
    let text = |id: NodeId| nodes[id].span.text(f.source).unwrap_or_default();
    let of_object = |id: NodeId, message: &str| match nodes[id].kind {
        N::Object => manifest::fields(f, *nodes[id].children.last().unwrap()),
        _ => Err(wrong(id, message.to_owned())),
    };
    let example = if block == "run" { "run: { history: 30s }" } else { "build: { debug: true }" };
    for (field, value) in of_object(id, &format!("`{block}` has fields in braces, such as `{example}`"))? {
        let raw = text(value);
        let yes_or_no = || match raw {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(wrong(value, format!("`{field}` is true or false, and not '{raw}'"))),
        };
        match (block, field.as_str()) {
            (_, "code") => {
                let message = || wrong(value, format!("`code` is machine or interpreted, and not '{raw}'"));
                settings.code = Code::parse(raw).ok_or_else(message)?;
            }
            (_, "history") => {
                let time = time(raw).ok_or_else(|| wrong(value, "`history` is a time, such as `30s`".into()))?;
                if time > LONGEST {
                    return Err(wrong(value, format!("`history` is at most {}s", LONGEST.as_secs())));
                }
                settings.history = time;
            }
            (_, "history_memory") => {
                let message = || format!("`history_memory` is a number of megabytes from 1 to {MOST}, such as 256");
                let memory = raw.parse().ok().filter(|memory| (1..=MOST).contains(memory));
                settings.history_memory = memory.ok_or_else(|| wrong(value, message()))?;
            }
            (_, "states") => settings.states = yes_or_no()?,
            ("build", "debug") => settings.debug = yes_or_no()?,
            ("build", "deny_warnings") => settings.deny_warnings = yes_or_no()?,
            (_, "options") => {
                let message = "`options` has values for the options of the project, such as `options: { cheats: true }`";
                let known = props.get("options").filter(|&&id| nodes[id].kind == N::Object);
                let known = known.map(|&id| manifest::fields(f, *nodes[id].children.last().unwrap())).transpose()?;
                let known = known.unwrap_or_default();
                for (name, value) in of_object(value, message)? {
                    let Some(&usual) = known.get(&name) else {
                        let hint = hidl_syntax::layouts::hint(&name, known.keys().map(String::as_str));
                        return Err(wrong(value, format!("The project has no option '{name}'{hint}")));
                    };
                    settings.options.push(option(&name, text(value), text(usual)).map_err(|said| wrong(value, said))?);
                }
            }
            ("run", "debug") => {
                let message = "`debug` belongs in `build`. A project that is run from here always has it";
                return Err(wrong(value, message.into()));
            }
            ("run", "deny_warnings") => {
                return Err(wrong(value, "`deny_warnings` belongs in `build`. Warnings keep nobody from running it".into()));
            }
            _ => {
                let own = if block == "run" { &RUN[..] } else { &BUILD[..] };
                let hint = hidl_syntax::layouts::hint(&field, own.iter().copied());
                return Err(wrong(value, format!("`{block}` has no field '{field}'{hint}")));
            }
        }
    }
    Ok(settings)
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
        _ => Err(format!("The option '{name}' is of type {}, and '{raw}' isn't", usual.ty())),
    }
}
