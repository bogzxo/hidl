use super::*;

impl Parser<'_> {
    pub(super) fn annotations(&mut self) {
        while self.at("@") {
            let m = self.mark();
            self.bump();
            let preview = self.at("preview");
            let name = self.ident();
            if preview && self.at("{") {
                self.body();
            } else if self.at("(") {
                self.arguments();
            }
            self.named(m, N::Annotation, name);
        }
    }
    pub(super) fn ty(&mut self) {
        self.nested(|p| {
            let m = p.mark();
            let frozen = if p.at("frozen") && matches!(p.look(1), "(" | "func" | "ref" | "%" | "`")
                || (p.at("frozen") && p.token(1).kind == K::Word)
            {
                Some(p.bump())
            } else {
                None
            };
            let _is_ref = p.eat("ref");
            let function = p.eat("func");
            if p.at("(") {
                let mut arity = 0;
                p.sequence(")", |p| {
                    p.ty();
                    arity += 1;
                    if p.at(",") && p.look(1) == ")" {
                        p.error("P003", "Expected a type after the comma");
                    }
                });
                if !function && arity < 2 {
                    p.error("P003", "Tuple types require at least two elements");
                }
                if function && p.eat(":") {
                    p.ty();
                }
            } else if function {
                p.error("P003", "Expected parameter types after func");
            } else if p.kind() == K::Word || p.at("`") {
                p.path();
                if p.at("<") {
                    p.type_args(false);
                }
            } else if p.at("%") {
                p.bump();
            } else {
                p.error("P003", "Expected a type");
            }
            p.eat("?");
            p.finish(m, N::Type, None, frozen);
        });
    }
    pub(super) fn type_args(&mut self, declaration: bool) {
        let open = self.bump();
        loop {
            let pos = self.pos;
            if declaration {
                let m = self.mark();
                let name = self.declaration_name();
                if self.eat(":") {
                    self.ty();
                }
                self.named(m, N::TypeParameter, name);
            } else {
                self.ty();
            }
            if pos == self.pos || !self.eat(",") {
                break;
            }
        }
        if !self.eat_split(">", ">=") {
            self.missing(">", Some(open));
        }
    }
    pub(super) fn params(&mut self) {
        if !self.at("(") {
            self.error("P003", "Expected parameter list");
            return;
        }
        self.sequence(")", |p| {
            let m = p.mark();
            p.annotations();
            p.parameter_from_habit();
            let name = p.declaration_name();
            if p.eat(":") {
                p.ty();
            }
            if p.eat("=") {
                p.expr();
            }
            p.named(m, N::Parameter, name);
        });
    }
    pub(super) fn function(&mut self, m: Mark, method: bool, kind: N, operator: Option<Span>) {
        let of_struct = std::mem::take(&mut self.in_struct);
        let name = self.declaration_name();
        let staged = matches!(kind, N::Macro | N::Generator);
        if !staged && self.at("<") {
            self.type_args(true);
        }
        self.params();
        if self.arrow_from_habit() || self.eat(":") {
            self.ty();
        } else if staged {
            self.error("P003", "Expected a syntax result type");
        }
        if !method || !self.eat(";") {
            self.in_function(|p| {
                if !staged && p.eat("=>") {
                    p.result();
                    if !p.eof() && !p.at("}") && !(of_struct && p.at(",")) {
                        p.semi();
                    } else {
                        p.eat(";");
                    }
                } else {
                    p.block(false, true);
                }
            });
        }
        self.finish(m, kind, name, operator);
    }
    fn pattern(&mut self) {
        self.nested(|p| {
            let m = p.mark();
            if let Some(close) = match p.word() {
                "(" => Some(")"),
                "[" => Some("]"),
                "{" => Some("}"),
                _ => None,
            } {
                let tuple = close == ")";
                let mut count = 0;
                p.sequence(close, |p| {
                    if tuple {
                        p.pattern();
                        if p.at(",") && p.look(1) == ")" {
                            p.error("P003", "Expected a pattern after the comma");
                        }
                    } else {
                        let m = p.mark();
                        let n = p.declaration_name();
                        p.named(m, N::Name, n);
                    }
                    count += 1;
                });
                if count == 0 || tuple && count == 1 {
                    p.error(
                        "P003",
                        "Expected a nonempty selection or a tuple of patterns",
                    );
                }
                p.end(m, N::Pattern);
            } else {
                let n = p.declaration_name();
                p.named(m, N::Name, n);
            }
        });
    }
    pub(super) fn binding(&mut self, m: Mark) {
        let kind = match self.word() {
            "let" => N::Let,
            "const" => N::Const,
            _ => N::Var,
        };
        self.bump();
        let name = if matches!(self.word(), "(" | "[" | "{") {
            self.pattern();
            None
        } else {
            self.declaration_name()
        };
        if self.eat(":") {
            self.ty();
        }
        self.require("=");
        self.expr();
        self.semi();
        self.named(m, kind, name);
    }
    pub(super) fn declaration(&mut self, m: Mark, items: bool) -> bool {
        if matches!(self.word(), "let" | "var" | "const") {
            self.binding(m);
            return true;
        }
        if self.from_habit(m, false) {
            return true;
        }
        if self.at("comptime") && self.look(1) == "func" {
            self.bump();
        }
        let thread_op = if self.at("thread") && self.look(1) == "func" {
            Some(self.bump())
        } else {
            None
        };
        if self.eat("func") {
            self.function(m, false, N::Function, thread_op);
            return true;
        }
        if self.at("comptime") && matches!(self.look(1), "{" | "if") {
            self.bump();
            let conditional = self.eat("if");
            if conditional {
                self.condition(false);
            }
            self.block(items, !items);
            if conditional && self.eat("else") {
                self.block(items, !items);
            }
            self.end(m, N::Stage);
            return true;
        }
        if !items {
            return false;
        }
        let partial = self.at("partial")
            && matches!(
                self.look(1),
                "class" | "struct" | "shape" | "panel" | "open" | "abstract"
            );
        if partial {
            self.bump();
        }
        if matches!(self.word(), "open" | "abstract") && self.look(1) == "class" {
            self.bump();
        }
        let declaration_word = self.word();
        let kind = match declaration_word {
            "project" if self.look(1) == "{" => N::Project,
            "expects" if self.look(1) == "{" => N::Contract,
            "migrate" if self.token(1).kind == K::Decimal => N::Migration,
            "struct" | "component" => N::Shape,
            "shape" if partial || self.token(1).kind == K::Word => {
                self.old_word(Some("struct"), "'shape' is called 'struct'");
                N::Shape
            }
            "class" | "behaviour" => N::Class,
            "interface" => N::Interface,
            "extend" => N::Extend,
            "panel" if partial => N::Panel,
            "union" => N::Union,
            "enum" => N::Enum,
            "style" => N::Style,
            "macro" => N::Macro,
            "generator" => N::Generator,
            _ => return false,
        };
        let declaration = self.bump();
        let mut name = None;
        match kind {
            N::Project => self.body(),
            N::Contract => {
                if self.look(1) == "}" {
                    self.error("P003", "Expected at least one contract field");
                }
                self.sequence("}", |p| {
                    let field = p.mark();
                    p.annotations();
                    let name = p.declaration_name();
                    p.require(":");
                    p.ty();
                    if p.eat("=") {
                        p.expr();
                    }
                    p.named(field, N::Field, name);
                });
            }
            N::Migration => {
                for n in 0..2 {
                    if n == 1 {
                        self.require("->");
                    }
                    if self.kind() == K::Decimal {
                        self.bump();
                    } else {
                        self.error("P004", "Expected migration version");
                    }
                }
                self.block(false, true);
            }
            N::Macro | N::Generator => {
                if kind == N::Macro && !self.eat("annotation") {
                    self.require("func");
                }
                self.function(m, false, kind, None);
                return true;
            }
            N::Style => {
                if !self.layout {
                    self.error("P004", "A style stands in a file that starts with `layout`");
                }
                name = self.declaration_name();
                self.body();
            }
            N::Enum | N::Union => {
                name = self.declaration_name();
                if kind == N::Union && self.at("<") {
                    self.type_args(true);
                }
                if kind == N::Enum && self.eat("=") {
                    let g = self.mark();
                    self.require("generate");
                    self.path();
                    self.arguments();
                    self.semi();
                    self.end(g, N::Generate);
                } else if self.at("{") {
                    if self.look(1) == "}" {
                        self.error("P003", "Expected at least one case");
                    }
                    self.sequence("}", |p| {
                        let v = p.mark();
                        let n = p.ident();
                        if p.at("(") {
                            p.params();
                        }
                        p.named(v, N::Variant, n);
                    });
                } else {
                    self.error("P003", "Expected cases");
                }
            }
            _ => {
                if kind == N::Extend {
                    self.ty();
                } else {
                    name = self.declaration_name();
                    if self.at("<") {
                        self.type_args(true);
                    }
                    if kind == N::Class && self.at("(") {
                        self.params();
                    }
                    if declaration_word == "behaviour" && self.at("for") {
                        let target = self.mark();
                        self.bump();
                        self.path();
                        self.end(target, N::Reference);
                    }
                    if self.eat(":") {
                        self.ty();
                        if self.at("(") {
                            self.arguments();
                        }
                        while self.eat(",") {
                            self.ty();
                            if self.at("(") {
                                self.arguments();
                            }
                        }
                    }
                }
                self.members(kind == N::Shape, declaration_word == "behaviour");
            }
        }
        if matches!(declaration_word, "component" | "behaviour") {
            self.finish(m, kind, name, Some(declaration));
        } else {
            self.named(m, kind, name);
        }
        true
    }
    fn members(&mut self, shape: bool, behaviour: bool) {
        if !self.at("{") {
            self.error("P003", "Expected member body");
            return;
        }
        let open = self.bump();
        while !self.eof() && !self.at("}") {
            let pos = self.pos;
            let m = self.mark();
            self.annotations();
            if matches!(self.word(), "private" | "internal" | "public") && self.look(1) == ":" {
                self.bump();
                self.bump();
                self.end(m, N::Access);
                continue;
            }
            if shape && self.eat("...") {
                self.end(m, N::Spread);
                break;
            }
            while matches!(self.word(), "open" | "override" | "abstract" | "static")
                && self.look(1) != ":"
            {
                self.bump();
            }
            if behaviour && self.at("expects") && self.look(1) == "{" {
                self.declaration(m, true);
            } else if behaviour && self.at("on") && self.look(1) != ":" {
                let op = self.bump();
                let name = self.ident();
                if !matches!(
                    name.and_then(|span| span.text(self.src)),
                    Some(
                        "ready"
                            | "tick"
                            | "fixed_tick"
                            | "enable"
                            | "disable"
                            | "destroy"
                            | "reload"
                    )
                ) {
                    self.error("P004", "Unknown behaviour lifecycle hook");
                }
                if self.at("(") {
                    self.params();
                }
                let actual = self.pending[m.children..]
                    .iter()
                    .filter(|&&id| self.nodes.list[id as usize].kind == N::Parameter)
                    .count();
                let expected = usize::from(matches!(
                    name.and_then(|span| span.text(self.src)),
                    Some("tick" | "fixed_tick" | "reload")
                ));
                if actual != expected {
                    self.error("P004", format!("Expected {expected} lifecycle parameters"));
                }
                self.in_function(|p| p.block(false, true));
                self.finish(m, N::Function, name, Some(op));
            } else if self.at("thread") && self.look(1) == "func" {
                let thread_op = self.bump();
                self.bump();
                self.in_struct = shape;
                self.function(m, true, N::Function, Some(thread_op));
                if shape {
                    self.eat(",");
                }
            } else if self.eat("func") {
                self.in_struct = shape;
                self.function(m, true, N::Function, None);
                if shape {
                    self.eat(",");
                }
            } else if !shape && matches!(self.word(), "let" | "var" | "const") {
                self.binding(m);
            } else if !shape && self.eat("event") {
                let name = self.ident();
                self.params();
                self.semi();
                self.named(m, N::Event, name);
            } else if !shape && self.from_habit(m, true) {
            } else if self.kind() == K::Word || self.at("`") {
                let name = self.ident();
                let mut computed = self.eat("=>");
                if computed {
                    self.result();
                } else if self.eat(":") {
                    self.ty();
                    if self.eat("=>") {
                        computed = true;
                        self.result();
                    } else if self.eat("=") {
                        self.expr();
                    }
                } else if shape {
                    self.require(":");
                    self.ty();
                    if self.eat("=") {
                        self.expr();
                    }
                } else {
                    self.error(
                        "P004",
                        "Expected a method, field binding or computed member",
                    );
                }
                self.named(m, if computed { N::Computed } else { N::Field }, name);
                if shape {
                    if !self.at("}") && !self.comma("}") && !self.eof() {
                        self.missing(",", None);
                    }
                } else {
                    self.semi();
                }
            } else {
                self.error("P004", "Invalid member");
                self.bump();
                self.end(m, N::Error);
            }
            self.progress(pos);
        }
        self.close("}", open);
    }
}
