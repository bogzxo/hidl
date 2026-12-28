//! What a project is called, and the plain word that its files and its code get from that.
//!
//! The name is a text for people. A file and a namespace take less, so both have a word that is made here. An editor asks the
//! same functions, or a project would get another word there than from `hidl new`.

use heck::ToKebabCase;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// The words for a name in which nothing is written with Latin letters or numbers.
const NAMELESS: [&str; 2] = ["my", "project"];

/// Why no project can be called `name`. Any other stands in double quotes as it is.
pub fn wrong_name(name: &str) -> Option<String> {
    if name.chars().all(|c| c.is_whitespace() || is_joiner(c)) {
        return Some("Project name is empty".into());
    }
    if name.contains(is_unseen) {
        return Some("Project names can't contain invisible characters".into());
    }
    let wrong = name.chars().find(|c| r#"/\:*?"<>|"#.contains(*c))?;
    Some(format!("Project names can't contain '{wrong}'"))
}

/// Persian and many languages of India need them between letters, and emojis are put together with them.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

/// Also what turns the direction of the text around, since a name could then look like another one.
fn is_unseen(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Whether Windows takes it for a device and makes no file of this name.
pub fn is_device(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    let numbered = |of: &str| word.strip_prefix(of).is_some_and(|n| matches!(n.as_bytes(), [b'0'..=b'9']));
    ["con", "prn", "aux", "nul"].contains(&word.as_str()) || numbered("com") || numbered("lpt")
}

/// The word for the files of a project called `name`, if there is one in it. That is the name where a file can have it, and
/// `AdasYard` for `Ada's Yard`.
pub fn word_in(name: &str) -> Option<String> {
    let name = name.trim();
    let is_plain = name.contains(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if is_plain && !is_device(name) {
        return Some(name.into());
    }
    let word = joined(&words_in(name));
    match is_device(&word) {
        true => Some(format!("My{word}")),
        false => (!word.is_empty()).then_some(word),
    }
}

/// The same, with `MyProject` for a name that has no word in it.
pub fn word_of(name: &str) -> String {
    word_in(name).unwrap_or_else(|| joined(&NAMELESS))
}

/// The namespace of a project called `name`, `CoinRun` for `coin-run`. The word of its files gives the same one.
pub fn namespace_of(name: &str) -> String {
    let word = joined(&words_in(&word_of(name)));
    match word.starts_with(|c: char| c.is_ascii_digit()) {
        true => format!("My{word}"),
        false => word,
    }
}

/// The words of a name in small letters from a to z and numbers, `ada` and `yard` for `AdaYard`.
pub fn words_in(name: &str) -> Vec<String> {
    latin(name).to_kebab_case().split('-').filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn joined(words: &[impl AsRef<str>]) -> String {
    let begin = |word: &str| word[..1].to_ascii_uppercase() + &word[1..];
    words.iter().map(|word| begin(word.as_ref())).collect()
}

/// The name in the letters from a to z. What stands together stays together, so `Ada's` is `Adas` and `é` is `e`.
fn latin(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.nfd() {
        match c {
            '\'' | '\u{2018}' | '\u{2019}' | '\u{2bc}' => {}
            _ if c.is_ascii() => out.push(c),
            _ if is_combining_mark(c) => {}
            // Those that can't be taken apart into a letter and its mark.
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'Æ' => out.push_str("Ae"),
            'œ' => out.push_str("oe"),
            'Œ' => out.push_str("Oe"),
            'ø' => out.push('o'),
            'Ø' => out.push('O'),
            'ł' => out.push('l'),
            'Ł' => out.push('L'),
            'đ' | 'ð' => out.push('d'),
            'Đ' | 'Ð' => out.push('D'),
            'þ' => out.push_str("th"),
            'Þ' => out.push_str("Th"),
            'ı' => out.push('i'),
            _ => out.push(' '),
        }
    }
    out
}
