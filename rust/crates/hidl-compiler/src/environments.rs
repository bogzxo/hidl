//! Presets for the environment of a scene, `environments/storm.environment.hor`, read and compared with the fields that the
//! `Environment3D` of a scene has. The engine, Hex and the check ask here, so what one of them takes the others take too.

use crate::{gameplay::Finding, world};
use hidl_syntax::{Ast, Diagnostic};
pub use hidl_syntax::environments::{ENDING, Preset, is_preset};

/// Whether a preset can have this field. All that doesn't depend on the weather, the place or the hour belongs to the scene,
/// such as what the graphics card has time for.
pub fn takes(field: &str) -> bool {
    matches!(field, "time_of_day" | "day_length") || is_group(field)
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
pub fn read(source: &str) -> Result<Preset<'_>, Vec<Diagnostic>> {
    let preset = hidl_syntax::environments::read(source)?;
    let wrong = check(&hidl_syntax::parse(source, Default::default()).ast, &|_| None);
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
pub fn check(ast: &Ast, missing: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let form = hidl_syntax::environments::mistakes(ast).into_iter();
    let form = form.map(|one| Finding { span: one.span, code: one.code, message: one.message, suggestion: None });
    let mut findings: Vec<_> = form.collect();
    if ast.is_clean() && findings.is_empty() {
        findings = world::check_preset(ast, missing);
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
        assert_eq!(read(text).unwrap().fields.len(), 8);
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
            let wrong = read(&text).expect_err(field);
            assert_eq!(wrong.len(), 1, "{field}: {wrong:?}");
            assert_eq!(wrong[0].span.text(&text), Some(place), "{field}: {wrong:?}");
            assert!(wrong[0].message.contains(says), "{field}: {}", wrong[0].message);
        }
        let all = read("environment Storm { fog: { a: 1 }, enabled: true, wind: 3 }").unwrap_err();
        assert_eq!(all.len(), 3, "{all:?}");
    }
}
