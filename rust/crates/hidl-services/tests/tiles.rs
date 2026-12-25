//! Painted maps: what is wrong in one, and what an editor offers.
use hidl_services::{Analysis, analysis::Position};

const MAP: &str = r#######"tiles {
    size: (16, 16),
    sets: {
        cave: { image: "assets/cave.png", kinds: { "#": { tile: (0, 0), solid: true }, "<": { tile: (5, 1), turn: 90deg } } },
        trees: { image: "assets/trees.png", size: (32, 48), margin: 1, spacing: 2, kinds: { "T": { tile: (0, 0), flip_x: true } } },
    },
    layers: {
        ground: { at: (-4, 2), rows: ["", "..##..T", "######  "] },
        roof: { front: true, visible: false, rows: ["<<"] },
    },
}
"#######;

fn with(map: &str) -> Analysis {
    let mut analysis = Analysis::new();
    analysis.set_file("project.hor", "project { name: \"game\", namespace: Game, version: 1.0.0 }").unwrap();
    for picture in ["assets/cave.png", "assets/trees.png"] {
        analysis.set_asset_file(picture, true).unwrap();
    }
    analysis.set_file("maps/cave.tiles.hor", map).unwrap();
    analysis
}

/// The code, the place and the message of everything that is wrong.
fn wrong(map: &str) -> Vec<(String, String, String)> {
    let analysis = with(map);
    let found = analysis.diagnostics("maps/cave.tiles.hor").unwrap();
    let at = |place: Position| {
        let before: usize = map.split_inclusive('\n').take(place.line).map(str::len).sum();
        before + place.character
    };
    let one = |d: &hidl_services::analysis::Diagnostic| {
        let range = d.location.range;
        (d.code.to_string(), map[at(range.start)..at(range.end)].to_owned(), d.message.clone())
    };
    found.iter().map(one).collect()
}

#[test]
fn a_map_that_is_right_has_no_mistakes() {
    assert_eq!(wrong(MAP), []);
    assert_eq!(wrong("tiles { size: (8, 8) }"), []);
}

#[test]
fn what_is_wrong_in_a_map_is_told_at_its_place() {
    for (old, new, code, place, says) in [
        ("\"..##..T\"", "\"..#?..T?\"", "T010", "?", "No set has a tile '?'"),
        ("\"..##..T\"", "\". ##\"", "T010", " ", "An empty cell is a `.`"),
        ("\"T\": {", "\"#\": {", "R003", "\"#\"", "'cave' has a tile '#' already"),
        ("\"<\": {", "\"<<\": {", "T010", "\"<<\"", "a single sign"),
        ("\"<\": {", "\".\": {", "T010", "\".\"", "empty cell"),
        ("tile: (5, 1), ", "", "T003", "\"<\"", "needs `tile`"),
        ("(5, 1)", "(5, -1)", "T010", "(5, -1)", "from the top left"),
        ("90deg", "45deg", "T010", "45deg", "`90deg`"),
        ("cave.png", "cabe.png", "T019", "\"assets/cabe.png\"", "cave.png"),
        ("solid", "sold", "T003", "sold", "A tile has no 'sold'"),
        ("visible: false", "visible: 0", "T010", "0", "`true` or `false`"),
        ("(-4, 2)", "(-4.5, 2)", "T010", "(-4.5, 2)", "two whole numbers"),
        ("margin: 1", "margin: -1", "T010", "-1", "'margin' is a whole number"),
        ("roof:", "ground:", "P004", "ground", "'ground' already"),
        ("size: (16, 16)", "size: 16", "T010", "16", "such as `(16, 16)`"),
        ("tiles {", "tile {", "T010", "tile", "begins with `tiles {`"),
        ("rows: [\"<<\"]", "rows: \"<<\"", "T010", "\"<<\"", "a list of texts"),
    ] {
        assert!(MAP.contains(old), "{old}");
        let found = wrong(&MAP.replacen(old, new, 1));
        let first = found.iter().find(|(_, at, message)| at == place && message.contains(says));
        assert!(first.is_some_and(|(own, ..)| own == code), "{new} {found:?}");
    }
    // Once for each sign, however often it was painted.
    assert_eq!(wrong(&MAP.replace("######  ", "????")).len(), 1);
}

/// All layers share one rectangle, and the game refuses one that is too large.
#[test]
fn layers_that_lie_far_apart_are_too_much_together() {
    let map = |rows: &str| {
        let layers = format!("a: {{ rows: [\"#\"] }}, b: {{ at: (4095, 4095), rows: [{rows}] }}");
        MAP.split_once("    layers:").unwrap().0.to_owned() + &format!("    layers: {{ {layers} }},\n}}\n")
    };
    // 4096 cells to the right and up, which is just as much as there may be.
    assert_eq!(wrong(&map("\"#\"")), []);
    assert_eq!(wrong(&map("\"#..  \"")), []);
    for rows in ["\".#\"", "\"##\""] {
        let found = wrong(&map(rows));
        assert!(found.len() == 1 && found[0].1 == "tiles" && found[0].2.contains("too far apart"), "{rows} {found:?}");
    }
    let far = map("\"\", \"..\"").replace("(4095, 4095)", "(900000, 900000)");
    assert_eq!(wrong(&far), []);
    // What is empty in front of a tile counts as little as what is empty behind it.
    let wide = format!("\"{}#\"", ".".repeat(900_000));
    assert_eq!(wrong(&map(&wide).replace("(4095, 4095)", "(-900000, 4095)")), []);
}

/// The list where `|` stands in the map.
fn labels(map: &str) -> Vec<String> {
    let caret = map.find('|').expect("a caret");
    let line = map[..caret].matches('\n').count();
    let column = map[..caret].rsplit('\n').next().unwrap().len();
    let analysis = with(&map.replacen('|', "", 1));
    let items = analysis.completions("maps/cave.tiles.hor", Position::new(line, column)).unwrap();
    items.into_iter().map(|item| item.candidate.label).collect()
}

#[test]
fn each_part_of_a_map_offers_its_own_fields() {
    let of = |map: &str| {
        let mut labels = labels(map);
        labels.sort();
        labels
    };
    assert_eq!(of("|"), ["tiles"]);
    assert_eq!(of("tiles { size: (8, 8), | }"), ["layers", "sets"]);
    assert_eq!(of("tiles { sets: { a: { image: \"\", | } } }"), ["kinds", "margin", "size", "spacing"]);
    assert_eq!(of("tiles { sets: { a: { kinds: { \"#\": { tile: (0, 0), | } } } } }"), ["flip_x", "flip_y", "solid", "turn"]);
    assert_eq!(of("tiles { layers: { a: { | } } }"), ["at", "front", "rows", "visible"]);
    assert_eq!(of("tiles { layers: { a: { front: | } } }"), ["false", "true"]);
    assert_eq!(of("tiles { sets: { a: { kinds: { \"#\": { turn: | } } } } }"), ["180deg", "270deg", "90deg"]);
    assert_eq!(of("tiles { sets: { a: { image: \"|\" } } }"), ["assets/cave.png", "assets/trees.png"]);
    assert_eq!(of("tiles { sets: { | } }"), ["set"]);
    assert_eq!(of("tiles { layers: { a: { rows: [\"|\"] } } }"), [""; 0]);
}
