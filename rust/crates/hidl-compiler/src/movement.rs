//! What moves the lights of a scene, found in its documents and scripts without running them.
//!
//! The light of a lamp that stands still can be worked out before the game is published. Nobody has to say which lamps those
//! are: [`of_scene`] looks for everything that can move a light or something it hangs on, such as scripts, physics and bones.
//! It is sure of a movement only where nothing else is possible, and says so where it can't tell.
//!
//! What counts depends on the light. An `OmniLight3D` that turns looks as before, unless it hangs on something at a distance
//! from the center. A `DirectionalLight3D` is the same in every place. Colors, brightness and switching never count.
//! Other components can be asked for as well, as `@fixed` does, and for those every movement counts.
mod run;
mod scene;

use hidl_syntax::documents::{self, Document};
use hidl_syntax::presets::{self, Kind, Preset};
use hidl_syntax::{Ast, Span};
use run::{Cause, Motions, Verb, Way};
use scene::Scene;
use std::borrow::Cow;

/// The files of a project that say what moves.
#[derive(Default)]
pub struct Project<'a> {
    files: Vec<File<'a>>,
    /// Whether it has a file that can't be read, in which anything can stand.
    is_unclear: bool,
}

struct File<'a> {
    path: &'a str,
    text: &'a str,
    what: What<'a>,
}

enum What<'a> {
    Document(Document<'a>),
    Script(Cow<'a, Ast>),
    Preset(Preset<'a>),
}

impl<'a> Project<'a> {
    /// Adds a scene, a prefab, a preset of the environment or a script. Other files with this ending do no harm.
    pub fn read(&mut self, path: &'a str, text: &'a str) {
        if path.ends_with(".scene.hor") || path.ends_with(".prefab.hor") {
            match documents::read(text) {
                Ok(document) => self.files.push(File { path, text, what: What::Document(document) }),
                Err(_) => self.is_unclear = true,
            }
            return;
        }
        if let Some(kind) = Kind::of(path) {
            // A material moves nothing.
            if kind == Kind::Material {
                return;
            }
            match presets::read(kind, text) {
                Ok(preset) => self.files.push(File { path, text, what: What::Preset(preset) }),
                Err(_) => self.is_unclear = true,
            }
            return;
        }
        let parsed = hidl_syntax::parse(text, hidl_syntax::ParseOptions::default());
        self.is_unclear |= parsed.errors.iter().any(|error| error.severity.is_error());
        let ast = std::sync::Arc::unwrap_or_clone(parsed.ast);
        self.files.push(File { path, text, what: What::Script(Cow::Owned(ast)) });
    }

    /// Adds a script that somebody has read already.
    pub fn add_script(&mut self, path: &'a str, ast: &'a Ast) {
        self.files.push(File { path, text: ast.source(), what: What::Script(Cow::Borrowed(ast)) });
    }

    fn script(&self, file: usize) -> Option<&Ast> {
        match &self.files[file].what {
            What::Script(ast) => Some(ast),
            What::Document(_) | What::Preset(_) => None,
        }
    }

    /// The field with which the preset `environments.name` moves the sun, itself or by one that it builds on. Nothing if that
    /// can't be told, because one of them isn't there.
    fn hour_of(&self, name: &str) -> Option<Option<&'static str>> {
        let (mut name, mut seen) = (name.to_owned(), vec![]);
        loop {
            let named = |path: &str| {
                let file = path.strip_suffix(Kind::Environment.ending())?;
                Some(file.rsplit('/').next().unwrap_or(file) == name)
            };
            let preset = self.files.iter().find_map(|file| match &file.what {
                What::Preset(preset) if named(file.path) == Some(true) => Some(preset),
                _ => None,
            })?;
            if let Some(field) = run::DAY.into_iter().find(|day| preset.fields.iter().any(|field| field.key == *day)) {
                return Some(Some(field));
            }
            let Some(base) = &preset.base else { return Some(None) };
            seen.push(std::mem::replace(&mut name, base.text.strip_prefix("environments.")?.to_owned()));
            if seen.contains(&name) {
                return None;
            }
        }
    }

    fn place(&self, spot: Spot) -> Place {
        let File { path, text, .. } = self.files[spot.file];
        let line = text.get(..spot.span.start).map_or(0, |front| front.matches('\n').count()) + 1;
        Place { file: path.to_owned(), span: spot.span, line }
    }
}

/// A place in one of the files of a [`Project`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spot {
    file: usize,
    span: Span,
}

impl Spot {
    fn is_before(self, other: Self) -> bool {
        (self.file, self.span.start) < (other.file, other.span.start)
    }
}

fn text(ast: &Ast, span: Option<Span>) -> &str {
    span.and_then(|span| span.text(ast.source())).unwrap_or("")
}

/// A place as others need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    pub span: Span,
    /// Counted from 1.
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Still,
    /// `what` goes on behind the name of the light, as in "`LampA` is fixed, and a script sets its `position`".
    Moves { by: Place, what: String },
    /// Something may move it, and nobody can tell from the files.
    Unsure { by: Option<Place>, what: String },
}

/// A light or another component of a scene, and whether it moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    /// Its entity by the way from the top of the scene, `Yard/LampA`. No two have the same.
    pub entity: String,
    /// What it is called on that entity, `lamp` for `OmniLight3D lamp {}`.
    pub component: String,
    /// `OmniLight3D`
    pub kind: String,
    pub answer: Answer,
}

/// The components that are lights.
pub const LIGHTS: [&str; 3] = ["OmniLight3D", "SpotLight3D", "DirectionalLight3D"];

/// All components of these kinds in the scene of the file `scene`, such as [`LIGHTS`], without those that a script spawns.
pub fn of_scene(project: &Project<'_>, scene: &str, kinds: &[&str]) -> Vec<Subject> {
    let scene = Scene::of(project, scene);
    let own = scene.entities.iter().enumerate().filter(|(_, entity)| !entity.is_spawned);
    let asked = own.flat_map(|(id, entity)| entity.parts.iter().map(move |(name, part)| (id, name, &part.kind)));
    let asked: Vec<_> = asked.filter(|(.., kind)| kinds.contains(&kind.as_str())).collect();
    if asked.is_empty() {
        return vec![];
    }
    let motions = run::motions(project, &scene);
    let subject = |(id, component, kind): (usize, &String, &String)| Subject {
        entity: scene.path(id),
        component: component.clone(),
        kind: kind.clone(),
        answer: answer(project, &scene, &motions, id, kind),
    };
    asked.into_iter().map(subject).collect()
}

/// Whether it counts for a component when its entity moves this way, or one above it. `is_apart` says whether the entity
/// stands away from the center of what moves.
fn counts(kind: &str, way: Way, is_own: bool, is_apart: bool) -> bool {
    match (kind, way) {
        ("DirectionalLight3D", way) => way == Way::Turn,
        ("OmniLight3D", Way::Turn | Way::Scale) | ("SpotLight3D", Way::Scale) => !is_own && is_apart,
        _ => true,
    }
}

fn answer(project: &Project<'_>, scene: &Scene, motions: &Motions, id: usize, kind: &str) -> Answer {
    let (mut sure, mut maybe): (Option<(usize, &Cause)>, _) = (None, None);
    let mut is_apart = false;
    for (steps, of) in scene.way_up(id).enumerate() {
        for ((_, way), found) in motions.of.range((of, Way::Place)..=(of, Way::Scale)) {
            if counts(kind, *way, steps == 0, is_apart) {
                sure = sure.or(found.sure.as_ref().map(|cause| (of, cause)));
                maybe = maybe.or(found.maybe.as_ref().map(|cause| (of, cause)));
            }
        }
        is_apart |= scene.entities[of].is_apart;
    }
    // The time of the day has a sun of its own, and no light of the scene goes on beside it.
    if kind == "DirectionalLight3D" {
        sure = sure.or(motions.day.sure.as_ref().map(|cause| (id, cause)));
        maybe = maybe.or(motions.day.maybe.as_ref().map(|cause| (id, cause)));
    }
    if let Some((of, cause)) = sure {
        return Answer::Moves { by: project.place(cause.at), what: says(scene, cause, id, of) };
    }
    if let Some((of, cause)) = maybe {
        return Answer::Unsure { by: Some(project.place(cause.at)), what: format!("maybe {}", says(scene, cause, id, of)) };
    }
    if let Some(open) = scene.way_up(id).find(|&of| scene.entities[of].is_open) {
        let what = format!("the prefab of `{}` can't be read", scene.entities[open].name);
        return Answer::Unsure { by: Some(project.place(scene.entities[open].at)), what };
    }
    if project.is_unclear {
        return Answer::Unsure { by: None, what: "a file of the project can't be read".into() };
    }
    if motions.gave_up {
        return Answer::Unsure { by: None, what: "the scripts are too complex to analyze".into() };
    }
    Answer::Still
}

/// What moves the light `id` when `cause` moves the entity `of`.
fn says(scene: &Scene, cause: &Cause, id: usize, of: usize) -> String {
    let name = &scene.entities[of].name;
    let is_own = of == id;
    match &cause.verb {
        Verb::Sets(field) if is_own => format!("a script sets its `{field}`"),
        Verb::Sets(field) => format!("a script sets the `{field}` of its parent `{name}`"),
        Verb::Calls(call) if is_own => format!("a script moves it with `{call}`"),
        Verb::Calls(call) => format!("a script moves its parent `{name}` with `{call}`"),
        Verb::Has(kind) if is_own => format!("its `{kind}` moves it"),
        Verb::Has(kind) => format!("the `{kind}` of its parent `{name}` moves it"),
        Verb::Day(field) => format!("`{field}` of the environment moves the sun"),
    }
}

#[cfg(test)]
mod tests;
