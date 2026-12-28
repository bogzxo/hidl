//! The files that mistakes are shown in, with where each line begins.
use super::{Module, Resolution};
use hidl_compiler::layouts::{self, Home};
use hidl_syntax::Span;
use std::cell::OnceCell;

pub(crate) struct Text<'a> {
    pub path: &'a str,
    source: &'a str,
    /// The layout, if the source is a script that was made of one. All places are those of the layout then.
    home: Option<Home>,
    /// Where the lines begin, once somebody asks for a place. So thousands of mistakes in one file read it once.
    lines: OnceCell<Vec<usize>>,
}

impl<'a> Text<'a> {
    pub fn new(Module { path, source }: Module<'a>) -> Self {
        let home = if layouts::is_made(source) { layouts::home(source) } else { None };
        Self { path, source, home, lines: OnceCell::new() }
    }

    /// Whether nobody has written the script, so that a fix of it would be one of nothing.
    pub fn is_made(&self) -> bool {
        self.home.is_some()
    }

    fn source(&self) -> &str {
        self.home.as_ref().map_or(self.source, |home| &home.text)
    }

    /// The place in what is shown.
    fn shown(&self, Span { start, end }: Span) -> Span {
        self.home.as_ref().map_or(Span { start, end }, |home| home.span(Span { start, end }))
    }

    fn lines(&self) -> &[usize] {
        let read = || std::iter::once(0).chain(self.source().match_indices('\n').map(|(at, _)| at + 1)).collect();
        self.lines.get_or_init(read)
    }

    /// The line and the column of a place, both from 1, the column in characters.
    pub fn place(&self, offset: usize) -> (usize, usize) {
        self.placed(self.shown(Span { start: offset, end: offset }).start)
    }

    /// Where a piece begins and where it ends.
    pub fn places(&self, span: Span) -> [(usize, usize); 2] {
        let span = self.shown(span);
        [self.placed(span.start), self.placed(span.end.max(span.start))]
    }

    fn placed(&self, offset: usize) -> (usize, usize) {
        let source = self.source();
        let offset = offset.min(source.len());
        let offset = (0..=offset).rev().find(|&i| source.is_char_boundary(i)).unwrap_or(0);
        let line = self.lines().partition_point(|&start| start <= offset);
        (line, source[self.lines()[line - 1]..offset].chars().count() + 1)
    }

    /// The line that a place begins in, with a mark below it.
    pub fn marked(&self, start: usize, end: usize) -> Option<String> {
        let [(line, col), (end_line, end_col)] = self.places(Span { start, end });
        let text = self.source()[self.lines()[line - 1]..].lines().next()?;
        if text.len() > 240 {
            return None;
        }
        let width = if end_line == line { end_col.saturating_sub(col).max(1) } else { 1 };
        let width = width.min(text.chars().count().saturating_sub(col - 1).max(1));
        let gutter = line.to_string().len();
        let (text, before, mark) = (text.trim_end(), " ".repeat(col - 1), "^".repeat(width));
        Some(format!("{line} | {text}\n{:>gutter$} | {before}{mark}", ""))
    }
}

/// The files of a program, by their numbers.
pub(crate) fn texts<'a>(res: &'a Resolution<'_>) -> Vec<Text<'a>> {
    res.files.iter().map(|file| Text::new(Module { path: &file.path, source: file.source })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_has_a_line_and_a_column_in_characters() {
        let source = "let ä = 1;\r\nlet b\n\nlast\n";
        let text = Text::new(Module { path: "a.hor", source });
        let counted = |at: usize| (source[..at].matches('\n').count() + 1, source[..at].rsplit('\n').next().unwrap().chars().count() + 1);
        for at in (0..=source.len()).filter(|&at| source.is_char_boundary(at)) {
            assert_eq!(text.place(at), counted(at), "{at}");
        }
        // In the middle of a letter, and behind the end.
        assert_eq!((text.place(5), text.place(100)), (text.place(4), text.place(source.len())));
        assert_eq!(text.marked(9, 10).unwrap(), "1 | let ä = 1;\n  |         ^");
        assert_eq!(text.marked(13, 20).unwrap(), "2 | let b\n  | ^");
        assert_eq!((text.marked(19, 19).unwrap(), text.marked(source.len(), source.len())), ("3 | \n  | ^".into(), None));
    }
}
