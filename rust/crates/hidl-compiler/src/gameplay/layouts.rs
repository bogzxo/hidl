//! What a layout reads from the scenes that show it: that it is there, and that it can be shown where it stands.
use super::schema::{D2, MemberKind};
use super::{Declared, Finding, Place, family, literal_text, members_of, quoted, text};
use hidl_syntax::{Ast, Node, NodeId, NodeKind as N, Span, TokenKind, layouts};
use std::collections::BTreeMap;

/// Follows every `scene.Hero.stats.coins` of a layout to its end. A layout reads and never calls or writes, so it is
/// the names that can be wrong and what they stand for.
pub fn check_reads(ast: &Ast, scene: &Place, is_3d: bool, declared: &Declared) -> Vec<Finding> {
    let shape = |ty: &str| match ty.trim_end_matches('?') {
        _ if is_3d => members_of(ty),
        "Entity" => D2.root("me").map(|me| me.members),
        ty => D2.shape(ty),
    };
    let mut above = vec![None; ast.nodes.len()];
    for (id, node) in ast.nodes.iter().enumerate() {
        node.children.iter().for_each(|&child| above[child] = Some(id));
    }
    let reads = Reads { ast, above, declared };
    let mut findings = vec![];
    'chains: for (id, node) in ast.nodes.iter().enumerate() {
        if node.kind != N::Name || text(ast, Some(node.span)) != Some("scene") || reads.is_local("scene") {
            continue;
        }
        let (mut place, mut ty, mut below) = (Some(scene), None, id);
        while let Some(up) = reads.above[below].filter(|&up| {
            ast.nodes[up].kind == N::Member && ast.nodes[up].children.first() == Some(&below)
        }) {
            let member = &ast.nodes[up];
            let (Some(span), Some(name)) = (member.name, text(ast, member.name)) else { continue 'chains };
            let of: &str = place.map_or(ty.unwrap_or(""), |place| &place.ty);
            let members = shape(of).unwrap_or(&[]);
            let children = place.map(|place| &place.children);
            if let Some(child) = children.and_then(|children| children.get(name)) {
                if child.worked_out {
                    let message = format!(
                        "'{name}' is worked out by the script, and a layout only reads what is kept. Work it out here \
                         from the values it is made of, or keep it in a `var`."
                    );
                    findings.push(Finding { span, code: "T011", message, suggestion: None });
                    continue 'chains;
                }
                place = Some(child);
            } else if let Some(member) = members.iter().find(|m| m.name == name && m.kind != MemberKind::Method) {
                (place, ty) = (None, Some(member.ty));
            } else {
                let nothing = members.is_empty() && children.is_none_or(BTreeMap::is_empty);
                if !nothing && !place.is_some_and(|place| place.open) {
                    let what = ast.nodes[below].span.text(ast.source()).unwrap_or("");
                    let names = members.iter().filter(|m| m.kind != MemberKind::Method).map(|m| m.name);
                    let names = names.chain(children.into_iter().flatten().map(|(name, _)| name.as_str()));
                    let message = format!("'{what}' has no member '{name}'.");
                    findings.push(Finding::unknown(span, "T019", message, name, names));
                }
                continue 'chains;
            }
            below = up;
        }
        findings.extend(reads.stands(below, place.map_or(ty.unwrap_or(""), |place| &place.ty)));
    }
    findings.extend(ast.nodes.iter().filter_map(|node| reads.kept_braces(node)));
    findings
}

struct Reads<'a> {
    ast: &'a Ast,
    above: Vec<Option<NodeId>>,
    declared: &'a Declared,
}

/// What can stand at one place of a layout.
#[derive(Clone, Copy)]
enum Wanted {
    Condition,
    Of(&'static layouts::Property),
}

impl<'a> Reads<'a> {
    fn text(&self, id: NodeId) -> &'a str {
        text(self.ast, Some(self.ast.nodes[id].span)).unwrap_or_default()
    }

    /// Whether some `for` calls its item that.
    fn is_local(&self, name: &str) -> bool {
        let mut loops = self.ast.nodes.iter().filter(|node| node.kind == N::For);
        loops.any(|node| {
            let pattern = node.children.first().map_or(Span::default(), |&pattern| self.ast.nodes[pattern].span);
            let mut words = self.ast.tokens_in(pattern).iter().filter(|token| token.kind == TokenKind::Word);
            words.any(|word| text(self.ast, Some(word.span)) == Some(name))
        })
    }

    /// Whether the value at `id`, which has the type `ty`, can stand where it does.
    fn stands(&self, id: NodeId, ty: &str) -> Option<Finding> {
        let mut at = id;
        let mut up = self.above[at]?;
        while self.ast.nodes[up].kind == N::Group {
            (at, up) = (up, self.above[up]?);
        }
        let node = &self.ast.nodes[up];
        let first = node.children.first() == Some(&at);
        match (node.kind, text(self.ast, node.operator)) {
            (N::Binary, Some("==" | "!=")) => {
                let other = node.children.iter().find(|&&side| side != at)?;
                self.beside(*other, ty.trim_end_matches('?'))
            }
            (N::Binary, Some("&&" | "||")) | (N::Unary, Some("!")) => self.fits(id, ty, Wanted::Condition),
            (N::If | N::When | N::Conditional, _) if first => self.fits(id, ty, Wanted::Condition),
            _ => self.fits(id, ty, Wanted::Of(self.property(at)?)),
        }
    }

    /// The property that `id` is the value of, straight away or in a branch.
    fn property(&self, mut id: NodeId) -> Option<&'static layouts::Property> {
        let mut up = self.above[id]?;
        while self.ast.nodes[up].kind != N::Property {
            let node = &self.ast.nodes[up];
            let is_branch = match node.kind {
                N::If | N::Conditional => node.children.first() != Some(&id),
                kind => matches!(kind, N::Group | N::Block | N::Tail | N::Statement),
            };
            if !is_branch {
                return None;
            }
            (id, up) = (up, self.above[up]?);
        }
        let name = text(self.ast, self.ast.nodes[up].name)?;
        loop {
            let node = &self.ast.nodes[up];
            match node.kind {
                N::Construction => {
                    return layouts::part(self.text(*node.children.first()?))?.writable().find(|one| one.name == name);
                }
                N::Property | N::Body | N::When | N::If | N::For => up = self.above[up]?,
                _ => return None,
            }
        }
    }

    fn fits(&self, id: NodeId, ty: &str, wanted: Wanted) -> Option<Finding> {
        let bare = ty.trim_end_matches('?');
        let is_enum = self.declared.enums.contains_key(bare);
        let got = match family(bare) {
            _ if is_enum => "a case of an enum",
            Some("number") => "a number",
            Some("text") => "a text",
            Some("bool") => "true or false",
            Some("vec2" | "vec3" | "vec4" | "quat") => "several numbers",
            Some("color") => "a colour",
            Some("list") => "a list",
            Some("duration") => "a time",
            Some("angle") => "an angle",
            Some("Entity") => "an entity",
            _ => return None,
        };
        let what = self.text(id);
        let (name, wanted, help) = match wanted {
            Wanted::Condition if got != "true or false" => {
                let help = match got {
                    "a number" => format!(" Write `{what} > 0`."),
                    _ => String::new(),
                };
                ("A condition".to_owned(), "true or false", help)
            }
            Wanted::Condition => return None,
            Wanted::Of(property) => {
                let name = format!("'{}'", property.name);
                let is_number = matches!(got, "a number" | "a time" | "an angle");
                match property.ty {
                    _ if !property.words.is_empty() && !is_enum => {
                        let asked = match got {
                            "true or false" => String::new(),
                            "a text" => " == \"a\"".into(),
                            _ => " > 0".into(),
                        };
                        let help = format!(" Write `{what}{asked} ? {} : {}`.", property.words[0], property.words.last()?);
                        (name, "one of its own names", help)
                    }
                    "bool" if got != "true or false" && !(property.name == "glass" && is_number) => {
                        let help = if is_number { format!(" Write `{what} > 0`.") } else { String::new() };
                        (name, "true or false", help)
                    }
                    "number" if !is_number => (name, "a number", String::new()),
                    "text" if matches!(got, "several numbers" | "a colour" | "a list" | "an entity") => {
                        (name, "a text", String::new())
                    }
                    "vec2" if bare != "vec2" && !is_number => (name, "two numbers", String::new()),
                    "color" if matches!(got, "a text" | "true or false" | "a list" | "an entity") || is_enum => {
                        (name, "a colour", String::new())
                    }
                    "list" if got != "a list" => (name, "a list", String::new()),
                    _ => return None,
                }
            }
        };
        let message = format!("{name} is {wanted}, and '{what}' is {got}.{help}");
        Some(Finding { span: self.ast.nodes[id].span, code: "T010", message, suggestion: None })
    }

    /// A text that holds something of the game in braces and has no `$` in front of it is shown as it stands.
    fn kept_braces(&self, node: &Node) -> Option<Finding> {
        let shown = text(self.ast, Some(node.span))?;
        if node.kind != N::Literal || !shown.starts_with('"') {
            return None;
        }
        let mut inside = shown.split('{').skip(1).filter_map(|rest| Some(rest.split_once('}')?.0));
        let name = inside.find(|inside| {
            let first = inside.split('.').next().unwrap_or(inside);
            (matches!(first, "scene" | "world") && first != *inside) || self.is_local(first)
        })?;
        let message = format!("`{{{name}}}` is shown as it stands here. With a `$` in front of the text its value is.");
        Some(Finding { span: node.span, code: "W006", message, suggestion: Some(format!("${shown}")) })
    }

    /// What stands beside something of the type `ty` in a `==`. A case of an enum is its name alone.
    fn beside(&self, other: NodeId, ty: &str) -> Option<Finding> {
        let node: &Node = &self.ast.nodes[other];
        let span = node.span;
        if let Some(cases) = self.declared.enums.get(ty) {
            let name = match node.kind {
                N::Name if self.is_local(self.text(other)) => return None,
                N::Name => self.text(other).to_owned(),
                _ => {
                    let written = literal_text(self.ast, other)?;
                    return Some(if cases.contains(&written) {
                        quoted(span, written)
                    } else {
                        unknown_case(span, ty, &written, cases)
                    });
                }
            };
            if !cases.contains(&name) {
                return Some(unknown_case(span, ty, &name, cases));
            }
            let with_values = self.declared.cases_with_values.contains(&(ty.to_owned(), name.clone()));
            let message = format!("'{name}' of {ty} has values, and a layout only knows a case without any.");
            return with_values.then_some(Finding { span, code: "T010", message, suggestion: None });
        }
        let name = self.text(other);
        if node.kind != N::Name || matches!(name, "scene" | "world") || self.is_local(name) {
            return None;
        }
        let (message, suggestion) = match family(ty)? {
            "text" => ("A text stands in quotes.".to_owned(), Some(format!("\"{name}\""))),
            _ => (format!("Nothing here is called '{name}'."), None),
        };
        Some(Finding { span, code: "T010", message, suggestion })
    }
}

fn unknown_case(span: Span, ty: &str, name: &str, cases: &[String]) -> Finding {
    Finding::unknown(span, "T019", format!("{ty} has no '{name}'."), name, cases.iter().map(String::as_str))
}
