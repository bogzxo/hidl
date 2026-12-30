use super::{Component, D2, D3, EngineSchema, Member, MemberKind, ONLY_IN_TESTS, Param};

/// The names that [`every_call`] uses of a project, as its `project.hor` and its files have them.
const TAG: &str = "coin";
const LAYER: &str = "ground";
/// This one the script declares itself.
const COMPONENT: &str = "Spark";

/// A script that calls every function of the engine once with only what it must have, and once with everything, by place and
/// by name. The tests here and those of the engine take it, so a function that is new in the table is tried without
/// anybody thinking of it. It is for a project with the layer `ground`, the tag `coin`, a prefab, a scene and
/// a preset of the environment called `cave`, the sound `assets/tone.wav` and the scene of [`every_part`].
pub fn every_call(is_3d: bool) -> String {
    let engine: &EngineSchema = if is_3d { &D3 } else { &D2 };
    let mut calls = vec![];
    for root in engine.roots {
        // Its functions are those of the component.
        let members = match root.name {
            "pipeline" => engine.component("RenderPipeline2D").map_or(root.members, |of| of.members),
            _ => root.members,
        };
        // What only a test may call is refused in a behaviour. The engine's tests in scenes call that.
        for method in methods(members).filter(|method| root.name != "input" || !ONLY_IN_TESTS.contains(&method.name)) {
            add(&mut calls, &format!("{}.{}", root.name, method.name), method, is_3d);
        }
    }
    let parts = parts(engine);
    for part in &parts {
        for method in methods(part.members) {
            add(&mut calls, &format!("me.{}.{}", name(part), method.name), method, is_3d);
        }
    }
    for function in engine.functions {
        add(&mut calls, function.name, function, is_3d);
    }
    // Those that aren't in the table, because what they take depends on the project.
    let place = sample("at", if is_3d { "vec3" } else { "vec2" }, &[], is_3d);
    calls.extend([
        format!("spawn(prefabs.cave, {place})"),
        format!("spawn(prefabs.cave, at: {place})"),
        format!("spawn(prefabs.cave, at: {place}, level: 2)"),
        "save(\"level\", 2)".into(),
        "load(\"level\")".into(),
        "destroy(me)".into(),
        "change_scene(scenes.cave)".into(),
        "change_scene(scenes.cave, level: 2, fade: 0s)".into(),
        "quit()".into(),
    ]);
    let expects: Vec<_> = parts.iter().map(|part| format!("{}: {}", name(part), part.name)).collect();
    let calls: Vec<_> = calls.iter().map(|call| format!("        {call};\n")).collect();
    format!(
        "namespace Calls;\ncomponent {COMPONENT} {{ power: int = 1 }}\nbehaviour Cave(level: int = 1) for prefabs.cave {{ }}\nbehaviour Hall(level: int = 1) for scenes.cave {{ }}\n\
         behaviour Caller {{\n    expects {{ {} }}\n    on ready {{\n{}    }}\n}}\n",
        expects.join(", "),
        calls.concat()
    )
}

/// The scene with the entity that [`every_call`] is on, which has each component with functions once. In 3D that is the
/// environment too, without which `weather.change` and `weather.lightning` refuse to go on.
pub fn every_part(is_3d: bool) -> String {
    let (world, engine) = if is_3d { ("3d", &D3) } else { ("2d", &D2) };
    let parts: Vec<_> = parts(engine).iter().map(|part| format!("    {} {} {{}},\n", part.name, name(part))).collect();
    format!("scene {world}\nentity One {{\n{}    Caller caller {{}},\n}}\n", parts.concat())
}

/// The components that have functions, without those that the engine doesn't have yet.
fn parts(engine: &EngineSchema) -> Vec<&'static Component> {
    engine.usable().filter(|of| methods(of.members).next().is_some()).collect()
}

fn methods(members: &'static [Member]) -> impl Iterator<Item = &'static Member> {
    members.iter().filter(|member| member.kind == MemberKind::Method)
}

/// What the part is called on the entity.
fn name(part: &Component) -> String {
    part.name.to_lowercase()
}

/// Its call with what it must have, with everything, and with everything by name.
fn add(calls: &mut Vec<String>, name: &str, method: &Member, is_3d: bool) {
    let value = |param: &Param| sample(param.name, param.ty, param.values, is_3d);
    let named = |param: &Param| format!("{}: {}", param.name, value(param));
    let all = method.params;
    let must: Vec<_> = all.iter().filter(|param| !param.optional).collect();
    // One plays at a time, so the next one waits for the end of it.
    let name = &if name == "cutscene.play" { format!("await {name}") } else { name.to_owned() };
    // The field of a tween stands first, and the rest has names.
    if let [field, ..] = all && field.ty == "field" {
        for params in [must, all.iter().collect()] {
            let rest: Vec<_> = params[1..].iter().map(|param| named(param)).collect();
            calls.push(format!("{name}({}, {})", value(field), rest.join(", ")));
        }
        return;
    }
    calls.push(format!("{name}({})", must.iter().map(|param| value(param)).collect::<Vec<_>>().join(", ")));
    if !all.is_empty() {
        calls.push(format!("{name}({})", all.iter().map(value).collect::<Vec<_>>().join(", ")));
        calls.push(format!("{name}({})", all.iter().map(named).collect::<Vec<_>>().join(", ")));
    }
}

/// A value of a type of the table, as a script writes it.
fn sample(name: &str, ty: &str, values: &[&str], is_3d: bool) -> String {
    let place = if is_3d { "vec3(0, 1, 0)" } else { "vec2(0, 1)" };
    let written = match ty.trim_end_matches('?') {
        "field" => "me.position",
        // Where a tween goes to has the type of the field.
        "dynamic" if name == "to" => place,
        "dynamic" => "1",
        "vec2" => "vec2(0, 1)",
        "vec3" => "vec3(0, 1, 0)",
        "Task" => return format!("tween(me.position, to: {place}, time: 200ms)"),
        "place" if name == "facing" => "me",
        "place" => "vec3(0, 1, 0)",
        "quat" => "quat(0, 0, 0, 1)",
        "float" => "0.5",
        "int" => "2",
        "bool" => "true",
        "duration" => "200ms",
        "angle" => "90deg",
        "color" => "0xff8800",
        "action" => "move_x",
        "text" if name == "button" => "\"E\"",
        "text" => "\"run\"",
        "asset" if name == "preset" => "environments.cave",
        "asset" if name == "garment" => "garments.jacket",
        "asset" => "\"assets/tone.wav\"",
        "tag" => TAG,
        "layers" => LAYER,
        "component" => COMPONENT,
        "choice" => values[0],
        // A component that the entity has too, such as the `Path3D` to follow.
        other => match parts(if is_3d { &D3 } else { &D2 }).into_iter().find(|part| part.name == other) {
            Some(part) => return format!("me.{}", self::name(part)),
            None => panic!("`{name}` is a {other}, and no value of that type is known here"),
        },
    };
    written.into()
}
