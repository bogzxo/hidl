//! Presets, `environments/storm.environment.hor` and `materials/brick.material.hor`, read and compared with the fields that the
//! `Environment3D` or `Material3D` of a scene has. The engine, Hex and the check ask here, so what one of them takes the others take too.

use crate::{gameplay::Finding, world};
use hidl_syntax::{Ast, Diagnostic};
pub use hidl_syntax::presets::{Kind, Preset, is_preset};

/// Whether a preset can have this field. Of an environment, all that doesn't depend on the weather, the place or the hour belongs
/// to the scene, such as what the graphics card has time for. Of a material, what says where it goes belongs to the entity.
pub fn takes(kind: Kind, field: &str) -> bool {
    match kind {
        Kind::Environment => matches!(field, "time_of_day" | "day_length") || is_group(field),
        Kind::Material => !matches!(field, "enabled" | "slot" | "material" | "model_maps"),
    }
}

fn is_group(field: &str) -> bool {
    let environment = crate::gameplay::schema::D3.component("Environment3D");
    environment.is_some_and(|environment| environment.members.iter().any(|member| member.name == field && member.is_group()))
}

/// Reads a preset. The one that it builds on stands in a file of its own, which isn't looked at: its fields count wherever
/// this one says nothing, also inside of a group.
///
/// # Errors
/// Everything that is wrong with it, in the order of the file.
pub fn read(kind: Kind, source: &str) -> Result<Preset<'_>, Vec<Diagnostic>> {
    let preset = hidl_syntax::presets::read(kind, source)?;
    let wrong = check(kind, &hidl_syntax::parse(source, Default::default()).ast, &|_| None);
    if wrong.is_empty() {
        return Ok(preset);
    }
    let told = |finding: Finding| {
        let near = finding.suggestion.map_or(String::new(), |near| format!(" Did you mean '{near}'?"));
        Diagnostic::new(finding.code, finding.span, format!("{}{near}", finding.message))
    };
    Err(wrong.into_iter().map(told).collect())
}

/// What is wrong in a preset. `missing` says what there is to say of a file that the project doesn't have.
pub fn check(kind: Kind, ast: &Ast, missing: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let form = hidl_syntax::presets::mistakes(kind, ast).into_iter();
    let form = form.map(|one| Finding { span: one.span, code: one.code, message: one.message, suggestion: None });
    let mut findings: Vec<_> = form.collect();
    if ast.is_clean() && findings.is_empty() {
        findings = world::check_preset(kind, ast, missing);
        findings.sort_by_key(|finding| finding.span.start);
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_takes_the_fields_of_the_environment() {
        let text = "environment Storm: environments.rain {\n    sky: { mode: color, color: (0.1, 0.1, 0.2) },\n    fog: { density: 0.05 },\n    \
                    wind: { strength: 0.9, direction: 30deg },\n    weather: { rain: 1, clouds: 1 },\n    exposure: { bias: -1 },\n    \
                    grading: { tonemap: agx },\n    time_of_day: 18.5,\n    day_length: 600,\n}\n";
        assert_eq!(read(Kind::Environment, text).unwrap().fields.len(), 8);
        let takes = |field| takes(Kind::Environment, field);
        assert!(takes("fog") && takes("time_of_day") && !takes("enabled") && !takes("density"));
    }

    #[test]
    fn what_no_environment_takes_is_told_with_its_place() {
        for (field, place, says) in [
            ("fgo: { density: 1 }", "fgo", "Did you mean 'fog'?"),
            ("fog: { densty: 1 }", "densty", "Did you mean 'density'?"),
            ("density: 0.4", "density", "fog: {"),
            ("fog: 0.4", "0.4", "is a group of fields"),
            ("fog: { density: true }", "true", "must be a number"),
            ("sky: { mode: colour }", "colour", ""),
            ("time_of_day: 6h", "6h", ""),
            ("enabled: false", "enabled", "' isn't allowed in a preset. Set it in the `Environment3D` of"),
            ("lod_error: 2", "lod_error", "' isn't allowed in a preset. Set it in the `Environment3D` of"),
        ] {
            let text = format!("environment Storm {{ {field} }}");
            let wrong = read(Kind::Environment, &text).expect_err(field);
            assert_eq!(wrong.len(), 1, "{field}: {wrong:?}");
            assert_eq!(wrong[0].span.text(&text), Some(place), "{field}: {wrong:?}");
            assert!(wrong[0].message.contains(says), "{field}: {}", wrong[0].message);
        }
        let all = read(Kind::Environment, "environment Storm { fog: { a: 1 }, enabled: true, wind: 3 }").unwrap_err();
        assert_eq!(all.len(), 3, "{all:?}");
    }

    #[test]
    fn a_material_takes_the_fields_of_the_component() {
        let text = "material Coat: materials.wool {\n    base_color: 0x203040,\n    roughness: 0.9,\n    tile_size: 0.4,\n    \
                    maps: { base_color: \"wool.png\", height: \"wool_h.png\" },\n    displacement: { depth: 0.002 },\n    \
                    fabric: { weave: twill, thread: 0.0006, fuzz: 0.3 },\n    layer: { material: \"snow.material.hor\", from: above },\n    \
                    wear: { amount: 0.5, effects: [{ effect: scratches, preset: old, size: 0.002 }, { effect: rust, place: low }] },\n}\n";
        assert_eq!(read(Kind::Material, text).unwrap().fields.len(), 8);
    }

    /// Two of a kind at once, and values that nothing comes of.
    #[test]
    fn a_material_that_contradicts_itself_is_told() {
        for (fields, place, says) in [
            ("roughnes: 0.5", "roughnes", "Did you mean 'roughness'?"),
            ("clearcoat: 1", "clearcoat", "belongs in the block of `coat`, for example `coat: { strength: 0 }`"),
            ("slot: \"Wood\"", "slot", "'slot' isn't allowed in a material file. Set it in the `Material3D` of the entity."),
            ("fabric: { weave: knit }, skin: { depth: 0.002 }", "skin", "'fabric' and 'skin' can't be used together"),
            ("coat: { strength: 1 }, brushed: { strength: 0.5 }", "brushed", "'coat' and 'brushed' can't be used together"),
            ("glass: { opacity: 0.4 }, fabric: { fuzz: 1 }", "fabric", "'glass' and 'fabric' can't be used together"),
            ("maps: { orm: \"a.png\", roughness: \"b.png\" }", "roughness", "'orm' already contains 'roughness'"),
            ("uv_scale: (2, 2), tile_size: 1.5", "tile_size", "'uv_scale' and 'tile_size' set the same value"),
            ("displacement: { depth: 0.02 }", "displacement", "requires a height map"),
            ("sheer: { denier: 20 }", "sheer", "requires `fabric`"),
            ("wear: { effects: [{ efect: rust }] }", "efect", "Did you mean 'effect'?"),
            ("wear: { effects: [{ amount.extra: 1 }] }", "amount.extra", "belong in its block"),
            ("wear: { effects: [{ effect: rusty }] }", "rusty", ""),
            ("wear: { effects: [{ effect: rust, size: 0 }] }", "0", "must be greater than 0"),
            ("wear: { effects: [rust] }", "rust", "must be a block"),
            ("wear: { effects: rust }", "rust", "must be a list of blocks"),
        ] {
            let text = format!("material Test {{ {fields} }}");
            let wrong = read(Kind::Material, &text).expect_err(fields);
            assert_eq!(wrong.len(), 1, "{fields}: {wrong:?}");
            assert_eq!(wrong[0].span.text(&text), Some(place), "{fields}: {wrong:?}");
            assert!(wrong[0].message.contains(says), "{fields}: {}", wrong[0].message);
        }
        for fine in [
            "coat: { strength: 0 }, brushed: { strength: 0.5 }",
            "fabric: { weave: none }, skin: { depth: 0.002 }",
            "maps: { orm: \"a.png\", roughness: \"\" }",
            "uv_scale: (2, 2), tile_size: 0",
            "displacement: { mode: bump }",
            "sheer: { denier: 20 }, fabric: { weave: net }",
        ] {
            let read = read(Kind::Material, &format!("material Test {{ {fine} }}")).map(|_| ());
            assert!(read.is_ok(), "{fine}: {read:?}");
        }
        // What it builds on may have the rest.
        assert!(read(Kind::Material, "material Test: materials.net { sheer: { denier: 20 }, displacement: { depth: 0.02 } }").is_ok());
    }
}
