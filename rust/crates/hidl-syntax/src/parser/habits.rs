//! Forms of C, C#, Java and JavaScript that people write from habit. Each gets
//! one message that shows how HIDL writes it. The parser then goes on as if that
//! had been written, so that nothing else is said about it.
use super::*;

impl Parser<'_> {
    /// Whether the word `at` tokens from here is a type in one of those languages.
    fn type_before(&self, at: usize) -> bool {
        let known = matches!(
            self.look(at),
            "int"
                | "float"
                | "double"
                | "f32"
                | "bool"
                | "boolean"
                | "text"
                | "string"
                | "String"
                | "char"
                | "void"
                | "long"
                | "byte"
                | "auto"
        );
        known && self.token(at + 1).kind == K::Word
    }
    /// `void main() { }`, `int x = 1;` and `function f() { }`.
    pub(super) fn from_habit(&mut self, m: Mark, method: bool) -> bool {
        let word = self.word();
        if matches!(word, "function" | "fn" | "def" | "fun")
            && self.token(1).kind == K::Word
            && matches!(self.look(2), "(" | "<")
        {
            self.old_word(Some("func"), "A function starts with 'func'");
            self.bump();
            self.function(m, method, N::Function, None);
            return true;
        }
        if !self.type_before(0) {
            return false;
        }
        let name = self.look(1);
        match self.look(2) {
            "(" => {
                let result = match word {
                    "void" => String::new(),
                    _ => format!(": {}", own_name(word)),
                };
                let form = format!("Write 'func {name}(…){result}'. A type stands behind the name");
                self.old_word(None, &form);
                self.bump();
                self.function(m, method, N::Function, None);
            }
            "=" | ";" => {
                self.old_word(
                    None,
                    &format!("Write 'let {name} = …', or 'var {name} = …' for one that changes"),
                );
                self.binding(m);
            }
            _ => return false,
        }
        true
    }
    /// Declarations that the language once was to have. Each gets one message and is left out.
    pub(super) fn dropped(&mut self, m: Mark) -> bool {
        let why = match (self.word(), self.look(1), self.token(1).kind) {
            ("macro" | "generator", _, K::Word) => "HIDL has no macros. Write a function",
            ("migrate", _, K::Decimal) => {
                "HIDL has no 'migrate'. Give a new field a value, as in `price: int = 1`, and old data has it too"
            }
            ("partial", "panel", _) => {
                "A layout has no script of its own. It shows what the fields of a behaviour hold"
            }
            ("comptime", "{" | "if", _) => {
                "Write `@if(target.os == \"windows\")` in front of what is only there for one system"
            }
            ("version", _, K::Decimal) => {
                "A file has no version. The one of the project stands in 'project.hor'"
            }
            _ => return false,
        };
        self.error("P004", why);
        // Up to its body and through it. A version has none.
        let version = self.at("version");
        let mut depth = 0usize;
        while !self.eof() && (depth > 0 || !matches!(self.word(), ";" | "}")) {
            match self.word() {
                "{" => depth += 1,
                "}" => depth -= 1,
                _ => {}
            }
            let end = depth == 0 && self.at("}") || version && self.kind() == K::Decimal;
            self.bump();
            if end {
                break;
            }
        }
        self.eat(";");
        self.end(m, N::Error);
        true
    }
    /// `comptime`, which says nothing about what follows it.
    pub(super) fn once(&mut self) {
        self.old_word(
            Some(""),
            "HIDL has no 'comptime'. A `const` is worked out once, before the rest runs",
        );
        self.bump();
    }
    /// A text in backticks, as in JavaScript, up to the end of its line.
    pub(super) fn backticks(&mut self, m: Mark) {
        self.old_word(
            None,
            "A text stands in double quotes, and with values in it in $\"{name}\"",
        );
        self.bump();
        while !self.eof() && !self.src[self.last..self.span().start].contains('\n') {
            let end = self.at("`");
            self.bump();
            if end {
                break;
            }
        }
        self.end(m, N::Error);
    }
    /// The type in `int a` as a parameter. Said once in a list.
    pub(super) fn parameter_from_habit(&mut self) {
        if self.type_before(0) {
            if !self.errors.last().is_some_and(|d| d.code == "P007") {
                let form = format!("Write '{}: {}'", self.look(1), own_name(self.word()));
                self.old_word(None, &form);
            }
            self.bump();
        }
    }
    /// The `->` in front of the type of a result.
    pub(super) fn arrow_from_habit(&mut self) -> bool {
        let arrow = self.at("->");
        if arrow {
            self.old_word(Some(":"), "The type of the result stands behind ':'");
            self.bump();
        }
        arrow
    }
    /// `and` and `or` between two conditions. The parser reads them as `&&` and `||`.
    pub(super) fn logic_from_habit(&self) -> Option<&'static str> {
        let own = match self.word() {
            "and" => "&&",
            "or" => "||",
            _ => return None,
        };
        let next = self.token(1).kind;
        if next == K::Punctuation && !matches!(self.look(1), "(" | "!" | "-" | "[")
            || next == K::Eof
        {
            return None;
        }
        Some(own)
    }
    /// `a ** b` and `a ^ b`, behind the `a`.
    pub(super) fn power_from_habit(&mut self) -> bool {
        let stars =
            self.at("*") && self.look(1) == "*" && self.span().end == self.token(1).span().start;
        let power = stars || self.at("^");
        if power {
            let sign = Span::new(self.span().start, self.token(usize::from(stars)).span().end);
            self.old(sign, None, "A power is written 'math.pow(2.0, 3.0)'");
            self.bump();
            if stars {
                self.bump();
            }
        }
        power
    }
    /// `await 2 s`.
    pub(super) fn unit_from_habit(&mut self) {
        let before = self.tokens[self.pos - 1];
        let number = matches!(before.kind, K::Decimal | K::Real);
        let word = self.word();
        let unit = match word {
            "ms" | "s" | "fr" => word,
            "sec" | "second" | "seconds" => "s",
            "frame" | "frames" => "fr",
            _ => return,
        };
        if number {
            let form = format!(
                "A unit stands at its number. Write '{}{unit}'",
                before.span().text(self.src).unwrap_or_default()
            );
            self.old_word(None, &form);
            self.bump();
        }
    }
    /// `not ready`, `new Purse()`, in front of a value.
    pub(super) fn front_from_habit(&mut self) {
        if self.at("not") {
            self.old_word(Some("!"), "'not' is written '!', as in '!ready'");
        } else {
            let form = format!("There is no 'new'. Write '{}(…)'", self.look(1));
            self.old_word(Some(""), &form);
        }
        self.bump();
    }
    /// Statements that other languages have.
    pub(super) fn statement_from_habit(&mut self, m: Mark) -> bool {
        let next = self.look(1);
        if next == ":" && self.kind() == K::Word && self.token(2).kind == K::Word {
            let word = self.word();
            let form = format!("Write 'let {word}: …', or 'var {word}: …' for one that changes");
            self.old_word(None, &form);
            self.named_value(m, N::Var);
            return true;
        }
        let (form, blocks) = match self.word() {
            "elif" | "elseif" | "elsif" if next != "=" && next != "." => ("Write 'else if'", 1),
            "do" if next == "{" => (
                "There is no 'do'. Write 'while true { … if done { break; } }'",
                1,
            ),
            "try" if next == "{" => (
                "'try' takes another value if something fails, as in 'let n = try core.text.int(word) else 0;'",
                1,
            ),
            "catch" | "finally" if matches!(next, "{" | "(") => ("", 1),
            "throw" | "raise" if self.token(1).kind != K::Punctuation => (
                "There is no 'throw'. A function that may have no result gives 'null', and its type has a '?'",
                0,
            ),
            _ => return false,
        };
        if !form.is_empty() {
            self.old_word(None, form);
        }
        // What stands in the way up to its block, and through that.
        self.bump();
        while !self.eof() && !matches!(self.word(), ";" | "{" | "}") {
            self.bump();
        }
        if blocks == 0 {
            self.eat(";");
        } else if self.at("{") {
            self.block(false, true);
            if self.at("while") && self.src[m.start..].starts_with("do") {
                while !self.eof() && !matches!(self.word(), ";" | "}") {
                    self.bump();
                }
                self.eat(";");
            }
        }
        self.end(m, N::Error);
        true
    }
    /// `x++` and `x--`, behind the `x`.
    pub(super) fn step_from_habit(&mut self) -> bool {
        let sign = self.word();
        let step = matches!(sign, "+" | "-")
            && self.look(1) == sign
            && self.span().end == self.token(1).span().start
            && matches!(self.look(2), ";" | ")" | "}" | ",");
        if step {
            let span = Span::new(self.span().start, self.token(1).span().end);
            self.old(
                span,
                None,
                format!("Write '{sign}= 1' in place of '{sign}{sign}'"),
            );
            self.bump();
            self.bump();
        }
        step
    }
    /// The `(int i = 0; i < 3; i++)` behind `for`.
    pub(super) fn count_from_habit(&mut self) -> bool {
        let Some(end) = self.closing(self.pos).filter(|_| self.at("(")) else {
            return false;
        };
        let inside = end - self.pos;
        let Some(first) = (1..inside).find(|&i| self.look(i) == ";") else {
            return false;
        };
        let equals = (1..first).find(|&i| self.look(i) == "=");
        let name = equals.map_or("i", |i| self.look(i - 1));
        let form = format!("Write 'for {name} in 0..10 {{ }}'. The last number is not in it");
        self.old(
            Span::new(self.span().start, self.token(inside).span().end),
            None,
            form,
        );
        for _ in 1..equals.unwrap_or(1) {
            self.bump();
        }
        // The name alone, so that the body knows it.
        let m = self.mark();
        let name = self.span();
        self.bump();
        self.named(m, N::Pattern, Some(name));
        let m = self.mark();
        while self.pos < end {
            self.bump();
        }
        self.bump();
        self.end(m, N::Error);
        true
    }
}
/// What HIDL calls a type of another language.
fn own_name(word: &str) -> &str {
    match word {
        "double" => "float",
        "boolean" => "bool",
        "string" | "String" | "char" => "text",
        "long" | "byte" => "int",
        word => word,
    }
}
