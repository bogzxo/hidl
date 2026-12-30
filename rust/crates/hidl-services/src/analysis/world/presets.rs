//! Presets, `storm.environment.hor` and `brick.material.hor`: what is wrong between them. What stands in one is looked
//! at by [`hidl_compiler::presets`].
use super::*;
use hidl_compiler::presets::{self as shared, Kind};

/// The names in `environments.rain` behind the `:` of a preset, if it builds on one.
fn base(kind: Kind, ast: &Ast) -> Option<(String, Span)> {
    let preset = hidl_syntax::presets::read(kind, ast.source()).ok()?;
    let base = preset.base?;
    let name = base.text.strip_prefix(kind.list())?.strip_prefix('.')?.to_owned();
    let start = base.span.end - name.len();
    Some((name, Span { start, ..base.span }))
}

/// Everything that is wrong in the preset `path`.
pub(super) fn findings(kind: Kind, db: &dyn Db, workspace: Workspace, path: &str, ast: &Ast) -> Vec<Finding> {
    let mut findings = shared::check(kind, ast, &|asset| missing_file(db, workspace, path, asset));
    if kind == Kind::Material {
        findings.extend(layer_in_a_layer(db, workspace, path, ast));
    }
    let Some((name, span)) = base(kind, ast) else { return findings };
    let root = queries::package_root(db, workspace, path);
    let files = workspace.files(db).iter().filter(|(file, _)| file.starts_with(root));
    let known: BTreeMap<String, (&String, Source)> =
        files.filter_map(|(file, &source)| Some((key(file, kind.ending())?, (file, source)))).collect();
    if !known.contains_key(&name) {
        let message = format!("Unknown {} '{name}'.", kind.noun());
        let others = known.iter().filter(|(_, (file, _))| *file != path).map(|(name, _)| name.as_str());
        findings.push(Finding::unknown(span, "T019", message, &name, others));
        return findings;
    }
    // Each of those in a circle tells it for itself.
    let (mut way, mut next) = (vec![name.clone()], Some(name));
    while let Some((file, source)) = next.and_then(|name| known.get(&name)) {
        if *file == path {
            let way = way.iter().map(|name| format!("`{}.{name}`", kind.list())).collect::<Vec<_>>().join(", which builds on ");
            findings.push(Finding { span, code: "T023", message: format!("This {} is based on itself, through {way}.", kind.noun()), suggestion: None });
            break;
        }
        next = base(kind, &queries::parse(db, *source).ast).map(|(name, _)| name).filter(|name| !way.contains(name));
        way.extend(next.clone());
    }
    findings
}

/// A layer shows its material without the layer of that one, so whoever stacks three of them sees two.
fn layer_in_a_layer(db: &dyn Db, workspace: Workspace, path: &str, ast: &Ast) -> Option<Finding> {
    use hidl_syntax::data::{Entry, Item, Value};
    let preset = hidl_syntax::presets::read(Kind::Material, ast.source()).ok()?;
    fn named<'f, 'a>(fields: &'f [Entry<'a>], name: &str) -> Option<&'f Item<'a>> {
        fields.iter().find(|field| field.key == name).map(|field| &field.item)
    }
    let inside = |preset: &hidl_syntax::presets::Preset<'_>| -> Option<(String, Span)> {
        let Value::Block(layer) = &named(&preset.fields, "layer")?.value else { return None };
        let item = named(layer, "material")?;
        match &item.value {
            Value::Text(file) if !file.is_empty() => Some((file.to_string(), item.span)),
            _ => None,
        }
    };
    let (file, span) = inside(&preset)?;
    let root = queries::package_root(db, workspace, path);
    let whole = if root.is_empty() { file.clone() } else { format!("{root}/{file}") };
    let other = queries::parse(db, *workspace.files(db).get(&whole)?);
    inside(&hidl_syntax::presets::read(Kind::Material, other.ast.source()).ok()?)?;
    let message = format!("The material '{file}' has a layer of its own, which isn't shown here.");
    Some(Finding { span, code: "T010", message, suggestion: None })
}

/// The preset that this one builds on, where its name stands.
pub(super) fn base_named(kind: Kind, ast: &Ast) -> Option<Segment> {
    base(kind, ast).map(|(name, span)| Segment { name, span })
}

/// Every field of a preset with what the engine says about it.
pub(super) fn fields<'a>(ast: &Ast, component: &'a Member) -> Vec<(Segment, &'a Member)> {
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
        below(ast, body, &component.children, &mut found);
    }
    found
}

/// `ClearMorning` for `environments/clear_morning.environment.hor`.
pub(super) fn usual_name(kind: Kind, path: &str) -> String {
    let words = key(path, kind.ending()).unwrap_or_else(|| kind.word().into());
    let title = |word: &str| {
        let mut letters = word.chars();
        letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
    };
    words.split('_').map(title).collect()
}
