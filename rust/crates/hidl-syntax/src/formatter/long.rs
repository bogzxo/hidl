//! Where a line that is too long goes on in the next one. The writer then lays out what is broken here.
use super::Layout;
use crate::{Ast, NodeKind as N, Token, TokenKind as K};

/// How many letters a line has at most, as long as there is a place to break it.
const WIDEST: usize = 120;
/// Items of a list that are this short stand beside each other, as many as fit.
const SHORT: usize = 16;

/// Whether some line is too long, which costs next to nothing to ask.
pub(super) fn is_long(text: &str) -> bool {
    text.lines().any(|line| line.len() > WIDEST && line.chars().count() > WIDEST)
}

/// A pair of brackets that begins and ends in one line.
struct Pair {
    open: usize,
    close: usize,
    /// How many pairs of the same line it is in.
    depth: usize,
    /// The commas that stand in no pair within it.
    commas: Vec<usize>,
}

/// One line that is too long, without a comment at its end.
struct Line<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    start: usize,
    pairs: Vec<Pair>,
}

/// The text of a tree with more line breaks, one step for every line that is too long. `None` if none can be broken.
pub(super) fn broken(ast: &Ast) -> Option<String> {
    let src = ast.source();
    let layout = Layout::new(ast, &ast.tokens);
    let tables: Vec<_> = ast.nodes.iter().filter(|node| matches!(node.kind, N::Table | N::Header)).map(|node| node.span).collect();
    let (mut breaks, mut start) = (vec![], 0);
    for text in src.split_inclusive('\n') {
        let end = start + text.trim_end().len();
        let is_table = || tables.iter().any(|table| table.start < end && start < table.end);
        if is_long(text)
            && !is_table()
            && let Some(line) = Line::new(ast, &layout, start, end)
        {
            breaks.extend(line.breaks(&layout).unwrap_or_default());
        }
        start += text.len();
    }
    if breaks.is_empty() {
        return None;
    }
    let (mut out, mut at) = (String::with_capacity(src.len() + breaks.len()), 0);
    breaks.sort_unstable();
    for next in breaks {
        out.push_str(&src[at..next]);
        out.push('\n');
        at = next;
    }
    out.push_str(&src[at..]);
    Some(out)
}

impl<'a> Line<'a> {
    fn new(ast: &'a Ast, layout: &Layout, start: usize, end: usize) -> Option<Self> {
        let src = ast.source();
        let first = ast.tokens.partition_point(|token| token.span.end <= start);
        let (mut tokens, mut skip): (Vec<Token>, usize) = (vec![], 0);
        for token in ast.tokens[first..].iter().take_while(|token| token.span.start < end) {
            if matches!(token.kind, K::Whitespace | K::Eof | K::Comment | K::DocComment) || token.span.start < skip {
                continue;
            }
            let mut token = *token;
            if let Some(&end) = layout.interpolations.get(&token.span.start) {
                // What stands in a text stays as it is.
                (token.kind, token.span.end, skip) = (K::String, end, end);
            }
            if token.span.start < start || token.span.end > end {
                return None;
            }
            tokens.push(token);
        }
        let last = tokens.last()?.span.end;
        let mut line = Self { src, tokens, start, pairs: vec![] };
        if line.width(start, last) <= WIDEST {
            return None;
        }
        let mut open: Vec<(usize, Vec<usize>)> = vec![];
        for index in 0..line.tokens.len() {
            match line.word(index) {
                "(" | "[" | "{" => open.push((index, vec![])),
                ")" | "]" | "}" => {
                    if let Some((open, commas)) = open.pop() {
                        line.pairs.push(Pair { open, close: index, depth: 0, commas });
                    }
                }
                "," if !layout.between_types.contains(&line.tokens[index].span.end) => {
                    if let Some((_, commas)) = open.last_mut() {
                        commas.push(index);
                    }
                }
                _ => {}
            }
        }
        for index in 0..line.pairs.len() {
            let (open, close) = (line.pairs[index].open, line.pairs[index].close);
            line.pairs[index].depth = line.pairs.iter().filter(|around| around.open < open && close < around.close).count();
        }
        Some(line)
    }

    /// The word of a token, or nothing for a text and a comment.
    fn word(&self, index: usize) -> &'a str {
        let token = self.tokens[index];
        match token.kind {
            K::Word | K::Punctuation => token.span.text(self.src).unwrap_or(""),
            _ => "",
        }
    }

    fn width(&self, start: usize, end: usize) -> usize {
        self.src[start..end].chars().count()
    }

    fn width_of(&self, pair: &Pair) -> usize {
        self.width(self.tokens[pair.open].span.start, self.tokens[pair.close].span.end)
    }

    /// The places where this line is broken, the loosest ones that it has.
    fn breaks(&self, layout: &Layout) -> Option<Vec<usize>> {
        let outer = || self.pairs.iter().filter(|pair| pair.depth == 0);
        let start = |index: usize| self.tokens[index].span.start;
        if let Some(block) = outer().find(|pair| layout.blocks.contains(&start(pair.open)) && pair.close > pair.open + 1) {
            // A comma in there is a part of a statement.
            return Some(vec![self.tokens[block.open].span.end, self.tokens[block.close - 1].span.end]);
        }
        // What stands in no brackets of this line, except behind one that isn't closed here.
        let unclosed = |index: &usize| {
            matches!(self.word(*index), "(" | "[" | "{") && self.pairs.iter().all(|pair| pair.open != *index)
        };
        let last = (0..self.tokens.len()).find(unclosed).unwrap_or(self.tokens.len());
        // The brackets of `if (…)` are only another way to write it.
        let condition = outer().find(|pair| pair.open > 0 && matches!(self.word(pair.open - 1), "if" | "while"));
        let (from, last) = condition.map_or((1, last), |pair| (pair.open + 2, pair.close));
        let around = |pair: &&Pair| condition.is_none_or(|condition| condition.open != pair.open);
        let is_free = |index: &usize| self.pairs.iter().filter(around).all(|pair| *index < pair.open || pair.close < *index);
        let free: Vec<_> = (from..last).filter(is_free).collect();
        let before = |is: &dyn Fn(usize, &str) -> bool| -> Option<Vec<usize>> {
            let found: Vec<_> = free.iter().filter(|&&index| is(index, self.word(index))).map(|&index| start(index)).collect();
            (!found.is_empty()).then_some(found)
        };
        // `text?` is no choice.
        let is_choice = |index: usize, word: &str| word == "?" && !layout.tight_left.contains(&start(index));
        let is_other = |index: usize, _: &str| layout.ternary.contains(&start(index));
        let loose = before(&is_other).and_then(|_| before(&|index, word| is_choice(index, word) || is_other(index, word)));
        let loose = loose.or_else(|| before(&|_, word| word == "||")).or_else(|| before(&|_, word| word == "&&"));
        if loose.is_some() {
            return loose;
        }
        // `xs.filter(…).map(…).first()`, one call in each line.
        let calls = before(&|index, word| word == "." && self.word(index - 1) == ")").filter(|calls| calls.len() > 1);
        if calls.is_some() {
            return calls;
        }
        let widest = outer().filter_map(|pair| self.inner(pair, layout)).max_by_key(|pair| self.width_of(pair));
        let is_binary = |index: usize, word: &str| {
            matches!(word, "??" | "+" | "-") && !layout.tight_right.contains(&start(index)) && !matches!(self.word(index - 1), "=" | "(" | ",")
        };
        let sum = || before(&is_binary);
        match widest {
            // A short pair in a long sum is no place to break it.
            Some(pair) if 2 * self.width_of(pair) < WIDEST => sum().or_else(|| Some(self.within(pair))),
            Some(pair) => Some(self.within(pair)),
            None => sum(),
        }
    }

    /// The pair to break for this one: itself, or the one at its end that all of it goes on in, as in `add({ x: 1 })`.
    fn inner<'p>(&'p self, pair: &'p Pair, layout: &Layout) -> Option<&'p Pair> {
        if pair.close == pair.open + 1 {
            return None;
        }
        let is_brace = |pair: &Pair| self.word(pair.open) == "{";
        if is_brace(pair) {
            return Some(pair);
        }
        let below = self.pairs.iter().filter(|below| below.depth == pair.depth + 1 && pair.open < below.open && below.close < pair.close);
        if !pair.commas.is_empty() {
            let last = below.clone().find(|below| below.close + 1 == pair.close && is_brace(below));
            let fits = |last: &&Pair| self.width(self.start, self.tokens[last.open].span.end) <= WIDEST && last.close > last.open + 1;
            return Some(last.filter(fits).unwrap_or(pair));
        }
        let widest = below.filter_map(|below| self.inner(below, layout)).max_by_key(|below| self.width_of(below));
        // Alone, a name or a text gets no shorter in a line of its own.
        widest.or_else(|| (pair.close > pair.open + 2).then_some(pair))
    }

    /// The breaks behind the opening bracket, behind each comma and before the closing one. Many short items of a list
    /// share their lines.
    fn within(&self, pair: &Pair) -> Vec<usize> {
        let end = |index: usize| self.tokens[index].span.end;
        let mut breaks = vec![end(pair.open)];
        let items = pair.commas.iter().copied().chain([pair.close]);
        let begins = std::iter::once(pair.open).chain(pair.commas.iter().copied());
        let widths: Vec<_> = begins.zip(items).map(|(from, to)| self.width(end(from), end(to))).collect();
        let is_filled = self.word(pair.open) == "[" && widths.len() > 8 && widths.iter().all(|width| *width <= SHORT);
        let indent = self.src[self.start..].len() - self.src[self.start..].trim_start_matches(' ').len() + 4;
        let mut width = indent;
        for (index, &comma) in pair.commas.iter().enumerate() {
            width += widths[index];
            if !is_filled || width + widths[index + 1] >= WIDEST {
                breaks.push(end(comma));
                width = indent;
            }
        }
        // The line may have broken behind a comma that ends the list.
        if breaks.last() != Some(&end(pair.close - 1)) {
            breaks.push(end(pair.close - 1));
        }
        breaks
    }
}
