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
const FIELDS: [&str; 8] = ["slot", "layer", "model", "fabric", "bone", "covers", "covers_garments", "support"];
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
            "layer" if !matches!(item.value, Value::Number(number) if number.unit.is_empty()
                && number.value().fract() == 0.0 && (0.0..=9.0).contains(&number.value())) => {
                found.push(told(item.span, "T010", "'layer' must be a whole number from 0 to 9.".into()));
            }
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
            "covers" => check_cover_list(&mut found, item),
            "covers_garments" => match &item.value {
                Value::Block(models) => {
                    for model in models {
                        if model.key.is_empty() {
                            found.push(told(model.key_span, "T010", "Expected the path of a lower garment model.".into()));
                        }
                        check_cover_list(&mut found, &model.item);
                    }
                }
                _ => found.push(told(item.span, "T010", "'covers_garments' must be an object keyed by model path.".into())),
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

fn check_cover_list(found: &mut Vec<Finding>, item: &Item) {
    let Value::List(parts) = &item.value else {
        found.push(told(item.span, "T010", "Expected a list of body zones, for example `[\"torso\", \"arms\"]`.".into()));
        return;
    };
    for part in parts {
        if !matches!(&part.value, Value::Text(name) if is_band(name)) {
            one_of(found, part, &PARTS, "part of the body");
        }
    }
}

fn is_share(item: &Item) -> bool {
    matches!(item.value, Value::Number(number) if number.unit.is_empty() && (0.0..=1.0).contains(&number.value()))
}

/// A region can also name one of its numbered bands, with a side where applicable.
fn is_band(name: &str) -> bool {
    let Some((region, rest)) = name.split_once('.') else { return false };
    match region {
        "chest" | "belly" => matches!(rest, "1" | "2"),
        "hips" | "buttocks" => matches!(rest, "1" | "2" | "3" | "4"),
        "upper_arms" | "forearms" | "thighs" | "calves" | "hands" | "feet" => {
            let Some((side, band)) = rest.split_once('.') else { return false };
            matches!(side, "left" | "right")
                && (band == "1" || !matches!(region, "hands" | "feet") && matches!(band, "2" | "3" | "4"))
        }
        _ => false,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garment_layer_is_optional_and_accepts_only_whole_numbers_from_zero_to_nine() {
        let findings = |layer: &str| {
            let source = format!(r#"let garment = {{ slot: "top", model: "shirt.glb"{layer} }};"#);
            let parsed = hidl_syntax::parse(&source, Default::default());
            assert!(parsed.errors.is_empty(), "{source}");
            check(&parsed.ast, &|_| None)
        };
        assert!(findings("").is_empty());
        for layer in 0..=9 {
            assert!(findings(&format!(", layer: {layer}")).is_empty());
        }
        for value in ["-1", "10", "3.5", "3px", r#""3""#, "true"] {
            let errors = findings(&format!(", layer: {value}"));
            assert_eq!(errors.len(), 1, "{value}");
            assert_eq!(errors[0].message, "'layer' must be a whole number from 0 to 9.");
        }
    }

    #[test]
    fn garment_cover_maps_use_model_paths_and_numbered_bands() {
        let text = r#"let garment = {
            slot: "legs",
            model: "clothes/pants.glb",
            covers: ["belly", "buttocks.4"],
            covers_garments: {
                "clothes/briefs.glb": [],
                "clothes/tights.glb": ["calves.left.2"]
            }
        };"#;
        let parsed = hidl_syntax::parse(text, Default::default());
        assert!(parsed.errors.is_empty());
        assert!(check(&parsed.ast, &|_| None).is_empty());
        let bad = hidl_syntax::parse(&text.replace("calves.left.2", "calves.left.5"), Default::default());
        assert_eq!(check(&bad.ast, &|_| None).len(), 1);
    }
}
