//! Authored scene and prefab declarations, before resolving inheritance.
use hidl_syntax::{Ast, NodeId, NodeKind as N, Span, TokenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentKind {
    Scene,
    Prefab,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub name: Segment,
    pub ty: Segment,
    pub span: Span,
    pub body: Span,
    pub fields: Vec<Vec<Segment>>,
    pub events: Vec<Segment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    pub name: Segment,
    pub span: Span,
    pub body: Span,
    pub base: Vec<Segment>,
    pub components: Vec<Component>,
    pub overrides: Vec<Vec<Segment>>,
    pub removed: Vec<Segment>,
    pub events: Vec<Segment>,
    pub children: Vec<Entity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentTree {
    pub kind: DocumentKind,
    pub name: Option<Segment>,
    pub entities: Vec<Entity>,
}

fn segment(ast: &Ast, span: Span) -> Option<Segment> {
    Some(Segment {
        name: span.text(ast.source())?.into(),
        span,
    })
}

pub fn path_segments(ast: &Ast, span: Span) -> Vec<Segment> {
    ast.tokens_in(span)
        .iter()
        .filter(|token| token.kind == TokenKind::Word)
        .filter_map(|token| segment(ast, token.span))
        .collect()
}

fn keys(ast: &Ast, id: NodeId) -> Option<Vec<Segment>> {
    let node = &ast.nodes[id];
    let name = node.name?;
    if let Some(path) = node.children.first().map(|&i| &ast.nodes[i])
        && path.kind == N::Path
    {
        return Some(path_segments(ast, path.span));
    }
    Some(vec![segment(ast, name)?])
}

fn component(ast: &Ast, id: NodeId) -> Option<Component> {
    let node = &ast.nodes[id];
    let head = ast.nodes.get(*node.children.first()?)?;
    let body = ast.nodes.get(*node.children.last()?)?;
    if body.kind != N::Body {
        return None;
    }
    let ty = Segment {
        name: path_segments(ast, head.span)
            .into_iter()
            .map(|s| s.name)
            .collect::<Vec<_>>()
            .join("."),
        span: head.span,
    };
    if ty.name.is_empty() {
        return None;
    }
    let name = match node.name {
        Some(name) => segment(ast, name)?,
        None => Segment {
            name: ty.name.rsplit('.').next()?.into(),
            span: ty.span,
        },
    };
    Some(Component {
        name,
        ty,
        span: node.span,
        body: body.span,
        fields: body
            .children
            .iter()
            .filter(|&&i| matches!(ast.nodes[i].kind, N::Property | N::Binding | N::Computed))
            .filter_map(|&i| keys(ast, i))
            .collect(),
        events: body
            .children
            .iter()
            .filter_map(|&i| {
                let node = &ast.nodes[i];
                (node.kind == N::Handler)
                    .then(|| node.name.and_then(|s| segment(ast, s)))
                    .flatten()
            })
            .collect(),
    })
}

fn entity(ast: &Ast, id: NodeId) -> Option<Entity> {
    let node = &ast.nodes[id];
    if node.kind != N::Entity {
        return None;
    }
    let body = ast.nodes.get(*node.children.last()?)?;
    let mut entity = Entity {
        name: segment(ast, node.name?)?,
        span: node.span,
        body: body.span,
        base: node
            .children
            .iter()
            .map(|&id| &ast.nodes[id])
            .find(|n| n.kind == N::Path)
            .map_or_else(Vec::new, |n| path_segments(ast, n.span)),
        components: vec![],
        overrides: vec![],
        removed: vec![],
        events: vec![],
        children: vec![],
    };
    if body.kind != N::Body {
        return Some(entity);
    }
    for &child in &body.children {
        let n = &ast.nodes[child];
        match n.kind {
            N::Entity => entity.children.extend(self::entity(ast, child)),
            N::Construction => entity.components.extend(component(ast, child)),
            N::Property | N::Binding | N::Computed => entity.overrides.extend(keys(ast, child)),
            N::Remove => entity.removed.extend(n.name.and_then(|s| segment(ast, s))),
            N::Handler => entity.events.extend(n.name.and_then(|s| segment(ast, s))),
            _ => {}
        }
    }
    Some(entity)
}

pub fn document_tree(ast: &Ast) -> Option<DocumentTree> {
    let doc = ast.nodes[ast.root]
        .children
        .iter()
        .map(|&id| &ast.nodes[id])
        .find(|node| matches!(node.kind, N::Scene | N::Prefab))?;
    let kind = if doc.kind == N::Scene {
        DocumentKind::Scene
    } else {
        DocumentKind::Prefab
    };
    let children = doc
        .children
        .first()
        .map(|&id| &ast.nodes[id])
        .filter(|n| n.kind == N::Body)
        .map_or(doc.children.as_slice(), |n| &n.children);
    Some(DocumentTree {
        kind,
        name: doc.name.and_then(|s| segment(ast, s)),
        entities: children.iter().filter_map(|&id| entity(ast, id)).collect(),
    })
}
