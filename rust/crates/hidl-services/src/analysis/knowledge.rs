//! External and workspace-derived knowledge sources for HIDL completions and editor features (WP-3.8).
//!
//! Supplies C7 host binding metadata (`effect`/`engine`), localisation tables, asset indices,
//! theme colours, move frame timings, golden test names, Git refs, and binding contracts.
use std::collections::BTreeMap;

/// Whether a host binding is an effect (recorded on replay) or an engine call (I3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostBindingKind {
    Effect,
    Engine,
}

impl HostBindingKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Effect => "effect",
            Self::Engine => "engine",
        }
    }
}

/// Host API function or type member exported from Rust via C7 (`#[hidl::export]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostBindingMeta {
    pub name: String,
    pub kind: HostBindingKind,
    pub params: Vec<(String, String)>,
    pub result: String,
    pub doc: Option<String>,
    /// Optional receiver namespace/type prefix (e.g. `"hex"`, `"me"`, `"sys.fs"`).
    pub owner: Option<String>,
}

/// Host-side binding contract entry for `expects { ... }` (IS23).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostContractMeta {
    pub name: String,
    pub component_kind: String,
    pub doc: Option<String>,
}

/// One localisation table entry for IS4 (`$key`, `$.`) and inline hints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocaleEntry {
    pub key: String,
    pub text: String,
    pub max_width: Option<usize>,
}

/// One indexed project asset for IS5 (`asset("...")`, `assets.*`) and document links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    pub path: String,
    pub kind: String,
}

/// One named colour from a theme or recent colour history (IS6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeColor {
    pub name: String,
    pub hex: String,
    pub recent: bool,
}

/// Parsed move timing metadata for IS7 (motion strings), IS24 (frame windows), and code lenses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveInfo {
    pub name: String,
    pub input: Option<String>,
    pub startup: Option<i64>,
    pub active: Option<i64>,
    pub recovery: Option<i64>,
    pub on_block: Option<i64>,
}

/// Host-supplied project knowledge used alongside Salsa's incremental workspace queries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Knowledge {
    pub host_bindings: Vec<HostBindingMeta>,
    pub contracts: Vec<HostContractMeta>,
    pub locales: BTreeMap<String, LocaleEntry>,
    pub assets: Vec<AssetEntry>,
    pub theme_colors: Vec<ThemeColor>,
    pub golden_tests: Vec<String>,
    pub git_refs: Vec<String>,
    pub component_kinds: Vec<ComponentKindMeta>,
    /// Runtime telemetry from a live debug session or recording (WP-5.6, IS25, F7).
    pub telemetry: LiveTelemetry,
    /// Cached macro expansions for WP-3.11 macro-aware IntelliSense.
    pub macros: BTreeMap<String, MacroExpansion>,
    /// Optional per-value blame metadata supplied by `hidl-git` (SC2).
    pub blame: BTreeMap<String, BlameInfo>,
}

/// One observed runtime value from a live session or recording (WP-5.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveValue {
    pub value: String,
    pub ty: Option<String>,
    pub tick: Option<u64>,
    pub line: Option<u32>,
}

/// Runtime telemetry snapshot ingested from `hidl/liveValues` (WP-5.6, IS25, F7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveTelemetry {
    /// Receiver name -> (member name -> observed access count) for IS25.
    pub observed_shapes: BTreeMap<String, BTreeMap<String, u64>>,
    /// Variable or qualified field name -> latest observed value.
    pub live_values: BTreeMap<String, LiveValue>,
    /// Module path -> (1-based line number -> execution count) for F7 heatmaps.
    pub line_hits: BTreeMap<String, BTreeMap<u32, u64>>,
    /// Function name -> measured microseconds per tick for CodeLens.
    pub tick_costs_us: BTreeMap<String, u64>,
    /// Currently paused `(path, 1-based line)` for `textDocument/inlineValue`.
    pub paused_line: Option<(String, u32)>,
}

impl LiveTelemetry {
    pub fn is_empty(&self) -> bool {
        self.observed_shapes.is_empty()
            && self.live_values.is_empty()
            && self.line_hits.is_empty()
            && self.tick_costs_us.is_empty()
            && self.paused_line.is_none()
    }

    /// Members observed on `receiver`, ordered highest occurrence count first (IS25).
    pub fn ranked_members(&self, receiver: &str) -> Vec<(&str, u64)> {
        let Some(members) = self.observed_shapes.get(receiver) else {
            return Vec::new();
        };
        let mut ranked: Vec<(&str, u64)> = members.iter().map(|(k, &c)| (k.as_str(), c)).collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ranked
    }
}

/// Cached macro expansion metadata for WP-3.11 (completion, goto, and `hidl/expandMacro`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroExpansion {
    pub name: String,
    pub expanded_source: String,
    /// Declarations or members generated by the macro (e.g. enum variants, shape fields).
    pub members: Vec<String>,
    /// Source file path containing the macro invocation or generator source.
    pub origin_path: Option<String>,
    /// Zero-based line of the origin declaration or call site.
    pub origin_line: Option<usize>,
}

/// Optional per-value blame information supplied by `hidl-git` (SC2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameInfo {
    pub author: String,
    pub commit: String,
    pub summary: String,
    pub timestamp: Option<String>,
}

/// Layout component shape metadata for IS10 and IS18.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentKindMeta {
    pub name: String,
    pub required_fields: Vec<String>,
    pub events: Vec<String>,
    pub doc: Option<String>,
}

/// Standard HIDL v1 annotations (SD27, IS17).
pub const BUILTIN_ANNOTATIONS: &[(&str, &str, &str)] = &[
    (
        "range",
        "range(${1:0}, ${2:100})",
        "Restrict an integer or frame field to an inclusive range",
    ),
    (
        "color",
        "color",
        "Show a vec3 or vec4 as a colour, in the Inspector and in documents",
    ),
    (
        "asset",
        "asset(\"${1|model,texture,sound,prefab,material|}\")",
        "Let a text name a file of the project. Its default has to exist",
    ),
    (
        "primary",
        "primary",
        "Mark the unnamed primary field of a struct (SD32)",
    ),
    (
        "budget",
        "budget(${1:0.2ms})",
        "Declare a per-tick execution time budget (F29)",
    ),
    (
        "example",
        "example ${1:expr} == ${2:expected}",
        "Inline runnable documentation example (F22)",
    ),
    (
        "if",
        "if(${1:debug})",
        "Conditional compilation guard over a compile-time expression (SD10)",
    ),
    (
        "owner",
        "owner(\"${1:team}\")",
        "Declare data ownership metadata (SC17)",
    ),
    (
        "preview",
        "preview { ${1:} }",
        "Supply sample data for layout designer preview (SD46)",
    ),
    (
        "reflect",
        "reflect",
        "Retain field metadata and docs for opt-in runtime reflection",
    ),
];

/// Standard `std/sys` capabilities (WP-3.5, IS20).
pub const BUILTIN_CAPABILITIES: &[(&str, &str)] = &[
    ("fs.read", "Read files inside the host allowlist"),
    ("fs.write", "Write files inside the host allowlist"),
    ("path.resolve", "Normalize and resolve relative paths"),
    ("env.get", "Read allowed environment variables"),
    ("process.run", "Spawn allowed external tools"),
    ("time.now", "Read host monotonic/wall clock"),
    ("net.send", "Send requests to allowed network endpoints"),
    ("task.schedule", "Schedule timed host callbacks"),
    ("log.write", "Emit structured host log entries"),
    (
        "ui",
        "Drive standalone Horizon.UI desktop windows and components",
    ),
];

/// Standard HIDL v1 measurement units grouped by dimensional family (SD2, SD33, IS3).
pub const BUILTIN_UNITS: &[(&str, &str, &str)] = &[
    ("px", "length", "Logical pixels (default length unit)"),
    ("%", "length", "Percentage of parent extent"),
    ("em", "length", "Relative to current font size"),
    ("pt", "length", "Typographic points"),
    ("deg", "angle", "Degrees"),
    ("fr", "time", "Simulation frames (Fighter2D timing)"),
    ("ms", "time", "Milliseconds"),
    ("s", "time", "Seconds"),
];

/// Standard layout component kinds when none are overridden by workspace shapes (IS10, IS18).
pub fn default_component_kinds() -> Vec<ComponentKindMeta> {
    let common_events = || {
        vec![
            "click".into(),
            "hover".into(),
            "focus".into(),
            "blur".into(),
            "key_down".into(),
            "key_up".into(),
        ]
    };
    vec![
        ComponentKindMeta {
            name: "stack".into(),
            required_fields: vec!["direction".into()],
            events: common_events(),
            doc: Some("Vertical or horizontal stack layout container".into()),
        },
        ComponentKindMeta {
            name: "row".into(),
            required_fields: vec![],
            events: common_events(),
            doc: Some("Horizontal Horizon.UI layout container".into()),
        },
        ComponentKindMeta {
            name: "column".into(),
            required_fields: vec![],
            events: common_events(),
            doc: Some("Vertical Horizon.UI layout container".into()),
        },
        ComponentKindMeta {
            name: "panel".into(),
            required_fields: vec![],
            events: vec!["open".into(), "close".into(), "resize".into()],
            doc: Some("Top-level or nested UI panel container".into()),
        },
        ComponentKindMeta {
            name: "label".into(),
            required_fields: vec!["text".into()],
            events: vec!["click".into(), "hover".into()],
            doc: Some("Text display component".into()),
        },
        ComponentKindMeta {
            name: "button".into(),
            required_fields: vec!["text".into()],
            events: vec![
                "click".into(),
                "hover".into(),
                "focus".into(),
                "blur".into(),
            ],
            doc: Some("Interactive push button".into()),
        },
        ComponentKindMeta {
            name: "textbox".into(),
            required_fields: vec![],
            events: vec![
                "change".into(),
                "submit".into(),
                "focus".into(),
                "blur".into(),
            ],
            doc: Some("Single- or multi-line text input".into()),
        },
        ComponentKindMeta {
            name: "checkbox".into(),
            required_fields: vec![],
            events: vec!["change".into(), "click".into()],
            doc: Some("Boolean toggle control".into()),
        },
        ComponentKindMeta {
            name: "slider".into(),
            required_fields: vec!["min".into(), "max".into()],
            events: vec!["change".into(), "commit".into()],
            doc: Some("Numeric range slider".into()),
        },
        ComponentKindMeta {
            name: "scroll".into(),
            required_fields: vec![],
            events: vec!["scroll".into()],
            doc: Some("Scrollable viewport container".into()),
        },
        ComponentKindMeta {
            name: "grid".into(),
            required_fields: vec![],
            events: common_events(),
            doc: Some("Two-dimensional grid layout container".into()),
        },
        ComponentKindMeta {
            name: "image".into(),
            required_fields: vec!["source".into()],
            events: vec!["click".into(), "hover".into()],
            doc: Some("Sprite or texture display component".into()),
        },
        ComponentKindMeta {
            name: "spacer".into(),
            required_fields: vec![],
            events: vec![],
            doc: Some("Flexible empty layout spacer".into()),
        },
    ]
}

/// Canonical fighting-game numpad motion inputs with arrow previews (SD5, IS7).
pub const STANDARD_MOTIONS: &[(&str, &str, &str)] = &[
    ("236P", "↓↘→P", "Quarter-circle forward + Punch"),
    ("236K", "↓↘→K", "Quarter-circle forward + Kick"),
    ("214P", "↓↙←P", "Quarter-circle back + Punch"),
    ("214K", "↓↙←K", "Quarter-circle back + Kick"),
    ("623P", "→↓↘P", "Dragon punch motion + Punch"),
    ("623K", "→↓↘K", "Dragon punch motion + Kick"),
    ("41236P", "←↙↓↘→P", "Half-circle forward + Punch"),
    ("63214P", "→↘↓↙←P", "Half-circle back + Punch"),
    (
        "236236P",
        "↓↘→↓↘→P",
        "Double quarter-circle forward + Punch",
    ),
    ("214214K", "↓↙←↓↙←K", "Double quarter-circle back + Kick"),
    ("22P", "↓↓P", "Down-down + Punch"),
    ("66", "→→", "Forward dash"),
    ("44", "←←", "Back dash"),
];

/// Render a numpad motion string (e.g. `"236P"`) into directional arrows (`"↓↘→P"`).
pub fn render_motion_arrows(motion: &str) -> String {
    let mut out = String::with_capacity(motion.len() * 3);
    for ch in motion.chars() {
        match ch {
            '1' => out.push('↙'),
            '2' => out.push('↓'),
            '3' => out.push('↘'),
            '4' => out.push('←'),
            '5' => out.push('•'),
            '6' => out.push('→'),
            '7' => out.push('↖'),
            '8' => out.push('↑'),
            '9' => out.push('↗'),
            other => out.push(other),
        }
    }
    out
}

/// Built-in `std/core` and `std/sys` host binding metadata so IS11 works even
/// before a custom host exports additional bindings.
pub fn builtin_host_bindings() -> Vec<HostBindingMeta> {
    let mut out = Vec::new();
    let core = [
        (
            "core.math.abs",
            &[("x", "float")][..],
            "float",
            "Absolute value",
        ),
        (
            "core.math.min",
            &[("a", "float"), ("b", "float")],
            "float",
            "Minimum of two numbers",
        ),
        (
            "core.math.max",
            &[("a", "float"), ("b", "float")],
            "float",
            "Maximum of two numbers",
        ),
        (
            "core.math.clamp",
            &[("x", "float"), ("lo", "float"), ("hi", "float")],
            "float",
            "Clamp value to [lo, hi]",
        ),
        (
            "core.math.floor",
            &[("x", "float")],
            "float",
            "Largest integer <= x",
        ),
        (
            "core.math.ceil",
            &[("x", "float")],
            "float",
            "Smallest integer >= x",
        ),
        (
            "core.math.round",
            &[("x", "float")],
            "float",
            "Round to nearest integer",
        ),
        (
            "core.math.sqrt",
            &[("x", "float")],
            "float",
            "Square root (deterministic Rust libm)",
        ),
        (
            "core.math.sin",
            &[("x", "float")],
            "float",
            "Sine in radians (deterministic Rust libm)",
        ),
        (
            "core.math.cos",
            &[("x", "float")],
            "float",
            "Cosine in radians (deterministic Rust libm)",
        ),
        (
            "core.math.atan2",
            &[("y", "float"), ("x", "float")],
            "float",
            "Two-argument arctangent",
        ),
        (
            "core.text.len",
            &[("s", "text")],
            "int",
            "Length of text in bytes",
        ),
        (
            "core.text.trim",
            &[("s", "text")],
            "text",
            "Trim leading and trailing whitespace",
        ),
        (
            "core.text.split",
            &[("s", "text"), ("sep", "text")],
            "list<text>",
            "Split text by separator",
        ),
        (
            "core.json.parse",
            &[("text", "text")],
            "dynamic",
            "Parse JSON text into HIDL values",
        ),
        (
            "core.json.write",
            &[("value", "dynamic")],
            "text",
            "Serialize HIDL value as canonical JSON",
        ),
    ];
    for (full, params, res, doc) in core {
        let owner = full.rsplit_once('.').map(|(o, _)| o.to_owned());
        out.push(HostBindingMeta {
            name: full.into(),
            kind: HostBindingKind::Engine,
            params: params
                .iter()
                .map(|(n, t)| ((*n).into(), (*t).into()))
                .collect(),
            result: res.into(),
            doc: Some(doc.into()),
            owner,
        });
    }
    let sys = [
        (
            "sys.fs.read",
            &[("path", "text")][..],
            "text",
            "Read file contents (requires fs.read)",
        ),
        (
            "sys.fs.write",
            &[("path", "text"), ("text", "text")],
            "unit",
            "Write file contents (requires fs.write)",
        ),
        (
            "sys.path.resolve",
            &[("path", "text")],
            "text",
            "Resolve relative path (requires path.resolve)",
        ),
        (
            "sys.env.get",
            &[("key", "text")],
            "text",
            "Read environment variable (requires env.get)",
        ),
        (
            "sys.process.run",
            &[("tool", "text"), ("args", "list<text>")],
            "int",
            "Run allowed process (requires process.run)",
        ),
        (
            "sys.time.now",
            &[],
            "int",
            "Current host timestamp in ms (requires time.now)",
        ),
        (
            "sys.net.send",
            &[("endpoint", "text"), ("text", "text")],
            "text",
            "Send network payload (requires net.send)",
        ),
        (
            "sys.task.schedule",
            &[("name", "text"), ("delay_ms", "int")],
            "int",
            "Schedule delayed task (requires task.schedule)",
        ),
        (
            "sys.log.write",
            &[("text", "text")],
            "unit",
            "Write host log line (requires log.write)",
        ),
    ];
    for (full, params, res, doc) in sys {
        let owner = full.rsplit_once('.').map(|(o, _)| o.to_owned());
        out.push(HostBindingMeta {
            name: full.into(),
            kind: HostBindingKind::Effect,
            params: params
                .iter()
                .map(|(n, t)| ((*n).into(), (*t).into()))
                .collect(),
            result: res.into(),
            doc: Some(doc.into()),
            owner,
        });
    }
    let ui = [
        (
            "core.ui.app",
            &[("title", "text")][..],
            "App",
            "Create a standalone Horizon.UI desktop application",
        ),
        (
            "core.ui.window",
            &[("spec", "dynamic")],
            "Window",
            "Configure a Horizon.UI desktop window",
        ),
        (
            "core.ui.run",
            &[("window", "Window")],
            "int",
            "Run the standalone Horizon.UI event and render loop",
        ),
        (
            "core.ui.state",
            &[("initial", "dynamic")],
            "State",
            "Declare reactive state for two-way bindings",
        ),
        (
            "core.ui.bind",
            &[("state", "State"), ("field", "text")],
            "Binding",
            "Bind a control property to reactive state",
        ),
        (
            "core.ui.theme",
            &[("spec", "dynamic")],
            "Theme",
            "Create a Horizon.UI colour and surface theme",
        ),
        (
            "core.ui.stack",
            &[("spec", "dynamic")],
            "Node",
            "Create a stack layout container",
        ),
        (
            "core.ui.row",
            &[("spec", "dynamic")],
            "Node",
            "Create a horizontal row container",
        ),
        (
            "core.ui.column",
            &[("spec", "dynamic")],
            "Node",
            "Create a vertical column container",
        ),
        (
            "core.ui.panel",
            &[("spec", "dynamic")],
            "Node",
            "Create a styled surface panel",
        ),
        (
            "core.ui.scroll",
            &[("spec", "dynamic")],
            "Node",
            "Create a scrollable viewport container",
        ),
        (
            "core.ui.label",
            &[("spec", "dynamic")],
            "Node",
            "Create a text label control",
        ),
        (
            "core.ui.button",
            &[("spec", "dynamic")],
            "Node",
            "Create a clickable push button",
        ),
        (
            "core.ui.textbox",
            &[("spec", "dynamic")],
            "Node",
            "Create a text input control",
        ),
        (
            "core.ui.checkbox",
            &[("spec", "dynamic")],
            "Node",
            "Create a boolean checkbox control",
        ),
        (
            "core.ui.slider",
            &[("spec", "dynamic")],
            "Node",
            "Create a numeric slider control",
        ),
        (
            "core.ui.image",
            &[("spec", "dynamic")],
            "Node",
            "Create an image/sprite control",
        ),
    ];
    for (full, params, res, doc) in ui {
        let owner = full.rsplit_once('.').map(|(o, _)| o.to_owned());
        out.push(HostBindingMeta {
            name: full.into(),
            kind: HostBindingKind::Engine,
            params: params
                .iter()
                .map(|(n, t)| ((*n).into(), (*t).into()))
                .collect(),
            result: res.into(),
            doc: Some(doc.into()),
            owner,
        });
    }
    // Everything else the standard library has; the entries above keep their wording.
    let written: std::collections::BTreeSet<String> = out.iter().map(|b| b.name.clone()).collect();
    out.extend(
        super::std_library::bindings()
            .iter()
            .filter(|b| !written.contains(&b.name))
            .cloned(),
    );
    out
}
