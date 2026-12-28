//! Suggestions in a layout: the parts, their properties and what those can be.
use hidl_services::{
    Analysis,
    analysis::{Completion, Position, Severity},
};

fn at(text: &str) -> Vec<Completion> {
    let caret = text.find('|').expect("a caret");
    let line = text[..caret].matches('\n').count();
    let column = text[..caret]
        .rsplit('\n')
        .next()
        .unwrap()
        .encode_utf16()
        .count();
    let mut analysis = Analysis::new();
    analysis
        .set_file("layouts/a.layout.hor", text.replacen('|', "", 1))
        .unwrap();
    analysis
        .completions("layouts/a.layout.hor", Position::new(line, column))
        .unwrap()
}

fn labels(text: &str) -> Vec<String> {
    at(text)
        .into_iter()
        .map(|item| item.candidate.label)
        .collect()
}

fn has(labels: &[String], wanted: &str) -> bool {
    labels.iter().any(|label| label == wanted)
}

/// The list where `|` stands in a stack.
fn inside(line: &str) -> Vec<String> {
    labels(&format!("layout\nstack hud {{\n    {line}\n}}"))
}

#[test]
fn a_word_says_what_it_does() {
    let words = at("layout\nstack hud { fill: | }");
    let said = |word: &str| {
        let item = words.iter().find(|item| item.candidate.label == word);
        item.and_then(|item| item.candidate.documentation.clone())
            .unwrap_or_default()
    };
    assert_eq!(
        said("horizontal"),
        "Fills the width of its parent. The height is unchanged."
    );
    let mut all: Vec<_> = ["none", "horizontal", "vertical", "both"].map(said).into();
    all.sort_unstable();
    all.dedup();
    assert!(
        all.len() == 4 && all.iter().all(|text| !text.is_empty()),
        "{all:?}"
    );
}

#[test]
fn a_part_that_holds_others_offers_every_part_there_is() {
    let parts = inside("|");
    for wanted in [
        "stack",
        "label",
        "progress_bar",
        "number_box",
        "tree_view",
        "group",
        "form",
        "for",
        "if",
    ] {
        assert!(has(&parts, wanted), "{wanted} in {parts:?}");
    }
    for unwanted in [
        "row",
        "column",
        "progress",
        "compositor",
        "on_click",
        "parent",
    ] {
        assert!(!has(&parts, unwanted), "{unwanted} can't be written");
    }
    let items = at("layout\nstack hud {\n    lab|\n}");
    assert_eq!(items[0].candidate.label, "label");
    assert_eq!(
        items[0].candidate.insert_text.as_deref(),
        Some("label ${1:name} { text: \"$0\" },")
    );
    let label = labels("layout\nstack hud { label { | } }");
    assert!(
        has(&label, "text") && has(&label, "if") && !has(&label, "stack"),
        "{label:?}"
    );
    for item in at("layout\nstack hud { | }") {
        assert!(
            item.candidate.documentation.is_some(),
            "{} has no text",
            item.candidate.label
        );
    }
}

#[test]
fn a_part_offers_its_properties_and_those_of_every_part() {
    let button = labels("layout\nstack hud { button ok {\n    label: \"OK\",\n    |\n} }");
    for wanted in ["anchor", "size", "tone", "icon"] {
        assert!(has(&button, wanted), "{wanted} in {button:?}");
    }
    for unwanted in ["columns", "let", "abs", "on_click"] {
        assert!(!has(&button, unwanted), "{unwanted} in {button:?}");
    }
    // It has its property `label` already. The one that is left is a part, which a button can hold.
    let items = at("layout\nstack hud { button ok {\n    label: \"OK\",\n    |\n} }");
    let labels_left: Vec<_> = items.iter().filter(|item| item.candidate.label == "label").collect();
    let [part] = &labels_left[..] else { panic!("{} labels", labels_left.len()) };
    assert!(part.candidate.insert_text.as_deref().is_some_and(|text| text.starts_with("label ${1:name}")));
    assert!(has(&labels("layout\ngrid g { | }"), "columns"));
    assert!(has(
        &labels("layout\nstack a { for (x in [1]) label { | } }"),
        "text"
    ));
    assert!(has(&labels("layout\nstyle quiet { | }"), "bold"));
    for typed in ["if scene.x { | }", "if scene.x { bold } else { | }"] {
        let inside = labels(&format!("layout\nlabel a {{ {typed} }}"));
        assert!(has(&inside, "color"), "{typed} {inside:?}");
    }
    let own = labels("layout\nlabel a { | }");
    assert!(has(&own, "if") && !has(&own, "when") && !has(&own, "else"), "{own:?}");
    assert!(has(&labels("layout\nlabel a { if scene.x { bold } | }"), "else"));
    assert!(!has(&labels("layout\nlabel a { if scene.x { bold }, | }"), "else"));
    // What the list writes is right as it stands.
    let rows = at("layout\nstack a { | }");
    for (word, written) in [
        ("if", "if ${1:condition} { $0 },"),
        ("for", "for ${1:item} in ${2:list} { label { text: \\$\"{${1:item}}\" } },"),
    ] {
        let row = rows.iter().find(|row| row.candidate.label == word).unwrap();
        assert_eq!(row.candidate.insert_text.as_deref(), Some(written), "{word}");
        let filled = written.replace("${1:condition}", "1 < 2").replace("${1:item}", "item").replace("${2:list}", "[1]");
        let filled = filled.replace("\\$", "$").replace("$0", "spacing: 4");
        let mut app = Analysis::new();
        app.set_file("a.layout.hor", format!("layout\nstack a {{ {filled} }}\n")).unwrap();
        assert_eq!(app.diagnostics("a.layout.hor").unwrap(), [], "{filled}");
    }
}

#[test]
fn a_property_offers_what_it_can_be() {
    assert_eq!(inside("direction: |"), ["vertical", "horizontal"]);
    assert_eq!(inside("anchor: top|")[0], "top");
    assert_eq!(inside("visible: |")[..2], ["true", "false"]);
    assert_eq!(inside("pos: |"), ["(0, 0)"]);
    assert_eq!(inside("color: |"), ["0xffffff", "0xffffff80"]);
    assert!(inside("tooltip: \"|\"").is_empty());
    let plain = at("layout\nstack hud { direction: | }");
    assert_eq!(plain[0].candidate.insert_text, None);
}

#[test]
fn the_top_of_a_layout_and_its_styles() {
    assert_eq!(labels("|"), ["layout"]);
    let top = labels("layout\n|");
    assert!(
        has(&top, "stack") && has(&top, "style") && has(&top, "@preview"),
        "{top:?}"
    );
    let styles = "layout\nstyle quiet { bold }\nstyle loud { bold }\n";
    assert_eq!(
        labels(&format!("{styles}label a: | {{ }}")),
        ["quiet", "loud"]
    );
    assert_eq!(
        labels(&format!("{styles}label a {{ ...| }}")),
        ["quiet", "loud"]
    );
}

const PLAYER: &str = "component Stats { coins: int = 0, lives: int = 3 }\n\
                      union Mood { quiet, angry, lost(by: int) }\n\
                      enum Side { left, right }\n\
                      behaviour Mind() {\n\
                          var fear: int = 0;\n\
                          var mood: Mood = Mood.quiet;\n\
                          var called: text = \"Ada\";\n\
                          var awake: bool = true;\n\
                          var side: Side? = null;\n\
                          calm: bool => fear == 0;\n\
                      }";
const LEVEL: &str = "scene 2d\nentity Hero { position: (0, 0), Stats stats { }, Mind mind { } }\n\
                     entity Hud { CanvasLayer layer { layout: \"layouts/a.layout.hor\" } }";
const OTHER: &str = "scene 2d\nentity Boss { position: (0, 0) }";

fn game(layout: &str) -> Analysis {
    let mut analysis = Analysis::new();
    analysis
        .set_file(
            "project.hor",
            "project { name: \"A\", namespace: A, version: 0.1.0, typing: checked }",
        )
        .unwrap();
    analysis.set_file("src/player.hor", PLAYER).unwrap();
    analysis.set_file("scenes/level.scene.hor", LEVEL).unwrap();
    analysis.set_file("scenes/other.scene.hor", OTHER).unwrap();
    analysis.set_file("layouts/a.layout.hor", layout).unwrap();
    analysis.set_package_roots(&[""]).unwrap();
    analysis
}

#[test]
fn a_layout_goes_on_with_the_scene_that_shows_it() {
    let offered = |line: &str| {
        let text = format!("layout\nlabel a {{ text: {line} }}");
        let caret = text.find('|').unwrap();
        let column = caret - text[..caret].rfind('\n').unwrap() - 1;
        let list = game(&text.replacen('|', "", 1))
            .completions("layouts/a.layout.hor", Position::new(1, column))
            .unwrap();
        list.into_iter()
            .map(|item| item.candidate.label)
            .collect::<Vec<_>>()
    };
    assert!(has(&offered("|"), "scene"));
    assert_eq!(offered("scene.|"), ["Hero", "Hud"]);
    assert_eq!(offered("scene.Hero.stats.|"), ["coins", "entity", "lives"]);
    assert!(has(&offered("$\"COINS {|}\""), "scene"));
    assert_eq!(
        offered("$\"COINS {scene.Hero.stats.|}\""),
        ["coins", "entity", "lives"]
    );
}

/// The name of a button is a text in the layout and another in the script, and one that nobody asks for is told.
#[test]
fn a_button_that_nobody_listens_to_is_told() {
    let found = |script: &str, part: &str| -> Vec<String> {
        let mut analysis = game(&format!("layout\n{part}"));
        analysis.set_file("src/menu.hor", format!("behaviour Menu {{ {script} }}").as_str()).unwrap();
        let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
        assert!(found.iter().all(|one| one.severity == Severity::Warning), "{found:?}");
        found.iter().map(|one| format!("{} {}", one.code, one.message)).collect()
    };
    let play = "button play { label: \"Play\", on_pressed: \"play\" }";
    let asks = "func on_pressed(name) { if name == \"play\" { quit(); } }";
    assert_eq!(found(asks, play), [""; 0]);
    assert_eq!(found("func on_pressed(what) { match what { \"play\" => quit(), _ => {} } }", play), [""; 0]);
    assert_eq!(found("func on_pressed(name) { this.go(name); } func go(name: text) { }", play), [""; 0], "nobody knows where it goes");
    let wrong = play.replace("\"play\"", "\"paly\"");
    assert_eq!(found(asks, &wrong), ["W012 No `on_pressed` handles \"paly\". Did you mean 'play'?"]);
    let slider = "slider loud { on_changed: \"loud\" }";
    let nobody = "W012 This has no effect because no behaviour has a `func on_changed(…)` for \"loud\".";
    assert_eq!(found(asks, slider), [nobody]);
    assert_eq!(found("func on_changed(name, value) { if name in [\"loud\", \"dark\"] { quit(); } }", slider), [""; 0]);
}

#[test]
fn what_a_layout_reads_has_to_be_there() {
    let found = |part: &str| -> Vec<String> {
        let layout = format!("layout\nlabel a {{ {part} }}");
        let analysis = game(&layout);
        let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
        found
            .iter()
            .map(|d| {
                format!(
                    "{} {}{}",
                    d.code,
                    d.message,
                    d.suggestion.as_deref().unwrap_or("")
                )
            })
            .collect()
    };
    assert_eq!(
        found("text: $\"{scene.Hero.stats.coins} {scene.Hero.position.x}\", anchor: top"),
        [""; 0]
    );
    let one = |part: &str| {
        let found = found(part);
        assert_eq!(found.len(), 1, "{part}: {found:?}");
        found[0].clone()
    };
    assert_eq!(
        one("text: scene.Hero.stats.coin"),
        "T019 'scene.Hero.stats' has no member 'coin'.coins"
    );
    assert_eq!(
        one("text: scene.Boss.name"),
        "T019 'scene' has no member 'Boss'. Available: Hero, Hud."
    );
    assert_eq!(found("text: scene.Hero.mind.fear"), [""; 0]);
    assert!(
        one("text: scene.Hero.mind.calm").starts_with("T011 'calm' is a computed property")
    );
    assert_eq!(
        one("txt: \"a\""),
        "T011 'label' has no property 'txt'. Did you mean 'text'?"
    );
    assert_eq!(
        one("text: \"a\", anchor: \"top\""),
        "T011 Write top without quotes"
    );
    assert_eq!(
        one("text: \"a\", color: (1, 1, 1)").split(',').next(),
        Some("T011 'color' must be a color")
    );
    assert_eq!(
        one("text: \"LIVES \" + scene.Hero.stats.lives"),
        "T010 Text can only be combined with text. Use `$\"LIVES {scene.Hero.stats.lives}\"`.$\"LIVES {scene.Hero.stats.lives}\""
    );
    assert_eq!(found("text: \"LIVES \" + $\"{scene.Hero.stats.lives}\", size: 3 + scene.Hero.stats.lives"), [""; 0]);
    // In a branch that isn't taken, and in two places at once.
    assert_eq!(
        found("text: if (scene.Hero.stats.lives > 3) { \"a\" } else { b }, bolt").len(),
        2
    );
}

/// What is said of a label with these properties in it.
fn said(part: &str) -> Vec<String> {
    let analysis = game(&format!("layout\nlabel a {{ {part} }}"));
    let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
    let told = |d: &hidl_services::analysis::Diagnostic| match &d.suggestion {
        Some(other) => format!("{} {} -> {other}", d.code, d.message),
        None => format!("{} {}", d.code, d.message),
    };
    found.iter().map(told).collect()
}

/// `when` runs something in a script, and in a layout it said for how long something counts.
#[test]
fn what_counts_only_sometimes_stands_behind_if() {
    let told = "P007 Use `if` for conditional content, as in a script";
    assert_eq!(said("when scene.Hero.stats.lives == 1 { bold }"), [told]);
    let analysis = game("layout\nlabel a { when scene.Hero.stats.lives == 1 { bold } }");
    let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
    assert_eq!(found[0].fixes[0].edits[0].1, "if", "{found:?}");
    assert_eq!(said("if scene.Hero.stats.lives == 1 { bold }"), [""; 0]);
    assert_eq!(said("if scene.Hero.stats.lives == 1 { bold, color: 0xff0000 } else { color: 0x00ff00 }"), [""; 0]);
    assert_eq!(said("if scene.Hero.stats.lives == 1 { bold } else if scene.Hero.stats.lives == 2 { color: 0x00ff00 }"), [""; 0]);
    // Both sides are looked at.
    for part in ["if scene.Hero.stats.lives == 1 { bolt }", "if scene.Hero.stats.lives == 1 { bold } else { bolt }"] {
        let found = said(part);
        assert!(found.len() == 1 && found[0].contains("no property 'bolt'"), "{part} {found:?}");
    }
}

#[test]
fn the_words_of_other_engines_are_told_with_ours() {
    let page = |part: &str| -> Vec<String> {
        let analysis = game(&format!("layout\ngroup page {{ {part} }}"));
        let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
        found.iter().map(|finding| finding.message.clone()).collect()
    };
    for (written, wanted) in [
        ("stack a { gap: 8 }", "'stack' has no property 'gap'. Use 'spacing'"),
        ("label a { font_size: 24 }", "'label' has no property 'font_size'. Use 'text_scale: 1.5' for text at 150% size"),
        (
            "panel a { width: 80 }",
            "'panel' has no property 'width'. Use 'size: (200, 40)' for both, or 'fill: horizontal' for the available width",
        ),
        ("panel a { x: 80 }", "'panel' has no property 'x'. Use 'pos: (8, 8)', relative to the 'anchor'"),
        ("panel a { border: 0xffffff }", "'panel' has no property 'border'. Use 'outline'"),
        ("panel a { corner_radius: 4 }", "'panel' has no property 'corner_radius'. Use 'radius'"),
        ("button a { text: \"Buy\" }", "'button' has no property 'text'. Use 'label'"),
        ("button a { on_click: \"buy\" }", "'button' has no property 'on_click'. Use 'on_pressed'"),
        ("image a { src: \"a.png\" }", "'image' has no property 'src'. Use 'file'"),
        ("toggle a { value: true }", "'toggle' has no property 'value'. Use 'state'"),
        ("progress_bar a { value: 0.5 }", "'progress_bar' has no property 'value'. Use 'progress'"),
        (
            "toggle a { weather: 1 }",
            "'toggle' has no property 'weather'. Available: label, lbl_scale, spr_scale, state, style, on_changed, and the properties of every element, such as anchor, pos, size, fill, padding, visible, enabled, tooltip",
        ),
        ("switch a { label: \"Sound\" }", "Unknown layout element 'switch'. Use 'toggle'"),
        ("switch a { }", "Unknown layout element 'switch'. Use 'toggle'"),
        ("row a { }", "Unknown layout element 'row'. Use 'stack' with 'direction: horizontal'"),
        ("column a { }", "Unknown layout element 'column'. Use 'stack' for a vertical arrangement"),
        ("vbox a { }", "Unknown layout element 'vbox'. Use 'stack' for a vertical arrangement"),
        (
            "panel a { background: red }",
            "'background' must be the name of a skin sprite in quotes. Use 'color' for a color, 0xRRGGBB",
        ),
        (
            "panel a { background: 0xff0000 }",
            "'background' must be the name of a skin sprite in quotes. Use 'color' for a color, 0xRRGGBB",
        ),
    ] {
        assert_eq!(page(written), [wanted], "{written}");
    }
    for (written, meant) in [("center_top", "top"), ("middle", "center"), ("right_top", "top_right"), ("middle_left", "left")] {
        let found = page(&format!("panel a {{ anchor: {written} }}"));
        assert_eq!(found.len(), 1, "{written}: {found:?}");
        assert!(found[0].ends_with(&format!(". Did you mean '{meant}'?")), "{written}: {found:?}");
    }
    assert!(page("stack a { direction: row }")[0].ends_with(". Did you mean 'horizontal'?"));
}

/// The running game refuses the whole layout for any of these.
#[test]
fn what_a_layout_can_not_work_out_is_told() {
    for (written, wanted) in [
        ("visible: 1", "'visible' must be true or false"),
        ("intro_time: 300ms", "'intro_time' must be a number of seconds, for example 0.3"),
        ("text: [\"a\"]", "'text' must be text"),
        ("text: scene.Hero.stats.lives as int", "'scene.Hero.stats.lives as int' isn't supported in a layout"),
        ("visible: scene.Hero.stats.lives in [1, 2]", "'scene.Hero.stats.lives in [1, 2]' isn't supported in a layout"),
        ("text: if (scene.Hero.mind.awake) { \"a\" }", "An 'if' expression requires an 'else'"),
        (
            "text: $\"{lives}\"",
            "Unknown name 'lives'. Access the game through 'scene', for example scene.Hero.stats.coins",
        ),
        (
            "size: (wide, 4)",
            "Unknown name 'wide'. Access the game through 'scene', for example scene.Hero.stats.coins",
        ),
    ] {
        assert_eq!(said(written), [format!("T011 {wanted}")], "{written}");
    }
    let none: [&str; 0] = [];
    for right in ["anchor: scene.Hero.mind.side ?? top", "glass: 4", "glass", "size: 80x12", "padding: 4px", "size: (scene.Hero.stats.lives * 8, 4)"] {
        assert_eq!(said(right), none, "{right}");
    }
    let tabs = |tabs: &str| {
        let analysis = game(&format!("layout\ntabs a {{ tabs: {tabs} }}"));
        let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
        found.iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!(tabs("[\"Items\", \"Map\"]"), none);
    assert_eq!(tabs("[\"Items\", Map]"), ["Expected text in quotes: \"Map\""]);
    assert_eq!(tabs("\"Items\""), ["'tabs' must be a list, for example [\"one\", \"two\"]"]);
}

#[test]
fn a_layout_compares_with_the_name_of_a_case() {
    let compared = |with: &str| said(&format!("if scene.Hero.mind.mood == {with} {{ bold }}"));
    let none: [&str; 0] = [];
    assert_eq!(compared("angry"), none);
    assert_eq!(said("text: if (quiet != scene.Hero.mind.mood) { \"!\" } else { \"\" }"), none);
    assert_eq!(compared("\"angry\""), ["P007 Fixed names have no quotes: `angry`. -> angry"]);
    assert_eq!(compared("angri"), ["T019 Mood has no 'angri'. -> angry"]);
    assert_eq!(compared("lost"), ["T010 Case 'lost' of Mood has values. Layouts only support cases without values."]);
    assert_eq!(compared("Mood.angry"), ["T011 Compare with the case name only: 'angry'"]);
    assert_eq!(said("if scene.Hero.mind.called == Ada { bold }"), ["T010 Texts must be in quotes. -> \"Ada\""]);
    assert_eq!(said("if scene.Hero.stats.lives == few { bold }"), ["T010 'few' not found."]);
}

#[test]
fn what_a_layout_reads_has_to_fit_where_it_stands() {
    let none: [&str; 0] = [];
    for right in [
        "visible: scene.Hero.mind.awake",
        "visible: !scene.Hero.mind.awake && scene.Hero.stats.lives > 0",
        "text: scene.Hero.stats.lives",
        "text: scene.Hero.mind.mood",
        "text_scale: scene.Hero.mind.awake ? 1.5 : 1",
        "glass: scene.Hero.stats.lives",
        "text: $\"{scene.Hero.mind.called}: {scene.Hero.stats.coins}\"",
    ] {
        assert_eq!(said(right), none, "{right}");
    }
    for (wrong, message) in [
        (
            "visible: scene.Hero.stats.lives",
            "'visible' must be true or false, but 'scene.Hero.stats.lives' is a number. Use `scene.Hero.stats.lives > 0`.",
        ),
        (
            "if scene.Hero.stats.lives { bold }",
            "A condition must be true or false, but 'scene.Hero.stats.lives' is a number. Use `scene.Hero.stats.lives > 0`.",
        ),
        (
            "text: !(scene.Hero.mind.called) ? \"a\" : \"b\"",
            "A condition must be true or false, but 'scene.Hero.mind.called' is text.",
        ),
        (
            "text_scale: scene.Hero.mind.awake ? scene.Hero.mind.called : 1",
            "'text_scale' must be a number, but 'scene.Hero.mind.called' is text.",
        ),
        (
            "anchor: scene.Hero.mind.awake",
            "'anchor' must be one of its fixed names, but 'scene.Hero.mind.awake' is true or false. Use `scene.Hero.mind.awake ? center : bottom_right`.",
        ),
    ] {
        assert_eq!(said(wrong), [format!("T010 {message}")], "{wrong}");
    }
}

#[test]
fn a_text_with_braces_and_no_dollar() {
    let kept = "W006 `{scene.Hero.stats.coins}` is printed literally. Add `$` before the text to insert the value. -> $\"COINS {scene.Hero.stats.coins}\"";
    assert_eq!(said("text: \"COINS {scene.Hero.stats.coins}\""), [kept]);
    assert_eq!(said("text: \"{scene} {coins}\""), [""; 0]);
}

#[test]
fn a_title_bar_and_a_button_hold_others() {
    let found = |part: &str| -> Vec<String> {
        let analysis = game(&format!("layout\ngroup page {{ {part} }}"));
        let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
        found.iter().map(|finding| finding.message.clone()).collect()
    };
    let none: [&str; 0] = [];
    assert_eq!(found("title_bar title { title: \"Notes\", menu_bar menu { } }"), none);
    assert_eq!(found("button buy { label: \"Buy\", image coin { size: (16, 16) } }"), none);
    let styled = |body: &str| {
        let analysis = game(&format!("layout\nstyle warm {{ color: 0xffffff }}\ngroup page {{ {body} }}"));
        let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
        found.iter().map(|finding| finding.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!(styled("label name { text: \"Buy\", ...warm }"), none);
    let wrong = styled("button buy { label: \"Buy\", ...warm }");
    assert!(wrong.len() == 1 && wrong[0].starts_with("Style 'warm' doesn't fit here: 'button' has no property 'color'"), "{wrong:?}");
    assert_eq!(
        found("label name { text: \"Buy\", image coin { } }"),
        ["'label' can't contain other elements. Use a 'group'"]
    );
}

#[test]
fn the_screen_a_layout_is_made_for() {
    let found = |notes: &str| -> Vec<String> {
        let analysis = game(&format!("layout\n{notes}\ngroup page {{ fill: both }}"));
        let found = analysis.diagnostics("layouts/a.layout.hor").unwrap();
        found.iter().map(|finding| finding.message.clone()).collect()
    };
    let size = "Specify the size of the screen, for example '@design { size: (1920, 1080) }'";
    let fixed = "'@design' only accepts constant values";
    let twice = "Duplicate '@design'. A layout has only one reference screen";
    let other = "Unknown annotation '@desing' in a layout. Use '@preview' or '@design'";
    for (notes, wanted) in [
        ("@design { size: (1600, 900), fit: stretch }", &[][..]),
        ("@design { size: (1600, 900) }\n@preview { scene.Hero.stats.coins: 5 }", &[]),
        ("@design { fit: contain }", &[size]),
        ("@design", &[size]),
        ("@design { size: 5 }", &["'size' must be two numbers, for example (0, 0)"]),
        ("@design { size: scene.Hero.position }", &[fixed]),
        ("@design { size: (1600, 900) }\n@design { size: (800, 450) }", &[twice]),
        ("@desing", &[other]),
        // Above a style they mean the same.
        ("@design { size: 5 }\nstyle warm { width: 5 }", &["'size' must be two numbers, for example (0, 0)"]),
        ("@preview { scene.Hero.stats.coins: 5 }\n@design { size: (1600, 900) }\nstyle warm { width: 5 }", &[]),
        ("@preview { scene.Hero.mind.mood: \"angry\", scene.Hero.stats.is_well: true }", &[]),
        ("@preview { scene.Hero.mind.mood: angry }", &["'angry' has no value in '@preview'. Use a literal. For an enum case, use its name as text: \"angry\""]),
        ("@preview { scene.Hero.mind.mood: Mood.angry }", &["'Mood.angry' has no value in '@preview'. Use a literal. For an enum case, use its name as text: \"angry\""]),
    ] {
        assert_eq!(found(notes), wanted, "{notes}");
    }
    assert_eq!(found("@design { size: (1600, 900), fit: wide }").len(), 1);
    assert_eq!(found("@design { size: (1600, 900), anchor: top }").len(), 1);

    assert_eq!(labels("layout\n@design { | }\ngroup page { }"), ["size", "fit"]);
    assert_eq!(labels("layout\n@design { fit: | }\ngroup page { }"), ["contain", "stretch"]);
    assert!(has(&labels("layout\n|"), "@design"));
    assert!(!has(&labels("layout\n@design { size: (1600, 900) }\n|"), "@design"), "one is enough");
}
