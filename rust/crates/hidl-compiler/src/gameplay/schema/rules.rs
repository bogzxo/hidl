//! What the components of the engine need before they do anything. One that lacks it is no mistake, since the game runs, but
//! nothing comes of it and nothing says so while it plays. The check of a project reads this, and an editor or the engine can
//! ask it with the same words.
use super::Component;
use crate::conditions::{self, Now};

/// Something of a component that has no effect without something else.
#[derive(Debug, PartialEq, Eq)]
pub struct Rule {
    pub component: &'static str,
    /// The field that has no effect, or none if it is the whole component.
    pub field: Option<&'static str>,
    /// When it is asked for at all, in the words of `@when`. Empty for always.
    pub when: &'static str,
    pub needs: Needs,
    /// What comes of it, as the end of a sentence. Of a value the whole sentence.
    pub so: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Needs {
    /// One of these components on the same entity.
    Beside(&'static [&'static str]),
    /// That this is so, in the words of `@when`.
    Value(&'static str),
}

const fn beside(component: &'static str, one_of: &'static [&'static str], so: &'static str) -> Rule {
    Rule { component, field: None, when: "", needs: Needs::Beside(one_of), so }
}

const fn while_so(when: &'static str, rule: Rule) -> Rule {
    Rule { when, ..rule }
}

const fn field(component: &'static str, field: &'static str, when: &'static str, needs: &'static str, so: &'static str) -> Rule {
    Rule { component, field: Some(field), when, needs: Needs::Value(needs), so }
}

const fn value(component: &'static str, needs: &'static str, so: &'static str) -> Rule {
    Rule { component, field: None, when: "", needs: Needs::Value(needs), so }
}

/// What gives an entity a shape that others can run into.
pub const COLLIDERS: &[&str] = &["Collider3D", "PrototypeBlock3D", "FloorPlan3D", "BlockMesh3D", "Terrain3D", "CharacterBody3D", "Ragdoll3D"];

pub const RULES: &[Rule] = &[
    beside("Animator3D", &["Mesh3D"], "it has nothing to animate"),
    beside("Ragdoll3D", &["Mesh3D"], "it can't fall"),
    beside("Ragdoll3D", &["Animator3D"], "it never becomes limp"),
    beside("SoftMotion3D", &["Mesh3D"], "it has no body to move"),
    beside("SoftMotion3D", &["Animator3D"], "it has no effect"),
    beside("FootPlacement3D", &["Mesh3D"], "it has no feet to place"),
    beside("FootPlacement3D", &["Animator3D"], "it doesn't change the feet"),
    beside("Hair3D", &["Mesh3D"], "it has no head to grow on"),
    beside("Hair3D", &["Animator3D"], "the hair cards of the model are drawn"),
    beside("Garment3D", &["Mesh3D"], "no figure wears it"),
    beside("Garment3D", &["Animator3D"], "it can't follow the figure"),
    beside("Outfit3D", &["Mesh3D"], "there is no figure to dress"),
    beside("Outfit3D", &["Animator3D"], "it has no effect"),
    while_so(
        "surface == auto",
        beside("Material3D", &["Mesh3D", "PrototypeBlock3D", "FloorPlan3D", "BlockMesh3D", "PlantKind3D", "Terrain3D"], "it has no effect on any surface"),
    ),
    while_so("heights == \"\"", beside("Terrain3D", &["Mesh3D", "PrototypeBlock3D"], "it has no ground to cover")),
    beside("TerrainLayer3D", &["Terrain3D"], "it has no surface to lie on"),
    beside("TerrainEditLayer3D", &["Terrain3D"], "it has no terrain to sculpt"),
    beside("PlantKind3D", &["PlantField3D"], "it grows nowhere"),
    while_so("blades == 0", beside("PlantField3D", &["PlantKind3D"], "nothing grows in it")),
    beside("Growth3D", &["Mesh3D"], "it has no surface to grow on"),
    beside("GroundCover3D", &["Mesh3D"], "it has no model"),
    beside("River3D", &["Path3D"], "it can't flow anywhere"),
    beside("Road3D", &["Path3D"], "it leads nowhere"),
    beside("PathMesh3D", &["Path3D"], "it has no line to follow"),
    beside("Tube3D", &["Path3D"], "it has no path to follow"),
    beside("FloorPlan3D", &["Path3D"], "it has no outline"),
    beside("EnvironmentVolume3D", &["Collider3D"], "it has no area"),
    beside("Breakable3D", &["Mesh3D", "PrototypeBlock3D", "FloorPlan3D", "BlockMesh3D"], "it has nothing to break"),
    beside("Cut3D", &["Mesh3D", "PrototypeBlock3D"], "it has nothing to cut"),
    beside("Ruin3D", &["Mesh3D", "PrototypeBlock3D"], "it has no model to make into a ruin"),
    beside("Joint3D", &["RigidBody3D"], "it has no body to hold"),
    while_so(
        "kind == dynamic && gravity_scale > 0",
        beside("RigidBody3D", &["Collider3D", "PrototypeBlock3D", "FloorPlan3D", "BlockMesh3D", "Terrain3D", "Joint3D"], "it falls through everything"),
    ),
    while_so("shape == mesh || shape == convex", beside("Collider3D", &["Mesh3D"], "it has no shape and can't be touched")),
    beside("FootstepSound3D", &["Footsteps3D"], "it is never heard"),
    beside("Animator2D", &["Sprite2D"], "it has nothing to animate"),
    field(
        "RigidBody3D",
        "hollow",
        "hollow > 0",
        "mass == null",
        "`hollow` has no effect because `mass` is set. Remove one of them.",
    ),
    field(
        "ParticleEmitter3D",
        "wind",
        "wind > 0",
        "drag > 0",
        "`wind` has no effect on these particles because `drag` is 0. Add `drag: 1`, or more for smoke.",
    ),
    field(
        "ParticleEmitter3D",
        "turbulence",
        "turbulence > 0",
        "drag > 0",
        "`turbulence` has no effect on these particles because `drag` is 0. Add `drag: 1`, or more for smoke.",
    ),
    field(
        "Breakable3D",
        "thickness",
        "thickness != 0.02",
        "repair",
        "`thickness` has no effect because `repair` is off. Add `repair: true`, or remove it.",
    ),
    value(
        "EnvironmentVolume3D",
        "preset != \"\"",
        "This `EnvironmentVolume3D` has no preset and therefore no effect. Add `preset: \"environments/….environment.hor\"`.",
    ),
    value("TerrainEditLayer3D", "heights != \"\"", "This `TerrainEditLayer3D` has no heights and therefore no effect. Add `heights: \"terrain/…\"`."),
    value("Landscape3D", "biome != \"\"", "This `Landscape3D` has no biome, so there is no landscape. Add `biome: \"prefabs/….prefab.hor\"`."),
    value("AudioSource3D", "audio != \"\"", "This `AudioSource3D` has no sound. Add `audio: \"assets/…\"`."),
    value("AudioSource2D", "audio != \"\"", "This `AudioSource2D` has no sound. Add `audio: \"assets/…\"`."),
    value("FootstepSound3D", "audio != \"\"", "This `FootstepSound3D` has no sound. Add `audio: \"assets/…\"`."),
    value("Sprite2D", "asset != \"\"", "This `Sprite2D` has no image. Add `asset: \"assets/…\"`."),
    value("Mesh3D", "asset != \"\"", "This `Mesh3D` has no model. Add `asset: \"assets/…\"`."),
    value("Hair3D", "groom != \"\"", "This `Hair3D` has no strands. Add `groom: \"models/….groom\"`."),
    value("Garment3D", "garment != \"\"", "This `Garment3D` has no garment. Add `garment: \"clothes/….garment.hor\"`."),
    while_so(
        "shape == along",
        value("Scatter3D", "target != \"\"", "This `Scatter3D` has no path to follow. Add `target: \"…\"` with the name of an entity with a `Path3D`."),
    ),
    value(
        "PathMesh3D",
        "model != \"\" || at_points != \"\" || start_model != \"\" || end_model != \"\"",
        "This `PathMesh3D` has no model. Set a model, a start or end model, or a control point model.",
    ),
    value("PlantKind3D", "asset != \"\"", "This `PlantKind3D` has no model, so nothing grows. Add `asset: \"assets/…\"`."),
];

/// A function that the engine calls on a behaviour, and one of these components has to be on its entity for that.
pub const CALLED_WITH: &[(&str, &[&str], &str)] = &[
    ("on_contact", COLLIDERS, "nothing can touch it"),
    ("on_break", &["Breakable3D"], "it never breaks"),
];

/// A member of a component that has no effect while the component isn't so, with what a script is told then.
#[derive(Debug, PartialEq, Eq)]
pub struct Use {
    pub component: &'static str,
    pub member: &'static str,
    pub needs: &'static str,
    pub so: &'static str,
}

pub const USES: &[Use] = &[
    Use {
        component: "RigidBody3D",
        member: "apply_impulse",
        needs: "kind == dynamic",
        so: "Forces have no effect on a `kinematic` body. Set its `velocity`, or use `kind: dynamic`.",
    },
    Use {
        component: "Animator3D",
        member: "root_motion_delta",
        needs: "root_motion",
        so: "Always 0 because `root_motion` of the `Animator3D` is off. Add `root_motion: true` there.",
    },
];

/// The value `written` of a field, or what it is without one, with the cases it can have.
pub fn now<'a>(component: &'static Component, field: &str, written: Option<&'a str>) -> Option<Now<'a>> {
    let member = component.members.iter().find(|member| member.name == field)?;
    let now = written.unwrap_or(member.default);
    (!now.is_empty()).then_some((now, (!member.values.is_empty()).then_some(member.values)))
}

impl Rule {
    /// Whether it surely lacks what it needs. `has` says whether a component is on the entity, and `value` what a field is.
    pub fn is_broken<'a>(&self, has: &dyn Fn(&str) -> bool, value: &dyn Fn(&str) -> Option<Now<'a>>) -> bool {
        if !self.when.is_empty() && conditions::holds(self.when, value) != Some(true) {
            return false;
        }
        match self.needs {
            Needs::Beside(one_of) => !one_of.iter().any(|one| has(one)),
            Needs::Value(needs) => conditions::holds(needs, value) == Some(false),
        }
    }

    /// What to say of `entity`. `below` is an entity below it that has what is missing, and its component.
    pub fn says(&self, entity: &str, below: Option<(&str, &str)>) -> String {
        let (Needs::Beside(one_of), of) = (&self.needs, self.component) else { return self.so.into() };
        lacks(entity, &format!("has {} `{of}`", article(of)), one_of, self.so, below)
    }
}

/// That `entity` `has` something and none of the components `one_of`, what comes of it and what to do.
pub fn lacks(entity: &str, has: &str, one_of: &[&str], so: &str, below: Option<(&str, &str)>) -> String {
    // The first two are the usual ones.
    let missing = one_of[..one_of.len().min(2)].iter().map(|one| format!("`{one}`")).collect::<Vec<_>>().join(" or ");
    let fix = match below {
        Some((child, what)) => format!("The `{what}` of '{child}' below it isn't used. Put both on the same entity."),
        None => format!("Add {} `{}` to '{entity}'.", article(one_of[0]), one_of[0]),
    };
    format!("'{entity}' {has} but no {missing}, so {so}. {fix}")
}

fn article(name: &str) -> &'static str {
    if name.starts_with(['A', 'E', 'I', 'O']) { "an" } else { "a" }
}

#[cfg(test)]
mod tests {
    use super::super::{D2, D3};
    use super::*;

    /// A name that the engine changes has to change here too.
    #[test]
    fn a_rule_names_what_there_is() {
        let component = |name: &str| D3.component(name).or_else(|| D2.component(name)).unwrap_or_else(|| panic!("{name}"));
        let fields = |of: &str, condition: &str| {
            for name in conditions::names(condition) {
                assert!(now(component(of), name, None).is_some(), "{of} has no {name} with a value of its own");
            }
            // With these values it has an answer, so that it isn't quiet for ever.
            let answer = conditions::holds(condition, &|name| now(component(of), name, None));
            assert!(condition.is_empty() || answer.is_some(), "{of}: {condition}");
        };
        for rule in RULES {
            fields(rule.component, rule.when);
            match rule.needs {
                Needs::Beside(one_of) => one_of.iter().for_each(|one| _ = component(one)),
                Needs::Value(needs) => fields(rule.component, needs),
            }
            assert!(rule.field.is_none_or(|field| component(rule.component).members.iter().any(|member| member.name == field)));
        }
        for (call, one_of, _) in CALLED_WITH {
            assert!(D3.calls.iter().any(|known| known.name == *call), "{call}");
            one_of.iter().for_each(|one| _ = component(one));
        }
        for one in USES {
            assert!(component(one.component).members.iter().any(|member| member.name == one.member), "{}", one.member);
            fields(one.component, one.needs);
        }
    }

    #[test]
    fn a_rule_is_quiet_where_it_can_not_be_sure() {
        let of = |component: &str, field: Option<&str>| RULES.iter().find(|rule| rule.component == component && rule.field == field).unwrap();
        let wind = of("ParticleEmitter3D", Some("wind"));
        let with = |wind: &'static str, drag: Option<&'static str>| {
            move |name: &str| match name {
                "wind" => Some((wind, None)),
                "drag" => drag.map(|drag| (drag, None)),
                _ => None,
            }
        };
        let nothing = |_: &str| false;
        assert!(wind.is_broken(&nothing, &with("1", Some("0"))));
        for (wind_is, drag) in [("1", Some("0.5")), ("0", Some("0")), ("1", None), ("gusts", Some("0"))] {
            assert!(!wind.is_broken(&nothing, &with(wind_is, drag)), "{wind_is} {drag:?}");
        }
        let animator = of("Animator3D", None);
        assert!(animator.is_broken(&nothing, &|_| None) && !animator.is_broken(&|one| one == "Mesh3D", &|_| None));
        assert_eq!(
            animator.says("Guard", None),
            "'Guard' has an `Animator3D` but no `Mesh3D`, so it has nothing to animate. Add a `Mesh3D` to 'Guard'."
        );
        assert_eq!(
            animator.says("Guard", Some(("Body", "Mesh3D"))),
            "'Guard' has an `Animator3D` but no `Mesh3D`, so it has nothing to animate. The `Mesh3D` of 'Body' below it isn't used. Put both on the same entity."
        );
    }
}
