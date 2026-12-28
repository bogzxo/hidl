use super::*;

impl<'a> Parser<'a> {
    pub(super) fn body(&mut self) {
        self.body_entries(false);
    }

    pub(super) fn world_document(&mut self) {
        let prev_world = self.in_world;
        self.in_world = true;
        let m = self.mark();
        let mut has_mode = true;
        let kind = if self.eat("scene") {
            self.bump(); // The caller already recognized 2d or 3d.
            N::Scene
        } else {
            let word = self.bump();
            if !matches!(self.word(), "2d" | "3d") {
                has_mode = false;
                self.old(word, None, "The first line must be 'prefab 2d' or 'prefab 3d'");
            } else {
                self.bump();
            }
            N::Prefab
        };
        if self.at(";") {
            self.no_separator("No ';' after the header of a scene or prefab");
        }
        let header = m.start..self.span().start;
        if self.at("namespace") && self.look(1) != "{" {
            let header = self.mark();
            self.bump();
            self.path();
            self.semi();
            self.end(header, N::Namespace);
        }
        // The file is called as the document is, and what is in it stands at its top.
        let has_name = self.kind() == K::Word && self.look(1) == "{" && !matches!(self.word(), "entity" | "settings");
        let is_wrapped = has_name || self.at("{");
        if is_wrapped {
            let written = self.src[header].trim_end();
            let message = format!("No name or brace after `{written}`. The content starts in the next line");
            // One message for the header is enough.
            if has_mode {
                self.error("P004", message);
            }
            if has_name {
                self.bump();
            }
            self.bump();
        }
        let mut turn = None;
        while !self.eof() && self.goes_on(&mut turn) {
            let pos = self.pos;
            if self.at("@") {
                self.annotation_in_world();
            } else if self.at("entity") {
                let entity = self.mark();
                self.entity(entity);
                self.unique_world_child(m.start);
            } else if self.at("settings") && self.look(1) == "{" {
                self.entry(true);
            } else if is_wrapped && matches!(self.word(), "," | "}") {
                self.bump();
            } else if self.at(",") {
                self.no_separator("No ',' between top-level entities");
            } else {
                self.error("P004", "Only entities are allowed at the top level of a scene or prefab, for example `entity Coin { }`");
                self.bump();
            }
            self.progress(pos);
        }
        self.end(m, kind);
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

    fn unique_world_child(&mut self, body: usize) {
        if let Some(node) = self.latest()
            && matches!(node.kind, N::Entity | N::Construction)
            && let Some(span) = node.name.span()
            && let Some(name) = span.text(self.src)
            && !self.siblings.insert((body, crate::spoken(name)))
        {
            self.errors.push(Diagnostic::new("P004", span, "Duplicate name in the same scope"));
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
            let mut turn = None;
            while !p.eof() && !p.at("}") && p.goes_on(&mut turn) {
                let pos = p.pos;
                p.entry(world);
                if world {
                    p.unique_world_child(open.start);
                }
                if p.entry_end() {
                    p.bump();
                    p.eat(",");
                }
                p.progress(pos);
            }
        });
        self.close("}", open);
        self.end(m, N::Body);
    }

    /// An annotation would do nothing in a scene or a prefab.
    fn annotation_in_world(&mut self) {
        self.error(
            "P004",
            "Annotations are only supported in scripts, not in scenes and prefabs",
        );
        let m = self.mark();
        self.annotations();
        self.end(m, N::Error);
    }

    /// What an `if` or a `for` in a body is about: one part, or entries in braces.
    fn governed(&mut self) {
        if self.at("{") {
            self.body();
        } else {
            self.expr();
        }
    }

    /// `remove Arm.hand` takes something away in another entity, which is written in that entity.
    fn removed_inside(&mut self, first: Option<Span>) -> Option<Span> {
        let mut names: Vec<_> = first.into_iter().collect();
        while self.at(".") {
            self.bump();
            names.extend(self.world_name());
        }
        let (&start, &last) = (names.first()?, names.last()?);
        let whole = Span { start: start.start, end: last.end };
        let text = |span: Span| span.text(self.src).unwrap_or_default();
        let [of @ .., _] = &names[..] else { return first };
        let right = of.iter().rev().fold(format!("remove {},", text(last)), |inside, &of| format!("entity {} {{ {inside} }}", text(of)));
        let message = format!("Use `{right}` instead of `remove {}`", text(whole));
        self.errors.push(Diagnostic::new("P004", whole, message));
        Some(last)
    }

    fn entry(&mut self, world: bool) {
        let m = self.mark();
        if world && self.at("@") {
            self.annotation_in_world();
        }
        self.annotations();
        match self.word() {
            "entity" if world && self.look(1) != ":" => self.entity(m),
            "remove" if world && self.look(1) != ":" => {
                self.bump();
                let mut name = self.world_name();
                if self.at(".") {
                    name = self.removed_inside(name);
                }
                self.named(m, N::Remove, name);
            }
            "..." => {
                if !self.layout {
                    self.error(
                        "P004",
                        "`...` applies a style to a layout element. Use `value with { … }` to copy a struct",
                    );
                }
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
            "for" | "if" | "when" if !matches!(self.look(1), ":" | "," | "}" | "=>" | "." | "<=>") => {
                if self.at("when") {
                    self.old(self.token(0).span(), Some("if"), "Use `if` for conditional content, as in a script");
                }
                let iteration = self.at("for");
                self.bump();
                let brackets = self.condition(iteration);
                if !brackets && !self.at("{") {
                    self.error("P003", "Expected '{' after a condition without parentheses");
                }
                self.governed();
                if !iteration && self.eat("else") {
                    if self.at("if") {
                        self.entry(world)
                    } else {
                        self.governed()
                    }
                }
                self.end(m, if iteration { N::For } else { N::If });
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
                        self.error(
                            "P007",
                            "Computed names aren't supported in braces. Use `entries[name] = value;` afterwards",
                        );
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
        self.closing(self.pos)
            .is_some_and(|i| matches!(self.look(i + 1 - self.pos), ":" | "=>" | "<=>"))
    }

    pub(super) fn table(&mut self) {
        let m = self.mark();
        self.bump();
        let open = self.bump();
        let mut count = 0;
        let mut rows = None;
        while (self.at("|") || self.at("||")) && self.goes_on(&mut rows) {
            let row = self.mark();
            self.eat_split("|", "||");
            let mut turn = None;
            while self.goes_on(&mut turn) {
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
