//! T024 for what has to stay where it is, by `@fixed` in front of its component, and that something moves all the same.
use super::*;
use hidl_compiler::movement::{self, Answer};

/// Every place that moves something fixed, over all scenes of the project.
#[salsa::tracked(returns(ref))]
pub(super) fn broken(db: &dyn Db, workspace: Workspace) -> Vec<Issue> {
    let project = project_world(db, workspace);
    let kinds: Vec<_> = project.conditional.iter().filter(|(_, own)| own.fixed.is_some()).map(|(kind, _)| kind.as_str()).collect();
    let has_one = |entity: &ResolvedEntity| kinds.iter().any(|kind| entity.has_itself(kind));
    let scenes = project.documents.iter().filter(|(path, _)| path.ends_with(".scene.hor"));
    let scenes: Vec<_> = scenes.filter(|(_, roots)| roots.values().any(|root| root.any(&has_one))).collect();
    if scenes.is_empty() {
        return vec![];
    }
    let mut files = movement::Project::default();
    for (path, &file) in workspace.files(db) {
        let ast = &queries::parse(db, file).ast;
        if queries::is_document(path) || hidl_compiler::environments::is_preset(path) {
            files.read(path, ast.source());
        } else if !queries::is_layout(path) && !queries::is_manifest(path) {
            files.add_script(path, ast);
        }
    }
    let mut issues: Vec<Issue> = vec![];
    for (path, roots) in scenes {
        for one in movement::of_scene(&files, path, &kinds) {
            let Answer::Moves { by, what } = &one.answer else { continue };
            let Some(entity) = at(roots, &one.entity) else { continue };
            let (Some(component), Some(own)) = (entity.components.get(&one.component), project.conditional.get(&one.kind)) else { continue };
            let condition = own.fixed.as_deref().unwrap_or("");
            if !condition.is_empty() && project.is_so(condition, own, entity, &one.component) != Some(true) {
                continue;
            }
            let while_so = if condition.is_empty() { String::new() } else { format!(" while `{condition}`") };
            let issue = Issue {
                at: Anchor::new(&by.file, by.span),
                code: "T024",
                message: format!("`{}` fixes the position of '{}'{while_so}, but {what}.", one.kind, one.entity),
                related: component.origin.iter().cloned().collect(),
                fix: None,
                is_3d: entity.is_3d,
            };
            if !issues.contains(&issue) {
                issues.push(issue);
            }
        }
    }
    issues
}

/// The entity that is called `Yard/Lamp` in a scene.
fn at<'a>(roots: &'a BTreeMap<String, ResolvedEntity>, path: &str) -> Option<&'a ResolvedEntity> {
    let mut names = path.split('/');
    let mut entity = roots.get(names.next()?)?;
    for name in names {
        entity = entity.children.get(name)?;
    }
    Some(entity)
}
