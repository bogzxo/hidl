//! Formatting a part of a file. The file is formatted as a whole, and of all that this changes only what belongs to the part
//! is taken, so a line looks the same whether it was formatted alone or with the rest.
use super::{Ast, FULL, K, N, Span, format, lex};

/// A place of a file and the text that belongs there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub span: Span,
    pub text: String,
}

/// What formatting changes between the first and the last word of `part`, and how far in its first line begins. The space in
/// front of the first word and behind the last one belongs to what stands beside them.
pub fn format_part(ast: &Ast, part: Span) -> Vec<Change> {
    let Some(words) = part.text(ast.source()) else {
        return vec![];
    };
    let start = part.end - words.trim_start().len();
    let end = part.start + words.trim_end().len();
    let in_part = |change: Change| {
        let is_beside = change.span.end == start || change.span.start == end && end < ast.source().len();
        if change.span.start >= start && change.span.end <= end && !is_beside {
            return Some(change);
        }
        // The space in front of the first word reaches back into the line before.
        let before = (change.span.end == start).then(|| change.span.text(ast.source()))??;
        let begins = |text: &str| text.rfind('\n').map(|at| at + 1).or((change.span.start == 0).then_some(0));
        let (line, wanted) = (begins(before)?, begins(&change.text)?);
        let of_line = Change {
            span: Span::new(change.span.start + line, start),
            text: change.text[wanted..].to_owned(),
        };
        (before[line..] != of_line.text).then_some(of_line)
    };
    changes(ast).into_iter().filter_map(in_part).collect()
}

/// What somebody has finished by typing the sign that ends at `end`: the statement in front of a `;`, all that a `}` closes,
/// or the entry in front of a `,`.
pub fn finished_at(ast: &Ast, end: usize) -> Option<Span> {
    let last = ast.tokens.partition_point(|token| token.span.end < end);
    let sign = ast.tokens.get(last).filter(|token| token.span.end == end)?;
    let end = match sign.span.text(ast.source())? {
        ";" | "}" => end,
        "," => ast.tokens[..last].iter().rev().find(|token| !token.kind.is_trivia())?.span.end,
        _ => return None,
    };
    let whole = |kind| matches!(kind, N::File | N::Scene | N::Prefab);
    let ends = ast.nodes.iter().filter(|node| node.span.end == end && !whole(node.kind));
    ends.map(|node| node.span).min_by_key(|span| span.start)
}

/// Every place that [`format`] changes.
fn changes(ast: &Ast) -> Vec<Change> {
    let after = format(ast);
    if ast.source() == after {
        return vec![];
    }
    between(ast.source(), &after).unwrap_or_default()
}

/// The words and signs of a text.
fn words(text: &str) -> impl Iterator<Item = Span> {
    let tokens = lex(text, FULL).tokens.into_iter();
    tokens.filter(|token| !matches!(token.kind, K::Whitespace | K::Eof)).map(|token| token.span)
}

/// What lies between the words of two texts that have the same words, as far as it differs. The later one may have a comma
/// more or a comma or a semicolon less, and may write `>=` apart. `None` if anything else is different.
fn between(before: &str, after: &str) -> Option<Vec<Change>> {
    let mut changes = vec![];
    let (mut old, mut new) = (0, 0);
    let mut note = |was: Span, is: Span| {
        let (was_text, text) = (&before[was.start..was.end], &after[is.start..is.end]);
        if was_text != text {
            changes.push(Change { span: was, text: text.to_owned() });
        }
    };
    let mut wanted = words(after).peekable();
    for mut word in words(before) {
        while word.start < word.end {
            let text = &before[word.start..word.end];
            let is_new = |next: &Span| &after[next.start..next.end] == "," && text != ",";
            while wanted.next_if(is_new).is_some() {}
            let same = wanted.next_if(|next| {
                let next = &after[next.start..next.end];
                next == text || matches!(text, ">=" | "||") && text.starts_with(next)
            });
            let Some(next) = same else {
                if matches!(text, "," | ";") {
                    break;
                }
                return None;
            };
            note(Span::new(old, word.start), Span::new(new, next.start));
            word.start += next.end - next.start;
            (old, new) = (word.start, next.end);
        }
    }
    if wanted.any(|left| &after[left.start..left.end] != ",") {
        return None;
    }
    note(Span::new(old, before.len()), Span::new(new, after.len()));
    Some(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn with(source: &str, changes: &[Change]) -> String {
        let mut text = source.to_owned();
        for change in changes.iter().rev() {
            text.replace_range(change.span.start..change.span.end, &change.text);
        }
        text
    }

    /// The file after somebody has typed the sign in front of the `|`.
    fn typed(marked: &str) -> String {
        let at = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        let ast = parse(&source, FULL).ast;
        assert!(ast.clean, "{marked}");
        finished_at(&ast, at).map_or(source.clone(), |part| with(&source, &format_part(&ast, part)))
    }

    #[test]
    fn all_changes_together_are_the_formatted_file() {
        for source in [
            "func main() {\n  let a=1 ;\n\n\n\n   if a>1{print( a );}\n}",
            "let all: map<text, list<int>>=[ 1,2 ,\n 3 ];",
            "scene 2d\nentity A{Sprite2D s{color:0xff,size:(1,2)} // last\n}\n",
            "func f(a: int): int {\n    match a { 1 => 2, _ => 3 };\n    return a;\n}\n",
        ] {
            let ast = parse(source, FULL).ast;
            assert_ne!(format(&ast), source);
            assert_eq!(with(source, &changes(&ast)), format(&ast), "{source}");
        }
    }

    #[test]
    fn a_sign_formats_what_it_ends_and_nothing_else() {
        let rest = "func other() { }\nfunc  untidy( ){ print( 1 ); }\n";
        for (before, after) in [
            ("func main() {\nlet a=1;|\n  let b=2;\n}\n", "func main() {\n    let a = 1;\n  let b=2;\n}\n"),
            ("func main() {\n  if a>1{print( a );}|\n  b( );\n}\n", "func main() {\n    if a > 1 { print(a); }\n  b( );\n}\n"),
            ("func main() { let a=1;| b( ); }\n", "func main() { let a = 1; b( ); }\n"),
            ("let all=[ 1,2 ,|3 ];\n", "let all=[ 1,2 ,3 ];\n"),
        ] {
            assert_eq!(typed(&format!("{rest}{before}")), format!("{rest}{after}"));
        }
        assert_eq!(typed("  let a=1;|\n  let b=2;\n"), "let a = 1;\n  let b=2;\n");
        let scene = |entry: &str| format!("scene 2d\nentity A {{\n{entry}\n  layer:ground,\n}}\nentity B{{ layer:ground }}\n");
        assert_eq!(typed(&scene("  position:(1,2),|")), scene("    position: (1, 2),"));
    }

    #[test]
    fn a_selection_is_formatted_alone() {
        let source = "func main() {\n  a( );\n  b( );\n  c( );\n}\n";
        let at = source.find("  b").unwrap();
        let changes = format_part(&parse(source, FULL).ast, Span::new(at, at + "  b( );\n".len()));
        assert_eq!(with(source, &changes), "func main() {\n  a( );\n    b();\n  c( );\n}\n");
    }
}
