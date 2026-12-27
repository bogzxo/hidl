//! The values of a scene or a prefab that lie outside of the range that their component or behaviour gives them, also
//! together with what the others begin with: `max: 3` where `current` stays 6.
use super::*;

pub(super) fn of_document(path: &str, project: &Project, entities: &[&Entity]) -> Vec<Finding> {
    let mut findings = vec![];
    for raw in entities {
        let Some(entity) = project.effective.get(&Anchor::new(path, raw.name.span)) else { continue };
        for (name, component) in &entity.components {
            let Some(values) = project.ranges.get(effects::type_of(component)) else { continue };
            let written = |field: &str| entity.value(name, field).map(str::to_owned);
            let Some((field, message)) = values.outside(&written) else { continue };
            // What the script gives it isn't right by itself, and the script is where that is told.
            if values.outside(&|_| None).is_some() {
                continue;
            }
            // What a prefab has already is told there. Here is what this place adds.
            let own = raw.components.iter().find(|own| own.name.name == *name);
            let is_near = |key: &&Segment| key.name == field;
            let keys = own.into_iter().flat_map(|own| own.fields.iter().filter_map(|field| field.first()));
            let keys: Vec<_> = keys.chain(raw.overrides.iter().filter_map(|value| value.last())).collect();
            let Some(key) = keys.iter().find(|key| is_near(key)).or(keys.first()) else { continue };
            findings.push(Finding { span: key.span, code: "T010", message, suggestion: None });
        }
    }
    findings
}
