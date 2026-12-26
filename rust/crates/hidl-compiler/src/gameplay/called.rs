//! The functions of a behaviour as whoever reaches it through an entity calls them, `scene.Door.door.knock(3)`. No name in the
//! script leads to such a function, so what [`fits`](crate::fits) knows of a call isn't known here.
use super::*;
use crate::{bases, fits::counted, mir::gives_nothing};

/// One of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    takes: Vec<Takes>,
    /// The type of what a call gives, if one stands there.
    gives: Option<String>,
    /// Whether nothing comes out of it for certain.
    gives_nothing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Takes {
    name: String,
    ty: Option<String>,
    /// It has a value if the call gives none.
    optional: bool,
}

/// Those of every behaviour that a file declares, by its name and their own. One that builds on a class can have others.
pub fn functions(ast: &Ast) -> BTreeMap<String, BTreeMap<String, Function>> {
    let children = |of: NodeId, kind: N| ast.nodes[of].children.iter().copied().filter(move |&child| ast.nodes[child].kind == kind);
    let top = ast.nodes[ast.root].children.iter().copied();
    let declared = top.filter(|&id| text(ast, ast.nodes[id].operator) == Some("behaviour") && children(id, N::Type).next().is_none());
    let named = declared.filter_map(|id| {
        let functions = children(id, N::Function).filter(|&function| children(function, N::TypeParameter).next().is_none());
        let functions = functions.filter_map(|function| Some((text(ast, ast.nodes[function].name)?.to_owned(), read(ast, function)?)));
        Some((text(ast, ast.nodes[id].name)?.to_owned(), functions.collect()))
    });
    named.collect()
}

fn read(ast: &Ast, id: NodeId) -> Option<Function> {
    let node = &ast.nodes[id];
    let word = text(ast, node.operator).unwrap_or("");
    if word == "on" || node.is_computed(ast.source()) {
        return None;
    }
    let takes = node.children.iter().filter(|&&child| ast.nodes[child].kind == N::Parameter);
    let takes = takes.map(|&parameter| Takes {
        name: bases::text(ast, ast.nodes[parameter].name).to_owned(),
        ty: type_of(ast, parameter).map(str::to_owned),
        optional: ast.nodes[parameter].children.iter().any(|&part| !matches!(ast.nodes[part].kind, N::Type | N::Annotation)),
    });
    let ty = type_of(ast, id);
    let is_task = matches!(word, "async" | "thread");
    // What a `once func` gives the second time is its own business.
    let is_plain = !is_task && !ast.is_once(id);
    Some(Function {
        takes: takes.collect(),
        gives: ty.filter(|_| is_plain || is_task).map(|ty| if is_task { format!("Task<{ty}>") } else { ty.to_owned() }),
        gives_nothing: is_plain && ty.is_none() && gives_nothing(ast, id),
    })
}

impl<'a> Checker<'a> {
    /// Whether the call `call` of this function gives it what it takes, and what comes out of it.
    pub(super) fn called(&mut self, call: NodeId, name: &str, function: &Function, given: &[Given<'a>]) -> Option<Ty<'a>> {
        let shown = function.takes.iter().map(|one| {
            let ty = one.ty.as_ref().map_or_else(String::new, |ty| format!(": {ty}"));
            format!("{}{ty}{}", one.name, if one.optional { " = …" } else { "" })
        });
        let shown = format!("{name}({})", shown.collect::<Vec<_>>().join(", "));
        let mut seen = vec![false; function.takes.len()];
        for (index, (value, named, ty)) in given.iter().enumerate() {
            let span = self.ast.nodes[*value].span;
            let at = match named {
                Some(named) => function.takes.iter().position(|one| one.name == *named),
                None => (index < function.takes.len()).then_some(index),
            };
            let Some(at) = at else {
                let message = match named {
                    Some(named) => format!("`{shown}` has no '{named}'."),
                    None => format!("`{shown}` takes {}, and here it gets {}.", counted(function.takes.len()), given.len()),
                };
                self.mistake(span, "T010", message);
                return None;
            };
            seen[at] = true;
            if let (Some(want), Some(ty)) = (&function.takes[at].ty, ty) {
                self.fits(want, ty.name(), &function.takes[at].name, span);
            }
        }
        if let Some((missing, _)) = function.takes.iter().zip(seen).find(|(one, seen)| !one.optional && !seen) {
            let message = format!("'{name}' needs a value for '{}'. It is `{shown}`.", missing.name);
            self.mistake(self.ast.nodes[call].span, "T010", message);
        }
        if function.gives_nothing {
            self.silent.insert(call);
        }
        function.gives.clone().map(Ty::Value)
    }

    /// Whether somebody keeps what a call doesn't give.
    pub(super) fn keeps_nothing(&mut self, value: Option<NodeId>) {
        let Some(value) = value.filter(|value| self.silent.contains(value)) else { return };
        let callee = self.ast.nodes[value].children[0];
        let name = text(self.ast, self.ast.nodes[callee].name).unwrap_or_default();
        self.mistake(self.ast.nodes[value].span, "T010", crate::nothing(name));
    }
}
