//! Extensions of Hex: what `extension` in a `project.hor` says, and the functions such a project has under `hex`.
use super::manifest::ManifestError;
use crate::{File, Module, graph};
use hidl_syntax::{
    Ast, NodeId, NodeKind as N, Span,
    data::{self, Entry, Item, Value},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

/// The package that a project with an `extension` has without asking for it.
pub const LIBRARY: Library = Library {
    name: "hex",
    version: [1, 0, 0],
    manifest: Module { path: "hex/project.hor", source: include_str!("extension/project.hor") },
    script: Module { path: "hex.hor", source: include_str!("extension/hex.hor") },
};

pub struct Library {
    pub name: &'static str,
    pub version: [u32; 3],
    pub manifest: Module<'static>,
    /// By its path in the package.
    pub script: Module<'static>,
}

/// The functions Hex installs for its library. No script needs one of them.
///
/// What Hex has to keep to:
///
/// - None of them calls the script. What `__hex_write`, `__hex_open` and `__hex_set_setting` set off goes into a queue, and its turn
///   comes when the entry that runs has returned.
/// - `__hex_listen(event, number, path)` and `__hex_timer(number, time, again)` say what a function waits for. The events are `open`,
///   `save`, `change`, `tab`, `setting` and `file`, and only `file` has a path. Each function is an entry of its own, `call(number,
///   what)` in the library, in the order of the numbers. For `tab` Hex stops at the first that answers `true`, and one that waits
///   counts as such an answer.
/// - `__hex_menu` and `__hex_prompt` always give something to wait for, also if there is nothing to show. The answer is `null` then,
///   right after the entry.
/// - A script may write `await 200ms` anywhere, so Hex moves the timers of the VM on and resumes those that are ready.
/// - The limit of a second is for each entry and each time one goes on by itself. The time for which a menu is open doesn't count.
pub const HOST_NAMES: &[&str] = &[
    "__hex_copy",
    "__hex_data",
    "__hex_exists",
    "__hex_file",
    "__hex_find_up",
    "__hex_folder",
    "__hex_indent",
    "__hex_kept_folder",
    "__hex_lines",
    "__hex_listen",
    "__hex_menu",
    "__hex_open",
    "__hex_problems",
    "__hex_prompt",
    "__hex_read",
    "__hex_replace",
    "__hex_say",
    "__hex_select",
    "__hex_selection",
    "__hex_set_setting",
    "__hex_setting",
    "__hex_timer",
    "__hex_title_note",
    "__hex_version",
    "__hex_write",
];

/// What `extension: { … }` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extension {
    /// What it does, for the list of extensions.
    pub about: String,
    /// In the order in which they stand there.
    pub settings: Vec<Setting>,
}

/// Something the user can choose for an extension, and the extension reads as `settings.name`.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub name: String,
    pub title: String,
    pub about: String,
    pub kind: SettingKind,
}

/// With what it is until the user changes it.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingKind {
    Flag(bool),
    Text(String),
    /// A text that Hex lets the user pick from the files.
    Path(String),
    /// An `int` in the script if none of these is written with a dot, `is_whole`.
    Number { default: f64, least: Option<f64>, most: Option<f64>, step: Option<f64>, is_whole: bool },
    Choice { default: String, choices: Vec<Choice> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// What the script reads.
    pub value: String,
    pub title: String,
    pub about: String,
}

impl SettingKind {
    /// The type of the language it has in a script.
    pub fn ty(&self) -> &'static str {
        match self {
            Self::Flag(_) => "bool",
            Self::Text(_) | Self::Path(_) | Self::Choice { .. } => "text",
            Self::Number { is_whole: true, .. } => "int",
            Self::Number { .. } => "float",
        }
    }
}

/// What the `project.hor` of an extension says about it. `None` for a project that is no extension.
pub fn read(manifest: Module<'_>) -> Result<Option<Extension>, ManifestError> {
    let error = |span: Span, code, message: String| ManifestError {
        path: manifest.path.to_owned(),
        start: span.start,
        end: span.end,
        code,
        message,
    };
    let first = |mut wrong: Vec<hidl_syntax::Diagnostic>| {
        let wrong = wrong.swap_remove(0);
        error(wrong.span, wrong.code, wrong.message)
    };
    let Some(data) = data::read_of_project(manifest.source, "extension").map_err(first)? else {
        return Ok(None);
    };
    extension(&data).map(Some).map_err(|(span, message)| error(span, "C005", message))
}

/// Whether the text of a `project.hor` is that of an extension, also while there is a mistake in it.
pub fn is_one(manifest: &str) -> bool {
    // Few projects are one, and reading all of them to find out would take a while.
    manifest.contains("extension") && {
        let ast = hidl_syntax::parse(manifest, Default::default()).ast;
        ast.nodes.iter().any(|n| {
            let name = n.name.filter(|_| n.kind == hidl_syntax::NodeKind::Property).and_then(|name| name.text(manifest));
            name.is_some_and(|name| hidl_syntax::spoken(name) == "extension")
        })
    }
}

/// Where [`settings_script`] is in the package of an extension. No file on a disk is called that.
pub const SETTINGS_FILE: &str = "<settings>.hor";

/// The script behind `settings.name`, made from the text of the `project.hor`. Whoever puts the files of an extension together gives
/// it along as [`SETTINGS_FILE`], so that a setting is a member like any other for the check, for completion and for the running
/// program. `None` if there are no settings, or a mistake that the project itself is told of.
pub fn settings_script(manifest: &str) -> Option<String> {
    let settings = is_one(manifest).then(|| read(Module { path: "project.hor", source: manifest }).ok().flatten())??.settings;
    if settings.is_empty() {
        return None;
    }
    let mut script = String::from("internal class Settings {\npublic:\n");
    for Setting { name, title, about, kind } in &settings {
        let doc = if about.is_empty() { title } else { about };
        script.extend(doc.lines().map(|line| format!("    /// {line}\n")));
        script.push_str(&format!("    {name}: {} => __hex_setting(\"{name}\");\n", kind.ty()));
    }
    script.push_str("}\n\n/// What the user chose for this extension.\ninternal let settings = Settings();\n");
    Some(script)
}

/// Whether the text of a `project.hor` has settings, also while there is a mistake in it.
pub fn has_settings(manifest: &str) -> bool {
    is_one(manifest) && manifest.contains("settings")
}

/// A function that stands in the palette of Hex, `@command("Sort lines", shortcut: "Ctrl+Alt+S") func sort_lines() { … }`.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub title: String,
    pub shortcut: Option<String>,
    /// With its namespace, `Todo.sort_lines`.
    pub function: String,
}

/// The commands of an extension in the order they are written in. Nothing has to run for it, and nothing is compiled.
pub fn commands(namespace: &str, modules: &[Module<'_>]) -> Result<Vec<Command>, ManifestError> {
    let mut commands: Vec<Command> = vec![];
    for module in modules.iter().filter(|module| module.source.contains(MARK)) {
        let parsed = hidl_syntax::parse(module.source, Default::default());
        for (span, command) in commands_of(&parsed.ast, namespace) {
            let command = command.and_then(|command| match commands.iter().any(|known| known.title == command.title) {
                true => Err((span, there_already(&command.title))),
                false => Ok(command),
            });
            commands.push(command.map_err(|(span, message)| ManifestError {
                path: module.path.to_owned(),
                start: span.start,
                end: span.end,
                code: "T010",
                message,
            })?);
        }
    }
    Ok(commands)
}

const MARK: &str = "@command";

fn there_already(title: &str) -> String {
    format!("Duplicate command '{title}'")
}

fn commands_of(ast: &Ast, namespace: &str) -> Vec<(Span, Result<Command, Wrong>)> {
    let nodes = &ast.nodes;
    let top = &nodes[ast.root].children;
    let own = top.iter().map(|&id| &nodes[id]).find(|node| node.kind == N::Namespace);
    let own = own.and_then(|node| nodes[*node.children.first()?].span.text(ast.source())).unwrap_or(namespace);
    let of = |&id: &NodeId| Some((id, crate::world::annotation(ast, id, "command")?));
    top.iter()
        .filter_map(of)
        .map(|(id, note)| (nodes[note].span, command(ast, own, id, note)))
        .collect()
}

fn command(ast: &Ast, namespace: &str, function: NodeId, note: NodeId) -> Result<Command, Wrong> {
    const FORM: &str = "`@command` requires a title and an optional shortcut: `@command(\"Sort lines\", shortcut: \"Ctrl+Alt+S\")`";
    let nodes = &ast.nodes;
    let (span, own) = (nodes[note].span, &nodes[function]);
    let name = own.name.and_then(|name| name.text(ast.source())).unwrap_or_default();
    let takes = own.children.iter().find(|&&id| matches!(nodes[id].kind, N::Parameter | N::Type));
    match takes {
        _ if own.kind != N::Function => return Err((span, "`@command` must be before a function".into())),
        Some(&id) => return Err((nodes[id].span, format!("'{name}' is a command and can't have parameters or a return value"))),
        None => {}
    }
    let (mut title, mut shortcut) = (None, None);
    for &id in &nodes[note].children {
        let argument = &nodes[id];
        let text = argument.children.last().and_then(|&id| graph::decode(nodes[id].span.text(ast.source())?));
        let text = text.filter(|text| !text.trim().is_empty()).ok_or_else(|| (argument.span, FORM.to_owned()))?;
        match argument.name.and_then(|name| name.text(ast.source())) {
            None if title.is_none() => title = Some(text),
            Some("shortcut") if shortcut.is_none() => shortcut = Some(text),
            _ => return Err((argument.span, FORM.into())),
        }
    }
    let title = title.ok_or_else(|| (span, FORM.to_owned()))?;
    Ok(Command { title, shortcut, function: format!("{namespace}.{name}") })
}

/// What is wrong with the `@command`s of a file, and that they do nothing outside of an extension. `before` are the files of the
/// extension in front of it.
pub(super) fn wrong_commands<'a, 'f: 'a>(f: &File<'_>, before: impl Iterator<Item = &'a File<'f>>, is_extension: bool) -> Vec<Wrong> {
    if !f.source.contains(MARK) {
        return vec![];
    }
    let nodes = &f.ast.nodes;
    let top = &nodes[f.ast.root].children;
    let inner = nodes.iter().enumerate().filter(|(id, _)| *id != f.ast.root && !top.contains(id));
    let inner = inner.filter_map(|(id, _)| crate::world::annotation(&f.ast, id, "command"));
    let mut wrong: Vec<Wrong> =
        inner.map(|note| (nodes[note].span, "A command must be a top-level function".into())).collect();
    let before = before.filter(|other| other.source.contains(MARK)).flat_map(|other| commands_of(&other.ast, ""));
    let mut titles: BTreeSet<_> = before.filter_map(|(_, command)| Some(command.ok()?.title)).collect();
    for (span, command) in commands_of(&f.ast, "") {
        match command {
            _ if !is_extension => wrong.push((span, "`@command` requires a Hex extension (`extension` in project.hor)".into())),
            Err(told) => wrong.push(told),
            Ok(command) if titles.contains(&command.title) => wrong.push((span, there_already(&command.title))),
            Ok(command) => {
                titles.insert(command.title);
            }
        }
    }
    wrong
}

/// The settings that a script of an extension changes and its `project.hor` doesn't have.
pub(super) fn missing_settings(f: &File<'_>, settings: &BTreeMap<String, &'static str>) -> Vec<Wrong> {
    let nodes = &f.ast.nodes;
    let calls = nodes.iter().filter(|n| n.kind == N::Call);
    let asked = calls.filter_map(|call| {
        let (&callee, given) = call.children.split_first()?;
        if nodes[callee].span.text(f.source)? != "hex.set_setting" {
            return None;
        }
        let first = *given.first()?;
        let name = if nodes[first].kind == N::Argument { *nodes[first].children.last()? } else { first };
        let span = nodes[name].span;
        let name = span.text(f.source).filter(|text| text.starts_with('"')).and_then(graph::decode)?;
        if settings.contains_key(&name) {
            return None;
        }
        let hint = hidl_syntax::layouts::hint(&name, settings.keys().map(String::as_str));
        Some((span, format!("Setting '{name}' not found in `extension` of project.hor{hint}")))
    });
    asked.collect()
}

type Wrong = (Span, String);

/// The entries of a block, each to be asked for once.
struct Fields<'e, 'a> {
    /// What the block is called in a message, `A setting`.
    of: &'static str,
    span: Span,
    known: &'static [&'static str],
    all: BTreeMap<&'e str, &'e Item<'a>>,
}

impl<'e, 'a> Fields<'e, 'a> {
    fn new(of: &'static str, span: Span, known: &'static [&'static str], entries: &'e [Entry<'a>]) -> Result<Self, Wrong> {
        if let Some(entry) = entries.iter().find(|entry| !known.contains(&&*entry.key)) {
            let hint = hidl_syntax::layouts::hint(&entry.key, known.iter().copied());
            return Err((entry.key_span, format!("{of} has no field '{}'{hint}", entry.key)));
        }
        Ok(Self { of, span, known, all: entries.iter().map(|entry| (&*entry.key, &entry.item)).collect() })
    }

    fn get(&self, name: &str) -> Option<&'e Item<'a>> {
        debug_assert!(self.known.contains(&name));
        self.all.get(name).copied()
    }

    fn text(&self, name: &str) -> Result<Option<&'e str>, Wrong> {
        self.get(name).map(|item| match &item.value {
            Value::Text(text) => Ok(text.as_str()),
            _ => Err((item.span, format!("'{name}' must be text"))),
        }).transpose()
    }

    fn number(&self, name: &str) -> Result<Option<f64>, Wrong> {
        self.get(name).map(|item| match item.value {
            Value::Number(number) if number.unit.is_empty() => Ok(number.value()),
            _ => Err((item.span, format!("'{name}' must be a number"))),
        }).transpose()
    }

    fn block(&self, name: &str) -> Result<Option<&'e [Entry<'a>]>, Wrong> {
        self.get(name).map(|item| match &item.value {
            Value::Block(entries) => Ok(&entries[..]),
            _ => Err((item.span, format!("'{name}' must be a block: `{name}: {{ … }}`"))),
        }).transpose()
    }

    fn needed<T>(&self, name: &str, value: Option<T>) -> Result<T, Wrong> {
        value.ok_or_else(|| (self.span, format!("{} requires '{name}'", self.of)))
    }
}

fn extension(data: &data::Data<'_>) -> Result<Extension, Wrong> {
    let fields = Fields::new("An extension", data.span, &["about", "settings"], &data.entries)?;
    let about = fields.needed("about", fields.text("about")?)?.to_owned();
    let settings = fields.block("settings")?.unwrap_or_default();
    let settings = settings.iter().map(setting).collect::<Result<_, _>>()?;
    Ok(Extension { about, settings })
}

fn setting(entry: &Entry<'_>) -> Result<Setting, Wrong> {
    const FIELDS: &[&str] = &["title", "about", "default", "kind", "choices", "least", "most", "step"];
    let Value::Block(entries) = &entry.item.value else {
        return Err((entry.item.span, format!("A setting must be a block: `{}: {{ title: \"…\", default: … }}`", entry.key)));
    };
    if !hidl_syntax::is_name(&entry.key) {
        return Err((entry.key_span, "The name of a setting must be a single word such as `trailing_commas`. Use `title` for the display name".into()));
    }
    let fields = Fields::new("A setting", entry.item.span, FIELDS, entries)?;
    let default = fields.needed("default", fields.get("default"))?;
    let choices = fields.block("choices")?;
    let kind = match &default.value {
        Value::Bool(on) => SettingKind::Flag(*on),
        Value::Number(number) if number.unit.is_empty() => {
            let (least, most, step) = (fields.number("least")?, fields.number("most")?, fields.number("step")?);
            let default_value = number.value();
            if least.is_some_and(|least| default_value < least) || most.is_some_and(|most| default_value > most) {
                return Err((default.span, "'default' must be between 'least' and 'most'".into()));
            }
            let written = [fields.get("least"), fields.get("most"), fields.get("step")];
            let has_dot = |item: &Item<'_>| matches!(item.value, Value::Number(number) if number.digits.contains('.'));
            let is_whole = !has_dot(default) && !written.into_iter().flatten().any(has_dot);
            SettingKind::Number { default: default_value, least, most, step, is_whole }
        }
        Value::Text(text) => match (choices, fields.get("kind")) {
            (Some(choices), _) => {
                let choices: Vec<Choice> = choices.iter().map(choice).collect::<Result<_, _>>()?;
                if choices.iter().all(|choice| choice.value != *text) {
                    return Err((default.span, format!("'{text}' isn't in 'choices'")));
                }
                SettingKind::Choice { default: text.clone(), choices }
            }
            (None, None) => SettingKind::Text(text.clone()),
            (None, Some(kind)) if kind.value == Value::Name("path") => SettingKind::Path(text.clone()),
            (None, Some(kind)) => return Err((kind.span, "'kind' can only be `path`. Otherwise omit it: the type follows from 'default'".into())),
        },
        _ => return Err((default.span, "The 'default' of a setting must be text, a number, `true` or `false`".into())),
    };
    let (is_number, is_text) = (matches!(kind, SettingKind::Number { .. }), matches!(default.value, Value::Text(_)));
    for (name, of_it) in [("least", is_number), ("most", is_number), ("step", is_number), ("choices", is_text), ("kind", is_text)] {
        if let Some(item) = fields.get(name).filter(|_| !of_it) {
            return Err((item.span, format!("'{name}' has no effect with this 'default'")));
        }
    }
    let name = entry.key.clone().into_owned();
    let title = fields.text("title")?.map_or_else(|| spelled(&entry.key), str::to_owned);
    Ok(Setting { name, title, about: fields.text("about")?.unwrap_or_default().to_owned(), kind })
}

fn choice(entry: &Entry<'_>) -> Result<Choice, Wrong> {
    let Value::Block(entries) = &entry.item.value else {
        return Err((entry.item.span, format!("A choice must be a block: `{}: {{ title: \"…\" }}`", entry.key)));
    };
    let fields = Fields::new("A choice", entry.item.span, &["title", "about"], entries)?;
    let title = fields.text("title")?.map_or_else(|| spelled(&entry.key), str::to_owned);
    Ok(Choice { value: entry.key.clone().into_owned(), title, about: fields.text("about")?.unwrap_or_default().to_owned() })
}

/// `trailing_commas` as `Trailing commas`, for what has no title.
fn spelled(name: &Cow<'_, str>) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}
