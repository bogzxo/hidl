use super::*;

impl<'a> Parser<'a> {
    pub(super) fn body(&mut self) {
        self.body_entries(false);
    }

    pub(super) fn world_document(&mut self) {
        let prev_world = self.in_world;
        self.in_world = true;
        let m = self.mark();
        let kind = if self.eat("scene") {
            self.bump(); // The caller already recognized 2d or 3d.
            N::Scene
        } else {
            self.bump();
            if matches!(self.word(), "2d" | "3d") {
                self.bump();
            }
            N::Prefab
        };
        // As Horizon reads it, whether entities or a `{` follow.
        self.eat(";");
        // Horizon writes the namespace here when it converts an old document.
        if self.at("namespace") && self.look(1) != "{" {
            let header = self.mark();
            self.bump();
            self.path();
            self.semi();
            self.end(header, N::Namespace);
        }
        // `scene 2d settings { ... }` is an unnamed scene that starts with its settings block.
        let name = if self.kind() == K::Word
            && self.look(1) == "{"
            && !self.at("entity")
            && !self.at("settings")
        {
            self.ident()
        } else {
            None
        };
        if self.at("{") {
            self.body_entries(true);
        } else {
            self.eat(";");
            let mut names = std::collections::BTreeSet::new();
            while !self.eof() {
                let pos = self.pos;
                if self.at("entity") {
                    let entity = self.mark();
                    self.entity(entity);
                    self.unique_world_child(&mut names);
                    self.eat(",");
                } else if self.at("settings") && self.look(1) == "{" {
                    self.entry(true);
                    self.eat(",");
                } else {
                    self.error("P004", "Expected an entity or a world body");
                    self.bump();
                }
                self.progress(pos);
            }
        }
        self.named(m, kind, name);
        self.in_world = prev_world;
    }

    fn entity(&mut self, mark: Mark) {
        self.bump();
        let name = if self.kind() == K::String {
            self.world_name()
        } else {
            self.declaration_name()
        };
        if self.eat(":") {
            // The file of a prefab, or its name as in `prefabs.player`.
            if self.kind() == K::String && self.names(0) {
                let file = self.mark();
                self.bump();
                self.end(file, N::Literal);
            } else {
                self.path();
            }
        }
        self.body_entries(true);
        self.named(mark, N::Entity, name);
    }

    fn unique_world_child(&mut self, names: &mut std::collections::BTreeSet<std::borrow::Cow<'a, str>>) {
        if let Some(&id) = self.pending.last() {
            let node = &self.nodes[id];
            if matches!(node.kind, N::Entity | N::Construction)
                && let Some(span) = node.name
                && let Some(name) = span.text(self.src)
                && !names.insert(crate::spoken(name))
            {
                self.errors.push(Diagnostic::new(
                    "P004",
                    span,
                    "Duplicate sibling entity or component name",
                ));
            }
        }
    }

    fn body_entries(&mut self, world: bool) {
        if !self.at("{") {
            self.error("P003", "Expected a body");
            return;
        }
        let m = self.mark();
        let open = self.bump();
        self.nested(|p| {
            let mut names = std::collections::BTreeSet::new();
            while !p.eof() && !p.at("}") {
                let pos = p.pos;
                p.entry(world);
                if world {
                    p.unique_world_child(&mut names);
                }
                let last_is_block = p.pending.last().is_some_and(|&id| {
                    let k = p.nodes[id].kind;
                    matches!(
                        k,
                        N::Construction | N::For | N::If | N::When | N::Entity | N::Remove
                    )
                });
                let newline_sep = (world || p.in_world)
                    && p.last <= p.span().start
                    && p.src[p.last..p.span().start].contains(['\n', '\r']);
                // `{ shape: box size: (1, 2, 1) }`, as Horizon reads it.
                let next_field = (world || p.in_world) && p.kind() == K::Word && p.look(1) == ":";
                if last_is_block || newline_sep || next_field {
                    p.eat(",");
                } else if !p.at("}") && !p.comma("}") {
                    p.missing(",", None);
                }
                p.progress(pos);
            }
        });
        self.close("}", open);
        self.end(m, N::Body);
    }

    fn entry(&mut self, world: bool) {
        let m = self.mark();
        self.annotations();
        match self.word() {
            "entity" if world && self.look(1) != ":" => self.entity(m),
            "remove" if world && self.look(1) != ":" => {
                self.bump();
                let name = self.world_name();
                self.named(m, N::Remove, name);
            }
            "..." => {
                self.bump();
                self.expr();
                self.end(m, N::Spread);
            }
            "on" if self.token(1).kind == K::Word && self.look(2) == "=>" => {
                self.bump();
                let name = self.ident();
                self.bump();
                self.in_function(|p| p.result());
                self.named(m, N::Handler, name);
            }
            "for" | "if" if self.look(1) == "(" => {
                let iteration = self.at("for");
                self.bump();
                self.condition(iteration);
                self.expr();
                if !iteration && self.eat("else") {
                    self.expr();
                }
                self.end(m, if iteration { N::For } else { N::If });
            }
            "when" if self.look(1) != ":" => {
                self.bump();
                self.before_body();
                self.body();
                self.end(m, N::When);
            }
            _ => {
                let mut i = 1;
                if self.names(0) {
                    while self.look(i) == "." && self.names(i + 1) {
                        i += 2;
                    }
                }
                let computed = self.at("[") && self.is_key();
                if computed
                    || (matches!(self.kind(), K::Word | K::String)
                        && matches!(self.look(i), ":" | "=>" | "<=>"))
                {
                    let name = if computed {
                        let open = self.bump();
                        self.expr();
                        self.close("]", open);
                        None
                    } else if self.kind() == K::String && i == 1 {
                        Some(self.bump())
                    } else {
                        self.path()
                    };
                    let op = self.word();
                    let span = self.bump();
                    let kind = match op {
                        "=>" => {
                            self.result();
                            N::Computed
                        }
                        "<=>" => {
                            self.expr();
                            N::Binding
                        }
                        _ => {
                            self.expr();
                            N::Property
                        }
                    };
                    self.finish(m, kind, name, Some(span));
                } else if self.kind() == K::Word
                    && matches!(self.look(1), "," | "}")
                    && !matches!(self.word(), "true" | "false" | "null" | "this")
                {
                    let name = self.bump();
                    self.named(m, N::Flag, Some(name));
                } else {
                    self.expr();
                }
            }
        }
    }

    fn is_key(&self) -> bool {
        self.matching[self.pos]
            .is_some_and(|i| matches!(self.look(i + 1 - self.pos), ":" | "=>" | "<=>"))
    }

    pub(super) fn table(&mut self) {
        let m = self.mark();
        self.bump();
        let open = self.bump();
        let mut count = 0;
        while self.at("|") || self.at("||") {
            let row = self.mark();
            self.eat_split("|", "||");
            loop {
                let pos = self.pos;
                if count == 0 {
                    let m = self.mark();
                    let n = self.ident();
                    self.named(m, N::Name, n);
                } else {
                    self.table_cell();
                }
                if !self.eat_split("|", "||") {
                    self.missing("|", None);
                    break;
                }
                if self.at("|") || self.at("||") || self.at("}") || self.eof() || self.pos == pos {
                    break;
                }
            }
            self.end(row, if count == 0 { N::HeaderRow } else { N::Row });
            count += 1;
        }
        if count < 2 {
            self.error("P003", "A table requires a header and a row");
        }
        self.close("}", open);
        self.end(m, N::Table);
    }
}
