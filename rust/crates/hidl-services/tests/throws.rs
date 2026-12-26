//! What a function can throw stands in its hover and in the completion, since its type doesn't say it.
use hidl_services::{Analysis, analysis::Position};

const PRICES: &str = "namespace Try.Shop;
/// Reads one.
func read_price(line: text): int {
    if line == \"\" { throw $\"There is no price in '{line}'\"; }
    1
}
thread func load(name: text): int { read_price(name) }
";
const MAIN: &str = "using Try.Shop;
func plain(): int { 1 }
func caught(): int { try read_price(\"a\") catch (error) 0 }
func instead(): int { try read_price(\"a\") else 0 }
func again(): int { try read_price(\"a\") catch (error) { throw error; } }
func other(): int { try read_price(\"a\") catch (error) { throw \"It's another one\"; } }
func through(lines: list<text>) { lines.map(line => read_price(line)); }
func later(): func(text): int { (line: text) => read_price(line) }
func starts() { load(\"a\"); }
func waits(): int { await load(\"a\") }
func waits_later(): int { let work = load(\"a\"); await work }
func round(n: int): int { if n > 3 { throw \"Too many\"; } round(n + 1) + again() }
func unknown(why: text) { throw why; }
func many(n: int) {
    if n == 1 { throw \"one\"; }
    if n == 2 { throw \"two\"; }
    if n == 3 { throw \"three\"; }
    if n == 4 { throw \"four\"; }
    unknown(\"five\");
}
class Shop {
public:
    func open() { throw \"It's closed\"; }
}
func visit(shop: Shop) { shop.open(); }
";

fn app(main: &str) -> Analysis {
    let mut app = Analysis::new();
    let project = "project { name: \"Try\", namespace: Try, version: 1.0.0 }";
    for (path, text) in [("project.hor", project), ("tools/prices.hor", PRICES), ("main.hor", main)] {
        app.set_file(path, text.to_owned()).unwrap();
    }
    app.set_package_roots(&[""]).unwrap();
    app
}

/// What the hover of the function called `name` says about it.
fn said(app: &Analysis, path: &str, text: &str, name: &str) -> String {
    let (row, line) = text.lines().enumerate().find(|(_, line)| line.contains(&format!("func {name}("))).unwrap();
    let place = Position::new(row, line.find(&format!("{name}(")).unwrap());
    app.hover(path, place).unwrap().unwrap().documentation.unwrap_or_default()
}

#[test]
fn the_hover_of_a_function_says_what_it_can_throw() {
    let app = app(MAIN);
    let price = "Can throw `There is no price in '{line}'`.";
    assert_eq!(said(&app, "tools/prices.hor", PRICES, "read_price"), format!("Reads one.\n\n{price}"));
    assert_eq!(said(&app, "tools/prices.hor", PRICES, "load"), price);
    for (name, expected) in [
        ("plain", ""),
        ("caught", ""),
        ("instead", ""),
        ("again", price),
        ("other", "Can throw `It's another one`."),
        ("through", price),
        ("later", ""),
        ("starts", ""),
        ("waits", price),
        ("waits_later", price),
        ("round", "Can throw `Too many` or `There is no price in '{line}'`."),
        ("unknown", "Can throw an error."),
        ("many", "Can throw `one`, `two`, `three` or one of 2 other errors."),
        ("open", "Can throw `It's closed`."),
        ("visit", "Can throw `It's closed`."),
    ] {
        assert_eq!(said(&app, "main.hor", MAIN, name), expected, "{name}");
    }
}

#[test]
fn the_completion_says_it_too() {
    let line = "func now() { read_pr }";
    let app = app(&format!("using Try.Shop;\n{line}\n"));
    let place = Position::new(1, line.find(" }").unwrap());
    let items = app.completions("main.hor", place).unwrap();
    let item = items.iter().find(|item| item.candidate.label == "read_price").expect("it is offered");
    let said = app.resolve_completion(item).unwrap().documentation.unwrap();
    assert_eq!(said, "Reads one.\n\nCan throw `There is no price in '{line}'`.");
}
