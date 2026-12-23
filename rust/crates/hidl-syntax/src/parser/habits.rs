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
