//! What somebody meets who has never seen HIDL: the words of other languages, a terminal in the wrong folder, a game
//! whose files aren't there. Each message says what to write.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn hidl(folder: &Path, args: &[&str]) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_hidl"))
        .current_dir(folder)
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
    (output.status.success(), said.replace("\r\n", "\n"))
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("newcomers_{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn put(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn refuses(&self, args: &[&str], why: &str) {
        let (well, said) = hidl(&self.0, args);
        assert!(
            !well && said.contains(why),
            "{args:?} should say {why:?}\n{said}"
        );
    }
}

#[test]
fn words_of_other_languages_are_answered_with_those_of_hidl() {
    let folder = Folder::new("words");
    for (line, why) in [
        (
            "let x: string = \"a\";",
            "2:12: error[R001]: Unknown name 'string'. Did you mean 'text'?",
        ),
        ("x = 3;", "Write 'let x = …'"),
        ("x: int = 3;", "Write 'let x: …'"),
        ("if 1 > 2 and 2 > 3 { }", "'and' is written '&&'"),
        ("if not true { }", "'not' is written '!'"),
        ("raise \"x\";", "Write 'throw' in place of 'raise'"),
        ("yield 1s;", "Write 'await' in place of 'yield'"),
        ("yield return null;", "Write 'await' in place of 'yield'"),
        ("wait 2s;", "'await' waits, as in 'await 2s;'"),
        ("every(1s) { println(1); }", "'while true { await 1s; … }'"),
        ("after 2s { println(1); }", "A function waits with 'await 2s;'"),
        ("explode(3);", "`physics3d.explode("),
        ("throw new Error(\"x\");", "'throw \"There is no price\";'"),
        ("throw 3;", "`throw` takes a text"),
        ("try { println(1); } catch { println(2); }", "as in 'catch (error)'"),
        ("let f = func(x: int) { return x; };", "A function without a name is written"),
        ("let f = (x: int) -> x * 2; println(f(2));", "The arrow of a function is '=>'"),
        ("let xs = [1, 2]; println(xs.map(x -> x * 2));", "The arrow of a function is '=>'"),
        ("let xs = [1, 2]; println(xs.map(|x| x * 2));", "A function without a name is written 'x => x * 2'"),
        ("println(3 ** 2);", "math.pow"),
        ("let step = 0.5; println((1, 2) * step);", "Write `vec2(1, 2)` for a vector"),
        ("let step = 0.5; println(max(1, 2) * [step]);", "A sign does nothing with a list"),
        ("# hi", "A comment starts with '//'"),
        ("let paint = #ff4040;", "A color is written 0xff4040"),
        ("for i in range(3) { }", "`for i in 0..10` counts"),
        ("println(math.PI);", "Write `pi`, without `math.`"),
        ("println(random(1, 6));", "`random.int(1, 6)`"),
        ("println(math.random());", "`random.float(0, 1)`"),
        ("println(int(\"5\"));", "`core.text.int(value)`"),
        ("println(text(5));", "`$\"{value}\"`"),
        ("println(math(5));", "'math' is no function"),
        ("await 2;", "Write `await 2s`"),
        ("await 2 s;", "Write '2s'"),
        ("await 2.0 * 30fr;", "Put the time in brackets"),
        ("let l: list<int> = [1]; l.add(3);", "Did you mean 'push'?"),
        ("let l: int[] = [1];", "2:12: error[P007]: A list is written 'list<int>'"),
        ("let n: int;", "2:15: error[P003]: What is declared starts with a value"),
        ("let n = 5 if true else 6;", "Write 'condition ? a : b'"),
        ("if true { println(1); };", "This ';' ends nothing"),
        ("return;\n}\nfunc f(n: int): int {\n    if n > 1 { return 2; }", "6:1: error[T010]: The function can get here without a result."),
        ("return;\n}\nfunc f(n: int): int {\n    if n > 1 { return 2; }\n    n * 2;", "6:5: error[T010]: The function ends here without a result, because the `;`"),
        ("return;\n}\nfunc f(n: int): int {\n    f(n - 1);", "5:5: error[T010]: The function ends here without a result. If this call"),
        ("return;\n}\nfunc f(n: int): int {\n    return;", "`return` needs a value"),
        ("return;\n}\nclass A {\n    func new(n: int) { }", "as in 'class Counter(step: int) { }'"),
        ("return;\n}\nclass A(n: int) {\n    var n: int = n;", "'n' is there twice"),
    ] {
        folder.put("hello.hor", &format!("func main() {{\n    {line}\n}}\n"));
        folder.refuses(&["check", "hello.hor"], why);
    }
    folder.put("wait.hor", "func go() { await 10ms; println(1); }\ngo();\n");
    folder.refuses(&["run", "wait.hor"], "wait.hor:2:1: error[T010]: Nothing can wait outside of a function. Do this in one.");
    // Which function this is shows only when it runs.
    folder.put("wait.hor", "func go() { await 10ms; println(1); }\nlet later: dynamic = go;\nlater();\n");
    folder.refuses(&["run", "wait.hor"], "called from outside of a function, where nothing can wait");
    // What only shows when it runs.
    for (line, why) in [
        (
            "let l: dynamic = [1]; l.add(3);",
            "hello.hor:2:27: error[V004]: A list has no member 'add'. It is called 'push'.",
        ),
        (
            "let m: map = {}; println(m[\"gold\"] + 1);",
            "error[V002]: `+` can't be used with null and an int. Something that should have a value has none.",
        ),
        (
            "let n: dynamic = 3; println(\"gold \" + n);",
            "`+` can't be used with a text and an int. Write `$\"{a}{b}\"` to put both into a text.",
        ),
        ("let all: map<text, int> = {}; let m: dynamic = all; for k in m.keys { println(k); }", "error[V004]: This map has no member 'keys'. Write `core.map.keys("),
        ("let all: map<text, int> = {}; let m: dynamic = all; println(m.gold);", "`map[\"gold\"]` gives null for a key that isn't there."),
        ("let m: map = {}; println(m.gold);", "m[\"gold\"]"),
        ("let p = { x: 1 }; println(p.y);", "error[V004]: This object has no member 'y'. It has x."),
        ("let l: dynamic = []; l.pop();", "error[V003]: There is no last item, it is empty"),
        ("let l: dynamic = [1, 2]; println(l[-1]);", "The last item is `[^1]`"),
    ] {
        folder.put("hello.hor", &format!("func main() {{\n    {line}\n}}\n"));
        folder.refuses(&["run", "hello.hor"], why);
    }
}

#[test]
fn an_angle_has_its_unit() {
    let folder = Folder::new("angle");
    folder.put(
        "hello.hor",
        "println(round(sin(90deg) * 100));\nprintln(sin(0));\nprintln(cos(180deg));\n\
         println(round(tan(45deg)));\nprintln(sin(max(10deg, 90deg)));\nprintln(max(250ms, 1s));\n",
    );
    assert_eq!(
        hidl(&folder.0, &["run", "hello.hor"]),
        (true, "100\n0\n-1\n1\n1\n1000ms\n".into())
    );
}

#[test]
fn a_command_line_that_is_wrong_says_how_it_is_written() {
    let folder = Folder::new("terminal");
    folder.put("scripts/a.hor", "println(1);\n");
    folder.refuses(
        &["chekc"],
        "There is no command 'chekc'. Did you mean 'check'?",
    );
    folder.refuses(&["scripts/a.hor"], "`hidl run scripts/a.hor`");
    folder.refuses(&["check", "--foo"], "has no option '--foo'");
    folder.refuses(
        &["run", "none.hor"],
        "There is no file or folder 'none.hor'",
    );
    folder.refuses(
        &["run", "scripts"],
        "'scripts' is no project, it has no file project.hor",
    );
    folder.refuses(&["run", "scripts"], "`hidl run scripts/a.hor`");
    folder.refuses(
        &["test", "scripts/a.hor"],
        "There is no test in 'scripts/a.hor'",
    );
    let elsewhere = if cfg!(windows) {
        "macos-arm64"
    } else {
        "windows-x64"
    };
    folder.refuses(
        &["build", "scripts/a.hor", "--target", elsewhere],
        "is built on such a computer",
    );
    let project = "project { name: \"Shop\", namespace: Shop, versoin: 1.0.0 }";
    folder.put("project.hor", project);
    folder.refuses(
        &["check"],
        "project.hor:1:42: error[C006]: A project has no field 'versoin'. Did you mean 'version'?",
    );
}

/// What `hidl new` makes can be checked, laid out and run as it is, whatever it is called.
#[test]
fn a_new_project_runs_as_it_is() {
    let folder = Folder::new("new");
    let made = "Made my first tool, a terminal program. Next:\n\n  cd \"tools/my first tool\"\n  hidl run\n  hidl test\n";
    assert_eq!(hidl(&folder.0, &["new", "tools/my first tool"]), (true, made.into()));
    let tool = folder.0.join("tools/my first tool");
    assert_eq!(hidl(&tool, &["run", "--", "Ada"]), (true, "Hello, Ada!\n".into()));
    assert_eq!(hidl(&tool, &["test"]), (true, "ok scripts/Tests.hor: a greeting has the name in it\n1 passed\n".into()));
    let project = fs::read_to_string(tool.join("project.hor")).unwrap();
    assert!(project.contains("name: \"my first tool\",") && project.contains("entry: MyFirstTool.main,"), "{project}");

    // With digits in front it needs another namespace, and a folder that is there and empty is as good as none.
    let game = folder.0.join("2048");
    fs::create_dir(&game).unwrap();
    let made = "Made 2048, a 2D game. Next:\n\n  hidl run\n  hidl test\n";
    assert_eq!(hidl(&game, &["new", ".", "--2d"]), (true, made.into()));
    assert!(fs::read_to_string(game.join("scripts/Coin.hor")).unwrap().starts_with("namespace My2048;"));
    assert!(fs::read(game.join("assets/sprites/coin.png")).unwrap().starts_with(b"\x89PNG"));
    for new in [&tool, &game] {
        let (well, said) = hidl(new, &["check", "--deny-warnings"]);
        assert!(well && said.contains("nothing is wrong"), "{said}");
        let (well, said) = hidl(new, &["fmt", "--check", "."]);
        assert!(well, "{said}");
    }

    folder.refuses(&["new", "2048"], "There is something in '2048' already.");
    folder.refuses(&["new"], "How is it called?\n\nhidl new NAME");
    folder.refuses(&["new", "a", "b"], "A project has one name.");
    folder.refuses(&["new", "a", "--3d"], "Hex makes one with New Project and 3D Game");
    folder.refuses(&["run", "."], "'.' is no project, it has no file project.hor. `hidl new NAME` makes a new one");
}

/// What it is called is for people, and its files and its code get a word that every system takes.
#[test]
fn a_new_project_may_have_any_name() {
    let folder = Folder::new("names");
    let try_out = |name: &str, namespace: &str| {
        let (well, said) = hidl(&folder.0, &["new", name]);
        assert!(well && said.starts_with(&format!("Made {name}, a terminal program.")), "{said}");
        let project = folder.0.join(name);
        let text = fs::read_to_string(project.join("project.hor")).unwrap();
        assert!(text.contains(&format!("name: \"{name}\",")) && text.contains(&format!("entry: {namespace}.main,")), "{text}");
        assert!(fs::read_to_string(project.join(".gitignore")).unwrap().contains(&format!("\n/{namespace}\n")), "{name}");
        for args in [&["check", "--deny-warnings"][..], &["test"]] {
            let (well, said) = hidl(&project, args);
            assert!(well, "{name} {args:?} {said}");
        }
        assert_eq!(hidl(&project, &["run", "--", "Ada"]), (true, "Hello, Ada!\n".into()));
        let (well, said) = hidl(&project, &["build"]);
        assert!(well, "{name} {said}");
        let program = project.join(format!("{namespace}{}", std::env::consts::EXE_SUFFIX));
        let said = Command::new(&program).arg("Ada").output().unwrap_or_else(|e| panic!("{}: {e}", program.display()));
        assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "Hello, Ada!", "{}", String::from_utf8_lossy(&said.stderr));
    };
    std::thread::scope(|scope| {
        for (name, namespace) in [
            ("Ada's Yard", "AdasYard"),
            ("My First Game", "MyFirstGame"),
            // The mark over the e stands by itself here.
            ("Cafe\u{301} Solstice", "CafeSolstice"),
            ("日本の庭", "MyProject"),
            // The templates are called so.
            ("Starter Kit", "StarterKit"),
        ] {
            scope.spawn(move || try_out(name, namespace));
        }
    });
    folder.put("yard/project.hor", "project { name: \"Ada's Yard\" }\n");
    folder.put("yard/a.hor", "func main() { }\n");
    folder.refuses(&["run", "yard"], "doesn't say where to begin. Write `entry: AdasYard.main,`");
    folder.put("yard/project.hor", "project { name: \"Yard?\" }\n");
    folder.refuses(&["check", "yard"], "error[R001]: Project names can't contain '?'");
}

#[test]
fn a_scene_by_itself_is_checked_with_its_project() {
    let folder = Folder::new("lone");
    folder.put("alone/first.scene.hor", "scene 2d\nentity A { lyer: ground }\n");
    let why = "'alone/first.scene.hor' is checked with its project, and no folder around it has a project.hor";
    folder.refuses(&["check", "alone/first.scene.hor"], why);
    folder.refuses(&["check", "alone"], "'alone' is no project, it has no file project.hor. `hidl new NAME`");

    let project = "project { name: \"Try\", namespace: Try, version: 1.0.0, entry_scene: \"scenes/first.scene.hor\" }\n";
    folder.put("game/project.hor", project);
    folder.put("game/scenes/first.scene.hor", "scene 2d\nentity A { lyer: ground }\n");
    folder.refuses(&["check", "game/scenes/first.scene.hor"], "'lyer'");
    let (well, said) = hidl(&folder.0.join("game/scenes"), &["check", "first.scene.hor"]);
    assert!(!well && said.contains("lyer"), "{said}");
    folder.refuses(&["run", "game/scenes/first.scene.hor"], "has no script to run. Name the folder of its project");
}

const SCRIPT: &str = "namespace Coins;
let levels = [scenes.Main];
behaviour Coin() for prefabs.coin {
    func finish() { }
    on fixed_tick(dt) { me.position += vec2(1, 0); }
}
func worth(coins: int): int => coins * 2;
";

/// A game with one coin.
fn game(name: &str) -> Folder {
    let folder = Folder::new(name);
    let project = "project {
    name: \"Coins\",
    namespace: Coins,
    version: 0.1.0,
    typing: checked,
    entry_scene: \"scenes/Main.scene.hor\",
}";
    folder.put("project.hor", project);
    folder.put("coin.png", "");
    folder.put("scripts/Coin.hor", SCRIPT);
    folder.put(
        "prefabs/coin.prefab.hor",
        "prefab 2d\nentity Coin {\n    Sprite2D sprite { asset: \"coin.png\" },\n    Coin coin {},\n}\n",
    );
    folder.put(
        "scenes/Main.scene.hor",
        "scene 2d\nentity One: prefabs.coin {\n    CanvasLayer hud { layout: \"hud.layout.hor\" },\n}\n",
    );
    folder.put(
        "hud.layout.hor",
        "layout\nstack hud {\n    label title { text: \"Coins\" },\n}\n",
    );
    folder
}

#[test]
fn files_that_are_missing_are_found_before_the_game_runs() {
    let game = game("files");
    let (well, said) = hidl(&game.0, &["check"]);
    assert!(well, "{said}");
    fs::remove_file(game.0.join("coin.png")).unwrap();
    game.put("coins.png", "");
    game.refuses(
        &["check"],
        "The project has no file 'coin.png'. Did you mean 'coins.png'?",
    );
    game.put("coin.png", "");

    // Hex writes such a sheet for the clips of an image.
    let prefab = |asset: &str| {
        let sprite = format!("Sprite2D sprite {{ asset: \"{asset}\" }}");
        let text = format!("prefab 2d\nentity Coin {{\n    {sprite},\n    Coin coin {{}},\n}}\n");
        game.put("prefabs/coin.prefab.hor", &text);
    };
    prefab("coin.sheet.hor");
    game.refuses(&["check"], "The project has no file 'coin.sheet.hor'");
    game.put(
        "coin.sheet.hor",
        "let sheet = { images: { coin: { file: \"coin.png\", cell: (8, 8) } } };\n",
    );
    // So is the list of the clips that a model takes from other files.
    game.put("models/figure.clips.hor", "let clips = { clips: [{ name: \"up\", file: \"models/burpee.glb\", part: [3.29, 2.21] }] };\n");
    for typing in ["loose", "checked", "strict"] {
        let (well, said) = hidl(&game.0, &["check", "--typing", typing]);
        assert!(well, "{typing} {said}");
    }
    prefab("coin.png");

    let room = |asset: &str| {
        let map = format!("Tilemap2D map {{ asset: \"{asset}\" }}");
        game.put("prefabs/room.prefab.hor", &format!("prefab 2d\nentity Room {{\n    {map},\n}}\n"));
    };
    room("tiles/cave.tiles.hor");
    game.refuses(&["check"], "The project has no file 'tiles/cave.tiles.hor'");
    game.put("tiles/cave.tiles.hor", "tiles {\n    size: (8, 8),\n}\n");
    let (well, said) = hidl(&game.0, &["check"]);
    assert!(well, "{said}");

    game.put(
        "hud.layout.hor",
        "layout\nstack hud {\n    image coin { file: \"cion.png\" },\n}\n",
    );
    game.refuses(
        &["check"],
        "hud.layout.hor:3:24: error[T019]: The project has no file 'cion.png'.",
    );
    game.put(
        "hud.layout.hor",
        "layout\nstack hud {\n    include bar { file: \"bar.layout.hor\" },\n}\n",
    );
    game.refuses(&["check"], "The project has no file 'bar.layout.hor'.");
    game.put(
        "hud.layout.hor",
        "layout\nstack hud {\n    div bar {},\n}\n",
    );
    game.refuses(
        &["check"],
        "A layout has no part 'div'. It is called 'stack'",
    );
}

/// No game runs beside a test, so only a test that needs one fails.
#[test]
fn the_tests_of_a_game_run_without_the_game() {
    let game = game("tests");
    let tests = "namespace Coins;\ntest \"a coin is worth two\" { assert worth(2) == 4; }\n";
    game.put("scripts/Tests.hor", tests);
    let (well, said) = hidl(&game.0, &["test"]);
    assert_eq!(
        (well, said.as_str()),
        (true, "ok scripts/Tests.hor: a coin is worth two\n1 passed\n")
    );
    game.put(
        "scripts/Tests.hor",
        &format!("{tests}test \"there is a level\" {{ assert levels.length == 1; }}\n"),
    );
    game.refuses(
        &["test"],
        "There is no 'scenes' here. It comes from a running game",
    );
    game.refuses(&["test"], "1 passed, 1 failed");
    game.refuses(&["build"], "Publish… in Hex");
}

#[test]
fn what_the_engine_would_never_call_is_reported() {
    let game = game("calls");
    let with = |line: &str| SCRIPT.replace("func finish() { }", line);
    for (line, why) in [
        (
            "func on_hitt(hit) { }",
            "Nothing calls 'on_hitt'. The engine calls `on_hit`.",
        ),
        ("func fixed_tick(dt) { }", "Write 'on' in place of 'func'"),
        ("func update(dt: float) { }", "Nothing calls 'update'. The engine calls `on tick(dt)`."),
        ("func _physics_process(delta: float) { }", "Nothing calls '_physics_process'. The engine calls `on fixed_tick(dt)`."),
        ("func on_ready() { }", "Nothing calls 'on_ready'. The engine calls `on ready`."),
        (
            "func on_hit(hit) { println(hit.amount); }",
            "'hit' (HitInfo2D) has no member 'amount'",
        ),
        ("func go() { destroy(); }", "`destroy(me)`"),
        // What other engines call it.
        ("func go() { instantiate(prefabs.coin); }", "`spawn(prefabs.name, at: place);` makes a new one"),
        ("func go() { load_scene(scenes.Main); }", "`change_scene(scenes.name);` goes to another scene"),
        ("func go() { queue_free(); }", "`destroy(me);` ends the entity"),
        ("func go() { me.queue_free(); }", "Write `destroy(me)`"),
        ("func go() { me.translate(1, 2); }", "Write `me.position += …`"),
        ("func go() { at.x += 1; }", "Unknown name 'at'. `me.position` is the place"),
        ("func go() { position = vec2(1, 2); }", "Unknown name 'position'. `me.position` is the place"),
        ("func go() { println(find(\"Hero\")); }", "Unknown name 'find'. `scene.Hero` is an entity by its name"),
        ("func go() { println(random.range(1, 6)); }", "`random.int(1, 6)` for a whole number"),
        ("func go() { restart(); }", "`change_scene(scenes.name);` begins a scene, also the one that is running"),
        ("func go() { change_scene(\"Main\"); }", "Scenes are named as in `scenes.Main`"),
        ("func go() { println(scene.find(\"One\")); }", "asked for by its name, as in `scene.Hero`"),
        ("func go() { println(world.get_nodes_in_group(\"enemy\")); }", "`world.query(enemy)` gives all entities"),
        ("func go() { println(One.coin); }", "Unknown name 'One'. An entity of the scene is asked for as `scene.One`"),
        ("func go() { sprite.tint = 0xff4040; }", "Unknown name 'sprite'. A component of the entity is asked for as `me.sprite`"),
        ("func go() { me.sprite.tint = red; }", "Unknown name 'red'. A color is written `0xff4040`"),
        ("func go() { hud.title = \"a\"; }", "Unknown name 'hud'. A layout reads the game by itself"),
        ("func go() { me.scale = 2; }", "'scale' is vec2, and this is int. Write `vec2(2, 2)`."),
        ("func go() { println(me.position.angle()); }", "Write `atan2(me.position.y, me.position.x)`"),
        ("func go() { me.animator.play(\"run\"); }", "`Animator2D animator {}` in its entity of the scene or the prefab"),
        ("func go() { me.position += vec2.up; }", "`vec2` has no 'up'"),
        ("func go() { if input.is_pressed(jump) { finish(); } } func finish() { }", "'input' has no member 'is_pressed'. Did you mean 'pressed'?"),
        ("func go() { if input.pressed_now(jump) { finish(); } } func finish() { }", "'input' has no member 'pressed_now'"),
        (
            "func go() { spawn(\"coin\", at: me.position); }",
            "`spawn(prefabs.coin, …)`",
        ),
        (
            "func go() { let one = spawn(prefabs.coin, at: me.position); one.position = me.position; }",
            "`spawn` gives nothing back",
        ),
        (
            "func go() { println(time.instant_ns()); }",
            "A game has no `time.instant_ns`, only programs and tests have it. `await 2s` waits",
        ),
        ("func go() { println(core.fs.exists(\"a\")); }", "A game has no `fs.exists`"),
        ("func go() { println(crypto.random_int(1, 6)); }", "`random.int(1, 6)`"),
    ] {
        game.put("scripts/Coin.hor", &with(line));
        game.refuses(&["check"], why);
    }
    // One that the script calls itself has a name of its own.
    game.put(
        "scripts/Coin.hor",
        &with("func on_hitt() { }\n    func update(by: int) { }\n    func go() { on_hitt(); println(json.stringify([1])); }"),
    );
    // A camera finds what it follows by its name.
    let main = |name: &str| {
        format!("scene 2d\nentity One: prefabs.coin {{\n    Camera2D view {{ follow: \"{name}\" }},\n}}\n")
    };
    game.put("scenes/Main.scene.hor", &main("Con"));
    game.refuses(&["check"], "error[T019]: The project has no entity 'Con'. Did you mean 'Coin'?");
    game.put("scenes/Main.scene.hor", &main("Coin"));
    // Tests run without the engine and have the whole library.
    game.put("scripts/Tests.hor", "namespace Coins;\ntest \"the clock goes\" { assert time.now_ms() > 0; }\n");
    let (well, said) = hidl(&game.0, &["check"]);
    assert!(well, "{said}");
}
