//! The nodes of a text in little room, and the tree of a scene or a prefab.

use crate::{Diagnostic, Node, NodeId, NodeKind, Span, lexer, parser};

/// A span in half the room, which also stands for none.
#[derive(Clone, Copy)]
pub(crate) struct Short {
    start: u32,
    end: u32,
}

impl Short {
    pub fn new(span: Option<Span>) -> Self {
        // Whatever has a name or an operator has a letter of it, and so an end after zero.
        span.map_or(Self { start: 0, end: 0 }, |s| Self { start: s.start as u32, end: s.end as u32 })
    }
    pub fn span(self) -> Option<Span> {
        (self.end > 0).then(|| Span::new(self.start as usize, self.end as usize))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Small {
    pub kind: NodeKind,
    pub start: u32,
    pub end: u32,
    pub name: Short,
    pub operator: Short,
    /// The place of its children in the links.
    pub first: u32,
    pub count: u32,
}

impl Small {
    pub fn span(self) -> Span {
        Span::new(self.start as usize, self.end as usize)
    }
}

/// All nodes, children before their parents.
pub(crate) struct Nodes {
    pub list: Vec<Small>,
    /// The children of all nodes, those of one node next to each other.
    pub links: Vec<u32>,
    /// How many are in each other at the deepest place.
    pub deepest: u16,
}

impl Nodes {
    pub fn with_room(count: usize) -> Self {
        Self { list: Vec::with_capacity(count), links: Vec::with_capacity(count), deepest: 0 }
    }
    pub fn root(&self) -> NodeId {
        self.list.len() - 1
    }
    fn children(&self, id: NodeId) -> impl DoubleEndedIterator<Item = NodeId> + ExactSizeIterator + Clone {
        let Small { first, count, .. } = self.list[id];
        let links = &self.links[first as usize..][..count as usize];
        links.iter().map(|&id| id as usize)
    }
    pub fn owned(&self) -> Vec<Node> {
        let node = |(id, node): (NodeId, &Small)| Node {
            kind: node.kind,
            span: node.span(),
            name: node.name.span(),
            operator: node.operator.span(),
            children: self.children(id).collect(),
        };
        self.list.iter().enumerate().map(node).collect()
    }
}

/// A scene or a prefab as [`parse_document`] reads it, without its tokens and with the text borrowed.
pub struct Tree<'a> {
    source: &'a str,
    nodes: Nodes,
}

impl<'a> Tree<'a> {
    pub fn root(&self) -> NodeId {
        self.nodes.root()
    }
    pub fn kind(&self, id: NodeId) -> NodeKind {
        self.nodes.list[id].kind
    }
    pub fn span(&self, id: NodeId) -> Span {
        self.nodes.list[id].span()
    }
    /// The text of a node, which stays when the tree goes.
    pub fn text(&self, id: NodeId) -> &'a str {
        let Span { start, end } = self.span(id);
        &self.source[start..end]
    }
    /// The name of a node as it is written. [`spoken`](crate::spoken) takes the quotes away.
    pub fn name(&self, id: NodeId) -> Option<&'a str> {
        let Span { start, end } = self.nodes.list[id].name.span()?;
        Some(&self.source[start..end])
    }
    /// The place of [`name`](Self::name).
    pub fn name_span(&self, id: NodeId) -> Option<Span> {
        self.nodes.list[id].name.span()
    }
    pub(crate) fn source_of(&self, span: Span) -> &'a str {
        &self.source[span.start..span.end]
    }
    /// The children in the order of the text.
    pub fn children(&self, id: NodeId) -> impl DoubleEndedIterator<Item = NodeId> + ExactSizeIterator + Clone {
        self.nodes.children(id)
    }
}

/// Read a scene or a prefab with the grammar and the messages of [`parse`](crate::parse), for a game that only wants
/// to know what is in it. The whole tree is in two lists.
pub fn parse_document(source: &str) -> Result<Tree<'_>, Vec<Diagnostic>> {
    let (tree, errors) = parse_with_mistakes(source, source);
    if errors.is_empty() { Ok(tree) } else { Err(errors) }
}

/// The same, with the tree also if there are mistakes. What stands behind the first of them may be read wrong.
/// `counts` is `source` with blanks in the place of what doesn't count.
pub(crate) fn parse_with_mistakes<'a>(source: &'a str, counts: &str) -> (Tree<'a>, Vec<Diagnostic>) {
    let scanned = lexer::scan(counts, false);
    let (nodes, errors) = parser::read(source, &scanned.tokens, scanned.errors);
    (Tree { source, nodes }, errors)
}
