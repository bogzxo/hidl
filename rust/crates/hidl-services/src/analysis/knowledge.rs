//! External and workspace-derived knowledge sources for HIDL completions and editor features (WP-3.8).
//!
//! Supplies C7 host binding metadata (`effect`/`engine`), localisation tables, asset indices,
//! theme colours, move frame timings, and binding contracts.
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
    pub component_kinds: Vec<ComponentKindMeta>,
    /// Runtime telemetry from a live debug session or recording (WP-5.6, IS25, F7).
    pub telemetry: LiveTelemetry,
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
        "command",
        "command(\"${1:Sort lines}\")",
        "Put a function of an extension into the palette of Hex. `shortcut: \"Ctrl+Alt+S\"` behind the name gives it keys",
    ),
    (
        "group",
        "group(\"${1:Jump}\")",
        "Begin a group in the inspector of Hex. It goes on until the next one",
    ),
    (
        "when",
        "when(${1:jumps})",
        "Show it in the inspector of Hex only while another value is so, as in `@when(kind == ranged)`",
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
