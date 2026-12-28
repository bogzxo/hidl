use crate::{Diagnostic, Lexed, ParseOptions, ParseResult, Span, Token, TokenKind as K};
use memchr::memchr2;
use std::ops::Range;

/// A token as the lexer and the parser hold it, in half the room of a [`Token`]. Whoever makes one from a text has
/// asked [`too_long`] before.
#[derive(Clone, Copy)]
pub(crate) struct Tok {
    pub kind: K,
    pub start: u32,
    pub end: u32,
}

impl Tok {
    pub fn span(self) -> Span {
        Span::new(self.start as usize, self.end as usize)
    }
}

impl From<Tok> for Token {
    fn from(tok: Tok) -> Self {
        Self {
            kind: tok.kind,
            span: tok.span(),
        }
    }
}

/// What the lexer hands to the parser.
pub(crate) struct Scanned {
    pub tokens: Vec<Tok>,
    pub errors: Vec<Diagnostic>,
}

/// Places in a text are kept in 32 bits, and so are its nodes, of which there can be more than one for a letter.
pub(crate) fn too_long(len: usize) -> Option<Scanned> {
    if len <= 1 << 30 {
        return None;
    }
    let error = Diagnostic::new("L001", Span::default(), "A text can't exceed 1 GB");
    let tokens = vec![Tok {
        kind: K::Eof,
        start: 0,
        end: 0,
    }];
    Some(Scanned {
        tokens,
        errors: vec![error],
    })
}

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
    tokens: Vec<Tok>,
    errors: Vec<Diagnostic>,
    stack: Vec<Frame>,
}

struct Scanner<'a> {
    src: &'a str,
    /// The text up to the end of the line.
    bytes: &'a [u8],
    pos: usize,
    /// Nothing but blanks since the start of the line.
    blank: bool,
    line: &'a mut Line,
}

impl Scanner<'_> {
    fn rest(&self) -> &[u8] {
        &self.bytes[self.pos..]
    }
    fn starts(&self, t: &str) -> bool {
        self.rest().starts_with(t.as_bytes())
    }
    fn peek(&self) -> u8 {
        self.look(0)
    }
    /// The byte `n` ahead, or zero at the end of the line.
    fn look(&self, n: usize) -> u8 {
        self.bytes.get(self.pos + n).copied().unwrap_or(0)
    }
    fn advance(&mut self) {
        self.pos += match self.peek() {
            0xf0.. => 4,
            0xe0.. => 3,
            0x80.. => 2,
            _ => usize::from(self.pos < self.bytes.len()),
        };
    }
    fn word(&mut self) {
        let part = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
        let rest = self.rest();
        self.pos += rest.iter().position(|b| !part(b)).unwrap_or(rest.len());
    }
    fn error(&mut self, code: &'static str, start: usize, message: &str, opener: Option<Span>) {
        let mut d = Diagnostic::new(code, Span::new(start, self.pos), message);
        d.opener = opener;
        self.line.errors.push(d);
    }
    /// The rest of a name that has a letter such as `é`, which no name has. It is told once and read as a name.
    fn other_letters(&mut self, start: usize) -> bool {
        let rest = &self.src[self.pos..];
        let len = rest.find(|ch: char| !(ch.is_alphanumeric() || ch == '_')).unwrap_or(rest.len());
        if len == 0 {
            return false;
        }
        self.pos += len;
        self.error("L001", start, "Names can only contain the letters a to z, digits and '_'. Use quotes for other keys", None);
        true
    }
    fn open(&mut self, mode: Mode, start: usize) {
        if self.line.stack.len() >= 65_536 {
            self.error("L003", start, "Texts are nested too deeply. Move a part to a variable, for example `let part = …;`", None);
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
                    issue.get_or_insert((self.pos, "A `_` in a number must be between two digits, for example 1_000"));
                }
                digit = false;
            } else {
                break;
            }
            self.pos += 1;
        }
        if self.pos == begin {
            Some((begin, "Expected digits, for example 0xff or 2e6"))
        } else if !digit {
            issue.or(Some((self.pos - 1, "A `_` in a number must be between two digits, for example 1_000")))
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
                    issue = Some((start, "The width of a size can't start with 0, for example 320x240"));
                }
                issue = issue.or(self.digits(false));
                kind = K::Size;
            } else {
                while self.peek() == b'.' && self.look(1).is_ascii_digit() {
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
                                    issue = Some((start + i, "The version component is too large"));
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
                    if matches!(self.peek(), b'%' | b'a'..=b'z')
                        && let Some(unit) = ["deg", "px", "em", "pt", "fr", "ms", "s", "%"]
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
            issue.get_or_insert((self.pos, "Invalid number suffix. Units are px, pt, em, %, deg, ms, s and fr"));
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
            self.error("L003", start, "Unknown escape sequence. Use `\\\\` for a backslash", Some(opener));
        }
    }
    fn quoted(&mut self, start: usize) {
        self.pos += 1;
        let opener = Span::new(start, self.pos);
        while self.pos < self.bytes.len() {
            match self.peek() {
                b'"' => {
                    self.pos += 1;
                    return;
                }
                b'\r' | b'\n' => break,
                b'\\' => self.escape(opener),
                // None of the bytes above is part of a longer character.
                _ => self.pos += 1,
            }
        }
        self.line
            .errors
            .push(Diagnostic::new("L003", opener, OPEN_TEXT));
    }
    fn text(&mut self, start: usize, opener: Span) -> K {
        while self.pos < self.bytes.len() {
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
                        OPEN_VALUE,
                    ));
                    self.line.stack.pop();
                    self.pos = self.bytes.len();
                    return K::Whitespace;
                }
                b'}' => {
                    let p = self.pos;
                    self.pos += 1;
                    self.error("L003", p, "Unmatched `}`. Use `}}` for a brace in text with `$`", Some(opener));
                }
                _ => self.pos += 1,
            }
        }
        K::Text
    }
    fn comment(&mut self) -> K {
        if let Some(n) = self.src[self.pos..self.bytes.len()].find("*/") {
            self.pos += n + 2;
            self.line.stack.pop();
        } else {
            self.pos = self.bytes.len();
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
                let doc = self.starts("///") && self.blank;
                self.pos = self.bytes.len();
                while matches!(self.bytes[self.pos - 1], b'\r' | b'\n') {
                    self.pos -= 1;
                }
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
                if self.look(1) == b'd'
                    && !(self.look(2).is_ascii_alphanumeric() || self.look(2) == b'_') =>
            {
                self.pos += 2;
                K::Word
            }
            b'0'..=b'9' => self.number(start),
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                self.word();
                if self.peek() >= 0x80 {
                    self.other_letters(start);
                }
                K::Word
            }
            b'\'' => {
                // A text of another language. What is in it is no code.
                let rest = &self.bytes[self.pos + 1..];
                let end = rest
                    .iter()
                    .position(|b| matches!(b, b'\'' | b'"' | b'{' | b'}' | b'\r' | b'\n'));
                self.pos += match end {
                    Some(len) if rest[len] == b'\'' => len + 2,
                    _ => 1,
                };
                self.error(
                    "L001",
                    start,
                    "Texts require double quotes, for example \"a\"",
                    None,
                );
                K::Invalid
            }
            _ => {
                let len = match (self.peek(), self.look(1), self.look(2)) {
                    (b'<', b'=', b'>') | (b'.', b'.', b'.') => 3,
                    (b'?', b'.' | b'?', _)
                    | (b'=' | b'-', b'>', _)
                    | (b'=' | b'!' | b'<' | b'>', b'=', _)
                    | (b'+' | b'-' | b'*' | b'/' | b'%', b'=', _)
                    | (b'&', b'&', _)
                    | (b'|', b'|', _)
                    | (b'.', b'.', _) => 2,
                    (b'(' | b')' | b'[' | b']' | b'{' | b'}' | b':' | b',' | b';', ..)
                    | (b'.' | b'+' | b'-' | b'*' | b'/' | b'%' | b'!' | b'?' | b'=', ..)
                    | (b'<' | b'>' | b'|' | b'&' | b'@' | b'$' | b'`' | b'^', ..) => 1,
                    _ => 0,
                };
                self.pos += len;
                if len > 0 {
                    K::Punctuation
                } else if self.other_letters(start) {
                    K::Word
                } else {
                    self.advance();
                    let digits = self.bytes[self.pos..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_');
                    let digits = &self.bytes[self.pos..self.pos + digits.count()];
                    if self.bytes[start] == b'#'
                        && !self.blank
                        && matches!(digits.len(), 3 | 6 | 8)
                        && digits.iter().all(u8::is_ascii_hexdigit)
                    {
                        self.pos += digits.len();
                        self.error("L001", start, "Use 0xff4040 for a color, two hexadecimal digits each for red, green and blue", None);
                        return K::Hex;
                    }
                    let message = match self.src.as_bytes()[start] {
                        b'#' => "Use '//' for comments",
                        _ => "Unexpected character",
                    };
                    self.error("L001", start, message, None);
                    K::Invalid
                }
            }
        }
    }
}

/// Add what is in the line at `start` to `line`, whose stack says what the line begins in.
fn scan_line(src: &str, start: usize, trivia: bool, line: &mut Line) {
    let end = match memchr2(b'\r', b'\n', &src.as_bytes()[start..]) {
        Some(len) => {
            let i = start + len;
            i + if src.as_bytes()[i..].starts_with(b"\r\n") {
                2
            } else {
                1
            }
        }
        None => src.len(),
    };
    line.end = end;
    let mut s = Scanner {
        src,
        bytes: &src.as_bytes()[..end],
        pos: start,
        blank: true,
        line,
    };
    while s.pos < end {
        let start = s.pos;
        let kind = s.token(start);
        debug_assert!(s.pos > start && s.pos <= end);
        s.blank &= kind == K::Whitespace;
        if trivia || !kind.is_trivia() {
            let end = s.pos as u32;
            s.line.tokens.push(Tok {
                kind,
                start: start as u32,
                end,
            });
        }
    }
}

/// The line at `start` with all its blanks and comments, for a [`Document`].
fn line_at(src: &str, start: usize, stack: &[Frame]) -> Line {
    let mut line = Line {
        stack: stack.to_vec(),
        ..Line::default()
    };
    scan_line(src, start, true, &mut line);
    line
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
            let line = line_at(&src, start, state(&lines));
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
            let line = line_at(&self.src, start, stack);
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
        self.scanned(opts.retain_trivia).into()
    }
    fn scanned(&self, trivia: bool) -> Scanned {
        if let Some(refused) = too_long(self.src.len()) {
            return refused;
        }
        let mut tokens = Vec::with_capacity(self.token_count + 1);
        let mut errors = vec![];
        for (line, &end) in self.lines.iter().zip(&self.ends) {
            let delta = displacement(end, line.end);
            if trivia && delta == 0 {
                tokens.extend_from_slice(&line.tokens);
            } else {
                for &t in &line.tokens {
                    if trivia || !t.kind.is_trivia() {
                        let Span { start, end } = shifted(t.span(), delta);
                        tokens.push(Tok {
                            kind: t.kind,
                            start: start as u32,
                            end: end as u32,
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
        crate::parser::parse(
            &self.src,
            self.scanned(opts.retain_trivia),
            opts.retain_trivia,
        )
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

const OPEN_TEXT: &str = "Unterminated text. Expected `\"` in the same line";
const OPEN_VALUE: &str = "Unclosed `{` in the text";

fn finish(
    mut tokens: Vec<Tok>,
    mut errors: Vec<Diagnostic>,
    len: usize,
    stack: &[Frame],
) -> Scanned {
    if let Some(frame) = stack.last() {
        let message = if frame.mode == Mode::Comment {
            "Unterminated comment. Expected `*/`"
        } else {
            OPEN_VALUE
        };
        errors.push(Diagnostic::new("L003", frame.opener, message));
    }
    let end = len as u32;
    tokens.push(Tok {
        kind: K::Eof,
        start: end,
        end,
    });
    errors.sort_by_key(|d| (d.span.start, d.code));
    Scanned { tokens, errors }
}

impl From<Scanned> for Lexed {
    fn from(scanned: Scanned) -> Self {
        let tokens = scanned.tokens.into_iter().map(Token::from).collect();
        Self {
            tokens,
            errors: scanned.errors,
        }
    }
}

/// A text that goes on over several lines, as in Python or with `"""`, isn't one here. Each line would give messages of
/// its own about words that are no code. For the grammar it is one text with one message, up to the line that ends it.
pub(crate) fn over_lines(src: &str, tokens: &[Tok], errors: &[Diagnostic]) -> Option<Scanned> {
    let open = |d: &&Diagnostic| {
        d.code == "L003"
            && matches!(&*d.message, OPEN_TEXT | OPEN_VALUE)
    };
    let mut left = errors.iter().filter(open);
    let first = left.next()?.span.start;
    let of_line = |at: usize| src[at..].find('\n').map_or(src.len(), |n| at + n + 1);
    let mut all = Scanned {
        tokens: Vec::with_capacity(tokens.len()),
        errors: Vec::new(),
    };
    let mut done = 0;
    let mut start = Some(first);
    while let Some(from) = start {
        // The quote that ends it opens a text of its own, which nothing ends.
        let Some(last) = left.find(|d| d.span.start >= of_line(from)) else {
            break;
        };
        let mut quote = last.span.start + src[last.span.start..].find('"')?;
        let three = src[done..from].ends_with("\"\"");
        // The two before it are a text of their own, `""`, or with a `$` in front the empty one of `$"""`. The whole one goes with them.
        let from = if three {
            let first = tokens.partition_point(|t| t.end as usize <= from - 2);
            (tokens[first].start as usize).max(done)
        } else {
            from
        };
        if three && src[quote..].starts_with("\"\"\"") {
            quote += 2;
        }
        let mut rest = Line::default();
        scan_line(src, quote + 1, false, &mut rest);
        let between = |at: usize| (done..from).contains(&at);
        all.tokens.extend(
            tokens
                .iter()
                .filter(|t| !t.kind.is_trivia() && between(t.start as usize)),
        );
        all.errors
            .extend(errors.iter().filter(|d| between(d.span.start)).cloned());
        all.tokens.push(Tok {
            kind: K::String,
            start: from as u32,
            end: quote as u32 + 1,
        });
        let message = "A text can't span several lines. Use `\\n` for a line break";
        all.errors.push(Diagnostic::new(
            "L003",
            Span::new(from, of_line(from).min(quote)),
            message,
        ));
        all.tokens.append(&mut rest.tokens);
        all.errors.append(&mut rest.errors);
        done = rest.end;
        // The line that ended the text can have more that is open, and that has been read already.
        start = left.find(|d| d.span.start >= done).map(|d| d.span.start);
    }
    if done == 0 {
        return None;
    }
    all.tokens.extend(
        tokens
            .iter()
            .filter(|t| !t.kind.is_trivia() && t.start as usize >= done),
    );
    all.errors
        .extend(errors.iter().filter(|d| d.span.start >= done).cloned());
    debug_assert!(all.tokens.windows(2).all(|two| two[0].end <= two[1].start), "a part of {src:?} is read twice");
    Some(all)
}

/// Scan once without retaining a document, physical line cache or source copy.
pub fn lex(src: &str, opts: ParseOptions) -> Lexed {
    scan(src, opts.retain_trivia).into()
}

pub(crate) fn scan(src: &str, trivia: bool) -> Scanned {
    if let Some(refused) = too_long(src.len()) {
        return refused;
    }
    // In a scene there is one token in about four bytes, in a script in five.
    let tokens = Vec::with_capacity(src.len() / 4 + 1);
    let mut all = Line {
        tokens,
        ..Line::default()
    };
    while all.end < src.len() {
        scan_line(src, all.end, trivia, &mut all);
    }
    finish(all.tokens, all.errors, src.len(), &all.stack)
}
