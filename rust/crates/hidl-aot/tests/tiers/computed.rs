//! Members that are worked out when somebody reads them.
use super::*;

const SHAPES: &str = r#"
struct Size {
    width: float,
    height: float = 2.0,
    area: float => width * height;
    double: Size => this with { width: this.width * 2.0 };
    scale: dynamic => (by: float) => area * by;
    func half(): float => this.area / 2.0;
}
open class Shape(name: text) { public:
    var asked: int = 0;
    let first = title;
    open area: float => 0.0;
    title: text => $"{name} {this.area}";
    count: int => { asked += 1; return asked; };
    next: Shape? => null;
    size: Size => Size { width: area };
}
class Box(name: text, size_: Size): Shape(name) { public:
    override area: float => size_.area + base.area;
    func twice(): float => area * 2.0;
}
extend Shape { full: bool => this.area > 5.0; }
class Plain { public: var area: float = 7.0; var title: text = "plain"; }
class Asking { public: func area(): float => 9.0; }

func sizes(): list<float> {
    let size = Size { width: 3.0 };
    [size.area, size.double.area, size.half(), size.scale(10.0), size.double.double.width]
}
func shapes(): list<dynamic> {
    let box = Box("box", Size { width: 3.0 });
    let shape: Shape = box;
    [box.area, shape.area, shape.title, box.twice(), box.first, shape.full, Shape("none").full, box.next, box.next?.area,
        shape.size.area]
}
func counted(): list<int> {
    let shape = Shape("s");
    let once = shape.count;
    let twice = shape.count + shape.count;
    [once, twice, shape.asked]
}
func any(which: int): dynamic {
    let all: list<dynamic> = [Box("box", Size { width: 4.0 }), Shape("s"), Size { width: 5.0 }, Plain(), new { area: 3 }, null, 5];
    let one = all[which];
    one.area
}
func maybe(which: int): dynamic {
    let all: list<dynamic> = [Box("box", Size { width: 4.0 }), Plain(), null];
    let one = all[which];
    one?.area ?? -1.0
}
func called(): dynamic {
    let one: dynamic = Asking();
    one.area()
}
func summed(n: int): float {
    let size = Size { width: 3.0 };
    let shape = Box("box", size);
    var sum = 0.0;
    for i in 0..n { sum += size.area + shape.area; }
    sum
}
func missing(): float {
    let shape: Shape = null;
    shape.area
}
"#;

#[test]
fn what_is_worked_out_is_the_same_everywhere() {
    let t = Tiers::in_profiles(|profile| lists::checked(SHAPES, profile));
    let mut calls = vec![
        ("sizes", vec![]),
        ("shapes", vec![]),
        ("counted", vec![]),
        ("called", vec![]),
    ];
    calls.extend((0..7).map(|which| ("any", vec![int(which)])));
    calls.extend((0..3).map(|which| ("maybe", vec![int(which)])));
    calls.extend([("summed", vec![int(100)]), ("missing", vec![])]);
    let said = t.check(&calls);
    let texts: Vec<String> = said.iter().map(|outcome| format!("{outcome:?}")).collect();
    let float = |value: f64| format!("f64 {:016x}", value.to_bits());
    let has = |at: usize, wanted: &str| assert!(texts[at].contains(wanted), "{at} {}", texts[at]);
    for (at, value) in [
        (3, 9.0),
        (4, 8.0),
        (5, 0.0),
        (6, 10.0),
        (7, 7.0),
        (11, 8.0),
        (12, 7.0),
        (13, -1.0),
        (14, 1200.0),
    ] {
        has(at, &float(value));
    }
    let sizes = [6.0, 12.0, 3.0, 60.0, 12.0].map(|value| format!("\\\"{}\\\"", float(value)));
    has(0, &sizes.join(", "));
    has(1, "box 6");
    // The function that replaces another one is there once the class below is done.
    has(1, "box 0");
    has(2, "[\\\"Int(1)\\\", \\\"Int(5)\\\", \\\"Int(3)\\\"]");
    for at in [9, 10, 15] {
        has(at, "has no member 'area'");
    }
}
