//! What somebody writes in the first hour, and what has to come out.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::Vm;
use hidl_std::{Capabilities, install};

/// What the script prints. The same in every profile.
fn printed(source: &str) -> String {
    let said = [Profile::Debug, Profile::Dev, Profile::Release].map(|profile| {
        let module = Module {
            path: "first.hor",
            source,
        };
        let program = try_compile(&[module], profile).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
        let main = program.lookup("first.hor", "main").expect("a main");
        let mut vm = Vm::load(program).expect("a program");
        install(&mut vm, Capabilities::default()).expect("the library");
        let given = vm.call(main, &[]);
        assert!(given.is_ok(), "{given:?} {:?}\n{source}", vm.fault());
        vm.take_output()
    });
    assert_eq!(said[0], said[1]);
    assert_eq!(said[0], said[2]);
    let [said, ..] = said;
    said
}
fn main_prints(body: &str, wanted: &str) {
    assert_eq!(
        printed(&format!("func main() {{\n{body}\n}}")),
        wanted,
        "{body}"
    );
}

const TYPES: &str = "
struct Item { name: text, price: int = 1 }
enum Color { red, green }
union Form { dot, circle(radius: float), box(width: float, height: float) }
class Unit(n: int) {
public:
    var lives: int = n;
    var friend: Unit? = null;
    func go() { }
}
";

#[test]
fn everything_can_be_printed() {
    let said = printed(
        &(TYPES.to_owned()
            + r#"func main() {
    let sword = Item { name: "sword", price: 50 };
    println(sword);
    println($"I have {sword}.");
    println(Color.green);
    println($"{Color.red}");
    println([Form.dot, Form.box(2.0, 3.5)]);
    let unit = Unit(3);
    println(unit);
    unit.friend = unit;
    println(unit);
    println(vec3(1.0, 2.5, 0.0));
    println($"{vec2(1.0, 2.0)}");
    println({ "a b": 1, "c": [] });
    println((1, "x"));
    println(new { a: 1 });
    println($"{[1, 2]}");
    println(x => x);
    println(100ms);
}"#),
    );
    let wanted = r#"Item { name: "sword", price: 50 }
I have Item { name: "sword", price: 50 }.
Color.green
Color.red
[Form.dot, Form.box(2, 3.5)]
Unit { lives: 3, friend: null }
Unit { lives: 3, friend: Unit {…} }
vec3(1, 2.5, 0)
vec2(1, 2)
{ "a b": 1, c: [] }
(1, "x")
{ a: 1 }
[1, 2]
<function>
100ms
"#;
    assert_eq!(said, wanted);
}

#[test]
fn a_last_if_with_else_is_the_result() {
    let said = printed(
        r#"
func sign(n: int): int {
    if n < 0 { -1 } else if n == 0 { 0 } else { 1 }
}
func word(n) {
    if n > 1 { "many" } else { "one" }
}
func early(n: int): text {
    if n > 1 { return "many"; } else { "one" }
}
func inner(n: int): int {
    if n > 1 { let twice = n * 2; if twice > 6 { 6 } else { twice } } else { 0 }
}
var said = 0;
func note(n: int) { said += n; }
func either(yes: bool) {
    if yes { note(1) } else { note(10) }
}
func main() {
    println([sign(-5), sign(0), sign(9)]);
    println([word(1), word(2), early(1), early(2)]);
    println([inner(1), inner(2), inner(5)]);
    either(true);
    either(false);
    println(said);
    let double = (n: int) => { if n > 2 { n } else { n * 2 } };
    println([double(1), double(5)]);
}"#,
    );
    assert_eq!(
        said,
        "[-1, 0, 1]\n[\"one\", \"many\", \"one\", \"many\"]\n[0, 4, 6]\n11\n[2, 5]\n"
    );
}

#[test]
fn filter_and_map_work_on_any_list() {
    main_prints(
        "let xs = [3, 1, 2]; xs.push(9);
        println(xs.filter(x => x > 1));
        println(xs.map(x => x * 2).filter(it > 4));
        println(xs.map(x => $\"<{x}>\"));",
        "[3, 2, 9]\n[6, 18]\n[\"<3>\", \"<1>\", \"<2>\", \"<9>\"]\n",
    );
    let said = printed(
        "func double(n: int): int => n * 2;
        func big(n: int): bool => n > 1;
        func main() {
            let xs: list<int> = [3, 1, 2];
            println(xs.map(double));
            println(xs.filter(big));
        }",
    );
    assert_eq!(said, "[6, 2, 4]\n[3, 2]\n");
    // A class of the program may have a function of that name.
    let said = printed(
        "class Net { public: func filter(rule) { return rule(5); } }
        func main() { let nets = [Net()]; println(nets[0].filter(x => x + 1)); }",
    );
    assert_eq!(said, "6\n");
}

#[test]
fn an_item_can_be_counted_up_in_place() {
    main_prints(
        r#"let xs: list<dynamic> = [1, 2, 3];
        xs[0] += 10; xs[1] -= 1; xs[2] *= 2.5;
        println(xs);
        let grid = [[0, 0], [0, 0]];
        grid[1][0] += 4;
        println(grid);
        let typed: list<int> = [1]; typed[0] += 1; println(typed);
        let counts: map<text, int> = { "a": 1 };
        if counts["a"] != null { counts["a"] += 1; }
        println(counts);
        let bytes: Buffer<int> = Buffer<int>(2); bytes[1] += 7; println(bytes[1]);
        var asked = 0;
        let place = () => { asked += 1; 0 };
        xs[place()] += 1;
        println([asked, xs[0]]);"#,
        "[11, 1, 7.5]\n[[0, 0], [4, 0]]\n[2]\n{ \"a\": 2 }\n7\n[1, 12]\n",
    );
}

#[test]
fn lists_and_texts_have_the_usual_functions() {
    main_prints(
        r#"println(core.list.sort([3, 1.5, 2]));
        println(core.list.sort(["pear", "apple"]));
        println(2 in [1, 2]);
        println("b" in ["a"]);
        println(core.list.index_of([5, 7, 7], 7));
        println(core.list.index_of([5], 1));
        println(core.text.starts_with("horizon", "hor"));
        println(core.text.ends_with("horizon", "hor"));
        println(core.text.replace("a-b-c", "-", "+"));
        println(core.text.index_of("größe", "e"));
        println(core.text.index_of("abc", "x"));"#,
        "[1.5, 2, 3]\n[\"apple\", \"pear\"]\ntrue\nfalse\n1\n-1\ntrue\nfalse\na+b+c\n4\n-1\n",
    );
}

#[test]
fn numbers_and_texts_can_be_lined_up() {
    main_prints(
        r#"println(core.text.to_fixed(2.5, 2));
        println(core.text.to_fixed(3, 1));
        println(core.text.to_fixed(2.675, 2));
        println(core.text.to_fixed(-2.675, 2));
        println(core.text.to_fixed(0.5, 0));
        println(core.text.to_fixed(-0.001, 2));
        println(core.text.to_fixed(1234.5678, 0));
        println(core.text.pad_end("axe", 5) + "|");
        println(core.text.pad_start("7", 3, "0"));
        println(core.text.pad_start("größe", 6, "."));
        println(core.text.pad_end("longer", 3));
        println(try core.text.pad_end("a", 3, "--") else "no");"#,
        "2.50\n3.0\n2.68\n-2.68\n1\n0.00\n1235\naxe  |\n007\n.größe\nlonger\nno\n",
    );
}

#[test]
fn chance_stays_in_its_bounds_and_can_be_repeated() {
    main_prints(
        "var seen = [0, 0, 0, 0, 0, 0, 0];
        for i in 0..600 { seen[random.int(1, 6)] += 1; }
        println(seen[0]);
        var even = true;
        for i in 1..7 { if seen[i] < 60 || seen[i] > 140 { even = false; } }
        println(even);
        var inside = true;
        for i in 0..200 { let x = random.float(-1, 1); if x < -1 || x >= 1 { inside = false; } }
        println(inside);
        random.seed(5);
        let first = [random.int(1, 1000), random.pick([1, 2, 3])];
        random.seed(5);
        println(first[0] == random.int(1, 1000) && first[1] == random.pick([1, 2, 3]));",
        "0\ntrue\ntrue\ntrue\n",
    );
}

#[test]
fn several_values_get_their_names_at_once() {
    let said = printed(
        r#"func ends(xs: list<int>): (int, int) => (xs[0], xs[^1]);
func main() {
    let (first, last) = ends([4, 5, 6]);
    println($"{first} {last}");
    let [a, b] = ["x", "y"];
    println(a + b);
    var (p, q) = (1, 2.5);
    p += 1;
    println($"{p} {q}");
    let { x, y } = new { x: 1, y: 2 };
    println(x + y);
    println(try missing([1]) else "too few");
}
func missing(xs: list<int>): int { let (a, b) = xs; a + b }"#,
    );
    assert_eq!(said, "4 6\nxy\n2 2.5\n3\ntoo few\n");
}

#[test]
fn await_says_that_a_calculated_time_needs_brackets() {
    let source =
        |time| format!("func rest(n: f32) {{ await {time}; }}\nfunc main() {{ rest(0.01); }}");
    for (time, fine) in [("(n * 1s)", true), ("n * 1s", false), ("2.0 * 30fr", false)] {
        let source = source(time);
        let module = Module {
            path: "first.hor",
            source: &source,
        };
        let compiled = try_compile(&[module], Profile::Dev);
        assert_eq!(compiled.is_ok(), fine, "{time}");
        if let Err(error) = compiled {
            assert!(
                format!("{error:?}").contains("parentheses"),
                "{time}: {error:?}"
            );
        }
    }
}
