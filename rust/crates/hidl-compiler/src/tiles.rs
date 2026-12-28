//! A painted map, `cave.tiles.hor`: what belongs into it, and what is wrong in one.
//!
//! ```hor
//! tiles {
//!     size: (16, 16),
//!     sets: { cave: { image: "assets/tiles/cave.png", kinds: { "#": { tile: (0, 0), solid: true } } } },
//!     layers: { ground: { at: (-4, 2), rows: ["", "..##..", "######"] } },
//! }
//! ```
use crate::gameplay::Finding;
use hidl_syntax::{
    Ast, Span,
    data::{self, Entry, Item, Value},
};
use std::collections::{BTreeMap, BTreeSet};

/// The word in front of the block.
pub const KIND: &str = "tiles";
/// What stands in the rows where nothing is.
pub const EMPTY: char = '.';
/// The most pixels a tile has along a side.
const LARGEST: f64 = 4096.0;
/// No map goes further than this from the place of its entity.
const FARTHEST: f64 = 1_000_000.0;
/// The most cells of the rectangle around all layers. A game has room for every one of them.
const MOST_CELLS: f64 = 16_777_216.0;

pub fn is_tiles(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".tiles.hor")
}

/// Something that a map or a part of it says about itself.
pub struct Field {
    pub name: &'static str,
    /// How it is written, such as `(16, 16)`.
    pub form: &'static str,
    pub doc: &'static str,
    pub is_needed: bool,
}

const fn field(name: &'static str, form: &'static str, doc: &'static str) -> Field {
    Field { name, form, doc, is_needed: false }
}

const fn needed(name: &'static str, form: &'static str, doc: &'static str) -> Field {
    Field { name, form, doc, is_needed: true }
}

/// The fields of the map itself.
pub const MAP: &[Field] = &[
    needed("size", "(16, 16)", "Cell size in pixels, horizontal and vertical"),
    field("sets", "{ cave: { … } }", "Named images with tiles"),
    field("layers", "{ ground: { … } }", "Painted layers, from back to front"),
];

pub const SET: &[Field] = &[
    needed("image", "\"assets/tiles/cave.png\"", "Project path of the tile image"),
    field("size", "(16, 32)", "Tile size in pixels, if different from the cell size. The tile is aligned to the lower left corner of its cell"),
    field("margin", "0", "Margin around all tiles of the image, in pixels"),
    field("spacing", "0", "Spacing between two tiles of the image, in pixels"),
    field("kinds", "{ \"#\": { … } }", "Available tiles, each with the character that represents it in the rows"),
];

pub const TILE: &[Field] = &[
    needed("tile", "(0, 0)", "Column and row in the image, from the top left"),
    field("solid", "false", "Whether the tile is solid"),
    field("flip_x", "false", "Flips the tile horizontally"),
    field("flip_y", "false", "Flips the tile vertically"),
    field("turn", "90deg", "Counterclockwise rotation after flipping: `90deg`, `180deg` or `270deg`"),
];

pub const LAYER: &[Field] = &[
    field("at", "(0, 0)", "Cell of the first character of the first row. The lower left corner of `(0, 0)` is the position of the entity, y points up"),
    field("front", "false", "Whether the layer is rendered in front of moving objects"),
    field("visible", "true", "Whether the layer is rendered. Its solid tiles collide either way"),
    needed("rows", "[\"..##\", \"####\"]", "One text per row, top row first. Each character is one cell, `.` is empty"),
];

/// What is wrong in a map without a syntax error. `missing` says it of a file that isn't there.
pub fn check(ast: &Ast, missing: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let data = match data::read(ast.source()) {
        Ok(data) => data,
        Err(wrong) => {
            let finding = |d: hidl_syntax::Diagnostic| Finding { span: d.span, code: d.code, message: d.message, suggestion: None };
            return wrong.into_iter().map(finding).collect();
        }
    };
    let mut check = Check { missing, signs: BTreeMap::new(), found: vec![] };
    if data.kind != KIND {
        check.wrong(data.kind_span, "T010", format!("A tilemap must start with `{KIND} {{`."));
        return check.found;
    }
    check.map(&data.entries, data.kind_span);
    check.found
}

struct Check<'a> {
    missing: &'a dyn Fn(&str) -> Option<String>,
    /// Each sign with the set that has it. The rows are read after all sets, wherever they stand.
    signs: BTreeMap<char, String>,
    found: Vec<Finding>,
}

fn get<'d, 's>(entries: &'d [Entry<'s>], name: &str) -> Option<&'d Item<'s>> {
    entries.iter().find(|entry| entry.key == name).map(|entry| &entry.item)
}

/// A whole number without a unit.
fn whole(item: &Item) -> Option<f64> {
    match item.value {
        Value::Number(number) if number.unit.is_empty() => Some(number.value()).filter(|value| value.fract() == 0.0),
        _ => None,
    }
}

fn pair(item: &Item) -> Option<[f64; 2]> {
    match &item.value {
        Value::Vector(items) if items.len() == 2 => Some([whole(&items[0])?, whole(&items[1])?]),
        _ => None,
    }
}

/// How many cells the rectangle around everything that is painted has. A row counts from its first
/// tile to its last.
fn cells(layers: &Item) -> f64 {
    let (mut from, mut to) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let Value::Block(layers) = &layers.value else { return 0.0 };
    for layer in layers {
        let Value::Block(fields) = &layer.item.value else { continue };
        let Some(Item { value: Value::List(rows), .. }) = get(fields, "rows") else { continue };
        let [x, y] = get(fields, "at").and_then(pair).unwrap_or_default();
        for (below, row) in rows.iter().enumerate() {
            let Value::Text(text) = &row.value else { continue };
            let tiles = text.trim_start_matches(EMPTY);
            let (x, y) = (x + (text.len() - tiles.len()) as f64, y - below as f64);
            let width = tiles.trim_end_matches(|sign: char| sign == EMPTY || sign.is_whitespace()).chars().count();
            if width > 0 {
                from = [from[0].min(x), from[1].min(y)];
                to = [to[0].max(x + width as f64), to[1].max(y + 1.0)];
            }
        }
    }
    if from[0] < to[0] { (to[0] - from[0]) * (to[1] - from[1]) } else { 0.0 }
}

impl Check<'_> {
    fn wrong(&mut self, span: Span, code: &'static str, message: impl Into<String>) {
        self.found.push(Finding { span, code, message: message.into(), suggestion: None });
    }

    /// The entries of a block, `{ … }`.
    fn block<'d, 's>(&mut self, item: &'d Item<'s>, what: &str) -> &'d [Entry<'s>] {
        match &item.value {
            Value::Block(entries) => entries,
            _ => {
                self.wrong(item.span, "T010", format!("{what} must be a block `{{ … }}`."));
                &[]
            }
        }
    }

    /// Whether everything that is there is known, and everything that is needed is there. `what` is such as `A layer`.
    fn fields(&mut self, entries: &[Entry], known: &[Field], what: &str, name: Span) {
        for entry in entries {
            if known.iter().all(|field| field.name != entry.key) {
                let message = format!("{what} has no field '{}'.", entry.key);
                let names = known.iter().map(|field| field.name);
                self.found.push(Finding::unknown(entry.key_span, "T003", message, &entry.key, names));
            }
        }
        for field in known.iter().filter(|field| field.is_needed) {
            if get(entries, field.name).is_none() {
                self.wrong(name, "T003", format!("{what} requires `{}`, for example `{}: {}`.", field.name, field.name, field.form));
            }
        }
    }

    fn flags(&mut self, entries: &[Entry], names: &[&str]) {
        for entry in entries.iter().filter(|entry| names.contains(&&*entry.key)) {
            if !matches!(entry.item.value, Value::Bool(_)) {
                self.wrong(entry.item.span, "T010", format!("'{}' must be `true` or `false`.", entry.key));
            }
        }
    }

    fn size(&mut self, entries: &[Entry]) {
        let Some(item) = get(entries, "size") else { return };
        let fits = pair(item).is_some_and(|size| size.iter().all(|side| (1.0..=LARGEST).contains(side)));
        if !fits {
            self.wrong(item.span, "T010", "'size' must be two integers from 1 to 4096 (pixels), for example `(16, 16)`.");
        }
    }

    fn map(&mut self, entries: &[Entry], name: Span) {
        self.fields(entries, MAP, "A map", name);
        self.size(entries);
        if let Some(sets) = get(entries, "sets") {
            for set in self.block(sets, "'sets'") {
                self.set(set);
            }
        }
        if let Some(layers) = get(entries, "layers") {
            for layer in self.block(layers, "'layers'") {
                self.layer(layer);
            }
            if cells(layers) > MOST_CELLS {
                let message = "The tilemap exceeds the limit of 16777216 cells. All layers count together, from the first tile to the last.";
                self.wrong(name, "T010", message);
            }
        }
    }

    fn set(&mut self, set: &Entry) {
        let entries = self.block(&set.item, "A set");
        if !matches!(set.item.value, Value::Block(_)) {
            return;
        }
        self.fields(entries, SET, "A set", set.key_span);
        self.size(entries);
        if let Some(image) = get(entries, "image") {
            match &image.value {
                Value::Text(path) => {
                    if let Some(message) = (self.missing)(path) {
                        self.wrong(image.span, "T019", message);
                    }
                }
                _ => self.wrong(image.span, "T010", "'image' must be the path of an image in quotes, for example `\"assets/tiles/cave.png\"`."),
            }
        }
        for name in ["margin", "spacing"] {
            let Some(item) = get(entries, name) else { continue };
            if whole(item).is_none_or(|pixels| !(0.0..=LARGEST).contains(&pixels)) {
                self.wrong(item.span, "T010", format!("'{name}' must be an integer from 0 to 4096 (pixels)."));
            }
        }
        let Some(kinds) = get(entries, "kinds") else { return };
        for kind in self.block(kinds, "'kinds'") {
            self.kind(kind, &set.key);
        }
    }

    fn kind(&mut self, kind: &Entry, set: &str) {
        let mut signs = kind.key.chars();
        match (signs.next(), signs.next()) {
            (Some(EMPTY), None) => self.wrong(kind.key_span, "T010", "`.` is reserved for empty cells and can't be used for a tile."),
            (Some(sign), None) if !sign.is_whitespace() && !sign.is_control() && !matches!(sign, '"' | '\\') => {
                if let Some(other) = self.signs.insert(sign, set.to_owned()) {
                    let message = format!("Duplicate tile '{sign}', already defined in the set '{other}'. Characters must be unique in the tilemap.");
                    self.wrong(kind.key_span, "R003", message);
                }
            }
            _ => self.wrong(
                kind.key_span,
                "T010",
                "A tile must be named by a single character, for example `\"#\"`. Spaces, `\"` and `\\` aren't allowed.",
            ),
        }
        let entries = self.block(&kind.item, "A tile");
        if !matches!(kind.item.value, Value::Block(_)) {
            return;
        }
        self.fields(entries, TILE, "A tile", kind.key_span);
        self.flags(entries, &["solid", "flip_x", "flip_y"]);
        if let Some(tile) = get(entries, "tile")
            && pair(tile).is_none_or(|place| place.iter().any(|at| *at < 0.0))
        {
            self.wrong(tile.span, "T010", "'tile' must be a column and a row from the top left, starting at 0, for example `(3, 0)`.");
        }
        if let Some(turn) = get(entries, "turn") {
            let fits = match turn.value {
                Value::Number(number) => number.unit == "deg" && [0.0, 90.0, 180.0, 270.0].contains(&number.value()),
                _ => false,
            };
            if !fits {
                self.wrong(turn.span, "T010", "A tile can only be rotated by `90deg`, `180deg` or `270deg`.");
            }
        }
    }

    fn layer(&mut self, layer: &Entry) {
        let entries = self.block(&layer.item, "A layer");
        if !matches!(layer.item.value, Value::Block(_)) {
            return;
        }
        self.fields(entries, LAYER, "A layer", layer.key_span);
        self.flags(entries, &["front", "visible"]);
        if let Some(at) = get(entries, "at")
            && pair(at).is_none_or(|place| place.iter().any(|at| at.abs() > FARTHEST))
        {
            self.wrong(at.span, "T010", "'at' must be a cell with two integers, for example `(-4, 2)`.");
        }
        let Some(rows) = get(entries, "rows") else { return };
        let Value::List(all) = &rows.value else {
            return self.wrong(rows.span, "T010", "'rows' must be a list of texts, for example `[\"..##\", \"####\"]`.");
        };
        // The same sign is wrong once in a layer, however often it was painted.
        let mut told = BTreeSet::new();
        for row in all {
            let Value::Text(text) = &row.value else {
                self.wrong(row.span, "T010", "A row must be text, for example `\"..##\"`.");
                continue;
            };
            for (at, sign) in text.trim_end().char_indices() {
                if sign == EMPTY || self.signs.contains_key(&sign) || !told.insert(sign) {
                    continue;
                }
                // Behind the quote. With a `\` before it the place in the file is another one, so it is the whole row.
                let start = row.span.start + 1 + at;
                let is_plain = row.span.end - row.span.start == text.len() + 2;
                let span = if is_plain { Span { start, end: start + sign.len_utf8() } } else { row.span };
                let message = match sign.is_whitespace() {
                    true => "Use `.` for an empty cell, not a space.".to_owned(),
                    false => format!("Tile '{sign}' isn't defined in the `kinds` of any set."),
                };
                self.wrong(span, "T010", message);
            }
        }
    }
}
