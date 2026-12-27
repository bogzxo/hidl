use super::*;

/// Why a hook has no `requires` and no `ensures`.
const OF_ENGINE: &str = "The engine calls this, so no line of a script could be wrong. What has to be so stands behind `invariant` in the behaviour, or behind `assert` in here";

impl Parser<'_> {
    pub(super) fn annotations(&mut self) {
        while self.at("@") {
            let m = self.mark();
            self.bump();
            let has_body = self.at("preview") || self.at("design");
            let name = self.ident();
            if has_body && self.at("{") {
                self.body();
            } else if self.at("(") {
                self.arguments();
            }
            self.named(m, N::Annotation, name);
        }
    }
    /// The word `scene` of an `@scene(…)` in front of a function.
    fn scene_in_front(&self, m: Mark) -> Option<Span> {
        let is_function = self.at("func") || self.begins_test() || matches!(self.word(), "async" | "thread") && self.look(1) == "func";
        let notes = self.pending[m.children..].iter().map(|&id| &self.nodes.list[id as usize]);
        let mut words = notes.filter(|node| node.kind == N::Annotation).filter_map(|node| node.name.span());
        words.find(|word| is_function && word.text(self.src) == Some("scene"))
    }
    pub(super) fn ty(&mut self) {
        self.nested(|p| {
            let m = p.mark();
            let frozen = if p.at("frozen") && matches!(p.look(1), "(" | "func")
                || (p.at("frozen") && p.token(1).kind == K::Word)
            {
                Some(p.bump())
            } else {
                None
            };
            if p.at("ref") {
                p.error(
                    "P007",
                    "`ref` is not needed. A class, a list and a map are handed on as themselves",
                );
                p.bump();
            }
            let function = p.eat("func");
            if p.at("(") {
                let mut arity = 0;
                p.sequence(")", |p| {
                    p.ty_inside();
                    arity += 1;
                    if p.at(",") && p.look(1) == ")" {
                        p.error("P003", "Expected a type after the comma");
                    }
                });
                if !function && arity < 2 {
                    p.error("P003", "A tuple has at least two types, as in '(int, text)'");
                }
                if function && p.eat(":") {
                    // `rule: func(int): int in 0 to 5` would give the range to the variable.
                    p.ty_inside();
                }
            } else if function {
                p.error("P003", "Expected parameter types after func");
            } else if p.kind() == K::Word {
                if p.at("void") {
                    p.old_word(None, "A function that gives nothing back has no type behind it");
                }
                let start = p.span().start;
                p.path();
                if p.at("<") {
                    p.type_args(false);
                }
                p.list_from_habit(start);
            } else {
                p.error("P003", "Expected a type");
            }
            p.eat("?");
            p.finish(m, N::Type, None, frozen);
        });
    }
    /// The range behind the type of what is declared, `max: int in 1 to 30`.
    pub(super) fn limits(&mut self) {
        if !self.at("in") {
            return;
        }
        let m = self.mark();
        self.bump();
        let sign = self.both_ends();
        self.finish(m, N::Limits, None, sign);
    }
    /// A type inside of another one, which can't have a range.
    fn ty_inside(&mut self) {
        self.ty();
        if self.at("in") {
            let start = self.span().start;
            let known = self.errors.len();
            let m = self.mark();
            self.limits();
            self.pending.truncate(m.children);
            if self.errors.len() == known {
                let message = "A range belongs to a field, a variable or a parameter and not into another type, as nobody would look at what is put in there later. Make a `struct` with a field that has the range";
                self.errors.push(Diagnostic::new("P004", Span::new(start, self.last), message));
            }
        }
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
                self.ty_inside();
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
                p.limits();
            }
            if p.eat("=") {
                p.expr();
            }
            p.named(m, N::Parameter, name);
        });
    }
    pub(super) fn function(&mut self, m: Mark, method: bool, kind: N, operator: Option<Span>) {
        let name = self.declaration_name();
        if self.at("<") {
            self.type_args(true);
        }
        self.params();
        if self.arrow_from_habit() || self.eat(":") {
            self.ty();
            self.limits();
        }
        let rule = self.rules_of_function();
        if !method || !self.eat(";") {
            self.in_function(|p| {
                if p.eat("=>") {
                    p.after_arrow();
                } else {
                    p.block(false, true);
                }
            });
        } else if let Some(rule) = rule {
            let message = "A function without a body does nothing that could be looked at. The rule stands at the functions that have one";
            self.errors.push(Diagnostic::new("P004", rule, message));
        }
        self.finish(m, kind, name, operator);
    }
    /// `requires amount > 0` and `ensures result >= 0`, each with one condition, between the head of a function and its body.
    /// Gives the first one of these words.
    fn rules_of_function(&mut self) -> Option<Span> {
        let mut first = None;
        loop {
            let own = match self.word() {
                "requires" | "ensures" => true,
                "require" | "ensure" => false,
                _ => return first,
            };
            if !own {
                let word = if self.at("require") { "requires" } else { "ensures" };
                self.old_word(Some(word), &format!("The word is `{word}`"));
            }
            first = first.or(Some(self.span()));
            let m = self.mark();
            self.rule(m);
            if self.at(";") && matches!(self.look(1), "requires" | "ensures" | "{" | "=>") {
                self.no_separator("No `;` stands behind a rule of a function, as its body comes below");
            }
        }
    }
    /// The same behind the head of something that can't have such rules, and why.
    fn no_rules(&mut self, message: &str) {
        if matches!(self.word(), "requires" | "ensures") {
            self.error("P004", message);
            let (before, known) = (self.pending.len(), self.errors.len());
            self.rules_of_function();
            self.pending.truncate(before);
            self.errors.truncate(known);
        }
    }
    /// A word of the language, the condition behind it, and behind `when` the one that says where it counts.
    fn rule(&mut self, m: Mark) {
        let word = self.bump();
        let name = word.text(self.src).unwrap_or_default();
        self.rule_condition(&match name {
            "ensures" | "ensure" => "`ensures` stands what has to be so when the function is done, as in `ensures result >= 0`".to_owned(),
            "invariant" => "`invariant` stands what is always so, as in `invariant this.count >= 0;`".to_owned(),
            _ => "`requires` stands what has to be so before the function runs, as in `requires amount > 0`".to_owned(),
        });
        if self.at("when") || self.at("if") {
            if self.at("if") {
                self.old_word(Some("when"), "What says where the rule counts stands behind `when`");
            }
            self.bump();
            self.rule_condition("`when` stands what says where the rule counts, as in `invariant this.has_key when this.is_open;`");
        }
        let children = self.pending.len();
        let implies = matches!(self.word(), "implies" | "->" | "==>") || name == "invariant" && self.at("=>");
        if implies {
            let form = format!("\"If a, then b\" is written the other way round, `{name} b when a`");
            self.old_word(None, &form);
            self.bump();
            self.before_arrow();
        }
        while name != "invariant" && self.at(",") {
            let is_text = matches!(self.token(1).kind, K::String | K::InterpolationStart);
            self.error("P004", if is_text {
                "The message shows the condition and what both sides are, so no text stands behind it".to_owned()
            } else {
                format!("Each condition has a line of its own, with `{name}` in front of it")
            });
            self.bump();
            self.before_arrow();
        }
        self.pending.truncate(children);
        self.finish(m, N::Rule, None, Some(word));
    }
    /// The condition of a rule. Whoever is still writing has none yet, and what comes below is no part of it.
    fn rule_condition(&mut self, missing: &str) {
        let is_over = self.boundary() || matches!(self.word(), "{" | "=>" | "when" | "requires" | "ensures") || self.begins_line() && self.begins_member();
        if !is_over {
            return self.before_arrow();
        }
        let m = self.mark();
        self.errors.push(Diagnostic::new("P003", Span::new(self.last, self.last), format!("Behind {missing}")));
        self.end(m, N::Error);
    }
    /// Whether an `invariant` begins here. A field and a variable can have this name.
    fn begins_invariant(&self) -> bool {
        self.at("invariant") && !matches!(self.look(1), ":" | "=" | "=>")
    }
    fn after_arrow(&mut self) {
        self.result();
        if !self.eof() && !self.at("}") {
            self.semi();
        } else {
            self.eat(";");
        }
    }
    /// `area: float => width * height;`, a function without parameters that is read like a field. Its `=>` is the
    /// operator of the node.
    fn computed(&mut self, m: Mark, name: Option<Span>, shape: bool) {
        let arrow = self.bump();
        if shape {
            self.in_function(|p| p.result());
            if self.at(",") {
                self.no_separator("What is worked out ends with `;`, only a field has a comma behind it");
            } else if !self.eof() && !self.at("}") {
                self.semi();
            } else {
                self.eat(";");
            }
        } else {
            self.in_function(|p| p.after_arrow());
        }
        self.finish(m, N::Function, name, Some(arrow));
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
                        "Expected names in the brackets, as in 'let (a, b) = pair;'",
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
        self.named_value(m, kind);
    }
    /// What stands behind the `let`.
    pub(super) fn named_value(&mut self, m: Mark, kind: N) {
        let name = if matches!(self.word(), "(" | "[" | "{") {
            self.pattern();
            None
        } else {
            self.declaration_name()
        };
        if self.eat(":") {
            self.ty();
            self.limits();
        }
        if self.at(";") {
            self.error("P003", "What is declared starts with a value, as in 'var count: int = 0;'");
        } else {
            self.require("=");
            self.expr();
        }
        self.semi();
        self.named(m, kind, name);
    }
    /// Whether a test begins here. `test` is a name like any other everywhere else.
    fn begins_test(&self) -> bool {
        let at = usize::from(self.at("async"));
        let is_named = match self.token(at + 1).kind {
            K::String | K::InterpolationStart => true,
            // `test gate_opens { … }`, without the quotes.
            K::Word => at == 0 && self.look(2) == "{",
            _ => false,
        };
        self.look(at) == "test" && is_named
    }
    /// `test "the gate opens" { … }`, a function that has the sentence as its name.
    fn test(&mut self, m: Mark, is_top: bool) -> Option<Span> {
        if self.at("async") {
            self.old_word(Some(""), "A test may wait as it is. Write `test` without `async`");
            self.bump();
        }
        let word = self.bump();
        if !is_top {
            let message = "A test stands at the top of a file, and not in a function or a class";
            self.errors.push(Diagnostic::new("P004", word, message));
        }
        let name = match self.kind() {
            K::String => {
                if matches!(self.word(), "\"\"" | "\"") {
                    self.error("P003", "The sentence says what has to be so, as in `test \"the gate opens\" { … }`");
                }
                Some(self.bump())
            }
            K::Word => {
                self.error("P003", format!("The name of a test is a sentence in quotes, as in `test \"{}\" {{ … }}`", self.word().replace('_', " ")));
                Some(self.bump())
            }
            _ => {
                self.error("P003", "The name of a test is always the same, so it is a text without `$`");
                self.expr();
                None
            }
        };
        if self.at("(") {
            self.params();
        }
        if self.at(":") {
            self.error("P004", "A test gives nothing. What has to be so stands behind `assert` in it, as in `assert stack.length == 3;`");
            self.bump();
            self.ty();
        }
        self.no_rules("A test takes what fits the ranges of its parameters, as in `test \"…\" (count: int in 1 to 9)`, and `assert` says what has to be so");
        if self.at("=>") {
            self.error("P004", "A test has a block, as in `test \"two is two\" { assert 1 + 1 == 2; }`");
            self.bump();
            self.in_function(|p| p.after_arrow());
        } else {
            self.in_function(|p| p.block(false, true));
        }
        self.finish(m, if is_top { N::Function } else { N::Error }, name, Some(word));
        name
    }
    /// Whether `assert` is the word of the language here. A variable can have this name, and a function can't.
    pub(super) fn begins_assert(&self) -> bool {
        !matches!(self.look(1), "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "." | "?.")
    }
    /// `assert condition;`, or `assert condition, "what is wrong";`.
    pub(super) fn assert(&mut self) {
        self.bump();
        if matches!(self.word(), ";" | "}") {
            self.error("P003", "What has to be so stands behind it, as in `assert stack.length == 3;`");
        } else {
            let is_call = self.asserts_with_brackets();
            if is_call {
                self.error("P007", "`assert` has no brackets, as in `assert stack.length == 3, \"what is wrong\";`");
                self.bump();
            }
            self.expr();
            if self.at("=") {
                self.error("P007", "Two things are compared with `==`");
                self.bump();
                self.expr();
            }
            if self.eat(",") {
                self.expr();
            }
            if is_call {
                self.eat(",");
                self.eat(")");
            }
        }
        self.semi();
    }
    /// `assert(a == b, "text")`, as other languages write it.
    fn asserts_with_brackets(&self) -> bool {
        let Some(end) = self.at("(").then(|| self.closing(self.pos)).flatten() else { return false };
        let mut at = self.pos + 1;
        while at < end && self.text(self.tokens[at]) != "," {
            at = self.closing(at).unwrap_or(at) + 1;
        }
        at < end && self.tokens.get(end + 1).is_some_and(|&next| self.text(next) == ";")
    }
    /// Whether a type alias begins here. `type` is a name everywhere else, as in `type: text`.
    fn begins_alias(&self) -> bool {
        self.at("type") && self.token(1).kind == K::Word && matches!(self.look(2), "=" | "<")
    }
    /// `type Percent = int in 0 to 100;`
    fn alias(&mut self, m: Mark, is_top: bool) {
        let word = self.span();
        self.bump();
        if !is_top {
            let message = "A type alias stands at the top of a file, and all of the file knows it";
            self.errors.push(Diagnostic::new("P004", word, message));
        }
        let name = self.declaration_name();
        if self.at("<") {
            self.error("P004", "A type alias takes no types of its own. Write out what it stands for, as in `type Scores = map<text, int>;`");
            self.type_args(true);
        }
        self.require("=");
        if self.begins_line() {
            // Whoever is still writing has nothing there yet, and the next line is no part of it.
            self.errors.push(Diagnostic::new("P003", Span::new(self.last, self.last), "Behind '=' stands the type, as in 'type Percent = int in 0 to 100;'"));
            return self.named(m, if is_top { N::Alias } else { N::Error }, name);
        }
        self.ty();
        self.limits();
        if self.at("|") {
            self.error("P004", "A value that is one of several kinds is a `union`, as in `union Shape { circle(radius: float), square(side: float) }`");
            while !self.eof() && !matches!(self.word(), ";" | "}") {
                self.bump();
            }
        }
        self.semi();
        self.named(m, if is_top { N::Alias } else { N::Error }, name);
    }
    pub(super) fn declaration(&mut self, m: Mark, items: bool) -> bool {
        if matches!(self.word(), "let" | "var" | "const") {
            self.binding(m);
            return true;
        }
        self.once_in_front();
        let is_started = matches!(self.word(), "async" | "thread") && self.look(1) == "func";
        if !is_started && (self.async_from_habit(m, false) || self.from_habit(m, false)) {
            return true;
        }
        if self.at("comptime") && self.look(1) == "func" {
            self.once();
        }
        if items && let Some(word) = self.scene_in_front(m) {
            let inner = self.mark();
            if self.begins_test() {
                let name = self.test(inner, true);
                self.finish(m, N::Class, name, Some(word));
                return true;
            }
            let start = is_started.then(|| self.bump());
            if self.eat("func") {
                self.function(inner, false, N::Function, start);
                let name = self.nodes.list.last().and_then(|function| function.name.span());
                self.finish(m, N::Class, name, Some(word));
                return true;
            }
        }
        let start = is_started.then(|| self.bump());
        if self.eat("func") {
            self.function(m, false, N::Function, start);
            return true;
        }
        if self.begins_alias() {
            self.alias(m, items);
            return true;
        }
        if self.begins_test() {
            self.test(m, items);
            return true;
        }
        if !items {
            return false;
        }
        if self.dropped(m) {
            return true;
        }
        let partial = self.at("partial")
            && matches!(
                self.look(1),
                "class" | "struct" | "shape" | "open" | "abstract"
            );
        if partial {
            self.bump();
        }
        if matches!(self.word(), "open" | "abstract") && self.look(1) == "class" {
            self.bump();
        }
        let declaration_word = self.declaring_word().unwrap_or(self.word());
        let kind = match declaration_word {
            "project" if self.look(1) == "{" => N::Project,
            "expects" if self.look(1) == "{" => N::Contract,
            "struct" | "component" => N::Shape,
            "shape" if partial || self.token(1).kind == K::Word => {
                self.old_word(Some("struct"), "'shape' is called 'struct'");
                N::Shape
            }
            "class" | "behaviour" => N::Class,
            "interface" => N::Interface,
            "extend" => N::Extend,
            "union" => N::Union,
            "enum" => N::Enum,
            "style" => N::Style,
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
                if self.at("{") {
                    if self.look(1) == "}" {
                        self.error("P003", "Expected at least one case");
                    }
                    let mut has_values = false;
                    self.sequence("}", |p| {
                        let v = p.mark();
                        let n = p.ident();
                        if p.at("(") {
                            has_values = true;
                            p.params();
                        }
                        p.named(v, N::Variant, n);
                    });
                    if has_values && kind == N::Enum {
                        let message = "A case of an `enum` is a name alone. One with values stands in a `union`, as in `union Order { wait, move(dx: float) }`";
                        self.old(declaration, Some("union"), message);
                    }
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
                let first = self.pending.len();
                self.members(kind == N::Shape, declaration_word == "behaviour");
                if matches!(kind, N::Interface | N::Extend) {
                    let rules = self.pending[first..].iter().map(|&id| &self.nodes.list[id as usize]).filter(|node| node.kind == N::Rule);
                    let words: Vec<_> = rules.filter_map(|rule| rule.operator.span()).collect();
                    let message = "An `invariant` stands in the struct, the component, the class or the behaviour whose fields it names";
                    self.errors.extend(words.into_iter().map(|word| Diagnostic::new("P004", word, message)));
                }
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
            self.error("P003", "Expected '{'");
            return;
        }
        let open = self.bump();
        let mut before = self.errors.len();
        while !self.eof() && !self.at("}") {
            if std::mem::replace(&mut before, self.errors.len()) < self.errors.len() {
                self.skip_to_member();
                if self.eof() || self.at("}") {
                    break;
                }
            }
            let pos = self.pos;
            let m = self.mark();
            self.annotations();
            if shape && matches!(self.word(), "private" | "internal" | "public") {
                if self.look(1) == ":" || self.token(1).kind == K::Word {
                    let message = "Everybody sees all of a struct, so this word has no place in one. A class can keep things to itself";
                    self.error("P004", message);
                    self.bump();
                    self.eat(":");
                    self.end(m, N::Error);
                    continue;
                }
            }
            if shape && matches!(self.word(), "let" | "var" | "const") && self.token(1).kind == K::Word {
                let message = format!("A field of a struct is written without `{}`. It never changes", self.word());
                self.error("P004", message);
                self.bump();
            }
            if matches!(self.word(), "private" | "internal" | "public") && self.look(1) == ":" {
                self.bump();
                self.bump();
                self.end(m, N::Access);
                continue;
            }
            if matches!(self.word(), "private" | "internal" | "public") && self.token(1).kind == K::Word {
                let word = self.word().to_owned();
                let form = format!("Write `{word}:` in a line of its own. It holds for all members below it");
                self.old_word(None, &form);
                self.bump();
            }
            if self.begins_test() {
                self.test(m, false);
                continue;
            }
            if shape && self.eat("...") {
                self.end(m, N::Spread);
                break;
            }
            let first = self.pos;
            for _ in 0..2 {
                while matches!(self.word(), "open" | "override" | "abstract" | "static")
                    && self.look(1) != ":"
                {
                    self.bump();
                }
                self.once_in_front();
            }
            let words = &self.tokens[first..self.pos];
            let is_static = words.iter().any(|word| word.span().text(self.src) == Some("static"));
            let before = words.last().map(|word| word.span()).filter(|_| self.at("on") && self.look(1) == "change");
            if self.begins_invariant() {
                if self.pos > first {
                    self.error("P004", "An `invariant` stands without a word in front of it");
                }
                if self.pending.len() > m.children {
                    self.error("P004", "An annotation does nothing in front of an `invariant`");
                    self.pending.truncate(m.children);
                }
                self.rule(m);
                if self.errors.last().is_some_and(|d| d.code == "P003" && d.span == Span::new(self.last, self.last)) {
                    // The condition is missing, and the separator behind it is no mistake of its own.
                    self.eat(if shape { "," } else { ";" });
                } else if shape {
                    self.entry_end();
                } else {
                    self.semi();
                }
                self.progress(pos);
                continue;
            }
            if behaviour && self.at("expects") && self.look(1) == "{" {
                self.declaration(m, true);
            } else if self.at("on") && self.look(1) == "change" && self.look(2) != ":" {
                if let Some(word) = before {
                    let message = match word.text(self.src) {
                        Some("static") => "A hook belongs to an object, so it can't be `static`",
                        _ => "`on change` stands without a word in front of it. The hook of the class below runs as well, and first",
                    };
                    self.errors.push(Diagnostic::new("P004", word, message));
                }
                self.on_change(m, shape);
            } else if behaviour && self.at("on") && self.look(1) != ":" {
                let op = self.bump();
                let name = self.ident();
                let known = matches!(
                    name.and_then(|span| span.text(self.src)),
                    Some(
                        "ready"
                            | "tick"
                            | "fixed_tick"
                            | "enable"
                            | "disable"
                            | "destroy"
                            | "reload"
                            | "quit"
                    )
                );
                if !known {
                    let name = name.and_then(|span| span.text(self.src)).unwrap_or("…");
                    let hooks = "`on ready`, `on fixed_tick(dt)`, `on tick(dt)`, `on enable`, `on disable`, `on destroy`, `on reload(old)` and `on quit`";
                    let message = match name {
                        "update" | "frame" | "process" | "late_update" => {
                            format!("There is no `on {name}`. Write `on fixed_tick(dt)`, or `on tick(dt)` for what comes after the physics")
                        }
                        "fixed_update" | "physics_process" | "step" => {
                            format!("There is no `on {name}`. Write `on fixed_tick(dt)`")
                        }
                        "start" | "awake" | "init" | "spawn" => format!("There is no `on {name}`. Write `on ready`"),
                        "changed" | "changes" | "change" if self.kind() == K::Word => {
                            format!("There is no `on {name}`. Write `on change {}(old)`", self.word())
                        }
                        "hit" | "contact" | "finished" | "pressed" | "changed" => {
                            format!("The engine calls that as a function. Write `func on_{name}(…)`")
                        }
                        "collision" | "collide" | "trigger" => {
                            "The engine calls that as a function. Write `func on_contact(contact)`".into()
                        }
                        _ => format!("There is no `on {name}`, only {hooks}"),
                    };
                    self.error("P004", message);
                    // Without a body right behind it nobody knows what the rest is.
                    if !matches!(self.word(), "(" | "{") {
                        self.end(m, N::Error);
                        continue;
                    }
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
                if known && actual != expected {
                    let name = name.and_then(|span| span.text(self.src)).unwrap_or("…");
                    let takes = ["nothing", "one value, as in `on tick(dt)`"][expected];
                    self.error("P004", format!("`on {name}` takes {takes}"));
                }
                self.no_rules(OF_ENGINE);
                self.in_function(|p| p.block(false, true));
                self.finish(m, N::Function, name, Some(op));
            } else if matches!(self.word(), "async" | "thread") && self.look(1) == "func" {
                let start = self.bump();
                self.bump();
                self.function(m, true, N::Function, Some(start));
                if shape && self.at(",") {
                    self.no_separator("A function has no comma behind it, only a field has one");
                }
            } else if self.at("func") {
                let hook = match (self.look(1), self.look(3)) {
                    ("ready", ")") => "ready",
                    ("tick", "dt") => "tick(dt)",
                    ("fixed_tick", "dt") => "fixed_tick(dt)",
                    _ => "",
                };
                if behaviour && !hook.is_empty() {
                    self.old_word(Some("on"), &format!("The engine calls `on {hook}`. Write 'on' in place of 'func'"));
                }
                self.bump();
                self.function(m, true, N::Function, None);
                if shape && self.at(",") {
                    self.no_separator("A function has no comma behind it, only a field has one");
                }
            } else if !shape && matches!(self.word(), "let" | "var" | "const") {
                self.binding(m);
            } else if !shape && self.eat("event") {
                let name = self.ident();
                self.params();
                self.semi();
                self.named(m, N::Event, name);
            } else if !shape && self.begins_alias() {
                self.alias(m, false);
            } else if !shape && (self.async_from_habit(m, true) || self.from_habit(m, true)) {
            } else if self.kind() == K::Word {
                let name = self.ident();
                let typed = !self.at("=>") && self.eat(":");
                if typed {
                    self.ty();
                    self.limits();
                }
                if self.at("=>") {
                    self.computed(m, name, shape);
                    self.own(m, is_static);
                    self.progress(pos);
                    continue;
                }
                if typed {
                    if self.eat("=") {
                        self.expr();
                    }
                } else if shape {
                    self.require(":");
                    self.ty();
                    if self.eat("=") {
                        self.expr();
                    }
                } else {
                    self.error("P004", "Expected a function or a field");
                    self.end(m, N::Error);
                    continue;
                }
                self.named(m, N::Field, name);
                if shape {
                    self.entry_end();
                } else {
                    self.semi();
                }
            } else {
                self.error("P004", "This is no member. There are 'var', 'let', 'func' and 'event'");
                self.bump();
                self.end(m, N::Error);
            }
            self.own(m, is_static);
            self.progress(pos);
        }
        self.close("}", open);
    }
    /// `on change health(old) { … }`, a function without a name of its own, see [`Ast::on_change`](crate::Ast::on_change).
    fn on_change(&mut self, m: Mark, shape: bool) {
        if shape {
            self.error("P004", "Only a class and a behaviour can have `on change`. What is in here never does anything on its own");
        }
        let on = self.bump();
        let of = self.mark();
        self.bump();
        let mut name = "health".to_owned();
        if self.at("this") && self.look(1) == "." {
            self.error("P004", "The variable stands there without `this.`, as in `on change health(old)`");
            self.bump();
            self.bump();
        }
        if self.kind() == K::Word {
            name = self.word().to_owned();
            let m = self.mark();
            let name = self.ident();
            self.named(m, N::Name, name);
        } else {
            self.error("P003", "The variable stands behind `on change`, as in `on change health(old) { … }`");
        }
        self.end(of, N::Reference);
        if self.at("(") {
            let (open, known) = (self.span(), self.errors.len());
            self.params();
            let taken = self.pending[m.children..].iter().filter(|&&id| self.nodes.list[id as usize].kind == N::Parameter).count();
            if taken > 1 {
                // What is wrong with the others, such as the name `new`, goes with them.
                self.errors.truncate(known);
                let message = format!("`on change` takes one value, the one from before, as in `on change {name}(old)`");
                self.errors.push(Diagnostic::new("P004", open, message));
            }
        }
        self.no_rules(OF_ENGINE);
        self.in_function(|p| p.block(false, true));
        self.finish(m, N::Function, None, Some(on));
    }
    /// `once func` and `once async func`. The word stays in the head of the function, see [`Ast::is_once`](crate::Ast::is_once).
    fn once_in_front(&mut self) {
        if !self.at("once") {
            return;
        }
        match (self.look(1), self.look(2)) {
            ("func", _) | ("async", "func") => {
                self.bump();
            }
            ("thread", "func") => {
                self.error("P004", "Every call of a `thread func` is work of its own. Write a `once async func` that waits for it");
                self.bump();
            }
            ("on", _) if self.token(2).kind == K::Word => {
                self.error("P004", "The engine calls this each time. Write `once` in front of a condition in it, as in `once this.is_near { … }`");
                self.bump();
            }
            (word @ ("open" | "override" | "abstract" | "static"), _) if self.token(2).kind == K::Word => {
                let message = format!("`once` stands behind it, as in `{word} once func`");
                self.error("P004", message);
                self.bump();
            }
            _ => {}
        }
    }
    /// Goes on with the next member behind one with a mistake, so that what is left of that one is no member of its own and
    /// no brace of it ends the class. A mistake in the body of a function doesn't get here, as the next member stands behind it.
    fn skip_to_member(&mut self) {
        let mut open = 0u32;
        while !self.eof() && (open > 0 || !self.at("}") && !self.begins_member()) {
            match self.word() {
                "{" => open += 1,
                "}" => open -= 1,
                _ => {}
            }
            self.bump();
        }
    }
    /// Whether a member begins here, as far as its first words say.
    fn begins_member(&self) -> bool {
        let is_word = self.token(1).kind == K::Word;
        match self.word() {
            "func" | "event" | "open" | "override" | "abstract" | "static" | "@" | "..." => true,
            "on" | "var" | "let" | "const" => is_word,
            "invariant" => self.begins_line() && self.begins_invariant(),
            "async" | "thread" => self.look(1) == "func",
            "once" => matches!(self.look(1), "func" | "async"),
            "expects" => self.look(1) == "{",
            "private" | "internal" | "public" => is_word || self.look(1) == ":",
            // Elsewhere in a line it can be the rest of a type or a value.
            _ if self.kind() == K::Word => {
                let is_first = self.src[..self.last].ends_with([';', ',', '{', '}'])
                    || self.begins_line();
                matches!(self.look(1), ":" | "=>") && is_first
            }
            _ => false,
        }
    }
    /// Puts the member that was just read into a node of its own, if it belongs to the class itself.
    fn own(&mut self, m: Mark, is_static: bool) {
        if is_static && self.pending.len() > m.children {
            self.end(m, N::Static);
        }
    }
}
