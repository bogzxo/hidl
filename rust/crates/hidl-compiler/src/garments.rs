//! A garment, `jacket.garment.hor`: what belongs into it, and what is wrong in one.
//!
//! ```hor
//! let garment = {
//!     slot: "outer",
//!     model: "clothes/jacket.glb",
//!     fabric: "materials/leather.material.hor",
//!     covers: ["torso", "arms"],
//!     support: { chest: 0.15 },
//! };
//! ```
use crate::gameplay::Finding;
use hidl_syntax::{
    Ast, Span,
    data::{self, Entry, Item, Value},
};

pub use crate::gameplay::schema::GARMENT_SLOTS as SLOTS;

/// What the declaration is called.
pub const NAME: &str = "garment";
const FIELDS: [&str; 6] = ["slot", "model", "fabric", "bone", "covers", "support"];
/// The parts of a body that a garment can cover. The last three are several of them.
const PARTS: [&str; 15] = [
    "head", "neck", "chest", "belly", "hips", "buttocks", "upper_arms", "forearms", "hands", "thighs", "calves", "feet", "torso", "arms", "legs",
];
/// The soft parts of a body that a garment can hold.
const HELD: [&str; 6] = ["chest", "belly", "buttocks", "thighs", "calves", "arms"];

pub fn is_garment(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".garment.hor")
}

/// What is wrong in a garment without a syntax error. `missing` says it of a file that isn't there.
pub fn check(ast: &Ast, missing: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let (data, wrong) = data::read_declared(ast.source(), NAME);
    let finding = |d: hidl_syntax::Diagnostic| Finding { span: d.span, code: d.code, message: d.message, suggestion: None };
    let mut found: Vec<Finding> = wrong.into_iter().map(finding).collect();
    let Some(data) = data.filter(|_| found.is_empty()) else { return found };
    known(&mut found, &data.entries, &FIELDS, "A garment");
    for (name, form) in [("slot", "slot: \"outer\""), ("model", "model: \"clothes/jacket.glb\"")] {
        if !data.entries.iter().any(|entry| entry.key == name) {
            found.push(told(data.kind_span, "T003", format!("A garment requires `{name}`, for example `{form}`.")));
        }
    }
    for Entry { key, item, .. } in &data.entries {
        match &**key {
            "slot" => one_of(&mut found, item, &SLOTS, "slot"),
            "model" | "fabric" => match &item.value {
                Value::Text(path) if *key == "fabric" && !path.ends_with(".material.hor") => {
                    found.push(told(item.span, "T010", "'fabric' must be a material file, for example `\"materials/wool.material.hor\"`.".into()));
                }
                Value::Text(path) => found.extend(missing(path).map(|message| told(item.span, "T019", message))),
                _ => found.push(told(item.span, "T010", format!("'{key}' must be the path of a file in quotes."))),
            },
            "bone" if !matches!(item.value, Value::Text(_)) => {
                found.push(told(item.span, "T010", "'bone' must be the name of a bone in quotes, for example `\"head\"`.".into()));
            }
            "covers" => match &item.value {
                Value::List(parts) => parts.iter().for_each(|part| one_of(&mut found, part, &PARTS, "part of the body")),
                _ => found.push(told(item.span, "T010", "'covers' must be a list, for example `[\"torso\", \"arms\"]`.".into())),
            },
            "support" => match &item.value {
                Value::Block(parts) => {
                    known(&mut found, parts, &HELD, "'support'");
                    found.extend(parts.iter().filter(|part| !is_share(&part.item)).map(|part| {
                        told(part.item.span, "T010", format!("'{}' must be a number from 0 to 1.", part.key))
                    }));
                }
                _ => found.push(told(item.span, "T010", "'support' must be a block, for example `{ chest: 0.15 }`.".into())),
            },
            _ => {}
        }
    }
    found
}

fn told(span: Span, code: &'static str, message: String) -> Finding {
    Finding { span, code, message, suggestion: None }
}

fn is_share(item: &Item) -> bool {
    matches!(item.value, Value::Number(number) if number.unit.is_empty() && (0.0..=1.0).contains(&number.value()))
}

fn known(found: &mut Vec<Finding>, entries: &[Entry], names: &[&str], what: &str) {
    for entry in entries.iter().filter(|entry| !names.contains(&&*entry.key)) {
        let message = format!("{what} has no field '{}'.", entry.key);
        found.push(Finding::unknown(entry.key_span, "T003", message, &entry.key, names.iter().copied()));
    }
}

/// A text that has to be one of `names`.
fn one_of(found: &mut Vec<Finding>, item: &Item, names: &[&str], what: &str) {
    if !matches!(&item.value, Value::Text(name) if names.contains(&name.as_str())) {
        let names: Vec<_> = names.iter().map(|name| format!("`\"{name}\"`")).collect();
        found.push(told(item.span, "T010", format!("Unknown {what}. Available: {}.", names.join(", "))));
    }
}
