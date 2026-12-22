use crate::{Diagnostic, Lexed, ParseOptions, ParseResult, Span, Token, TokenKind as K};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Comment,
    Interpolation,
    Hole(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    mode: Mode,
    opener: Span,
}

#[derive(Default)]
struct Line {
    end: usize,
    tokens: Vec<Token>,
    errors: Vec<Diagnostic>,
    stack: Vec<Frame>,
}

struct Scanner<'a> {
    src: &'a str,
    pos: usize,
    line: Line,
}

impl Scanner<'_> {
    fn rest(&self) -> &str {
        &self.src[self.pos..self.line.end]
    }
    fn starts(&self, t: &str) -> bool {
        self.rest().starts_with(t)
    }
    fn peek(&self) -> u8 {
        self.rest().as_bytes().first().copied().unwrap_or(0)
    }
    fn advance(&mut self) {
        if let Some(ch) = self.rest().chars().next() {
            self.pos += ch.len_utf8();
        }
    }
    fn emit(&mut self, kind: K, start: usize) {
        self.line.tokens.push(Token {
            kind,
            span: Span::new(start, self.pos),
        });
    }
    fn error(&mut self, code: &'static str, start: usize, message: &str, opener: Option<Span>) {
        let mut d = Diagnostic::new(code, Span::new(start, self.pos), message);
        d.opener = opener;
        self.line.errors.push(d);
    }
    fn open(&mut self, mode: Mode, start: usize) {
        if self.line.stack.len() >= 65_536 {
            self.error("L003", start, "String nesting limit exceeded", None);
        } else {
            self.line.stack.push(Frame {
                mode,
                opener: Span::new(start, self.pos),
            });
        }
    }
    fn digits(&mut self, hex: bool) -> Option<(usize, &'static str)> {
        let begin = self.pos;
        let mut issue = None;
        let mut digit = false;
        loop {
            let b = self.peek();
            if b.is_ascii_digit() || (hex && b.is_ascii_hexdigit()) {
                digit = true;
            } else if b == b'_' {
                if !digit {
                    issue.get_or_insert((self.pos, "Misplaced numeric separator"));
                }
                digit = false;
            } else {
                break;
            }
            self.pos += 1;
        }
        if self.pos == begin {
            Some((begin, "Missing digits"))
        } else if !digit {
            issue.or(Some((self.pos - 1, "Trailing numeric separator")))
        } else {
            issue
        }
    }
    fn number(&mut self, start: usize) -> K {
        let mut kind = K::Decimal;
        let mut issue;
        if self.starts("0x") {
            self.pos += 2;
            issue = self.digits(true);
            kind = K::Hex;
        } else {
            issue = self.digits(false);
            if self.peek() == b'x' {
                self.pos += 1;
                if self.src.as_bytes()[start] == b'0' {
                    issue = Some((start, "Size width cannot start with zero"));
                }
                issue = issue.or(self.digits(false));
                kind = K::Size;
            } else {
                while self.peek() == b'.'
                    && self
                        .rest()
                        .as_bytes()
                        .get(1)
                        .is_some_and(u8::is_ascii_digit)
                {
                    self.pos += 1;
                    issue = issue.or(self.digits(false));
                    if kind == K::Real {
                        kind = K::Version;
                        break;
                    }
                    kind = K::Real;
                }
                if kind == K::Version && issue.is_none() {
                    let mut component = 0u32;
                    for (i, b) in self.src[start..self.pos].bytes().enumerate() {
                        match b {
                            b'_' => continue,
                            b'.' => component = 0,
                            _ => {
                                let Some(next) = component
                                    .checked_mul(10)
                                    .and_then(|n| n.checked_add(u32::from(b - b'0')))
                                else {
                                    issue = Some((start + i, "Version component exceeds u32"));
                                    break;
                                };
                                component = next;
                            }
                        }
                    }
                } else if kind != K::Version {
                    if matches!(self.peek(), b'e' | b'E') && !self.starts("em") {
                        kind = K::Real;
                        self.pos += 1;
                        if matches!(self.peek(), b'+' | b'-') {
                            self.pos += 1;
                        }
                        issue = issue.or(self.digits(false));
                    }
                    if let Some(unit) = ["deg", "px", "em", "pt", "fr", "ms", "s", "%"]
                        .into_iter()
                        .find(|u| self.starts(u))
                    {
                        self.pos += unit.len();
                        kind = K::Measure;
                    }
                }
            }
        }
        while self.peek().is_ascii_alphanumeric() || self.peek() == b'_' {
            issue.get_or_insert((self.pos, "Invalid numeric suffix"));
            self.pos += 1;
        }
        if let Some((at, message)) = issue {
            let mut d = Diagnostic::new("L002", Span::new(start, self.pos), message);
            d.offending = Some(Span::new(at, (at + 1).min(self.pos)));
            self.line.errors.push(d);
        }
        kind
    }
    fn escape(&mut self, opener: Span) {
        let start = self.pos;
        self.pos += 1;
        let good = if self.starts("u{") {
            self.pos += 2;
            let begin = self.pos;
            while self.peek().is_ascii_hexdigit() {
                self.pos += 1;
            }
            let digits = &self.src[begin..self.pos];
            let closed = self.peek() == b'}';
            if closed {
                self.pos += 1;
            }
            closed
                && digits.len() <= 6
                && u32::from_str_radix(digits, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .is_some()
        } else {
            let ch = self.peek();
            if !matches!(ch, b'\r' | b'\n') {
                self.advance();
            }
            matches!(ch, b'"' | b'\\' | b'n' | b'r' | b't' | b'0')
        };
        if !good {
            self.error("L003", start, "Invalid string escape", Some(opener));
        }
    }
    fn quoted(&mut self, start: usize) {
        self.pos += 1;
        let opener = Span::new(start, self.pos);
        while self.pos < self.line.end {
            match self.peek() {
                b'"' => {
                    self.pos += 1;
                    return;
                }
                b'\r' | b'\n' => break,
                b'\\' => self.escape(opener),
                _ => self.advance(),
            }
        }
        self.line
            .errors
            .push(Diagnostic::new("L003", opener, "Unterminated string"));
    }
    fn text(&mut self, start: usize, opener: Span) -> K {
        while self.pos < self.line.end {
            if self.starts("{{") || self.starts("}}") {
                self.pos += 2;
                continue;
            }
            match self.peek() {
                b'\\' => self.escape(opener),
                b'"' | b'{' | b'\r' | b'\n' if self.pos > start => break,
                b'"' => {
                    self.pos += 1;
                    self.line.stack.pop();
                    return K::InterpolationEnd;
                }
                b'{' => {
                    self.pos += 1;
                    self.open(Mode::Hole(0), start);
                    return K::HoleStart;
                }
                b'\r' | b'\n' => {
                    self.line.errors.push(Diagnostic::new(
                        "L003",
                        opener,
                        "Unterminated interpolation",
                    ));
                    self.line.stack.pop();
                    self.pos = self.line.end;
                    return K::Whitespace;
                }
                b'}' => {
                    let p = self.pos;
                    self.pos += 1;
                    self.error("L003", p, "Unmatched interpolation brace", Some(opener));
                }
                _ => self.advance(),
            }
        }
        K::Text
    }
    fn comment(&mut self) -> K {
        if let Some(n) = self.rest().find("*/") {
            self.pos += n + 2;
            self.line.stack.pop();
        } else {
            self.pos = self.line.end;
        }
        K::BlockComment
    }
    fn token(&mut self, start: usize) -> K {
        if let Some(frame) = self.line.stack.last().copied() {
            match frame.mode {
                Mode::Comment => return self.comment(),
                Mode::Interpolation => return self.text(start, frame.opener),
                Mode::Hole(n) => {
                    if self.peek() == b'}' && n == 0 {
                        self.line.stack.pop();
                        self.pos += 1;
                        return K::HoleEnd;
                    }
                    let mode = match self.peek() {
                        b'{' => Mode::Hole(n + 1),
                        b'}' => Mode::Hole(n - 1),
                        _ => frame.mode,
                    };
                    self.line.stack.last_mut().unwrap().mode = mode;
                }
            }
        }
        if start == 0 && self.starts("\u{feff}") {
            self.pos += 3;
            return K::Whitespace;
        }
        match self.peek() {
            b' ' | b'\t' | b'\n' | b'\r' => {
                while matches!(self.peek(), b' ' | b'\t' | b'\n' | b'\r') {
                    self.pos += 1;
                }
                K::Whitespace
            }
            b'/' if self.starts("//") => {
                let doc =
                    self.starts("///") && self.line.tokens.iter().all(|t| t.kind == K::Whitespace);
                self.pos += self.rest().trim_end_matches(['\r', '\n']).len();
                if doc { K::DocComment } else { K::Comment }
            }
            b'/' if self.starts("/*") => {
                self.pos += 2;
                self.open(Mode::Comment, start);
                self.comment()
            }
            b'"' => {
                self.quoted(start);
                K::String
            }
            b'$' if self.starts("$\"") => {
                self.pos += 2;
                self.open(Mode::Interpolation, start);
                K::InterpolationStart
            }
            b'2' | b'3'
                if self.rest().as_bytes().get(1) == Some(&b'd')
                    && !self
                        .rest()
                        .as_bytes()
                        .get(2)
                        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_') =>
            {
                self.pos += 2;
                K::Word
            }
            b'0'..=b'9' => self.number(start),
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while self.peek().is_ascii_alphanumeric() || self.peek() == b'_' {
                    self.pos += 1;
                }
                K::Word
            }
            _ => {
                if let Some(op) = [
                    "<=>", "...", "?.", "??", "=>", "->", "==", "!=", "<=", ">=", "&&", "||", "+=",
                    "-=", "*=", "/=", "%=", "..",
                ]
                .into_iter()
                .find(|op| self.starts(op))
                {
                    self.pos += op.len();
                    K::Punctuation
                } else if b"()[]{}:,;.+-*/%!?=<>|@$\x60^".contains(&self.peek()) {
                    self.pos += 1;
                    K::Punctuation
                } else {
                    self.advance();
                    self.error("L001", start, "Invalid source character", None);
                    K::Invalid
                }
            }
        }
    }
}

fn scan_line(src: &str, start: usize, stack: &[Frame]) -> Line {
    let end = match src[start..].find(['\r', '\n']) {
        Some(len) => {
            let i = start + len;
            i + if src[i..].starts_with("\r\n") { 2 } else { 1 }
        }
        None => src.len(),
    };
    let line = Line {
        end,
        stack: stack.to_vec(),
        ..Line::default()
    };
    let mut s = Scanner {
        src,
        pos: start,
        line,
    };
    while s.pos < end {
        let p = s.pos;
        let k = s.token(p);
        debug_assert!(s.pos > p && s.pos <= end);
        s.emit(k, p);
    }
    s.line
}

fn state(lines: &[Line]) -> &[Frame] {
    lines.last().map_or(&[], |l| l.stack.as_slice())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelexStats {
    pub rescanned: usize,
    pub reused_prefix: usize,
    pub reused_suffix: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    InvalidRange,
}

/// Physical lines keep offsets from their last scan. Only the packed end
/// index shifts on edits, so cached tokens and diagnostics stay untouched.
pub struct Document {
    src: String,
    lines: Vec<Line>,
    ends: Vec<usize>,
    token_count: usize,
}

impl Document {
    pub fn new(source: impl Into<String>) -> Self {
        let src = source.into();
        let mut lines = vec![];
        let mut ends = vec![];
        let mut token_count = 0;
        let mut start = 0;
        while start < src.len() {
            let line = scan_line(&src, start, state(&lines));
            start = line.end;
            token_count += line.tokens.len();
            ends.push(start);
            lines.push(line);
        }
        Self {
            src,
            lines,
            ends,
            token_count,
        }
    }
    pub fn source(&self) -> &str {
        &self.src
    }
    fn checkpoint(&self, count: usize) -> Vec<Frame> {
        if count == 0 {
            return vec![];
        }
        let line = &self.lines[count - 1];
        let delta = displacement(self.ends[count - 1], line.end);
        line.stack.iter().map(|f| f.shifted(delta)).collect()
    }
    pub fn edit(
        &mut self,
        range: Range<usize>,
        replacement: &str,
    ) -> Result<RelexStats, EditError> {
        let old = self.src.get(range.clone()).ok_or(EditError::InvalidRange)?;
        if old == replacement {
            return Ok(RelexStats {
                rescanned: 0,
                reused_prefix: self.lines.len(),
                reused_suffix: 0,
            });
        }
        // A lone CR may coalesce with the first LF after replacement.
        let mut first = self.ends.partition_point(|&end| end <= range.start);
        let after = range.start + replacement.len();
        let delta = displacement(replacement.len(), range.len());
        self.src.replace_range(range.clone(), replacement);
        if first > 0
            && self.ends[first - 1] == range.start
            && match self.src.as_bytes()[range.start - 1] {
                b'\n' => false,
                b'\r' => self.src.as_bytes().get(range.start) == Some(&b'\n'),
                _ => true, // appending to the final unterminated line
            }
        {
            first -= 1;
        }
        let mut start = self.ends[..first].last().copied().unwrap_or(0);
        let initial = self.checkpoint(first);
        let mut changed = Vec::new();
        let mut suffix = self.lines.len();
        while start < self.src.len() {
            let stack = if changed.is_empty() {
                &initial[..]
            } else {
                state(&changed)
            };
            // The aligned suffix is byte-identical. Compare its incoming
            // modes including opener offsets in the *new* coordinate space.
            // Moving to/from byte zero changes BOM interpretation.
            if start >= after && start != 0 {
                let original = range.end + (start - after);
                if original != 0
                    && let Ok(prev) = self.ends.binary_search(&original)
                {
                    let line = &self.lines[prev];
                    let shift = displacement(start, line.end);
                    if line
                        .stack
                        .iter()
                        .map(|f| f.shifted(shift))
                        .eq(stack.iter().copied())
                    {
                        suffix = prev + 1;
                        break;
                    }
                }
            }
            let line = scan_line(&self.src, start, stack);
            start = line.end;
            changed.push(line);
        }
        let stats = RelexStats {
            rescanned: changed.len(),
            reused_prefix: first,
            reused_suffix: self.lines.len() - suffix,
        };
        self.token_count -= self.lines[first..suffix]
            .iter()
            .map(|l| l.tokens.len())
            .sum::<usize>();
        self.token_count += changed.iter().map(|l| l.tokens.len()).sum::<usize>();
        if delta != 0 {
            for end in &mut self.ends[suffix..] {
                *end = end.checked_add_signed(delta).unwrap();
            }
        }
        self.ends
            .splice(first..suffix, changed.iter().map(|l| l.end));
        self.lines.splice(first..suffix, changed);
        Ok(stats)
    }
    pub fn lexed(&self, opts: ParseOptions) -> Lexed {
        let mut tokens = Vec::with_capacity(self.token_count + 1);
        let mut errors = vec![];
        for (line, &end) in self.lines.iter().zip(&self.ends) {
            let delta = displacement(end, line.end);
            if opts.retain_trivia && delta == 0 {
                tokens.extend_from_slice(&line.tokens);
            } else {
                for &t in &line.tokens {
                    if opts.retain_trivia || !t.kind.is_trivia() {
                        tokens.push(Token {
                            kind: t.kind,
                            span: shifted(t.span, delta),
                        });
                    }
                }
            }
            for mut d in line.errors.iter().cloned() {
                d.span = shifted(d.span, delta);
                d.opener = d.opener.map(|s| shifted(s, delta));
                d.offending = d.offending.map(|s| shifted(s, delta));
                errors.push(d);
            }
        }
        finish(
            tokens,
            errors,
            self.src.len(),
            &self.checkpoint(self.lines.len()),
        )
    }
    /// Reuse scanned lines but materialize the owned token stream and rebuild the entire AST.
    pub fn parse(&self, opts: ParseOptions) -> ParseResult {
        crate::parser::parse(&self.src, self.lexed(opts), opts.retain_trivia)
    }
}

// String byte lengths fit isize. A negative shift can put an old opener
// before byte zero when its line was deleted. That state cannot match.
fn displacement(new: usize, old: usize) -> isize {
    new as isize - old as isize
}
fn shifted(span: Span, delta: isize) -> Span {
    Span::new(
        span.start.wrapping_add_signed(delta),
        span.end.wrapping_add_signed(delta),
    )
}
impl Frame {
    fn shifted(self, delta: isize) -> Self {
        Self {
            mode: self.mode,
            opener: shifted(self.opener, delta),
        }
    }
}

fn finish(
    mut tokens: Vec<Token>,
    mut errors: Vec<Diagnostic>,
    len: usize,
    stack: &[Frame],
) -> Lexed {
    if let Some(frame) = stack.last() {
        let message = if frame.mode == Mode::Comment {
            "Unterminated block comment"
        } else {
            "Unterminated interpolation"
        };
        errors.push(Diagnostic::new("L003", frame.opener, message));
    }
    tokens.push(Token {
        kind: K::Eof,
        span: Span::new(len, len),
    });
    errors.sort_by_key(|d| (d.span.start, d.code));
    Lexed { tokens, errors }
}

/// Scan once without retaining a document, physical line cache or source copy.
pub fn lex(src: &str, opts: ParseOptions) -> Lexed {
    let mut start = 0;
    let mut stack = Vec::new();
    let mut tokens = Vec::new();
    let mut errors = Vec::new();
    while start < src.len() {
        let line = scan_line(src, start, &stack);
        start = line.end;
        stack = line.stack;
        tokens.extend(
            line.tokens
                .into_iter()
                .filter(|t| opts.retain_trivia || !t.kind.is_trivia()),
        );
        errors.extend(line.errors);
    }
    finish(tokens, errors, src.len(), &stack)
}
