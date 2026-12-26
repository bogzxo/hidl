//! `on_pressed: "play"` of a layout reaches the scripts as a text, so a letter that is wrong there is a button that does
//! nothing. Here the names of a layout are compared with those that the scripts ask for.
use super::*;

/// The functions of a behaviour that get such a name first, as a layout calls them too.
const HEARD: [&str; 2] = ["on_pressed", "on_changed"];

/// What the functions of one script ask for, in the order of [`HEARD`]. `None` if it has no such function.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Listeners([Option<Asked>; 2]);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Asked {
    names: BTreeSet<String>,
    /// Whether the name goes anywhere but into a comparison, so that nobody knows what it is asked for.
    any: bool,
}

/// A text without its quotes. One that is put together is none.
fn plain_text(ast: &Ast, id: NodeId) -> Option<&str> {
    let node = Some(&ast.nodes[id]).filter(|node| node.kind == N::Literal)?;
    node.span.text(ast.source())?.strip_prefix('"')?.strip_suffix('"')
}

#[salsa::tracked(returns(ref))]
fn listeners(db: &dyn Db, script: Source) -> Listeners {
    let ast = &queries::parse(db, script).ast;
    let text = |span: Option<Span>| span.and_then(|span| span.text(ast.source())).unwrap_or("");
    let mut found = Listeners::default();
    for function in ast.nodes.iter().filter(|node| node.kind == N::Function) {
        let Some(which) = HEARD.iter().position(|name| *name == text(function.name)) else { continue };
        let asked = found.0[which].get_or_insert_default();
        let parameter = function.children.iter().map(|&id| &ast.nodes[id]).find(|child| child.kind == N::Parameter);
        let name = parameter.map_or("", |parameter| text(parameter.name));
        let mut open: Vec<NodeId> = function.children.to_vec();
        while let Some(id) = open.pop() {
            let node = &ast.nodes[id];
            asked.names.extend(plain_text(ast, id).map(str::to_owned));
            let is_compared = node.kind == N::Switch || node.kind == N::Binary && matches!(text(node.operator), "==" | "!=" | "in");
            for (at, &child) in node.children.iter().enumerate() {
                let is_name = ast.nodes[child].kind == N::Name && text(Some(ast.nodes[child].span)) == name;
                if !is_name {
                    open.push(child);
                } else if !is_compared || node.kind == N::Switch && at > 0 {
                    asked.any = true;
                }
            }
        }
    }
    found
}

/// The names in a layout of a game that no script asks for.
pub(super) fn unheard(db: &dyn Db, workspace: Workspace, ast: &Ast) -> Vec<Finding> {
    let text = |span: Option<Span>| span.and_then(|span| span.text(ast.source())).unwrap_or("");
    let said = ast.nodes.iter().filter(|node| node.kind == N::Property).filter_map(|node| {
        let which = HEARD.iter().position(|name| *name == text(node.name))?;
        let &value = node.children.last()?;
        Some((which, ast.nodes[value].span, plain_text(ast, value)?))
    });
    let said: Vec<_> = said.collect();
    if said.is_empty() || project_world(db, workspace).declared.layers.is_none() {
        return vec![];
    }
    let scripts = workspace.files(db).iter().filter(|(path, _)| !queries::is_document(path) && !queries::is_layout(path));
    let scripts: Vec<_> = scripts.map(|(_, &file)| listeners(db, file)).collect();
    let mut findings = vec![];
    for (which, span, name) in said {
        let function = HEARD[which];
        let asked = || scripts.iter().filter_map(|script| script.0[which].as_ref());
        if name.is_empty() || asked().any(|asked| asked.any || asked.names.contains(name)) {
            continue;
        }
        let known = asked().flat_map(|asked| &asked.names).map(String::as_str);
        let hint = hidl_syntax::layouts::hint(name, known);
        let message = match asked().next() {
            None => format!("Nothing happens here, because no behaviour has a `func {function}(…)`, which gets \"{name}\"."),
            Some(_) => format!("No `{function}` asks for \"{name}\"{}", if hint.is_empty() { "." } else { &hint }),
        };
        findings.push(Finding { span, code: "W012", message, suggestion: None });
    }
    findings
}
