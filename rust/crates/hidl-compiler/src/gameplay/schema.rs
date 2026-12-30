//! Everything the engine puts into a script's scope and into a document: one table for the
//! compiler, `hidl check` and the editor. The host has to provide what stands here, and no more.
use hidl_syntax::{ParseOptions, lex};

mod calls;
mod d2;
mod d3;
pub mod rules;

#[doc(hidden)]
pub use calls::{every_call, every_part};
pub use d2::D2;
pub use d3::{D3, GARMENT_SLOTS};

pub struct EngineSchema {
    pub components: &'static [Component],
    pub roots: &'static [Root],
    pub shapes: &'static [Shape],
    /// The functions of a behaviour the engine calls when something happens, if it has them.
    pub calls: &'static [Member],
    /// The functions that need nobody in front of them, such as `play_sound`. Those whose arguments depend on the
    /// project, such as `spawn`, aren't here.
    pub functions: &'static [Member],
}

/// What the tables know already and nobody can use yet: components that aren't finished in the engine or have no tool in Hex,
/// and functions that the engine calls because of them. The check refuses them, and nothing offers them. Hex has a test that
/// turns red if one of them still stands here in version 5.2.
pub const NOT_YET: &[&str] = &[];

/// What to say to who writes one of [`NOT_YET`].
pub fn not_yet(name: &str) -> Option<String> {
    NOT_YET.contains(&name).then(|| format!("`{name}` isn't supported by the engine yet."))
}

/// Whether the engine calls a function of this name by itself.
pub fn is_event(name: &str) -> bool {
    [&D2, &D3].into_iter().any(|engine| engine.calls.iter().any(|call| call.name == name))
}

/// Whether a function of the engine only answers and leaves the game as it is. `None` if the engine has none of this name.
pub fn only_asks(name: &str) -> Option<bool> {
    let members = [&D2, &D3].into_iter().flat_map(|engine| {
        let components = engine.components.iter().flat_map(|of| of.members);
        let roots = engine.roots.iter().flat_map(|of| of.members);
        let shapes = engine.shapes.iter().flat_map(|of| of.members);
        components.chain(roots).chain(shapes).chain(engine.functions)
    });
    let mut methods = members.filter(|member| member.kind == MemberKind::Method && member.name == name).peekable();
    methods.peek()?;
    // `set_preset` says whether there is one of that name, and takes it.
    Some(methods.all(|method| method.ty != "void" && !method.ty.starts_with("Task<") && !name.starts_with("set_")))
}

/// Two fields of a component that say the same in two ways, so that only one of them can count.
pub const ONE_OF_TWO: &[(&str, [&str; 2])] = &[("Camera3D", ["fov", "focal_length"])];

/// Whole numbers that a field of a component can't have though they lie between its limits, and what to say of them.
pub const NOT_THESE: &[(&str, &str, std::ops::RangeInclusive<i64>, &str)] =
    &[
        ("Camera3D", "bokeh_blades", 1..=4, "must be 0 (round aperture), or 5 or more."),
        ("TerrainLayer3D", "variants", 2..=3, "must be 1 or 4."),
    ];

pub struct Component {
    pub name: &'static str,
    pub members: &'static [Member],
    pub doc: &'static str,
}

/// What an entity of a scene or a prefab says of itself besides its components: its pose, and then what both worlds have.
pub fn entity_keys(is_3d: bool) -> [&'static [Member]; 2] {
    const FLAT: &[Member] = &[
        field("position", "vec2", "(0, 0)", "Position relative to its parent. X points right, Y points up."),
        field("size", "vec2", "(1, 1)", "Width and height in world units. The size of a sprite."),
        field("rotation", "angle", "0deg", "Counterclockwise rotation, for example `90deg`."),
        field("scale", "vec2", "(1, 1)", "Scale of the entity and its children."),
        choice(
            "origin",
            &["center", "bottom", "top", "left", "right", "bottom_left", "bottom_right", "top_left", "top_right"],
            "center",
            "The point of the entity that is at its `position`.",
        ),
        field("z_offset", "float", "0", "Draw order within a layer and order. Higher values are drawn later."),
        field("inherit_parent", "bool", "true", "Whether it moves with its parent entity."),
    ];
    const DEEP: &[Member] = &[
        field("position", "vec3", "(0, 0, 0)", "Position relative to its parent, in meters. Y points up, -Z is forward."),
        field("rotation", "vec3", "(0, 0, 0)", "Pitch, yaw and roll in degrees, as numbers without a unit."),
        field("scale", "vec3", "(1, 1, 1)", "Scale of the entity and its children."),
        choice(
            "loading",
            &["auto", "always", "near"],
            "auto",
            "When it is in memory in a scene larger than 1 km. `auto` loads static objects near the camera, and always keeps objects that move, run a script or are named by one. `always` keeps it everywhere. `near` loads it near the camera even if it moves.",
        ),
    ];
    const BOTH: &[Member] = &[
        field("layer", "layer", "default", "One of the `layers` from `project.hor`. Determines draw order and collisions."),
        field("tags", "tags", "[]", "`tags` from `project.hor`, used by scripts to identify entities."),
        field("enabled", "bool", "true", "Whether the entity and its children are active in the game."),
        field("locked", "bool", "false", "Prevents changes in the viewport of the editor."),
        choice("spatial", &["none"], "none", "`none` for an entity without a position, for example one that only runs a script."),
    ];
    [if is_3d { DEEP } else { FLAT }, BOTH]
}

const CLEAR: Member = field("clear", "color", "0x000000", "The background color.");
const TICK_RATE: Member =
    count("tick_rate", 1, 1000, "60", "Number of fixed updates per second, independent of the frame rate.");

/// What stands in the `settings` of a scene.
pub fn settings(is_3d: bool) -> &'static [Member] {
    const FLAT: &[Member] = &[
        field("gravity", "vec2", "(0, -980)", "Gravity in units/s². `(0, 0)` for a top-down game."),
        CLEAR,
        TICK_RATE,
    ];
    const DEEP: &[Member] =
        &[field("gravity", "vec3", "(0, -9.81, 0)", "Gravity in m/s²."), CLEAR, TICK_RATE];
    if is_3d { DEEP } else { FLAT }
}

/// A name that is there without an import, such as `me` or `physics3d`.
pub struct Root {
    pub name: &'static str,
    /// What the engine itself puts there. A document or the project may add more.
    pub members: &'static [Member],
    pub doc: &'static str,
}

pub struct Shape {
    pub name: &'static str,
    pub members: &'static [Member],
    pub doc: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    Field,
    Method,
    Event,
}

/// Its type is a type of the language, the name of a [`Shape`], or one of these: `color`; `asset`, the path
/// of a file; `choice`, one of `values`; `layers`, a set of layers; `layer`, a layer or a set of them;
/// `tag`; `action`, one of the input; `place`, a `vec3` in the world or an entity, which is followed while it moves. A `?` at
/// the end means that it may be `null`. Of a group of fields it is a type of its own, `Environment3D.fog`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: &'static str,
    /// Of a method, what it returns.
    pub ty: &'static str,
    pub kind: MemberKind,
    pub writable: bool,
    pub doc: &'static str,
    /// Of a method.
    pub params: &'static [Param],
    /// Every value a `choice` can have.
    pub values: &'static [&'static str],
    /// As a document writes it. Empty for what isn't a field of a document.
    pub default: &'static str,
    /// Of a number that the engine refuses if it is 0 or less, and of a list of them.
    pub above_zero: bool,
    /// Of an `int`, the smallest and the largest that the engine takes.
    pub whole: (i64, i64),
    /// Of a `float`, the smallest and the largest that make sense, in hundredths. Twice 0 for one that can be any number.
    pub share: (i16, u16),
    /// Whether a component is nothing without it.
    pub needed: bool,
    /// Of a list, how many items the engine can't do without.
    pub least: usize,
    /// Of a list, the other list of the same component whose items these belong to. More of these would belong to nothing.
    pub belongs_to: &'static str,
    /// Of a group of fields, such as `fog` of an `Environment3D`, the fields in it. A document writes them in a block. Of a list of
    /// blocks, the fields in each.
    pub members: &'static [Member],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Param {
    pub name: &'static str,
    pub ty: &'static str,
    pub optional: bool,
    pub values: &'static [&'static str],
}

impl Member {
    const fn new(name: &'static str, ty: &'static str, kind: MemberKind, doc: &'static str) -> Self {
        Self {
            name,
            ty,
            kind,
            writable: matches!(kind, MemberKind::Field),
            doc,
            params: &[],
            values: &[],
            default: "",
            above_zero: false,
            whole: (i32::MIN as i64, i32::MAX as i64),
            share: (0, 0),
            needed: false,
            least: 0,
            belongs_to: "",
            members: &[],
        }
    }

    /// From where to where a `float` goes that is a share of something.
    pub fn range(&self) -> Option<std::ops::RangeInclusive<f64>> {
        let (least, most) = self.share;
        (self.share != (0, 0)).then(|| f64::from(least) / 100.0..=f64::from(most) / 100.0)
    }

    /// Whether it is a group of fields. It stays the one it is, and only what is in it gets values.
    pub fn is_group(&self) -> bool {
        !self.members.is_empty() && !self.is_listed()
    }

    /// Whether it is a list of blocks, each with the fields in [`members`](Self::members).
    pub fn is_listed(&self) -> bool {
        !self.members.is_empty() && self.ty.starts_with("list<")
    }

    /// The field that stands for the whole group in an example: the one that says which kind it is, or else its first.
    pub fn first_of_group(&self) -> &'static str {
        let named = self.members.iter().find(|member| member.name == "mode").or(self.members.first());
        named.map_or("", |member| member.name)
    }

    /// How many items a list has if nobody writes it.
    pub fn default_length(&self) -> usize {
        let inside = self.default.trim_start_matches('[').trim_end_matches(']');
        let mut depth = 0;
        let commas = inside.chars().filter(|&c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            c == ',' && depth == 0
        });
        commas.count() + usize::from(!inside.trim().is_empty())
    }

    /// Whether a script can't put anything in its place. To an event it adds a function.
    pub fn is_shown(&self) -> bool {
        !self.writable && self.kind != MemberKind::Event
    }

    /// `(from: vec3, layer?: layer) -> Hit3D?`, or the type of a field.
    pub fn signature(&self) -> String {
        if self.kind != MemberKind::Method {
            return self.ty.into();
        }
        let params: Vec<_> = self
            .params
            .iter()
            .map(|p| format!("{}{}: {}", p.name, if p.optional { "?" } else { "" }, p.ty))
            .collect();
        match self.ty {
            "" | "void" => format!("({})", params.join(", ")),
            ty => format!("({}): {ty}", params.join(", ")),
        }
    }
}

/// A field that is not in a document.
const fn value(name: &'static str, ty: &'static str, doc: &'static str) -> Member {
    Member::new(name, ty, MemberKind::Field, doc)
}

const fn read_only(name: &'static str, ty: &'static str, doc: &'static str) -> Member {
    let mut member = value(name, ty, doc);
    member.writable = false;
    member
}

/// One of a few names, which only the engine changes.
const fn read_only_choice(name: &'static str, values: &'static [&'static str], doc: &'static str) -> Member {
    let mut member = read_only(name, "choice", doc);
    member.values = values;
    member
}

/// A field of a document, with its default.
const fn field(name: &'static str, ty: &'static str, default: &'static str, doc: &'static str) -> Member {
    let mut member = value(name, ty, doc);
    member.default = default;
    member
}

/// A number that the engine works out if nobody says it. 0 would be neither, so it is refused.
const fn worked_out(name: &'static str, ty: &'static str, doc: &'static str) -> Member {
    let mut member = field(name, ty, "null", doc);
    member.above_zero = true;
    member
}

/// A number that makes no sense at 0 or below.
const fn positive(name: &'static str, ty: &'static str, default: &'static str, doc: &'static str) -> Member {
    let mut member = field(name, ty, default, doc);
    member.above_zero = true;
    member
}

/// A whole number of something, from `least` to `most`.
const fn count(name: &'static str, least: i64, most: i64, default: &'static str, doc: &'static str) -> Member {
    let mut member = field(name, "int", default, doc);
    member.whole = (least, most);
    member
}

/// A share of something, from 0 to so many hundredths.
const fn share(name: &'static str, most: u16, default: &'static str, doc: &'static str) -> Member {
    let mut member = field(name, "float", default, doc);
    member.share = (0, most);
    member
}

/// A number from -1 for all of one thing to 1 for all of its opposite.
const fn balance(name: &'static str, default: &'static str, doc: &'static str) -> Member {
    let mut member = field(name, "float", default, doc);
    member.share = (-100, 100);
    member
}

/// Something without which a component is nothing.
const fn needed(name: &'static str, ty: &'static str, doc: &'static str) -> Member {
    let mut member = field(name, ty, "\"\"", doc);
    member.needed = true;
    member
}

/// More the engine doesn't count.
const MOST: i64 = u32::MAX as i64;

const fn choice(
    name: &'static str,
    values: &'static [&'static str],
    default: &'static str,
    doc: &'static str,
) -> Member {
    let mut member = field(name, "choice", default, doc);
    member.values = values;
    member
}

/// Fields that belong together, with one name in front of them. `ty` is the name of the component, a point and `name`.
const fn group(name: &'static str, ty: &'static str, members: &'static [Member], doc: &'static str) -> Member {
    let mut member = read_only(name, ty, doc);
    member.default = "{}";
    member.members = members;
    member
}

/// A list of blocks with fields. Scripts read it.
const fn listed(name: &'static str, ty: &'static str, members: &'static [Member], doc: &'static str) -> Member {
    let mut member = read_only(name, ty, doc);
    member.default = "[]";
    member.members = members;
    member
}

/// One of a few names that the engine works out if nobody says it.
const fn choice_or_null(name: &'static str, values: &'static [&'static str], doc: &'static str) -> Member {
    let mut member = field(name, "choice?", "null", doc);
    member.values = values;
    member
}

const fn method(name: &'static str, params: &'static [Param], ty: &'static str, doc: &'static str) -> Member {
    let mut member = Member::new(name, ty, MemberKind::Method, doc);
    member.params = params;
    member
}

const fn event(name: &'static str) -> Member {
    Member::new(name, "event", MemberKind::Event, "")
}

const fn param(name: &'static str, ty: &'static str) -> Param {
    Param { name, ty, optional: false, values: &[] }
}

const fn optional(name: &'static str, ty: &'static str) -> Param {
    Param { name, ty, optional: true, values: &[] }
}

const fn one_of(name: &'static str, values: &'static [&'static str]) -> Param {
    Param { name, ty: "choice", optional: false, values }
}

const fn optional_of(name: &'static str, values: &'static [&'static str]) -> Param {
    Param { name, ty: "choice", optional: true, values }
}

/// The ways a tween goes, as `horizon-tween` has them.
const CURVES: &[&str] = &[
    "linear", "in_sine", "out_sine", "in_out_sine", "in_quad", "out_quad", "in_out_quad", "in_cubic", "out_cubic",
    "in_out_cubic", "in_quart", "out_quart", "in_out_quart", "in_quint", "out_quint", "in_out_quint", "in_expo", "out_expo",
    "in_out_expo", "in_circ", "out_circ", "in_out_circ", "in_back", "out_back", "in_out_back", "in_elastic", "out_elastic",
    "in_out_elastic", "in_bounce", "out_bounce", "in_out_bounce",
];

/// The compiler looks at its first argument itself, because it is a field and not what the field holds.
const TWEEN: Member = method(
    "tween",
    &[param("field", "field"), param("to", "dynamic"), param("time", "duration"), optional_of("ease", CURVES)],
    "Task<bool>",
    "Animates a field to another value, for example `tween(me.position, to: place, time: 300ms, ease: out_back)`. Starts immediately without blocking. `await` returns `true` when it has finished, or `false` if another tween replaced it.",
);

/// The way from one camera to another, in both worlds.
const SHOW: Member = method(
    "show",
    &[optional("fade", "duration"), optional_of("ease", CURVES)],
    "Task<bool>",
    "Makes this camera active and deactivates the previous one. With `fade`, the view blends within that time, for example `scene.Door.eye.show(fade: 800ms)`. Without it, the view cuts. `await` returns `true` when finished, or `false` if another camera was shown first.",
);

/// A scene that plays by itself, in both worlds.
const CUTSCENE: Root = Root {
    name: "cutscene",
    members: &[
        method(
            "play",
            &[param("task", "Task"), optional("skip", "action"), optional("letterbox", "bool"), optional("controls", "bool")],
            "Task<bool>",
            "Takes control from the player while the task of an `async func` runs, for example `cutscene.play(this.crossing(), skip: confirm)`. Controls, camera and `letterbox` bars are restored when it ends for any reason. With `controls: true`, the player keeps control. The `skip` action and `stop()` run the rest immediately behind a black screen, so everything ends in its final position. `await` returns `true` if it played to the end, or `false` if it was skipped or its `task` failed.",
        ),
        read_only("playing", "bool", "Whether a cutscene is playing. Calling `play` or `save` during that time is an error."),
    ],
    doc: "Plays cutscenes.",
};

/// The buses of the sound, whose volume a player sets.
const BUSES: &[&str] = &["music", "effects", "interface"];

/// `play_sound`, whose place is a `vec2` in one world and a `vec3` in the other.
const fn play_sound(params: &'static [Param]) -> Member {
    method(
        "play_sound",
        params,
        "void",
        "Plays a sound once, for example `play_sound(\"assets/audio/coin.wav\", at: me.position)`. Without `at`, it has the same volume everywhere. It continues even if the entity that started it is destroyed.",
    )
}

/// Whether the game simulates the next frame while the last one is rendered.
const SIMULATE_AHEAD: Member = method(
    "simulate_ahead",
    &[param("on", "bool")],
    "void",
    "Turns the simulation of the next frame during rendering on or off, for example for an option in a menu. On raises the frame rate of CPU-bound games and adds up to one frame of input delay. Requires `simulate_ahead: true` in `project.hor`.",
);

/// How the window of a game stands on the screen.
const SET_FULLSCREEN: Member = method(
    "set_fullscreen",
    &[param("on", "bool")],
    "void",
    "Switches the game window to full screen or back, for example for an option in a menu. Stays in effect across scenes. `fullscreen: true` in `project.hor` starts the game in full screen.",
);
const IS_FULLSCREEN: Member = method(
    "is_fullscreen",
    &[],
    "bool",
    "Whether the game window is in full screen. Also changes when the player switches with the window's own button. `set_fullscreen` shows here from the next tick on.",
);

const BUTTONS: [Member; 2] = [
    method("held", &[param("action", "action")], "bool", "Whether the action is held."),
    method("pressed", &[param("action", "action")], "bool", "Whether the action was pressed in this tick."),
];

const ON_PRESSED: Member = method(
    "on_pressed",
    &[param("name", "text")],
    "void",
    "Called when a button of a layout over the scene is pressed. `name` is the value of its `on_pressed`. Called in all behaviours of the scene that have this function.",
);
const ON_CHANGED: Member = method(
    "on_changed",
    &[param("name", "text"), param("value", "dynamic")],
    "void",
    "Called when a control of a layout over the scene changes, for example a slider, a switch or a list. `name` is the value of its `on_changed`, `value` the new number, text or bool.",
);
const RUMBLE: Member = method(
    "rumble",
    &[param("strength", "float"), param("time", "duration")],
    "void",
    "Vibrates the player's gamepad, for example `input.rumble(0.5, time: 200ms)`. `strength` is 0 to 1.",
);
/// The functions of `input` that press what a player would press. Only a test in a scene has them.
pub const ONLY_IN_TESTS: &[&str] = &["press", "release"];
const PRESSING: [Member; 2] = [
    method(
        "press",
        &[param("action", "action"), optional("value", "float")],
        "void",
        "Presses an action from the next tick until `input.release`, like a player. For an axis, `value` is the amount, for example `input.press(move_x, -1)`. The default is 1. Only available in tests with a scene.",
    ),
    method("release", &[param("action", "action")], "void", "Releases an action pressed with `input.press`. Only available in tests with a scene."),
];
const WAYS: &[&str] = &["minus", "plus"];

/// How a player changes the keys.
const REBINDING: [Member; 4] = [
    method(
        "next_button",
        &[],
        "text?",
        "Waits for the next key or button, for example `let button = await input.next_button();`. Returns its name as used in `actions` of `project.hor`, or `null` for Escape. The game ignores this key press. Use `try await input.next_button() within 5s else null` for a timeout.",
    ),
    method(
        "rebind",
        &[param("action", "action"), param("button", "text?"), optional_of("way", WAYS)],
        "void",
        "Assigns another key to an action, or another gamepad button if `button` names one. It is removed from the action that used it before. `null` changes nothing. `way` selects the direction for an action with two, for example `zoom`. The default is `plus`.",
    ),
    method("reset", &[param("action", "action")], "void", "Resets the keys of an action to the project defaults."),
    method(
        "buttons_of",
        &[param("action", "action"), optional_of("way", WAYS)],
        "list<text>",
        "The current keys and buttons of an action, with names as in `project.hor`.",
    ),
];
const BURST: Member = method(
    "burst",
    &[param("count", "int")],
    "void",
    "Emits a number of particles at once, independent of `rate` and `emitting`.",
);
const QUERY: Member = method("query", &[param("tag", "tag")], "list<Entity>", "All entities with this tag.");
const LOAD_AROUND: Member = method(
    "load_around",
    &[param("place", "vec3")],
    "Task<bool>",
    "Loads the part of a large scene around a place before something goes there, for example `await world.load_around(scene.Gate.position);`. `await` returns `true` when it is loaded, or `false` if it couldn't be. Returns immediately in a scene that is loaded as a whole.",
);
const ALL: Member = method(
    "all",
    &[param("kind", "component")],
    "list",
    "All components of a type declared in a script, for example `world.all(SpawnPoint)`. The `entity` of each is its owner.",
);

/// The input actions every project has, with what does them as a `project.hor` would write it, which can give them
/// others. Keyboard and gamepad alike, so a game is played with either from the start. Those without any follow the
/// mouse and the right stick.
pub const ACTIONS: &[(&str, &str)] = &[
    (
        "move_x",
        "{ minus: [A, Left, Pad.LeftStickLeft, Pad.DPadLeft], plus: [D, Right, Pad.LeftStickRight, Pad.DPadRight] }",
    ),
    ("move_y", "{ minus: [S, Down, Pad.LeftStickDown, Pad.DPadDown], plus: [W, Up, Pad.LeftStickUp, Pad.DPadUp] }"),
    (
        "steer",
        "{ minus: [A, Left, Pad.LeftStickLeft, Pad.DPadLeft], plus: [D, Right, Pad.LeftStickRight, Pad.DPadRight] }",
    ),
    ("jump", "[Space, W, Up, Z, K, Pad.A]"),
    ("run", "[ShiftLeft, ShiftRight, X, J, Pad.B]"),
    ("fire", "[J, Z, ControlLeft, Mouse.Left, Pad.X, Pad.RightTrigger]"),
    ("shoot", "[J, Z, ControlLeft, Mouse.Left, Pad.X, Pad.RightTrigger]"),
    ("attack", "[J, Z, K, X, Mouse.Left, Pad.X]"),
    ("dash", "[Space, ShiftLeft, ShiftRight, Pad.B]"),
    ("interact", "[E, Enter, F, Mouse.Right, Pad.Y]"),
    ("throttle", "[W, Up, Pad.RightTrigger]"),
    ("accelerate", "[W, Up, Pad.RightTrigger]"),
    ("brake", "[S, Down, Pad.LeftTrigger]"),
    ("turbo", "[Space, ShiftLeft, ShiftRight, Z, X, Pad.A]"),
    ("sunset_toggle", "[Tab, T]"),
    ("render_toggle", "[P]"),
    ("quit", "[Escape, Pad.Back]"),
    ("pointer_x", ""),
    ("pointer_y", ""),
];

/// Those of a 3D project besides, which the default character controller asks for, and what is different there: W walks.
pub const ACTIONS_3D: &[(&str, &str)] = &[
    ("jump", "[Space, Pad.A]"),
    ("look_x", ""),
    ("look_y", ""),
    ("sprint", "[ShiftLeft, ShiftRight, Pad.LeftStick]"),
    ("crouch", "[ControlLeft, C, Pad.B]"),
    ("toggle_view", "[V, Pad.RightStick]"),
];

/// [`ACTIONS`], in 3D with what [`ACTIONS_3D`] has besides or instead.
pub fn actions(is_3d: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
    let more = if is_3d { ACTIONS_3D } else { &[] };
    let flat = ACTIONS.iter().filter(|(name, _)| !more.iter().any(|(other, _)| other == name));
    flat.chain(more).copied()
}

/// What keys are called in `actions` of a `project.hor`, by where they are on an American keyboard.
#[rustfmt::skip]
pub const KEYS: &[&str] = &[
    "Space", "Apostrophe", "Comma", "Minus", "Period", "Slash", "Number0", "Number1", "Number2",
    "Number3", "Number4", "Number5", "Number6", "Number7", "Number8", "Number9", "Semicolon",
    "Equal", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q",
    "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "LeftBracket", "BackSlash", "RightBracket",
    "GraveAccent", "World1", "World2", "Escape", "Enter", "Tab", "Backspace", "Insert", "Delete",
    "Right", "Left", "Down", "Up", "PageUp", "PageDown", "Home", "End", "CapsLock", "ScrollLock",
    "NumLock", "PrintScreen", "Pause", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10",
    "F11", "F12", "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23",
    "F24", "F25", "Keypad0", "Keypad1", "Keypad2", "Keypad3", "Keypad4", "Keypad5", "Keypad6",
    "Keypad7", "Keypad8", "Keypad9", "KeypadDecimal", "KeypadDivide", "KeypadMultiply",
    "KeypadSubtract", "KeypadAdd", "KeypadEnter", "KeypadEqual", "ShiftLeft", "ControlLeft",
    "AltLeft", "SuperLeft", "ShiftRight", "ControlRight", "AltRight", "SuperRight", "Menu",
];
/// The buttons of a mouse, behind `Mouse.`.
pub const MOUSE: &[&str] = &["Left", "Right", "Middle", "Button4", "Button5"];
/// The buttons of a gamepad as an Xbox has them, behind `Pad.`. A trigger or a stick counts for how far it is pushed.
#[rustfmt::skip]
pub const PAD: &[&str] = &[
    "A", "B", "X", "Y", "LeftBumper", "RightBumper", "Back", "Start", "Home", "LeftStick",
    "RightStick", "DPadUp", "DPadRight", "DPadDown", "DPadLeft", "LeftTrigger", "RightTrigger",
    "LeftStickUp", "LeftStickRight", "LeftStickDown", "LeftStickLeft", "RightStickUp",
    "RightStickRight", "RightStickDown", "RightStickLeft",
];

/// A field that had another name once: the component, if it is about one alone, the old name and the new one.
const RENAMED: &[(&str, &str, &str)] = &[
    ("Sprite2D", "layer", "sorting_layer"),
    ("Text2D", "layer", "sorting_layer"),
    ("Tilemap2D", "layer", "sorting_layer"),
    ("ParticleEmitter2D", "layer", "sorting_layer"),
    ("Sprite2D", "color", "tint"),
    ("Camera2D", "view_size", "viewport"),
    ("ParticleEmitter2D", "max_age", "lifetime"),
    ("ParticleEmitter2D", "emissive", "start_emissive_strength"),
    ("AudioSource3D", "clip", "audio"),
    ("AudioSource3D", "looping", "loop"),
    ("AudioArea3D", "looping", "loop"),
    ("Entity", "tag", "tags"),
    ("", "at", "position"),
    ("", "pos", "position"),
    ("", "made_of", "surface"),
    ("FootstepSound3D", "ground", "surface"),
    ("water3d", "surface", "surface_height"),
    ("Camera2D", "place", "screen_to_world"),
    ("Camera2D", "project", "world_to_screen"),
    ("Camera3D", "project", "world_to_screen"),
    ("Camera3D", "ray", "screen_to_ray"),
    ("input", "down", "held"),
    ("Light2D", "radius", "range"),
    ("Light2D", "reach", "shadow_distance"),
    ("Light2D", "aperture", "outer_angle"),
    ("RigidBody2D", "push", "apply_impulse"),
    ("RigidBody2D", "stops_flush", "character_contacts"),
    ("RigidBody2D", "passes_one_way", "ignore_one_way"),
    ("RigidBody3D", "push", "apply_impulse"),
    ("RigidBody3D", "weight", "total_mass"),
    ("Hitbox2D", "hit", "on_hit"),
    ("Hurtbox2D", "hurt", "on_hurt"),
    ("Ragdoll3D", "limp", "active"),
    ("Ragdoll3D", "push", "apply_impulse"),
    ("Ragdoll3D", "muscles", "motor_strength"),
    ("Ragdoll3D", "tone", "settle_strength"),
    ("Ragdoll3D", "tone_fade", "settle_time"),
    ("Ragdoll3D", "most_spin", "max_angular_velocity"),
    ("Ragdoll3D", "brace", "brace_strength"),
    ("Animator3D", "travel", "root_motion_delta"),
    ("Animator3D", "blend_share", "blend_weight"),
    ("Animator3D", "play_on", "play_layer"),
    ("Animator3D", "stop_on", "stop_layer"),
    ("Animator3D", "turn", "rotate_bone"),
    ("Animator3D", "reach", "ik_to"),
    ("Animator3D", "release", "release_bone"),
    ("ParticleEmitter2D", "maximum", "max_particles"),
    ("ParticleEmitter3D", "maximum", "max_particles"),
    ("ParticleEmitter3D", "turn", "max_spin_speed"),
    ("ParticleEmitter3D", "warm", "prewarm"),
    ("ParticleEmitter3D", "look", "sprite"),
    ("ParticleEmitter3D", "lands", "collision"),
    ("GroundUnder", "share", "weight"),
    ("PlantField3D", "reach", "draw_distance"),
    ("PlantField3D", "full", "full_density_distance"),
    ("PlantField3D", "root", "root_color"),
    ("PlantField3D", "tip", "tip_color"),
    ("PlantKind3D", "reach", "draw_distance"),
    ("PlantKind3D", "share", "weight"),
    ("PlantKind3D", "sink", "ground_offset"),
    ("PlantKind3D", "lean", "random_tilt"),
    ("PlantKind3D", "thins_out", "scales_with_quality"),
    ("TerrainLayer3D", "metres", "tile_size"),
    ("Environment3D", "detail_error", "lod_error"),
    ("Environment3D", "detail_distance", "lod_distance"),
    ("AudioSource3D", "walls", "occlusion"),
    ("AudioSource3D", "echo", "reverb"),
    ("FootPlacement3D", "reach", "max_offset"),
    ("FootPlacement3D", "tilt", "slope_weight"),
    ("CharacterBody3D", "skin", "skin_width"),
    ("PrototypeBlock3D", "collide", "collision"),
    ("Joint3D", "collide", "collision"),
    ("", "sorting_order", "order_in_layer"),
    ("", "asset_path", "asset"),
    ("", "image", "asset"),
    ("", "texture", "asset"),
    ("", "model", "asset"),
    ("", "normal_path", "normal_map"),
    ("", "orm_path", "orm_map"),
    ("", "emissive_path", "emissive_map"),
    ("", "font_path", "font"),
    ("", "layout_path", "layout"),
    ("", "sound_path", "audio"),
    ("", "casts_shadows", "cast_shadows"),
    ("", "linear_drag", "linear_damping"),
    ("", "continuous_collision", "continuous"),
    ("", "collision_layer", "layer"),
    ("", "collision_mask", "mask"),
    ("", "simulation_type", "kind"),
    ("", "start_emissive", "start_emissive_strength"),
    ("", "end_emissive", "end_emissive_strength"),
];

/// The arguments of the engine's functions that had another name once: the function, the old name and the new one.
const RENAMED_ARGUMENTS: &[(&str, &str, &str)] = &[
    ("play", "in_step", "sync"),
    ("look_at", "share", "weight"),
    ("ik_to", "share", "ik_weight"),
];

/// What the argument `name` of the engine's function `of` is called now.
pub fn renamed_argument(of: &str, name: &str) -> Option<&'static str> {
    RENAMED_ARGUMENTS.iter().find(|(function, old, _)| *function == of && *old == name).map(|(.., new)| *new)
}

/// What the engine hands to the function `name` of a behaviour as `param`, its parameter number `at`, which needs no type for
/// that reason.
pub fn handed(name: &str, param: &str, at: usize, is_3d: bool) -> Option<&'static str> {
    let schema = if is_3d { &D3 } else { &D2 };
    let call = schema.calls.iter().find(|call| call.name == name)?;
    // Another name for it is the script's own affair.
    let param = call.params.iter().find(|known| known.name == param).or(call.params.get(at))?;
    Some(param.ty)
}

/// What else has to change with the old name `name`, for the few whose number means something else under the new one.
pub fn renamed_number(name: &str) -> Option<&'static str> {
    Some(match name {
        "aperture" => "It is the half angle of the cone, so halve the old value",
        "sink" => "Its direction is reversed, so negate the old value",
        _ => return None,
    })
}

/// What the field `name` of a component or entity is called now.
pub fn renamed(of: &str, name: &str) -> Option<&'static str> {
    let of = if of == "me" { "Entity" } else { of };
    let entry = RENAMED.iter().find(|(only, old, _)| *old == name && (only.is_empty() || *only == of))?;
    Some(entry.2)
}

/// Fields that went into a group with another name: the old one, the group and the new one.
const MOVED: &[(&str, &str, &str)] = &[
    ("base_color_map", "maps", "base_color"),
    ("normal_map", "maps", "normal"),
    ("orm_map", "maps", "orm"),
    ("emissive_map", "maps", "emissive"),
    ("emissive", "emission", "color"),
    ("emissive_strength", "emission", "strength"),
    ("clearcoat", "coat", "strength"),
    ("clearcoat_roughness", "coat", "roughness"),
];

/// Where the field `name` stands that somebody looks for beside the groups of `members`: `density` and `fog_density` are
/// `fog.density`. `None` if no group has it, or more than one.
pub fn in_a_group(members: &'static [Member], name: &str) -> Option<(&'static Member, &'static Member)> {
    let groups = || members.iter().filter(|member| member.is_group());
    let moved = MOVED.iter().filter(|(old, ..)| *old == name).find_map(|(_, of, new)| {
        let group = groups().find(|group| group.name == *of)?;
        Some((group, group.members.iter().find(|one| one.name == *new)?))
    });
    if moved.is_some() {
        return moved;
    }
    let behind = |group: &Member| name.strip_prefix(group.name).and_then(|rest| rest.strip_prefix('_')).unwrap_or(name).to_owned();
    let whole = groups().find_map(|group| Some((group, group.members.iter().find(|one| one.name == behind(group) && one.name != name)?)));
    let mut alone = groups().filter_map(|group| Some((group, group.members.iter().find(|one| one.name == name)?)));
    whole.or_else(|| alone.next().filter(|_| alone.next().is_none()))
}

impl EngineSchema {
    pub fn component(&self, name: &str) -> Option<&'static Component> {
        // Documents may write the whole name, `Horizon.Physics.Collider3D`.
        let name = name.rsplit('.').next()?;
        self.components.iter().find(|c| c.name == name)
    }

    /// The components that somebody can use, without those that the engine doesn't have yet.
    pub fn usable(&self) -> impl Iterator<Item = &'static Component> + Clone + use<> {
        self.components.iter().filter(|component| not_yet(component.name).is_none())
    }

    pub fn function(&self, name: &str) -> Option<&'static Member> {
        self.functions.iter().find(|f| f.name == name)
    }

    pub fn root(&self, name: &str) -> Option<&'static Root> {
        self.roots.iter().find(|r| r.name == name)
    }

    /// The members of a value of this type, `?` or not.
    pub fn shape(&self, ty: &str) -> Option<&'static [Member]> {
        let ty = ty.trim_end_matches('?');
        let shape = self.shapes.iter().find(|s| s.name == ty).map(|s| s.members);
        shape.or_else(|| self.component(ty).map(|c| c.members)).or_else(|| self.group(ty).map(|group| group.members))
    }

    /// The groups of fields that components have.
    pub fn groups(&self) -> impl Iterator<Item = &'static Member> {
        self.components.iter().flat_map(|component| component.members).filter(|member| member.is_group())
    }

    /// The group of fields with this type, such as `Environment3D.fog`.
    pub fn group(&self, ty: &str) -> Option<&'static Member> {
        let (component, name) = ty.rsplit_once('.')?;
        self.component(component)?.members.iter().find(|member| member.is_group() && member.name == name)
    }

    /// `name` if a script can write it as a type.
    pub fn type_name(&self, name: &str) -> Option<&'static str> {
        let components = self.components.iter().map(|c| c.name);
        components.chain(self.shapes.iter().map(|s| s.name)).find(|&t| t == name)
    }
}

/// Every type the engine has and every name it puts into scope, each of them once.
pub fn engine_types() -> &'static [&'static str] {
    static TYPES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| {
        let of = |schema: &'static EngineSchema| {
            let components = schema.components.iter().map(|c| c.name);
            let groups = schema.groups().map(|group| group.ty);
            components.chain(schema.shapes.iter().map(|s| s.name)).chain(schema.roots.iter().map(|r| r.name)).chain(groups)
        };
        let mut types = vec![];
        for ty in of(&D3).chain(of(&D2)) {
            if !types.contains(&ty) {
                types.push(ty);
            }
        }
        types
    })
}

/// Whether some type of the engine has a member of this name that can only be read. Few names are one.
pub fn may_be_read_only(name: &str) -> bool {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let fixed = |ty: &&'static str| members(ty).iter().filter(|member| member.is_shown()).map(|member| member.name);
        let mut names: Vec<_> = engine_types().iter().flat_map(|ty| fixed(&ty)).collect();
        names.sort_unstable();
        names.dedup();
        names
    });
    names.binary_search(&name).is_ok()
}

/// What the engine puts into a value of one of the [`engine_types`]. `me` is the entity of a 2D project, `Entity` the
/// one of a 3D project.
pub fn members(ty: &str) -> &'static [Member] {
    let root = |schema: &'static EngineSchema| schema.root(ty).map(|root| root.members);
    let found = if ty == "me" { root(&D2) } else { D3.shape(ty).or_else(|| D2.shape(ty)) };
    found.or_else(|| root(&D3)).or_else(|| root(&D2)).unwrap_or(&[])
}

/// The names a 2D project has. A script's own names win over them.
pub const NAMES_2D: &[&str] = &["debug", "physics2d", "cutscene"];

/// The names a 3D project has. A script's own names win over them.
pub const NAMES_3D: &[&str] = &["physics3d", "pipeline3d", "environment", "weather", "water3d", "cutscene"];

/// The host names a project's scripts are resolved with, for
/// [`resolve_with_effects`](crate::resolve_with_effects) and
/// [`resolve_packages_with_effects`](crate::packages::resolve_packages_with_effects). Everything that
/// checks, builds or runs a project asks here, so that all of them know the same names.
pub fn host_names(is_3d: bool) -> &'static [&'static str] {
    if is_3d { NAMES_3D } else { NAMES_2D }
}

/// Whether these are the names of a 3D host. Some names are in both worlds and say nothing about it.
pub(crate) fn is_for_3d(names: &[&str]) -> bool {
    NAMES_3D.iter().any(|name| names.contains(name) && !NAMES_2D.contains(name))
}

/// Whether the host of one of the two worlds gives scripts this name, see [`host_names`].
pub fn is_host_name(name: &str) -> bool {
    NAMES_2D.contains(&name) || NAMES_3D.contains(&name)
}

/// Whether a project is 3D: one of its scenes or prefabs is. Takes the text of every `.hor` file, or of its
/// scenes and prefabs alone.
pub fn is_3d<'a>(sources: impl IntoIterator<Item = &'a str>) -> bool {
    sources.into_iter().any(is_3d_document)
}

/// Whether this is the text of a `scene 3d` or a `prefab 3d`.
pub fn is_3d_document(source: &str) -> bool {
    // Few files are, and lexing all of them to find out would take a while.
    if !source.contains("3d") {
        return false;
    }
    let tokens = lex(source, ParseOptions::default()).tokens;
    let mut words = tokens.iter().filter(|t| !t.kind.is_trivia()).map(|t| t.span.text(source).unwrap_or(""));
    matches!(words.next(), Some("scene" | "prefab")) && words.next() == Some("3d")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn a_project_is_3d_if_one_document_is() {
        assert!(is_3d(["scene 3d"]));
        assert!(is_3d(["namespace A;", "// a prefab\nprefab 3d\nentity A {}"]));
        assert!(!is_3d([]));
        assert!(!is_3d(["scene 2d", "prefab 2d Player {}", "namespace A; // scene 3d", "let scene = \"3d\";"]));
        assert_eq!(host_names(false), ["debug", "physics2d", "cutscene"]);
    }

    /// What the check tells somebody who writes an old name has to be there, and the old name must be gone.
    #[test]
    fn an_old_name_leads_to_one_that_is_there() {
        let mut all = vec![("Entity", entity_keys(false).concat()), ("Entity", entity_keys(true).concat())];
        for schema in [&D2, &D3] {
            all.extend(schema.components.iter().map(|one| (one.name, one.members.to_vec())));
            all.extend(schema.groups().map(|one| (one.ty, one.members.to_vec())));
            all.extend(schema.roots.iter().map(|one| (one.name, one.members.to_vec())));
            all.extend(schema.shapes.iter().map(|one| (one.name, one.members.to_vec())));
        }
        for &(of, old, new) in RENAMED {
            let own = || all.iter().filter(|(name, _)| of.is_empty() || *name == of);
            assert!(own().any(|(_, members)| members.iter().any(|one| one.name == new)), "{of} has no {new}");
            for (name, members) in own().filter(|(_, members)| members.iter().any(|one| one.name == new)) {
                assert!(!members.iter().any(|one| one.name == old), "{name} has {old} and {new}");
            }
        }
        for &(function, old, new) in RENAMED_ARGUMENTS {
            let mut calls = all.iter().flat_map(|(_, members)| members).filter(|one| one.name == function && one.params.len() > 1);
            assert!(calls.any(|one| one.params.iter().any(|param| param.name == new)), "{function} takes no {new}");
            assert!(!calls.any(|one| one.params.iter().any(|param| param.name == old)), "{function} takes {old}");
        }
    }

    #[test]
    fn every_group_can_be_found_by_its_type() {
        for schema in [&D2, &D3] {
            for group in schema.groups() {
                assert!(
                    schema.group(group.ty).is_some_and(|found| std::ptr::eq(found, group)),
                    "A group could not be found by its type '{}'",
                    group.ty,
                );
            }
        }
    }

    #[test]
    fn no_name_stands_in_the_table_twice() {
        for schema in [&D2, &D3] {
            let unique = |names: Vec<&str>| {
                let count = names.len();
                assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), count, "{names:?}");
            };
            unique(schema.roots.iter().map(|r| r.name).collect());
            unique(schema.components.iter().map(|c| c.name).chain(schema.shapes.iter().map(|s| s.name)).collect());
            let members = (schema.components.iter().map(|c| c.members))
                .chain(schema.groups().map(|group| group.members))
                .chain(schema.roots.iter().map(|r| r.members))
                .chain(schema.shapes.iter().map(|s| s.members));
            for members in members {
                unique(members.iter().map(|m| m.name).collect());
                for member in members {
                    assert!(member.values.is_empty() || member.ty.trim_end_matches('?') == "choice", "{member:?}");
                    assert!(member.ty.trim_end_matches('?') != "choice" || !member.values.is_empty(), "{member:?}");
                    if !member.values.is_empty() && !member.default.is_empty() {
                        let is_open = member.default == "null" && member.ty == "choice?";
                        assert!(is_open || member.values.contains(&member.default), "{member:?}");
                    }
                    // Left out it is worked out, and only `null` says that, or it has a value that is allowed.
                    let is_fine = match member.default {
                        "null" => member.ty.ends_with('?'),
                        "[]" => member.ty.starts_with("list<"),
                        number => number.parse::<f64>().is_ok_and(|number| number > 0.0),
                    };
                    assert!(!member.above_zero || is_fine, "{member:?}");
                    if let ("int", Ok(default)) = (member.ty, member.default.parse::<i64>()) {
                        assert!((member.whole.0..=member.whole.1).contains(&default), "{member:?}");
                    }
                    if let Some(range) = member.range() {
                        assert!(member.default.parse().is_ok_and(|default: f64| range.contains(&default)), "{member:?}");
                    }
                    let is_list = member.ty.starts_with("list<");
                    assert!(is_list || member.least == 0 && member.belongs_to.is_empty(), "{member:?}");
                    assert!(!is_list || member.default.is_empty() || member.default_length() >= member.least, "{member:?}");
                    if !member.belongs_to.is_empty() {
                        let other = members.iter().find(|other| other.name == member.belongs_to).unwrap();
                        assert!(other.ty.starts_with("list<") && other.default_length() >= member.default_length(), "{member:?}");
                    }
                    // Only the last parameters can be left out.
                    assert!(member.params.is_sorted_by_key(|p| p.optional), "{member:?}");
                }
            }
        }
        let points = D3.component("Path3D").unwrap().members.iter().find(|member| member.name == "points").unwrap();
        assert_eq!(points.default_length(), 2);
        for name in NAMES_3D {
            assert!(D3.root(name).is_some() && D2.root(name).is_some() == NAMES_2D.contains(name), "{name}");
        }
        assert!(is_for_3d(NAMES_3D) && !is_for_3d(NAMES_2D) && !is_for_3d(&[]));
    }
}
