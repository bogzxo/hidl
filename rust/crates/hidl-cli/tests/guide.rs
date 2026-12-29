//! Every example of `examples` and of every Markdown file that is no part of a game is run here, and has to print what stands below it.
//! The chapters with the games are played by the tests of Horizon.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Fence {
    /// What stands behind the three quotes.
    kind: String,
    line: usize,
    text: String,
}

fn fences(chapter: &str) -> Vec<Fence> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/guide")
        .join(chapter);
    let text = fs::read_to_string(path).unwrap();
    let mut fences = Vec::new();
    let mut open: Option<Fence> = None;
    for (index, line) in text.lines().enumerate() {
        match (line.strip_prefix("```"), &mut open) {
            (Some(kind), None) => {
                let (kind, text) = (kind.trim().to_owned(), String::new());
                let line = index + 1;
                open = Some(Fence { kind, line, text });
            }
            (Some(_), Some(_)) => fences.extend(open.take()),
            (None, Some(fence)) => {
                fence.text.push_str(line);
                fence.text.push('\n');
            }
            (None, None) => {}
        }
    }
    assert!(open.is_none(), "{chapter} has a fence without an end");
    fences
}

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("hidl-guide-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn put(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    /// Whether `hidl` went well there, and what it said.
    fn hidl(&self, args: &[&str]) -> (bool, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hidl"));
        let output = command.args(args).current_dir(&self.0).output().unwrap();
        let said = [output.stdout, output.stderr].concat();
        let said = String::from_utf8(said).unwrap().replace("\r\n", "\n");
        (output.status.success(), said)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(chapter: &str, name: &str) {
    read_in(Folder::new(name), chapter);
}

/// The same in a folder that has some files already.
fn read_in(folder: Folder, chapter: &str) {
    let fences = fences(chapter);
    let mut examples = 0;
    for (index, fence) in fences.iter().enumerate() {
        let at = format!("{chapter}:{}", fence.line);
        let below = || {
            let below = fences.get(index + 1).filter(|f| f.kind == "text");
            &below.unwrap_or_else(|| panic!("{at} has no output")).text
        };
        let check = |file: &str| {
            // No warning either, in the mode every new project has.
            let (well, said) = folder.hidl(&["check", "--typing", "checked", file]);
            assert!(well && !said.contains("warning"), "{at}\n{said}");
            let (well, said) = folder.hidl(&["check", "--typing", "strict", file]);
            assert!(well, "{at}, strict\n{said}");
        };
        match fence.kind.as_str() {
            "hor run" => {
                folder.put("hello.hor", &fence.text);
                check("hello.hor");
                let (well, said) = folder.hidl(&["run", "hello.hor"]);
                assert!(well, "{at}\n{said}");
                assert_eq!(&said, below(), "{at}");
            }
            "hor wrong" => {
                folder.put("hello.hor", &fence.text);
                let (well, said) = folder.hidl(&["check", "hello.hor"]);
                assert!(!well && said.contains(below().trim()), "{at}\n{said}");
            }
            "hor fails" => {
                folder.put("hello.hor", &fence.text);
                check("hello.hor");
                let (well, said) = folder.hidl(&["run", "hello.hor"]);
                assert!(!well && said.contains(below().trim()), "{at}\n{said}");
            }
            "hor report" => {
                folder.put("hello.hor", &fence.text);
                let (well, said) =
                    folder.hidl(&["check", "--typing", "checked", "--perf-report", "hello.hor"]);
                assert!(well, "{at}\n{said}");
                for line in below().lines() {
                    assert!(said.contains(line), "{at}, {line}\n{said}");
                }
            }
            "hor check" => {
                folder.put("hello.hor", &fence.text);
                check("hello.hor");
            }
            // One file of the project above is wrong, and is as it was behind it.
            kind if kind.starts_with("hor wrong=") => {
                let file = kind.trim_start_matches("hor wrong=");
                let right = fs::read_to_string(folder.0.join(file)).unwrap();
                folder.put(file, &fence.text);
                let (well, said) = folder.hidl(&["check", "."]);
                assert!(!well && said.contains(below().trim()), "{at}\n{said}");
                folder.put(file, &right);
            }
            // Several lines are what somebody types one after the other, beginning without a project.
            "sh" if !fence.text.starts_with("hidl ") || fence.text.trim().contains('\n') => {
                let mut at_home = Folder(folder.0.clone());
                for line in fence.text.lines() {
                    let words: Vec<_> = line.split(' ').collect();
                    match words[..] {
                        // Whoever runs this has the sources and has built them.
                        ["git", "clone", _] | ["cargo", ..] | ["hidl", "version"] => {}
                        ["cd", into] => at_home.0.push(into),
                        ["hidl", ref args @ ..] => {
                            let (well, said) = at_home.hidl(args);
                            assert!(well, "{at}, {line}\n{said}");
                        }
                        _ => panic!("{at} has a line that isn't run, {line}"),
                    }
                }
                // The folder goes with the page.
                std::mem::forget(at_home);
            }
            "sh" | "sh fails" => {
                // The projects of a page lie beside each other if it has several.
                let own = folder.0.join("project.hor").exists();
                let inside = fs::read_dir(&folder.0).unwrap().map(|e| e.unwrap());
                let inside = inside.filter(|e| e.path().join("project.hor").exists());
                let inside = inside.map(|e| e.file_name().into_string().unwrap());
                let roots = if own {
                    vec![".".to_owned()]
                } else {
                    inside.collect()
                };
                assert!(!roots.is_empty(), "{at} has no project");
                roots.iter().for_each(|root| check(root));
                let args: Vec<_> = fence.text.trim().split(' ').collect();
                assert_eq!(args[0], "hidl", "{at}");
                let (well, said) = folder.hidl(&args[1..]);
                assert_eq!(well, fence.kind == "sh", "{at}\n{said}");
                assert!(said.contains(below().trim()), "{at}\n{said}");
            }
            // The Rust of a plugin has the form that `hidl plugin new` writes, which is built by a test of its own.
            // A few lines out of something larger, which the text around them names.
            "text" | "rust" | "" | "hor fragment" => continue,
            kind => match kind.split_once(" file=") {
                Some(("hor" | "csv", file)) => folder.put(file, &fence.text),
                _ => panic!("{at} is of no known kind, {kind:?}"),
            },
        }
        examples += 1;
    }
    assert!(examples > 0, "{chapter} has no examples");
}

#[test]
fn the_first_script() {
    read("1-first-script.md", "first");
}

#[test]
fn own_types() {
    read("2-types.md", "types");
}

#[test]
fn time_and_files() {
    read("3-time-and-files.md", "time");
}

#[test]
fn mistakes() {
    read("6-debug-and-publish.md", "mistakes");
}

#[test]
fn a_program_for_the_command_line() {
    read("7-program.md", "program");
}

/// What lies in the folder `examples`, by its path in there.
fn example(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples").join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display())).replace("\r\n", "\n")
}

#[test]
fn the_program_of_the_guide_is_a_sample_as_well() {
    let folder = Folder::new("sales");
    let mut files = 0;
    for fence in fences("7-program.md") {
        if let Some((_, name)) = fence.kind.split_once(" file=") {
            assert_eq!(example(&format!("sales/{name}")), fence.text, "{name}");
            folder.put(name, &fence.text);
            files += 1;
        }
    }
    assert_eq!(files, 3);
    folder.put("scripts/Tests.hor", &example("sales/scripts/Tests.hor"));
    let (well, said) = folder.hidl(&["check", "--typing", "strict", "."]);
    assert!(well && !said.contains("warning"), "{said}");
    let (well, said) = folder.hidl(&["test", "."]);
    assert!(well && said.contains("2 passed"), "{said}");
    let (well, said) = folder.hidl(&["fmt", "--check", "."]);
    assert!(well, "{said}");
}

/// The app of the guide is the one that `hidl new --app` makes, and its text has all of it.
#[test]
fn the_app_of_the_guide_is_the_new_one() {
    let folder = Folder::new("app");
    let (well, said) = folder.hidl(&["new", "Tasks", "--app"]);
    assert!(well, "{said}");
    let mut files = 0;
    for fence in fences("8-app.md") {
        let at = format!("8-app.md:{}", fence.line);
        match fence.kind.split_once(' ') {
            Some(("hor", "check")) => {
                folder.put("hello.hor", &fence.text);
                let (well, said) = folder.hidl(&["check", "--typing", "checked", "hello.hor"]);
                assert!(well && !said.contains("warning"), "{at}\n{said}");
            }
            Some(("hor", file)) => {
                let (kind, file) = file.split_once('=').unwrap_or_else(|| panic!("{at} is of no known kind"));
                let new = folder.0.join("Tasks").join(file);
                let new = fs::read_to_string(new).unwrap().replace("\r\n", "\n");
                if kind == "file" {
                    assert_eq!(new, fence.text, "{at}");
                    files += 1;
                } else {
                    // A line in place of the one of the same part, or one more in the class.
                    let name = fence.text.split('{').next().unwrap();
                    let old = new.lines().find(|line| file.starts_with("layouts") && line.starts_with(name));
                    let with = match old {
                        Some(old) => new.replace(&format!("{old}\n"), &fence.text),
                        None => new.replacen("\n    func add", &format!("\n{}\n    func add", fence.text), 1),
                    };
                    assert_ne!(with, new, "{at}");
                    folder.put(&format!("Tasks/{file}"), &with);
                }
            }
            _ => {}
        }
    }
    assert_eq!(files, 3);
    for args in [["check", "--typing", "checked", "Tasks"].as_slice(), &["test", "Tasks"]] {
        let (well, said) = folder.hidl(args);
        assert!(well && !said.contains("warning"), "{said}");
    }
}

#[test]
fn the_apps_among_the_samples_are_right() {
    let folder = Folder::new("apps");
    for (name, files) in [
        ("counter", ["project.hor", "scripts/Main.hor", "layouts/main.layout.hor"].as_slice()),
        ("notebook", &["project.hor", "scripts/Main.hor", "scripts/Tests.hor", "layouts/main.layout.hor"]),
    ] {
        for file in files {
            folder.put(&format!("{name}/{file}"), &example(&format!("apps/{name}/{file}")));
        }
        let has_tests = files.contains(&"scripts/Tests.hor");
        let test = ["test", name];
        let test = has_tests.then_some(test.as_slice());
        for args in [["check", "--typing", "strict", name].as_slice(), &["fmt", "--check", name]].into_iter().chain(test) {
            let (well, said) = folder.hidl(args);
            assert!(well && !said.contains("warning"), "{name}, {args:?}\n{said}");
        }
    }
}

/// The pages of the skill `hidl` that are read here.
const SKILL: [&str; 9] = ["language", "rules-and-tests", "time-and-tasks", "errors-and-data", "web", "project", "mistakes", "speed", "plugins"];

#[test]
fn what_an_agent_reads() {
    let page = "../../.agents/skills/hidl";
    read(&format!("{page}/SKILL.md"), "skill");
    for name in SKILL {
        read(&format!("{page}/references/{name}.md"), &format!("skill-{name}"));
    }
}

/// Every other page with an example. A block of HIDL says behind its quotes how it is checked, or that it is a fragment.
#[test]
fn every_example_of_every_page_is_checked() {
    use crate::documents::{pages, root};
    // These have a test of their own above or below, or in `src/lib.rs`.
    const CHAPTERS: [&str; 11] = [
        "docs/guide/1-first-script.md", "docs/guide/2-types.md", "docs/guide/3-time-and-files.md", "docs/guide/6-debug-and-publish.md",
        "docs/guide/7-program.md", "docs/guide/8-app.md", "docs/spec/v1/syntax.md", "docs/spec/v1/types.md", "docs/spec/v1/evaluation.md",
        "docs/spec/v1/build.md", "docs/agent/language/cli.md",
    ];
    let skill = |name: &str| format!(".agents/skills/hidl/{name}.md");
    let mut known: Vec<_> = CHAPTERS.map(str::to_owned).into();
    known.extend(GAMES.map(|(_, page)| page.strip_prefix("../").map_or(format!("docs/guide/{page}"), |page| format!("docs/{page}"))));
    known.extend(SKILL.iter().chain(&["windows"]).map(|name| skill(&format!("references/{name}"))));
    known.push(skill("SKILL"));
    let all = pages::all(&root());
    for page in &known {
        assert!(all.iter().any(|other| other.name == *page), "{page} is gone");
    }
    for page in all.iter().filter(|page| !pages::is_change_log(&page.name)) {
        let blocks = pages::blocks(&page.text);
        for block in &blocks {
            let says_how = block.kind.starts_with("hor ");
            assert!(says_how, "{}:{}: write `hor check`, `hor run`, `hor file=PATH` or `hor fragment`", page.name, block.line);
        }
        if !known.contains(&page.name) && blocks.iter().any(|block| block.kind != "hor fragment") {
            read(&format!("../../{}", page.name), "others");
        }
    }
}

#[test]
fn what_an_agent_reads_about_windows() {
    read("../../.agents/skills/hidl/references/windows.md", "skill-windows");
}

#[test]
fn the_specification_of_words() {
    read("../spec/v1/syntax.md", "words");
}

#[test]
fn the_specification_of_types() {
    read("../spec/v1/types.md", "spec-types");
}

#[test]
fn the_specification_of_running() {
    read("../spec/v1/evaluation.md", "running");
}

#[test]
fn the_specification_of_projects() {
    read("../spec/v1/build.md", "projects");
}

/// The tables of components, places and functions, as `reference.md` has them behind its first part.
fn reference() -> String {
    use hidl_compiler::gameplay::schema::{self, D2, D3, EngineSchema, Member, MemberKind};
    /// The first group with the fields of `group`. Those with the same ones share a table.
    fn first<'a>(members: &'a [Member], group: &Member) -> &'a Member {
        let is_same = |other: &&Member| other.members == group.members;
        members.iter().find(is_same).expect("it is one of them")
    }
    fn members(out: &mut String, members: &[Member]) {
        let what = |m: &Member| match m.kind {
            MemberKind::Method => (format!("`{}{}`", m.name, m.signature()), String::new()),
            _ => {
                let ty = match m.values {
                    [] if m.is_group() => format!("[a group](#{})", first(members, m).ty.replace('.', "").to_lowercase()),
                    [] => m.ty.to_owned(),
                    values => values.join(", "),
                };
                (format!("`{}`", m.name), ty)
            }
        };
        let documents = members.iter().any(|m| !m.default.is_empty());
        out.push_str(if documents {
            "| | Type | Without it | |\n| --- | --- | --- | --- |\n"
        } else {
            "| | Type | |\n| --- | --- | --- |\n"
        });
        for member in members {
            let (name, ty) = what(member);
            let only = if member.kind == MemberKind::Field
                && !member.writable
                && member.default.is_empty()
            {
                "Only to read. "
            } else {
                ""
            };
            let default = match (documents, member.default) {
                (false, _) => String::new(),
                (true, "") => " |".to_owned(),
                (true, _) if member.is_group() => " |".to_owned(),
                (true, default) => format!(" `{default}` |"),
            };
            out.push_str(&format!(
                "| {name} | {ty} |{default} {only}{} |\n",
                member.doc
            ));
        }
    }
    fn world(out: &mut String, title: &str, schema: &EngineSchema) {
        let is_3d = std::ptr::eq(schema, &D3);
        out.push_str(&format!("\n## {title}: scenes and prefabs\n\n### The `settings` of a scene\n\n"));
        members(out, schema::settings(is_3d));
        out.push_str("\n### Entity fields\n\n");
        members(out, &schema::entity_keys(is_3d).concat());
        out.push_str(&format!("\n## {title}: names in a script\n"));
        for root in schema.roots {
            out.push_str(&format!("\n### `{}`\n\n{}\n", root.name, root.doc));
            // The one of the scene is a component as every other.
            if let Some(component) = schema.components.iter().find(|component| std::ptr::eq(component.members, root.members)) {
                out.push_str(&format!("\nHas the same members as [`{0}`](#{1}).\n", component.name, component.name.to_lowercase()));
            } else if !root.members.is_empty() {
                out.push('\n');
                members(out, root.members);
            }
        }
        for shape in schema.shapes.iter().filter(|s| s.name != "Entity") {
            let doc = if shape.doc.is_empty() {
                String::new()
            } else {
                format!("\n{}\n", shape.doc)
            };
            out.push_str(&format!("\n### `{}`\n{doc}\n", shape.name));
            members(out, shape.members);
        }
        out.push_str("\n### Event functions of a behaviour\n\n");
        let calls: Vec<_> = schema.calls.iter().filter(|call| schema::not_yet(call.name).is_none()).copied().collect();
        members(out, &calls);
        out.push_str(&format!("\n## {title}: components\n"));
        for component in schema.usable() {
            out.push_str(&format!(
                "\n### `{}`\n\n{}\n\n",
                component.name, component.doc
            ));
            members(out, component.members);
            for group in component.members.iter().filter(|member| member.is_group()) {
                if !std::ptr::eq(first(component.members, group), group) {
                    continue;
                }
                let same = component.members.iter().filter(|other| other.members == group.members && other.name != group.name);
                let same: Vec<_> = same.map(|other| format!("`{}`", other.name)).collect();
                let same = if same.is_empty() { String::new() } else { format!(" The same fields apply to {}.", same.join(", ")) };
                out.push_str(&format!("\n#### `{}`\n\n{}{same}\n\n", group.ty, group.doc));
                members(out, group.members);
            }
        }
    }
    let mut out = String::new();
    world(&mut out, "2D", &D2);
    world(&mut out, "3D", &D3);
    layouts(&mut out);
    out
}

/// The parts of a layout with what can be written in each.
fn layouts(out: &mut String) {
    use hidl_syntax::layouts::{self, Property};
    let rows = |out: &mut String, properties: &[&Property]| {
        out.push_str("| | Type | |\n| --- | --- | --- |\n");
        for property in properties {
            let ty = match property.words[..] {
                [] => property.ty.to_owned(),
                _ => property.words.join(", "),
            };
            out.push_str(&format!("| `{}` | {ty} | {} |\n", property.name, property.doc.replace('|', "\\|")));
        }
    };
    let shared: Vec<&Property> = layouts::part("group").expect("it has nothing of its own").writable().collect();
    let is_shared = |property: &&Property| shared.iter().any(|other| std::ptr::eq(*other, *property));
    out.push_str(
        "\n## Layouts: elements\n\nA `*.layout.hor` file displays these elements over a scene, for example `button play { label: \"Play\", \
         on_pressed: \"play\" }`, or in the window of an app, for example `button play { label: \"Play\", on_pressed: play() }`. The events of an \
         app are listed below each element, with the type of `value`.\n\n### Properties of every element\n\n",
    );
    rows(out, &shared);
    for part in layouts::parts() {
        let own = part.writable().filter(|property| !is_shared(property));
        // The one that a value without a name is for.
        let first = part.primary();
        let mut own: Vec<&Property> = own.collect();
        own.sort_by_key(|property| !first.is_some_and(|first| std::ptr::eq(first, *property)));
        let mut holds = if part.holds { ". Can contain other elements" } else { "" }.to_owned();
        if let Some(first) = first {
            holds += &format!(". A value without a name sets `{}`", first.name);
        }
        out.push_str(&format!("\n### `{}` in a layout\n\n{}{holds}.\n", part.name, part.doc));
        if !own.is_empty() {
            out.push('\n');
            rows(out, &own);
        }
        if !part.events().is_empty() {
            out.push_str("\n| Event in an app | `value` | |\n| --- | --- | --- |\n");
            for event in part.events() {
                let says = match event.says {
                    "" => "none",
                    "dynamic" => "what it holds",
                    says => says,
                };
                out.push_str(&format!("| `{}` | {says} | {} |\n", event.name, event.doc));
            }
        }
        if !part.without.is_empty() {
            let without: Vec<_> = part.without.iter().map(|name| format!("`{name}`")).collect();
            out.push_str(&format!("\nNot supported: {}.\n", without.join(", ")));
        }
    }
}

/// `HIDL_WRITE_LISTS=1` writes the file anew.
#[test]
fn the_reference_is_the_table_of_the_engine() {
    const MARK: &str = "editor use. -->\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/guide/reference.md");
    let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    let (head, tables) = text.split_once(MARK).unwrap();
    let wanted = reference();
    if std::env::var_os("HIDL_WRITE_LISTS").is_some() {
        fs::write(&path, format!("{head}{MARK}{wanted}")).unwrap();
        return;
    }
    assert!(tables == wanted, "run this test with HIDL_WRITE_LISTS=1");
}

/// What the library of Hex declares for extensions, a row for each with its comment.
fn functions_of_hex() -> String {
    let mut out = String::from("\n| | |\n| --- | --- |\n");
    let mut doc = Vec::new();
    for line in hidl_compiler::packages::extension::LIBRARY.script.source.lines() {
        if let Some(text) = line.strip_prefix("/// ") {
            doc.push(text);
        } else {
            if let Some(declared) = line.strip_prefix("public ") {
                let declared = declared.strip_prefix("func ").map_or(declared, |rest| rest.split(" {").next().unwrap());
                out.push_str(&format!("| `{declared}` | {} |\n", doc.join(" ")));
            }
            doc.clear();
        }
    }
    out
}

/// `HIDL_WRITE_LISTS=1` writes them anew.
#[test]
fn the_functions_of_hex_are_all_here() {
    const MARK: &str = "from the library itself. -->\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/spec/v1/extensions.md");
    let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    let (head, table) = text.split_once(MARK).unwrap();
    let wanted = functions_of_hex();
    if std::env::var_os("HIDL_WRITE_LISTS").is_some() {
        fs::write(&path, format!("{head}{MARK}{wanted}")).unwrap();
        return;
    }
    assert!(table == wanted, "run this test with HIDL_WRITE_LISTS=1");
}

/// The start of a glTF model with nothing in it, which is all the check reads.
const EMPTY_MODEL: &str = "glTF\x02\0\0\0\x18\0\0\0\x04\0\0\0JSON{}  ";

const GAMES: [(&str, &str); 4] =
    [("2d", "4-game-2d.md"), ("3d", "5-game-3d.md"), ("rules", "../spec/v1/games.md"), ("extension", "../spec/v1/extensions.md")];

/// The games as they are at the end of their chapters. Horizon's tests play them.
#[test]
fn the_games_are_checked() {
    for (name, chapter) in GAMES {
        let folder = Folder::new(name);
        for fence in fences(chapter) {
            let kind = &fence.kind;
            // A part is one the played game does not have.
            let file = kind
                .strip_prefix("hor file=")
                .or(kind.strip_prefix("hor part="));
            if let Some(file) = file {
                folder.put(file, &fence.text);
                // The page says where the images, sounds and models come from.
                for asset in fence.text.split('"').filter(|text| text.starts_with("assets/")) {
                    folder.put(asset, if asset.ends_with(".glb") { EMPTY_MODEL } else { "" });
                }
            }
        }
        for typing in ["checked", "strict"] {
            let (well, said) = folder.hidl(&["check", "--typing", typing, "."]);
            assert!(well && !said.contains("warning"), "{chapter}\n{said}");
        }
    }
}

#[test]
fn a_script_takes_the_time_it_waits() {
    let folder = Folder::new("waits");
    folder.put(
        "hello.hor",
        "func main() { await 150ms; await 6fr; println(\"done\"); }",
    );
    let started = std::time::Instant::now();
    assert_eq!(
        folder.hidl(&["run", "hello.hor"]),
        (true, "done\n".to_owned())
    );
    assert!(started.elapsed().as_millis() >= 250);
}
