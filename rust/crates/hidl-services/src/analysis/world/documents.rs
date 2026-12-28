//! What can be written at a place of a scene, a prefab or a `project.hor`. It goes by the tokens in front of the
//! caret and not by the tree, because half a line is what a person has when they want to know how it goes on.
use super::*;
use hidl_compiler::packages::lints::LINTS;
use schema::Component;

/// Something that can be written, in the order in which it is most likely wanted.
pub(in crate::analysis) struct Offer {
    pub candidate: Candidate,
    pub definition: Option<Location>,
}

/// Everything that can stand between two places of the text.
pub(in crate::analysis) struct Offers {
    pub start: usize,
    pub end: usize,
    pub offers: Vec<Offer>,
}

/// A key a document knows by itself: its name, its default as it is written, and what it does.
type Key = (&'static str, &'static str, &'static str);

const LEVELS: &[Key] = &[
    ("allow", "", "Nothing is said."),
    ("warn", "", "It is told, and the program still runs."),
    ("deny", "", "It is an error."),
];
const PROJECT: &[Key] = &[
    ("name", "\"\"", "What the project is called."),
    ("namespace", "", "What the names of its scripts start with."),
    (
        "version",
        "0.1.0",
        "Three numbers, the first for changes that break others.",
    ),
    (
        "entry",
        "",
        "The `main` function that a program starts with, such as `Game.main`.",
    ),
    ("entry_scene", "\"\"", "The file of the scene a game starts with."),
    (
        "typing",
        "checked",
        "How exact the scripts have to be with types.",
    ),
    (
        "allow_loose",
        "[]",
        "Namespaces that may stay loose when `typing` is `strict`.",
    ),
    (
        "layers",
        "[]",
        "What is in front of what and what collides, from the back to the front.",
    ),
    ("tags", "[]", "What entities can be told apart by."),
    (
        "actions",
        "{}",
        "What a player can do and with which keys, as in `map: [M, Pad.Y]`. Scripts ask `input` for it.",
    ),
    ("dependencies", "{}", "Packages this one needs."),
    (
        "options",
        "{}",
        "Values a build can be started with. `@if(config.name)` asks for them.",
    ),
    ("run", "{}", "How the project is played, run and debugged from here."),
    ("build", "{}", "How it is made to be given away."),
    (
        "lints",
        "{}",
        "How loud a warning is, by its code, `allow`, `warn` or `deny`.",
    ),
    (
        "keep",
        "[]",
        "Files that are published although no script or scene names them.",
    ),
    ("authors", "\"\"", "Who made it."),
    (
        "save_folder",
        "\"\"",
        "The folder that keeps what players have reached. Without it `name` and `authors` decide, so set it before one of them changes.",
    ),
    ("loading_screen", "true", "Whether a game shows a loading screen until its 3D scene is there."),
    ("loading_image", "\"\"", "The image on the loading screen, in place of the mark of Horizon. A PNG, JPEG or Aseprite file."),
    ("loading_color", "\"\"", "The color of the loading screen, such as \"#101014\"."),
    ("uses", "[]", "What the program does outside of itself."),
    (
        "rust_plugins",
        "[]",
        "Parts of the project that are written in Rust.",
    ),
    // What Hex writes for its own window.
    (
        "icon",
        "\"\"",
        "Only the project window of Hex reads it. An image for the project.",
    ),
    (
        "theme",
        "\"\"",
        "Only the project window of Hex reads it. The colors for its windows.",
    ),
    (
        "assets",
        "\"\"",
        "Only the project window of Hex reads it. Where its files are. What a game ships with is found by itself, and `keep` adds to it.",
    ),
    (
        "locales",
        "\"\"",
        "Only the project window of Hex reads it. Where its translations are.",
    ),
    (
        "capabilities",
        "{}",
        "Only the project window of Hex reads it. What the program may do. What counts for a program is `uses`.",
    ),
    (
        "window",
        "{}",
        "Only the project window of Hex reads it. The size and title of its first window. What counts is what the script opens.",
    ),
];
/// The fields of the block `run`.
const RUN: &[Key] = &[
    ("history", "30s", "How far a running game can go back in time. `0s` keeps nothing. Then a script can't be put right in the middle of the game, and a mistake in it may not show its variables."),
    HISTORY_MEMORY,
    ("snapshots", "true", SNAPSHOTS),
    ("test_limit", "60s", "How long one test may take, in the time of the computer and in that of the game. One that isn't done by then fails."),
    CHOSEN,
    CODE,
];
/// The fields of the block `build`.
const BUILD: &[Key] = &[
    ("debug", "false", "A build for people who test. `profile.debug` is true in it, and a mistake in a script stops the game and is shown."),
    ("deny_warnings", "false", "A warning ends the build."),
    ("history", "0s", "How far the finished game can go back in time, for whoever connects Hex to it. `0s` keeps nothing. Then a mistake in a script may not show its variables."),
    HISTORY_MEMORY,
    ("snapshots", "false", SNAPSHOTS),
    CHOSEN,
    CODE,
];
const HISTORY_MEMORY: Key = ("history_memory", "256", "The most memory going back may take, in megabytes. Whichever is reached first counts, this or `history`.");
const SNAPSHOTS: &str = "Whether snapshots of the running game can be saved and loaded.";
const CHOSEN: Key = ("options", "{}", "Other values here for the `options` of the project.");
const CODE: Key = ("code", "machine", "How scripts are run. It only has to be written to find out whether a mistake lies in the compiler.");
const CODES: &[Key] = &[
    ("machine", "", "They become machine code."),
    ("interpreted", "", "They are read step by step, which is many times slower."),
];
const TYPING: &[Key] = &[
    ("checked", "", "Types are checked where they are known."),
    (
        "strict",
        "",
        "Everything has a type, and a name nobody knows is an error.",
    ),
    ("loose", "", "Nothing has to have a type."),
];
const USES: &[Key] = &[
    ("fs", "", "Reads and writes files."),
    ("net", "", "Talks to the network."),
    ("process", "", "Starts other programs."),
    ("env", "", "Reads the variables of the environment."),
    ("clock", "", "Knows the time."),
    ("entropy", "", "Makes numbers nobody can guess."),
    ("ui", "", "Opens windows."),
    ("sys", "", "Asks the system about itself."),
    ("ffi", "", "Calls libraries that are not HIDL."),
];
/// The actions of the project, and those the engine has keys for, for a place that names one.
/// The `layers` or `tags` of the project.
pub(super) fn project_names(analysis: &Analysis, project: &Project, group: &str) -> Vec<Offer> {
    let Some(group_member) = project.namespaces.get(group) else {
        return Vec::new();
    };
    let detail = group.trim_end_matches('s');
    let names = group_member.children.iter().map(|(name, member)| {
        let mut row = row(name, CompletionKind::Constant, detail, "");
        row.definition = member.location(&analysis.db, analysis.workspace);
        row
    });
    // The one of the engine comes after those of the project.
    let (own, engine): (Vec<_>, Vec<_>) = names.partition(|row| row.definition.is_some());
    own.into_iter().chain(engine).collect()
}

/// What can stand in the braces of `actions` of a `project.hor`, which are the frame `at` of `place`.
fn action_keys(place: &Spot<'_>, at: usize, used: &BTreeSet<&str>, is_3d: bool) -> Vec<Offer> {
    let key = |name: String, doc| row(name, CompletionKind::Constant, "", doc);
    let inside = place.frames.len() - 1 - at;
    let behind = place
        .tokens
        .len()
        .checked_sub(2)
        .map(|from| place.words(from..place.tokens.len()));
    let group = match behind.as_deref() {
        Some(["Mouse", "."]) => Some(schema::MOUSE),
        Some(["Pad", "."]) => Some(schema::PAD),
        Some([_, "."]) => return Vec::new(),
        _ => None,
    };
    if let Some(names) = group {
        return names.iter().map(|&name| key(name.into(), "")).collect();
    }
    if place.frame().opener == b'[' {
        let taken: BTreeSet<_> = place
            .words(place.frame().header.end + 1..place.tokens.len())
            .into_iter()
            .collect();
        let keys = schema::KEYS
            .iter()
            .filter(|name| !taken.contains(*name))
            .map(|&name| key(name.into(), ""));
        let mouse = schema::MOUSE
            .iter()
            .map(|name| key(format!("Mouse.{name}"), "A button of the mouse."));
        let pad = schema::PAD
            .iter()
            .map(|name| key(format!("Pad.{name}"), "A button of a gamepad."));
        return keys.chain(mouse).chain(pad).collect();
    }
    match (inside, place.entry().as_slice()) {
        (0, []) => schema::actions(is_3d)
            .filter(|(name, keys)| !keys.is_empty() && !used.contains(name))
            .map(|(name, keys)| {
                let doc = "The engine has these keys for it. Write others to change them.";
                row(name, CompletionKind::Constant, "", doc).inserts(format!("{name}: {keys}"))
            })
            .collect(),
        (0, [_, ":"]) => vec![
            row(
                "[ ]",
                CompletionKind::Snippet,
                "",
                "Every key that does it.",
            )
            .snippet("[$0]"),
            row(
                "{ minus, plus }",
                CompletionKind::Snippet,
                "",
                "The keys for both ways of an axis.",
            )
            .snippet("{ minus: [$1], plus: [$2] }"),
        ],
        (1, []) => [
            ("minus", "The keys that make the axis negative."),
            ("plus", "The keys that make it positive."),
        ]
        .into_iter()
        .filter(|(name, _)| !used.contains(name))
        .map(|(name, doc)| {
            row(name, CompletionKind::Field, "", doc).snippet(format!("{name}: [$0]"))
        })
        .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn project_actions(analysis: &Analysis) -> Vec<Offer> {
    let project = project_world(&analysis.db, analysis.workspace);
    let own = project.namespaces.get("actions");
    let known = own.iter().flat_map(|own| own.children().iter());
    let own: Vec<_> = known
        .filter(|(_, action)| action.origin.is_some())
        .collect();
    let mut rows: Vec<_> = own
        .iter()
        .map(|(name, action)| {
            let mut row = row(
                name.as_str(),
                CompletionKind::Constant,
                "",
                "An action of `project.hor`.",
            );
            row.definition = action.location(&analysis.db, analysis.workspace);
            row
        })
        .collect();
    let more = schema::actions(project.is_3d)
        .map(|(name, _)| name)
        .filter(|name| !own.iter().any(|(there, _)| there == name));
    rows.extend(more.map(|name| {
        row(
            name,
            CompletionKind::Constant,
            "",
            "The engine has keys for it.",
        )
    }));
    rows
}

const SCENE_2D: &str = "scene 2d
settings {
    gravity: (0, -980),
    clear: 0x5c94fc,
}

entity Camera {
    Camera2D view {
        viewport: (480, 270),
    },
}

$0";
const SCENE_3D: &str = "scene 3d
settings {
    gravity: (0, -9.81, 0),
}

entity Camera {
    position: (0, 2, 6),
    Camera3D view {
    },
}

entity Sun {
    rotation: (-50, 30, 0),
    DirectionalLight3D light {
    },
}

$0";
const PREFAB_2D: &str = "prefab 2d
entity ${1:Name} {
    size: (${2:16}, ${3:16}),
    $0
}";
const PREFAB_3D: &str = "prefab 3d
entity ${1:Name} {
    $0
}";

pub(super) fn row(
    label: impl Into<String>,
    kind: CompletionKind,
    detail: impl Into<String>,
    doc: &str,
) -> Offer {
    let mut candidate = Candidate::new(label);
    candidate.kind = kind;
    candidate.detail = Some(detail.into()).filter(|detail| !detail.is_empty());
    candidate.documentation = (!doc.is_empty()).then(|| doc.to_owned());
    Offer {
        candidate,
        definition: None,
    }
}

impl Offer {
    pub(super) fn inserts(mut self, text: impl Into<String>) -> Self {
        self.candidate.insert_text = Some(text.into());
        self
    }

    pub(super) fn snippet(mut self, text: impl Into<String>) -> Self {
        self.candidate.snippet = true;
        self.inserts(text)
    }
}

/// A key with its colon, and with its brackets where it always has some.
fn key_row(&(name, default, doc): &Key) -> Offer {
    let doc = match default {
        "" | "\"\"" | "[]" | "{}" | "none" => doc.to_owned(),
        _ => format!("{doc}\n\nSuch as `{default}`"),
    };
    let row = row(
        name,
        CompletionKind::Field,
        if default.starts_with(['"', '[', '{']) {
            ""
        } else {
            default
        },
        &doc,
    );
    match default {
        "\"\"" => row.snippet(format!("{name}: \"$0\"")),
        "[]" => row.snippet(format!("{name}: [$0]")),
        "{}" => row.snippet(format!("{name}: {{\n    $0\n}}")),
        _ => row.inserts(format!("{name}: ")),
    }
}

/// A group of fields with its brackets.
fn group_row(group: &'static EngineMember) -> Offer {
    let mut row = row(group.name, CompletionKind::Field, "", "").snippet(format!("{}: {{\n    $0\n}}", group.name));
    row.candidate.documentation = field_documentation(group);
    row
}

/// `(0, -980)` or `[(0, 0, 0), (4, 0, 0)]` with a stop at each of its numbers.
fn numbers(value: &str) -> Option<Offer> {
    if !value.starts_with(['(', '[']) {
        return None;
    }
    let (mut text, mut rest, mut stops) = (String::new(), value, 0);
    while let Some(from) = rest.find(|c: char| c.is_ascii_digit() || c == '-') {
        let number = &rest[from..];
        let end = number.find([',', ')', ']']).unwrap_or(number.len());
        stops += 1;
        text.push_str(&format!("{}${{{stops}:{}}}", &rest[..from], &number[..end]));
        rest = &number[end..];
    }
    (stops > 0).then(|| row(value, CompletionKind::Value, "", "").snippet(text + rest))
}

/// Something in brackets that is still open at the caret.
pub(super) struct Frame {
    pub opener: u8,
    /// The tokens in front of the bracket, `entity Hero : prefabs . player`.
    pub header: std::ops::Range<usize>,
    /// Where the line or the entry starts that is being written.
    pub entry: usize,
}

/// The place of the caret, as the tokens in front of it tell it.
pub(super) struct Spot<'a> {
    text: &'a str,
    pub tokens: &'a [hidl_syntax::Token],
    pub frames: Vec<Frame>,
}

impl<'a> Spot<'a> {
    /// Reads the tokens that end before `start`.
    pub fn read(ast: &'a Ast, start: usize) -> Self {
        let text = ast.source();
        let count = ast
            .tokens
            .partition_point(|token| token.span.end <= start && token.kind != TokenKind::Eof);
        let mut place = Self {
            text,
            tokens: &ast.tokens[..count],
            frames: vec![Frame {
                opener: 0,
                header: 0..0,
                entry: 0,
            }],
        };
        for at in 0..count {
            let word = place.word(at);
            let labelled = word == ":" && at > 0 && is_label(place.word(at - 1));
            let open = at > 0 && matches!(ast.tokens[at - 1].span.text(text), Some(":"));
            let line = at > 0
                && text[ast.tokens[at - 1].span.end..ast.tokens[at].span.start].contains('\n');
            // `requires amount > 0` below the head of a function belongs to it, and so does what a line goes on with.
            let goes_on = || match word {
                "&&" | "||" | "=>" => true,
                "requires" | "ensures" => place.words(place.frame().entry..at).contains(&"func"),
                "when" => place.words(place.frame().entry..at).iter().any(|word| matches!(*word, "requires" | "ensures" | "invariant")),
                _ => false,
            };
            let goes_on = line && goes_on();
            let frame = place.frames.last_mut().expect("the file itself");
            if line && !goes_on && !open && !matches!(word, "{" | ":" | ".") {
                frame.entry = at;
            }
            match word {
                "{" | "(" | "[" => {
                    let header = frame.entry..at;
                    place.frames.push(Frame {
                        opener: word.as_bytes()[0],
                        header,
                        entry: at + 1,
                    });
                }
                "}" | ")" | "]" => {
                    let wanted = match word {
                        "}" => b'{',
                        ")" => b'(',
                        _ => b'[',
                    };
                    if let Some(depth) = place
                        .frames
                        .iter()
                        .rposition(|frame| frame.opener == wanted)
                    {
                        place.frames.truncate(depth);
                    }
                    if word == "}" {
                        place.frames.last_mut().expect("the file itself").entry = at + 1;
                    }
                }
                "," | ";" => frame.entry = at + 1,
                ":" if labelled => frame.entry = at + 1,
                // `shape: box size: (1, 1)` is two entries on one line.
                ":" if at > frame.entry + 1 && has_colon(&ast.tokens[frame.entry..at], text) => {
                    frame.entry = at - 1;
                }
                _ => {}
            }
        }
        // The caret is on a line of its own.
        if let Some(last) = place.tokens.last()
            && place.word(count - 1) != ":"
            && !super::places::wants_a_body(&place.words(place.frame().entry..count))
            && text[last.span.end..start].contains('\n')
        {
            place.frames.last_mut().expect("the file itself").entry = count;
        }
        place
    }

    fn word(&self, at: usize) -> &'a str {
        self.tokens[at].span.text(self.text).unwrap_or("")
    }

    pub fn words(&self, range: std::ops::Range<usize>) -> Vec<&'a str> {
        range.map(|at| self.word(at)).collect()
    }

    /// What the bracket belongs to that is around all others here.
    fn outermost(&self) -> Vec<&'a str> {
        self.frames.get(1).map_or_else(Vec::new, |frame| self.words(frame.header.clone()))
    }

    pub fn frame(&self) -> &Frame {
        self.frames.last().expect("the file itself")
    }

    /// What is written of the entry the caret is in. An entry with a value is over, another can follow it.
    pub fn entry(&self) -> Vec<&'a str> {
        let words = self.words(self.frame().entry..self.tokens.len());
        let value = words
            .iter()
            .position(|word| *word == ":")
            .map(|colon| &words[colon + 1..]);
        match (words.first(), value) {
            (Some(&"entity"), _) => words,
            (_, Some([.., last])) if !matches!(*last, "-" | "." | "+") => Vec::new(),
            _ => words,
        }
    }

    /// The keys the block around the caret has already.
    pub fn used(&self, ast: &'a Ast, byte: usize) -> BTreeSet<&'a str> {
        let first = self.frame().header.end + usize::from(self.frame().opener != 0);
        let mut depth = 0;
        let mut used = BTreeSet::new();
        for at in first..ast.tokens.len() {
            match ast.tokens[at].span.text(self.text).unwrap_or("") {
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" if depth == 0 => break,
                "}" | ")" | "]" => depth -= 1,
                ":" if depth == 0 && at > first => {
                    let key = ast.tokens[at - 1].span;
                    if key.end < byte || key.start > byte {
                        used.extend(key.text(self.text));
                    }
                }
                _ => {}
            }
        }
        used
    }
}

/// Whether a `:` behind this word ends a line of a class, as in `public:`.
pub(in crate::analysis) fn is_label(word: &str) -> bool {
    matches!(word, "public" | "internal" | "private")
}

/// Whether an entry has a `:` of its own. Those of parameters stand in brackets.
fn has_colon(tokens: &[hidl_syntax::Token], text: &str) -> bool {
    let mut depth = 0;
    tokens.iter().any(|token| {
        match token.span.text(text) {
            Some("(" | "[" | "{") => depth += 1,
            Some(")" | "]" | "}") => depth -= 1,
            Some(":") => return depth == 0,
            _ => {}
        }
        false
    })
}

/// The name a component gets in a snippet, `body` for a `CharacterBody2D`.
fn usual_name(ty: &str) -> String {
    let ty = ty.trim_end_matches("2D").trim_end_matches("3D");
    match ty {
        "Camera" => return "view".into(),
        "AudioSource" => return "audio".into(),
        "CanvasLayer" => return "canvas".into(),
        _ => {}
    }
    let last = ty
        .rfind(|letter: char| letter.is_ascii_uppercase())
        .unwrap_or(0);
    ty[last..].to_ascii_lowercase()
}

/// Whether a field takes one or more of the project's layers.
fn takes_layers(ty: &str) -> bool {
    matches!(ty.trim_end_matches('?'), "layer" | "layers")
}

/// The kinds of files a field takes the path of, as [`asset_kind`] names them.
fn file_kind(component: &str, field: &str) -> Option<&'static str> {
    Some(match field {
        "asset" => match component {
            "Tilemap2D" => "maps",
            "Sprite2D" | "ParticleEmitter2D" | "ParticleEmitter3D" => "sprites",
            _ => "models",
        },
        "audio" => "audio",
        "font" => "fonts",
        "layout" => "layouts",
        "preset" if component == "EnvironmentVolume3D" => "environments",
        _ if field.ends_with("_map") => "sprites",
        _ => return None,
    })
}

/// How the name of an image ends that is made for this field.
fn map_endings(field: &str) -> &'static [&'static str] {
    match field.trim_end_matches("_map") {
        "normal" => &["_n", "_normal"],
        "orm" => &["_orm", "_arm"],
        "emissive" => &["_e", "_emissive"],
        _ => &[],
    }
}

/// What the caret is inside of, as far as the tokens tell.
enum Block<'a> {
    File,
    Settings,
    Entity(usize),
    Component(&'a str),
    /// The block of a group of fields in a component.
    Group(&'static EngineMember),
    Project,
    /// `run` or `build` in a project.
    Purpose(&'static [Key]),
    /// `options` in one of these.
    Chosen,
    Dependencies,
    Lints,
    Other,
}

/// Everything that is needed to say what can stand somewhere.
struct Desk<'a> {
    analysis: &'a Analysis,
    project: &'a Project,
    path: &'a str,
    ast: &'a Ast,
    is_3d: bool,
    /// Whether the caret is between two quotes.
    quoted: bool,
    /// Whether it is a preset for the environment of a scene.
    is_preset: bool,
}

impl Analysis {
    /// The files of these kinds, as a script writes their paths.
    pub(super) fn files_of_script(&self, path: &str, kinds: &[&str]) -> Vec<Offer> {
        let Ok(file) = self.source(path) else { return vec![] };
        let desk = Desk {
            analysis: self,
            project: project_world(&self.db, self.workspace),
            path,
            ast: &queries::parse(&self.db, file).ast,
            is_3d: self.is_3d(),
            quoted: true,
            is_preset: false,
        };
        kinds.iter().flat_map(|kind| desk.files(kind, "asset")).collect()
    }
}

impl<'a> Desk<'a> {
    fn block(&self, place: &Spot<'a>) -> Block<'a> {
        let frame = place.frame();
        if frame.opener == 0 {
            return Block::File;
        }
        let words = place.words(frame.header.clone());
        match words.as_slice() {
            ["settings"] => Block::Settings,
            ["project"] => Block::Project,
            [name, ":"] => match self.group(place, name) {
                Some(group) => Block::Group(group),
                None => self.in_project(place, name),
            },
            ["prefab" | "scene" | "entity", ..] => {
                match words.iter().position(|word| *word == "entity") {
                    Some(at) if at + 1 < words.len() => Block::Entity(frame.header.start + at + 1),
                    _ => Block::Other,
                }
            }
            [.., ":"] | [] => Block::Other,
            words => self.component(words).map_or(Block::Other, Block::Component),
        }
    }

    /// The type of the component whose block these words begin.
    fn component(&self, words: &[&'a str]) -> Option<&'a str> {
        // A preset has the fields of one.
        if self.is_preset {
            return words.first().filter(|word| **word == "environment").map(|_| "Environment3D");
        }
        let ([.., ty, _] | [ty]) = words else { return None };
        self.project.types.contains_key(*ty).then_some(*ty)
    }

    /// The group of fields behind `name:`, if it stands in a component that has one.
    fn group(&self, place: &Spot<'a>, name: &str) -> Option<&'static EngineMember> {
        let around = place.frames.iter().rev().nth(1)?;
        let component = self.engine(self.component(&place.words(around.header.clone()))?)?;
        component.members.iter().find(|member| member.name == name && member.is_group())
    }

    /// The block behind `name:`, if it is one of a project.
    fn in_project(&self, place: &Spot<'a>, name: &str) -> Block<'a> {
        let around = place.frames.iter().rev().skip(1).map(|frame| place.words(frame.header.clone()));
        let around: Vec<_> = around.collect();
        let is_project = |words: Option<&Vec<&str>>| words.is_some_and(|words| words[..] == ["project"]);
        let is_purpose = |words: &Vec<&str>| matches!(words[..], ["run" | "build", ":"]);
        match name {
            "run" if is_project(around.first()) => Block::Purpose(RUN),
            "build" if is_project(around.first()) => Block::Purpose(BUILD),
            "dependencies" if is_project(around.first()) => Block::Dependencies,
            "lints" if is_project(around.first()) => Block::Lints,
            "options" if is_project(around.get(1)) && around.first().is_some_and(is_purpose) => Block::Chosen,
            _ => Block::Other,
        }
    }

    /// The other packages of the workspace, with the version they have.
    fn packages(&self, used: &BTreeSet<&str>) -> Vec<Offer> {
        let analysis = self.analysis;
        let own = queries::package_root(&analysis.db, analysis.workspace, self.path);
        let packages = queries::packages(&analysis.db, analysis.workspace);
        let others = packages.filter(|(folder, name, _)| *folder != own && !used.iter().any(|key| hidl_syntax::spoken(key) == *name));
        let rows = others.map(|(folder, name, version)| {
            let key = if name.contains(['-', ' ']) { format!("\"{name}\"") } else { name.to_owned() };
            row(name, CompletionKind::Module, folder, "A package of this workspace.").inserts(format!("{key}: {version}"))
        });
        rows.collect()
    }

    /// The options of the project, which it has in a block of its own.
    fn options(&self, used: &BTreeSet<&str>) -> Vec<Offer> {
        let words: Vec<_> = self.ast.tokens.iter().filter_map(|token| token.span.text(self.ast.source())).collect();
        let mut depth = 0;
        let mut offers = Vec::new();
        let mut inside = false;
        for (at, word) in words.iter().enumerate() {
            match *word {
                "{" | "[" | "(" => {
                    inside |= depth == 1 && at > 1 && words[at - 2..at] == ["options", ":"];
                    depth += 1;
                }
                "}" | "]" | ")" => {
                    depth -= 1;
                    inside &= depth > 1;
                }
                ":" if inside && depth == 2 && !used.contains(words[at - 1]) => {
                    let usual = words.get(at + 1).copied().unwrap_or_default();
                    let row = row(words[at - 1], CompletionKind::Field, usual, "An option of the project.");
                    offers.push(row.inserts(format!("{}: ", words[at - 1])));
                }
                _ => {}
            }
        }
        offers
    }

    /// The component of the engine under this name that a document like this one can have.
    fn engine(&self, name: &str) -> Option<&'static Component> {
        let own = if self.is_3d { &D3 } else { &D2 };
        own.component(name)
            .or_else(|| D2.component(name).filter(|_| name == "CanvasLayer"))
    }

    fn quoted(&self, text: &str) -> String {
        if self.quoted {
            text.to_owned()
        } else {
            format!("\"{text}\"")
        }
    }

    fn names(&self, group: &str) -> Vec<Offer> {
        project_names(self.analysis, self.project, group)
    }

    /// The files of a kind, as a document writes their paths.
    fn files(&self, kind: &str, field: &str) -> Vec<Offer> {
        let analysis = self.analysis;
        let root = queries::package_root(&analysis.db, analysis.workspace, self.path);
        let inside = |path: &str| match root {
            "" => Some(path.to_owned()),
            root => path
                .strip_prefix(root)?
                .strip_prefix('/')
                .map(str::to_owned),
        };
        let ending = match kind {
            "layouts" => ".layout.hor",
            "scenes" => ".scene.hor",
            "prefabs" => ".prefab.hor",
            "environments" => ".environment.hor",
            _ => "",
        };
        let mut paths: Vec<_> = if ending.is_empty() {
            let known = analysis.workspace.assets(&analysis.db).iter();
            let known = known.chain(analysis.knowledge.assets.iter().map(|entry| &entry.path));
            // A sprite sheet names images and is used as one, but it is a text and lies with those. So does a painted map.
            let texts = analysis.workspace.files(&analysis.db).keys();
            let ending = match kind {
                "sprites" if !self.is_3d && field == "asset" => Some(".sheet.hor"),
                "maps" if !self.is_3d && field == "asset" => Some(".tiles.hor"),
                _ => None,
            };
            let texts = texts.filter(|path| ending.is_some_and(|ending| path.to_ascii_lowercase().ends_with(ending)));
            known
                .filter(|path| asset_kind(path).is_some_and(|own| own == kind))
                .chain(texts)
                .collect()
        } else {
            let files = analysis.workspace.files(&analysis.db);
            let files = files.iter().filter(|(path, _)| {
                path.to_ascii_lowercase().ends_with(ending) && *path != self.path
            });
            let dimension = |file: &Source| {
                kind != "prefabs" || is_3d_document(&analysis.db, *file) == self.is_3d
            };
            files
                .filter(|(_, file)| dimension(file))
                .map(|(path, _)| path)
                .collect()
        };
        paths.dedup();
        let wanted = map_endings(field);
        let stem = |path: &str| {
            path.rsplit_once('.')
                .map_or(path, |(stem, _)| stem)
                .to_ascii_lowercase()
        };
        let is_map = |path: &str| {
            let stem = stem(path);
            ["_n", "_normal", "_orm", "_arm", "_e", "_emissive"]
                .iter()
                .any(|ending| stem.ends_with(ending))
        };
        // The normal maps come first for a normal map, and last for the image itself.
        paths.sort_by_key(|path| match wanted {
            [] => is_map(path),
            wanted => !wanted.iter().any(|ending| stem(path).ends_with(ending)),
        });
        let rows = paths.into_iter().filter_map(|path| {
            let shown = inside(path)?;
            let doc = if kind == "prefabs" {
                self.what_is_in(path)
            } else {
                String::new()
            };
            let mut row = row(&shown, CompletionKind::File, "", &doc).inserts(self.quoted(&shown));
            row.definition = Some(Location {
                path: path.clone(),
                range: Range::default(),
            });
            Some(row)
        });
        rows.collect()
    }

    /// What a copy of the prefab at `path` gets: its components and what is inside it.
    fn what_is_in(&self, path: &str) -> String {
        const MOST: usize = 8;
        let mut blocks = Vec::new();
        for entity in self
            .project
            .documents
            .get(path)
            .into_iter()
            .flat_map(|roots| roots.values())
        {
            let mut parts: Vec<_> = entity
                .components
                .iter()
                .map(|(name, part)| format!("- `{}` {name}", part.ty))
                .collect();
            let more = parts.len().saturating_sub(MOST);
            parts.truncate(MOST);
            if more > 0 {
                parts.push(format!("- and {more} more"));
            }
            if !parts.is_empty() {
                blocks.push(parts.join("\n"));
            }
            let mut inside: Vec<_> = entity
                .children
                .keys()
                .map(|name| format!("`{name}`"))
                .collect();
            let more = inside.len().saturating_sub(MOST);
            inside.truncate(MOST);
            if more > 0 {
                inside.push(format!("{more} more"));
            }
            if !inside.is_empty() {
                blocks.push(format!("Inside it: {}.", inside.join(", ")));
            }
        }
        blocks.join("\n\n")
    }

    fn prefabs(&self) -> Vec<Offer> {
        if self.quoted {
            return self.files("prefabs", "");
        }
        let (db, workspace) = (&self.analysis.db, self.analysis.workspace);
        let own = self.project.namespaces["prefabs"]
            .children
            .iter()
            .filter_map(|(name, member)| {
                let origin = member.origin.as_ref()?;
                let file = *workspace.files(db).get(&origin.path)?;
                if origin.path == self.path || is_3d_document(db, file) != self.is_3d {
                    return None;
                }
                let doc = self.what_is_in(&origin.path);
                let mut row = row(name, CompletionKind::File, &origin.path, &doc)
                    .inserts(format!("prefabs.{name}"));
                row.definition = member.location(db, workspace);
                Some(row)
            });
        own.collect()
    }

    fn entity_keys(&self, used: &BTreeSet<&str>) -> impl Iterator<Item = Offer> {
        schema::entity_keys(self.is_3d)
            .into_iter()
            .flatten()
            .filter(|key| !used.contains(key.name))
            .map(|key| {
                let mut row = key_row(&(key.name, key.default, key.doc));
                // These are what an entity has when nothing is written.
                if let Some(doc) = &mut row.candidate.documentation {
                    *doc = doc.replace("\n\nSuch as `", "\n\nDefault: `");
                }
                row
            })
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn components(&self) -> Vec<Offer> {
        let mut rows = Vec::new();
        for (name, member) in &self.project.types {
            let doc = match self.engine(name) {
                Some(component) if member.origin.is_none() && schema::not_yet(component.name).is_some() => continue,
                Some(component) => component.doc,
                None if member.origin.is_some() => "",
                None => continue,
            };
            let kind = if member.origin.is_some() {
                "script"
            } else {
                "component"
            };
            let mut row = row(name, CompletionKind::Struct, kind, doc)
                .snippet(format!("{name} ${{1:{}}} {{\n    $0\n}}", usual_name(name)));
            row.definition = member.location(&self.analysis.db, self.analysis.workspace);
            rows.push(row);
        }
        rows
    }

    /// What the prefab of an entity brings along, whose fields can be written with a dot.
    fn inherited(&self, name: usize) -> Vec<Offer> {
        let span = self.ast.tokens[name].span;
        let Some(entity) = self.project.effective.get(&Anchor::new(self.path, span)) else {
            return Vec::new();
        };
        let written: BTreeSet<_> = document_tree(
            &self.analysis.db,
            self.analysis.source(self.path).expect("indexed file"),
        )
        .iter()
        .flat_map(|tree| {
            let mut all = Vec::new();
            collect_authored_entities(&tree.entities, &mut all);
            all
        })
        .filter(|entity| entity.name.span == span)
        .flat_map(|entity| {
            let children = entity.children.iter().map(|child| child.name.name.as_str());
            children.chain(entity.components.iter().map(|part| part.name.name.as_str()))
        })
        .collect();
        let children = entity
            .children
            .iter()
            .map(|(name, child)| (name.clone(), child.as_member()));
        let parts = entity
            .components
            .iter()
            .map(|(name, part)| (name.clone(), part.clone()))
            .chain(children);
        let rows = parts
            .filter(|(name, _)| !written.contains(name.as_str()))
            .map(|(name, member)| {
                let name = if identifier(&name) {
                    name
                } else {
                    super::quoted(&name)
                };
                let mut row = row(
                    name,
                    receiver::world_kind(member.kind),
                    &member.ty,
                    "From its prefab. What is written here wins.",
                );
                row.definition = member.location(&self.analysis.db, self.analysis.workspace);
                row
            });
        rows.collect()
    }

    fn fields(&self, component: &str, used: &BTreeSet<&str>) -> Vec<Offer> {
        let Some(ty) = self.project.types.get(component) else {
            return Vec::new();
        };
        let rows = |name: &str, member: &Member| {
            let row = row(name, CompletionKind::Field, &member.ty, "");
            // A path starts in its quotes, where the files are offered.
            let path = matches!(member.ty.as_str(), "text" | "asset")
                && file_kind(component, name).is_some();
            let mut row = match path {
                true => row.snippet(format!("{name}: \"$0\"")),
                false => row.inserts(format!("{name}: ")),
            };
            row.candidate.ty = Some(member.ty.clone());
            row.candidate.documentation = match (member.engine, &member.origin) {
                (Some(engine), _) => field_documentation(engine),
                (None, Some(origin)) => self.script_documentation(origin),
                (None, None) => None,
            };
            row.definition = member.location(&self.analysis.db, self.analysis.workspace);
            row
        };
        if let Some(engine) = self.engine(component).filter(|_| ty.origin.is_none()) {
            // A group begins with its brackets, and in the order of the table as everything here. `enabled`, which every one
            // has, comes after what makes it special.
            let known = engine
                .members
                .iter()
                .filter(|member| !member.default.is_empty() && !used.contains(member.name))
                .filter(|member| !self.is_preset || hidl_compiler::environments::takes(member.name));
            let (always, own): (Vec<&EngineMember>, Vec<_>) =
                known.partition(|member| member.name == "enabled");
            let known = own.into_iter().chain(always);
            return known
                .filter_map(|member| match member.is_group() {
                    true => Some(group_row(member)),
                    false => Some(rows(member.name, ty.children.get(member.name)?)),
                })
                .collect();
        }
        // Its `entity` comes from the engine, and no document says it.
        let own = ty.children.iter().filter(|(name, member)| {
            member.kind == WorldKind::Field && member.origin.is_some() && !used.contains(name.as_str())
        });
        // As the script has them, and not by the alphabet.
        let mut own: Vec<_> = own.collect();
        own.sort_by_key(|(_, member)| member.origin.as_ref().map(|origin| origin.span.start));
        own.into_iter()
            .map(|(name, member)| rows(name, member))
            .collect()
    }

    /// The fields in the block of a group.
    fn fields_of_group(&self, group: &'static EngineMember, used: &BTreeSet<&str>) -> Vec<Offer> {
        let free = group.members.iter().filter(|member| !member.default.is_empty() && !used.contains(member.name));
        let rows = free.map(|member| {
            let row = row(member.name, CompletionKind::Field, member.ty, "");
            let path = matches!(member.ty, "text" | "asset") && file_kind(group.ty, member.name).is_some();
            let mut row = match path {
                true => row.snippet(format!("{}: \"$0\"", member.name)),
                false => row.inserts(format!("{}: ", member.name)),
            };
            row.candidate.ty = Some(member.ty.to_owned());
            row.candidate.documentation = field_documentation(member);
            row
        });
        rows.collect()
    }

    /// What a script says about one of its fields: the comment in front of it, and its value when nobody sets it.
    fn script_documentation(&self, origin: &Anchor) -> Option<String> {
        let db = &self.analysis.db;
        let file = *self.analysis.workspace.files(db).get(&origin.path)?;
        let (comment, value) = semantic::declared(db, file, origin.span);
        let value = value
            .filter(|value| !value.contains('\n'))
            .map(|value| format!("Default: `{value}`"));
        let parts: Vec<_> = comment.into_iter().chain(value).collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }

    /// The values a field of a component can have, where they can be counted or shown.
    fn field_values(&self, component: &str, key: &str) -> Vec<Offer> {
        let engine = self.engine(component).filter(|_| {
            self.project
                .types
                .get(component)
                .is_none_or(|ty| ty.origin.is_none())
        });
        let member =
            engine.and_then(|component| component.members.iter().find(|member| member.name == key));
        if let Some(member) = member {
            return self.values_of(component, key, Some(member), member.ty);
        }
        let own = self.project.fields.get(component).and_then(|place| place.children.get(key));
        own.map_or_else(Vec::new, |place| self.values_of(component, key, None, &place.ty))
    }

    /// The values that `key` of `component` can have, a field of the type `ty`.
    fn values_of(&self, component: &str, key: &str, member: Option<&'static EngineMember>, ty: &str) -> Vec<Offer> {
        if let Some(group) = member.filter(|member| member.is_group()) {
            // Its brackets with a line for its first field in them.
            let first = group.first_of_group();
            let text = format!("{{\n    {first}: $0\n}}");
            return vec![row("{ }", CompletionKind::Snippet, "", group.doc).snippet(text)];
        }
        let bare = ty.trim_end_matches('?');
        let chosen = member.is_some_and(|member| !member.values.is_empty())
            || self.project.declared.enums.contains_key(bare)
            || takes_layers(ty)
            || matches!(bare, "tag" | "tags");
        if chosen && self.quoted {
            // One of the known names has no quotes.
            return Vec::new();
        }
        if let Some(member) = member.filter(|member| !member.values.is_empty()) {
            return member
                .values
                .iter()
                .map(|&value| {
                    let default = value == member.default;
                    let row = row(
                        value,
                        CompletionKind::EnumMember,
                        if default { "default" } else { "" },
                        member.doc,
                    );
                    row
                })
                .collect();
        }
        if let Some(cases) = self.project.declared.enums.get(bare) {
            let with_values = &self.project.declared.cases_with_values;
            return cases
                .iter()
                .filter(|&case| !with_values.contains(&(bare.to_owned(), case.clone())))
                .map(|case| row(case, CompletionKind::EnumMember, bare, ""))
                .collect();
        }
        if takes_layers(ty) {
            let mut rows = self.names("layers");
            if ty == "layers" {
                rows.push(row("all", CompletionKind::Constant, "", "Every layer."));
            }
            return rows;
        }
        if matches!(bare, "tag" | "tags") {
            return self.names("tags");
        }
        if matches!(bare, "text" | "asset")
            && let Some(kind) = file_kind(component, key)
        {
            return self.files(kind, key);
        }
        if bare == "asset" {
            return ["sprites", "audio", "models", "maps", "fonts"]
                .iter()
                .flat_map(|kind| self.files(kind, key))
                .collect();
        }
        if bare == "Prefab" {
            return self.prefabs();
        }
        let default = member.map_or("", |member| member.default);
        self.value(bare, default)
    }

    /// `true` and `false`, or the shape of a value: a vector or a color.
    fn value(&self, ty: &str, default: &str) -> Vec<Offer> {
        if self.quoted {
            return Vec::new();
        }
        match ty {
            "bool" => {
                // Somebody who writes it down mostly wants what it isn't already.
                let words = if default == "true" {
                    ["false", "true"]
                } else {
                    ["true", "false"]
                };
                words
                    .iter()
                    .map(|&word| {
                        row(
                            word,
                            CompletionKind::Constant,
                            if word == default { "default" } else { "" },
                            "",
                        )
                    })
                    .collect()
            }
            "color" => {
                let doc = "Red, green and blue in two digits each, as on the web.";
                vec![row("0xffffff", CompletionKind::Color, "color", doc)]
            }
            _ => {
                let shape = match ty {
                    _ if default.starts_with('(') => default,
                    "vec2" => "(0, 0)",
                    "vec3" => "(0, 0, 0)",
                    "vec4" => "(0, 0, 0, 0)",
                    "list<vec3>" => "[(0, 0, 0), (4, 0, 0)]",
                    "list<float>" => "[1]",
                    _ => return Vec::new(),
                };
                numbers(shape).into_iter().collect()
            }
        }
    }

    fn entity_values(&self, key: &str) -> Vec<Offer> {
        match key {
            "layer" => self.names("layers"),
            "tags" => self.names("tags"),
            "enabled" => self.value("bool", "true"),
            "locked" => self.value("bool", "false"),
            "spatial" => vec![row(
                "none",
                CompletionKind::EnumMember,
                "",
                "It has no place in the world.",
            )],
            _ => {
                let known = schema::entity_keys(self.is_3d).into_iter().flatten().find(|known| known.name == key);
                match known {
                    Some(known) if !known.values.is_empty() => {
                        known.values.iter().map(|&name| row(name, CompletionKind::EnumMember, "", "")).collect()
                    }
                    known => known.and_then(|known| numbers(known.default)).into_iter().collect(),
                }
            }
        }
    }

    /// The start of a file, or what can follow an entity.
    fn top(&self, entry: &[&str], started: bool) -> Vec<Offer> {
        let snippet = |label: &str, text: &str, doc: &str| {
            row(label, CompletionKind::Snippet, "", doc).snippet(text)
        };
        match entry {
            [] if !started => {
                let scenes = [
                    snippet("scene 2d", SCENE_2D, "A 2D scene with a camera."),
                    snippet(
                        "scene 3d",
                        SCENE_3D,
                        "A 3D scene with a camera and a sun. `at` has three numbers in it.",
                    ),
                ];
                let prefabs = [
                    snippet(
                        "prefab 2d",
                        PREFAB_2D,
                        "An entity that scenes and scripts can make copies of.",
                    ),
                    snippet(
                        "prefab 3d",
                        PREFAB_3D,
                        "An entity of a 3D world that scenes and scripts can make copies of.",
                    ),
                ];
                if self.path.to_ascii_lowercase().ends_with(".prefab.hor") {
                    prefabs.into_iter().collect()
                } else {
                    scenes.into_iter().collect()
                }
            }
            [] => {
                let entity = if self.is_3d {
                    "entity ${1:Name} {\n    position: (${2:0}, ${3:0}, ${4:0}),\n    $0\n}"
                } else {
                    "entity ${1:Name} {\n    position: (${2:0}, ${3:0}),\n    $0\n}"
                };
                let mut rows = vec![
                    snippet(
                        "entity",
                        entity,
                        "A thing in the world, with components that make it something.",
                    ),
                    snippet(
                        "entity from a prefab",
                        "entity ${1:Name}: prefabs.$0",
                        "A copy of a prefab. What is written in its brackets wins over the prefab.",
                    ),
                ];
                if !has_word(self.ast, "settings")
                    && self.path.to_ascii_lowercase().ends_with(".scene.hor")
                {
                    rows.push(snippet(
                        "settings",
                        "settings {\n    $0\n}",
                        "The gravity, the color behind everything and the tick rate.",
                    ));
                }
                rows
            }
            ["scene" | "prefab"] => vec![
                row(
                    "2d",
                    CompletionKind::Keyword,
                    "",
                    "Places have two numbers.",
                ),
                row(
                    "3d",
                    CompletionKind::Keyword,
                    "",
                    "Places have three numbers.",
                ),
            ],
            [.., "entity", _, ":"] => self.prefabs(),
            _ => Vec::new(),
        }
    }

    fn settings(&self, entry: &[&str], used: &BTreeSet<&str>) -> Vec<Offer> {
        let mut keys = schema::settings(self.is_3d).iter().map(|member| (member.name, member.default, member.doc));
        match entry {
            [] => keys.filter(|(name, ..)| !used.contains(name)).map(|key| key_row(&key)).collect(),
            ["clear", ":"] => self.value("color", ""),
            [key, ":"] => keys
                .find(|(name, ..)| name == key)
                .and_then(|(_, default, _)| numbers(default))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn manifest(&self, entry: &[&str], used: &BTreeSet<&str>) -> Vec<Offer> {
        let words = |words: &[Key]| {
            words
                .iter()
                .map(|&(name, _, doc)| row(name, CompletionKind::EnumMember, "", doc))
                .collect::<Vec<_>>()
        };
        match entry {
            [] => PROJECT
                .iter()
                .filter(|(name, ..)| !used.contains(name))
                .map(key_row)
                .collect(),
            ["typing", ":"] => words(TYPING),
            ["uses", ":"] => words(USES),
            ["entry_scene", ":"] => self.files("scenes", ""),
            ["entry", ":"] => self.mains(),
            _ => Vec::new(),
        }
    }

    /// The `main` functions of the project with their namespaces.
    fn mains(&self) -> Vec<Offer> {
        let analysis = self.analysis;
        let root = queries::package_root(&analysis.db, analysis.workspace, self.path);
        let files = analysis.workspace.files(&analysis.db).iter();
        let mut rows = Vec::new();
        for (path, &file) in files.filter(|(path, _)| path.starts_with(root)) {
            let ast = &queries::parse(&analysis.db, file).ast;
            let main = ast.nodes[ast.root].children.iter().find(|&&id| {
                ast.nodes[id].kind == N::Function && super::name(ast, id) == Some("main")
            });
            if let Some(&main) = main
                && let Some(namespace) = catalogue::extract_namespace(ast)
            {
                let mut row = row(
                    format!("{namespace}.main"),
                    CompletionKind::Function,
                    path,
                    "",
                )
                .inserts(format!("{namespace}.main"));
                row.definition = ast.nodes[main]
                    .name
                    .map(|span| queries::location(&analysis.db, file, span));
                rows.push(row);
            }
        }
        rows
    }
}

pub(super) fn has_word(ast: &Ast, word: &str) -> bool {
    ast.tokens
        .iter()
        .any(|token| token.span.text(ast.source()) == Some(word))
}

/// What a document has to know about a field of the engine. That scripts can only read it doesn't matter here.
pub(super) fn field_documentation(member: &'static EngineMember) -> Option<String> {
    let mut parts = Vec::new();
    if !member.doc.is_empty() {
        parts.push(member.doc.to_owned());
    }
    if !member.values.is_empty() {
        parts.push(format!("One of {}.", member.values.join(", ")));
    }
    if member.is_group() {
        parts.push(super::in_group(member));
    } else if !matches!(member.default, "" | "\"\"") {
        parts.push(format!("Default: `{}`", member.default));
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// Whether the caret is behind `key:` of an object that is written there, where a value follows and not a type.
pub(in crate::analysis) fn is_value_of_object(ast: &Ast, start: usize) -> bool {
    let spot = Spot::read(ast, start);
    let header = spot.words(spot.frame().header.clone());
    let object = matches!(
        header.last(),
        None | Some(&("=" | ":" | "=>" | "return" | "??" | "(" | ","))
    );
    spot.frame().opener == b'{' && object && matches!(spot.entry().as_slice(), [_, ":"])
}

/// Whether the caret is behind the name of an argument, as in `spawn(prefabs.guard, at: |)`, where a value follows and
/// not a type.
pub(in crate::analysis) fn is_value_of_argument(ast: &Ast, start: usize) -> bool {
    let spot = Spot::read(ast, start);
    let header = spot.words(spot.frame().header.clone());
    // The parameters of a lambda stand behind no name.
    let has_callee = header.last().is_some_and(|word| {
        let is_word = word.starts_with(|letter: char| letter.is_alphabetic() || letter == '_');
        matches!(*word, ")" | "]" | ">") || is_word && !matches!(*word, "return" | "async" | "thread")
    });
    let declares = |word: &&str| matches!(*word, "func" | "on" | "event" | "class" | "behaviour" | "component" | "struct");
    let around = spot.frames.iter().rev().nth(1).map_or_else(Vec::new, |frame| spot.words(frame.header.clone()));
    let is_call = has_callee && !header.iter().any(declares) && !around.contains(&"union");
    spot.frame().opener == b'(' && is_call && matches!(spot.entry().as_slice(), [_, ":"])
}

/// The text the caret is in, without its quotes. All of it is replaced by what is chosen.
pub(super) fn between_quotes(ast: &Ast, byte: usize) -> Option<(usize, usize)> {
    ast.tokens.iter().find_map(|token| {
        let written = token.span.text(ast.source())?;
        let closed = written.len() > 1 && written.ends_with('"');
        let end = token.span.end - usize::from(closed);
        let inside = written.starts_with('"') && token.span.start < byte && byte <= end;
        inside.then_some((token.span.start + 1, if closed { end } else { byte }))
    })
}

impl Analysis {
    /// What can be written at `byte` of a scene, a prefab or a `project.hor`. `None` where the general suggestions
    /// know better: after a dot, and in the code of a `project.hor`.
    pub(in crate::analysis) fn document_offers(
        &self,
        path: &str,
        byte: usize,
        start: usize,
    ) -> Option<Offers> {
        let document = queries::is_document(path);
        let manifest = path == "project.hor" || path.ends_with("/project.hor");
        let is_preset = hidl_compiler::environments::is_preset(path);
        if !document && !manifest && !is_preset {
            return None;
        }
        let file = self.source(path).ok()?;
        let ast = &queries::parse(&self.db, file).ast;
        let text = ast.source();
        let (quoted, start, end) =
            between_quotes(ast, byte).map_or((false, start, byte), |(from, to)| (true, from, to));
        let place = Spot::read(ast, if quoted { start - 1 } else { start });
        let words = |frame: &Frame| place.words(frame.header.clone());
        if manifest
            && let Some(at) = place
                .frames
                .iter()
                .position(|frame| words(frame) == ["actions", ":"])
        {
            let is_3d = project_world(&self.db, self.workspace).is_3d;
            let offers = action_keys(&place, at, &place.used(ast, byte), is_3d);
            return Some(Offers { start, end, offers });
        }
        // What a preset builds on isn't the preset itself, which only the list below knows.
        let is_base = is_preset && place.frames.len() == 1;
        if !quoted
            && !is_base
            && (text[..start].ends_with('@')
                || place
                    .tokens
                    .last()
                    .is_some_and(|last| last.span.text(text) == Some(".")))
        {
            return None;
        }
        let project = project_world(&self.db, self.workspace);
        let desk = Desk {
            analysis: self,
            project,
            path,
            ast,
            is_3d: is_preset || is_3d_document(&self.db, file),
            quoted,
            is_preset,
        };
        // Behind the `:` stands the preset that this one builds on, with its dot or without.
        if is_base {
            let offers = match place.words(0..place.tokens.len()).as_slice() {
                [] => {
                    let text = format!("environment ${{1:{}}} {{\n    fog: {{ density: ${{2:0.05}} }},\n    $0\n}}", presets::usual_name(path));
                    vec![row("environment", CompletionKind::Snippet, "", "A preset for the environment of a scene.").snippet(text)]
                }
                ["environment", _, ":", rest @ ..] if matches!(rest, [] | ["environments", "."]) => {
                    let own = key(path, hidl_compiler::environments::ENDING);
                    let others = desk.names("environments").into_iter().filter(|offer| Some(&*offer.candidate.label) != own.as_deref());
                    let front = if rest.is_empty() { "environments." } else { "" };
                    let whole = |offer: Offer| {
                        let text = format!("{front}{}", offer.candidate.label);
                        offer.inserts(text)
                    };
                    others.map(whole).collect()
                }
                _ => vec![],
            };
            return Some(Offers { start, end, offers });
        }
        // In a list it is the key in front of the list that counts.
        let mut depth = place.frames.len() - 1;
        let mut entry = place.entry();
        let mut taken = BTreeSet::new();
        if place.frames[depth].opener == b'[' {
            let header = place.words(place.frames[depth].header.clone());
            let [
                "layers" | "tags" | "uses" | "allow_loose" | "layer" | "mask",
                ":",
            ] = header.as_slice()
            else {
                return Some(Offers {
                    start,
                    end,
                    offers: Vec::new(),
                });
            };
            let items = place.words(place.frames[depth].header.end + 1..place.tokens.len());
            taken.extend(items);
            entry = header;
            depth -= 1;
        } else if place.frames[depth].opener == b'(' {
            return Some(Offers {
                start,
                end,
                offers: Vec::new(),
            });
        }
        let in_list = depth + 1 != place.frames.len();
        let place = Spot {
            frames: place.frames.into_iter().take(depth + 1).collect(),
            ..place
        };
        let used = place.used(ast, byte);
        let mut offers = match desk.block(&place) {
            Block::File if manifest => {
                if !entry.is_empty() || has_word(ast, "project") {
                    return None;
                }
                let text = "project {\n    name: \"${1:Name}\",\n    namespace: ${2:Name},\n    version: 0.1.0,\n    typing: \
                            checked,\n    $0\n}";
                vec![
                    row(
                        "project",
                        CompletionKind::Snippet,
                        "",
                        "What the project is called and how it starts.",
                    )
                    .snippet(text),
                ]
            }
            Block::File => {
                let started = !place.tokens.is_empty();
                desk.top(&entry, started)
            }
            Block::Settings => desk.settings(&entry, &used),
            Block::Project if in_list => match entry.first() {
                Some(&"uses") => desk.manifest(&["uses", ":"], &used),
                _ => Vec::new(),
            },
            Block::Project => desk.manifest(&entry, &used),
            Block::Purpose(fields) => match entry.as_slice() {
                [] => fields.iter().filter(|(name, ..)| !used.contains(name)).map(key_row).collect(),
                ["code", ":"] => CODES.iter().map(|&(name, _, doc)| row(name, CompletionKind::EnumMember, "", doc)).collect(),
                [name, ":"] => {
                    let usual = fields.iter().find(|field| field.0 == *name).map_or("", |field| field.1);
                    if matches!(usual, "true" | "false") { desk.value("bool", usual) } else { Vec::new() }
                }
                _ => Vec::new(),
            },
            Block::Chosen if entry.is_empty() => desk.options(&used),
            Block::Chosen => Vec::new(),
            Block::Dependencies if entry.is_empty() => desk.packages(&used),
            Block::Dependencies => Vec::new(),
            Block::Lints => match entry.as_slice() {
                [] => {
                    let free = LINTS.iter().filter(|(code, _)| !used.contains(code));
                    free.map(|&(code, doc)| key_row(&(code, "", doc))).collect()
                }
                [_, ":"] => LEVELS.iter().map(|&(name, _, doc)| row(name, CompletionKind::EnumMember, "", doc)).collect(),
                _ => Vec::new(),
            },
            Block::Entity(name) => match entry.as_slice() {
                [] => {
                    let mut rows = desk.inherited(name);
                    let copied = !rows.is_empty();
                    rows.extend(desk.entity_keys(&used));
                    rows.extend(desk.components());
                    rows.extend(
                        desk.top(&[], true)
                            .into_iter()
                            .filter(|row| row.candidate.label != "settings"),
                    );
                    if copied {
                        let doc = "Takes something away that the prefab has.";
                        rows.push(
                            row("remove", CompletionKind::Keyword, "", doc).inserts("remove "),
                        );
                    }
                    rows
                }
                ["remove"] => desk.inherited(name),
                ["entity", _, ":"] => desk.prefabs(),
                [key, ":"] => desk.entity_values(key),
                _ => Vec::new(),
            },
            Block::Component(ty) => match entry.as_slice() {
                [] => desk.fields(ty, &used),
                [key, ":"] => desk.field_values(ty, key),
                _ => Vec::new(),
            },
            Block::Group(group) => match entry.as_slice() {
                [] => desk.fields_of_group(group, &used),
                [key, ":"] => {
                    let member = group.members.iter().find(|member| member.name == *key);
                    member.map_or_else(Vec::new, |member| desk.values_of(group.ty, key, Some(member), member.ty))
                }
                _ => Vec::new(),
            },
            // Functions beside the project have the names of the language in them, and nothing in its brackets has.
            Block::Other if manifest && place.outermost().first() != Some(&"project") => return None,
            Block::Other => Vec::new(),
        };
        if quoted && entry.is_empty() {
            offers.clear();
        }
        offers.retain(|offer| !taken.contains(offer.candidate.label.as_str()));
        // What closes itself has the comma after it that every entry in brackets has.
        if (document || is_preset)
            && entry.is_empty()
            && place.frame().opener != 0
            && !text[end..].trim_start().starts_with(',')
        {
            for candidate in offers.iter_mut().map(|offer| &mut offer.candidate) {
                if candidate.snippet
                    && let Some(text) = &mut candidate.insert_text
                    && text.ends_with(['}', ']', '"'])
                {
                    text.push(',');
                }
            }
        }
        Some(Offers { start, end, offers })
    }
}
