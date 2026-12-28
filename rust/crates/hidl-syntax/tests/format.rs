use crate::recovery;

use hidl_syntax::{Ast, ParseOptions, TokenKind as K, format, parse, parse_bytes};
use std::{fs, path::Path};
const FULL: ParseOptions = ParseOptions {
    retain_trivia: true,
};
fn comments(ast: &Ast) -> Vec<(K, &str)> {
    ast.tokens
        .iter()
        .filter(|t| matches!(t.kind, K::BlockComment | K::DocComment | K::Comment))
        .map(|t| (t.kind, t.span.text(ast.source()).unwrap()))
        .collect()
}
fn check(id: &str, src: &str) -> String {
    let full = parse(src, FULL);
    let result = format(&full.ast);
    assert_eq!(
        result,
        format(&parse(src, ParseOptions::default()).ast),
        "{id} compact"
    );
    if !full.errors.is_empty() {
        assert_eq!(src, result, "{id} recovery");
        return result;
    }
    let after = parse(&result, FULL);
    let padded = format!("{}  \r\n  ", src);
    assert_eq!(
        format(&parse(&padded, FULL).ast),
        result,
        "{id} noncanonical whitespace or fallback"
    );
    assert!(after.errors.is_empty(), "{id}: {:?}", after.errors);
    assert_eq!(format(&after.ast), result, "{id} not stable");
    assert_eq!(comments(&full.ast), comments(&after.ast), "{id} comments");
    assert_eq!(
        full.ast.nodes.len(),
        after.ast.nodes.len(),
        "{id} node count"
    );
    for (i, (a, b)) in full.ast.nodes.iter().zip(&after.ast.nodes).enumerate() {
        assert_eq!(
            (a.kind, &a.children),
            (b.kind, &b.children),
            "{id} node {i}"
        );
        if a.name.is_some() {
            assert_eq!(
                full.ast.documentation(i, src),
                after.ast.documentation(i, &result),
                "{id} docs {i}"
            );
        }
        if a.children.is_empty() {
            let tokens = |tree: &Ast, span| {
                tree.tokens_in(span)
                    .iter()
                    .filter(|t| !t.kind.is_trivia())
                    .map(|t| t.span.text(tree.source()).unwrap().to_owned())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                tokens(&full.ast, a.span),
                tokens(&after.ast, b.span),
                "{id} leaf {i}"
            );
        }
    }
    if !src.trim().is_empty() {
        assert!(result.ends_with('\n'), "{id} missing newline: {result}");
    }
    result
}

#[test]
fn both_sides_of_a_try_are_laid_out_as_those_of_an_if() {
    let written = "func f() {\n    try {\n        g();\n    } catch (error) {\n        throw error;\n    }\n    let x = try g() catch (error) [error.line];\n    \
                   let y = try {\n        g()\n    } else {\n        throw \"no\";\n    };\n    throw $\"{x} {y}\";\n}\n";
    assert_eq!(check("try", written), written);
    let close = "func f() { let x = try g()catch(error)[error.line]; let y = try g()catch(error)(1, 2); throw[x]; }";
    let spaced = check("try close", close);
    assert!(spaced.contains("try g() catch (error) [error.line];") && spaced.contains("catch (error) (1, 2);") && spaced.contains("throw [x];"), "{spaced}");
}

#[test]
fn canonical_comments_types_interpolation_and_control_flow() {
    let src = "\u{feff}/// Count\r\n@range(0,4)\r\nfunc count(xs:list<int>,a:int):int{let s=$\"x:{a+1}\";// keep\r\nif(a>0){return -a;}else{return xs[^1];}}";
    assert_eq!(
        check("function", src),
        "\u{feff}/// Count\n@range(0, 4)\nfunc count(xs: list<int>, a: int): int {\n    let s = $\"x:{a+1}\"; // keep\n    if (a > 0) { return -a; } else { return xs[^1]; }\n}\n"
    );
    assert_eq!(
        check("separate", "/// next\n\nlet x=1;"),
        "/// next\n\nlet x = 1;\n"
    );
    assert_eq!(
        check("block", "let x=/*one\r\n  two*/3;"),
        "let x = /*one\r\n  two*/ 3;\n"
    );
    assert_eq!(
        check("declaration", "let a:map<text,list<int>>={};"),
        "let a: map<text, list<int>> = {};\n"
    );
    assert_eq!(
        check("list", "let xs:list<int>=[1,2];let n=xs[1..^1];"),
        "let xs: list<int> = [1, 2];\nlet n = xs[1..^1];\n"
    );
    assert_eq!(
        check("limits", "var a:int in 0  to(n)=3;var b:float  in 0.. =5;func f(n:int?in 0..9=1):int in 1 to 9=>n;"),
        "var a: int in 0 to (n) = 3;\nvar b: float in 0.. = 5;\nfunc f(n: int? in 0..9 = 1): int in 1 to 9 => n;\n"
    );
    assert_eq!(
        check("alias", "type  Percent=int in 0 to 100;type Grid=list<list<int>>;// a rule\ntype Rule=func(int) :bool;"),
        "type Percent = int in 0 to 100;\ntype Grid = list<list<int>>; // a rule\ntype Rule = func(int): bool;\n"
    );
    assert_eq!(
        check("range", "func f(){for i in 1  to(n){g(xs[1 to^1],xs[-1  to  2]);}let a=n in 0..(grid.length/cols);}"),
        "func f() {\n    for i in 1 to (n) { g(xs[1 to ^1], xs[-1 to 2]); }\n    let a = n in 0..(grid.length / cols);\n}\n"
    );
    let rules = "func heal(health: int in 0 to 30, by: int): int\n    requires by > 0\n    requires (health > 0 || by > 3) when !(by == 9)\n    ensures result >= old(health)\n{\n    return min(health + by, 30);\n}\n\nfunc half(n: int): int\n    requires n % 2 == 0\n    => n / 2;\n\nstruct Span {\n    from: int,\n    to: int,\n\n    invariant from <= to,\n}\n\nclass Door {\n    var is_open = false;\n    invariant [1][0] == 1;\n    static func one(n: int): int\n        requires n > 0\n    {\n        return 1;\n    }\n}\n";
    assert_eq!(
        check(
            "rules",
            "func heal(health:int in 0 to 30,by:int):int requires by>0 requires(health>0||by>3)when!(by==9) ensures result>=old(health){\nreturn min(health+by,30);}\n\nfunc half(n:int):int requires n%2==0=>n/2;\n\nstruct Span{from:int,to:int,\n\ninvariant from<=to}\n\nclass Door{var is_open=false;invariant[1][0]==1;static func one(n:int):int requires n>0{\nreturn 1;}}"
        ),
        rules
    );
    assert_eq!(check("rules again", rules), rules);
    let long = "func reach(from: ivec2, to: ivec2)\n    requires from.x >= 0 && from.y >= 0\n        && to.x >= 0\n{\n    go();\n}\n";
    assert_eq!(check("long rule", long), long);
    assert_eq!(check("one member", "class A{func f(n:int) requires n>0{}}"), "class A {\n    func f(n: int)\n        requires n > 0\n    {}\n}\n");
    assert_eq!(
        check("test", "test  \"a gate\"{assert(a+b)*2==c;assert a ,\"why\";assert!b;assert[1]==c;}\n@scene(scenes.Yard)\ntest \"two\"(n:int in 1 to 6){}"),
        "test \"a gate\" {\n    assert (a + b) * 2 == c;\n    assert a, \"why\";\n    assert !b;\n    assert [1] == c;\n}\n@scene(scenes.Yard)\ntest \"two\" (n: int in 1 to 6) {}\n"
    );
    assert_eq!(check("condition", "let x=a?b:c;"), "let x = a ? b : c;\n");
    assert_eq!(
        check("greater than a bracket", "func f<T>(a:T):T=>a;let b=Buffer<f32>(4);let x=a>(c?1:2)&&d<(4);"),
        "func f<T>(a: T): T => a;\nlet b = Buffer<f32>(4);\nlet x = a > (c ? 1 : 2) && d < (4);\n"
    );
    assert_eq!(check("empty", "   "), "");
}

/// What the author put on lines of its own stays there.
#[test]
fn empty_lines_and_lists_over_several_lines_stay() {
    let source = r#"namespace A;
import { a,
  b } from "x";


let one = 1;

// note
let grid: list<int> = [
  0, 1, 2,

    3, 4, 5
];
let sum = grid.map((x) => x + 1)
  .filter((x) => {
     x > 2 })
  .length;
enum Mood { calm, angry }
union Long {
  calm, angry(how: int)
}
class A(h: int) { var hp: int = h; func a(): int { this.hp }

  @export
  func b() { return; } }
func f(a: int,
   b: Foe?): int {

  if (a > 1
     && b != null) return 3;
  let p = P { x: 1.0, y: 2.0 };
  let q = P {
     x: 1.0, // first
     y: 2.0 };
  call(a, {
    x: 1
  });
  let s = a > 1
    ? 2
    : -3;
  foo(
    a, // one
    -b
  );

}
"#;
    let expected = r#"namespace A;
import {
    a,
    b,
} from "x";

let one = 1;

// note
let grid: list<int> = [
    0, 1, 2,

    3, 4, 5,
];
let sum = grid.map((x) => x + 1)
    .filter((x) => {
        x > 2
    })
    .length;
enum Mood { calm, angry }
union Long {
    calm,
    angry(how: int),
}
class A(h: int) {
    var hp: int = h;
    func a(): int { this.hp }

    @export
    func b() { return; }
}
func f(a: int,
    b: Foe?): int {
    if (a > 1
        && b != null) return 3;
    let p = P { x: 1.0, y: 2.0 };
    let q = P {
        x: 1.0, // first
        y: 2.0,
    };
    call(a, {
        x: 1,
    });
    let s = a > 1
        ? 2
        : -3;
    foo(
        a, // one
        -b
    );
}
"#;
    assert_eq!(check("lines", source), expected);
}

#[test]
fn a_function_that_begins_as_a_task_is_no_call() {
    let written = "async func walk() { await 1fr; }\nlet a = async(n: int) => n * 2;\nlet b = thread  (n) => n;\nlet c = async(3);\n";
    let wanted = "async func walk() { await 1fr; }\nlet a = async (n: int) => n * 2;\nlet b = thread (n) => n;\nlet c = async(3);\n";
    assert_eq!(check("async", written), wanted);
}

#[test]
fn what_runs_once_is_laid_out_like_an_if() {
    let written = "once  func boil(){g();}\nfunc f(){once (a){b();}when(a||c)&&d{b();}\nwhen a  { b(); }\nonce(a);when(a);let g=match h{landed(n) when n>1=>1,landed(n) when(n>1||a)=>2,_=>3};}\n";
    let wanted = "once func boil() { g(); }\nfunc f() {\n    once (a) { b(); }\n    when (a || c) && d { b(); }\n    when a { b(); }\n    once(a);\n    when(a);\n    let g = match h { landed(n) when n > 1 => 1, landed(n) when (n > 1 || a) => 2, _ => 3 };\n}\n";
    assert_eq!(check("once", written), wanted);
}

#[test]
fn a_hook_for_a_variable_is_laid_out_like_the_others() {
    let written = "behaviour A{var health:int=1;on  change health( old ){f(old);}\non change\nspeed{g();h();}}\n";
    let wanted = "behaviour A {\n    var health: int = 1;\n    on change health(old) { f(old); }\n    on change speed {\n        g();\n        h();\n    }\n}\n";
    assert_eq!(check("change", written), wanted);
}

#[test]
fn structure_and_declarations() {
    let src = "struct Pair<A,B>{/// trailing\n first:A,\n/// second\nsecond:B,}let x=Pair{first:1,second:2};";
    assert_eq!(
        check("shape", src),
        "struct Pair<A, B> { /// trailing\n    first: A,\n    /// second\n    second: B,\n}\nlet x = Pair { first: 1, second: 2 };\n"
    );
    assert_eq!(
        check(
            "functions of a struct",
            "struct P{x:int,func a():int=>x;func b(){let m:map<text,P> ={a:P{x:1}};}}"
        ),
        "struct P {\n    x: int,\n    func a(): int => x;\n    func b() { let m: map<text, P> = { a: P { x: 1 } }; }\n}\n"
    );
    assert_eq!(
        check("types", "func f(){let m:map<text,int> ={a:1};m[\"b\"]=2;}"),
        "func f() {\n    let m: map<text, int> = { a: 1 };\n    m[\"b\"] = 2;\n}\n"
    );
    assert_eq!(
        check("table", "let t=table{|a|b||1|2|};"),
        "let t = table {\n    | a | b |\n    | 1 | 2 |\n};\n"
    );
    assert_eq!(
        check("import", "import{x,y}from \"p.hor\";"),
        "import { x, y } from \"p.hor\";\n"
    );
}

#[test]
fn corpus() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/spec/v1");
    for row in include_str!("../../../../docs/spec/v1/cases.tsv").lines().skip(1) {
        let cells: Vec<_> = row.split('\t').collect();
        match cells[8] {
            "@" => check(cells[2], &fs::read_to_string(dir.join(format!("examples/{}.hor", cells[2]))).unwrap()),
            source => check(cells[2], source),
        };
    }
    for case in recovery::cases() {
        let file = hidl_syntax::formatter::format_bytes(&case.source);
        if let Ok(src) = std::str::from_utf8(&case.source) {
            assert_eq!(file.unwrap(), check(case.id, src));
        } else {
            assert!(file.is_err());
            assert_eq!(parse_bytes(&case.source, FULL).errors[0].code, "L001");
        }
    }
    let harness = dir.join("../../../rust/tests/conformance");
    check(
        "library",
        &fs::read_to_string(harness.join("support/library.hor")).unwrap(),
    );
}

#[test]
fn scenes_and_prefabs_get_a_comma_after_every_entry() {
    let source = "scene 3d\nentity Hero:\"prefabs/player.prefab.hor\"{position:(0,1,0)}\nentity  \"My Thing\"{ \"Left Arm\" . position :(1,0,0),\n remove  \"Old Hat\" }";
    let expected = "scene 3d\nentity Hero: \"prefabs/player.prefab.hor\" { position: (0, 1, 0) }\nentity \"My Thing\" {\n    \"Left Arm\".position: (1, 0, 0),\n    remove \"Old Hat\",\n}\n";
    assert_eq!(check("quoted names", source), expected);

    let source = "prefab 2d\nnamespace  game.player ;\nentity Hero{position:(0,1)}";
    let expected = "prefab 2d\nnamespace game.player;\nentity Hero { position: (0, 1) }\n";
    assert_eq!(check("namespace", source), expected);

    // Children are neighbours like all others, entities beside each other in no brackets are declarations.
    let source = "prefab 3d\nentity A : prefabs.b { position: (0, 1, 0), tag: x,\n  B b { shape: box, size: (1, 2, 1) },\n  entity C {},\n  b.mass: 2,\n b.more: { of: 1 } } entity D {}";
    let once = check("world", source);
    let expected = "prefab 3d\nentity A: prefabs.b {\n    position: (0, 1, 0),\n    tag: x,\n    B b {\n        shape: box,\n        size: (1, 2, 1),\n    },\n    entity C {},\n    b.mass: 2,\n    b.more: { of: 1 },\n}\nentity D {}\n";
    assert_eq!(once, expected);
    assert_eq!(once, check("world twice", &once));
    let kinds = |s: &str| parse(s, FULL).ast.nodes.iter().map(|n| n.kind).collect::<Vec<_>>();
    assert_eq!(kinds(source), kinds(&once));
}

#[test]
fn comments_and_empty_lines_of_a_scene_stay() {
    let source = "// The first level.\n\nscene 2d\n\n\n/// Who plays.\nentity Hero {\n\n  position: (0, 1), // on the floor\n  // Behind everything.\n  layer: back /* for now */, tag: player,\n\n  Body body { a: 1 }\n  // Nothing more.\n}\n\n// The end.\n";
    let expected = "// The first level.\n\nscene 2d\n\n/// Who plays.\nentity Hero {\n    position: (0, 1), // on the floor\n    // Behind everything.\n    layer: back, /* for now */\n    tag: player,\n\n    Body body { a: 1 },\n    // Nothing more.\n}\n\n// The end.\n";
    let once = check("comments", source);
    assert_eq!(once, expected);
    assert_eq!(once, check("comments twice", &once));
}

#[test]
fn a_block_comment_on_its_own_line_stays_there() {
    let kept = [
        ("component", "component Door {\n    /* later */\n    speed: float = 1,\n    /* and this */\n    open: bool = false,\n}\n"),
        ("entity", "scene Yard {\n    /* the only one */\n    entity Door {\n        /* later */\n        rotation: 90deg,\n\n        /* two\n           lines */\n        position: (0, 1),\n    },\n}\n"),
        ("object", "let a = new {\n    /* one */\n    b: 1,\n    /* two */\n    c: 2,\n};\n"),
        ("list", "let xs = [\n    /* first */\n    1,\n    /* second */\n    2,\n];\n"),
        ("function", "/* above */\nfunc f() {\n    /* first */\n    g();\n    /* second */\n    h();\n    /* nothing more */\n}\n"),
        // One in front of something on the same line belongs to it.
        ("beside", "let xs = [\n    /* first */ 1,\n    2, /* behind */\n    3,\n];\n\nfunc f() {\n    /* now */ g();\n    let a = /* one */ 1;\n}\n"),
    ];
    for (id, source) in kept {
        assert_eq!(check(id, source), source, "{id}");
    }
}

#[test]
fn a_statement_has_its_line_and_stays_in_one() {
    let pairs = "func f(xs: list<int>) {\n    for i, x in xs { print(i); }\n    for i, x in xs {\n        print(x);\n    }\n}\n";
    assert_eq!(check("pairs", pairs), pairs);
    assert_eq!(check("pairs over two lines", &pairs.replace("i, x", "i,\n x")), pairs);

    // `from`, `(` and `[` may also go on behind a brace, but not at the start of a statement.
    let words = "func f(a: bool) {\n    var from = 0;\n    var to = 1;\n    if a { from = 2; }\n    from = 3;\n    if a { to = 2; }\n    (from + to).show();\n    if a { to = 3; }\n    [from].clear();\n}\n";
    assert_eq!(check("words", words), words);

    // A `match` ends with its brace as an `if` does. At the end of a block the `;` stays, since it says that nothing
    // comes out of the block.
    let arms = "{ 1 => f(), _ => g() }";
    let bare = format!("match a {arms}\n(a ?? b).show();\nfunc h() {{\n    match a {arms}\n    -a;\n    let c = match a {arms};\n    match a {arms};\n}}\nmatch a {arms}\n");
    let ended = bare.replace("}\n(a", "};\n(a").replace("}\n    -a", "}; -a").replace("}\nmatch", "} match");
    assert_eq!(check("match", &bare), bare);
    assert_eq!(check("match with a semicolon", &format!("{};\n", ended.trim_end())), bare);

    let choice = "let p = a\n    ? P { x: 1 }\n    : P { x: 2 };\n";
    assert_eq!(check("choice", choice), choice);
}

/// A line of more than 120 letters goes over several, broken at the loosest place it has, and again if that isn't enough.
#[test]
fn a_line_that_is_too_long_is_broken() {
    let long = "a_name_of_thirty_letters_or_so";
    let of = |inner: &str| format!("func f() {{\n    {inner}\n}}\n");
    for (id, line, broken) in [
        (
            "object",
            format!("found.push({{ message: core.text.trim({long}), line: at + 1, column: {long} + 1, severity: warning }});"),
            format!(
                "found.push({{\n        message: core.text.trim({long}),\n        line: at + 1,\n        column: {long} + 1,\n        severity: warning,\n    }});"
            ),
        ),
        (
            "last argument",
            format!("place(1, {{ first: {long}, second: {long}, third: {long}, fourth: 4 }});"),
            format!("place(1, {{\n        first: {long},\n        second: {long},\n        third: {long},\n        fourth: 4,\n    }});"),
        ),
        (
            "arguments",
            format!("let x = place({long}, {long}, {long}, {long}(1, 2));"),
            format!("let x = place(\n        {long},\n        {long},\n        {long},\n        {long}(1, 2)\n    );"),
        ),
        (
            "condition",
            format!("if {long} > 1 && {long} < 2 || {long} && {long} {{ go(); stop(); }}"),
            format!("if {long} > 1 && {long} < 2\n            || {long} && {long} {{\n        go();\n        stop();\n    }}"),
        ),
        (
            "condition in brackets",
            format!("if ({long} > 1 || {long}(1, 2) < 2 || {long} == {long}) {{ go(); stop(); }}"),
            format!("if ({long} > 1\n            || {long}(1, 2) < 2\n            || {long} == {long}) {{\n        go();\n        stop();\n    }}"),
        ),
        (
            "choice",
            format!("let x = {long} && {long} ? {long}(1, 2) : {long} + 1;"),
            format!("let x = {long} && {long}\n        ? {long}(1, 2)\n        : {long} + 1;"),
        ),
        (
            "calls",
            format!("let x = {long}.filter(x => x > 1).map(x => x * {long}).take({long}).first();"),
            format!("let x = {long}.filter(x => x > 1)\n        .map(x => x * {long})\n        .take({long})\n        .first();"),
        ),
        (
            "sum",
            format!("let x = \"{long}\" + {long}(1) + \"{long}\" + {long};"),
            format!("let x = \"{long}\"\n        + {long}(1)\n        + \"{long}\"\n        + {long};"),
        ),
        (
            "block",
            format!("if {long} > 1 {{ return place({long}, {long}, {long}); }}"),
            format!("if {long} > 1 {{\n        return place({long}, {long}, {long});\n    }}"),
        ),
    ] {
        assert_eq!(check(id, &of(&line)), of(&broken), "{id}");
    }
    let header = format!("func place(first: {long}, second: {long}, third: {long}, last: bool): int {{ return 1; }}\n");
    let lines = format!("func place(\n    first: {long},\n    second: {long},\n    third: {long},\n    last: bool\n): int {{\n    return 1;\n}}\n");
    assert_eq!(check("header", &header), lines);
}

/// Numbers and other short items share their lines, as many as fit.
#[test]
fn a_long_list_of_short_items_fills_its_lines() {
    let items: Vec<_> = (1000..1040).map(|item| item.to_string()).collect();
    let lines: Vec<_> = items.chunks(18).map(|line| line.join(", ")).collect();
    let source = format!("func f() {{\n    let all = [{}];\n}}\n", items.join(", "));
    assert_eq!(check("numbers", &source), format!("func f() {{\n    let all = [\n        {},\n    ];\n}}\n", lines.join(",\n        ")));
    let points = vec!["(1, 2.5)"; 20].join(", ");
    let scene = check("scene", &format!("scene 2d\nentity A {{ Way way {{ points: [{points}], speed: 2 }} }}\n"));
    assert!(scene.lines().all(|line| line.len() <= 120) && scene.lines().count() < 12, "{scene}");
}

/// Neither a text nor a comment can be broken, and what stands in a text is no place for it either.
#[test]
fn what_cannot_be_broken_stays_in_one_line() {
    let long = "a name and more words, ".repeat(6);
    for line in [
        format!("println(\"{long}\");"),
        format!("println($\"{long}{{core.math.max(1, 2)}}\");"),
        format!("go(1, 2); // {long}"),
        format!("// {long}"),
    ] {
        let source = format!("func f() {{\n    {line}\n}}\n");
        assert_eq!(check("stays", &source), source);
    }
}

/// `1, 2 => …` is one arm, and the word behind an `@` keeps its bracket, `if` as well.
#[test]
fn an_arm_with_several_cases_and_an_annotation_stay_together() {
    let arms = "func f(n: int): text => match n {\n    1, 2 => \"few\",\n    3, 4, 5 when n > 3 => \"some\",\n    _ => \"many\",\n};\n";
    assert_eq!(check("arms", arms), arms);
    let apart = arms.replace("1, 2", "1,\n    2").replace("3, 4, 5", "3,4,\n    5");
    assert_eq!(check("arms apart", &apart), arms);
    for on in ["\n", " "] {
        let only = format!("@if(config.cheats){on}func f(): int => 1;\n");
        assert_eq!(check("if", &only), only);
        assert_eq!(check("if apart", &only.replace("@if(", "@if (")), only);
    }
    let plain = "func f() {\n    if (a || b) && c { g(); }\n}\n";
    assert_eq!(check("plain if", plain), plain);
}

/// The comma between the names of a loop ends no entry of a layout.
#[test]
fn a_loop_with_two_names_stays_in_one_line_of_a_layout() {
    let layout = "layout for Notebook\nstack main {\n    for i, note in notes {\n        label { text: note.title },\n        label { text: $\"{i}\" },\n    },\n}\n";
    assert_eq!(check("loop", layout), layout);
}
