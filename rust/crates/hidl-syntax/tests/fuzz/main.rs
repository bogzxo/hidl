//! Deterministic fuzz tests. `HIDL_FUZZ_CASES` sets the number of cases, `HIDL_FUZZ_SEED` another seed.
//!
//! The program never takes more than 1 GB, so an input that makes the parser allocate without end can't fill the memory or the page file of
//! a computer. It names the input that takes too much memory or too long, and ends.
use cap::Cap;
use hidl_syntax::{Document, EditError, ParseOptions, TokenKind, lex, parse, parse_bytes};
use std::alloc::System;
use std::io::Write;
use std::sync::{Mutex, Once};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

const MOST: usize = 1 << 30;
#[global_allocator]
static MEMORY: Cap<System> = Cap::new(System, MOST);
/// The input that each test has at work, and since when.
static NOW: Mutex<Vec<(ThreadId, String, Instant)>> = Mutex::new(Vec::new());

/// Every input goes through here.
fn watched<T>(src: &str, work: impl FnOnce() -> T) -> T {
    static WATCH: Once = Once::new();
    if cfg!(miri) {
        return work();
    }
    WATCH.call_once(|| {
        std::thread::spawn(watch);
    });
    let own = std::thread::current().id();
    NOW.lock().unwrap().push((own, src.to_owned(), Instant::now()));
    let done = work();
    NOW.lock().unwrap().retain(|(id, ..)| *id != own);
    done
}

fn watch() {
    loop {
        std::thread::sleep(Duration::from_millis(1));
        let now = NOW.lock().unwrap();
        let what = if MEMORY.allocated() > MOST / 4 {
            "The parser takes too much memory"
        } else if now.iter().any(|(_, _, since)| since.elapsed() > Duration::from_secs(20)) {
            "The parser takes more than 20 seconds"
        } else {
            continue;
        };
        for (_, src, since) in &*now {
            // Not `eprintln`, which the tests keep until they end.
            let _ = writeln!(std::io::stderr(), "{what}, {} ms at work on {src:?}", since.elapsed().as_millis());
        }
        std::process::exit(101);
    }
}

const FULL: ParseOptions = ParseOptions {
    retain_trivia: true,
};
struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % n
    }
    fn atom(&mut self) -> &'static str {
        const CHUNKS: &[&str] = &[
            "",
            "let ",
            "var ",
            "const ",
            "class ",
            "func ",
            "shape ",
            "union ",
            "table ",
            "new ",
            "layout ",
            "return ",
            "if ",
            "else ",
            "in ",
            "@preview ",
            "@if(a) ",
            "switch ",
            "when ",
            "=>",
            "<=>",
            "[",
            "]",
            "(",
            ")",
            "{",
            "}",
            ";",
            "?",
            "?.",
            "??",
            "||",
            "|",
            ".",
            "..",
            "to",
            "...",
            "->",
            "=",
            "==",
            "/",
            "*",
            "//",
            "/*",
            "*/",
            "\\",
            "\\u{",
            "$\"",
            "\"",
            "$",
            "@",
            "\x60",
            "3em",
            "0x",
            "1..4",
            "1e-",
            "x",
            " ",
            ":",
            ",",
            "<",
            ">",
            "\n",
            "\r\n",
            "\r",
            "\t",
            "雪",
            "🦀",
            "\0",
            "\u{feff}",
            "#",
            "!",
            "%",
            "for ",
            "await ",
            "as ",
            "try ",
            "foo",
            "using ",
            "namespace ",
            "version ",
        ];
        CHUNKS[self.next(CHUNKS.len())]
    }
}

fn exercise(src: &str) {
    let result = watched(src, || parse(src, FULL));
    let mut cursor = 0;
    for t in &result.ast.tokens {
        assert_eq!(t.span.start, cursor, "{src:?}");
        assert!(t.span.text(src).is_some());
        assert!(t.kind == TokenKind::Eof || t.span.start < t.span.end);
        cursor = t.span.end;
    }
    assert_eq!(cursor, src.len());
    for (index, node) in result.ast.nodes.iter().enumerate() {
        assert!(node.span.text(src).is_some(), "{src:?}: {node:?}");
        for &child in &node.children {
            assert!(child < index);
            let span = result.ast.nodes[child].span;
            assert!(
                node.span.start <= span.start && span.end <= node.span.end,
                "{src:?}: {node:?} contains {span:?}"
            );
        }
    }
    for d in result.errors {
        assert!(d.span.text(src).is_some(), "{src:?}: {d:?}");
        for s in d.related() {
            assert!(s.text(src).is_some(), "{src:?}: {d:?}");
        }
    }
}

#[test]
fn fuzz_arbitrary_bytes_and_grammar_fragments() {
    let seed = std::env::var("HIDL_FUZZ_SEED").map_or(0x1f12_65ff_cafe, |s| s.parse().unwrap());
    assert_ne!(seed, 0, "zero gives only zeros");
    let mut rng = Rng(seed);
    let n = if cfg!(miri) {
        10
    } else {
        std::env::var("HIDL_FUZZ_CASES")
            .map(|s| s.parse().unwrap())
            .unwrap_or(10_000)
    };
    for _ in 0..n {
        let mut src = String::new();
        for _ in 0..rng.next(70) {
            src.push_str(rng.atom());
        }
        exercise(&src);
        let bytes: Vec<u8> = (0..rng.next(80)).map(|_| rng.next(256) as u8).collect();
        let _ = watched(&String::from_utf8_lossy(&bytes), || parse_bytes(&bytes, FULL));
    }
}

/// The quote that ends a text over several lines stands in a value of the next text, which is open as well.
#[test]
fn a_text_over_lines_ends_in_an_open_value() {
    for src in ["\"\n$\"{\"const\n\"", "\"\"\"\n$\"{\"\"\"const\n\"\"\"", "\"\n\"\"\"const\n\"", "$\"\"\"a\nb\n\"\"\"", "$\"\"\"a\n$\"b\"\"\"c\n\""] {
        exercise(src);
    }
}

/// A word of the language where a member begins once made the parser stand still and take all memory.
#[test]
fn a_word_of_the_language_is_no_member() {
    for src in ["class{\nelse=>", "class C {\n    else => 1;\n}", "struct S {\n    return => 1,\n}", "class{\nelse=>\nif=>\nin=>\n}"] {
        exercise(src);
    }
}

/// Every two words behind the beginning of everything that has a loop of its own.
#[test]
fn nothing_stands_still() {
    const PLACES: &[&str] = &[
        "", "class C {\n", "struct S {\n", "behaviour B {\n", "enum E {\n", "union U {\n", "interface I {\n", "extend int {\n", "component C {\n",
        "func f() {\n", "func f(", "func f<", "func f()\n", "func f(): int\nrequires ", "table T {\n", "table T {\n| a |\n|", "scene 2d {\n",
        "scene 2d {\nentity A {\n", "prefab {\n", "layout\n", "layout\ncomponent {\n", "style {\n", "project {\n", "using ", "using A.{", "import ",
        "let a = ", "let a = x", "let a = x <", "let a = match x {\n", "let a = match x { a ", "let a = f(", "let a = [", "let a = new {", "let a = $\"{",
        "let a = |", "let a: ", "let (", "type T = ", "@a ", "test \"a\" {\n", "for i in ", "if ",
    ];
    const MORE: &[&str] = &[
        "else ", "if ", "while ", "in ", "return ", "throw ", "break ", "continue ", "true ", "null ", "this ", "new ", "catch ", "comptime ", "with ", "ref ",
        "case ", "default ", "match ", "switch ", "when ", "requires ", "ensures ", "invariant ", "assert ", "test ", "on ", "change ", "once ", "static ",
        "open ", "public ", "event ", "thread ", "expects ", "entity ", "settings ", "remove ", "to ", "step ", "not ", "or ", "and ", "is ", "=>", "->", "=",
        "?", "??", ".", "..", "...", "|", "||", "&&", "(", ")", "[", "]", "{", "}", ";", ">=", ">>", "-", "+", "*", "\"a\"", "'", "1", "a",
    ];
    if cfg!(miri) {
        return;
    }
    for place in PLACES {
        for one in MORE {
            for two in MORE {
                exercise(&format!("{place}{one}{two}"));
                exercise(&format!("{place}{one}\n{two}\n}}"));
            }
        }
    }
}

#[test]
fn bounded_depth_and_iterative_chains() {
    let n = if cfg!(miri) { 12 } else { 1500 };
    for atom in [
        "(",
        "[",
        "let v = new { a: ",
        "func f() { ",
        "if(true)",
        "!",
        "x + ",
        "x => ",
        "f(",
        "$\"{",
        "list<",
        "@preview { ",
    ] {
        let src = format!("let a = {}0;", atom.repeat(n));
        exercise(&src);
    }
    exercise(&format!("let a = x{};", "?.x".repeat(n)));
    exercise(&format!(
        "let x: {}int{} = 1;",
        "list<".repeat(n),
        ">".repeat(n)
    ));
}

fn check(doc: &Document) {
    for retain_trivia in [false, true] {
        let opts = ParseOptions { retain_trivia };
        assert_eq!(
            doc.lexed(opts),
            lex(doc.source(), opts),
            "{:?}",
            doc.source()
        );
        assert_eq!(
            doc.parse(opts),
            parse(doc.source(), opts),
            "{:?}",
            doc.source()
        );
    }
}

#[test]
fn incremental_edits_match_fresh_scans() {
    let mut rng = Rng(0x4567_7654);
    let mut doc = Document::new("");
    let mut reference = String::new();
    for i in 0..if cfg!(miri) { 4 } else { 4000 } {
        if i % 100 == 0 {
            reference = String::from(
                "\u{feff}/// text\r\nlet a = 2em;\n/*x\n*/ let line = $\"{f(\n  4, $\"{x}\")}\";\r\nlet b = 0x;\n",
            );
            doc = Document::new(&reference);
        }
        let mut boundaries: Vec<_> = reference.char_indices().map(|(i, _)| i).collect();
        boundaries.push(reference.len());
        let at = rng.next(boundaries.len());
        let range = boundaries[at]..boundaries[(at + rng.next(6)).min(boundaries.len() - 1)];
        let replacement = rng.atom();
        reference.replace_range(range.clone(), replacement);
        watched(&reference, || {
            doc.edit(range, replacement).unwrap();
            assert_eq!(doc.source(), reference);
            check(&doc);
        });
    }
}

#[test]
fn boundary_edits_and_shifted_checkpoints() {
    let mut doc =
        Document::new("\u{feff}x\r\n/* start\n🦀\nend */\nlet s = $\"{\n  12bad\n}\";\nlast");
    for (from, to) in [
        ("x", "新x"),
        ("🦀", "é"),
        ("新", ""),
        ("\r\n", "\r"),
        ("/*", "\n/*"),
        ("/* start", "start"),
        ("start", "/* start"),
        ("\u{feff}", ""),
        ("12bad", "$\"{x}\""),
        ("é", "🦀"),
        ("last", "終"),
        ("終", "last"),
    ] {
        let p = doc.source().find(from).unwrap();
        doc.edit(p..p + from.len(), to).unwrap();
        check(&doc);
    }
    let n = doc.source().len();
    doc.edit(n..n, "name").unwrap();
    check(&doc);
    let p = doc.source().find("lastname").unwrap();
    assert_eq!(doc.edit(p..p + 1, "L").unwrap().rescanned, 1);
    assert_eq!(doc.edit(p..p + 1, "L").unwrap().rescanned, 0);
    check(&doc);
}

#[test]
fn line_cache_resynchronizes_and_rebases_diagnostics() {
    let mut doc = Document::new("head\nabc\nnext\n/* a\nb */\nlet bad = \"\\q\";\n");
    let stats = doc.edit(6..7, "longer").unwrap();
    assert_eq!(
        (stats.reused_prefix, stats.rescanned, stats.reused_suffix),
        (1, 1, 4)
    );
    check(&doc);
    let stats = doc.edit(6..6, "/*").unwrap();
    assert_eq!(stats.rescanned, 4);
    assert_eq!(stats.reused_suffix, 1);
    check(&doc);
    let mut doc = Document::new("x\n\u{feff}let name = \"雪\";\n");
    doc.edit(0..2, "").unwrap();
    check(&doc);
    let old = doc.source().to_string();
    assert_eq!(doc.edit(1..2, "x"), Err(EditError::InvalidRange));
    assert_eq!(doc.source(), old);
}
