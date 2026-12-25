//! The texts that were read a moment ago, with what the parser made of them.
//!
//! A command looks at a project more than once before the program is there, and somebody who saves a script changes
//! one file of many. So a text that is the same as before isn't read again.

use hidl_syntax::{ParseOptions, ParseResult, parse};
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// How many rounds a text stays without being asked for.
const ROUNDS: u64 = 4;
/// From how many bytes on more than one core is worth it.
const ENOUGH: usize = 64 << 10;

#[derive(Default)]
struct Known {
    round: u64,
    /// By the hash of the text, with the round it was asked for last. The tree has the text itself.
    texts: HashMap<u64, (u64, ParseResult)>,
}

/// How many texts that were asked for one by one make a round.
const SINGLE: u64 = 64;
static ASKED: AtomicU64 = AtomicU64::new(0);
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Reads all of `texts`, in their order. This is a round.
pub(crate) fn all(texts: &[&str]) -> Vec<ParseResult> {
    read(texts, 1)
}

/// Reads a single text between two rounds. Many of them in a row are a round too, or an editor that asks for nothing
/// else would keep every text there ever was.
pub(crate) fn one(text: &str) -> Option<ParseResult> {
    let asked = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    read(&[text], u64::from(asked.is_multiple_of(SINGLE))).pop()
}

fn read(texts: &[&str], rounds: u64) -> Vec<ParseResult> {
    let hashes: Vec<_> = texts.iter().map(|text| hash(text)).collect();
    let mut found: Vec<Option<ParseResult>> = {
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let known = known.get_or_insert_default();
        known.round += rounds;
        let round = known.round;
        let of = |(hash, text): (&u64, &&str)| {
            let (last, parsed) = known.texts.get_mut(hash)?;
            *last = round;
            (parsed.ast.source() == *text).then(|| parsed.clone())
        };
        hashes.iter().zip(texts).map(of).collect()
    };
    let missing: usize = found
        .iter()
        .zip(texts)
        .filter(|(found, _)| found.is_none())
        .map(|(_, text)| text.len())
        .sum();
    let read = |(found, text): (&mut Option<ParseResult>, &&str)| {
        found.get_or_insert_with(|| parse(text, ParseOptions::default()));
    };
    if missing < ENOUGH {
        found.iter_mut().zip(texts).for_each(read);
    } else {
        found.par_iter_mut().zip(texts).for_each(read);
    }
    let found: Vec<_> = found.into_iter().flatten().collect();
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let known = known.get_or_insert_default();
    let round = known.round;
    known.texts.extend(
        hashes
            .into_iter()
            .zip(found.iter().map(|parsed| (round, parsed.clone()))),
    );
    known.texts.retain(|_, (last, _)| *last + ROUNDS > round);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_text_is_read_once_while_it_is_the_same() {
        let first = all(&["let only_here = 1;", "let only_here = 2;"]);
        let second = all(&["let only_here = 3;", "let only_here = 2;"]);
        assert!(Arc::ptr_eq(&first[1].ast, &second[1].ast));
        assert_eq!(second[0].ast.source(), "let only_here = 3;");
    }
    #[test]
    fn many_texts_keep_their_order() {
        let texts: Vec<_> = (0..200)
            .map(|n| format!("let name{n} = {n};").repeat(40))
            .collect();
        let texts: Vec<_> = texts.iter().map(String::as_str).collect();
        let read = all(&texts);
        assert!(
            read.iter()
                .zip(&texts)
                .all(|(read, text)| read.ast.source() == *text)
        );
    }
}
