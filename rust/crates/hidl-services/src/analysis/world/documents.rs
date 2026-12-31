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
    ("allow", "", "Not reported."),
    ("warn", "", "Reported as a warning. The program still runs."),
    ("deny", "", "Reported as an error."),
];
const PROJECT: &[Key] = &[
    ("name", "\"\"", "The name of the project."),
    ("namespace", "", "The root namespace of the scripts."),
    (
        "version",
        "0.1.0",
        "Version as major, minor and patch. Increase major for breaking changes.",
    ),
    (
        "entry",
        "",
        "The entry point of a program, for example `Game.main`.",
    ),
    ("entry_scene", "\"\"", "The first scene of a game."),
    (
        "typing",
        "checked",
        "How strictly types are checked in scripts.",
    ),
    (
        "allow_loose",
        "[]",
        "Namespaces that stay loosely typed when `typing` is `strict`.",
    ),
    (
        "layers",
        "[]",
        "Draw order and collision layers, from back to front.",
    ),
    ("tags", "[]", "Tags to identify entities."),
    (
        "actions",
        "{}",
        "Input actions and their keys, for example `map: [M, Pad.Y]`. Scripts read them with `input`.",
    ),
    ("dependencies", "{}", "Packages this project depends on."),
    (
        "options",
        "{}",
        "Build options. Read them with `@if(config.name)`.",
    ),
    ("run", "{}", "Settings for running and debugging the project in the editor."),
    ("build", "{}", "Settings for published builds."),
    (
        "lints",
        "{}",
        "Severity of a warning by its code: `allow`, `warn` or `deny`.",
    ),
    (
        "keep",
        "[]",
        "Files to publish even if no script or scene refers to them.",
    ),
    ("authors", "\"\"", "Person or organization that publishes the project"),
    (
        "save_folder",
        "\"\"",
        "The folder for saved games. The default depends on `name` and `authors`, so set it before you change either.",
    ),
    ("loading_screen", "true", "Whether a game shows a loading screen until its 3D scene has loaded."),
    ("fixed_update_budget_share", "0.5", "Share of the real frame interval available for fixed ticks. Set to 0 to disable the time limit."),
    ("loading_image", "\"\"", "The image on the loading screen, in place of the Horizon logo. PNG, JPEG or Aseprite."),
    ("loading_color", "\"\"", "The background color of the loading screen, for example \"#101014\"."),
    (
        "simulate_ahead",
        "true",
        "Whether a game simulates the next frame while the last one is rendered. Raises the frame rate of CPU-bound games and adds up to one frame of input delay. The default is `false`.",
    ),
    (
        "fullscreen",
        "true",
        "Whether a game starts in full screen. `set_fullscreen` in a script switches while the game runs. The default is `false`.",
    ),
    ("soft_motion", "true", "Whether animated characters use soft motion at startup. The default is true. Scripts can change it with `pipeline3d.soft_motion`."),
    ("uses", "[]", "System access the program requires."),
    (
        "rust_plugins",
        "[]",
        "Rust plugins of the project.",
    ),
    // What Hex writes for its own window.
    (
        "icon",
        "\"\"",
        "Only used by the project window of Hex. The project image.",
    ),
    (
        "theme",
        "\"\"",
        "Only used by the project window of Hex. The colors of the program's windows.",
    ),
    (
        "assets",
        "\"\"",
        "Only used by the project window of Hex. Asset folders. Files of a game are found automatically, `keep` adds more.",
    ),
    (
        "locales",
        "\"\"",
        "Only used by the project window of Hex. The folder with translations.",
    ),
    (
        "capabilities",
        "{}",
        "Only used by the project window of Hex. Permissions of the program. The program itself uses `uses`.",
    ),
    (
        "window",
        "{}",
        "Only used by the project window of Hex. Size and title of the first window. The script's own window settings apply.",
    ),
];
/// The fields of the block `run`.
const RUN: &[Key] = &[
    ("history", "30s", "How far back a running game can be rewound. `0s` turns recording off. Scripts then can't be repaired while the game runs, and errors may not show variables."),
    ("history_memory", "256", "Memory limit for rewinding, in megabytes. Applies together with `history`."),
    ("snapshots", "true", "Whether snapshots of the running game can be saved and loaded."),
    ("test_limit", "60s", "Time limit of a test, in real time and game time. A test that takes longer fails."),
    CHOSEN,
    CODE,
];
/// The fields of the block `build`.
const BUILD: &[Key] = &[
    ("debug", "false", "Build for testers. Sets `profile.debug` to `true` and keeps debug drawing."),
    ("deny_warnings", "false", "Treats warnings as errors."),
    CHOSEN,
    CODE,
];
const CHOSEN: Key = ("options", "{}", "Overrides the `options` of the project.");
const CODE: Key = ("code", "machine", "How scripts are executed. Only change this to check for a compiler error.");
const CODES: &[Key] = &[
    ("machine", "", "Compiled to native code."),
    ("interpreted", "", "Interpreted, which is many times slower."),
];
const TYPING: &[Key] = &[
    ("checked", "", "Types are checked where they are known."),
    (
        "strict",
        "",
        "Every declaration needs a type. Unknown names are errors.",
    ),
    ("loose", "", "Types are optional."),
];
const USES: &[Key] = &[
    ("fs", "", "Read and write files."),
    ("net", "", "Use the network."),
    ("process", "", "Start other programs."),
    ("env", "", "Read environment variables."),
    ("clock", "", "Read the current time."),
    ("entropy", "", "Generate cryptographically secure random numbers."),
    ("ui", "", "Open windows."),
    ("sys", "", "Read system information."),
    ("ffi", "", "Call native libraries."),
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
            .map(|name| key(format!("Mouse.{name}"), "A mouse button."));
        let pad = schema::PAD
            .iter()
            .map(|name| key(format!("Pad.{name}"), "A gamepad button."));
        return keys.chain(mouse).chain(pad).collect();
    }
    match (inside, place.entry().as_slice()) {
        (0, []) => schema::actions(is_3d)
            .filter(|(name, keys)| !keys.is_empty() && !used.contains(name))
            .map(|(name, keys)| {
                let doc = "The engine has default keys for this action. Add your own to replace them.";
                row(name, CompletionKind::Constant, "", doc).inserts(format!("{name}: {keys}"))
            })
            .collect(),
        (0, [_, ":"]) => vec![
            row(
                "[ ]",
                CompletionKind::Snippet,
                "",
                "All keys for this action.",
            )
            .snippet("[$0]"),
            row(
                "{ minus, plus }",
                CompletionKind::Snippet,
                "",
                "The keys for both directions of an axis.",
            )
            .snippet("{ minus: [$1], plus: [$2] }"),
        ],
        (1, []) => [
            ("minus", "The keys for the negative direction."),
            ("plus", "The keys for the positive direction."),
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
                "An action from `project.hor`.",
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
            "The engine has default keys for it.",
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
        _ => format!("{doc}\n\nExample: `{default}`"),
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
        "groom" => "grooms",
        "lut" => "tables",
        "mesh" if component == "BlockMesh3D" => "blocks",
        "baked" if matches!(component, "Breakable3D" | "Cut3D") => "models",
        "model" if component == "Cut3D" => "models",
        "interior" if matches!(component, "Breakable3D" | "Cut3D") => "sprites",
        "preset" if component == "EnvironmentVolume3D" => "environments",
        "material" if matches!(component, "Material3D" | "Material3D.layer") => "materials",
        "garment" => "garments",
        _ if component == "Material3D.maps" => "sprites",
        "normal" | "roughness" if component == "Material3D.detail" => "sprites",
        "mask" if component == "Material3D.layer" => "sprites",
        "scene" if component == "Area3D" => "scenes",
        "biome" if component == "Landscape3D" => "prefabs",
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
    /// What the file is a preset for, if it is one.
    preset: Option<PresetKind>,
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
            preset: None,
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
            [] => self.item(place).map_or(Block::Other, Block::Group),
            [.., ":"] => Block::Other,
            words => self.component(words).map_or(Block::Other, Block::Component),
        }
    }

    /// The type of the component whose block these words begin.
    fn component(&self, words: &[&'a str]) -> Option<&'a str> {
        // A preset has the fields of one.
        if let Some(kind) = self.preset {
            return words.first().filter(|word| **word == kind.word()).map(|_| kind.component());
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

    /// The list around a block without a name, if it is one of blocks, as `effects: [{ }]` in the group `wear`.
    fn item(&self, place: &Spot<'a>) -> Option<&'static EngineMember> {
        let mut around = place.frames.iter().rev().skip(1).map(|frame| place.words(frame.header.clone()));
        let (list, group, component) = (around.next()?, around.next()?, around.next()?);
        let ([list, ":"], [group, ":"]) = (&list[..], &group[..]) else { return None };
        let component = self.engine(self.component(&component)?)?;
        let group = component.members.iter().find(|member| member.name == *group && member.is_group())?;
        group.members.iter().find(|member| member.name == *list && member.is_listed())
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
            row(name, CompletionKind::Module, folder, "A package in this workspace.").inserts(format!("{key}: {version}"))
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
                    let row = row(words[at - 1], CompletionKind::Field, usual, "A project option.");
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
            "environments" => PresetKind::Environment.ending(),
            "materials" => PresetKind::Material.ending(),
            "garments" => ".garment.hor",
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
                blocks.push(format!("Contains: {}.", inside.join(", ")));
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
                    *doc = doc.replace("\n\nExample: `", "\n\nDefault: `");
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
                    "Inherited from the prefab. Values set here override it.",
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
                .filter(|member| self.preset.is_none_or(|kind| hidl_compiler::presets::takes(kind, member.name)));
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
        if let Some(list) = member.filter(|member| member.is_listed()) {
            let first = list.members.first().map_or("", |member| member.name);
            return vec![row("[ ]", CompletionKind::Snippet, list.ty, list.doc).snippet(format!("[\n    {{ {first}: $0 }},\n]"))];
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
                rows.push(row("all", CompletionKind::Constant, "", "All layers."));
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
                let doc = "Red, green and blue as two hexadecimal digits each.";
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
            "loading" => [
                ("auto", "Static objects are loaded near the camera, everything else is always loaded."),
                ("always", "It is loaded wherever the camera is."),
                ("near", "It is loaded with the cell it is in."),
            ]
            .into_iter()
            .map(|(name, doc)| row(name, CompletionKind::EnumMember, "", doc))
            .collect(),
            "spatial" => vec![row(
                "none",
                CompletionKind::EnumMember,
                "",
                "It has no position in the world.",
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
                        "A 3D scene with a camera and a sun. Positions have three numbers.",
                    ),
                ];
                let prefabs = [
                    snippet(
                        "prefab 2d",
                        PREFAB_2D,
                        "A 2D entity that scenes and scripts can create copies of.",
                    ),
                    snippet(
                        "prefab 3d",
                        PREFAB_3D,
                        "A 3D entity that scenes and scripts can create copies of.",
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
                        "An object in the world, defined by its components.",
                    ),
                    snippet(
                        "entity from a prefab",
                        "entity ${1:Name}: prefabs.$0",
                        "An instance of a prefab. Values set in it override the prefab.",
                    ),
                ];
                if !has_word(self.ast, "settings")
                    && self.path.to_ascii_lowercase().ends_with(".scene.hor")
                {
                    rows.push(snippet(
                        "settings",
                        "settings {\n    $0\n}",
                        "Gravity, background color and tick rate.",
                    ));
                }
                rows
            }
            ["scene" | "prefab"] => vec![
                row(
                    "2d",
                    CompletionKind::Keyword,
                    "",
                    "Positions have two numbers.",
                ),
                row(
                    "3d",
                    CompletionKind::Keyword,
                    "",
                    "Positions have three numbers.",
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
        let preset = PresetKind::of(path);
        if !document && !manifest && preset.is_none() {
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
        let base_of = preset.filter(|_| place.frames.len() == 1);
        if !quoted
            && base_of.is_none()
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
            is_3d: preset.is_some() || is_3d_document(&self.db, file),
            quoted,
            preset,
        };
        // Behind the `:` stands the preset that this one builds on, with its dot or without.
        if let Some(kind) = base_of {
            let offers = match place.words(0..place.tokens.len()).as_slice() {
                [] => {
                    let (first, doc) = match kind {
                        PresetKind::Environment => ("fog: { density: ${2:0.05} }", "A preset for the environment of a scene."),
                        PresetKind::Material => ("roughness: ${2:0.9}", "A material."),
                    };
                    let text = format!("{} ${{1:{}}} {{\n    {first},\n    $0\n}}", kind.word(), presets::usual_name(kind, path));
                    vec![row(kind.word(), CompletionKind::Snippet, "", doc).snippet(text)]
                }
                [word, _, ":", rest @ ..] if *word == kind.word() && (rest.is_empty() || rest == [kind.list(), "."]) => {
                    let own = key(path, kind.ending());
                    let others = desk.names(kind.list()).into_iter().filter(|offer| Some(&*offer.candidate.label) != own.as_deref());
                    let front = if rest.is_empty() { format!("{}.", kind.list()) } else { String::new() };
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
                        "The name and settings of the project.",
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
                        let doc = "Removes a component or entity of the prefab.";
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
        if (document || preset.is_some())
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
