//! Forms of C, C#, Java and JavaScript that people write from habit. Each gets
//! one message that shows how HIDL writes it. The parser then goes on as if that
//! had been written, so that nothing else is said about it.
use super::*;
use crate::layouts::nearest;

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
    /// Two words in a row on one line. While something is typed, the next line isn't meant.
    fn is_word_beside(&self) -> bool {
        let (first, second) = (self.token(0), self.token(1));
        first.kind == K::Word && second.kind == K::Word && !self.src[first.span().end..second.span().start].contains('\n')
    }
    /// `Star first = stars[0];`, `Star first;` and `Star pick(int at) { }`, with a type of the project.
    fn own_type_before(&self) -> bool {
        let is_name = self.is_word_beside() && !matches!(self.look(1), "is" | "as" | "in" | "with" | "when" | "for" | "else");
        let ends = match self.look(2) {
            "(" => self.closing(self.pos + 2).is_some_and(|end| self.look(end + 1 - self.pos) == "{"),
            behind => matches!(behind, "=" | ";"),
        };
        self.word().starts_with(char::is_uppercase) && is_name && ends
    }
    /// `grow(by: int) { }`. Between members nothing else has a name in front of brackets. At the top of a file a call looks
    /// like it, so there a block has to follow, and in the brackets stand names with types or nothing.
    fn is_function_without_word(&self, method: bool) -> bool {
        if self.kind() != K::Word || self.look(1) != "(" || matches!(self.word(), "func" | "on" | "event") {
            return false;
        }
        let Some(end) = self.closing(self.pos + 1).map(|end| end - self.pos) else {
            return false;
        };
        if method {
            return true;
        }
        let is_typed = end == 2 || self.token(2).kind == K::Word && self.look(3) == ":" && self.token(4).kind == K::Word;
        let is_small = self.word().starts_with(char::is_lowercase) && !is_reserved(self.word());
        self.functions == 0 && !self.layout && is_small && is_typed && matches!(self.look(end + 1), "{" | ":")
    }
    /// What a declaration starts with, also where it is misspelt or the word of another language, `clas Star { }` and
    /// `trait Named { }`. It is said here, and what follows is read as if the right word stood there.
    pub(super) fn declaring_word(&mut self) -> Option<&'static str> {
        const OWN: [&str; 8] = ["class", "struct", "behaviour", "component", "interface", "extend", "enum", "union"];
        let word = self.word();
        if !self.is_word_beside() || is_reserved(word) || OWN.contains(&word) || !matches!(self.look(2), "{" | "(" | "<" | ":" | "for") {
            return None;
        }
        let other = match word {
            "trait" | "protocol" => Some("interface"),
            "impl" | "extension" => Some("extend"),
            "record" => Some("struct"),
            _ => None,
        };
        if let Some(own) = other {
            self.old_word(Some(own), &format!("Use '{own}' instead of '{word}'"));
            return other;
        }
        let near = nearest(word, OWN.into_iter())?;
        self.old_word(Some(near), &format!("Unknown keyword '{word}'. Did you mean '{near}'?"));
        Some(near)
    }
    /// `use Shop.Goods;` at the top of a file.
    pub(super) fn using_from_habit(&mut self) -> bool {
        let is_meant = self.at("use") && self.is_word_beside();
        if is_meant {
            self.old_word(Some("using"), "Use 'using' instead of 'use', for example 'using Shop.Goods;'");
        }
        is_meant
    }
    /// `from shop import Goods;`, as Python has it.
    pub(super) fn import_from_habit(&mut self) -> bool {
        if !self.at("from") || !self.is_word_beside() || !(2..12).any(|at| self.look(at) == "import") {
            return false;
        }
        self.old_word(None, "Use 'using Shop.Goods;' to import everything, or 'using Shop.{ Goods };' for a single name");
        let m = self.mark();
        self.bump();
        while !self.eof() && !self.at(";") && !self.src[self.last..self.span().start].contains('\n') {
            self.bump();
        }
        self.eat(";");
        self.end(m, N::Error);
        true
    }
    /// `if let first = pick() { }`, as Rust and Swift have it. The body knows the name.
    pub(super) fn named_in_condition(&mut self, brackets: bool) -> bool {
        if !matches!(self.word(), "let" | "var" | "const") || self.token(1).kind != K::Word {
            return false;
        }
        let m = self.mark();
        // `if let Some(first) = …`.
        let held = self.look(2) == "(" && self.look(4) == ")" && self.look(5) == "=";
        let name = if held { 3 } else { 1 };
        let word = self.look(name);
        let form = format!("Declarations aren't allowed in a condition. Write 'let {word} = …;' before it, then 'if {word} != null {{ }}'");
        self.old(Span::new(self.span().start, self.token(name).span().end), None, form);
        for _ in 0..name {
            self.bump();
        }
        let name = self.bump();
        while !self.eof() && !matches!(self.word(), "=" | "{" | ")") || held && self.at(")") {
            self.bump();
        }
        if self.eat("=") {
            if brackets { self.expr() } else { self.before_body() }
        }
        self.named(m, N::Let, Some(name));
        true
    }
    /// `int[]` for a list. The type begins at `start`.
    pub(super) fn list_from_habit(&mut self, start: usize) {
        while self.at("[") && self.look(1) == "]" {
            let form = format!("Use 'list<{}>' for a list", &self.src[start..self.last]);
            let span = Span::new(start, self.token(1).span().end);
            self.old(span, None, form);
            self.bump();
            self.bump();
        }
    }
    /// `a if b else c`, as Python has it.
    pub(super) fn choice_from_habit(&mut self) {
        if !self.at("if") || self.src[self.last..self.span().start].contains(['\n', '\r']) {
            return;
        }
        let rest = &self.src[self.span().start..];
        if !rest.lines().next().is_some_and(|line| line.contains(" else ") && !line.contains('{')) {
            return;
        }
        self.old_word(None, "Use 'condition ? a : b' for a conditional value");
        while !self.boundary() {
            self.bump();
        }
    }
    /// `void main() { }`, `int x = 1;` and `function f() { }`.
    pub(super) fn declared_by_habit(&mut self, m: Mark, method: bool) -> bool {
        let word = self.word();
        if matches!(word, "function" | "fn" | "def" | "fun")
            && self.token(1).kind == K::Word
            && matches!(self.look(2), "(" | "<")
        {
            self.old_word(Some("func"), "Functions start with 'func'");
            self.bump();
            self.function(m, method, N::Function, None);
            return true;
        }
        if self.is_word_beside() && matches!(self.look(2), "(" | "<") && word != "func" && nearest(word, ["func"].into_iter()).is_some() {
            self.old_word(Some("func"), &format!("Unknown keyword '{word}'. Did you mean 'func'?"));
            self.bump();
            self.function(m, method, N::Function, None);
            return true;
        }
        if self.is_function_without_word(method) {
            let start = self.span().start;
            if method && (matches!(word, "constructor" | "init" | "__init__") || word.starts_with(char::is_uppercase)) {
                self.old_word(None, "Constructors aren't supported. Constructor parameters come after the class name, for example 'class Coin(worth: int) { }'");
            } else {
                self.old(Span::new(start, start), Some("func "), "Functions start with 'func'");
            }
            self.function(m, method, N::Function, None);
            return true;
        }
        if !self.type_before(0) && !self.own_type_before() {
            return false;
        }
        let name = self.look(1);
        match self.look(2) {
            "(" => {
                let result = match word {
                    "void" => String::new(),
                    _ => format!(": {}", own_name(word)),
                };
                let form = format!("Use 'func {name}(…){result}'. Types come after the name");
                self.old_word(None, &form);
                self.bump();
                self.function(m, method, N::Function, None);
            }
            "=" | ";" => {
                self.old_word(
                    None,
                    &format!("Use 'let {name} = …', or 'var {name} = …' if it changes"),
                );
                self.binding(m);
            }
            _ => return false,
        }
        true
    }
    /// `async function f() { }`, `async fn f() { }` and `async void F() { }`.
    pub(super) fn async_from_habit(&mut self, m: Mark, method: bool) -> bool {
        if !self.at("async") || !matches!(self.look(1), "function" | "fn" | "void") || self.token(2).kind != K::Word {
            return false;
        }
        let both = Span::new(self.span().start, self.token(1).span().end);
        self.old(both, Some("async func"), "Asynchronous functions start with 'async func'");
        let start = self.bump();
        self.bump();
        self.function(m, method, N::Function, Some(start));
        true
    }
    /// `(x: int): int => …`. In `a ? (x) : y => …` no name in the brackets has a type.
    pub(super) fn is_lambda_from_habit(&self) -> bool {
        let Some(end) = self.closing(self.pos).map(|end| end - self.pos) else {
            return false;
        };
        let typed = self.token(1).kind == K::Word && self.look(2) == ":";
        self.look(end + 1) == ":" && (end == 1 || typed) && self.arrow_after(end + 2).is_some()
    }
    /// How far away the `=>` behind the type is that begins `at` tokens from here.
    fn arrow_after(&self, at: usize) -> Option<usize> {
        let of_type = |i: &usize| {
            let token = self.token(*i).kind;
            // With the range that might stand behind it.
            matches!(token, K::Word | K::Decimal | K::Real | K::Measure)
                || matches!(self.look(*i), "<" | ">" | "," | "." | "?" | "(" | ")" | ":" | ".." | "-")
        };
        let end = (at..at + 24).find(|i| !of_type(i))?;
        (end > at && self.look(end) == "=>").then_some(end)
    }
    /// `"search" => this.query = value`. What only changes something gives no value, so it stands in braces.
    pub(super) fn assignment_from_habit(&mut self, start: usize) {
        if !matches!(self.word(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
            return;
        }
        self.bump();
        self.expr();
        let span = Span::new(start, self.last);
        let text = span.text(self.src).unwrap_or("this.count = 1");
        self.old(span, None, format!("An assignment has no value. Write a block: '=> {{ {text}; }}'"));
    }
    pub(super) fn result_type_from_habit(&mut self) {
        let Some(end) = self.arrow_after(1).filter(|_| self.at(":")) else {
            return;
        };
        let span = Span { start: self.span().start, end: self.token(end - 1).span().end };
        self.old(span, Some(""), "The return type of a lambda is inferred. Use '(x: int) => …'");
        for _ in 0..end {
            self.bump();
        }
    }
    /// `func(x: int) { … }` and `function(x) { … }` where a value stands.
    pub(super) fn is_function_from_habit(&self, stop_body: bool) -> bool {
        let behind = || self.closing(self.pos + 1).map(|end| self.look(end + 1 - self.pos));
        self.look(1) == "(" && (self.at("func") || !stop_body && matches!(behind(), Some("{" | "=>")))
    }
    pub(super) fn function_from_habit(&mut self) {
        let form = "Use '(x: int) => …' for a lambda, or '(x: int) => { … }' with a block";
        self.old_word(None, form);
        self.bump();
        self.params();
        while !matches!(self.word(), "=>" | "{") && !self.boundary() {
            self.bump();
        }
        self.eat("=>");
        self.in_function(|p| p.result());
    }
    /// `x -> x * 2` and `(x) -> x * 2`. The arrow of a type isn't there either.
    pub(super) fn arrow_of_lambda(&mut self) {
        if self.at("->") {
            self.old_word(Some("=>"), "Use '=>' for lambdas, for example 'x => x * 2'");
            self.bump();
        } else {
            self.require("=>");
        }
    }
    /// `|x| x * 2` and `|x: int, y: int| x + y`.
    pub(super) fn bars_from_habit(&mut self) {
        self.old_word(None, "Use 'x => x * 2' for a lambda, or '(x, y) => x + y' for several parameters");
        self.bump();
        loop {
            let m = self.mark();
            let name = self.declaration_name();
            if self.eat(":") {
                self.ty();
            }
            self.named(m, N::Parameter, name);
            if !self.eat(",") {
                break;
            }
        }
        self.require("|");
        self.in_function(|p| p.result());
    }
    /// `x ?? return` and `_ => throw "…"`, where a value stands.
    pub(super) fn statement_in_value(&mut self, word: &str) {
        let line = if word == "throw" { "throw \"There is no price\"" } else { word };
        let before = &self.src[..self.last];
        let form = if before.ends_with("??") {
            format!("'{word}' is a statement, not an expression. Check on the line before, for example 'if price == null {{ {line}; }}'")
        } else {
            format!("'{word}' is a statement and requires braces here: '{{ {line}; }}'")
        };
        self.error("P003", form);
        self.bump();
    }
    /// `case calm:` and `default:` in front of an arm.
    /// Whether the arrow behind it has been told of as well.
    pub(super) fn case_from_habit(&mut self) -> bool {
        if self.at("case") && !matches!(self.look(1), "=>" | "," | "(" | "." | "when") {
            self.old_word(
                Some(""),
                "Omit 'case', for example 'calm => 1,'",
            );
            self.bump();
        } else if self.at("default") && self.look(1) == ":" {
            let span = Span { start: self.span().start, end: self.token(1).span().end };
            self.old(span, Some("_ =>"), "Use '_ => …' for the default case");
            return true;
        }
        false
    }
    /// `"+" | "-" =>` and `calm or angry =>`.
    pub(super) fn or_from_habit(&mut self) -> bool {
        let or = matches!(self.word(), "|" | "||" | "or");
        if or {
            self.old_word(
                Some(","),
                "Separate several values of an arm with ',', for example 'calm, happy => 1,'",
            );
            self.bump();
        }
        or
    }
    /// `n if n > 3 =>`.
    pub(super) fn guard_from_habit(&mut self) -> bool {
        if matches!(self.word(), ".." | "..." | "to") {
            self.old_word(
                None,
                "Use 'when' to match a range, for example '_ when n in 0..10 => 1,'",
            );
            while !self.boundary() && !self.at("=>") {
                self.bump();
            }
            return false;
        }
        let guard = self.at("if");
        if guard {
            self.old_word(Some("when"), "The condition of an arm comes after 'when'");
            self.bump();
        }
        guard
    }
    /// `key => this.keys += 1,`, where the arm `began` with what is set.
    pub(super) fn setting_from_habit(&mut self, began: Mark) {
        if matches!(self.word(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
            self.error("P003", "An arm with an assignment requires braces: 'key => { keys += 1; },'");
            self.bump();
            self.expr();
            self.end(began, N::Error);
        }
    }
    /// The `:` or `->` in place of the arrow of an arm.
    pub(super) fn arrow_of_arm_from_habit(&mut self) -> bool {
        let other = matches!(self.word(), ":" | "->");
        if other {
            self.old_word(
                Some("=>"),
                "Expected '=>' between the pattern and the result",
            );
            self.bump();
        }
        other
    }
    /// `0..=9`, behind the dots.
    pub(super) fn last_from_habit(&mut self) {
        if self.at("=") && self.span().start == self.last {
            let sign = Span::new(self.last - "..".len(), self.span().end);
            self.old(sign, Some(" to "), "Use 'to' for an inclusive range, for example '0 to 9'");
            self.bump();
        }
    }
    /// `0..9 step 2` in a `for`.
    pub(super) fn stride_from_habit(&mut self) {
        if matches!(self.word(), "step" | "by") && self.look(1) != "{" {
            self.old_word(None, "Ranges have no step. Compute the value in the loop, for example 'for i in 0..5 { let n = i * 2; }'");
            let m = self.mark();
            while !self.boundary() && !self.at("{") {
                self.bump();
            }
            self.pending.truncate(m.children);
        }
    }
    /// `Stack<int>()`, at the `<`.
    pub(super) fn parts_from_habit(&mut self) {
        let start = self.span().start;
        let mut depth = 0usize;
        loop {
            match self.word() {
                "<" => depth += 1,
                ">" => depth -= 1,
                _ => {}
            }
            self.bump();
            if depth == 0 {
                break;
            }
        }
        let form = "Type arguments belong to the declaration, for example 'let all: Stack<int> = Stack();'. Otherwise they are inferred";
        self.old(Span::new(start, self.last), Some(""), form);
    }
    /// `pair.0`, at the dot. Leaves the number as the place in it.
    pub(super) fn place_from_habit(&mut self) -> bool {
        let number = self.token(1);
        if number.kind != K::Decimal {
            return false;
        }
        let start = self.bump().start;
        let place = number.span().text(self.src).unwrap_or_default();
        self.old(
            Span::new(start, number.span().end),
            None,
            format!("Use '[{place}]' to access a tuple element"),
        );
        let m = self.mark();
        self.bump();
        self.end(m, N::Literal);
        true
    }
    /// `came[at]!`, which says that it isn't `null`.
    pub(super) fn sure_from_habit(&mut self) -> bool {
        let sure = self.at("!")
            && self.span().start == self.last
            && (matches!(self.look(1), ";" | "," | ")" | "]" | "}" | "." | "[")
                || self.token(1).kind == K::HoleEnd);
        if sure {
            self.old_word(None, "Check for 'null' first, 'if x != null { … }', or use a fallback, 'x ?? 0'");
            self.bump();
        }
        sure
    }
    /// `a & b`, `a | b`, `a << 3`, `a >> 3`, behind the `a`.
    pub(super) fn bits_from_habit(&mut self, stop_bar: bool) -> bool {
        let sign = self.word();
        let twice = matches!(sign, "<" | ">")
            && self.look(1) == sign
            && self.span().end == self.token(1).span().start;
        if !(twice || sign == "&" || sign == "|" && !stop_bar) {
            return false;
        }
        let form = match sign {
            "&" => "Use '&&' to combine conditions. Bitwise operators aren't supported",
            "|" => "Use '||' to combine conditions. Bitwise operators aren't supported",
            "<" => "Bitwise operators aren't supported. Use 'n * 8' instead of 'n << 3'",
            _ => "Bitwise operators aren't supported. Use 'n / 8' instead of 'n >> 3' if n isn't negative",
        };
        let end = self.token(usize::from(twice)).span().end;
        self.old(Span::new(self.span().start, end), None, form);
        self.bump();
        if twice {
            self.bump();
        }
        true
    }
    /// `{total:F2}` and `{name,8}` in a text, behind the value.
    pub(super) fn format_from_habit(&mut self) {
        let form = match self.word() {
            ":" => "Use '{core.text.to_fixed(total, 2)}' for decimal places",
            "," => {
                "Use '{core.text.pad_end(name, 8)}' to pad text, or 'pad_start' to pad at the start"
            }
            _ => return,
        };
        let start = self.span().start;
        while !self.eof()
            && !matches!(self.kind(), K::HoleEnd | K::InterpolationEnd)
            && !self.at(";")
        {
            self.bump();
        }
        self.old(Span::new(start, self.last), None, form);
    }
    /// Declarations that the language once was to have. Each gets one message and is left out.
    pub(super) fn dropped(&mut self, m: Mark) -> bool {
        let why = match (self.word(), self.look(1), self.token(1).kind) {
            ("macro" | "generator", _, K::Word) => "Macros aren't supported. Use a function",
            ("migrate", _, K::Decimal) => {
                "'migrate' isn't supported. Give new fields a default value, for example `price: int = 1`, which is also used for old data"
            }
            ("partial", "panel", _) => {
                "Scripts aren't supported in layouts. A layout displays the fields of a behaviour"
            }
            ("comptime", "{" | "if", _) => {
                "Use `@if(target.os == \"windows\")` for platform-specific code"
            }
            ("version", _, K::Decimal) => {
                "Files have no version. Set the project version in 'project.hor'"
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
            "'comptime' isn't supported. Use a `const`, which is evaluated once before the program runs",
        );
        self.bump();
    }
    /// A text in backticks, as in JavaScript, up to the end of its line.
    pub(super) fn backticks(&mut self, m: Mark) {
        self.old_word(
            None,
            "Texts require double quotes, with inserted values $\"{name}\"",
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
                let form = format!("Use '{}: {}'", self.look(1), own_name(self.word()));
                self.old_word(None, &form);
            }
            self.bump();
        }
    }
    /// The `->` in front of the type of a result.
    pub(super) fn arrow_from_habit(&mut self) -> bool {
        let arrow = self.at("->");
        if arrow {
            self.old_word(Some(":"), "The return type comes after ':'");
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
            self.old(sign, None, "Use 'math.pow(2.0, 3.0)' for powers");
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
                "No space between a number and its unit: '{}{unit}'",
                before.span().text(self.src).unwrap_or_default()
            );
            self.old_word(None, &form);
            self.bump();
        }
    }
    /// `not ready`, `new Purse()`, in front of a value.
    pub(super) fn front_from_habit(&mut self) {
        if self.at("not") {
            self.old_word(Some("!"), "Use '!' instead of 'not', for example '!ready'");
        } else {
            let form = format!("Omit 'new'. Use '{0}(…)', or '{0} {{ … }}' for a struct", self.look(1));
            self.old_word(Some(""), &form);
        }
        self.bump();
    }
    /// Statements that other languages have.
    pub(super) fn statement_from_habit(&mut self, m: Mark) -> bool {
        let next = self.look(1);
        if next == ":" && self.kind() == K::Word && self.token(2).kind == K::Word {
            let word = self.word();
            let form = format!("Use 'let {word}: …', or 'var {word}: …' if it changes");
            self.old_word(None, &form);
            self.named_value(m, N::Var);
            return true;
        }
        let (form, blocks) = match self.word() {
            "elif" | "elseif" | "elsif" if next != "=" && next != "." => ("Use 'else if'", 1),
            "do" if next == "{" => (
                "'do' isn't supported. Use 'while true { … if done { break; } }'",
                1,
            ),
            "catch" => ("'catch' must follow its 'try', for example 'try load() catch (error) { … }'", 1),
            "finally" if next == "{" => ("'finally' isn't supported. Place the code after the 'try'", 1),
            "raise" if !matches!(self.token(1).kind, K::Punctuation | K::Eof) => {
                ("Use 'throw' instead of 'raise', for example 'throw \"There is no price\";'", 0)
            }
            "yield" if !matches!(self.token(1).kind, K::Punctuation | K::Eof) => {
                ("Use 'await' instead of 'yield', for example 'await 1s;', or 'await 1fr;' for the next tick", 0)
            }
            "wait" | "sleep" | "delay" if self.is_number(1) => ("Use 'await' to wait, for example 'await 2s;'", 0),
            "every" if self.is_block_behind() => {
                ("'every' with a block isn't supported. Use 'while true { await 1s; … }' in an async function", 1)
            }
            word @ ("requires" | "ensures" | "invariant") if (self.token(1).kind == K::Word || next == "!") && !matches!(next, "in" | "is" | "as" | "with") => {
                let form = match word {
                    "invariant" => "`invariant` is only allowed next to the fields of a struct, component, class or behaviour. Use `assert` here",
                    "requires" => "`requires` comes before the body, for example `func take(amount: int) requires amount > 0 { … }`",
                    _ => "`ensures` comes before the body, for example `func count(): int ensures result >= 0 { … }`",
                };
                (form, 0)
            }
            "after" if self.is_block_behind() => {
                ("'after' with a block isn't supported. Use 'await 2s;', followed by the code", 1)
            }
            _ => return false,
        };
        self.old_word(None, form);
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
    fn is_number(&self, at: usize) -> bool {
        matches!(self.token(at).kind, K::Decimal | K::Real | K::Measure)
    }
    /// `every(1s) { … }` and `every 1s { … }`.
    fn is_block_behind(&self) -> bool {
        let end = match self.look(1) {
            "(" => self.closing(self.pos + 1).map(|end| end - self.pos),
            _ => self.is_number(1).then_some(1),
        };
        end.is_some_and(|end| self.look(end + 1) == "{")
    }
    /// `throw new Error("…")` and `throw Error("…")`, behind the `throw`.
    pub(super) fn thrown_from_habit(&mut self) {
        let at = usize::from(self.at("new"));
        let name = self.look(at);
        if self.look(at + 1) == "(" && (name.ends_with("Error") || name.ends_with("Exception")) {
            let span = Span::new(self.span().start, self.token(at).span().end);
            self.old(span, Some(""), "'throw' requires a reason as text, for example 'throw \"There is no price\";'");
            for _ in 0..=at {
                self.bump();
            }
        }
    }
    /// `x ??= y`, where the `??` stands.
    pub(super) fn fallback_from_habit(&mut self) -> bool {
        let is_one = self.word() == "??" && self.look(1) == "=" && self.span().end == self.token(1).span().start;
        if is_one {
            let span = Span::new(self.span().start, self.token(1).span().end);
            self.old(span, None, "Use 'x = x ?? y' instead of 'x ??= y'");
        }
        is_one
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
                format!("Use '{sign}= 1' instead of '{sign}{sign}'"),
            );
            self.bump();
            self.bump();
        }
        step
    }
    /// `foreach (var x in xs)`. A function may have this name too.
    pub(super) fn each_from_habit(&mut self) -> bool {
        let is_loop = self.at("foreach")
            && (self.token(1).kind == K::Word || self.look(1) == "(" && (2..6).any(|at| self.look(at) == "in"));
        if is_loop {
            self.old_word(Some("for"), "Use 'for x in list { }'");
        }
        is_loop
    }
    /// The `var` in `for (var x in xs)` and the `int` in `for (int x in xs)`.
    pub(super) fn declared_from_habit(&mut self) {
        let is_name = |at: usize| self.token(at).kind == K::Word && !matches!(self.look(at), "in" | "of");
        if !(is_name(0) && is_name(1) && matches!(self.look(2), "in" | "of")) {
            return;
        }
        // Whoever wrote `foreach` or `of` gets the form there.
        let is_told = self.look(2) == "of" || self.errors.last().is_some_and(|d| d.insert == Some("for") && d.span.end + 2 >= self.span().start);
        if !is_told {
            self.old_word(Some(""), "Use 'for x in list { }' without a declaration keyword");
        }
        self.bump();
    }
    /// `if n = 3 { }`, where the `=` stands.
    pub(super) fn compares_from_habit(&mut self, iteration: bool) -> bool {
        let is_one = !iteration && self.at("=");
        if is_one {
            self.old_word(Some("=="), "'=' assigns a value. Use '==' to compare, for example 'if n == 3 { }'");
            self.bump();
        }
        is_one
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
        let form = format!("Use 'for {name} in 0..10 {{ }}' to exclude 10, or '1 to 10' to include it");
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
