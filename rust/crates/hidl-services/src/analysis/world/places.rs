//! What can stand at a place of a script: a declaration, a statement or a value, and the places with a list of
//! their own, such as behind `on` in a behaviour or in `input.pressed("")`.
use super::documents::{Offer, Offers, Spot, has_word, project_actions, project_names, row};
use super::*;
use hidl_syntax::NodeKind as N;

/// What can be written where the caret is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::analysis) enum Place {
    /// Between the declarations of a file.
    File,
    /// Between the members of a class.
    Class,
    /// Between the members of a struct.
    Struct,
    /// Between the members of a behaviour.
    Behaviour,
    /// Where a statement starts.
    Statement,
    /// Where a value is wanted.
    Value,
    /// Behind a value, where only a word that goes on with it fits.
    After,
}

type Word = (&'static str, &'static [Place], &'static str);
const DECLARED: &[Place] = &[Place::File, Place::Class, Place::Behaviour];
const MEMBERS: &[Place] = &[Place::Class, Place::Behaviour];
const FILE: &[Place] = &[Place::File];
const CODE: &[Place] = &[Place::Statement];
const VALUE: &[Place] = &[Place::Statement, Place::Value];

/// The words of the language, the likely ones of a place first.
const WORDS: &[Word] = &[
    (
        "let",
        &[Place::Statement, Place::File],
        "A name for a value that stays as it is.",
    ),
    (
        "var",
        &[
            Place::Statement,
            Place::File,
            Place::Class,
            Place::Behaviour,
        ],
        "A variable, a value that can change.",
    ),
    (
        "func",
        &[Place::File, Place::Class, Place::Struct, Place::Behaviour],
        "A function.",
    ),
    ("const", DECLARED, "A value known while it is compiled."),
    ("event", MEMBERS, "Something that others can be told of."),
    (
        "invariant",
        &[Place::Class, Place::Struct, Place::Behaviour],
        "What is so for each object at any time, as in `invariant this.has_key when this.is_open;`.",
    ),
    (
        "behaviour",
        FILE,
        "A script for the entities of a scene. It has a line for each event, such as `on fixed_tick(dt)`.",
    ),
    (
        "component",
        FILE,
        "Data that an entity can have, for scenes and behaviours.",
    ),
    (
        "class",
        FILE,
        "A type with functions. Its values are shared, not copied.",
    ),
    (
        "struct",
        FILE,
        "A type with fields that never change, and functions. Its values are copied, not shared.",
    ),
    ("enum", FILE, "A type with a fixed set of names for values."),
    ("type", FILE, "Another name for a type, which can have a range with it, as in `type Percent = int in 0 to 100;`."),
    (
        "test",
        FILE,
        "Something that has to be so, as in `test \"the gate opens\" { assert gate.is_open; }`. `hidl test` runs all tests.",
    ),
    ("interface", FILE, "What a class has to have."),
    ("union", FILE, "A type that is one of several."),
    (
        "extend",
        FILE,
        "Adds functions to a class, from another file as well.",
    ),
    (
        "import",
        FILE,
        "Takes names from another file, as in `import {Point} from \"lib.hor\";`.",
    ),
    (
        "using",
        FILE,
        "Takes names from a namespace, as in `using Game.Data.{Item};`.",
    ),
    ("namespace", FILE, "What the names of this file belong to."),
    (
        "async",
        &[Place::File, Place::Class, Place::Struct, Place::Behaviour, Place::Value],
        "Its call begins at once and goes on beside the one that made it. It gives a `Task`, which `await` waits for and which \
         can be paused and stopped, as in `async func cross_the_bridge() { }`.",
    ),
    (
        "thread",
        &[Place::File, Place::Class, Place::Behaviour, Place::Value],
        "Runs on another core. A call of it gives a `Task` that `await` waits for.",
    ),
    (
        "if",
        VALUE,
        "Goes on only when the condition is true. It has a value as well, with `else`.",
    ),
    (
        "else",
        &[Place::After],
        "What happens when the condition isn't true.",
    ),
    (
        "requires",
        &[Place::After],
        "What has to be so before the function runs, as in `requires amount > 0`. Who calls it has to see to that.",
    ),
    (
        "ensures",
        &[Place::After],
        "What is so when the function is done, as in `ensures result >= 0`.",
    ),
    (
        "once",
        &[Place::Statement, Place::File, Place::Class, Place::Behaviour],
        "Runs only the first time, as in `once this.steps > 100 { }` or `once func open() { }`. Each object remembers for itself \
         that it did.",
    ),
    (
        "when",
        CODE,
        "Runs each time that the condition becomes true, as in `when this.health < 20 { }`, and not again while it stays true.",
    ),
    (
        "for",
        CODE,
        "Does something with each item, as in `for item in items { }`.",
    ),
    ("while", CODE, "Goes on as long as the condition is true."),
    ("return", CODE, "Leaves the function, with its result."),
    (
        "throw",
        CODE,
        "Leaves the function because something went wrong, as in `throw \"There is no price\";`. What called it can take care of that with `try`.",
    ),
    (
        "assert",
        CODE,
        "What has to be so here, as in `assert stack.length == 3;`. If it isn't, the program or the test ends with both sides of the \
         comparison. A published game leaves the line out.",
    ),
    ("break", CODE, "Leaves the loop."),
    ("continue", CODE, "Goes on with the next round of the loop."),
    ("true", &[Place::Value], "Yes."),
    ("false", &[Place::Value], "No."),
    (
        "null",
        &[Place::Value],
        "No value. Only a type with a `?` can have it.",
    ),
    (
        "await",
        VALUE,
        "Waits for a task or for a time, as in `await 10fr`, without holding up the game.",
    ),
    (
        "match",
        VALUE,
        "Picks by what a value is, as in `match mood { calm => 0, _ => 1 }`.",
    ),
    (
        "try",
        VALUE,
        "Goes on when something fails, with another value as in `try load() else null`, or with a block as in `try { … } catch (error) { … }`.",
    ),
    (
        "catch",
        &[Place::After],
        "What happens when it fails, and why it did, as in `catch (error) { println(error.message); }`.",
    ),
    (
        "new",
        &[Place::Value],
        "Makes an object with these fields, as in `new { x: 1 }`.",
    ),
    (
        "par",
        VALUE,
        "`par map(list, f)` spreads the work over the cores of the processor.",
    ),
    (
        "as",
        &[Place::After],
        "Makes the value one of another type, as in `count as float`.",
    ),
    (
        "is",
        &[Place::After],
        "Whether an object is one of a class. Inside of `if animal is Dog { }` the name is a `Dog`.",
    ),
    (
        "in",
        &[Place::After],
        "Whether a list has this item, a map this key, a text this part or a range this number, as in `\"Ann\" in ages`.",
    ),
    (
        "to",
        &[Place::After],
        "Up to this value, which is in the range as well, as in `for i in 1 to 6`. In `1..6` the 6 isn't.",
    ),
    (
        "with",
        &[Place::After],
        "A copy with some fields changed, as in `item with { worth: 2 }`.",
    ),
    (
        "within",
        &[Place::After],
        "How long `await` waits at most, as in `await task within 30fr`.",
    ),
    (
        "static",
        MEMBERS,
        "It belongs to the class itself and not to each object, as in `static func make(): Hero`, which others call as \
         `Hero.make()`.",
    ),
    (
        "override",
        &[Place::Class],
        "A function that takes the place of one of the class below, as in `override func name(): text => \"cat\";`.",
    ),
    (
        "open",
        &[Place::File, Place::Class],
        "Others may build on it. In front of a class for `class Dog: Animal`, in front of a function so that it can \
         be replaced.",
    ),
    (
        "abstract",
        &[Place::File, Place::Class],
        "A function without a body, that each class above has to write, or a class with such functions.",
    ),
];
/// What `once`, `when` and `to` do where they stand, each with how it is written there.
const IN_PLACE: [(&str, &str); 14] = [
    (
        "once condition { … }",
        "Runs the first time that the condition is true, and never again. Each object remembers that for itself, and in a function \
         without an object the program does. In a game, reloading a script keeps it.",
    ),
    (
        "once func name() { … }",
        "Runs at its first call. Each later call gives what the first one gave. `name.reset()` lets it run again. Each object \
         remembers that for itself.",
    ),
    (
        "when condition { … }",
        "Runs each time that the condition becomes true, and not again while it stays true. An `if` in its place would run each \
         time it gets here. Each object remembers that for itself.",
    ),
    ("value when condition => …", "This case of the `match` counts only if the condition is true as well."),
    (
        "on change name(old) { … }",
        "Runs each time that this variable has got another value, whoever set it. `old` is the value from before, and it can be \
         left out. The same value again starts nothing. What is changed inside of a list, a map or an object is no other value.",
    ),
    ("first to last", "The values from the first to the last, and the last one is among them. In `first..last` it isn't."),
    (
        "test \"a sentence\" { … }",
        "`hidl test` runs it. It is good when no `assert` in it fails and nothing else goes wrong. With `(size: int in 1 to 64)` \
         behind the sentence it runs for many sizes, the ends first. With `@scene(scenes.Level)` in front it runs in that scene. A published game has no tests in it.",
    ),
    (
        "assert condition, \"what is wrong\";",
        "What has to be so here. If it isn't, the program or the test ends with both sides of the comparison, and with the text behind \
         it if there is one. A published game leaves the line out, so nothing in it may change anything.",
    ),
    ("type Name = …;", "Another name for a type, which can have a range with it, as in `type Percent = int in 0 to 100;`."),
    (
        "requires condition",
        "What has to be so before the function runs. If it isn't, the line that called the function has a mistake, and the message shows \
         that one. What the player can do wrong belongs into an `if`. A published game leaves the rule out.",
    ),
    (
        "ensures condition",
        "What is so when the function is done, wherever it returns. `result` is what it gives, and `old(count)` what something was \
         before it ran. A published game leaves the rule out.",
    ),
    (
        "invariant condition;",
        "What is so for each object at any time. It is looked at when the object is made, when a function of it that changed something \
         is done, and when something else changed it. A published game leaves the rule out.",
    ),
    ("rule when condition", "The rule counts only where this is so, as in `invariant this.has_key when this.is_open;`."),
    ("old(value)", "What this was before the function ran, as in `ensures this.gold == old(this.gold) - price`."),
];
const BASE: &str = "What a replaced function did before, as in `base.name()`.";
/// Functions of the language that the other tables don't have.
const FUNCTIONS: &[(&str, &str, &str)] = &[
    ("println", "(value)", "Writes a line to the output."),
    (
        "print",
        "(value)",
        "Writes to the output, without going to the next line.",
    ),
    (
        "read_line",
        "(): text?",
        "Waits for a line somebody types into the terminal, as in `let name = read_line() ?? \"\";`.",
    ),
    (
        "all",
        "(tasks): Task",
        "Done when all of the tasks are, as in `await all(a, b)`.",
    ),
    (
        "race",
        "(tasks): Task",
        "Done when the first of the tasks is. The others are stopped.",
    ),
    (
        "freeze",
        "(value)",
        "The value as one that nobody can change any more.",
    ),
];
/// The engine's functions for a behaviour.
pub(in crate::analysis) const IN_GAME: &[(&str, &str, &str)] = &[
    (
        "spawn",
        "(prefab, at)",
        "Puts a copy of a prefab into the scene, as in `spawn(prefabs.coin, at: me.position)`. Values for the behaviour that \
         is written `for prefabs.coin` stand behind it, as in `worth: 5`.",
    ),
    (
        "destroy",
        "(target)",
        "Takes an entity out of the scene at the end of the tick. `destroy(me)` is this one.",
    ),
    (
        "quit",
        "()",
        "Ends the game after this tick, as in `if input.pressed(quit) { quit(); }`.",
    ),
    (
        "change_scene",
        "(scene, fade)",
        "Goes to another scene after this tick, as in `change_scene(scenes.cave)`. Values for the behaviour that is \
         written `for scenes.cave` stand behind it, as in `door: \"west\"`. `fade` is how long the change takes, `0s` for \
         at once.",
    ),
    (
        "save",
        "(name: text, value)",
        "Keeps a value for the next time the game is played, as in `save(\"progress\", progress)`: a number, a text, a \
         list, a map or a struct. `null` takes it away.",
    ),
    (
        "load",
        "(name: text): dynamic",
        "What `save` kept under this name, or `null`, as in `let best: int = load(\"best\") ?? 0;`.",
    ),
];
/// The names a behaviour has from the engine.
const ROOTS: &[(&str, &str)] = &[
    (
        "me",
        "The entity this behaviour is on, with its components.",
    ),
    (
        "nodes",
        "The entities below this one, by names that are there once. `me.Hand.Hat` is the way to one.",
    ),
    (
        "input",
        "What the player holds and presses, as in `input.pressed(\"jump\")`.",
    ),
    ("prefabs", "The prefabs of the project, for `spawn`."),
    ("scene", "The entities of the scene, by their names."),
    ("scenes", "The scenes of the project, for `change_scene`."),
    ("world", "Finds entities, as in `world.query(\"enemy\")`."),
    ("layers", "The layers of `project.hor`."),
    ("tags", "The tags of `project.hor`."),
    ("actions", "The actions of `project.hor`."),
    ("pipeline", "How the scene is rendered."),
    ("debug", ""),
    ("physics2d", ""),
    ("physics3d", ""),
    ("pipeline3d", ""),
    ("weather", "The weather of the scene as it is now, as in `weather.change(rain: 0.8, time: 20s)`."),
    ("environment", "The sky, the light, the fog and the look of the scene, as in `environment.fog.density = 0.02;`."),
    ("environments", "The presets of the project for the environment, as in `environment.blend_to(environments.storm, time: 20s)`."),
    ("water3d", "The lakes and pools of the scene, as in `water3d.at(me.position)`."),
    ("cutscene", "Scenes that play by themselves, as in `cutscene.play(this.crossing(), skip: confirm)`."),
];
/// What a behaviour can answer: its name, what is written for it, and when it is called.
const EVENTS: &[(&str, &str, &str)] = &[
    (
        "ready",
        "ready {\n\t$0\n}",
        "Once, when the entity comes into the scene.",
    ),
    (
        "fixed_tick",
        "fixed_tick(dt) {\n\t$0\n}",
        "At a steady rate, 60 times a second when the scene says nothing else. Movement and rules belong here. `dt` \
         are the seconds since the last one.",
    ),
    (
        "tick",
        "tick(dt) {\n\t$0\n}",
        "As often as `fixed_tick`, after the physics and the animations. For what follows them, such as a camera.",
    ),
    (
        "enable",
        "enable {\n\t$0\n}",
        "When the entity is switched on again.",
    ),
    (
        "disable",
        "disable {\n\t$0\n}",
        "When the entity is switched off, and before it is destroyed.",
    ),
    (
        "destroy",
        "destroy {\n\t$0\n}",
        "Before the entity is taken out of the scene.",
    ),
    (
        "reload",
        "reload(old) {\n\t$0\n}",
        "After the script was changed while the game runs. `old` has the values from before.",
    ),
    (
        "quit",
        "quit {\n\t$0\n}",
        "When the game ends, also when its window is closed. Here a game can save. All of them together have one second.",
    ),
];
/// Words behind which a value starts, and not a word that goes on with one.
const OPENS_VALUE: &[&str] = &[
    "return", "throw", "assert", "in", "await", "else", "match", "try", "within", "when", "once", "if", "while",
];
/// Words with a new name behind them.
const NAMES: &[&str] = &[
    "let",
    "var",
    "const",
    "func",
    "class",
    "struct",
    "enum",
    "interface",
    "component",
    "behaviour",
    "union",
    "event",
    "style",
    "type",
];

/// Whether this is the head of a class with something behind its `:`.
fn builds_on(head: &[&str]) -> bool {
    let mut open = 0;
    head.contains(&"class")
        && head.iter().any(|&word| {
            match word {
                "(" => open += 1,
                ")" => open -= 1,
                _ => {}
            }
            open == 0 && word == ":"
        })
}

fn starts_block(words: &[&str], opener: u8) -> Place {
    let has = |wanted: &str| words.contains(&wanted);
    match () {
        () if opener == 0 => Place::File,
        () if opener != b'{' => Place::Value,
        () if has("func") || words.first() == Some(&"on") || names_a_test(words) => Place::Statement,
        () if has("behaviour") => Place::Behaviour,
        () if has("struct") => Place::Struct,
        () if has("class") || has("extend") || has("interface") => Place::Class,
        () if matches!(words.last(), Some(&("=>" | ")" | "else" | "try")))
            || words
                .first()
                .is_some_and(|word| ["for", "par", "if", "while", "else", "once", "when"].contains(word)) =>
        {
            Place::Statement
        }
        () => Place::Value,
    }
}

/// Where a function or a type says what has to be so.
#[derive(Clone, Copy, Default)]
struct Ruled {
    /// `requires`, `ensures` or `invariant`, when the caret is in the condition behind it.
    word: Option<&'static str>,
    /// Whether the condition behind its `when` has begun.
    is_guarded: bool,
    /// Whether the head of a function is there and its body isn't, so that `requires` and `ensures` can follow.
    is_head: bool,
}

/// Reads what stands in front of the caret from the beginning of its line or its entry on.
fn ruled(words: &[&str]) -> Ruled {
    let mut told = Ruled::default();
    let (mut open, mut is_function) = (0, false);
    for (at, &word) in words.iter().enumerate() {
        match word {
            "(" | "[" | "{" => open += 1,
            ")" | "]" | "}" => {
                open -= 1;
                told.is_head |= open == 0 && is_function;
            }
            _ if open != 0 => {}
            // `func(int)` is a type.
            "func" => is_function = words.get(at + 1) != Some(&"("),
            "=>" => return Ruled::default(),
            "requires" if told.is_head => told = Ruled { word: Some("requires"), is_guarded: false, ..told },
            "ensures" if told.is_head => told = Ruled { word: Some("ensures"), is_guarded: false, ..told },
            "invariant" if at == 0 => told.word = Some("invariant"),
            "when" => told.is_guarded = true,
            _ => {}
        }
    }
    told.is_head &= open == 0 && words.last() != Some(&":");
    told
}

/// Whether a function ends like this without its body, so that the next line still belongs to it.
pub(super) fn wants_a_body(words: &[&str]) -> bool {
    ruled(words).is_head
}

/// Whether this is the `old` of `old(count)` behind an `ensures`.
pub(in crate::analysis) fn is_from_before(ast: &Ast, word: Span) -> bool {
    word.text(ast.source()) == Some("old")
        && ast.nodes.iter().any(|node| node.kind == N::Call && node.children.first().is_some_and(|&callee| ast.nodes[callee].span == word))
        && (0..ast.nodes.len()).any(|id| {
            let around = ast.nodes[id].span;
            around.start <= word.start && word.end <= around.end && ast.rule(id).is_some_and(|rule| rule.word == "ensures")
        })
}

/// Whether this is the head of a test, `test "the door opens"`.
fn names_a_test(words: &[&str]) -> bool {
    words.windows(2).any(|pair| pair[0] == "test" && pair[1].starts_with('"'))
}

/// What hover says on words such as `once`, `to` and `requires`, in a place where they are words of the language.
pub(in crate::analysis) fn word_in_place(ast: &Ast, byte: usize) -> Option<(Span, &'static str, &'static str)> {
    let here = |span: Span| span.start <= byte && byte < span.end;
    let token = ast.tokens.get(ast.tokens.partition_point(|token| token.span.end <= byte)).filter(|token| here(token.span))?;
    let words = ["once", "when", "change", "to", "test", "assert", "type", "requires", "ensures", "invariant", "old"];
    let word = token.span.text(ast.source()).filter(|word| words.contains(word))?;
    let is_word = || ast.words_in_place().any(|span| span == token.span);
    let at = match ast.remembering_words().find(|(span, _)| *span == token.span) {
        Some(_) if word == "change" => 4,
        Some((_, id)) if ast.nodes[id].kind == N::Function => 1,
        Some(_) if word == "once" => 0,
        Some(_) => 2,
        None if word == "to" && is_word() => 5,
        None if word == "test" && is_word() => 6,
        None if word == "assert" && is_word() => 7,
        None if word == "type" && is_word() => 8,
        None if word == "requires" && is_word() => 9,
        None if word == "ensures" && is_word() => 10,
        None if word == "invariant" && is_word() => 11,
        None if word == "when" && in_front_of_guard(ast, token.span) => 3,
        None if word == "when" && is_word() => 12,
        None if is_from_before(ast, token.span) => 13,
        None => return None,
    };
    let (written, doc) = IN_PLACE[at];
    Some((token.span, written, doc))
}

/// `landed(speed) when speed > 100 => …` in a `match`.
fn in_front_of_guard(ast: &Ast, word: Span) -> bool {
    let arms = (0..ast.nodes.len()).filter_map(|id| ast.arm(id));
    let mut guards = arms.filter_map(|arm| Some((ast.nodes[*arm.patterns.last()?].span.end, ast.nodes[arm.guard?].span.start)));
    guards.any(|(before, after)| before <= word.start && word.end <= after)
}

impl Spot<'_> {
    fn header(&self, frame: &documents::Frame) -> Vec<&str> {
        self.words(frame.header.clone())
    }

    /// Whether this is the block of `@scene(…) test "the door opens" { … }`. The annotations can be on lines of their own.
    fn is_test(&self, frame: &documents::Frame) -> bool {
        let header = self.header(frame);
        if !names_a_test(&header) {
            return false;
        }
        let words = self.words(0..frame.header.end);
        let mut at = frame.header.start;
        while at > 0 {
            let mut name = at - 1;
            if words[name] == ")" {
                let mut open = 0;
                loop {
                    open += i32::from(words[name] == ")") - i32::from(words[name] == "(");
                    if name == 0 {
                        break;
                    }
                    name -= 1;
                    if open == 0 {
                        break;
                    }
                }
            }
            if name == 0 || words[name - 1] != "@" {
                break;
            }
            if words[name] == "scene" {
                return true;
            }
            at = name - 1;
        }
        header.windows(2).any(|words| words == ["@", "scene"])
    }

    /// Where the caret is, `start` being the beginning of the word at it.
    fn place(&self) -> Place {
        let count = self.tokens.len();
        let frame = self.frame();
        let block = starts_block(&self.header(frame), frame.opener);
        let entry = self.line();
        let Some(&last) = self.words(count.saturating_sub(1)..count).first() else {
            return block;
        };
        if block != Place::Value {
            // `if (…)` and `for (…)` have a statement behind them, and an annotation a declaration.
            let head = matches!(entry.first(), Some(&("if" | "while" | "for" | "par" | "once" | "when" | "@")))
                && last == ")";
            if entry.is_empty() && !self.goes_on(last) || last == "else" || head {
                return block;
            }
        }
        let kind = self.tokens[count - 1].kind;
        let finished = match kind {
            TokenKind::Word => {
                // Behind the `to` of a range stands its last value. Anywhere else it is a name.
                let is_sign = last == "to" && entry.len() > 1 && self.begins_range(&entry[..entry.len() - 1]);
                let is_rule = matches!(last, "requires" | "ensures" | "invariant") && ruled(&entry).word == Some(last);
                !is_sign && !is_rule && !OPENS_VALUE.contains(&last) && !["new", "async", "thread", "par"].contains(&last)
            }
            TokenKind::String | TokenKind::Text | TokenKind::Decimal | TokenKind::Measure => true,
            // What stands behind `catch (error)` is a value.
            _ => matches!(last, ")" | "]") && !matches!(self.words(count.saturating_sub(4)..count)[..], ["catch", "(", _, ")"]),
        };
        if finished && !(entry.is_empty() && frame.opener != b'{') {
            Place::After
        } else {
            Place::Value
        }
    }

    /// Where the value ends whose cases the block around the caret has.
    fn picked(&self) -> Option<usize> {
        let header = self.frame().header.clone();
        let words = self.words(header.clone());
        let last = match words.as_slice() {
            _ if words.contains(&"match") => header.end.checked_sub(1)?,
            _ => return None,
        };
        Some(self.tokens[last].span.end)
    }

    /// Whether a line that ends like this goes on in the next one.
    fn goes_on(&self, last: &str) -> bool {
        matches!(
            last,
            "=" | "+"
                | "-"
                | "*"
                | "/"
                | "%"
                | "&&"
                | "||"
                | "=="
                | "!="
                | "<"
                | ">"
                | "<="
                | ">="
                | "??"
                | "=>"
                | "+="
                | "-="
                | "*="
                | "/="
                | "("
                | "["
                | ","
                | "."
                | "!"
                | "?"
        )
    }

    /// The words of the statement the caret is in.
    fn line(&self) -> Vec<&str> {
        self.words(self.frame().entry..self.tokens.len())
    }

    /// What the function or the type around the caret says of what has to be so, also when brackets are open there.
    fn ruled(&self) -> Ruled {
        for frame in self.frames.iter().rev() {
            let told = ruled(&self.words(frame.entry..self.tokens.len()));
            if told.word.is_some() || told.is_head {
                return told;
            }
            if frame.opener == b'{' {
                break;
            }
        }
        Ruled::default()
    }

    /// The names that are being declared by the statements around the caret, which can't be used in them yet.
    fn being_declared(&self) -> Vec<Span> {
        let ends = self.frames[1..].iter().map(|frame| frame.header.clone());
        let mut lines: Vec<_> = ends.collect();
        lines.push(self.frame().entry..self.tokens.len());
        // The names of a loop aren't there yet in what the loop goes through, `for i, (a, b) in |` and `for (i in |`.
        let entry = self.frame().entry;
        let words = self.words(entry..self.tokens.len());
        let is_loop = words.first() == Some(&"for") || self.words(entry.saturating_sub(2)..entry) == ["for", "("];
        let end = words.iter().position(|word| *word == "in").filter(|_| is_loop).unwrap_or(0);
        let item = self.tokens[entry..entry + end].iter().map(|token| token.span);
        let named = lines.into_iter().filter_map(|line| {
            let words = self.words(line.clone());
            let at = words
                .iter()
                .position(|word| matches!(*word, "let" | "var" | "const"))?;
            let value = words.iter().position(|word| *word == "=")?;
            (at + 1 < value).then(|| self.tokens[line.start + at + 1].span)
        });
        named.chain(item).collect()
    }

    /// The word that begins the block which ends before the caret, `if` or `try` for one that goes on with `else`.
    pub(super) fn after_block(&self) -> Option<&str> {
        let mut depth = 0;
        let mut block = None;
        let mut first = None;
        for at in (0..self.tokens.len()).rev().take(4000) {
            let word = self.words(at..at + 1)[0];
            match word {
                "}" | ")" | "]" if block.is_none() || word != "}" => depth += 1,
                "{" | "(" | "[" if depth > 0 => {
                    depth -= 1;
                    if depth == 0 && block.is_none() {
                        block = Some(at);
                        continue;
                    }
                }
                _ if depth > 0 => {}
                // Before the head of the block.
                _ if block.is_none() || matches!(word, ";" | "{" | "}") => break,
                _ => {}
            }
            if block.is_some() && depth == 0 {
                first = Some(word);
                if matches!(word, "if" | "try") {
                    break;
                }
            }
        }
        first
    }

    /// Whether a range can go on at the caret, `for i in 1 `, `items[2 `, and has no end yet.
    fn in_range(&self) -> bool {
        self.begins_range(&self.line())
    }

    fn begins_range(&self, line: &[&str]) -> bool {
        match line.iter().rposition(|word| matches!(*word, "in" | "to" | ".." | "&&" | "||")) {
            Some(at) => line[at] == "in" && at + 1 < line.len(),
            // `items[2 `, and not the list `[2 `.
            None => {
                let header = self.header(self.frame());
                let is_value = |word: &&str| word.ends_with(|end: char| end.is_alphanumeric() || matches!(end, '_' | ')' | ']'));
                self.frame().opener == b'[' && header.last().is_some_and(is_value) && !header.last().is_some_and(|word| OPENS_VALUE.contains(word))
            }
        }
    }
    /// Whether the `try` in the line of the caret has its first side, and not yet a second.
    fn after_try(&self) -> bool {
        let line = self.line();
        let last = line.iter().rposition(|word| matches!(*word, "try" | "else" | "catch"));
        last.is_some_and(|at| line[at] == "try" && at + 1 < line.len())
    }
}

/// What a place says about the order of its list.
pub(in crate::analysis) struct Order {
    pub place: Place,
    /// Or in a test in a scene.
    in_behaviour: bool,
    in_test: bool,
    is_3d: bool,
    in_type: bool,
    /// In a class with something behind its `:`.
    builds_on: bool,
    after_if: bool,
    after_try: bool,
    after_await: bool,
    /// Whether a range has begun, behind `in` or in the brackets of a list.
    after_in: bool,
    rules: Ruled,
    /// What stands before the caret, `spawn (` or `for ( item in`.
    before: Vec<String>,
    declared: Vec<Span>,
}

/// Whether what stands behind `walk_to (` or `facing :` can be an entity as well as a position.
fn takes_a_place(name: &str, sign: &str) -> bool {
    let methods = D3.usable().flat_map(|part| part.members).filter(|member| member.kind == MemberKind::Method);
    methods.into_iter().any(|method| match sign {
        "(" => method.name == name && method.params.first().is_some_and(|param| param.ty == "place"),
        ":" => method.params.iter().any(|param| param.name == name && param.ty == "place"),
        _ => false,
    })
}

impl Order {
    /// How much more likely than others something of this kind is here. Less than what a better match of the
    /// letters is worth.
    pub fn weight(&self, candidate: &Candidate) -> i64 {
        // What a loop goes through is a list most of the time.
        let list = candidate
            .ty
            .as_deref()
            .is_some_and(|ty| ty.starts_with("list"));
        let loops = self.before.last().is_some_and(|word| word == "in") && list;
        i64::from(loops) * 60
            + match candidate.kind {
                CompletionKind::Variable | CompletionKind::Constant | CompletionKind::Field => 45,
                CompletionKind::Class
                | CompletionKind::Struct
                | CompletionKind::Enum
                | CompletionKind::Interface
                    if self.place == Place::Statement =>
                {
                    -30
                }
                CompletionKind::Class
                | CompletionKind::Struct
                | CompletionKind::Enum
                | CompletionKind::Interface => -10,
                _ => 0,
            }
    }

    /// Whether this can't be meant here, such as the variable of `let a = ` in its own value.
    pub fn is_out(&self, symbol: &semantic::Symbol) -> bool {
        self.declared.contains(&symbol.span)
            || symbol.kind == N::Function && EVENTS.iter().any(|event| event.0 == symbol.name)
    }

    /// The words of the language that fit here, each with how likely it is.
    pub fn words(&self) -> Vec<(Candidate, i64)> {
        let mut out = Vec::new();
        // How many of them stand in front. One that is wanted less often has the place of the word in front of it, so that it
        // doesn't move all the others behind the functions.
        let mut at = -1;
        for &(word, places, doc) in WORDS {
            at += i64::from(!matches!(word, "invariant" | "type" | "test" | "requires" | "ensures" | "assert" | "to"));
            let fits = match word {
                "else" if self.after_if => self.place == Place::Statement,
                "else" | "catch" => self.after_try,
                "within" => self.after_await && self.place == Place::After,
                "to" => self.after_in && self.place == Place::After,
                "requires" | "ensures" => self.rules.is_head && self.place == Place::After,
                "as" | "is" | "with" if self.rules.is_head && self.rules.word.is_none() => false,
                "when" if self.place == Place::After => self.rules.word.is_some() && !self.rules.is_guarded,
                _ => places.contains(&self.place),
            };
            if !fits {
                continue;
            }
            let mut candidate = Candidate::new(word);
            candidate.kind = CompletionKind::Keyword;
            candidate.documentation = Some(doc.to_owned());
            candidate.ty = matches!(word, "true" | "false").then(|| "bool".to_owned());
            let first = if self.place == Place::Value { 14 } else { 44 };
            out.push((
                candidate,
                match word {
                    "else" => 60,
                    "catch" => 59,
                    "requires" => 58,
                    "ensures" => 57,
                    "when" if self.place == Place::After => 56,
                    _ => first - at,
                },
            ));
        }
        if self.place == Place::After {
            return out;
        }
        if self.rules.word == Some("ensures") {
            let mut result = Candidate::new("result");
            result.kind = CompletionKind::Variable;
            result.documentation = Some("What the function gives.".to_owned());
            out.push((result, 70));
            let (written, doc) = IN_PLACE[13];
            let mut old = Candidate::new("old");
            old.kind = CompletionKind::Function;
            old.detail = written.strip_prefix("old").map(str::to_owned);
            old.documentation = Some(doc.to_owned());
            out.push((old, 52));
        }
        if self.in_type {
            let mut this = Candidate::new("this");
            this.kind = CompletionKind::Keyword;
            this.documentation =
                Some("What this function belongs to, with its fields and functions.".to_owned());
            out.push((this, 50));
        }
        if self.builds_on {
            let mut base = Candidate::new("base");
            base.kind = CompletionKind::Keyword;
            base.documentation = Some(BASE.to_owned());
            out.push((base, 48));
        }
        let awaited = self.before.last().is_some_and(|word| word == "await");
        let engine = if self.is_3d { &D3 } else { &D2 };
        let of_engine = engine.functions.iter().map(|function| (function.name, function.signature(), function.doc));
        let in_game = IN_GAME.iter().map(written).chain(of_engine);
        let in_game = self.in_behaviour.then_some(in_game).into_iter().flatten();
        for (at, (name, detail, doc)) in in_game.chain(FUNCTIONS.iter().map(written)).enumerate() {
            let mut candidate = Candidate::new(name);
            candidate.kind = CompletionKind::Function;
            candidate.detail = Some(detail);
            candidate.documentation = Some(doc.to_owned());
            let likely = match name {
                "all" | "race" if awaited => 80,
                _ if self.place == Place::Value => -5,
                _ => 24,
            };
            out.push((candidate, likely - at as i64));
        }
        out
    }
}

/// The kinds of files that the text which begins at `string` can name: the sound that `play_sound` plays, or what is put
/// into a field such as `me.sprite.asset`.
fn files_wanted(ast: &Ast, string: usize) -> Option<&'static [&'static str]> {
    let before = ast.tokens[..ast.tokens.partition_point(|token| token.span.start < string)].iter().rev();
    let words = before.filter(|token| !token.kind.is_trivia()).map(|token| token.span.text(ast.source()).unwrap_or(""));
    let [last, name, first] = <[&str; 3]>::try_from(words.take(3).collect::<Vec<_>>()).ok()?;
    match (first, name, last) {
        (_, "play_sound", "(") | ("(" | ",", "audio", ":") | (".", "audio", "=") => Some(&["audio"]),
        (".", "asset", "=") => Some(&["sprites", "models", "maps"]),
        (".", "font", "=") => Some(&["fonts"]),
        (".", "layout", "=") => Some(&["layouts"]),
        _ => None,
    }
}

/// An entry of [`IN_GAME`] or [`FUNCTIONS`] as one of the engine's table.
fn written(&(name, params, doc): &(&'static str, &'static str, &'static str)) -> (&'static str, String, &'static str) {
    (name, params.to_owned(), doc)
}

/// How a file in `folder` writes the path of another one.
fn relative(folder: &str, other: &str) -> String {
    let (from, to): (Vec<_>, Vec<_>) = (folder.split('/').filter(|part| !part.is_empty()).collect(), other.split('/').collect());
    let common = from.iter().zip(&to).take_while(|(one, other)| one == other).count();
    let up = "../".repeat(from.len() - common);
    up + &to[common..].join("/")
}

impl Analysis {
    /// Where the caret is in a script.
    pub(in crate::analysis) fn order_at(&self, path: &str, start: usize) -> Option<Order> {
        let ast = &queries::parse(&self.db, self.source(path).ok()?).ast;
        let spot = Spot::read(ast, start);
        let blocks: Vec<_> = spot
            .frames
            .iter()
            .map(|frame| starts_block(&spot.header(frame), frame.opener))
            .collect();
        let in_test = spot.frames.iter().any(|frame| spot.is_test(frame));
        Some(Order {
            place: spot.place(),
            in_behaviour: in_test || blocks.contains(&Place::Behaviour),
            in_test,
            is_3d: self.is_3d(),
            in_type: [Place::Behaviour, Place::Class, Place::Struct]
                .iter()
                .any(|place| blocks.contains(place)),
            builds_on: spot
                .frames
                .iter()
                .any(|frame| builds_on(&spot.header(frame))),
            after_if: spot.line().is_empty() && spot.after_block() == Some("if"),
            after_try: spot.after_try() || spot.line().is_empty() && spot.after_block() == Some("try"),
            after_await: spot.line().contains(&"await"),
            after_in: spot.in_range(),
            rules: spot.ruled(),
            before: {
                let count = spot.tokens.len();
                let words = spot.words(count.saturating_sub(2)..count);
                words.into_iter().map(str::to_owned).collect()
            },
            declared: spot.being_declared(),
        })
    }

    /// The names the engine gives a behaviour, the likely ones first.
    pub(in crate::analysis) fn engine_names(
        &self,
        path: &str,
        byte: usize,
        order: &Order,
    ) -> Vec<(Candidate, i64)> {
        if order.place == Place::After {
            return Vec::new();
        }
        if !order.in_behaviour {
            // These two work in every function of a game.
            let scenes = self.world_namespace(path, byte, "scenes");
            if !matches!(order.place, Place::Statement | Place::Value)
                || scenes.is_none_or(|scenes| scenes.children().is_empty())
            {
                return Vec::new();
            }
            let row = |&(name, _, doc): &(&str, &str, &str), kind| {
                let mut candidate = Candidate::new(name);
                candidate.kind = kind;
                candidate.documentation = Some(doc.to_owned());
                candidate
            };
            let call = IN_GAME
                .iter()
                .filter(|(name, ..)| matches!(*name, "change_scene" | "save" | "load"));
            let call = call.map(|function| {
                let mut candidate = row(function, CompletionKind::Function);
                candidate.detail = Some(function.1.to_owned());
                (candidate, 4)
            });
            let root = ROOTS.iter().filter(|(name, _)| *name == "scenes");
            let wanted =
                matches!(&order.before[..], [call, open] if matches!(&call[..], "change_scene" | "scene") && open == "(");
            let root = root.map(|&(name, doc)| {
                (
                    row(&(name, "", doc), CompletionKind::Module),
                    if wanted { 80 } else { 0 },
                )
            });
            let named = self.names_of(path, byte, "scenes").into_iter().filter(|_| wanted);
            return named.map(|scene| (scene, 90)).chain(call).chain(root).collect();
        }
        let named = match order.before.as_slice() {
            [call, open] if open == "(" && call == "spawn" => self.names_of(path, byte, "prefabs"),
            [call, open] if open == "(" && call == "change_scene" => self.names_of(path, byte, "scenes"),
            [call, open] if open == "(" && call == "blend_to" => self.names_of(path, byte, "environments"),
            [name, sign] if self.is_3d() && takes_a_place(name, sign) => self.names_of(path, byte, "scene"),
            _ => Vec::new(),
        };
        let there = ROOTS.iter().enumerate().filter_map(|(at, &(name, doc))| {
            let member = self.world_namespace(path, byte, name);
            // A test is on no entity.
            if order.in_test && matches!(name, "me" | "nodes") {
                return None;
            }
            if !matches!(name, "me" | "input" | "world" | "pipeline")
                && member
                    .as_ref()
                    .is_none_or(|member| member.children().is_empty())
            {
                return None;
            }
            let own = member.map_or("", |member| member.doc);
            let mut candidate = Candidate::new(name);
            candidate.kind = CompletionKind::Module;
            candidate.documentation = Some(if doc.is_empty() { own } else { doc }.to_owned())
                .filter(|doc| !doc.is_empty());
            let wanted = match order.before.as_slice() {
                [call, open] if open == "(" => {
                    self.is_3d() && name == "scene" && takes_a_place(call, open)
                        || call == "spawn" && name == "prefabs"
                        || call == "change_scene" && name == "scenes"
                        || call == "blend_to" && name == "environments"
                        || call == "destroy" && name == "me"
                }
                _ => false,
            };
            Some((candidate, 48 - 6 * at as i64 + if wanted { 80 } else { 0 }))
        });
        named.into_iter().map(|name| (name, 140)).chain(there).collect()
    }

    /// `prefabs.coin` and the others of `root`, each as a whole.
    fn names_of(&self, path: &str, byte: usize, root: &str) -> Vec<Candidate> {
        let all = self.world_namespace(path, byte, root);
        let rows = all.iter().flat_map(|all| all.children()).map(|(name, member)| {
            let mut candidate = Candidate::new(format!("{root}.{name}"));
            candidate.kind = receiver::world_kind(member.kind);
            candidate.documentation = self.world_documentation(member);
            candidate.catalogue_id = Some(completion::NAMED);
            candidate
        });
        rows.collect()
    }

    /// The whole list of a place in a script where only certain things fit.
    /// The names that can stand for themselves here, as `coin` in `world.query(coin)`, and the texts of the script.
    fn known_names(&self, path: &str, byte: usize, start: usize) -> Option<Vec<Offer>> {
        let file = self.source(path).ok()?;
        let source = queries::parse(&self.db, file).ast.source();
        let before = source[..start].trim_end();
        if !before.ends_with(['(', ',', '=', '[', ':']) {
            return None;
        }
        // Nothing stands there yet that the tree could have.
        let text = format!("{}known{}", &source[..start], &source[byte..]);
        let ast = hidl_syntax::parse(&text, Default::default()).ast;
        let (ty, values) = hidl_compiler::gameplay::known_names(&ast, start)?;
        let project = project_world(&self.db, self.workspace);
        let mut offers: Vec<_> = match ty {
            "choice" => values
                .iter()
                .map(|&value| row(value, CompletionKind::EnumMember, "", ""))
                .collect(),
            "action" => project_actions(self),
            "component" => {
                let kinds = project.declared.components.iter().flat_map(BTreeMap::keys);
                kinds.map(|kind| row(kind, CompletionKind::Struct, "component", "")).collect()
            }
            _ => project_names(self, project, if matches!(ty, "tag" | "tags") { "tags" } else { "layers" }),
        };
        if ty == "layers" {
            offers.push(row("all", CompletionKind::Constant, "", "Every layer."));
        }
        let visible = queries::resolve(&self.db, file).visible(byte);
        let texts = visible
            .into_iter()
            .filter(|(_, symbol)| symbol.ty.as_deref() == Some("text"));
        for offer in &mut offers {
            offer.candidate.catalogue_id = Some(completion::NAMED);
        }
        offers.extend(texts.map(|(name, _)| row(name, CompletionKind::Variable, "text", "")));
        Some(offers)
    }

    /// The types of the engine that a script of this game can name.
    pub(in crate::analysis) fn engine_types(&self) -> Vec<Candidate> {
        let schema = if self.is_3d() { &D3 } else { &D2 };
        let is_game = || self.file_paths().into_iter().any(|path| queries::is_document(&path));
        let components = schema.usable().map(|part| (part.name, part.doc));
        let types = schema.shapes.iter().map(|shape| (shape.name, shape.doc)).chain(components).filter(|_| is_game());
        let rows = types.map(|(name, doc)| {
            let mut candidate = Candidate::new(name);
            candidate.kind = CompletionKind::Struct;
            candidate.documentation = Some(doc.to_owned()).filter(|doc| !doc.is_empty());
            candidate
        });
        rows.collect()
    }

    /// What can be taken from the file that an `import` names, or the files it can name.
    fn import_offers(&self, path: &str, ast: &Ast, byte: usize) -> Option<Offers> {
        let text = ast.source();
        let line = ast.nodes.iter().find(|node| {
            node.kind == N::Import && node.span.start < byte && byte <= node.span.end
        })?;
        let tokens = ast.tokens_in(line.span);
        let string = tokens.iter().find(|token| token.kind == TokenKind::String);
        if let Some(string) = string.filter(|string| string.span.start < byte && byte <= string.span.end) {
            let written = string.span.text(text)?;
            let closed = written.len() > 1 && written.ends_with('"');
            let end = string.span.end - usize::from(closed);
            let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
            let scripts = self.file_paths().into_iter().filter(|other| *other != path && other.ends_with(".hor"));
            let scripts = scripts.filter(|other| !queries::is_document(other) && !hidl_syntax::files::is_data(other));
            let scripts = scripts.filter(|other| !other.ends_with("project.hor") && !queries::is_layout(other));
            let offers = scripts.map(|other| row(relative(folder, &other), CompletionKind::File, "", ""));
            return Some(Offers { start: string.span.start + 1, end: end.max(byte), offers: offers.collect() });
        }
        let inside = |open: &str, close: &str| {
            let at = |sign: &str| tokens.iter().find(|token| token.span.text(text) == Some(sign));
            at(open).is_some_and(|open| open.span.end <= byte) && at(close).is_none_or(|close| byte <= close.span.start)
        };
        if !inside("{", "}") {
            return None;
        }
        let start = text[..byte].rfind(|ch: char| !ch.is_alphanumeric() && ch != '_').map_or(0, |at| at + 1);
        let from = hidl_compiler::import_path(path, string?.span.text(text)?)?;
        let there = self.source(&from).ok()?;
        let tree = &queries::parse(&self.db, there).ast;
        let taken: BTreeSet<_> = tokens.iter().filter(|token| token.span.start != start).filter_map(|t| t.span.text(text)).collect();
        let own = queries::resolve(&self.db, there).globals.values().filter(|symbol| symbol.file == there);
        let is_private = |symbol: &&semantic::Symbol| {
            let mut words = tree.tokens_in(tree.nodes[symbol.node].span).iter().take_while(|token| token.span.start < symbol.span.start);
            words.any(|token| token.span.text(tree.source()) == Some("private"))
        };
        let offers = own.filter(|symbol| !is_private(symbol) && !taken.contains(symbol.name.as_str())).map(|symbol| {
            let kind = catalogue::node_to_completion_kind(symbol.kind);
            let doc = semantic::documented(&self.db, there, symbol.span).unwrap_or_default();
            row(symbol.name.as_str(), kind, symbol.ty.as_deref().unwrap_or(""), &doc)
        });
        Some(Offers { start, end: byte, offers: offers.collect() })
    }

    pub(in crate::analysis) fn code_offers(
        &self,
        path: &str,
        byte: usize,
        start: usize,
    ) -> Option<Offers> {
        if queries::is_document(path) {
            return None;
        }
        let ast = &queries::parse(&self.db, self.source(path).ok()?).ast;
        if let Some(offers) = self.import_offers(path, ast, byte) {
            return Some(offers);
        }
        let spot = Spot::read(ast, start);
        let whole = |offers| {
            Some(Offers {
                start,
                end: byte,
                offers,
            })
        };
        let text = ast.source();
        let count = spot.tokens.len();
        if let Some(string) = ast.tokens.get(count)
            && string.kind == TokenKind::String
            && string.span.start < byte
        {
            let offers = self.files_of_script(path, files_wanted(ast, string.span.start)?);
            let written = &text[string.span.start + 1..string.span.end];
            let end = string.span.start + 1 + written.trim_end_matches('"').len();
            return Some(Offers { start: string.span.start + 1, end: end.max(byte), offers });
        }
        if let Some(offers) = self.known_names(path, byte, start) {
            return whole(offers);
        }
        let line = spot.line();
        let frame = spot.frame();
        let block = starts_block(&spot.header(frame), frame.opener);
        // A name nobody has yet.
        let named = match line.as_slice() {
            [.., before, word] if *before != "." && NAMES.contains(word) => {
                !matches!(*before, ":" | "(" | ",")
            }
            [word] => NAMES.contains(word),
            [] if frame.opener == b'(' => {
                let header = spot.header(frame);
                matches!(header.as_slice(), [.., "func" | "behaviour", _])
                    || matches!(header.as_slice(), ["for"] | [.., "catch"])
            }
            _ => false,
        };
        let fields = ["component", "struct", "enum", "union"];
        let header = spot.header(frame);
        let fields = frame.opener == b'{'
            && header.iter().any(|word| fields.contains(word))
            && !header.contains(&"func");
        if named || fields && line.is_empty() {
            let is_whole = |word: &str| match word {
                "func" => block == Place::Struct,
                word => word == "invariant" && (block == Place::Struct || header.contains(&"component")),
            };
            let words = WORDS.iter().filter(|(word, ..)| !named && is_whole(word));
            return whole(words.map(|&(word, _, doc)| row(word, CompletionKind::Keyword, "", doc)).collect());
        }
        if frame.opener == b'(' && spot.header(frame).as_slice() == ["for"] && line.len() == 1 {
            return whole(vec![row(
                "in",
                CompletionKind::Keyword,
                "",
                "What the items are taken from.",
            )]);
        }
        if frame.opener == b'{'
            && line.is_empty()
            && let Some(value) = spot.picked()
        {
            let file = self.source(path).ok()?;
            let ty = self.type_ending_at(file, value)?;
            let taken: BTreeSet<_> = spot.tokens[frame.header.end..]
                .windows(2)
                .filter(|pair| pair[1].span.text(text) == Some("=>"))
                .filter_map(|pair| pair[0].span.text(text))
                .collect();
            let mut values = self.enum_values(file, &ty);
            values.retain(|(name, _)| !taken.contains(name.as_str()));
            if values.is_empty() {
                return None;
            }
            let arms: Vec<_> = values
                .iter()
                .enumerate()
                .map(|(at, (name, _))| format!("{name} => ${{{}:_}},", at + 1))
                .collect();
            let all = row(
                format!("all {} that are left", values.len()),
                CompletionKind::Snippet,
                "",
                "A line for each value that has none yet.",
            );
            let mut offers = vec![all.snippet(arms.join("\n"))];
            offers.extend(values.iter().map(|(name, doc)| {
                let detail = format!("{ty}.{name}");
                row(
                    name,
                    CompletionKind::EnumMember,
                    detail,
                    doc.as_deref().unwrap_or(""),
                )
                .snippet(format!("{name} => $0,"))
            }));
            offers.push(
                row(
                    "_",
                    CompletionKind::Keyword,
                    "",
                    "Everything that has no line of its own.",
                )
                .snippet("_ => $0,"),
            );
            return whole(offers);
        }
        if spot.header(frame).last() == Some(&"expects") && frame.opener == b'{' {
            return match line.as_slice() {
                [] => whole(self.parts_to_expect(path, byte, &spot.used(ast, byte))),
                [_, ":"] => {
                    let project = project_world(&self.db, self.workspace);
                    let there = project.types.iter().filter(|(name, member)| member.origin.is_some() || schema::not_yet(name).is_none());
                    let rows = there.map(|(name, member)| {
                        row(
                            name.as_str(),
                            CompletionKind::Struct,
                            "",
                            member.documentation().as_deref().unwrap_or(""),
                        )
                    });
                    whole(rows.collect())
                }
                _ => None,
            };
        }
        // The variables whose hook is still missing, and what is written for one of them.
        let without_a_hook = || self.source(path).map(|file| self.without_a_hook(file, byte)).unwrap_or_default();
        let changes = |leading: &str| {
            let there = without_a_hook();
            let (_, doc) = IN_PLACE[4];
            let one = row(format!("{leading}change"), CompletionKind::Event, "", doc);
            let one = one.snippet(format!("{leading}change ${{1:name}}(old) {{\n\t$0\n}}"));
            (!there.is_empty()).then_some(one)
        };
        if matches!(block, Place::Class | Place::Behaviour) && line.as_slice() == ["on", "change"] {
            // The rest of it may be there already.
            let is_written = text[byte..].trim_start_matches([' ', '\t']).starts_with(['(', '{']);
            let offers = without_a_hook().into_iter().map(|variable| {
                let body = format!("{}(old) {{\n\t$0\n}}", variable.label);
                let offer = Offer { candidate: variable, definition: None };
                if is_written { offer } else { offer.snippet(body) }
            });
            return whole(offers.collect());
        }
        if block == Place::Class && line.as_slice() == ["on"] {
            return whole(changes("").into_iter().collect());
        }
        let events = |leading: &str| {
            // Those of this behaviour, before and after the caret.
            let from = text[..start].rfind("behaviour").unwrap_or(0);
            let to = text[start..]
                .find("\nbehaviour")
                .map_or(text.len(), |at| start + at);
            let inside =
                |pair: &&[hidl_syntax::Token]| pair[0].span.start > from && pair[1].span.end < to;
            let have: Vec<_> = ast
                .tokens
                .windows(2)
                .filter(|pair| pair[0].span.text(text) == Some("on"))
                .filter(inside)
                .filter_map(|pair| pair[1].span.text(text))
                .collect();
            let missing = EVENTS.iter().filter(|event| !have.contains(&event.0));
            missing
                .map(|&(name, body, doc)| {
                    let label = format!("{leading}{name}");
                    row(label, CompletionKind::Event, "", doc).snippet(format!("{leading}{body}"))
                })
                .collect::<Vec<_>>()
        };
        if block == Place::Behaviour && line.as_slice() == ["on"] {
            let mut offers = events("");
            offers.extend(changes(""));
            return whole(offers);
        }
        // Between the members only a declaration can start.
        if matches!(block, Place::Class | Place::Behaviour) && spot.place() == block {
            let order = Order {
                place: block,
                in_behaviour: false,
                in_test: false,
                is_3d: false,
                in_type: false,
                builds_on: false,
                after_if: false,
                after_try: false,
                after_await: false,
                after_in: false,
                rules: Ruled::default(),
                before: Vec::new(),
                declared: Vec::new(),
            };
            let words = order
                .words()
                .into_iter()
                .filter(|(word, _)| word.kind == CompletionKind::Keyword);
            let mut offers: Vec<_> = words
                .map(|(candidate, _)| Offer {
                    candidate,
                    definition: None,
                })
                .collect();
            if block == Place::Behaviour {
                let mut all = events("on ");
                all.extend(changes("on "));
                all.append(&mut offers);
                offers = all;
                if !has_word(ast, "expects") {
                    let doc = "The components the entity has to have, by the names they get here.";
                    offers.push(
                        row("expects", CompletionKind::Keyword, "", doc).snippet("expects { $0 }"),
                    );
                }
                let schema = if super::is_3d(&self.db, self.workspace) {
                    &D3
                } else {
                    &D2
                };
                offers.extend(schema.calls.iter().filter(|call| schema::not_yet(call.name).is_none()).map(|call| {
                    let label = format!("func {}", call.name);
                    let params = call.params.iter().map(|p| match p.ty {
                        "dynamic" | "choice" => p.name.to_owned(),
                        ty => format!("{}: {ty}", p.name),
                    });
                    let params = params.collect::<Vec<_>>().join(", ");
                    let body = format!("{label}({params}) {{\n\t$0\n}}");
                    row(label, CompletionKind::Snippet, "", call.doc).snippet(body)
                }));
            } else {
                offers.extend(changes("on "));
            }
            return whole(offers);
        }
        None
    }

    /// The components of the prefab a behaviour is for, as they are written in `expects`.
    fn parts_to_expect(&self, path: &str, byte: usize, taken: &BTreeSet<&str>) -> Vec<Offer> {
        let types = &project_world(&self.db, self.workspace).types;
        let me = self.world_namespace(path, byte, "me");
        let parts = me
            .iter()
            .flat_map(|me| me.children())
            .filter(|(name, part)| {
                part.kind == WorldKind::Component && !taken.contains(&name.as_str())
            });
        parts
            .map(|(name, part)| {
                let known = types
                    .get(&part.ty)
                    .and_then(Member::documentation)
                    .unwrap_or_default();
                row(
                    name.as_str(),
                    CompletionKind::Struct,
                    part.ty.as_str(),
                    &known,
                )
                .inserts(format!("{name}: {}", part.ty))
            })
            .collect()
    }
}
