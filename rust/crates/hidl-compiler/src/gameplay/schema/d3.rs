//! The 3D world. Components and fields are those of Horizon's component registry.
use super::*;

const ENTITY: &[Member] = &[
    value("position", "vec3", "Where it is, relative to its parent. Short for `transform.position`."),
    value("world_position", "vec3", "Where it is in the world."),
    value("rotation", "vec3", "Three numbers: pitch, yaw and roll in degrees. Short for `transform.rotation`. To turn it by an angle, use `transform.orientation`."),
    value("scale", "vec3", "Short for `transform.scale`."),
    value("transform", "Transform3D", "Its pose, relative to its parent."),
    value("pose", "Pose3D", "The pose under the names that 2D scripts use."),
    value("enabled", "bool", "Whether it and everything below it takes part in the game."),
    read_only("name", "text", ""),
    read_only("tags", "tags", "Its tags. `player in other.tags` asks for one."),
    read_only("id", "int", ""),
];

/// What something can be made of, as `SurfaceType` of `horizon-nature` has it. `auto` is a value of a field only: a script is
/// told what was found out.
const KINDS: &[&str] = &[
    "auto", "stone", "brick", "gravel", "sand", "earth", "mud", "grass", "wood", "metal", "glass", "clay", "cloth", "ice", "snow",
    "flesh", "plastic",
];

/// What a script is told. `null` stands for what nobody knows.
const KNOWN_KINDS: &[&str] = match KINDS {
    [_, known @ ..] => known,
    [] => &[],
};

const SURFACE: Member = Member {
    ty: "choice?",
    writable: false,
    ..choice("surface", KNOWN_KINDS, "", "What it is made of there, such as `metal`. `null` if nothing tells.")
};

/// The same for the sound of a step. Nothing is found out there.
const GROUNDS: &[&str] = &[
    "any", "stone", "brick", "gravel", "sand", "earth", "mud", "grass", "wood", "metal", "glass", "clay", "cloth", "ice", "snow",
    "flesh", "plastic",
];

const fn surface(doc: &'static str) -> Member {
    choice("surface", KINDS, "auto", doc)
}

/// Every component has it, whatever else it is.
const ENABLED: Member = field("enabled", "bool", "true", "Whether it takes part in the game.");

const TRANSFORM: &[Member] = &[
    value("position", "vec3", "Where it is, relative to its parent."),
    value("rotation", "vec3", "Three numbers: pitch, yaw and roll in degrees. To turn it by an angle, use `orientation`."),
    value("orientation", "quat", "The same rotation as a quaternion, which angles go into, as in `quat.axis_angle(vec3(0, 1, 0), 90deg)`."),
    value("scale", "vec3", ""),
    read_only("forward", "vec3", "Its -Z, of length 1."),
    read_only("right", "vec3", "Its X, of length 1."),
    read_only("up", "vec3", "Its Y, of length 1."),
    read_only("matrix", "mat4", "Position, rotation and scale in one."),
];

const HIT: &[Member] = &[
    read_only("point", "vec3", "Where it was hit, in the world."),
    read_only("normal", "vec3", "Away from the surface, of length 1."),
    read_only("distance", "float", "Metres from the start."),
    read_only("entity", "Entity", "What was hit."),
    SURFACE,
];

const CONTACT: &[Member] = &[
    read_only("entity", "Entity", "The other one. `null` if they let go because it left the game."),
    read_only("began", "bool", "Whether they touch from now on. Off when they let go."),
    read_only("sensor", "bool", "Whether one of the two only notices the other."),
    read_only("point", "vec3", "Where they touch, in the world."),
    read_only("normal", "vec3", "Away from the other one, of length 1."),
    Member { doc: "What the other one is made of there, such as `metal`. `null` if nothing tells.", ..SURFACE },
];

const UNDER: &[Member] = &[
    read_only("name", "text", "The name of the `TerrainLayer3D` that there is most of. Empty where the base has none."),
    {
        let mut paint = choice("paint", &["base", "red", "green", "blue"], "", "The `paint` of that layer.");
        paint.writable = false;
        paint
    },
    read_only("weight", "float", "How much of it there is, up to 1."),
    Member { doc: "What that layer is made of, such as `gravel`. `null` if nothing tells.", ..SURFACE },
];

/// The weather as it is now.
const WEATHER: &[Member] = &[
    value("wind", "float", "How strong the wind is now, from 0 for none to 1 for a gale. Set, it is there at once, as all that can be set here."),
    value("wind_direction", "angle", "Where the wind blows to now, around the y axis."),
    value("gusts", "float", "How much the wind comes and goes, from 0 for a steady one to 1."),
    value("rain", "float", "How much it rains now, from 0 to 1."),
    value("snow", "float", "How much it snows now, from 0 to 1."),
    value("clouds", "float", "How much of the sky clouds cover now, from 0 to 1."),
    value("temperature", "float", "Degrees Celsius."),
    value("fog", "float", "How thick the mist over the whole land is now, from 0 for none to 1."),
    value("thunder", "float", "How much lightning comes by itself now, from 0 for none to 1."),
    value("dry_time", "float", "Seconds after which soaked ground is dry again."),
    read_only("wetness", "float", "How wet the ground under the open sky is, from 0 for dry to 1 for soaked."),
    read_only("puddles", "float", "How full the puddles are, from 0 to 1. They fill and dry more slowly than the ground gets wet and dry."),
    read_only("snow_depth", "float", "Metres of snow that lie on the ground."),
    method(
        "change",
        &[
            optional("wind", "float"),
            optional("wind_direction", "angle"),
            optional("gusts", "float"),
            optional("rain", "float"),
            optional("snow", "float"),
            optional("clouds", "float"),
            optional("temperature", "float"),
            optional("fog", "float"),
            optional("thunder", "float"),
            optional("time", "duration"),
        ],
        "Task<bool>",
        "Goes over into another weather, as in `weather.change(rain: 0.8, clouds: 1, time: 20s)`. What isn't named stays as it \
         is. It begins at once, and without `time` it is there at once. `await` waits for it and gives `true` when the \
         weather got there, or `false` when something else changed one of its values.",
    ),
    method(
        "lightning",
        &[optional("at", "vec3")],
        "void",
        "Lightning strikes at this place, or somewhere around the camera without one. A place as high as the clouds, about 1000 metres \
         up, has it stay in them and light them from inside. Its thunder comes later, by a second for each 343 metres. A player who wants soft flashes sees it swell and fade instead, see `pipeline3d.soft_flashes`.",
    ),
    method(
        "wind_at",
        &[param("place", "vec3")],
        "vec3",
        "The wind at a place in the world, in metres a second, with the gust that is there. It knows no walls: in a house it \
         is the same.",
    ),
    method(
        "reaches",
        &[param("place", "vec3")],
        "bool",
        "Whether the open sky is right above a place, so that rain and snow reach it. What moves doesn't count as a roof. It \
         costs a ray.",
    ),
];

const PATH_POINTS: Member = {
    let doc = "The places it goes through, seen from the entity, from its start to its end. A smooth curve connects them.";
    let mut points = field("points", "list<vec3>", "[(-10, 0, 0), (10, 0, 0)]", doc);
    points.least = 2;
    points
};

const PATH_WIDTHS: Member = {
    let doc = "Metres from side to side at each of the `points`, as in `[4, 2.5]`. `width` counts where nothing stands.";
    let mut widths = positive("widths", "list<float>", "[]", doc);
    widths.belongs_to = "points";
    widths
};

const WATER: &[Member] = &[
    method(
        "at",
        &[param("place", "vec3")],
        "WaterAt?",
        "The water at a place in the world, or `null` if none is there. A place above a lake isn't in it.",
    ),
    method(
        "surface_height",
        &[param("place", "vec3")],
        "float?",
        "How high the surface stands above or below a place, waves included, as the `y` of the world. Of the water the place is \
         in, or else of the next one below. `null` if there is none.",
    ),
];

const WATER_AT: &[Member] = &[
    read_only("depth", "float", "Metres from the place up to the surface."),
    read_only("entity", "Entity", "The one with the `Water3D` or the `River3D`."),
];

const WATER_TOUCH: &[Member] = &[
    read_only("entity", "Entity", "The one with the `Water3D` or the `River3D`. `null` if they are apart because it left the game."),
    read_only("began", "bool", "Whether it got into the water. Off when it is out again."),
    read_only("point", "vec3", "Where, in the world."),
    read_only("speed", "float", "Metres a second at which it met the surface, up or down, before the water slowed it."),
];

const IMPACT: &[Member] = &[
    read_only("entity", "Entity", "Who hit it. `null` for an explosion and for `shatter`."),
    read_only("point", "vec3", "Where, in the world."),
    read_only("impulse", "float", "How hard, in newton seconds. 0 for what falls later because nothing holds it any more."),
    read_only("chunks", "int", "How many chunks came loose."),
];

const PHYSICS: &[Member] = &[
    method(
        "raycast",
        &[
            param("from", "vec3"),
            param("direction", "vec3"),
            param("distance", "float"),
            optional("layer", "layers"),
        ],
        "Hit3D?",
        "The first thing a ray hits. The answer is the world as the last physics step left it.",
    ),
    method(
        "sweep_capsule",
        &[
            param("from", "vec3"),
            param("direction", "vec3"),
            param("distance", "float"),
            param("radius", "float"),
            param("height", "float"),
            optional("layer", "layers"),
        ],
        "Hit3D?",
        "The first thing an upright capsule hits on its way.",
    ),
    method(
        "sweep_sphere",
        &[
            param("from", "vec3"),
            param("direction", "vec3"),
            param("distance", "float"),
            param("radius", "float"),
            optional("layer", "layers"),
        ],
        "Hit3D?",
        "The first thing a sphere hits on its way.",
    ),
    method(
        "overlap",
        &[param("at", "vec3"), param("radius", "float"), optional("layer", "layers")],
        "list<Entity>",
        "Everything a sphere touches.",
    ),
    method(
        "explode",
        &[param("at", "vec3"), param("radius", "float"), param("impulse", "float")],
        "void",
        "An explosion. It pushes every body within the radius and breaks what has a `Breakable3D`. `impulse` is what a square metre right beside it gets, in newton seconds, and it gets less with the distance. So a wall gets more than a can.",
    ),
];

const GI: &[&str] = &["auto", "off", "sky", "probes"];
const QUALITIES: &[&str] = &["auto", "performance", "balanced", "quality", "cinematic"];
const FALLS: &[&str] = &["up", "falling", "lying", "rising"];
const MOVES: &[&str] = &["standing", "moving", "stuck"];
/// The parts of the day, one after the other.
const DAY_PHASES: &[&str] = &["night", "dawn", "day", "dusk"];
const STEPS: &[&str] = &["standing", "moving", "stumbling", "down"];
const SWITCH: &[&str] = &["auto", "on", "off"];

const PIPELINE: &[Member] = &[
    value("soft_flashes", "bool", "Whether lightning swells and fades softly instead of flashing. Quick flashes can harm people with epilepsy, so let the player choose it."),
    Member {
        default: "",
        ..choice(
            "debug_view",
            &["lit", "clusters", "culling", "triangles", "lod", "overdraw", "normals", "roughness_metallic", "lighting"],
            "",
            "What is rendered.",
        )
    },
    method(
        "set_preset",
        &[one_of("name", &["performance", "balanced", "quality", "cinematic"])],
        "bool",
        "",
    ),
];

const SKY: &[Member] = &[
    choice("mode", &["atmosphere", "color", "none"], "atmosphere", "`atmosphere` goes by the sun, and `color` is the same everywhere."),
    field("color", "color", "(0.4, 0.6, 0.9, 1)", "The color of a sky with the `mode: color`."),
    field("intensity", "float", "1", "How bright the sky is."),
    field("sun_color", "color", "0xffffff", "The color of the sun that a `time_of_day` moves. The air makes it red by itself when it is low."),
    field("sun_intensity", "float", "90000", "How bright that sun is, in lux. At noon it has 90000, and an overcast day a few thousand."),
];

const BOUNCED: &[Member] = &[
    choice("mode", GI, "auto", "How light that bounced is worked out. `auto` leaves it to `quality`."),
    field("intensity", "float", "1", "How strong bounced light is."),
    field("ambient_color", "color", "0x000000", "The color of light from everywhere, for a scene without bounced light."),
    field("ambient_intensity", "float", "10000", "How strong that light is, in lux. The sun has 90000."),
];

const FOG: &[Member] = &[
    field("density", "float", "0", "How thick it is. 0 is no fog, 0.02 a haze over the land, and 0.2 hides what is 20 metres away."),
    field("height", "float", "0", "Up to here the fog is as thick as `density` says."),
    field("falloff", "float", "0.1", "How fast the fog gets thinner above `height`."),
    balance("anisotropy", "0.3", "Where fog sends the light that falls into it, from -1, back towards the light, to 1, straight on."),
    field("color", "color", "0xffffff", "The color of the fog."),
];

const WIND: &[Member] = &[
    share("strength", 100, "0", "How strong the wind is, from 0 for none to 1 for a gale of 17 metres a second."),
    field("direction", "angle", "0deg", "Where the wind blows to, around the y axis. `0deg` is along x, `90deg` along z."),
    share("gusts", 100, "1", "How much the wind comes and goes, from 0 for a steady one to 1."),
];

const SKY_WEATHER: &[Member] = &[
    share("clouds", 100, "0", "How much of the sky clouds cover, from 0 to 1. Under them it is darker, and everything dries more slowly. Rain doesn't bring any by itself."),
    share("rain", 100, "0", "How much it rains, from 0 for not at all to 1 for a cloudburst. What lies under the open sky gets wet."),
    share("snow", 100, "0", "How much it snows, from 0 for not at all to 1."),
    share("thunder", 100, "0", "How much lightning comes by itself, from 0 for none to 1, where it strikes about every 5 seconds somewhere around the camera."),
    field("temperature", "float", "15", "Degrees Celsius. Warm air dries faster, and snow melts above 0."),
    field("dry_time", "float", "180", "Seconds after which soaked ground is dry again, at 20 degrees in the sun and without wind."),
    share("volume", 100, "1", "How loud wind, rain and thunder are heard, from 0 for not at all to 1."),
];

const EXPOSURE: &[Member] = &[
    choice("mode", &["auto", "manual"], "auto", "`auto` goes by how bright the view is, as eyes do, and `manual` by `ev100`."),
    field("ev100", "float", "15", "Of a `manual` exposure, as a camera has it at ISO 100: 15 for full sun, 5 to 8 for a lit room."),
    field("bias", "float", "0", "Makes the view brighter above 0 and darker below. 1 is twice as bright."),
    field("speed_up", "float", "3", "How fast an `auto` exposure follows when it gets brighter. With 3 it is most of the way there in a second."),
    field("speed_down", "float", "1", "How fast it follows when it gets darker. Eyes take longer for that."),
    share("histogram_clip", 45, "0.05", "The share of the darkest and of the brightest pixels that doesn't count for an `auto` exposure, from 0 to 0.45."),
];

const BLOOM: &[Member] = &[
    field("intensity", "float", "0.3", "How strong the glow around bright things is. 0 is none."),
    field("threshold", "float", "1", "How bright something has to be to glow."),
];

const GRADING: &[Member] = &[
    choice("tonemap", &["none", "aces", "agx", "reinhard"], "aces", "How bright light is brought into what a screen can show. `reinhard` only softens the brightest, for a look that is graded by hand."),
    field("white_temperature", "float", "6500", "The color of light that looks white, in kelvin."),
    balance("white_tint", "0", "How much greener that light is, from -1 to 1."),
    field("lift", "vec3", "(0, 0, 0)", "What black becomes in red, green and blue. White stays as it is."),
    field("gamma", "vec3", "(1, 1, 1)", "Above 1, what lies between black and white gets brighter, in red, green and blue."),
    field("gain", "vec3", "(1, 1, 1)", "Times the light in red, green and blue, before `tonemap`."),
    field("saturation", "float", "1", "0 is grey, and 1 leaves colors as they are."),
    field("contrast", "float", "1", "How much further apart dark and bright get. 1 leaves them."),
    field("lut", "asset", "\"\"", "A `.cube` file with a table for the finished colors, from any program for grading."),
    share("lut_intensity", 100, "1", "How much of that table counts, from 0 to 1."),
    share("storm_response", 100, "0.5", "How much clouds and rain make the colors duller and cooler, from 0 for not at all to 1."),
];

/// Of the component `Environment3D` and of the root `environment`, which is the one of the scene.
const ENVIRONMENT: &[Member] = &[
    ENABLED,
    field("time_of_day", "float?", "null", "Hours from 0 to 24, which say where sun, moon and stars are and how bright they are. Left out, the `DirectionalLight3D` of the scene is the sun."),
    field("day_length", "float", "0", "Seconds that a whole day takes. With 0 it stays the `time_of_day` that it is."),
    Member { ty: "choice?", ..read_only_choice("day_phase", DAY_PHASES, "What part of the day it is, or `null` without a `time_of_day`. `on_day_phase` is told of each new one.") },
    method(
        "blend_to",
        &[param("preset", "asset"), optional("time", "duration")],
        "Task<bool>",
        "Goes over to a preset of the project, as in `environment.blend_to(environments.storm, time: 20s)`, which is the file \
         `storm.environment.hor`. What the preset doesn't name stays as it is. Without `time` it is there at once. `await` waits for \
         it and gives `true` when all of it is there. Whoever sets one of its values on the way keeps that value.",
    ),
    group("sky", "Environment3D.sky", SKY, "What is behind everything, and the light that comes from there."),
    group("gi", "Environment3D.gi", BOUNCED, "Global illumination: light that bounced off something, or comes from everywhere."),
    group("fog", "Environment3D.fog", FOG, "Fog over the whole scene, which light shines through."),
    group("wind", "Environment3D.wind", WIND, "The wind. Plants, smoke, light bodies, water and rain go by it."),
    group("weather", "Environment3D.weather", SKY_WEATHER, "Clouds, rain, snow and thunder. They make the ground wet and fall as drops on the camera."),
    group("exposure", "Environment3D.exposure", EXPOSURE, "How bright the camera shows what it sees."),
    group("bloom", "Environment3D.bloom", BLOOM, "The glow around bright things."),
    group("grading", "Environment3D.grading", GRADING, "The look of the finished colors."),
    choice(
        "quality",
        QUALITIES,
        "auto",
        "How much of the GPU the scene may use. `auto` takes what suits the GPU. The other fields go before it, and `pipeline3d.set_preset` before all of them.",
    ),
    choice("shadows", QUALITIES, "auto", "Shadows as this quality has them. `auto` for that of the scene."),
    choice("textures", QUALITIES, "auto", "How sharp textures are, in the same way."),
    choice("foliage", QUALITIES, "auto", "How many plants there are, in the same way: blades of grass and what is painted among them. Those of a lower quality stand at the same places in a higher one."),
    field("foliage_amount", "float", "1", "More or fewer plants than the quality has. `0.5` is half of them, and `0` leaves only the kinds with `scales_with_quality: false`."),
    choice("ambient_occlusion", SWITCH, "auto", "Whether corners and gaps are darker. `auto` leaves it to `quality`."),
    choice("reflections", SWITCH, "auto", "Whether smooth surfaces mirror what the screen shows. Without it only probes and the sky. `auto` leaves it to `quality`."),
    field("antialiasing", "bool", "true", "Whether edges are smoothed."),
    worked_out("lod_error", "float?", "How far, in pixels, the drawn meshes may be from the finest ones. Left out, `quality` decides."),
    Member { whole: (0, MOST), ..worked_out("triangle_budget", "int?", "The triangles to draw at most. Left out, `quality` decides.") },
    worked_out("lod_distance", "float?", "Metres from which on meshes get coarser with the distance. Left out, `quality` decides."),
];

const SHADOWS: &str = "Whether it casts shadows.";
const CANDELA: &str = "Candela.";

pub static D3: EngineSchema = EngineSchema {
    components: &[
        Component {
            name: "Mesh3D",
            doc: "A mesh from a `.glb`, `.gltf` or `.obj`.",
            members: &[
                ENABLED,
                field("asset", "asset", "\"\"", "The file of the mesh."),
                field("cast_shadows", "bool", "true", SHADOWS),
                field("visible", "bool", "true", "Whether it is drawn."),
                field("lod_bias", "float", "0", "In powers of two: 1 allows twice the error, -1 half of it."),
                field("tint", "color", "0xffffff", "Multiplied into the color of its materials."),
                choice(
                    "wind",
                    &["none", "grass", "bush", "tree"],
                    "none",
                    "How it moves in the `wind` of the `Environment3D`: like blades from the ground up, like a bush, or like a tree with a stiff trunk. Its y axis has to point up. Nothing moves while the wind has a `strength` of 0.",
                ),
                field("sway", "float", "1", "How far `wind` moves it, from 0 for not at all to 4. 1 is usual, 2 twice as far."),
            ],
        },
        Component {
            name: "Animator3D",
            doc: "Plays the animations of the model in the mesh beside it.",
            members: &[
                ENABLED,
                field(
                    "clip",
                    "text",
                    "\"\"",
                    "The animation, by its name in the file of the model. One that isn't there leaves the model at \
                     rest. Setting it changes the animation at once.",
                ),
                field("speed", "float", "1", "1 is as it was made, 2 is twice as fast, below 0 goes backwards."),
                field(
                    "loop",
                    "bool",
                    "true",
                    "Begins again at its end. Off, it keeps the last pose and `on_finished` is called.",
                ),
                field("playing", "bool", "true", "Off, it holds the pose it has."),
                value("time", "float", "Seconds since the animation began. Setting it jumps there, and `0` begins again."),
                method(
                    "play",
                    &[param("clip", "text"), optional("fade", "duration"), optional("sync", "bool")],
                    "void",
                    "Changes to an animation. The one it has already goes on, so a script may say this in each tick. \
                     Another one takes over within `fade`, or at once without it. With `sync` it goes on where the one before is in its round, as from a \
                     walk to a run.",
                ),
                method("stop", &[], "void", "Holds the pose it has. `playing = true` goes on from there."),
                method(
                    "animation_event",
                    &[param("name", "text")],
                    "Task<bool>",
                    "Waits until an animation comes past an event of this name, as in `await guard.animator.animation_event(\"arm_up\")`. \
                     An event is a moment of a clip that has a name in the list beside the model, `figure.clips.hor` for `figure.glb`. \
                     `await` gives `false` if none can come any more, because another animation has taken over or the entity is gone.",
                ),
                field("blend", "text", "\"\"", "A second animation that is mixed into the first and keeps step with it, such as a run into a walk. Both should begin with the same foot. `play` empties it."),
                share("blend_weight", 100, "0", "How much of `blend` there is, from 0 to 1."),
                field("root_motion", "bool", "false", "For an animation that walks away from where it began: keeps the model at its entity, and `root_motion_delta` says how far it went."),
                read_only("root_motion_delta", "vec3", "Metres that the animation went over the ground in the last tick, seen from its entity. Only with `root_motion`."),
                method(
                    "play_layer",
                    &[param("bone", "text"), param("clip", "text"), optional("fade", "duration"), optional("loop", "bool")],
                    "void",
                    "Plays an animation on one bone and everything that hangs on it, over what the rest does, such as a wave while walking. One that doesn't `loop` ends by itself, and `on_finished` is called.",
                ),
                method("stop_layer", &[param("bone", "text"), optional("fade", "duration")], "void", "Ends within `fade` what `play_layer` began."),
                method("rotate_bone", &[param("bone", "text"), param("by", "quat")], "void", "Turns a bone beside what the animation does, about the axes of the model: X to its right, Y up. It stays so until another `rotate_bone` or `release_bone`."),
                method(
                    "look_at",
                    &[param("bone", "text"), param("place", "vec3"), optional("weight", "float")],
                    "void",
                    "Turns a bone, such as a head, to a place in the world, as far as a neck goes. `weight` is how much, up to 1. Call it again when the place moves.",
                ),
                method(
                    "ik_to",
                    &[param("bone", "text"), param("place", "vec3"), optional("ik_weight", "float")],
                    "void",
                    "Holds a bone, such as a hand, at a place in the world. The two bones above it bend for that. Call it again when the place moves.",
                ),
                method("release_bone", &[param("bone", "text")], "void", "Ends `rotate_bone`, `look_at` and `ik_to` of a bone, within a moment."),
            ],
        },
        Component {
            name: "FootPlacement3D",
            doc: "Puts the feet of the animated model beside it on the ground that is there: each on its own step of a stair, and flat on a slope. It also takes the jerk out of the steps of a `CharacterBody3D` above it.",
            members: &[
                ENABLED,
                field("left", "text", "\"\"", "The bone of the left ankle, by its name in the file of the model. Without one it is looked for by the usual names, such as `LeftFoot` or `foot_l`."),
                field("right", "text", "\"\"", "The bone of the right ankle."),
                field("max_offset", "float", "0.4", "Metres above and below its own height in which it looks for the ground."),
                field("speed", "float", "15", "How fast a foot finds its height. Half of it takes twice as long."),
                share("slope_weight", 100, "1", "How much a foot is laid on a slope, from 0 to 1."),
                field("layer", "layers", "all", "The layers of the colliders it stands on."),
            ],
        },
        Component {
            name: "Ragdoll3D",
            doc: "Lets the model beside it go limp and fall, with the bones it has. It goes on from the pose and the speed of the `Animator3D`. A `CharacterBody3D` on it or above it goes along on the ground.",
            members: &[
                ENABLED,
                field("active", "bool", "false", "Whether it falls or lies. Off, the animation takes over again from the way it lies."),
                field("fade", "float", "0.4", "Seconds in which the animation takes over."),
                field("up_from_back", "text", "\"\"", "The clip with which it gets up after it lay on its back. In its first frame the figure lies on its back, and it is planted where the figure lies. Without one the animation takes over at once."),
                field("up_from_front", "text", "\"\"", "The same for one that lay on its belly."),
                field("mass", "float", "70", "Kilograms of all of it."),
                share("motor_strength", 100, "0", "How hard it tries to keep the pose of its animation while it falls, from 0 for limp to 1 for stiff."),
                share("settle_strength", 100, "0.25", "How hard it holds the pose it had when it went limp, from 0 to 1. Its muscles give way within `settle_time` seconds, so that it goes down at its knees and hips instead of dropping like a sack."),
                field("settle_time", "float", "0.5", "Seconds in which its muscles give way."),
                share("brace_strength", 100, "0.2", "How hard it reaches for the ground with its arms while it falls, from 0 for not at all to 1."),
                field("buckle_strength", "float", "0.2", "How hard its knees and hips bend when it goes limp while it stands. With 0 somebody who is pushed over falls stiffly like a board, and with 1 their legs fold up so fast that the feet leave the ground."),
                field("damping", "float", "8", "How quickly its joints stop turning. With less of it the arms and legs fly about."),
                field("max_angular_velocity", "float", "10", "How fast a limb turns at most when it goes limp, in radians a second. The clip may have moved it faster."),
                field("friction", "float", "0.6", "How much it holds on to what it lies on. 0 slides like on ice."),
                field("layer", "layers", "[1]", "The layers its parts are on while it is limp."),
                field("mask", "layers", "all", "The layers its parts touch."),
                read_only_choice("state", FALLS, "What it does. `up` moves by its animation. `falling` is limp, and `lying` once it has been still for a moment. `rising` gets up with one of its two clips, and the character goes along with that clip and takes no steps of its own."),
                read_only("face_up", "bool", "Whether it is limp with its front to the sky, for the animation with which it gets up."),
                method(
                    "apply_impulse",
                    &[param("impulse", "vec3"), optional("at", "vec3")],
                    "void",
                    "Gives it an impulse, at a point in the world such as where a shot hit, or in its middle. All of it goes along, and the parts near that point most. It counts only while it is limp.",
                ),
            ],
        },
        Component {
            name: "Locomotion3D",
            doc: "Walks a figure: it picks the clips that go with how fast its `CharacterBody3D` really moves and where, turns the model, keeps it on its feet when something pushes it, and carries out orders such as `walk_to`. It stands beside the `CharacterBody3D`, with the model on the same entity or below it. A script that sets the `velocity` of the body needs nothing else.",
            members: &[
                ENABLED,
                field("idle_clip", "text", "\"\"", "The clip for standing. Empty takes one with a usual name, such as `Idle` or `Idle_Loop`, as for all of these. How fast and which way a clip goes is seen from its feet."),
                field("walk_clip", "text", "\"\"", "The clip for walking ahead."),
                field("run_clip", "text", "\"\"", "The clip for running."),
                field("sprint_clip", "text", "\"\"", "The clip for running as fast as it can."),
                field("walk_back_clip", "text", "\"\"", "The clip for walking backwards. Without one the clip for walking ahead is played backwards."),
                field("step_left_clip", "text", "\"\"", "The clip for walking to the left while looking ahead. Without one the legs turn into the way and the trunk stays."),
                field("step_right_clip", "text", "\"\"", "The clip for walking to the right while looking ahead."),
                field("crouch_clip", "text", "\"\"", "The clip for standing crouched."),
                field("crouch_walk_clip", "text", "\"\"", "The clip for walking crouched."),
                field("jump_clip", "text", "\"\"", "The clip for going up in the air."),
                field("fall_clip", "text", "\"\"", "The clip for coming down again."),
                positive("walk_speed", "float", "1.5", "Metres a second at which `walk_to` goes."),
                positive("run_speed", "float", "4.5", "Metres a second at which `run_to` goes."),
                positive("acceleration", "float", "10", "How quickly it gets faster and slower on such a way, in metres a second for each second."),
                field("turn_speed", "angle", "540deg", "How far it turns in a second at most to where it goes or looks. With `0deg` a script turns it."),
                share("balance", 100, "0.5", "How sure-footed it is when something pushes it, from 0 for somebody who falls as soon as a step is needed, to 1."),
                field("can_trip", "bool", "false", "Whether it trips over loose things in its way. It sees the edge of a kerb and steps over it, unless it sprints, or runs and has just turned or looks elsewhere. Never on stairs and slopes."),
                field("crouching", "bool", "false", "Whether it stands and walks crouched."),
                read_only_choice("state", STEPS, "What it does. `standing` may turn on the spot. `moving` is on its way or in the air, whether an order, a script or a push does that. `stumbling` takes steps against falling over, or runs on bent over after it has tripped. `down` lies or gets up, and the `state` of its `Ragdoll3D` says which. Whether an order still goes on is told by `running` of its task."),
                method(
                    "walk_to",
                    &[param("place", "place"), optional("facing", "place"), optional("within", "float")],
                    "Task<bool>",
                    "Goes straight to a place in the world or to an entity, also to one that moves, until it is at most `within` metres away. Without that it is 0.1, or 1 from somebody with a `CharacterBody3D`. It looks at `facing` on its way, or where it goes, also when that entity has left the game. `await` gives `true` once it is there, or `false` if something is in the way for a second, it falls, the entity that it goes to leaves the game, or another order takes over.",
                ),
                method(
                    "run_to",
                    &[param("place", "place"), optional("facing", "place"), optional("within", "float")],
                    "Task<bool>",
                    "The same at `run_speed`.",
                ),
                method(
                    "turn_to",
                    &[param("place", "place"), optional("time", "duration")],
                    "Task<bool>",
                    "Turns on the spot to a place in the world or to an entity, with steps. `time` says how long it takes.",
                ),
                method(
                    "play",
                    &[param("clip", "text"), optional("fade", "duration")],
                    "Task<bool>",
                    "Plays a clip of the model once, and changes to it within `fade`. `await` waits for its end.",
                ),
                method(
                    "animation_event",
                    &[param("name", "text")],
                    "Task<bool>",
                    "Waits until the model it walks with comes past an event of this name, as in `await guard.animation_event(\"arm_up\")` after `guard.play(\"Shout\")`. \
                     It is the `animation_event` of the `Animator3D` there, which also says when it gives `false`.",
                ),
                method(
                    "stumble",
                    &[param("toward", "place"), optional("strength", "float")],
                    "Task<bool>",
                    "Loses its balance toward a place and catches itself with a few steps. Only the direction to the place counts. With a `strength` of 1 it only just does, and with 0 it hardly has to step. 0.5 without it.",
                ),
                method(
                    "trip",
                    &[optional("toward", "place")],
                    "Task<bool>",
                    "Catches a foot on nothing. Somebody who walks catches themselves with a few steps, one who runs goes on bent over, and one who stands does it toward a place, or ahead.",
                ),
                method("fall", &[], "Task<bool>", "Falls over, if its model has a `Ragdoll3D`. `await` waits until it lies there."),
                method("get_up", &[], "Task<bool>", "Gets up again. `await` waits until it stands."),
                method("stop", &[], "void", "Ends the order it has, and stands."),
                method("face", &[optional("place", "place")], "void", "Keeps the body turned to a place or an entity from now on, also while it goes somewhere else. Without one it looks where it goes again."),
                method("look_at", &[optional("place", "place")], "void", "The same with the head alone, as far as a neck can. At an entity that has a head it looks into the face."),
                method("apply_impulse", &[param("impulse", "vec3"), optional("at", "vec3")], "void", "Pushes it, in newton seconds, at a place in the world or at its chest. The limbs there give way, and it sways, takes a few steps, or falls if its model has a `Ragdoll3D`. How much it bears goes by `balance` and the `mass` of the `Ragdoll3D`."),
            ],
        },
        Component {
            name: "BoneAttachment3D",
            doc: "Lets its entity follow a bone of the model on an entity above it, as a hat follows the head.",
            members: &[
                ENABLED,
                field(
                    "bone",
                    "text",
                    "\"\"",
                    "The bone, by its name in the file of the model. Without one of that name the entity stays where it \
                     is.",
                ),
            ],
        },
        Component {
            name: "PrototypeBlock3D",
            doc: "A block of the prototype kit. A shape ignores the fields it has no use for.",
            members: &[
                ENABLED,
                choice(
                    "shape",
                    &[
                        "box",
                        "sphere",
                        "cylinder",
                        "capsule",
                        "wedge",
                        "linear_stairs",
                        "curved_stairs",
                        "archway",
                        "doorway_wall",
                        "window_wall",
                        "hollow_room",
                        "corridor",
                        "pillar",
                    ],
                    "box",
                    "",
                ),
                field("size", "vec3", "(1, 1, 1)", "Metres along X, Y and Z."),
                field("material", "text", "\"putty\"", "`slate`, `putty`, `orange`, `red`, `blue` or `glass`."),
                field("collision", "bool", "true", "Whether it gets a static collider."),
                surface("What it is made of: how a step on it sounds, how it looks in the rain. `auto` goes by a word in the names of its material, its tag and its entity."),
                count("steps", 0, MOST, "8", "Of stairs."),
                field(
                    "open_below",
                    "bool",
                    "false",
                    "Stairs with room below, so a flight can stand over another. Without it they are solid to the ground.",
                ),
                count("sides", 0, MOST, "32", "Of everything round."),
                field(
                    "thickness",
                    "float",
                    "0.3",
                    "Of the walls of an archway, room or corridor, and the height of a pillar's base and capital.",
                ),
                field(
                    "opening",
                    "vec4",
                    "(0, 0, 1, 2)",
                    "x, y, width and height of a hole, from the middle of the wall's bottom edge.",
                ),
                field("opening_back", "vec4", "(0, 0, 0, 0)", "The same in the back wall of a room. None without a width."),
                field("opening_left", "vec4", "(0, 0, 0, 0)", "In its left wall."),
                field("opening_right", "vec4", "(0, 0, 0, 0)", "In its right wall."),
                field(
                    "opening_floor",
                    "vec4",
                    "(0, 0, 0, 0)",
                    "In its floor. x counts from the middle, and y from the front wall to the back.",
                ),
                field("opening_ceiling", "vec4", "(0, 0, 0, 0)", "In its ceiling, measured as in the floor."),
                field("angle", "angle", "90deg", "How far curved stairs turn."),
                field("radius", "float", "1", "Inner radius of curved stairs."),
                choice(
                    "csg",
                    &["none", "subtract", "union"],
                    "none",
                    "What it does to the blocks it overlaps.",
                ),
            ],
        },
        Component {
            name: "Material3D",
            doc: "Replaces a material of the mesh beside it.",
            members: &[
                ENABLED,
                field("slot", "text", "\"\"", "Name of the slot to replace. Empty for the first."),
                surface("What it stands for: weight, grip, the sound of a step on it and how it looks in the rain go by that. `auto` goes by a word in a name."),
                field("base_color", "color", "0xffffff", "The color of the surface, of a metal the color of its reflections."),
                field("metallic", "float", "0", "0 for paint, wood or stone, 1 for bare metal."),
                field("roughness", "float", "0.6", "0 is a mirror, 1 is chalk."),
                field("emissive", "color", "0x000000", "The color of the light it gives off by itself."),
                field("emissive_strength", "float", "1", "How bright that light is. Within 30 cm of a lit lamp it counts as the lamp's shade: it looks bright, but only the lamp lights the room."),
                field("normal_strength", "float", "1", "How deep the bumps of `normal_map` look. 0 is flat."),
                field("occlusion", "float", "1", "How much the occlusion of `orm_map` darkens. 0 is not at all."),
                share("clearcoat", 100, "0", "A clear layer on top, as on the paint of a car, from 0 to 1."),
                field("clearcoat_roughness", "float", "0", "How rough that layer is."),
                field("opacity", "float", "1", "0 can not be seen, 1 is solid."),
                field("ior", "float", "1.5", "Index of refraction."),
                field("translucency", "float", "0", "Of leaves, paper and cloth: how much of the light behind comes through."),
                field("alpha_cutout", "float", "0", "0 for no alpha test."),
                field("two_sided", "bool", "false", "Whether it is seen from behind as well."),
                field("unlit", "bool", "false", "Whether it shows its color without light or shadow."),
                field("uv_scale", "vec2", "(1, 1)", "How often the textures repeat across it."),
                field("triplanar", "bool", "false", "Whether the textures are laid on from three sides, so that a mesh needs no UVs."),
                field("model_maps", "bool", "false", "Whether the textures of the model stay where this has none of its own. Only the textures: all numbers are the ones here, so leaves still need their `alpha_cutout` and `two_sided`."),
                field("base_color_map", "asset", "\"\"", "A texture with the color, multiplied with `base_color`."),
                field("normal_map", "asset", "\"\"", "A texture with the bumps of the surface."),
                field("orm_map", "asset", "\"\"", "Occlusion in red, roughness in green, metallic in blue."),
                field("emissive_map", "asset", "\"\"", "A texture with the light it gives off, multiplied with `emissive`."),
            ],
        },
        Component {
            name: "Terrain3D",
            doc: "Ground of up to four materials, each a `TerrainLayer3D` of the same entity. Where two meet the higher one \
                  wins, so that sand and grass fill the joints between stones first. It lies over the mesh beside it, or it is \
                  terrain of its own that is sculpted, see `heights`.",
            members: &[
                ENABLED,
                field("slot", "text", "\"\"", "Name of the slot of the model that gets the ground. Empty for the first one."),
                field(
                    "mask",
                    "asset",
                    "\"\"",
                    "Texture that says where each layer lies: red, green and blue for the layers of these names, and black \
                     for the base. To the right is along x, and down is along z.",
                ),
                field(
                    "size",
                    "vec2",
                    "(20, 20)",
                    "Metres that the mask covers along x and z of the entity. It turns with the entity, but doesn't grow \
                     with its scale. With `heights` it is also how large the terrain is.",
                ),
                field(
                    "center",
                    "vec2",
                    "(0, 0)",
                    "Where the middle of the mask is, in metres from the entity along its x and z. So several pieces can \
                     share one mask.",
                ),
                share("sharpness", 100, "0.7", "How hard the edge between two layers is, from 0 for soft to 1."),
                field(
                    "vertex_colors",
                    "bool",
                    "false",
                    "Takes the colors of the vertices in place of the mask, for a model that was painted in another \
                     program.",
                ),
                field(
                    "heights",
                    "asset",
                    "\"\"",
                    "Folder with the heights of terrain that is sculpted, such as `terrain/Island`. Then it is a surface of its \
                     own that things collide with, and needs no mesh beside it. Without a file in there it is flat.",
                ),
                field("cell", "float", "0.5", "Metres from one height to the next. Smaller ones show more and cost more."),
                method(
                    "under",
                    &[param("place", "vec3")],
                    "GroundUnder?",
                    "Which layer lies at a place in the world, as for the sound of a step at `hit.point`. `null` until the \
                     mask is read.",
                ),
            ],
        },
        Component {
            name: "TerrainLayer3D",
            doc: "One layer of the `Terrain3D` beside it. There can be several on an entity.",
            members: &[
                ENABLED,
                choice(
                    "paint",
                    &["base", "red", "green", "blue"],
                    "base",
                    "Where it lies: the base wherever nothing is painted, the others where the mask has their color. Of \
                     two layers with the same one the first counts.",
                ),
                surface("What it is: how a step on it sounds, and how it looks in the rain. `auto` goes by a word in its name, such as `gravel`."),
                field("base_color", "color", "0xffffff", "Multiplied with its map."),
                field("roughness", "float", "1", "0 mirrors, 1 is dull."),
                field("normal_strength", "float", "1", "How deep the bumps of the normal map look."),
                field("tile_size", "float", "2", "That one repeat of the textures covers."),
                field("height", "float", "1", "How much its height counts where it meets another layer. At 0 it is flat."),
                field(
                    "variation",
                    "float",
                    "1",
                    "How much its brightness and hue change over many metres, so that nobody sees the textures repeat. 0 for \
                     not at all.",
                ),
                field(
                    "slope_min",
                    "angle",
                    "0deg",
                    "It also lies on ground of the base that is steeper than this, such as `35deg` for rock, without anybody painting it there. `0deg` for only where it is painted.",
                ),
                field(
                    "scatter",
                    "bool",
                    "true",
                    "Moves the textures about in patches, so that nobody sees them repeat. Off for what lies in rows, such \
                     as cobbles or planks.",
                ),
                field("base_color_map", "asset", "\"\"", "Its color."),
                field("normal_map", "asset", "\"\"", "Its bumps."),
                field("orm_map", "asset", "\"\"", "Occlusion in red, roughness in green and metallic in blue."),
                field(
                    "height_map",
                    "asset",
                    "\"\"",
                    "How high each spot is, white for the highest. Without one the layer is flat.",
                ),
            ],
        },
        Component {
            name: "DirectionalLight3D",
            doc: "Shines along the entity's -Z, like the sun.",
            members: &[
                ENABLED,
                field("color", "color", "0xffffff", "The color of its light."),
                field("illuminance", "float", "90000", "Lux."),
                field(
                    "angular_size",
                    "angle",
                    "0.53deg",
                    "How large it looks in the sky, which softens its shadows.",
                ),
                field("cast_shadows", "bool", "true", SHADOWS),
            ],
        },
        Component {
            name: "OmniLight3D",
            doc: "Shines in every direction.",
            members: &[
                ENABLED,
                field("color", "color", "0xffffff", "The color of its light."),
                field("intensity", "float", "800", CANDELA),
                field("range", "float", "10", "Metres its light reaches."),
                field("source_radius", "float", "0.05", "Metres. A larger lamp has softer shadows and a larger highlight. What glows within 30 cm of it counts as its shade and lights nothing itself."),
                field("cast_shadows", "bool", "false", SHADOWS),
            ],
        },
        Component {
            name: "SpotLight3D",
            doc: "Shines in a cone along the entity's -Z.",
            members: &[
                ENABLED,
                field("color", "color", "0xffffff", "The color of its light."),
                field("intensity", "float", "800", CANDELA),
                field("range", "float", "10", "Metres its light reaches."),
                field("source_radius", "float", "0.05", "Metres. A larger lamp has softer shadows and a larger highlight. What glows within 30 cm of it counts as its shade and lights nothing itself."),
                field("cast_shadows", "bool", "false", SHADOWS),
                field("inner_angle", "angle", "20deg", "The angle from the axis to where the light starts to fall off."),
                field("outer_angle", "angle", "35deg", "The angle from the axis to where it ends."),
            ],
        },
        Component {
            name: "Environment3D",
            doc: "Sky, light from everywhere, fog, wind, weather, and how the camera shows it all, for the whole scene. What belongs \
                  together stands in a block, as in `fog: { density: 0.02 }`. A scene has one: of several that are switched on, \
                  the first counts.",
            members: ENVIRONMENT,
        },
        Component {
            name: "Water3D",
            doc: "A lake, a pool or a pond with the waves the wind makes. The entity stands in the middle of its surface.",
            members: &[
                ENABLED,
                field("size", "vec3", "(10, 2, 10)", "Metres along x, down to its bottom, and along z."),
                choice("shape", &["box", "disc"], "box", "Seen from above. A `disc` fills the rectangle of `size`, so it is an oval where the sides differ."),
                field("waves", "float", "1", "How high the waves are. 1 is as the wind makes them on a water of this size, 0 is flat."),
                field("visibility", "float", "5", "Metres that one can see into it."),
                field("color", "color", "(0.19, 0.44, 0.41, 1)", "The color of deep water."),
                share("foam", 100, "1", "How much foam there is at the shore and around what lies in it, from 0 to 1."),
            ],
        },
        Component {
            name: "Path3D",
            doc: "A curve through a scene, for a river, a patrol or a platform that moves. An entity has only one.",
            members: &[
                ENABLED,
                PATH_POINTS,
                PATH_WIDTHS,
                positive("width", "float", "4", "Metres from side to side where `widths` says nothing."),
                field("closed", "bool", "false", "Whether it goes on from its last point to its first one. It needs three points then."),
                read_only("length", "float", "Metres from its start to its end along the curve, in the world. 0 if its points don't make a curve."),
                method(
                    "position_at",
                    &[param("distance", "float")],
                    "vec3?",
                    "The place in the world that is this many metres from the start, as in `me.path.position_at(this.moved)`. It stops at the ends, and a `closed` one goes round and round. `null` if its points don't make a curve.",
                ),
                method(
                    "distance_at",
                    &[param("position", "vec3")],
                    "float?",
                    "How many metres from the start the point of the curve is that is nearest to this place in the world. `null` if its points don't make a curve.",
                ),
            ],
        },
        Component {
            name: "River3D",
            doc: "A river or a brook. It flows along the `Path3D` beside it, from its first point to its last one, and takes along what floats in it.",
            members: &[
                ENABLED,
                positive("depth", "float", "1", "Metres down to its ground."),
                field("speed", "float", "1", "Metres a second in the middle, where it is as wide as the `width` of its `Path3D`. Where it is narrower it flows faster."),
                share("turbulence", 300, "1", "How wild its water is. 1 is a usual brook, 0 a smooth sheet without ripples, and 3 white water that breaks where it hardly goes down."),
                field("rise", "float", "0", "Metres by which it is higher after minutes of the strongest rain."),
                field("visibility", "float", "3", "Metres that one can see into it."),
                field("color", "color", "(0.19, 0.44, 0.41, 1)", "The color of deep water."),
                share("foam", 100, "1", "How much foam there is where it is fast and around what lies in it, from 0 to 1."),
                field("carves_terrain", "bool", "true", "Whether it digs its bed into every `Terrain3D` it flows through. What you have sculpted stays as it is, so the bed goes along when the river moves, and is gone without it."),
                field("bank_width", "float", "2", "Metres beside the water over which the ground goes from the edge of the bed to where it was."),
            ],
        },
        Component {
            name: "ReflectionProbe3D",
            doc: "Reflections for everything inside its box.",
            members: &[
                ENABLED,
                field("size", "vec3", "(10, 10, 10)", "Of its box, around the entity."),
                field("blend", "float", "1", "How far inside the box's edge it fades."),
                choice(
                    "refresh",
                    &["once", "always"],
                    "once",
                    "`once` is when it is placed or moved.",
                ),
                field("priority", "int", "0", "The higher one wins where boxes overlap."),
            ],
        },
        Component {
            name: "LightProbeVolume3D",
            doc: "Bounced light for everything inside its box, also the walls at its edge.",
            members: &[
                ENABLED,
                field("size", "vec3", "(10, 4, 10)", "Of its box, around the entity."),
                field("spacing", "float", "1", "Metres from one probe to the next."),
                field("blend", "float", "0.5", "How far outside the box it fades."),
                field("priority", "int", "0", "The higher one wins where boxes overlap."),
            ],
        },
        Component {
            name: "EnvironmentVolume3D",
            doc: "A place with fog, exposure, bloom and color grading of its own. Its shape is that of the `Collider3D` beside it: a box, a sphere, a capsule or a cylinder.",
            members: &[
                ENABLED,
                field("preset", "asset", "\"\"", "The preset that counts in there, as in `environments/cave.environment.hor`: what it says about fog, exposure, bloom and color grading."),
                field("blend", "float", "2", "Metres outside of the shape over which it fades in."),
                field("priority", "int", "0", "One with a higher number lies over the others. Those with the same number share the place where they overlap."),
                field("intensity", "float", "1", "How much of the preset counts, from 0 to 1."),
            ],
        },
        Component {
            name: "PlantField3D",
            doc: "Grass on the ground inside its box, and what every `PlantKind3D` beside it adds. It grows on colliders that stand still.",
            members: &[
                ENABLED,
                field("size", "vec3", "(20, 10, 20)", "Size of the box around the entity. The ground is looked for from its top to its bottom."),
                field("spacing", "float", "0.5", "Metres between the places where the ground is looked for."),
                field("slope_limit", "angle", "40deg", "Nothing grows on ground that is steeper."),
                field("layer", "layers", "all", "The layers of the colliders it grows on."),
                choice(
                    "grows_on",
                    &["any", "base", "red", "green", "blue"],
                    "any",
                    "The layer of a `Terrain3D` it grows on, thinner where another one begins. With `any` it grows on all \
                     ground, also on what has no layers.",
                ),
                share("density", 100, "1", "How much there is where nothing was painted, from 0 to 1."),
                field("blades", "float", "600", "Blades on a square metre where it is densest. `0` for a field with nothing but a `PlantKind3D`."),
                share("leaf_share", 100, "0.375", "How many of the blades are broad leaves close to the ground, from 0 to 1: clover, plantain and old blades. They hide the floor."),
                field("blade_height", "float", "0.35", "Metres. Each blade is half to one and a half times as tall."),
                field("blade_width", "float", "0.010", "Width of a blade in metres."),
                field("full_density_distance", "float", "8", "Metres up to which every blade is there."),
                field("draw_distance", "float", "80", "Metres to the last blade."),
                field("root_color", "color", "0x30421f", "The color of a blade at the ground. Without it a blade has the color of the ground there if that is a `Terrain3D` or has a texture."),
                field("tip_color", "color", "0x597335", "The color of a blade at its tip. Without it `ground_color` mixes that of a `Terrain3D` or of a texture into it."),
                share("ground_color", 100, "0.7", "How much of the ground's color goes up to the tips, from 0 to 1. Once it is another number, blocks and plain colors give theirs too."),
                field("patch_size", "float", "0", "Metres from one patch of the meadow to the next, such as `12`. In them the grass is tall and green, and between them shorter and drier. `0` for the same grass everywhere."),
                share("patch_height", 100, "0.5", "How much shorter the grass between the patches is, from 0 to 1."),
                share("patch_color", 100, "0.5", "How much the color changes from one patch to the next, from 0 to 1."),
                field("painted", "text", "\"\"", "Where it was painted in Hex. Paint it there instead of writing it."),
            ],
        },
        Component {
            name: "PlantKind3D",
            doc: "Ferns, flowers, bushes or stones that grow in the `PlantField3D` beside it. An entity can have several, each with a model of its own. Nothing collides with them.",
            members: &[
                ENABLED,
                field("asset", "asset", "\"\"", "The file of the model."),
                share("density", 100, "1", "How much there is where nothing was painted, from 0 to 1."),
                field("spacing", "float", "0.6", "Metres from one place where one can stand to the next."),
                share("weight", 100, "0.5", "How many of these places have one where the density is full, from 0 to 1."),
                field("scale", "float", "1", "A multiple of the size of the model."),
                share("scale_spread", 100, "0.25", "How much smaller or larger than that some are, from 0 to 1."),
                field("slope_limit", "angle", "40deg", "None grow on ground that is steeper."),
                field("slope_min", "angle", "0deg", "None grow on ground that is flatter. For stones and dry grass on a slope."),
                field("random_tilt", "angle", "8deg", "How far they lean at most, each to a side of its own."),
                field("ground_offset", "float", "0", "Metres that they stand above the ground. Below 0 they are in it, such as `-0.2` for a stone."),
                field("patch_size", "float", "0", "Metres from one group of them to the next, such as `8` for flowers. `0` spreads them evenly. Each kind has its groups in other places."),
                share("patch_cover", 100, "0.4", "How much of the ground lies in these groups, from 0 to 1. `weight` counts inside of them."),
                field("draw_distance", "float", "60", "Metres from the camera after which none are left. Some end before that, so there is no line."),
                choice(
                    "wind",
                    &["none", "grass", "bush", "tree"],
                    "none",
                    "How they move in the `wind` of the `Environment3D`, as on a `Mesh3D`.",
                ),
                field("cast_shadows", "bool", "true", SHADOWS),
                field("scales_with_quality", "bool", "true", "Whether a lower quality leaves some of them out. Turn it off for bushes that hide a player: they stand at every quality, distance and `foliage_amount` then."),
                field("painted", "text", "\"\"", "Where it was painted in Hex. Paint it there instead of writing it."),
            ],
        },
        Component {
            name: "ParticleEmitter3D",
            doc: "Smoke, sparks, dust, rain: many small things that are born here and fade.",
            members: &[
                ENABLED,
                field("emitting", "bool", "true", "Whether it makes particles by its rate. `burst` does not depend on it."),
                field("rate", "float", "20", "How many are born in a second."),
                count("burst_at_start", 0, MOST, "0", "How many it makes at once when its entity appears."),
                field("duration", "float", "0", "Seconds for which it makes particles by its rate. With `0` it goes on for ever."),
                field("lifetime", "float", "2", "How many seconds each lives."),
                share("lifetime_spread", 100, "0.2", "How much shorter or longer some of them live, from 0 to 1."),
                field("prewarm", "bool", "false", "Whether it begins as if it had been there for long, with all its particles in the air."),
                choice("shape", &["point", "box", "ball", "disc"], "point", "Where they are born: at the place of the entity, or anywhere in a shape around it. A `disc` lies flat."),
                field("size", "vec3", "(1, 1, 1)", "Metres of the shape from side to side."),
                field("direction", "vec3", "(0, 1, 0)", "Where they fly, as seen from the entity."),
                field("spread", "angle", "30deg", "How wide they spread around `direction`. `360deg` is all around."),
                field("speed", "float", "1", "Metres a second."),
                share("speed_spread", 100, "0.3", "How much slower or faster some of them are, from 0 to 1."),
                field("gravity", "vec3", "(0, 0, 0)", "What pulls them, in metres a second in every second. `(0, -9.81, 0)` is what things fall with, and warm smoke rises by a little."),
                field("drag", "float", "0", "How fast the air slows them down. `1` takes about two thirds of their speed in a second."),
                share("wind", 100, "0", "How much of the `wind` of the `Environment3D` they feel, from 0 to 1. It needs some `drag`."),
                field("turbulence", "float", "0", "Metres a second in which the air turns around them. It needs some `drag`."),
                field("turbulence_size", "float", "1", "Metres from one turn of the air to the next."),
                choice("sprite", &["dot", "smoke", "spark", "drop"], "dot", "How each looks as long as it has no image."),
                field("asset", "asset", "\"\"", "An image for each."),
                field("start_size", "float", "0.1", "Metres from side to side when they are born."),
                field("end_size", "float", "0.1", "Metres from side to side when they fade."),
                share("size_spread", 100, "0.2", "How much smaller or larger some of them are, from 0 to 1."),
                field("stretch", "float", "0", "Draws them longer the faster they are, by this many seconds of their way. Smoke becomes tongues then, as of a fire."),
                field("max_spin_speed", "angle", "0deg", "How far they turn in a second at most, one way or the other."),
                field("start_color", "color", "0xffffff", "When they are born."),
                field("end_color", "color", "0xffffff", "When they fade."),
                field("start_emissive_strength", "float", "0", "How much light they give off when they are born. Flames that show by day need some thousand."),
                field("end_emissive_strength", "float", "0", "How much light they give off when they fade."),
                share("fade_in", 100, "0.05", "The part of their life in which they come out of nothing, from 0 to 1."),
                share("fade_out", 100, "0.3", "The part of their life in which they fade, from 0 to 1."),
                share("lit", 100, "1", "How much of the light around them falls on them, from 0 to 1. Fire and sparks take `0`."),
                choice("blend_mode", &["alpha", "additive"], "alpha", "How they are put over what is behind them. `additive` is good for fire and sparks."),
                field("softness", "float", "0.2", "Metres in front of a surface in which they get thinner, so that no edge shows where they touch it."),
                choice("collision", &["passes", "ends", "bounces", "stays", "splashes"], "passes", "What becomes of one that comes down on the ground. Only colliders that stand still count, seen from above. With `space: local` they fall through."),
                share("bounce", 100, "0.4", "How high they hop with `collision: bounces`, from 0 to 1."),
                field("layer", "layers", "all", "The layers of the colliders they land on."),
                choice("space", &["world", "local"], "world", "In `world` they stay behind when the entity moves, in `local` they come along."),
                field("follows_camera", "bool", "false", "Takes the shape along with the camera, for rain and dust that are everywhere. The place of the entity is counted from the camera then."),
                count("max_particles", 0, MOST, "1024", "How many there can be at once."),
                count("seed", 0, MOST, "1", "The same number gives the same particles."),
                BURST,
            ],
        },
        Component {
            name: "Camera3D",
            doc: "Looks along the entity's -Z.",
            members: &[
                ENABLED,
                field("fov", "angle", "70deg", "Vertical, for a perspective camera."),
                field("near", "float", "0.05", "Metres. What is closer is not drawn."),
                field("active", "bool", "true", "Whether the game is seen through it."),
                choice("projection", &["perspective", "orthographic"], "perspective", ""),
                field(
                    "height",
                    "float",
                    "10",
                    "From the bottom of the view to its top, for an orthographic camera.",
                ),
                worked_out("focal_length", "float?", "Millimetres, as on a camera for 35 mm film: 24 for a wide view, 50 as the eye sees, 85 for a face. It stands in for `fov`, so a camera has one of the two."),
                worked_out("aperture", "float?", "The f-number: 1.4 blurs much of what is out of focus and 16 hardly any. Left out, everything is sharp."),
                positive("focus_distance", "float", "10", "Metres to what is sharp, for a camera with an `aperture`."),
                count("bokeh_blades", 0, 12, "0", "The blades of the aperture, which give lamps out of focus their shape: 5 to 12, or 0 for a round one."),
                share("motion_blur", 100, "0", "The share of a frame for which the shutter is open, from 0 to 1. What moves is blurred along its way. Film has 0.5."),
                share("vignette", 100, "0", "How much darker the corners are, from 0 to 1."),
                share("chromatic_aberration", 100, "0", "How far red and blue lie apart towards the edge of the image, from 0 to 1."),
                share("lens_dirt_intensity", 100, "0", "How much dirt on the glass catches of what glows, from 0 to 1. It needs the `bloom` of the `Environment3D`."),
                field("lens_dirt_texture", "asset", "\"\"", "An image that is bright where the lens is dirty. Without one there is dust, and spots that dried."),
                SHOW,
                method("look_at", &[optional("place", "place")], "void", "Keeps it turned to a place in the world or to an entity from now on, as the head of a `Locomotion3D`. Without one it stays as it is."),
                method("screen_to_ray", &[param("point", "vec2")], "Ray3D?", "Where a point of the viewport looks from, and which way, as for `physics3d.raycast`. `(0, 0)` is the middle and 1 up is the upper edge, as `input.pointer()` has it."),
                method("world_to_screen", &[param("place", "vec3")], "vec2?", "Where a place in the world is in the viewport, in the same numbers. `null` behind the camera."),
            ],
        },
        Component {
            name: "SpringArm3D",
            doc: "Holds a camera behind its pivot and pulls it in when something is in between.",
            members: &[
                ENABLED,
                field("length", "float", "4", "Metres from the pivot to the camera, when nothing is in between."),
                field("radius", "float", "0.2", "Metres of room the camera keeps to walls."),
                field("layer", "layers", "all", "The layers that stop it."),
                field("return_speed", "float", "8", "Metres a second at which it gets longer again."),
            ],
        },
        Component {
            name: "Breakable3D",
            doc: "Lets the model or the block beside it break into chunks when something hits it hard enough. What it is made of says how: stone and brick into lumps, wood into boards and splinters, glass, clay and ice into shards.",
            members: &[
                ENABLED,
                count("chunks", 2, 256, "24", "About how many it breaks into."),
                field("strength", "float", "1", "How much it bears, as a multiple of what is usual for what it is made of. With 2 it takes an impact twice as hard."),
                count("seed", 0, MOST, "0", "Another number gives other chunks."),
                field("interior", "asset", "\"\"", "The texture on the fracture surfaces, one repeat to a metre. Without one they look like the thing itself. A `Material3D` with the slot `interior` can say more, and goes before it."),
                read_only("broken", "float", "How much of it has come loose, from 0 for whole to 1 for nothing left standing. Of something with a `RigidBody3D` the largest part counts as what is left, so ask for `broken > 0.5` and not for 1."),
                method(
                    "shatter",
                    &[optional("at", "vec3"), optional("impulse", "float")],
                    "void",
                    "Breaks it. Without `impulse` all of it falls apart. With one, in newton seconds, as much breaks as an impact of that size breaks at that place, which can be nothing. Without `at` that is its middle.",
                ),
            ],
        },
        Component {
            name: "Joint3D",
            doc: "Holds the body beside it to another one, or to the world, as the two stand in the scene.",
            members: &[
                ENABLED,
                choice(
                    "kind",
                    &["hinge", "ball", "slider", "fixed"],
                    "hinge",
                    "A hinge turns about the axis, a ball turns any way, a slider goes along the axis.",
                ),
                field(
                    "to",
                    "text",
                    "\"\"",
                    "The name of the entity it is held to. Without one it is the next body above, or else the world.",
                ),
                field("anchor", "vec3", "(0, 0, 0)", "Where the joint is, seen from its own entity."),
                field("axis", "vec3", "(0, 1, 0)", "What a hinge turns about and a slider goes along."),
                field("limited", "bool", "false", "Stops at min and max."),
                field("min", "float", "-90", "A plain number from where it stood at first: degrees for a hinge, metres for a slider."),
                field("max", "float", "90", "The other end, in the same unit: degrees for a hinge, metres for a slider."),
                field("motor_speed", "float", "0", "A plain number: degrees a second for a hinge, metres a second for a slider."),
                field("motor_force", "float", "0", "The most the motor pushes with. Without any there is no motor."),
                field("spring", "float", "0", "How strongly it goes back to where it stood at first."),
                field("damping", "float", "0", "How strongly that is slowed down."),
                field("collision", "bool", "false", "Whether the two bodies can hit each other."),
            ],
        },
        Component {
            name: "RigidBody3D",
            doc: "Moved by physics.",
            members: &[
                ENABLED,
                choice(
                    "kind",
                    &["dynamic", "kinematic"],
                    "dynamic",
                    "A kinematic body is moved by its pose, and pushes others.",
                ),
                worked_out("mass", "float?", "Kilograms. Left out, it comes from the size of the colliders, from what they are `surface` and from `hollow`."),
                read_only("total_mass", "float", "Kilograms it really has, whether `mass` says them or they were worked out."),
                share("hollow", 100, "0", "How much of it is air, from 0 to 1, for a crate or a barrel. It counts only without a `mass`."),
                field("wind", "float", "1", "How much of the `wind` of the `Environment3D` it feels. With 0 it stays where it is in a storm."),
                field("velocity", "vec3", "(0, 0, 0)", "Metres a second."),
                field("angular_velocity", "vec3", "(0, 0, 0)", "Radians a second."),
                field("friction", "float?", "null", "How much it holds on to what it touches. 0 slides. Left out, it comes from what the collider is `surface`, and is 0.5 where nothing tells that."),
                field("restitution", "float", "0", "How much it bounces."),
                field("linear_damping", "float", "0", "How fast it loses speed by itself."),
                field("angular_damping", "float", "0", "How fast it stops turning by itself."),
                field("gravity_scale", "float", "1", "How much gravity pulls it. 0 floats."),
                field("lock_rotation", "bool", "false", "Whether it can not be turned over."),
                field("continuous", "bool", "false", "Continuous collision detection, for small fast bodies."),
                method(
                    "apply_impulse",
                    &[param("impulse", "vec3"), optional("at", "vec3")],
                    "void",
                    "Gives a dynamic body an impulse, in its middle or at a point in the world.",
                ),
            ],
        },
        Component {
            name: "CharacterBody3D",
            doc: "Walks: slopes, steps, platforms and walls.",
            members: &[
                ENABLED,
                field("slope_limit", "angle", "46deg", "The steepest floor it can stand on."),
                field("step_height", "float", "0.35", "Metres. The highest step it walks up without a jump."),
                field("snap_distance", "float", "0.25", "Metres. How far below its feet the floor may be for it to stay on it, on stairs and slopes."),
                field("skin_width", "float", "0.02", "Metres of room it keeps to what it runs into."),
                field("push_force", "float", "600", "Newtons. How hard it pushes what stands in its way. A wooden crate of one metre needs 520 on a stone floor."),
                field("inherit_platform", "bool", "true", "Whether it moves with the platform it stands on."),
                field("velocity", "vec3", "(0, 0, 0)", "Metres a second."),
                read_only("floor_normal", "vec3", "Of the floor it stands on."),
                read_only("platform_velocity", "vec3", "Of the platform it stands on."),
                method("on_floor", &[], "bool", "Whether it stood on a floor after the last step."),
                method("on_wall", &[], "bool", "Whether it touched a wall in the last step."),
                method("on_ceiling", &[], "bool", "Whether it touched a ceiling in the last step."),
                method("leave_floor", &[], "void", "Lets go of the floor, for a jump."),
            ],
        },
        Component {
            name: "NavMesh3D",
            doc: "The ground on which each `NavMeshAgent3D` in this box finds its path. The entity is the middle of the box, which doesn't turn with it. The ground is every collider that stands still, and a body at rest is an obstacle. When a wall breaks, a door opens or water rises, the paths change with it. Somebody larger than `radius` and `height` needs a `NavMesh3D` of their own.",
            members: &[
                ENABLED,
                field("size", "vec3", "(60, 12, 60)", "Metres from one side to the other. It has to be high enough for every floor in it."),
                positive("radius", "float", "0.4", "Metres from the middle of an agent to its side. They keep that far from walls."),
                positive("height", "float", "1.8", "Metres an agent needs above the ground."),
                field("step_height", "float", "0.35", "Metres. The highest step they take. It should be the one of their `CharacterBody3D`."),
                field("slope_limit", "angle", "46deg", "The steepest ground they walk on. It should be the one of their `CharacterBody3D`."),
                field("wade_depth", "float", "0.6", "Metres of water in which they still walk. They go around what is deeper. With 0 they go around all water."),
                field("layer", "layers", "all", "The layers of the colliders that are ground or obstacles."),
                method(
                    "path",
                    &[param("from", "vec3"), param("to", "vec3")],
                    "Task<list<vec3>?>",
                    "Finds the shortest path between two places in the world, as in `await scene.Ground.nav_mesh.path(me.world_position, to: goal)`. The list ends with the goal, and the place it begins at isn't in it. `null` if no path leads there. Right after a scene begins it waits until the ground is ready.",
                ),
                method(
                    "nearest",
                    &[param("position", "vec3"), param("within", "float")],
                    "vec3?",
                    "The place on the ground that is nearest to this one, at most `within` metres away. `null` if there is none, and also right after a scene begins, as long as the ground isn't ready.",
                ),
            ],
        },
        Component {
            name: "NavMeshAgent3D",
            doc: "Lets a figure move by itself to where a script sends it, by a path of the `NavMesh3D` it is in. It belongs beside the `CharacterBody3D`, sets its `velocity` while it moves and lets it fall. Without a body it is moved over the ground, which costs less, runs into nothing and never falls.",
            members: &[
                ENABLED,
                field("speed", "float", "3.5", "Metres a second."),
                field("acceleration", "float", "12", "How quickly it gets faster and slower, in metres a second for each second."),
                field("turn_speed", "angle", "540deg", "How far it turns in a second towards where it goes. With 0 it doesn't turn by itself, for a figure that looks at its enemy while it goes around."),
                field("avoidance", "bool", "true", "Whether it goes around other `NavMeshAgent3D` that move or stand in its way."),
                read_only_choice("state", MOVES, "What it does. `standing` has no goal, or is there. `stuck` means that no path leads to its goal, or that it no longer comes nearer. It stays that until the next `move_to` or `stop`."),
                read_only("goal", "vec3?", "Where it is going. `null` when it isn't moving."),
                method(
                    "move_to",
                    &[param("position", "vec3"), optional("within", "float")],
                    "Task<bool>",
                    "Goes to a place in the world, as in `await me.agent.move_to(scene.Player.world_position, within: 1.5)`. `await` waits for it and gives `true` once it is at most `within` metres away, or `false` if it can't get there, `stop` was called or it was sent somewhere else. Without `within` it goes as near as it can stand. It can be called in every tick with a goal that moves.",
                ),
                method(
                    "follow",
                    &[param("path", "Path3D"), optional("repeat", "bool")],
                    "Task<bool>",
                    "Goes along a `Path3D` of the scene, as in `me.agent.follow(scene.Round.path, repeat: true)`. It begins at the point of it that is nearest. `await` gives `true` at its end. With `repeat` it goes round and round on a `closed` one, turns back at the ends of another one, and never gives `true`.",
                ),
                method("stop", &[], "void", "Stops where it is. Who waits for its `move_to` or `follow` gets `false`."),
            ],
        },
        Component {
            name: "Collider3D",
            doc: "Static, unless a `RigidBody3D` or `CharacterBody3D` stands beside it.",
            members: &[
                ENABLED,
                choice(
                    "shape",
                    &["box", "sphere", "capsule", "cylinder", "convex", "mesh"],
                    "box",
                    "`convex` and `mesh` take the shape of the mesh beside it.",
                ),
                field("size", "vec3", "(1, 1, 1)", "Of a box."),
                field("radius", "float", "0.5", "Metres, of a sphere or a capsule."),
                field("height", "float", "2", "Whole height of a capsule or cylinder."),
                field("offset", "vec3", "(0, 0, 0)", "Where its middle is, from the entity."),
                field("sensor", "bool", "false", "Reports what touches it, and stops nothing."),
                surface("What it is made of: weight, grip, the sound of a step on it and how it looks in the rain go by that. `auto` goes by the painted ground, the material or a word in a name."),
                field("layer", "layers", "[1]", "The layers this collider is on."),
                field("mask", "layers", "all", "The layers it touches."),
            ],
        },
        Component {
            name: "AudioSource3D",
            doc: "A sound with a place.",
            members: &[
                ENABLED,
                field("audio", "asset", "\"\"", "The file of the sound."),
                choice("bus", BUSES, "effects", "The bus whose volume it follows."),
                share("volume", 100, "1", "From 0, which is silent, to 1."),
                field("pitch", "float", "1", "How fast it plays. 2 is an octave higher."),
                field("loop", "bool", "false", "Begins again at its end."),
                field("autoplay", "bool", "false", "Starts with the scene."),
                field("spatialize", "bool", "true", "Heard from where the entity is. Without it, the same everywhere."),
                field("min_distance", "float", "1", "Full volume up to here."),
                field("max_distance", "float", "40", "Silent from here on."),
                choice("rolloff", &["linear", "logarithmic"], "linear", "How it fades between min_distance and max_distance."),
                field("fade_in", "float", "0", "Seconds a started sound takes to come up from silence."),
                field(
                    "cone_angle",
                    "angle",
                    "360deg",
                    "Whole angle of the cone along -Z it is heard in.",
                ),
                share("occlusion", 100, "1", "How much walls between it and whoever listens muffle it, from 0 to 1."),
                share("reverb", 100, "1", "How much the room around whoever listens sends it back, from 0 to 1."),
                method("play", &[], "void", "Starts the sound."),
                method("stop", &[], "void", "Stops the sound."),
            ],
        },
        Component {
            name: "Footsteps3D",
            doc: "The sounds of steps, beside a `CharacterBody3D` or on anything else that moves over the ground. With an `Animator3D` below it a step is heard when a foot of the model comes down, and without one by the way it goes. The `FootstepSound3D` beside it say what each ground sounds like.",
            members: &[
                ENABLED,
                field("audio", "asset", "\"\"", "The sound of a step wherever no `FootstepSound3D` beside it fits."),
                share("volume", 100, "0.6", "How loud a step at full speed is, from 0 for silent to 1."),
                field("full_speed", "float", "6", "Metres a second from which on steps are as loud as they get. Slower ones are quieter."),
                share("variation", 50, "0.08", "How much higher or lower each step sounds than the one before, from 0 to 0.5."),
                field("stride", "float", "1", "How long a step is where no model shows its feet, against what is usual at that speed."),
                field("landing", "float", "1.3", "How loud a landing after a jump or a fall is, against a step at full speed. 0 for none."),
                field("max_distance", "float", "25", "Silent from here on."),
                field("layer", "layers", "all", "The layers of the colliders it walks on."),
            ],
        },
        Component {
            name: "FootstepSound3D",
            doc: "The sound of `Footsteps3D` for one kind of ground. Several for the same ground take turns, so that not every step is the same.",
            members: &[
                ENABLED,
                choice(
                    "surface",
                    GROUNDS,
                    "any",
                    "What it is that is walked on, and `any` for whatever no other sound is for. A ground says it with its \
                     `surface`, or with a word in the name of the painted layer, the material or the entity, such as `gravel`. \
                     Where nobody has a sound for brick, that for stone is heard.",
                ),
                field("audio", "asset", "\"\"", "The sound of a step on it."),
            ],
        },
        Component {
            name: "AudioListener3D",
            doc: "The ears of the player.",
            members: &[ENABLED, field("active", "bool", "true", "Whether the game is heard from here.")],
        },
    ],
    roots: &[
        Root { name: "me", members: ENTITY, doc: "The entity this behaviour is on." },
        Root { name: "nodes", members: &[], doc: "The entities below `me`, by names that are there once. `me.Hand.Hat` is the way to one." },
        Root { name: "scene", members: &[], doc: "The entities at the top of the scene, by name." },
        Root {
            name: "world",
            members: &[QUERY, ALL],
            doc: "Everything in the scene.",
        },
        Root { name: "prefabs", members: &[], doc: "The project's prefabs, by name." },
        Root { name: "environments", members: &[], doc: "The project's presets for the environment, by name, for `environment.blend_to`." },
        Root { name: "scenes", members: &[], doc: "The project's scenes, by name, for `change_scene`." },
        Root { name: "layers", members: &[], doc: "The project's layers." },
        Root { name: "tags", members: &[], doc: "The project's tags." },
        Root { name: "actions", members: &[], doc: "The project's input actions." },
        Root { name: "input", members: &[
                method(
                    "axis",
                    &[param("action", "action")],
                    "float",
                    "From -1 to 1. `look_x` and `look_y` are the mouse's way since the last tick, in pixels.",
                ),
                BUTTONS[0],
                BUTTONS[1],
                RUMBLE,
                REBINDING[0],
                REBINDING[1],
                REBINDING[2],
                REBINDING[3],
                PRESSING[0],
                PRESSING[1],
                method("pointer", &[], "vec2", "Where the pointer is in the viewport: `(0, 0)` is the middle, 1 up is the upper edge, and to the right counts in the same unit. The middle while the game holds the mouse."),
                method("capture_mouse", &[param("on", "bool")], "void", "Locks and hides the pointer."),
            ], doc: "What the player presses." },
        CUTSCENE,
        Root { name: "physics3d", members: PHYSICS, doc: "Questions to the physics world, and explosions." },
        Root { name: "pipeline3d", members: PIPELINE, doc: "How the scene is rendered." },
        Root { name: "environment", members: ENVIRONMENT, doc: "The `Environment3D` of the scene: sky, light, fog, wind, weather and how the camera shows it all, as in `environment.fog.density = 0.02;`." },
        Root { name: "weather", members: WEATHER, doc: "The weather of the scene as it is now. The groups `weather` and `wind` of the `Environment3D` say where it is going." },
        Root { name: "water3d", members: WATER, doc: "Questions to the lakes, pools and rivers of the scene." },
    ],
    shapes: &[
        Shape { name: "Entity", members: ENTITY, doc: "" },
        Shape { name: "Transform3D", members: TRANSFORM, doc: "" },
        Shape {
            name: "Pose3D",
            members: &[value("position", "vec3", ""), value("rotation", "vec3", ""), value("scale", "vec3", "")],
            doc: "",
        },
        Shape { name: "Hit3D", members: HIT, doc: "What a ray or a sweep hit." },
        Shape {
            name: "Ray3D",
            members: &[
                read_only("from", "vec3", "Where it begins, in the world."),
                read_only("direction", "vec3", "Which way it goes, of length 1."),
            ],
            doc: "What `screen_to_ray` of a `Camera3D` gives.",
        },
        Shape { name: "GroundUnder", members: UNDER, doc: "What lies at a place of a ground." },
        Shape { name: "Contact3D", members: CONTACT, doc: "What `on_contact` is told." },
        Shape { name: "WaterAt", members: WATER_AT, doc: "What `at` of `water3d` gives." },
        Shape { name: "WaterTouch3D", members: WATER_TOUCH, doc: "What `on_water` is told." },
        Shape { name: "Impact3D", members: IMPACT, doc: "What `on_break` is told." },
    ],
    calls: &[
        method(
            "on_contact",
            &[param("contact", "Contact3D")],
            "void",
            "Called when something touches the entity and when it lets go. The contact has `entity`, the other one, \
             `began`, `sensor`, `point`, `normal` and `surface`.",
        ),
        method(
            "on_water",
            &[param("touch", "WaterTouch3D")],
            "void",
            "Called when the entity gets into water and when it is out again, not for each wave. It doesn't matter whether it \
             falls, walks or is moved there. The touch has `entity`, the water, `began`, `point` and `speed`.",
        ),
        method(
            "on_break",
            &[param("impact", "Impact3D")],
            "void",
            "Called when a part of it came loose, for something with a `Breakable3D`. That can happen again and again until nothing \
             is left. The impact has `entity`, who hit it, `point`, `impulse` and `chunks`.",
        ),
        method(
            "on_finished",
            &[param("clip", "text")],
            "void",
            "Called once when an animation with `loop` off reaches its end, with its name. The `Animator3D` is on \
             this entity or on one below it.",
        ),
        method(
            "on_animation_event",
            &[param("name", "text")],
            "void",
            "Called each time an animation comes past a moment that has a name in the list beside the model, `events` of \
             `figure.clips.hor`. The `Animator3D` is on this entity or on one below it.",
        ),
        method(
            "on_ragdoll",
            &[one_of("state", FALLS)],
            "void",
            "Called when the figure does something else, with the new `state` of its `Ragdoll3D`: `falling`, `lying`, `rising` or `up`. That is on this entity or on one below it. Without a clip for getting up it is told `up` at once.",
        ),
        method(
            "on_navigation",
            &[one_of("state", MOVES)],
            "void",
            "Called when a `NavMeshAgent3D` does something else, with its new `state`: `standing`, `moving` or `stuck`. That is on this entity or on one below it.",
        ),
        method(
            "on_locomotion",
            &[one_of("state", STEPS)],
            "void",
            "Called when a `Locomotion3D` does something else, with its new `state`: `standing`, `moving`, `stumbling` or `down`. That is on this entity or on one below it.",
        ),
        method(
            "on_day_phase",
            &[one_of("phase", DAY_PHASES)],
            "void",
            "Called on every entity when another part of the day begins in an environment with a `time_of_day`: `night`, `dawn`, `day` or `dusk`. `environment.day_phase` is the one it is now.",
        ),
        ON_PRESSED,
        ON_CHANGED,
    ],
    functions: &[play_sound(&[
        param("audio", "asset"),
        optional("at", "vec3"),
        optional("volume", "float"),
        optional("pitch", "float"),
        optional_of("bus", BUSES),
    ]), TWEEN],
};
