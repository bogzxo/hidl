//! HIDL protocol extensions for Hex (WP-3.9): layout tree, safe previews, swatches, asset
//! thumbnails and comment-preserving designer write-back, as custom LSP methods that standard
//! editors ignore. The wire contract is documented in `docs/agent/language/hex-protocol.md`.
use super::{ERR_INVALID_PARAMS, LspServer, json::Json, range_to_json, parse_position, uri};
use crate::analysis::{
    RgbaColor, TextEdit, color_presentations,
    design::{DesignNode, DesignProperty, DesignTree, DesignValue, MEASURE_UNITS, parse_color},
    designer::{DesignerError, DesignerErrorKind, DesignerOp},
    preview::{
        MAX_PREVIEW_ITEMS, MAX_TEMPLATE_NESTING, Preview, PreviewLayer, PreviewNode, PreviewOptions,
        PreviewProperty,
    },
};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// Version of the `hidl/*` Hex protocol. Bumped on any incompatible wire change.
pub const HEX_PROTOCOL_VERSION: i64 = 1;
/// Largest asset file the thumbnail request reads at all.
pub const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;
/// Largest asset returned inline as base64.
pub const MAX_INLINE_BYTES: u64 = 4 * 1024 * 1024;
/// Most operations in one designer request.
pub const MAX_DESIGNER_OPS: usize = 16_384;
const HEADER_BYTES: u64 = 256 * 1024;

/// Typed `hidl/*` error codes, sent as JSON-RPC `error.code` with `error.data.kind`.
pub mod codes {
    pub const STALE_VERSION: i64 = -33001;
    pub const UNKNOWN_NODE: i64 = -33002;
    pub const INVALID_VALUE: i64 = -33003;
    pub const INVALID_NAME: i64 = -33004;
    pub const SYNTAX_BROKEN: i64 = -33005;
    pub const UNSUPPORTED: i64 = -33006;
    pub const NO_SESSION: i64 = -33007;
    pub const ASSET_OUTSIDE_ROOTS: i64 = -33008;
    pub const DOCUMENT_NOT_OPEN: i64 = -33009;
    pub const SYNTAX_ERRORS: i64 = -33010;
    pub const DUPLICATE_NAME: i64 = -33011;
    pub const INVALID_MOVE: i64 = -33012;
    pub const UNKNOWN_PROPERTY: i64 = -33013;
    pub const UNKNOWN_DOCUMENT: i64 = -33014;
}

/// A `hidl/*` failure with its typed `error.data`.
#[derive(Debug, Clone)]
pub struct HexError {
    pub code: i64,
    pub kind: &'static str,
    pub message: String,
    pub extra: Vec<(&'static str, Json)>,
}

impl HexError {
    pub fn new(code: i64, kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            kind,
            message: message.into(),
            extra: vec![],
        }
    }

    fn with(mut self, key: &'static str, value: Json) -> Self {
        self.extra.push((key, value));
        self
    }

    pub fn data(&self) -> Json {
        let mut o = Json::object();
        o.insert("kind", Json::from(self.kind));
        for (k, v) in &self.extra {
            o.insert(*k, v.clone());
        }
        o
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new(ERR_INVALID_PARAMS, "invalidParams", message)
    }
}

impl From<DesignerError> for HexError {
    fn from(e: DesignerError) -> Self {
        let code = match e.kind {
            DesignerErrorKind::Document => codes::UNKNOWN_DOCUMENT,
            DesignerErrorKind::SyntaxErrors => codes::SYNTAX_ERRORS,
            DesignerErrorKind::UnknownNode => codes::UNKNOWN_NODE,
            DesignerErrorKind::UnknownProperty => codes::UNKNOWN_PROPERTY,
            DesignerErrorKind::InvalidValue => codes::INVALID_VALUE,
            DesignerErrorKind::InvalidName => codes::INVALID_NAME,
            DesignerErrorKind::DuplicateName => codes::DUPLICATE_NAME,
            DesignerErrorKind::InvalidMove => codes::INVALID_MOVE,
            DesignerErrorKind::Unsupported => codes::UNSUPPORTED,
            DesignerErrorKind::SyntaxBroken => codes::SYNTAX_BROKEN,
        };
        let mut err = Self::new(code, e.kind.as_str(), e.message);
        if let Some(i) = e.operation {
            err = err.with("operation", Json::from(i));
        }
        err
    }
}

/// The `hidl/*` methods this server answers.
pub const HEX_METHODS: &[&str] = &[
    "hidl/capabilities",
    "hidl/layoutTree",
    "hidl/nodeAt",
    "hidl/preview",
    "hidl/swatches",
    "hidl/assetThumbnail",
    "hidl/designerEdit",
    "hidl/liveValues",
    "hidl/executionHeatmap",
    "hidl/blame",
    "hidl/expandMacro",
    "hidl/migrate",
    "hidl/updateKnowledge",
];

/// Designer operation names accepted by `hidl/designerEdit`.
pub const DESIGNER_OPERATIONS: &[&str] = &[
    "setProperty",
    "removeProperty",
    "insertComponent",
    "removeComponent",
    "moveComponent",
    "renameComponent",
    "setStyle",
    "insertCode",
    "wrapComponents",
];

const IMAGE_FORMATS: &[&str] = &["png", "jpeg", "gif", "bmp", "webp", "qoi", "dds", "ktx2"];

/// The `hidl` capability block, returned by `hidl/capabilities` and in `initialize` as
/// `capabilities.experimental.hidl`.
pub fn hex_capabilities() -> Json {
    let strings = |items: &[&str]| Json::array(items.iter().map(|s| Json::from(*s)).collect());
    let mut designer = Json::object();
    designer.insert("operations", strings(DESIGNER_OPERATIONS));
    designer.insert("versioned", Json::Bool(true));
    designer.insert("atomic", Json::Bool(true));
    designer.insert("preservesComments", Json::Bool(true));
    designer.insert("maxOperations", Json::from(MAX_DESIGNER_OPS));
    let mut preview = Json::object();
    preview.insert("evaluation", Json::from("static"));
    preview.insert("executesCode", Json::Bool(false));
    preview.insert("maxTemplateItems", Json::from(MAX_PREVIEW_ITEMS));
    preview.insert("maxTemplateNesting", Json::from(MAX_TEMPLATE_NESTING));
    preview.insert("samples", Json::from("@preview"));
    let mut live = Json::object();
    live.insert("available", Json::Bool(false));
    live.insert("reason", Json::from("No HIDL debug session can be attached to the language server yet"));
    let mut thumbs = Json::object();
    thumbs.insert("imageFormats", strings(IMAGE_FORMATS));
    thumbs.insert("maxInlineBytes", Json::from(MAX_INLINE_BYTES));
    thumbs.insert("decodesPixels", Json::Bool(false));
    let mut values = Json::object();
    values.insert(
        "types",
        strings(&[
            "int", "float", "measure", "size", "version", "bool", "null", "text", "color", "locale", "asset",
            "word", "path", "reference", "tuple", "list", "object", "component", "expression",
        ]),
    );
    values.insert("units", strings(MEASURE_UNITS));
    let mut o = Json::object();
    o.insert("protocol", Json::from(HEX_PROTOCOL_VERSION));
    o.insert("methods", strings(HEX_METHODS));
    o.insert("designer", designer);
    o.insert("preview", preview);
    o.insert("liveValues", live);
    o.insert("assetThumbnail", thumbs);
    o.insert("values", values);
    o
}

fn color_json(c: RgbaColor) -> Json {
    let mut o = Json::object();
    o.insert("red", Json::from(c.r));
    o.insert("green", Json::from(c.g));
    o.insert("blue", Json::from(c.b));
    o.insert("alpha", Json::from(c.a));
    o
}

fn opt_str(o: &mut Json, key: &str, value: &Option<String>) {
    if let Some(v) = value {
        o.insert(key, Json::from(v.as_str()));
    }
}

/// A typed value on the wire. Integers are JSON integers and floats always print with a point,
/// so `1` and `1.0` keep their HIDL types; the `type` tag is authoritative either way.
pub fn design_value_json(v: &DesignValue) -> Json {
    let mut o = Json::object();
    o.insert("type", Json::from(v.type_name()));
    match v {
        DesignValue::Int(n) => o.insert("value", Json::Int(*n)),
        DesignValue::Float(f) => o.insert("value", Json::Float(*f)),
        DesignValue::Measure { value, integral, unit } => {
            if *integral && value.fract() == 0.0 && value.abs() < 9.0e15 {
                o.insert("value", Json::Int(*value as i64));
            } else {
                o.insert("value", Json::Float(*value));
            }
            o.insert("integral", Json::Bool(*integral));
            o.insert("unit", Json::from(unit.as_str()));
        }
        DesignValue::Size { width, height } => {
            o.insert("width", Json::from(*width));
            o.insert("height", Json::from(*height));
        }
        DesignValue::Bool(b) => o.insert("value", Json::Bool(*b)),
        DesignValue::Null | DesignValue::Component => {}
        DesignValue::Version(s)
        | DesignValue::Text(s)
        | DesignValue::Word(s)
        | DesignValue::Path(s)
        | DesignValue::Reference(s) => o.insert("value", Json::from(s.as_str())),
        DesignValue::Color { color, literal } => {
            o.insert("color", color_json(*color));
            if !literal.is_empty() {
                o.insert("literal", Json::from(literal.as_str()));
            }
        }
        DesignValue::Locale { key, relative, arguments } => {
            o.insert("key", Json::from(key.as_str()));
            o.insert("relative", Json::Bool(*relative));
            o.insert("arguments", Json::Bool(*arguments));
        }
        DesignValue::Asset(p) => o.insert("path", Json::from(p.as_str())),
        DesignValue::Tuple(items) | DesignValue::List(items) => {
            o.insert("items", Json::array(items.iter().map(design_value_json).collect()));
        }
        DesignValue::Object(fields) => {
            o.insert("fields", Json::array(fields.iter().map(|(k, v)| field_json(k, v)).collect()));
        }
        DesignValue::Expression(s) => o.insert("source", Json::from(s.as_str())),
    }
    o
}

fn field_json(name: &str, v: &DesignValue) -> Json {
    let mut f = Json::object();
    f.insert("name", Json::from(name));
    f.insert("value", design_value_json(v));
    f
}

/// Read a typed value from the wire. `int` needs a JSON integer; `float` takes any number and
/// stays a float.
pub fn design_value_from_json(v: &Json) -> Result<DesignValue, String> {
    let ty = v.get("type").and_then(Json::as_str).ok_or("value needs a 'type'")?;
    let text = |key: &str| -> Result<String, String> {
        v.get(key)
            .and_then(Json::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("{ty} value needs a string '{key}'"))
    };
    let items = |key: &str| -> Result<Vec<DesignValue>, String> {
        v.get(key)
            .and_then(Json::as_array)
            .ok_or_else(|| format!("{ty} value needs an array '{key}'"))?
            .iter()
            .map(design_value_from_json)
            .collect()
    };
    Ok(match ty {
        "int" => DesignValue::Int(v.get("value").and_then(Json::as_i64).ok_or("int value needs a JSON integer")?),
        "float" => DesignValue::Float(v.get("value").and_then(Json::as_f64).ok_or("float value needs a number")?),
        "measure" => {
            let raw = v.get("value").ok_or("measure needs a 'value'")?;
            DesignValue::Measure {
                value: raw.as_f64().ok_or("measure value must be a number")?,
                integral: v
                    .get("integral")
                    .and_then(Json::as_bool)
                    .unwrap_or(matches!(raw, Json::Int(_))),
                unit: text("unit")?,
            }
        }
        "size" => DesignValue::Size {
            width: v.get("width").and_then(Json::as_u64).ok_or("size needs 'width'")?,
            height: v.get("height").and_then(Json::as_u64).ok_or("size needs 'height'")?,
        },
        "version" => DesignValue::Version(text("value")?),
        "bool" => DesignValue::Bool(v.get("value").and_then(Json::as_bool).ok_or("bool needs a boolean 'value'")?),
        "null" => DesignValue::Null,
        "text" => DesignValue::Text(text("value")?),
        "color" => {
            let literal = v.get("literal").and_then(Json::as_str).unwrap_or("").to_owned();
            let color = match v.get("color") {
                Some(c) => RgbaColor {
                    r: c.get("red").and_then(Json::as_f64).ok_or("color needs 'red'")?,
                    g: c.get("green").and_then(Json::as_f64).ok_or("color needs 'green'")?,
                    b: c.get("blue").and_then(Json::as_f64).ok_or("color needs 'blue'")?,
                    a: c.get("alpha").and_then(Json::as_f64).unwrap_or(1.0),
                },
                None => parse_color(&literal).ok_or("color needs 'color' or a colour 'literal'")?,
            };
            DesignValue::Color { color, literal }
        }
        "locale" => DesignValue::Locale {
            key: text("key")?,
            relative: v.get("relative").and_then(Json::as_bool).unwrap_or(false),
            arguments: false,
        },
        "asset" => DesignValue::Asset(text("path")?),
        "word" => DesignValue::Word(text("value")?),
        "path" => DesignValue::Path(text("value")?),
        "reference" => DesignValue::Reference(text("value")?),
        "tuple" => DesignValue::Tuple(items("items")?),
        "list" => DesignValue::List(items("items")?),
        "object" => DesignValue::Object(
            v.get("fields")
                .and_then(Json::as_array)
                .ok_or("object needs an array 'fields'")?
                .iter()
                .map(|f| {
                    let name = f.get("name").and_then(Json::as_str).ok_or("field needs a 'name'")?;
                    let value = design_value_from_json(f.get("value").ok_or("field needs a 'value'")?)?;
                    Ok((name.to_owned(), value))
                })
                .collect::<Result<_, String>>()?,
        ),
        "expression" => DesignValue::Expression(text("source")?),
        "component" => return Err("a component is inserted with insertComponent".into()),
        other => return Err(format!("unknown value type '{other}'")),
    })
}

fn property_json(p: &DesignProperty) -> Json {
    let mut o = Json::object();
    o.insert("name", Json::from(p.name.as_str()));
    o.insert("kind", Json::from(p.kind.as_str()));
    o.insert("value", design_value_json(&p.value));
    o.insert("source", Json::from(p.source.as_str()));
    o.insert("range", range_to_json(p.range));
    o.insert("valueRange", range_to_json(p.value_range));
    o
}

/// One design-tree component on the wire. `properties` keeps WP-3.8's name-to-source map;
/// `propertyList` is the typed list in source order.
pub fn design_node_json(n: &DesignNode) -> Json {
    let mut o = Json::object();
    o.insert("id", Json::from(n.id.as_str()));
    o.insert("kind", Json::from(n.kind.as_str()));
    opt_str(&mut o, "name", &n.name);
    opt_str(&mut o, "style", &n.style);
    opt_str(&mut o, "slot", &n.slot);
    o.insert("range", range_to_json(n.range));
    o.insert("kindRange", range_to_json(n.kind_range));
    if let Some(r) = n.name_range {
        o.insert("nameRange", range_to_json(r));
    }
    if let Some(r) = n.style_range {
        o.insert("styleRange", range_to_json(r));
    }
    o.insert("bodyRange", range_to_json(n.body_range));
    let mut map = Json::object();
    for p in &n.properties {
        map.insert(p.name.as_str(), Json::from(p.source.as_str()));
    }
    o.insert("properties", map);
    o.insert("propertyList", Json::array(n.properties.iter().map(property_json).collect()));
    o.insert("handlers", Json::array(n.handlers.iter().map(|h| Json::from(h.as_str())).collect()));
    o.insert(
        "annotations",
        Json::array(
            n.annotations
                .iter()
                .map(|a| {
                    let mut j = Json::object();
                    j.insert("name", Json::from(a.name.as_str()));
                    j.insert("source", Json::from(a.source.as_str()));
                    j.insert("range", range_to_json(a.range));
                    j
                })
                .collect(),
        ),
    );
    o.insert("preview", Json::array(n.preview.iter().map(|(k, v)| field_json(k, v)).collect()));
    if let Some(r) = &n.repeat {
        let mut j = Json::object();
        j.insert("variable", Json::from(r.variable.as_str()));
        opt_str(&mut j, "index", &r.index);
        j.insert("iterable", Json::from(r.iterable.as_str()));
        j.insert("range", range_to_json(r.range));
        o.insert("repeat", j);
    }
    if let Some(c) = &n.condition {
        let mut j = Json::object();
        j.insert("source", Json::from(c.source.as_str()));
        j.insert("negated", Json::Bool(c.negated));
        j.insert("range", range_to_json(c.range));
        o.insert("condition", j);
    }
    o.insert("comments", Json::array(n.comments.iter().map(|c| Json::from(c.as_str())).collect()));
    o.insert("children", Json::array(n.children.iter().map(design_node_json).collect()));
    o
}

fn version_json(version: Option<i64>) -> Json {
    version.map_or(Json::Null, Json::Int)
}

/// `hidl/layoutTree` result body.
pub fn design_tree_json(tree: &DesignTree, uri: &str, version: Option<i64>, selected: Option<&str>) -> Json {
    let mut o = Json::object();
    o.insert("uri", Json::from(uri));
    o.insert("version", version_json(version));
    o.insert("isLayout", Json::Bool(tree.is_layout));
    o.insert("hasErrors", Json::Bool(tree.has_errors));
    o.insert("truncated", Json::Bool(tree.truncated));
    o.insert("nodes", Json::array(tree.roots.iter().map(design_node_json).collect()));
    o.insert(
        "styles",
        Json::array(
            tree.styles
                .iter()
                .map(|s| {
                    let mut j = Json::object();
                    j.insert("name", Json::from(s.name.as_str()));
                    j.insert("range", range_to_json(s.range));
                    j.insert("properties", Json::array(s.properties.iter().map(property_json).collect()));
                    j
                })
                .collect(),
        ),
    );
    o.insert("selected", selected.map_or(Json::Null, Json::from));
    o
}

fn preview_property_json(p: &PreviewProperty, uri: &dyn Fn(&str) -> String) -> Json {
    let mut o = Json::object();
    o.insert("name", Json::from(p.name.as_str()));
    o.insert("kind", Json::from(p.kind.as_str()));
    o.insert("value", design_value_json(&p.value));
    match &p.layer {
        PreviewLayer::Own => o.insert("layer", Json::from("own")),
        PreviewLayer::Sample => o.insert("layer", Json::from("sample")),
        PreviewLayer::Style(s) => {
            o.insert("layer", Json::from("style"));
            o.insert("style", Json::from(s.as_str()));
        }
    }
    o.insert("dynamic", Json::Bool(p.dynamic));
    opt_str(&mut o, "text", &p.text);
    if let Some(c) = p.color {
        o.insert("color", color_json(c));
    }
    if let Some(a) = &p.asset {
        let mut j = Json::object();
        j.insert("path", Json::from(a.path.as_str()));
        opt_str(&mut j, "kind", &a.kind);
        j.insert("indexed", Json::Bool(a.indexed));
        o.insert("asset", j);
    }
    opt_str(&mut o, "warning", &p.warning);
    o.insert("uri", Json::from(uri(&p.file)));
    o.insert("range", range_to_json(p.range));
    o
}

fn preview_node_json(n: &PreviewNode, uri: &dyn Fn(&str) -> String) -> Json {
    let mut o = Json::object();
    if let Some(id) = &n.id {
        o.insert("id", Json::from(id.as_str()));
    }
    o.insert("uri", Json::from(uri(&n.file)));
    o.insert("sourceId", Json::from(n.source_id.as_str()));
    o.insert("range", range_to_json(n.range));
    o.insert("origin", Json::from(n.origin.as_str()));
    if let Some(i) = n.item {
        o.insert("item", Json::from(i));
    }
    if let Some(d) = n.delay {
        o.insert("delay", Json::Float(d));
    }
    o.insert("standIn", Json::Bool(n.stand_in));
    o.insert("kind", Json::from(n.kind.as_str()));
    opt_str(&mut o, "name", &n.name);
    opt_str(&mut o, "style", &n.style);
    opt_str(&mut o, "slot", &n.slot);
    o.insert("conditional", Json::Bool(n.conditional));
    o.insert(
        "properties",
        Json::array(n.properties.iter().map(|p| preview_property_json(p, uri)).collect()),
    );
    o.insert("handlers", Json::array(n.handlers.iter().map(|h| Json::from(h.as_str())).collect()));
    o.insert("children", Json::array(n.children.iter().map(|c| preview_node_json(c, uri)).collect()));
    o
}

/// `hidl/preview` result body. `uri` maps workspace virtual paths to document URIs.
pub fn preview_json(p: &Preview, version: Option<i64>, uri: &dyn Fn(&str) -> String) -> Json {
    let mut o = Json::object();
    o.insert("uri", Json::from(uri(&p.path)));
    o.insert("version", version_json(version));
    o.insert("isLayout", Json::Bool(p.is_layout));
    o.insert("hasErrors", Json::Bool(p.has_errors));
    o.insert("truncated", Json::Bool(p.truncated));
    o.insert("roots", Json::array(p.roots.iter().map(|n| preview_node_json(n, uri)).collect()));
    o.insert(
        "problems",
        Json::array(
            p.problems
                .iter()
                .map(|e| {
                    let mut j = Json::object();
                    j.insert("code", Json::from(e.code));
                    j.insert("uri", Json::from(uri(&e.file)));
                    if let Some(r) = e.range {
                        j.insert("range", range_to_json(r));
                    }
                    j.insert("message", Json::from(e.message.as_str()));
                    j
                })
                .collect(),
        ),
    );
    o.insert("files", Json::array(p.files.iter().map(|f| Json::from(uri(f))).collect()));
    o
}

fn text_edit_json(e: &TextEdit) -> Json {
    let mut o = Json::object();
    o.insert("range", range_to_json(e.range));
    o.insert("newText", Json::from(e.new_text.as_str()));
    o
}

/// Read `hidl/designerEdit` operations.
pub fn designer_ops_from_json(ops: &[Json]) -> Result<Vec<DesignerOp>, HexError> {
    if ops.len() > MAX_DESIGNER_OPS {
        return Err(HexError::invalid(format!("at most {MAX_DESIGNER_OPS} operations per request")));
    }
    ops.iter()
        .enumerate()
        .map(|(i, op)| {
            let fail = |m: String| HexError::invalid(m).with("operation", Json::from(i));
            let s = |key: &str| -> Result<String, HexError> {
                op.get(key)
                    .and_then(Json::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| fail(format!("operation {i} needs a string '{key}'")))
            };
            let opt = |key: &str| op.get(key).and_then(Json::as_str).map(str::to_owned);
            let index = op.get("index").and_then(Json::as_usize);
            let value = |key: &str| -> Result<DesignValue, HexError> {
                let raw = op.get(key).ok_or_else(|| fail(format!("operation {i} needs '{key}'")))?;
                design_value_from_json(raw).map_err(|m| {
                    HexError::new(codes::INVALID_VALUE, "invalidValue", m).with("operation", Json::from(i))
                })
            };
            let kind = op.get("op").and_then(Json::as_str).unwrap_or("");
            Ok(match kind {
                "setProperty" => DesignerOp::SetProperty {
                    node: s("node")?,
                    name: s("name")?,
                    value: value("value")?,
                },
                "removeProperty" => DesignerOp::RemoveProperty {
                    node: s("node")?,
                    name: s("name")?,
                },
                "insertComponent" => {
                    let mut properties = vec![];
                    if let Some(list) = op.get("properties").and_then(Json::as_array) {
                        for p in list {
                            let name = p
                                .get("name")
                                .and_then(Json::as_str)
                                .ok_or_else(|| fail(format!("operation {i}: each property needs a 'name'")))?;
                            let v = design_value_from_json(p.get("value").unwrap_or(&Json::Null)).map_err(|m| {
                                HexError::new(codes::INVALID_VALUE, "invalidValue", m).with("operation", Json::from(i))
                            })?;
                            properties.push((name.to_owned(), v));
                        }
                    }
                    DesignerOp::InsertComponent {
                        parent: opt("parent").unwrap_or_default(),
                        index,
                        kind: s("kind")?,
                        name: opt("name"),
                        style: opt("style"),
                        properties,
                    }
                }
                "removeComponent" => DesignerOp::RemoveComponent { node: s("node")? },
                "moveComponent" => DesignerOp::MoveComponent {
                    node: s("node")?,
                    parent: s("parent")?,
                    index,
                },
                "renameComponent" => DesignerOp::RenameComponent {
                    node: s("node")?,
                    name: opt("name"),
                },
                "setStyle" => DesignerOp::SetStyle {
                    node: s("node")?,
                    style: opt("style"),
                },
                "insertCode" => DesignerOp::InsertCode {
                    parent: s("parent")?,
                    index,
                    code: s("code")?,
                },
                "wrapComponents" => DesignerOp::WrapComponents {
                    nodes: op
                        .get("nodes")
                        .and_then(Json::as_array)
                        .and_then(|nodes| nodes.iter().map(|id| id.as_str().map(str::to_owned)).collect())
                        .ok_or_else(|| fail(format!("operation {i} needs a list 'nodes'")))?,
                    kind: s("kind")?,
                    name: opt("name"),
                },
                other => return Err(fail(format!("unknown designer operation '{other}'"))),
            })
        })
        .collect()
}

impl LspServer {
    fn hex_doc(&mut self, params: &Json) -> Result<(String, String), HexError> {
        let uri = params
            .get("textDocument")
            .and_then(|d| d.get("uri"))
            .and_then(Json::as_str)
            .ok_or_else(|| HexError::invalid("missing textDocument.uri"))?
            .to_owned();
        let path = self.paths.uri_to_virtual(&uri);
        if self.analysis.text(&path).is_err() {
            // Lazily load standalone single-file `.hor` documents from disk so
            // WP-3.9 requests succeed even without an initialized workspace folder.
            if let Some(fs_path) = super::uri::file_uri_to_path(&uri)
                && fs_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("hor"))
                && let Ok(meta) = std::fs::symlink_metadata(&fs_path)
                && meta.is_file()
                && meta.len() <= 4 * 1024 * 1024
                && let Ok(text) = std::fs::read_to_string(&fs_path)
            {
                let _ = self.analysis.set_file(&path, text);
            }
        }
        if self.analysis.text(&path).is_err() {
            return Err(HexError::new(
                codes::UNKNOWN_DOCUMENT,
                "unknownDocument",
                format!("'{uri}' is not in the workspace"),
            )
            .with("uri", Json::from(uri)));
        }
        Ok((uri, path))
    }

    /// Dispatch one `hidl/*` Hex request. `None` when the method is not a Hex extension.
    pub(super) fn hex_request(&mut self, method: &str, params: &Json) -> Option<Result<Json, HexError>> {
        Some(match method {
            "hidl/capabilities" => Ok(hex_capabilities()),
            "hidl/layoutTree" => self.req_hex_tree(params),
            "hidl/nodeAt" => self.req_hex_node_at(params),
            "hidl/preview" => self.req_hex_preview(params),
            "hidl/swatches" => self.req_hex_swatches(params),
            "hidl/assetThumbnail" => self.req_hex_thumbnail(params),
            "hidl/designerEdit" => self.req_hex_designer(params),
            "hidl/liveValues" => self.req_hex_live_values(params),
            "hidl/executionHeatmap" => self.req_hex_execution_heatmap(params),
            "hidl/blame" => self.req_hex_blame(params),
            "hidl/expandMacro" => self.req_hex_expand_macro(params),
            _ => return None,
        })
    }

    /// The document and the workspace files it imports, transitively.
    fn sample_modules(&self, path: &str) -> Vec<(String, String)> {
        use hidl_syntax::{NodeKind, ParseOptions, TokenKind, parse};
        let mut pending = vec![path.to_owned()];
        let mut seen = std::collections::BTreeSet::new();
        let mut out = vec![];
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) || out.len() >= 256 {
                continue;
            }
            let Ok(text) = self.analysis.text(&name) else { continue };
            let parsed = parse(text, ParseOptions::default());
            let ast = &parsed.ast;
            for &id in &ast.nodes[ast.root].children {
                let n = &ast.nodes[id];
                if n.kind == NodeKind::Import
                    && let Some(t) = ast.tokens_in(n.span).iter().find(|t| t.kind == TokenKind::String)
                    && let Some(import) = t
                        .span
                        .text(text)
                        .and_then(|q| hidl_compiler::import_path(&name, q))
                {
                    pending.push(import);
                }
            }
            out.push((name, text.to_owned()));
        }
        out
    }

    /// `hidl/liveValues { textDocument, budget? }` without telemetry: run
    /// the document in a sandbox under a step/time budget and publish the
    /// last value of each binding plus line hits (inline ghost values and
    /// heatmap gutters while typing, with no debug session).
    fn sample_live_values(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let budget = params.get("budget");
        let mut limits = crate::live::Budget::default();
        if let Some(n) = budget.and_then(|b| b.get("steps")).and_then(Json::as_u64) {
            limits.steps = n.clamp(1, 50_000_000);
        }
        if let Some(ms) = budget.and_then(|b| b.get("ms")).and_then(Json::as_u64) {
            limits.time = std::time::Duration::from_millis(ms.clamp(1, 10_000));
        }
        let files = self.sample_modules(&path);
        let modules: Vec<hidl_compiler::Module<'_>> = files
            .iter()
            .map(|(p, s)| hidl_compiler::Module { path: p, source: s })
            .collect();
        let run = crate::live::sample(&modules, &path, self.analysis.is_3d(), limits);
        let telemetry = &mut self.analysis.knowledge_mut().telemetry;
        let mut live = Json::object();
        for s in &run.values {
            telemetry.live_values.insert(
                s.name.clone(),
                crate::analysis::LiveValue {
                    value: s.value.clone(),
                    ty: Some(s.ty.to_owned()),
                    tick: None,
                    line: Some(s.line),
                },
            );
            let mut e = Json::object();
            e.insert("value", Json::from(s.value.as_str()));
            e.insert("type", Json::from(s.ty));
            e.insert("line", Json::Int(i64::from(s.line)));
            e.insert("writes", Json::Int(s.writes as i64));
            live.insert(s.name.clone(), e);
        }
        let hits = telemetry.line_hits.entry(path.clone()).or_default();
        hits.clear();
        let mut lines = Json::object();
        for (&line, &n) in &run.line_hits {
            hits.insert(line, n);
            lines.insert(line.to_string(), Json::Int(n as i64));
        }
        let (status, detail) = match &run.outcome {
            crate::live::Outcome::Finished => ("finished", Json::Null),
            crate::live::Outcome::Steps => ("stepBudget", Json::Null),
            crate::live::Outcome::Time => ("timeBudget", Json::Null),
            crate::live::Outcome::Fault { code, message, line } => {
                let mut f = Json::object();
                f.insert("code", Json::from(*code));
                f.insert("message", Json::from(message.as_str()));
                f.insert("line", Json::Int(i64::from(*line)));
                ("fault", f)
            }
            crate::live::Outcome::Unavailable(why) => ("unavailable", Json::from(why.as_str())),
        };
        let mut out = Json::object();
        out.insert("ok", Json::Bool(true));
        out.insert("uri", Json::from(uri));
        out.insert("source", Json::from("sample"));
        out.insert("status", Json::from(status));
        out.insert("detail", detail);
        out.insert("steps", Json::Int(run.steps as i64));
        out.insert("elapsedMicros", Json::Int(run.elapsed.as_micros() as i64));
        out.insert("liveValues", live);
        out.insert("lineHits", lines);
        Ok(out)
    }

    fn req_hex_live_values(&mut self, params: &Json) -> Result<Json, HexError> {
        let telemetry_fields = ["observedShapes", "liveValues", "lineHits", "tickCostsUs", "paused"];
        let pushes = telemetry_fields.iter().any(|k| params.get(k).is_some());
        if !pushes
            && params.get("textDocument").is_some()
            && params.get("sample").and_then(Json::as_bool) != Some(false)
        {
            return self.sample_live_values(params);
        }
        let mut updated = false;
        let telemetry = &mut self.analysis.knowledge_mut().telemetry;
        if let Some(shapes) = params.get("observedShapes").and_then(Json::as_object) {
            updated = true;
            for (recv, members) in shapes {
                if let Some(obj) = members.as_object() {
                    let target = telemetry.observed_shapes.entry(recv.clone()).or_default();
                    for (field, count) in obj {
                        if let Some(n) = count.as_u64() {
                            target.insert(field.clone(), n);
                        }
                    }
                }
            }
        }
        if let Some(values) = params.get("liveValues").and_then(Json::as_object) {
            updated = true;
            for (name, val) in values {
                if let Some(obj) = val.as_object()
                    && let Some(text) = obj.get("value").and_then(Json::as_str)
                {
                    telemetry.live_values.insert(
                        name.clone(),
                        crate::analysis::LiveValue {
                            value: text.to_owned(),
                            ty: obj.get("type").and_then(Json::as_str).map(str::to_owned),
                            tick: obj.get("tick").and_then(Json::as_u64),
                            line: obj
                                .get("line")
                                .and_then(Json::as_u64)
                                .and_then(|n| u32::try_from(n).ok()),
                        },
                    );
                }
            }
        }
        if let Some(heatmap) = params.get("lineHits").and_then(Json::as_object) {
            updated = true;
            for (path, lines) in heatmap {
                if let Some(obj) = lines.as_object() {
                    let target = telemetry.line_hits.entry(path.clone()).or_default();
                    for (line_str, count) in obj {
                        if let (Ok(line), Some(n)) = (line_str.parse::<u32>(), count.as_u64()) {
                            target.insert(line, n);
                        }
                    }
                }
            }
        }
        if let Some(costs) = params.get("tickCostsUs").and_then(Json::as_object) {
            updated = true;
            for (func, us) in costs {
                if let Some(n) = us.as_u64() {
                    telemetry.tick_costs_us.insert(func.clone(), n);
                }
            }
        }
        if let Some(paused) = params.get("paused") {
            updated = true;
            if matches!(paused, Json::Null) {
                telemetry.paused_line = None;
            } else if let (Some(path), Some(line)) = (
                paused.get("path").and_then(Json::as_str),
                paused
                    .get("line")
                    .and_then(Json::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
            ) {
                telemetry.paused_line = Some((path.to_owned(), line));
            }
        }

        if !updated && self.analysis.knowledge().telemetry.is_empty() {
            return Err(HexError::new(
                codes::NO_SESSION,
                "noSession",
                "No HIDL debug session is attached; live values are only reported from a real session",
            ));
        }

        let t = &self.analysis.knowledge().telemetry;
        let mut live = Json::object();
        for (name, val) in &t.live_values {
            let mut e = Json::object();
            e.insert("value", Json::from(val.value.as_str()));
            if let Some(ty) = &val.ty {
                e.insert("type", Json::from(ty.as_str()));
            }
            if let Some(tick) = val.tick {
                e.insert("tick", Json::Int(tick as i64));
            }
            if let Some(line) = val.line {
                e.insert("line", Json::Int(i64::from(line)));
            }
            live.insert(name.clone(), e);
        }
        let mut out = Json::object();
        out.insert("ok", Json::Bool(true));
        out.insert("liveValues", live);
        out.insert("observedShapeCount", Json::Int(t.observed_shapes.len() as i64));
        out.insert("heatmapFileCount", Json::Int(t.line_hits.len() as i64));
        out.insert("tickCostCount", Json::Int(t.tick_costs_us.len() as i64));
        Ok(out)
    }

    fn req_hex_execution_heatmap(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let entries = self
            .analysis
            .execution_heatmap(&path)
            .map_err(|e| HexError::new(codes::UNKNOWN_DOCUMENT, "unknownDocument", format!("{e:?}")))?;
        let mut out = Json::object();
        out.insert("uri", Json::from(uri));
        out.insert(
            "lines",
            Json::array(
                entries
                    .into_iter()
                    .map(|e| {
                        let mut o = Json::object();
                        o.insert("line", Json::Int(i64::from(e.line)));
                        o.insert("count", Json::Int(e.count as i64));
                        o
                    })
                    .collect(),
            ),
        );
        Ok(out)
    }

    fn req_hex_blame(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let pos = params
            .get("position")
            .and_then(parse_position)
            .ok_or_else(|| HexError::invalid("missing position"))?;
        let hover = self
            .analysis
            .hover(&path, pos)
            .map_err(|e| HexError::invalid(format!("{e:?}")))?;
        let mut out = Json::object();
        out.insert("uri", Json::from(uri));
        if let Some(h) = hover
            && let Some(blame) = self.analysis.knowledge().blame.get(&h.name)
        {
            let mut b = Json::object();
            b.insert("symbol", Json::from(h.name.as_str()));
            b.insert("author", Json::from(blame.author.as_str()));
            b.insert("commit", Json::from(blame.commit.as_str()));
            b.insert("summary", Json::from(blame.summary.as_str()));
            if let Some(ts) = &blame.timestamp {
                b.insert("timestamp", Json::from(ts.as_str()));
            }
            out.insert("blame", b);
        } else {
            out.insert("blame", Json::Null);
        }
        Ok(out)
    }

    fn req_hex_expand_macro(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let pos = params
            .get("position")
            .and_then(parse_position)
            .ok_or_else(|| HexError::invalid("missing position"))?;
        let expanded = self
            .analysis
            .expand_macro(&path, pos)
            .map_err(|e| HexError::invalid(format!("{e:?}")))?;
        let mut out = Json::object();
        out.insert("uri", Json::from(uri));
        if let Some(exp) = expanded {
            let mut o = Json::object();
            o.insert("name", Json::from(exp.name));
            o.insert("expandedSource", Json::from(exp.expanded_source));
            o.insert(
                "members",
                Json::array(exp.members.into_iter().map(Json::from).collect()),
            );
            if let Some(origin) = exp.origin_path {
                o.insert("originPath", Json::from(origin));
            }
            if let Some(line) = exp.origin_line {
                o.insert("originLine", Json::Int(line as i64));
            }
            out.insert("expansion", o);
        } else {
            out.insert("expansion", Json::Null);
        }
        Ok(out)
    }

    fn req_hex_tree(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let tree = self
            .analysis
            .design_tree(&path)
            .map_err(|e| HexError::new(codes::UNKNOWN_DOCUMENT, "unknownDocument", format!("{e:?}")))?;
        let selected = match params.get("position").and_then(parse_position) {
            Some(pos) => self.analysis.design_node_at(&path, pos).ok().flatten(),
            None => None,
        };
        Ok(design_tree_json(&tree, &uri, self.client_versions.get(&path).copied(), selected.as_deref()))
    }

    fn req_hex_node_at(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let pos = params
            .get("position")
            .and_then(parse_position)
            .ok_or_else(|| HexError::invalid("missing position"))?;
        let node = self
            .analysis
            .design_node_at(&path, pos)
            .map_err(|e| HexError::invalid(format!("{e:?}")))?;
        let mut o = Json::object();
        o.insert("uri", Json::from(uri));
        o.insert("version", version_json(self.client_versions.get(&path).copied()));
        o.insert("node", node.map_or(Json::Null, Json::from));
        Ok(o)
    }

    fn req_hex_preview(&mut self, params: &Json) -> Result<Json, HexError> {
        let (_, path) = self.hex_doc(params)?;
        let mut options = PreviewOptions::default();
        if let Some(n) = params.get("maxItems").and_then(Json::as_usize) {
            options.max_items = n;
        }
        if let Some(n) = params.get("templateNesting").and_then(Json::as_usize) {
            options.template_nesting = n;
        }
        if let Some(b) = params.get("samples").and_then(Json::as_bool) {
            options.samples = b;
        }
        let preview = self
            .analysis
            .preview(&path, options)
            .map_err(|e| HexError::new(codes::UNKNOWN_DOCUMENT, "unknownDocument", format!("{e:?}")))?;
        let paths = &self.paths;
        let map = |p: &str| paths.virtual_to_uri(p);
        Ok(preview_json(&preview, self.client_versions.get(&path).copied(), &map))
    }

    fn req_hex_swatches(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let text = self.analysis.text(&path).unwrap_or("").to_owned();
        let colors = self.analysis.document_colors(&path).map_err(|e| HexError::invalid(format!("{e:?}")))?;
        let mut document = vec![];
        for c in colors {
            let literal = match (self.analysis.offset(&path, c.range.start), self.analysis.offset(&path, c.range.end)) {
                (Ok(a), Ok(b)) => text.get(a..b).unwrap_or("").to_owned(),
                _ => String::new(),
            };
            let mut j = Json::object();
            j.insert("range", range_to_json(c.range));
            j.insert("color", color_json(c.color));
            j.insert("literal", Json::from(literal));
            j.insert(
                "presentations",
                Json::array(color_presentations(c.color).into_iter().map(Json::from).collect()),
            );
            document.push(j);
        }
        let mut theme = vec![];
        let mut seen = std::collections::BTreeSet::new();
        for tc in &self.analysis.knowledge().theme_colors {
            if let Some(c) = parse_color(&tc.hex)
                && seen.insert(tc.name.clone())
            {
                let mut j = Json::object();
                j.insert("name", Json::from(tc.name.as_str()));
                j.insert("hex", Json::from(tc.hex.as_str()));
                j.insert("color", color_json(c));
                j.insert("recent", Json::Bool(tc.recent));
                j.insert("source", Json::from("host"));
                theme.push(j);
            }
        }
        for (name, literal) in self.analysis.workspace_theme_colors(&path) {
            if let Some(c) = parse_color(&literal)
                && seen.insert(name.clone())
            {
                let mut j = Json::object();
                j.insert("name", Json::from(name));
                j.insert("hex", Json::from(literal));
                j.insert("color", color_json(c));
                j.insert("recent", Json::Bool(false));
                j.insert("source", Json::from("workspace"));
                theme.push(j);
            }
        }
        let mut o = Json::object();
        o.insert("uri", Json::from(uri));
        o.insert("version", version_json(self.client_versions.get(&path).copied()));
        o.insert("document", Json::array(document));
        o.insert("theme", Json::array(theme));
        Ok(o)
    }

    fn req_hex_designer(&mut self, params: &Json) -> Result<Json, HexError> {
        let (uri, path) = self.hex_doc(params)?;
        let sent = params
            .get("textDocument")
            .and_then(|d| d.get("version"))
            .and_then(Json::as_i64)
            .ok_or_else(|| HexError::invalid("designer edits need textDocument.version"))?;
        let Some(&current) = self.client_versions.get(&path) else {
            return Err(HexError::new(
                codes::DOCUMENT_NOT_OPEN,
                "documentNotOpen",
                "designer edits need the document open with textDocument/didOpen",
            ));
        };
        if sent != current {
            return Err(HexError::new(
                codes::STALE_VERSION,
                "staleVersion",
                format!("the edit was made on version {sent}, the document is at {current}"),
            )
            .with("expected", Json::Int(current))
            .with("received", Json::Int(sent)));
        }
        let ops = designer_ops_from_json(
            params
                .get("operations")
                .and_then(Json::as_array)
                .ok_or_else(|| HexError::invalid("missing operations"))?,
        )?;
        let result = self.analysis.designer_edits(&path, &ops)?;
        let mut doc_id = Json::object();
        doc_id.insert("uri", Json::from(uri.as_str()));
        doc_id.insert("version", Json::Int(current));
        let mut change = Json::object();
        change.insert("textDocument", doc_id);
        change.insert("edits", Json::array(result.edits.iter().map(text_edit_json).collect()));
        let mut edit = Json::object();
        edit.insert("documentChanges", Json::array(vec![change]));
        let mut o = Json::object();
        o.insert("uri", Json::from(uri));
        o.insert("version", Json::Int(current));
        o.insert("changed", Json::Bool(result.changed));
        o.insert("edit", edit);
        o.insert(
            "nodes",
            Json::array(result.nodes.iter().map(|n| n.as_deref().map_or(Json::Null, Json::from)).collect()),
        );
        Ok(o)
    }

    fn req_hex_thumbnail(&mut self, params: &Json) -> Result<Json, HexError> {
        let asset = params
            .get("path")
            .and_then(Json::as_str)
            .ok_or_else(|| HexError::invalid("missing path"))?
            .to_owned();
        let normalized = asset.replace('\\', "/");
        if normalized.is_empty()
            || normalized.starts_with('/')
            || normalized.contains(':')
            || normalized.split('/').any(|s| s == "..")
        {
            return Err(HexError::new(
                codes::ASSET_OUTSIDE_ROOTS,
                "assetOutsideRoots",
                format!("'{asset}' must be a relative path inside an asset root"),
            ));
        }
        let mut roots: Vec<PathBuf> = self.asset_roots.clone();
        if let Some(doc_uri) = params.get("textDocument").and_then(|d| d.get("uri")).and_then(Json::as_str)
            && let Some(file) = uri::file_uri_to_path(doc_uri)
            && let Some(dir) = file.parent()
        {
            roots.push(dir.to_path_buf());
        }
        roots.extend(self.paths.roots().iter().cloned());
        let indexed = self.analysis.knowledge().assets.iter().find(|a| a.path == normalized).cloned();
        let inline = params.get("inline").and_then(Json::as_bool).unwrap_or(false);
        let max_inline = params
            .get("maxInlineBytes")
            .and_then(Json::as_u64)
            .unwrap_or(MAX_INLINE_BYTES)
            .min(MAX_INLINE_BYTES);
        let mut o = Json::object();
        o.insert("path", Json::from(normalized.as_str()));
        o.insert(
            "kind",
            Json::from(indexed.as_ref().map_or_else(|| kind_from_extension(&normalized).to_owned(), |a| a.kind.clone())),
        );
        o.insert("indexed", Json::Bool(indexed.is_some()));
        let Some(file) = locate_asset(&roots, &normalized) else {
            o.insert("exists", Json::Bool(false));
            return Ok(o);
        };
        let meta = fs::metadata(&file).map_err(|e| HexError::invalid(format!("{}: {e}", file.display())))?;
        o.insert("exists", Json::Bool(true));
        o.insert("uri", Json::from(uri::path_to_file_uri(&file)));
        o.insert("bytes", Json::from(meta.len()));
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64);
        o.insert("modified", Json::from(modified));
        o.insert("cacheKey", Json::from(format!("{:x}-{:x}", meta.len(), modified)));
        if meta.len() > MAX_ASSET_BYTES {
            o.insert("tooLarge", Json::Bool(true));
            return Ok(o);
        }
        let mut head = Vec::new();
        fs::File::open(&file)
            .and_then(|f| f.take(HEADER_BYTES).read_to_end(&mut head))
            .map_err(|e| HexError::invalid(format!("{}: {e}", file.display())))?;
        if let Some((format, width, height)) = image_header(&head) {
            let mut img = Json::object();
            img.insert("format", Json::from(format));
            img.insert("width", Json::from(width));
            img.insert("height", Json::from(height));
            o.insert("image", img);
        }
        if inline {
            if meta.len() <= max_inline {
                let bytes = fs::read(&file).map_err(|e| HexError::invalid(format!("{}: {e}", file.display())))?;
                o.insert("data", Json::from(base64(&bytes)));
            } else {
                o.insert("inlineSkipped", Json::Bool(true));
            }
        }
        Ok(o)
    }
}

/// The first root holding `relative` as a regular file that stays inside that root.
fn locate_asset(roots: &[PathBuf], relative: &str) -> Option<PathBuf> {
    for root in roots {
        let Ok(base) = fs::canonicalize(root) else {
            continue;
        };
        let candidate = base.join(Path::new(relative));
        let Ok(real) = fs::canonicalize(&candidate) else {
            continue;
        };
        if real.starts_with(&base) && fs::metadata(&real).is_ok_and(|m| m.is_file()) {
            return Some(real);
        }
    }
    None
}

fn kind_from_extension(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "qoi" | "dds" | "ktx2" | "tga" => "image",
        "wav" | "ogg" | "mp3" | "flac" | "opus" => "audio",
        "ttf" | "otf" | "woff" | "woff2" => "font",
        "hor" => "hidl",
        "glsl" | "wgsl" | "hlsl" | "spv" => "shader",
        _ => "file",
    }
}

fn be16(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?)))
}
fn le16(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?)))
}
fn be32(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?)))
}
fn le32(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?)))
}
fn le24(b: &[u8], i: usize) -> Option<u64> {
    let s = b.get(i..i + 3)?;
    Some(u64::from(s[0]) | (u64::from(s[1]) << 8) | (u64::from(s[2]) << 16))
}

/// Format and pixel size from an image file's header, without decoding pixels.
pub fn image_header(b: &[u8]) -> Option<(&'static str, u64, u64)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.get(12..16) == Some(&b"IHDR"[..]) {
        return Some(("png", be32(b, 16)?, be32(b, 20)?));
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        return Some(("gif", le16(b, 6)?, le16(b, 8)?));
    }
    if b.starts_with(b"BM") {
        let w = le32(b, 18)? as u32 as i32;
        let h = le32(b, 22)? as u32 as i32;
        return Some(("bmp", u64::from(w.unsigned_abs()), u64::from(h.unsigned_abs())));
    }
    if b.starts_with(b"qoif") {
        return Some(("qoi", be32(b, 4)?, be32(b, 8)?));
    }
    if b.starts_with(b"DDS ") {
        return Some(("dds", le32(b, 16)?, le32(b, 12)?));
    }
    if b.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n") {
        return Some(("ktx2", le32(b, 20)?, le32(b, 24)?));
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(&b"WEBP"[..]) {
        return match b.get(12..16)? {
            b"VP8 " => Some(("webp", le16(b, 26)? & 0x3fff, le16(b, 28)? & 0x3fff)),
            b"VP8L" => {
                let bits = le32(b, 21)?;
                Some(("webp", (bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            b"VP8X" => Some(("webp", le24(b, 24)? + 1, le24(b, 27)? + 1)),
            _ => None,
        };
    }
    if b.starts_with(&[0xff, 0xd8]) {
        let mut i = 2;
        while i + 4 <= b.len() {
            if b[i] != 0xff {
                i += 1;
                continue;
            }
            let marker = b[i + 1];
            if marker == 0xff {
                i += 1;
                continue;
            }
            if matches!(marker, 0xd0..=0xd9 | 0x01) {
                i += 2;
                continue;
            }
            let len = be16(b, i + 2)? as usize;
            if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                return Some(("jpeg", be16(b, i + 7)?, be16(b, i + 5)?));
            }
            i += 2 + len;
        }
    }
    None
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}
