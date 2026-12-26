//! Members that belong to a class itself: what is refused, where, and with which words.
use hidl_compiler::{Module, Profile, TypingMode, compile_report};

fn errors(source: &str, mode: TypingMode) -> Vec<(String, String)> {
    let output = compile_report(
        &[Module {
            path: "t.hor",
            source,
        }],
        Profile::Debug,
        mode,
    );
    let errors = output
        .diagnostics
        .into_iter()
        .filter(|d| d.severity.is_error());
    errors
        .map(|d| {
            (
                d.site.span.text(source).unwrap().to_owned(),
                format!("{} {}", d.code, d.message),
            )
        })
        .collect()
}

/// The only error of `source` is at `place` and says `says`.
fn refuses(source: &str, place: &str, says: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked] {
        let found = errors(source, mode);
        let [(at, message)] = &found[..] else {
            panic!("{source}\n{found:?}")
        };
        assert_eq!(at, place, "{source} {message}");
        assert!(message.contains(says), "{source} {message}");
    }
}

use refuses as super_refuses;

fn takes(source: &str) {
    for mode in [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict] {
        assert_eq!(errors(source, mode), [], "{source}");
    }
}

const HERO: &str = "open class Hero(name: text) { public: static let most: int = 3; static var made: int = 0; var hp: int = most;
    static func make(): Hero { made += 1; return Hero(\"Ann\"); } func say(): text => name; }
";

#[test]
fn a_class_and_a_behaviour_can_have_them() {
    takes(&format!(
        "{HERO} let hero: Hero = Hero.make(); let n: int = Hero.most + Hero.made; let say: text = hero.say(); Hero.made = 4; Hero.made += 1;"
    ));
    takes("class A { public: static let first: A = A(); static func get(): A => first; }");
    takes(
        "class A { public: static func same<T>(value: T): T => value; static func more(n: int, by: int = 1): int => n + by; } let a = A.more(2) + A.more(2, 3) + A.more(by: 1, n: 1);",
    );
    takes(
        "behaviour Hero { static var living: int = 0; on ready { living += 1; } on destroy { Hero.living -= 1; } }",
    );
    // The class below can use the name for something else.
    takes(&format!(
        "{HERO} class Boss: Hero(\"Boss\") {{ public: static let most: int = 9; func all(): int => most + Hero.most; }}"
    ));
    // A variable of the name hides the class.
    takes(&format!(
        "{HERO} struct Other {{ most: text }} func f(): text {{ let Hero: Other = Other {{ most: \"a\" }}; return Hero.most; }}"
    ));
}

#[test]
fn the_class_stands_in_front_of_it() {
    let refuses =
        |rest: &str, place: &str, says: &str| refuses(&format!("{HERO}{rest}"), place, says);
    refuses(
        "class Boss: Hero(\"Boss\") { func all(): int => most; }",
        "most",
        "R001 'most' is a static member of Hero. Write `Hero.most`.",
    );
    refuses(
        "class Boss: Hero(\"Boss\") { } let n = Boss.most;",
        "most",
        "R001 'most' is a static member of Hero. Write `Hero.most`.",
    );
    refuses(
        "let hero = Hero.make(); let n = hero.most;",
        "most",
        "T010 'most' is a static member. Write `Hero.most`.",
    );
    refuses(
        "let n = Hero.hp;",
        "hp",
        "R001 'hp' belongs to an object of Hero.",
    );
    refuses(
        "let n = Hero.name;",
        "name",
        "R001 Hero has no static member 'name'",
    );
    // There is one for each entity that has it.
    super_refuses(
        "behaviour PlayerHealth { var hp: int = 3; } func f(): int => PlayerHealth.hp;",
        "hp",
        "R001 'hp' belongs to the PlayerHealth of one entity. Say which one, by the names in the scene, as in `scene.Hero.health.hp`.",
    );
    refuses(
        "let n = Hero.mots;",
        "mots",
        "R001 Hero has no static member 'mots'",
    );
    refuses(
        "Hero.most = 4;",
        "Hero.most = 4;",
        "T010 Only a `var` can be changed",
    );
    refuses("let n: text = Hero.most;", "Hero.most", "T010");
}

#[test]
fn a_static_member_has_no_object() {
    let refuses = |rest: &str, place: &str, says: &str| {
        refuses(
            &format!("open class Hero {{ var hp: int = 3; {rest} }}"),
            place,
            says,
        )
    };
    refuses(
        "static func f(): int => hp;",
        "hp",
        "R001 'hp' belongs to an object of Hero, and a static member has none",
    );
    super_refuses(
        "behaviour Hero { static func f(): int => me.hp; }",
        "me",
        "R001 A static member has no object, and so no `me`",
    );
    refuses(
        "static let f = this;",
        "this",
        "R001 A static member has no object, and so no `this`",
    );
    refuses(
        "static func f() { let g = () => this; }",
        "this",
        "no `this`",
    );
}

#[test]
fn what_it_can_be() {
    let place = "Only a class or a behaviour has static members. Write it outside.";
    refuses(
        "struct A { x: int, static func f(): int => 1; } let n = A.f();",
        "f",
        place,
    );
    refuses("interface A { static func f(): int; }", "f", place);
    refuses(
        "class A { } extend A { static func f(): int => 1; }",
        "f",
        place,
    );
    let what = "What belongs to a class itself is a function, a `let`, a `var` or a `const`.";
    refuses("class A { static area: int => 3; }", "area", what);
    refuses("class A { static event hit(); }", "hit", what);
    refuses("class A { static area: int = 3; }", "area", what);
    refuses("behaviour A { static on ready { } }", "ready", what);
    refuses(
        "open class A { static open func f() { } }",
        "f",
        "Nothing builds on a static member, so it is written without this word.",
    );
    refuses(
        "class A { static let n = 1; var n = 2; }",
        "n",
        "R003 'n' is there twice",
    );
    refuses(
        "class A(n: int) { static let n = 1; }",
        "n",
        "R003 'n' is there twice",
    );
    refuses(
        "let n = A.n; class A { public: static let n = 1; }",
        "n",
        "R004 'A.n' has no value yet here",
    );
    refuses(
        "class A { public: static var n: int = 1; } thread func f(): int => A.n;",
        "n",
        "C004",
    );
}

/// The private ones belong to the class alone, and a namespace shares the others.
#[test]
fn other_files_see_the_public_ones() {
    let codes = |files: &[(&str, &str)]| {
        let files: Vec<_> = files
            .iter()
            .map(|&(path, source)| Module { path, source })
            .collect();
        let found = hidl_compiler::resolve(&files).errors.into_iter();
        found
            .map(|e| format!("{} {}", e.code, e.message))
            .collect::<Vec<_>>()
    };
    let private = |name: &str, class: &str| {
        let who = format!("so only {class} itself can use it");
        format!("R002 '{name}' is private in {class}, {who}. What stands below `public:` is for everybody.")
    };
    let hero = "namespace Game; class Hero { static let secret = 1; func own(): int => secret + Hero.secret;
        public: static let most = 2; static func make(): Hero => Hero(); internal: static var made = 0; }";
    let good = "namespace Game; let n = Hero.most + Hero.made; let hero = Hero.make();";
    assert_eq!(codes(&[("hero.hor", hero), ("a.hor", good)]), [""; 0]);
    let using = "namespace Other; using Game; let n = Hero.most; let m = Game.Hero.most;";
    assert_eq!(codes(&[("hero.hor", hero), ("a.hor", using)]), [""; 0]);
    let bad = "namespace Game; let n = Hero.secret;";
    assert_eq!(
        codes(&[("hero.hor", hero), ("a.hor", bad)]),
        [private("secret", "Hero")]
    );
    let behaviour =
        "namespace Game; behaviour Guest { static var living = 0; var health: int = 3; private: static let own = 1; }";
    let look = "namespace Game; func f(one: Guest): int => Guest.living + one.health + Guest.own;";
    assert_eq!(
        codes(&[("guest.hor", behaviour), ("a.hor", look)]),
        [private("own", "Guest")]
    );
    let same = "namespace Game; class Hero { static let secret = 1; } let n = Hero.secret;";
    assert_eq!(
        codes(&[("hero.hor", same)]),
        [private("secret", "Hero")]
    );
    let parts = [
        (
            "a.hor",
            "namespace Game; partial class Hero { public: static let most = 2; }",
        ),
        (
            "b.hor",
            "namespace Game; partial class Hero { public: func f(): int => most + Hero.most; } let n = Hero.most;",
        ),
    ];
    assert_eq!(codes(&parts), [""; 0]);
    let library = [
        ("lib.hor", "class Hero { public: static let most = 2; }"),
        (
            "a.hor",
            "import { Hero } from \"lib.hor\"; let n = Hero.most;",
        ),
    ];
    assert_eq!(codes(&library), [""; 0]);
}
