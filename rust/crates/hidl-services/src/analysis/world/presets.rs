//! Presets for the environment of a scene, `storm.environment.hor`: what is wrong between them. What stands in one is looked
//! at by [`hidl_compiler::environments`].
use super::*;
use hidl_compiler::environments;

/// The names in `environments.rain` behind the `:` of a preset, if it builds on one.
fn base(ast: &Ast) -> Option<(String, Span)> {
    let preset = hidl_syntax::environments::read(ast.source()).ok()?;
    let base = preset.base?;
    let name = base.text.strip_prefix("environments.")?.to_owned();
    let start = base.span.end - name.len();
    Some((name, Span { start, ..base.span }))
}

/// Everything that is wrong in the preset `path`.
pub(super) fn findings(db: &dyn Db, workspace: Workspace, path: &str, ast: &Ast) -> Vec<Finding> {
    let mut findings = environments::check(ast, &|asset| missing_file(db, workspace, path, asset));
    let Some((name, span)) = base(ast) else { return findings };
    let root = queries::package_root(db, workspace, path);
    let files = workspace.files(db).iter().filter(|(file, _)| file.starts_with(root));
    let known: BTreeMap<String, (&String, Source)> =
        files.filter_map(|(file, &source)| Some((key(file, environments::ENDING)?, (file, source)))).collect();
    if !known.contains_key(&name) {
        let message = format!("The project has no preset '{name}'.");
        let others = known.iter().filter(|(_, (file, _))| *file != path).map(|(name, _)| name.as_str());
        findings.push(Finding::unknown(span, "T019", message, &name, others));
        return findings;
    }
    // Each of those in a circle tells it for itself.
    let (mut way, mut next) = (vec![name.clone()], Some(name));
    while let Some((file, source)) = next.and_then(|name| known.get(&name)) {
        if *file == path {
            let way = way.iter().map(|name| format!("`environments.{name}`")).collect::<Vec<_>>().join(", which builds on ");
            findings.push(Finding { span, code: "T023", message: format!("This preset builds on itself, by {way}."), suggestion: None });
            break;
        }
        next = base(&queries::parse(db, *source).ast).map(|(name, _)| name).filter(|name| !way.contains(name));
        way.extend(next.clone());
    }
    findings
}

/// The preset that this one builds on, where its name stands.
pub(super) fn base_named(ast: &Ast) -> Option<Segment> {
    base(ast).map(|(name, span)| Segment { name, span })
}

/// Every field of a preset with what the engine says about it.
pub(super) fn fields<'a>(ast: &Ast, environment: &'a Member) -> Vec<(Segment, &'a Member)> {
    fn below<'a>(ast: &Ast, body: NodeId, of: &'a Members, found: &mut Vec<(Segment, &'a Member)>) {
        for &id in ast.nodes[body].children.iter().filter(|&&id| ast.nodes[id].kind == N::Property) {
            let Some(span) = ast.nodes[id].name else { continue };
            let name = hidl_syntax::spoken(span.text(ast.source()).unwrap_or_default()).into_owned();
            let Some(member) = of.get(&name) else { continue };
            found.push((Segment { name, span }, member));
            let value = ast.nodes[id].children.last().filter(|&&value| ast.nodes[value].kind == N::Object);
            if let Some(&value) = value {
                let inner = ast.nodes[value].children.last().filter(|&&body| ast.nodes[body].kind == N::Body);
                below(ast, inner.copied().unwrap_or(value), &member.children, found);
            }
        }
    }
    let mut found = vec![];
    let block = ast.nodes.iter().find(|node| node.kind == N::Construction);
    if let Some(&body) = block.and_then(|block| block.children.last()) {
        below(ast, body, &environment.children, &mut found);
    }
    found
}

/// `ClearMorning` for `environments/clear_morning.environment.hor`.
pub(super) fn usual_name(path: &str) -> String {
    let words = key(path, environments::ENDING).unwrap_or_else(|| "storm".into());
    let title = |word: &str| {
        let mut letters = word.chars();
        letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
    };
    words.split('_').map(title).collect()
}
