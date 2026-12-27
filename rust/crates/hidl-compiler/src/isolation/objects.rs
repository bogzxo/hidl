//! Objects that a `thread func` would need. It works with copies of values, and nobody copies an object, so a program that
//! asks for that stops when it gets there.
use super::{Place, is_par_node, is_thread_node};
use crate::{Diagnostic, File, Site, bases::text};
use hidl_syntax::{NodeId, NodeKind as N, ParseOptions, TokenKind, lex};
use std::collections::BTreeSet;

/// What is known of the objects in the files that have to do with threads.
#[derive(Default)]
pub(super) struct Objects {
    pub errors: Vec<Diagnostic>,
    /// Each `this` that is an object. That of a struct is a value.
    pub this: BTreeSet<Place>,
    /// The functions that ask for an object as a parameter. Nobody is told again where they are called.
    pub refused: BTreeSet<Place>,
}

/// Where a node stands.
#[derive(Clone, Copy, Default)]
struct Around {
    /// The class or the `extend`.
    object: Option<NodeId>,
    worker: Option<(NodeId, &'static str)>,
}

struct Walk<'f, 's> {
    files: &'f [File<'s>],
    /// Whether a name is one of the script. `base` can be a variable.
    is_own: &'f dyn Fn(Place) -> bool,
    classes: BTreeSet<&'f str>,
    found: Objects,
}

/// Looks at the files that `concerned` has.
pub(super) fn find(files: &[File<'_>], concerned: &[bool], is_own: &dyn Fn(Place) -> bool) -> Objects {
    let named = |of: fn(N) -> bool| {
        let nodes = files.iter().flat_map(|file| file.ast.nodes.iter().map(move |node| (file, node)));
        nodes.filter(move |(_, node)| of(node.kind)).map(|(file, node)| text(&file.ast, node.name)).collect::<BTreeSet<_>>()
    };
    // Which one of two with a name is meant isn't known here.
    let values = named(|kind| matches!(kind, N::Shape | N::Enum | N::Union));
    let classes = named(|kind| matches!(kind, N::Class | N::Interface)).difference(&values).copied().collect();
    let mut walk = Walk { files, is_own, classes, found: Objects::default() };
    for file in (0..files.len()).filter(|&file| concerned[file]) {
        walk.file(file);
    }
    walk.found
}

impl Walk<'_, '_> {
    fn file(&mut self, file: usize) {
        let source = &self.files[file];
        let nodes = &source.ast.nodes;
        // The functions that a `par map` is given in place.
        let given = |id: NodeId| nodes[id].children.get(2).map(|&value| match nodes[value].kind {
            N::Argument => nodes[value].children.last().copied().unwrap_or(value),
            _ => value,
        });
        let of_par: BTreeSet<_> = (0..nodes.len()).filter(|&id| nodes[id].kind == N::Call && is_par_node(source, id)).filter_map(given).collect();
        let mut told = BTreeSet::new();
        let mut open = vec![(source.ast.root, Around::default())];
        while let Some((id, mut around)) = open.pop() {
            let node = &nodes[id];
            match node.kind {
                N::Class | N::Extend => around = Around { object: Some(id), worker: None },
                N::Shape | N::Static => around = Around::default(),
                N::Function | N::Lambda if is_thread_node(source, id) => {
                    around.worker = Some((id, "A `thread func`"));
                    self.asks_for_objects(file, id);
                }
                N::Function => around.worker = None,
                N::Lambda if of_par.contains(&id) => around.worker = Some((id, "The function of a `par map`")),
                N::Member if of_par.contains(&id) => self.method(file, id, around),
                N::Name => {
                    let word = text(&source.ast, Some(node.span));
                    if around.object.is_some() && matches!(word, "this" | "base") && !(self.is_own)((file, id)) {
                        self.found.this.insert((file, id));
                        if let Some((worker, who)) = around.worker && told.insert(worker) {
                            let message = format!("`{word}` is an object. {who} gets copies of values and no object, so give it what it needs of this one as a parameter.");
                            self.found.errors.push(Site { file, span: node.span }.error("C001", message));
                        }
                    }
                }
                _ => {}
            }
            open.extend(node.children.iter().rev().map(|&child| (child, around)));
        }
    }

    /// `par map(list, this.add)`, where `add` would need the object that it belongs to.
    fn method(&mut self, file: usize, id: NodeId, around: Around) {
        let ast = &self.files[file].ast;
        let (node, Some(object)) = (&ast.nodes[id], around.object) else { return };
        let name = text(ast, node.name);
        let of_this = node.children.first().is_some_and(|&of| text(ast, Some(ast.nodes[of].span)) == "this");
        let functions = ast.nodes[object].children.iter().filter(|&&member| ast.nodes[member].kind == N::Function);
        if of_this && functions.into_iter().any(|&member| text(ast, ast.nodes[member].name) == name) {
            let message = format!("`{name}` belongs to an object, and a `par map` gives no object to its function. Write one that gets all it needs with the item.");
            self.found.errors.push(Site { file, span: node.span }.error("C001", message));
        }
    }

    /// The parameters and the result of a `thread func` that are objects.
    fn asks_for_objects(&mut self, file: usize, id: NodeId) {
        let ast = &self.files[file].ast;
        for &part in &ast.nodes[id].children {
            let node = &ast.nodes[part];
            let ty = match node.kind {
                N::Type => Some(part),
                N::Parameter => node.children.iter().copied().find(|&child| ast.nodes[child].kind == N::Type),
                _ => None,
            };
            let Some(ty) = ty else { continue };
            let Some(class) = self.object_in(self.files[file].type_text(ast.nodes[ty].span)) else { continue };
            let message = if node.kind == N::Type {
                format!("What a `thread func` gives is copied, and nobody copies an object of `{class}`. Give what the object needs, such as a struct, and make it where this is called.")
            } else {
                self.found.refused.insert((file, id));
                let name = text(ast, node.name);
                format!("`{name}` is an object of `{class}`, and a `thread func` gets copies of values and no object. Give it what it needs of that, or a struct.")
            };
            self.found.errors.push(Site { file, span: ast.nodes[ty].span }.error("C001", message));
        }
    }

    /// The first class in a type such as `list<Door>`.
    fn object_in(&self, ty: &str) -> Option<String> {
        let tokens = lex(ty, ParseOptions::default()).tokens;
        let words = tokens.iter().filter(|token| token.kind == TokenKind::Word).filter_map(|token| token.span.text(ty));
        words.into_iter().find(|word| self.classes.contains(word)).map(str::to_owned)
    }
}
