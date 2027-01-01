//! The 3D world. Components and fields are those of Horizon's component registry.
use super::*;

const ENTITY: &[Member] = &[
    value("position", "vec3", "Position relative to its parent. Short for `transform.position`."),
    value("world_position", "vec3", "World position."),
    value("rotation", "vec3", "Pitch, yaw and roll in degrees, as numbers. Short for `transform.rotation`. To rotate by an angle, use `transform.orientation`."),
    value("scale", "vec3", "Short for `transform.scale`."),
    value("transform", "Transform3D", "Position, rotation and scale relative to its parent."),
    value("pose", "Pose3D", "The transform with the names used by 2D scripts."),
    value("enabled", "bool", "Whether the entity and its children are active in the game."),
    read_only("name", "text", ""),
    read_only("tags", "tags", "The tags of the entity. Use `player in other.tags` to check for one."),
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
    ..choice("surface", KNOWN_KINDS, "", "Surface type at that point, for example `metal`, or `null` if unknown.")
};

/// The same for the sound of a step. Nothing is found out there.
const GROUNDS: &[&str] = &[
    "any", "stone", "brick", "gravel", "sand", "earth", "mud", "grass", "wood", "metal", "glass", "clay", "cloth", "ice", "snow",
    "flesh", "plastic",
];

const fn surface(doc: &'static str) -> Member {
    choice("surface", KINDS, "auto", doc)
}

const MAPS: &[Member] = &[
    field("base_color", "asset", "\"\"", "Color texture, multiplied with `base_color`."),
    field("normal", "asset", "\"\"", "Normal map. By default, normals are derived from `height`."),
    field("roughness", "asset", "\"\"", "Roughness texture, multiplied with `roughness`."),
    field("metallic", "asset", "\"\"", "Metallic texture, multiplied with `metallic`."),
    field("occlusion", "asset", "\"\"", "Ambient occlusion texture."),
    field("height", "asset", "\"\"", "Height map. White is the highest point."),
    field("emissive", "asset", "\"\"", "Texture of the emitted light, multiplied with `emission.color`."),
    field("orm", "asset", "\"\"", "Occlusion in red, roughness in green, metallic in blue, instead of the three separate textures."),
];

const DISPLACEMENT: &[Member] = &[
    choice("mode", &["auto", "bump", "parallax"], "auto", "`bump` only changes the lighting. `parallax` also shifts the textures. `auto` uses parallax near the camera and `bump` at a distance."),
    field("depth", "float", "0", "Distance in meters between the lowest and the highest point of the height map. 0 is off."),
];

const EMISSION: &[Member] = &[
    field("color", "color", "0x000000", "Color of the emitted light."),
    field("strength", "float", "1", "Brightness of the emitted light. Within 30 cm of a light, it counts as its lampshade: it looks bright, but only the light illuminates the room."),
];

const COAT: &[Member] = &[
    share("strength", 100, "0", "Strength of the clear coat, from 0 to 1."),
    field("roughness", "float", "0", "Roughness of the clear coat."),
];

const GLASS: &[Member] = &[
    field("opacity", "float", "1", "0 is transparent, 1 is opaque."),
    field("ior", "float", "1.5", "Index of refraction."),
];

const DETAIL: &[Member] = &[
    field("normal", "asset", "\"\"", "Detail normal map."),
    field("roughness", "asset", "\"\"", "Detail roughness texture."),
    positive("tile_size", "float", "0.1", "Size of one texture repeat in meters."),
    share("strength", 100, "1", "Strength of both textures, from 0 to 1."),
];

const LAYER: &[Member] = &[
    field("material", "asset", "\"\"", "Material file of the layer. Its own `layer`, `detail` and `displacement` aren't used."),
    choice("from", &["above", "below", "edges", "mask"], "above", "Where the layer is: `above` on surfaces that face up, `below` from the bottom of the object, `edges` on convex edges, `mask` everywhere or where `mask` is white."),
    share("amount", 100, "0.5", "Coverage, from 0 to 1."),
    share("sharpness", 100, "0.5", "Sharpness of the transition, from 0 (soft) to 1."),
    field("mask", "asset", "\"\"", "Mask texture. The layer is only visible where it is white."),
    field("reach", "float", "0", "Height in meters for `below`, or largest edge radius for `edges`. 0 uses 0.5 m and 0.02 m."),
];

const FABRIC: &[Member] = &[
    choice("weave", &["none", "plain", "twill", "satin", "knit", "rib", "net"], "none", "Weave pattern."),
    positive("thread", "float", "0.0005", "Distance between two threads in meters."),
    share("uneven", 100, "0", "Lighter and darker stretches of yarn, from 0 to 1. Needs a `weave`."),
    share("fuzz", 100, "0", "Amount of fuzz, which is visible at the silhouette, from 0 to 1."),
    share("fuzz_tint", 100, "0", "0 for fuzz in the color of the fabric, 1 for white fuzz."),
];

const WEAR: &[Member] = &[
    share("amount", 100, "1", "How worn the material is, from 0 (new) to 1. Doesn't rebuild any texture when a script changes it."),
    positive("tile_size", "float", "0.5", "Size of one repeat of the wear textures in meters."),
    listed("effects", "list<WearEffect3D>", WEAR_EFFECT, "The effects, bottom first. All of them cost as much as one."),
];

const WEAR_EFFECT: &[Member] = &{
    let mut fields = [
        choice(
            "effect",
            &["scratches", "scuffs", "worn_edges", "creases", "cracks", "stains", "dust", "rust", "peeling_paint"],
            "scratches",
            "Kind of wear.",
        ),
        choice("preset", &["light", "used", "old"], "used", "Strength of the effect. Sets every field that isn't written."),
        field("enabled", "bool", "true", "Whether the effect is visible."),
        choice_or_null(
            "place",
            &["everywhere", "edges", "joints", "low", "high", "paint"],
            "Where the effect is: `edges` on convex edges, `joints` between two bones, `low` near the bottom of the object, `high` on surfaces that face up, `paint` only where wear is painted. By default, depends on `effect`.",
        ),
        field("amount", "float?", "null", "Coverage at full wear, from 0 to 1."),
        worked_out("size", "float?", "Width of a scratch, or distance between two cracks, creases or spots, in meters."),
        worked_out("length", "float?", "Length of scratches and creases in meters."),
        field("direction", "angle?", "null", "Direction of scratches and creases from the U direction of the UVs."),
        field("spread", "float?", "null", "Random deviation from `direction`, from 0 to 1 (any direction)."),
        field("depth", "float?", "null", "Depth in meters."),
        field("color", "color?", "null", "Color of the exposed surface. By default, depends on `effect` and the `surface` of the material."),
        field("roughness", "float?", "null", "Roughness of the exposed surface, from 0 to 1."),
        field("metallic", "float?", "null", "1 if the exposed surface is metal, otherwise 0. By default, 1 for materials with `surface: metal`."),
        field("opacity", "float?", "null", "Opacity, from 0 to 1. Metal is always opaque."),
        count("seed", 0, 4_294_967_295, "0", "Selects another random pattern."),
        field("mask", "asset", "\"\"", "Grayscale texture that covers one repeat. The effect is only visible where it is white."),
    ];
    let mut at = 0;
    while at < fields.len() {
        fields[at].writable = false;
        at += 1;
    }
    fields
};

const SHEER: &[Member] = &[
    field("denier", "float", "0", "Thread weight, for example 15 for sheer tights, 40 for semi-opaque and 100 for opaque ones. 0 uses `coverage`."),
    share("coverage", 100, "1", "Share of the surface that is covered by threads, from 0 to 1."),
];

const SKIN: &[Member] = &[
    field("depth", "float", "0", "Scattering distance of light in meters, for example 0.002 for a face. 0 is off."),
    share("oil", 100, "0", "Strength of the oily highlight, from 0 to 1."),
];

const BRUSHED: &[Member] = &[
    field("angle", "angle", "0deg", "Angle between the scratches and the U direction of the UVs."),
    share("strength", 100, "0", "Strength of the anisotropy, from 0 to 1."),
];

const WET: &[Member] = &[
    field("soaks", "float?", "null", "Water absorption, from 0 for steel to 1 for wool. By default, depends on `surface`."),
];

/// Every component has it, whatever else it is.
const ENABLED: Member = field("enabled", "bool", "true", "Whether it is active.");

const TRANSFORM: &[Member] = &[
    value("position", "vec3", "Position relative to its parent."),
    value("rotation", "vec3", "Pitch, yaw and roll in degrees, as numbers. To rotate by an angle, use `orientation`."),
    value("orientation", "quat", "The rotation as a quaternion, for use with angles, for example `quat.axis_angle(vec3(0, 1, 0), 90deg)`."),
    value("scale", "vec3", ""),
    read_only("forward", "vec3", "The -Z direction, with length 1."),
    read_only("right", "vec3", "The X direction, with length 1."),
    read_only("up", "vec3", "The Y direction, with length 1."),
    read_only("matrix", "mat4", "Position, rotation and scale combined."),
];

const HIT: &[Member] = &[
    read_only("point", "vec3", "World position of the hit."),
    read_only("normal", "vec3", "Surface normal, with length 1."),
    read_only("distance", "float", "Distance from the start in meters."),
    read_only("entity", "Entity", "The entity that was hit."),
    SURFACE,
];

const CONTACT: &[Member] = &[
    read_only("entity", "Entity", "The other entity, or `null` if the contact ended because it no longer exists."),
    read_only("began", "bool", "Whether the contact begins. Off when it ends."),
    read_only("sensor", "bool", "Whether one of the two is a sensor."),
    read_only("point", "vec3", "World position of the contact."),
    read_only("normal", "vec3", "Contact normal, away from the other entity, with length 1."),
    Member { doc: "Surface type of the other entity at that point, for example `metal`, or `null` if unknown.", ..SURFACE },
];

const UNDER: &[Member] = &[
    read_only("name", "text", "Name of the dominant `TerrainLayer3D`. Empty where the base layer has no name."),
    {
        let mut paint = choice("paint", &["base", "red", "green", "blue"], "", "The `paint` of that layer.");
        paint.writable = false;
        paint
    },
    read_only("weight", "float", "Weight of the layer, up to 1."),
    Member { doc: "Surface type of the layer, for example `gravel`, or `null` if unknown.", ..SURFACE },
];

/// The weather as it is now.
const WEATHER: &[Member] = &[
    value("wind", "float", "Current wind strength, from 0 (none) to 1 (gale). Like all values here, changes apply immediately when set."),
    value("wind_direction", "angle", "Current wind direction around the y axis."),
    value("gusts", "float", "Current strength of gusts, from 0 (steady wind) to 1."),
    value("rain", "float", "Current rain, from 0 to 1."),
    value("snow", "float", "Current snowfall, from 0 to 1."),
    value("clouds", "float", "Current cloud cover, from 0 to 1."),
    value("temperature", "float", "Temperature in °C."),
    value("fog", "float", "Current density of ground mist, from 0 to 1."),
    value("thunder", "float", "Current frequency of automatic lightning, from 0 to 1."),
    value("dry_time", "float", "Time in seconds until soaked ground is dry."),
    read_only("wetness", "float", "Wetness of the ground under the open sky, from 0 (dry) to 1 (soaked)."),
    read_only("puddles", "float", "Fill level of puddles, from 0 to 1. Changes more slowly than the wetness of the ground."),
    read_only("snow_depth", "float", "Snow depth on the ground in meters."),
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
        "Changes the weather, for example `weather.change(rain: 0.8, clouds: 1, time: 20s)`. Values that aren't given stay unchanged. Without `time`, the change is immediate. `await` returns `true` when finished, or `false` if something else changed one of the values.",
    ),
    method(
        "lightning",
        &[optional("at", "vec3")],
        "void",
        "Triggers lightning at a position, or at a random position around the camera. At cloud height (about 1000 meters), it stays inside the clouds. Thunder follows with a delay of one second per 343 meters. See `pipeline3d.soft_flashes` for players who are sensitive to flashes.",
    ),
    method(
        "wind_at",
        &[param("place", "vec3")],
        "vec3",
        "Wind at a world position in m/s, including gusts. Walls aren't taken into account.",
    ),
    method(
        "reaches",
        &[param("place", "vec3")],
        "bool",
        "Whether a position is under the open sky, so rain and snow reach it. Moving objects don't count as a roof. Costs one ray cast.",
    ),
];

const PATH_POINTS: Member = {
    let doc = "Control points in local coordinates, from start to end.";
    let mut points = field("points", "list<vec3>", "[(-10, 0, 0), (10, 0, 0)]", doc);
    points.least = 2;
    points
};

const SCATTER_WEIGHTS: Member = {
    let doc = "How often each of the `models` is used compared to the others, for example `[1, 4]`. Models without a value use 1.";
    let mut weights = field("weights", "list<float>", "[]", doc);
    weights.belongs_to = "models";
    weights
};

const PATH_WIDTHS: Member = {
    let doc = "Width at each of the `points` in meters, for example `[4, 2.5]`. Points without a value use `width`.";
    let mut widths = positive("widths", "list<float>", "[]", doc);
    widths.belongs_to = "points";
    widths
};

const WATER: &[Member] = &[
    method(
        "at",
        &[param("place", "vec3")],
        "WaterAt?",
        "The water at a world position, or `null`. Positions above a lake don't count.",
    ),
    method(
        "surface_height",
        &[param("place", "vec3")],
        "float?",
        "Height of the water surface at a position, including waves, as world `y`. Uses the water at the position or the next one below. `null` if there is none.",
    ),
];

const WATER_AT: &[Member] = &[
    read_only("depth", "float", "Distance from the position up to the surface, in meters."),
    read_only("entity", "Entity", "The entity with the `Water3D` or `River3D`."),
];

const WATER_TOUCH: &[Member] = &[
    read_only("entity", "Entity", "The entity with the `Water3D` or `River3D`, or `null` if it no longer exists."),
    read_only("began", "bool", "Whether it entered the water. Off when it left the water."),
    read_only("point", "vec3", "The world position."),
    read_only("speed", "float", "Vertical speed at the surface in m/s, before the water slowed it down."),
];

const IMPACT: &[Member] = &[
    read_only("entity", "Entity", "The entity that hit it, or `null` for an explosion or `shatter`."),
    read_only("point", "vec3", "The world position."),
    read_only("impulse", "float", "Impulse in newton seconds. 0 for parts that fall later because they lost their support."),
    read_only("chunks", "int", "Number of chunks that broke off."),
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
        "Returns the first hit of a ray, based on the last physics step.",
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
        "Returns the first hit of an upright capsule moved along a path.",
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
        "Returns the first hit of a sphere moved along a path.",
    ),
    method(
        "overlap",
        &[param("at", "vec3"), param("radius", "float"), optional("layer", "layers")],
        "list<Entity>",
        "Returns everything that overlaps a sphere.",
    ),
    method(
        "explode",
        &[param("at", "vec3"), param("radius", "float"), param("impulse", "float")],
        "void",
        "Creates an explosion that pushes all bodies within the radius and breaks entities with a `Breakable3D`. `impulse` is the impulse per square meter at the center, in newton seconds. It decreases with the distance, so larger surfaces get more of it.",
    ),
];

const GI: &[&str] = &["auto", "off", "sky", "probes"];
const QUALITIES: &[&str] = &["auto", "performance", "balanced", "quality", "cinematic"];
const FALLS: &[&str] = &["up", "falling", "lying", "rising"];
const BUILDS: &[&str] = &["auto", "slim", "muscular", "heavy", "older"];
const MOVES: &[&str] = &["standing", "moving", "stuck"];
/// The parts of the day, one after the other.
const DAY_PHASES: &[&str] = &["night", "dawn", "day", "dusk"];
const STEPS: &[&str] = &["standing", "moving", "stumbling", "down"];
/// Where on a body something is worn.
pub const GARMENT_SLOTS: [&str; 11] = ["hat", "neck", "under", "skin", "top", "outer", "hands", "waist", "legs", "full", "shoes"];
const SWITCH: &[&str] = &["auto", "on", "off"];

const PIPELINE: &[Member] = &[
    value("soft_motion", "bool", "Whether animated characters use soft motion. Switching off blends back to the plain skinned pose. The initial value comes from the project and defaults to true."),
    value("soft_flashes", "bool", "Fades lightning in and out instead of flashing. Fast flashes can trigger seizures in people with photosensitive epilepsy, so offer this as an option to players."),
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
    choice("mode", &["atmosphere", "color", "none"], "atmosphere", "`atmosphere` depends on the sun, `color` is a single color."),
    field("color", "color", "(0.4, 0.6, 0.9, 1)", "Sky color for `mode: color`."),
    field("intensity", "float", "1", "Brightness of the sky."),
    field("sun_color", "color", "0xffffff", "Color of the sun controlled by `time_of_day`. The atmosphere adds red automatically when it is low."),
    field("sun_intensity", "float", "90000", "Brightness of that sun in lux. 90000 at noon, a few thousand on an overcast day."),
];

const BOUNCED: &[Member] = &[
    choice("mode", GI, "auto", "Method for bounced light. `auto` uses `quality`."),
    field("intensity", "float", "1", "Strength of bounced light."),
    field("ambient_color", "color", "0x000000", "Ambient light color for scenes without bounced light."),
    field("ambient_intensity", "float", "10000", "Ambient light in lux. The sun has 90000."),
];

const FOG: &[Member] = &[
    field("density", "float", "0", "Density of the constant haze of the scene. 0 is off, 0.02 is light haze, 0.2 hides everything beyond 20 meters. `weather.fog` adds the mist of the weather."),
    field("height", "float", "0", "Height up to which the fog has its full `density`."),
    field("falloff", "float", "0.1", "Falloff of the fog above `height`."),
    balance("anisotropy", "0.3", "Scattering direction of light in fog, from -1 (back to the light) to 1 (forward)."),
    field("color", "color", "0xffffff", "Color of the fog."),
    share("shafts", 200, "1", "Strength of light shafts, from 0 (none) to 2. 1 is physically correct for the density of the air."),
];

const WIND: &[Member] = &[
    share("strength", 100, "0", "Wind strength, from 0 (none) to 1 (gale, 17 m/s)."),
    field("direction", "angle", "0deg", "Wind direction around the y axis. `0deg` is along x, `90deg` along z."),
    share("gusts", 100, "1", "Current strength of gusts, from 0 (steady wind) to 1."),
];

const SKY_WEATHER: &[Member] = &[
    share("clouds", 100, "0", "Cloud cover, from 0 to 1. Clouds darken the scene and slow down drying. Rain doesn't add clouds automatically."),
    share("rain", 100, "0", "Rain, from 0 (none) to 1 (cloudburst). Makes surfaces under the open sky wet."),
    share("snow", 100, "0", "Snowfall, from 0 to 1."),
    share("fog", 100, "0", "Mist that the weather adds to the haze of `fog.density`, from 0 (none) to 1 (nothing visible beyond 40 meters). Scripts can change it."),
    share("thunder", 100, "0", "Frequency of automatic lightning, from 0 (none) to 1 (about every 5 seconds around the camera)."),
    field("temperature", "float", "15", "Temperature in °C. Warm air dries surfaces faster, and snow melts above 0."),
    field("dry_time", "float", "180", "Time in seconds until soaked ground is dry, at 20 °C in the sun without wind."),
    share("volume", 100, "1", "Volume of wind, rain and thunder, from 0 to 1."),
];

const EXPOSURE: &[Member] = &[
    choice("mode", &["auto", "manual"], "auto", "`auto` adapts to the brightness of the view, `manual` uses `ev100`."),
    field("ev100", "float", "15", "Exposure value at ISO 100 for `manual`: 15 for full sun, 5 to 8 for a lit room."),
    field("bias", "float", "0", "Exposure compensation in stops. 1 is twice as bright, -1 half as bright."),
    field("speed_up", "float", "3", "Adaptation speed of `auto` when the view gets brighter. 3 reaches most of the change within a second."),
    field("speed_down", "float", "1", "Adaptation speed when the view gets darker. Eyes adapt more slowly in this case."),
    share("histogram_clip", 45, "0.05", "Fraction of the darkest and brightest pixels that `auto` ignores, from 0 to 0.45."),
];

const BLOOM: &[Member] = &[
    field("intensity", "float", "0.3", "Strength of the glow around bright areas. 0 is off."),
    field("threshold", "float", "1", "Minimum brightness for bloom."),
];

const GRADING: &[Member] = &[
    choice("tonemap", &["none", "aces", "agx", "reinhard"], "aces", "The tone mapping curve. `reinhard` only compresses highlights, for manual grading."),
    field("white_temperature", "float", "6500", "White balance in kelvin."),
    balance("white_tint", "0", "Green tint of the white balance, from -1 to 1."),
    field("lift", "vec3", "(0, 0, 0)", "Offset for dark tones in red, green and blue. White stays unchanged."),
    field("gamma", "vec3", "(1, 1, 1)", "Midtones in red, green and blue. Values above 1 are brighter."),
    field("gain", "vec3", "(1, 1, 1)", "Factor for red, green and blue, applied before `tonemap`."),
    field("saturation", "float", "1", "0 is grayscale, 1 is unchanged."),
    field("contrast", "float", "1", "1 is unchanged. Higher values increase the difference between dark and bright."),
    field("lut", "asset", "\"\"", "A color lookup table for the final image, as a `.cube` file."),
    share("lut_intensity", 100, "1", "Strength of the lookup table, from 0 to 1."),
    share("storm_response", 100, "0.5", "How much clouds and rain desaturate and cool the colors, from 0 to 1."),
];

/// The same fields for every soft part of a `SoftMotion3D`. Only the usual support isn't the same.
const fn soft_region(cover: &'static str, what: &'static str) -> [Member; 9] {
    [
        share("amount", 300, "1", "Strength of this part, from 0 (firm) to 3. Multiplied by the `amount` of the component."),
        worked_out("stiffness", "float?", "Oscillation frequency in hertz, 1 to 20. Higher values are stiffer. If not set, `build` decides."),
        worked_out("damping", "float?", "Damping ratio, 0.05 to 1. With 1 it doesn't overshoot. If not set, the measured value is used."),
        worked_out("limit", "float?", "Maximum displacement in meters. If not set, `build` and the size of the model decide."),
        worked_out("mass", "float?", "Mass in kilograms. More mass oscillates slower and further. If not set, it is computed from the mesh."),
        share("gravity", 200, "1", "How far it sags to another side when the body bends or lies down, from 0 to 2."),
        share("cover", 100, cover, what),
        share("left", 200, "1", "Strength on the left side, from 0 to 2."),
        share("right", 200, "1", "Strength on the right side, from 0 to 2."),
    ]
}
const SOFT_REGION: &[Member] = &soft_region("0", "How firmly clothes or armor hold it, from 0 to 1. With 1 it doesn't move.");
const SOFT_CHEST: &[Member] =
    &soft_region("0.5", "Support by clothes, from 0 (none) to 1 (doesn't move). 0.5 is an everyday bra, 0.63 a sports bra.");

/// The same fields for every region of a `Hair3D`.
const HAIR_REGION: &[Member] = &[
    share("density", 200, "1", "Amount of hair in this region, from 0 to 2. Multiplied by the `density` of the component."),
    share("length", 150, "1", "Length in this region, from 0.1 to 1.5. Multiplied by the `length` of the component. Hair tied into a ponytail can't be longer than in the file."),
];

/// Of the component `Environment3D` and of the root `environment`, which is the one of the scene.
const ENVIRONMENT: &[Member] = &[
    ENABLED,
    field("time_of_day", "float?", "null", "Time of day in hours, 0 to 24. Controls position and brightness of sun, moon and stars. If not set, the `DirectionalLight3D` of the scene is the sun."),
    field("day_length", "float", "0", "Length of a day in seconds. With 0, `time_of_day` doesn't change."),
    Member { ty: "choice?", ..read_only_choice("day_phase", DAY_PHASES, "The current phase of the day, or `null` without `time_of_day`. `on_day_phase` is called on each change.") },
    method(
        "blend_to",
        &[param("preset", "asset"), optional("time", "duration")],
        "Task<bool>",
        "Blends to a preset of the project, for example `environment.blend_to(environments.storm, time: 20s)` for the file `storm.environment.hor`. Values that aren't in the preset stay unchanged. Without `time`, the change is immediate. `await` returns `true` when finished. Values set during the blend are kept.",
    ),
    group("sky", "Environment3D.sky", SKY, "The sky and its light."),
    group("gi", "Environment3D.gi", BOUNCED, "Global illumination: bounced and ambient light."),
    group("fog", "Environment3D.fog", FOG, "Volumetric fog in the whole scene."),
    group("wind", "Environment3D.wind", WIND, "Wind for plants, smoke, light bodies, water and rain."),
    group("weather", "Environment3D.weather", SKY_WEATHER, "Clouds, rain, snow, mist and thunder. Makes surfaces wet and adds drops to the camera."),
    group("exposure", "Environment3D.exposure", EXPOSURE, "Exposure of the camera."),
    group("bloom", "Environment3D.bloom", BLOOM, "Glow around bright areas."),
    group("grading", "Environment3D.grading", GRADING, "Color grading of the final image."),
    choice(
        "quality",
        QUALITIES,
        "auto",
        "Rendering quality. `auto` selects it for the GPU. The other fields override it, and `pipeline3d.set_preset` overrides all of them.",
    ),
    choice("shadows", QUALITIES, "auto", "Shadow quality. `auto` uses the quality of the scene."),
    choice("textures", QUALITIES, "auto", "Texture quality. `auto` uses the quality of the scene."),
    choice("foliage", QUALITIES, "auto", "Plant density for grass and painted plants. `auto` uses the quality of the scene. Plants of a lower quality have the same positions in a higher one."),
    field("foliage_amount", "float", "1", "Factor for the plant density. `0.5` is half, `0` only keeps kinds with `scales_with_quality: false`."),
    choice("ambient_occlusion", SWITCH, "auto", "Ambient occlusion: darkens corners and gaps. `auto` uses `quality`."),
    choice("reflections", SWITCH, "auto", "Reflections on smooth surfaces. If off, only probes and the sky are reflected. `auto` uses `quality`."),
    choice("contact_shadows", SWITCH, "auto", "Short screen-space shadows from visible surfaces and leaves."),
    choice("ray_shadows", SWITCH, "auto", "Trace sunlight against nearby opaque meshes on supported devices."),
    choice("ray_local_shadows", SWITCH, "auto", "Trace soft shadows for nearby point and spot lights with shadows enabled."),
    choice("ray_occlusion", SWITCH, "auto", "Trace nearby opaque surfaces for ambient occlusion, falling back to screen depth."),
    choice("ray_reflections", SWITCH, "auto", "Trace reflected rays outside the image. Requires reflections."),
    choice("rtxgi", SWITCH, "auto", "Cache diffuse bounce light with NVIDIA RTXGI where available."),
    choice(
        "upscaling",
        &[
            "auto", "native", "dlaa", "dlss_quality", "dlss_balanced", "dlss_performance", "dlss_ultra_performance",
            "nis_sharpen", "nis_quality", "nis_performance",
            "metalfx_quality", "metalfx_performance", "metalfx_denoised", "metalfx_denoised_performance",
            "metalfx_spatial", "metalfx_spatial_performance",
        ],
        "auto",
        "How to reconstruct the output image. DLAA runs at native resolution.",
    ),
    choice("ray_reconstruction", SWITCH, "auto", "Use the neural ray reconstruction model in place of ordinary DLSS."),
    choice("dlss_model", &["auto", "j", "k", "l", "m"], "auto", "Model for Super Resolution and DLAA."),
    choice("ray_model", &["auto", "d", "e", "f"], "auto", "Model for Ray Reconstruction."),
    worked_out("nis_sharpness", "float?", "NVIDIA Image Scaling sharpening, from zero to one."),
    worked_out("dynamic_vibrance", "float?", "RTX Dynamic Vibrance intensity after tone mapping. Zero disables it."),
    worked_out("saturation_boost", "float?", "Extra saturation from Dynamic Vibrance, from zero to one."),
    worked_out("ray_distance", "float?", "Radius of the ray scene in meters."),
    Member { whole: (0, MOST), ..worked_out("ray_geometry_mib", "int?", "Budget for ray geometry in MiB.") },
    Member { whole: (0, MOST), ..worked_out("ray_cache_mib", "int?", "Radiance cache budget in MiB.") },
    Member { whole: (0, MOST), ..worked_out("ray_history", "int?", "Number of frames to keep indirect light.") },
    worked_out("ray_scene_scale", "float?", "Spatial resolution of the radiance cache."),
    field("antialiasing", "bool", "true", "Antialiasing."),
    worked_out("lod_error", "float?", "Maximum LOD error of meshes in pixels. If not set, `quality` decides."),
    Member { whole: (0, MOST), ..worked_out("triangle_budget", "int?", "Maximum number of triangles. If not set, `quality` decides.") },
    worked_out("lod_distance", "float?", "Distance in meters from which the mesh LOD is reduced. If not set, `quality` decides."),
];

const SHADOWS: &str = "Whether it casts shadows.";
const CANDELA: &str = "Candela.";

pub static D3: EngineSchema = EngineSchema {
    components: &[
        Component {
            name: "Mesh3D",
            doc: "A mesh from a `.glb`, `.gltf` or `.obj` file.",
            members: &[
                ENABLED,
                field("asset", "asset", "\"\"", "The mesh file."),
                choice(
                    "cast_shadows",
                    &["on", "off", "only"],
                    "on",
                    "Whether it casts shadows. `only` casts shadows without drawing the mesh in cameras, reflections, or light probes.",
                ),
                field("visible", "bool", "true", "Whether it is visible."),
                field("lod_bias", "float", "0", "LOD bias in powers of two. 1 allows twice the error, -1 half of it."),
                field("tint", "color", "0xffffff", "Color multiplied with its materials."),
                choice(
                    "wind",
                    &["none", "grass", "bush", "tree"],
                    "none",
                    "Movement in the `wind` of the `Environment3D`: like grass, a bush, or a tree with a stiff trunk. Its y axis must point up. No movement at a wind `strength` of 0.",
                ),
                field("sway", "float", "1", "Strength of the movement in the `wind`, from 0 to 4. 1 is normal."),
            ],
        },
        Component {
            name: "Animator3D",
            doc: "Plays animations of the model in the mesh of the same entity.",
            members: &[
                ENABLED,
                field(
                    "clip",
                    "text",
                    "\"\"",
                    "Name of the animation in the model file. An unknown name shows the rest pose. Setting it changes the animation immediately.",
                ),
                field("speed", "float", "1", "1 is the original speed, 2 is twice as fast, negative values play backwards."),
                field(
                    "loop",
                    "bool",
                    "true",
                    "Repeats the animation. If off, it keeps the last pose and calls `on_finished`.",
                ),
                field("playing", "bool", "true", "If off, the current pose is held."),
                value("time", "float", "Time since the start of the animation in seconds. Set it to seek, `0` to restart."),
                method(
                    "play",
                    &[param("clip", "text"), optional("fade", "duration"), optional("sync", "bool")],
                    "void",
                    "Changes the animation. Has no effect if it is already playing, so it can be called in every tick. Blends within `fade`, or changes immediately without it. With `sync`, the new animation continues at the same point of the cycle, for example from walking to running.",
                ),
                method("stop", &[], "void", "Pauses at the current pose. Resume with `playing = true`."),
                method(
                    "animation_event",
                    &[param("name", "text")],
                    "Task<bool>",
                    "Waits for an event of an animation, for example `await guard.animator.animation_event(\"arm_up\")`. Events are named times of a clip, listed in `figure.clips.hor` for `figure.glb`. Returns `false` if the event can no longer occur because another animation started or the entity was removed.",
                ),
                field("blend", "text", "\"\"", "A second animation blended with the first and kept in step with it, for example running with walking. Both should start with the same foot. `play` clears it."),
                share("blend_weight", 100, "0", "Weight of `blend`, from 0 to 1."),
                field("root_motion", "bool", "false", "For animations that move away from their start: keeps the model at its entity and reports the movement in `root_motion_delta`."),
                read_only("root_motion_delta", "vec3", "Ground movement of the animation in the last tick in meters, relative to its entity. Requires `root_motion`."),
                method(
                    "play_layer",
                    &[param("bone", "text"), param("clip", "text"), optional("fade", "duration"), optional("loop", "bool")],
                    "void",
                    "Plays an animation on a bone and its children over the main animation, for example waving while walking. Without `loop`, it ends automatically and calls `on_finished`.",
                ),
                method("stop_layer", &[param("bone", "text"), optional("fade", "duration")], "void", "Ends the animation started by `play_layer` within `fade`."),
                method("rotate_bone", &[param("bone", "text"), param("by", "quat")], "void", "Rotates a bone in addition to the animation, around the axes of the model: X to its right, Y up. Stays until the next `rotate_bone` or `release_bone`."),
                method(
                    "look_at",
                    &[param("bone", "text"), param("place", "vec3"), optional("weight", "float")],
                    "void",
                    "Rotates a bone, for example the head, towards a world position within natural limits. `weight` is 0 to 1. Call it again when the position changes.",
                ),
                method(
                    "ik_to",
                    &[param("bone", "text"), param("place", "vec3"), optional("ik_weight", "float")],
                    "void",
                    "Holds a bone, for example a hand, at a world position. The two bones above it bend accordingly. Call it again when the position changes.",
                ),
                method("release_bone", &[param("bone", "text")], "void", "Ends `rotate_bone`, `look_at` and `ik_to` of a bone, with a short blend."),
                read_only("shape_names", "list<text>", "Names of the shape keys in the current model, in the order of `shape_weights`."),
                read_only("shape_weights", "list<float>", "Current weights of the named shape keys, after animation and overrides."),
                method(
                    "set_shape_weight", &[param("name", "text"), param("weight", "float")], "void",
                    "Overrides a shape key by its name in the model. The value can be negative or greater than one. An unknown name is reported without changing any weights.",
                ),
                method(
                    "clear_shape_weight", &[param("name", "text")], "void",
                    "Returns a named shape key to its animated value or the default from the model.",
                ),
            ],
        },
        Component {
            name: "FootPlacement3D",
            doc: "Places the feet of the animated model on the ground, for example on stairs and slopes. Also smooths the steps of the `CharacterBody3D` above it.",
            members: &[
                ENABLED,
                field("left", "text", "\"\"", "Name of the left ankle bone in the model file. By default, common names are searched, for example `LeftFoot` or `foot_l`."),
                field("right", "text", "\"\"", "Name of the right ankle bone."),
                field("max_offset", "float", "0.4", "Search distance for the ground above and below its own height, in meters."),
                field("speed", "float", "15", "Speed at which a foot adapts to the ground. Half the value takes twice as long."),
                share("slope_weight", 100, "1", "How much a foot is aligned with slopes, from 0 to 1."),
                field("layer", "layers", "all", "Collision layers of the ground."),
            ],
        },
        Component {
            name: "SoftMotion3D",
            doc: "Adjusts the secondary motion of a character: follow-through of trunk, head and arms, landing, breathing, soft tissue, hair and skirts. Every `Mesh3D` with an `Animator3D` and a known skeleton has it by default, so add this only to change it. Feet and aim stay exact.",
            members: &[
                ENABLED,
                share("amount", 200, "1", "Strength of all of it, from 0 to 2. With 0 only the clips move the model."),
                share("follow", 200, "1", "How far head, trunk and arms lag behind, how far the trunk leans when starting, stopping and turning, and how far the knees bend on landing. From 0 to 2."),
                share("breathing", 200, "1", "Depth of breathing, from 0 to 2."),
                field("breaths", "float", "15", "Breaths per minute at rest. Up to 2.4 times as many after running."),
                share("weight_shift", 200, "1", "How far a standing character shifts its weight between its legs, from 0 to 2."),
                share("tension", 100, "0.5", "How much muscles tighten while running and jumping, from 0 to 1."),
                choice("build", BUILDS, "auto", "Body type. Sets how far soft tissue moves and how fast it oscillates. `auto` uses the waist of the model to tell `slim` from `heavy`."),
                group("chest", "SoftMotion3D.chest", SOFT_CHEST, "Soft tissue of the chest."),
                group("belly", "SoftMotion3D.belly", SOFT_REGION, "Soft tissue of the belly."),
                group("buttocks", "SoftMotion3D.buttocks", SOFT_REGION, "Soft tissue of the buttocks."),
                group("thighs", "SoftMotion3D.thighs", SOFT_REGION, "Soft tissue of the thighs."),
                group("calves", "SoftMotion3D.calves", SOFT_REGION, "Soft tissue of the calves."),
                group("arms", "SoftMotion3D.arms", SOFT_REGION, "Soft tissue of the upper arms."),
                group("cheeks", "SoftMotion3D.cheeks", SOFT_REGION, "Soft tissue of the cheeks."),
                group("neck", "SoftMotion3D.neck", SOFT_REGION, "Skin below the neck of an animal."),
            ],
        },
        Component {
            name: "Ragdoll3D",
            doc: "Turns the model into a ragdoll that falls, starting with the pose and speed of the `Animator3D`. A `CharacterBody3D` on the entity or above it follows on the ground.",
            members: &[
                ENABLED,
                field("active", "bool", "false", "Whether the ragdoll is active. If off, the animation takes over from the current pose."),
                field("fade", "float", "0.4", "Blend time to the animation in seconds."),
                field("up_from_back", "text", "\"\"", "The clip for getting up from the back. Its first frame must show the figure on its back. Without a clip, the animation takes over immediately."),
                field("up_from_front", "text", "\"\"", "The clip for getting up from the front."),
                field("mass", "float", "70", "Total mass in kilograms."),
                share("motor_strength", 100, "0", "How strongly it keeps the pose of its animation while falling, from 0 (limp) to 1 (stiff)."),
                share("settle_strength", 100, "0.25", "How strongly it holds its last pose at the start, from 0 to 1. Fades within `settle_time` seconds, so the figure collapses at the knees and hips."),
                field("settle_time", "float", "0.5", "Time in seconds until its muscles have relaxed."),
                share("brace_strength", 100, "0.2", "How strongly it reaches for the ground with its arms while falling, from 0 to 1."),
                field("buckle_strength", "float", "0.2", "How strongly knees and hips bend when it collapses while standing. With 0 it falls stiffly, with 1 the legs fold so fast that the feet leave the ground."),
                field("damping", "float", "8", "Damping of the joints. Lower values make arms and legs swing more."),
                field("max_angular_velocity", "float", "10", "Maximum angular speed of a limb at the start, in radians per second. The clip may have been faster."),
                field("friction", "float", "0.6", "Friction with the ground. 0 is like ice."),
                field("layer", "layers", "[1]", "Collision layers of its parts while the ragdoll is active."),
                field("mask", "layers", "all", "The layers its parts collide with."),
                read_only_choice("state", FALLS, "The current state. `up` is animated, `falling` is active, `lying` is active and at rest, `rising` plays one of the clips for getting up. The character moves with that clip."),
                read_only("face_up", "bool", "Whether it lies on its back, to select the clip for getting up."),
                method(
                    "apply_impulse",
                    &[param("impulse", "vec3"), optional("at", "vec3")],
                    "void",
                    "Applies an impulse at a world position, for example of a shot, or at its center. Parts near that position are affected most. Only has an effect while the ragdoll is active.",
                ),
            ],
        },
        Component {
            name: "Locomotion3D",
            doc: "Controls a walking figure: selects clips for the actual movement of its `CharacterBody3D`, rotates the model, keeps balance when pushed and runs orders, for example `walk_to`. Belongs on the entity of the `CharacterBody3D`, with the model on the same entity or below it. A script only has to set the `velocity` of the body.",
            members: &[
                ENABLED,
                field("idle_clip", "text", "\"\"", "The clip for standing. If this or another clip field is empty, common names are searched, for example `Idle` or `Idle_Loop`. Speed and direction are read from the foot movement."),
                field("walk_clip", "text", "\"\"", "The clip for walking forward."),
                field("run_clip", "text", "\"\"", "The clip for running."),
                field("sprint_clip", "text", "\"\"", "The clip for sprinting."),
                field("walk_back_clip", "text", "\"\"", "The clip for walking backward. By default, the clip for walking forward is played in reverse."),
                field("step_left_clip", "text", "\"\"", "The clip for walking left while facing forward. By default, only the legs turn into the direction of movement."),
                field("step_right_clip", "text", "\"\"", "The clip for walking right while facing forward."),
                field("crouch_clip", "text", "\"\"", "The clip for standing crouched."),
                field("crouch_walk_clip", "text", "\"\"", "The clip for walking crouched."),
                field("jump_clip", "text", "\"\"", "The clip for jumping up."),
                field("fall_clip", "text", "\"\"", "The clip for falling."),
                positive("walk_speed", "float", "1.5", "Speed of `walk_to` in m/s."),
                positive("run_speed", "float", "4.5", "Speed of `run_to` in m/s."),
                positive("acceleration", "float", "10", "Acceleration and deceleration in m/s²."),
                field("turn_speed", "angle", "540deg", "Maximum turning speed towards its direction or target. With `0deg`, a script controls the rotation."),
                share("balance", 100, "0.5", "Balance when pushed, from 0 (falls when a step would be needed) to 1."),
                field("can_trip", "bool", "false", "Whether it can trip over loose objects. It steps over the edges of curbs, except when sprinting, or when running after a turn or while looking elsewhere. Never on stairs and slopes."),
                field("crouching", "bool", "false", "Whether it is crouched."),
                read_only_choice("state", STEPS, "The current state. `standing` includes turning in place. `moving` includes jumps and movement by orders, scripts or pushes. `stumbling` takes steps to keep its balance. `down` is lying or getting up, see `state` of its `Ragdoll3D`. Use `running` of its task to check whether an order is still active."),
                method(
                    "walk_to",
                    &[param("place", "place"), optional("facing", "place"), optional("within", "float")],
                    "Task<bool>",
                    "Moves in a straight line to a world position or an entity, following it if it moves, until it is at most `within` meters away. The default is 0.1, or 1 for an entity with a `CharacterBody3D`. Looks at `facing`, or in the direction of movement. `await` returns `true` on arrival, or `false` if it is blocked for a second, falls, the target is removed or another order starts.",
                ),
                method(
                    "run_to",
                    &[param("place", "place"), optional("facing", "place"), optional("within", "float")],
                    "Task<bool>",
                    "Same as `walk_to`, at `run_speed`.",
                ),
                method(
                    "turn_to",
                    &[param("place", "place"), optional("time", "duration")],
                    "Task<bool>",
                    "Turns in place towards a world position or an entity. `time` is the duration.",
                ),
                method(
                    "play",
                    &[param("clip", "text"), optional("fade", "duration")],
                    "Task<bool>",
                    "Plays a clip of the model once, blending within `fade`. `await` waits for its end.",
                ),
                method(
                    "animation_event",
                    &[param("name", "text")],
                    "Task<bool>",
                    "Waits for an event of the current animation, for example `await guard.animation_event(\"arm_up\")` after `guard.play(\"Shout\")`. Same as `animation_event` of the `Animator3D`, including when it returns `false`.",
                ),
                method(
                    "stumble",
                    &[param("toward", "place"), optional("strength", "float")],
                    "Task<bool>",
                    "Loses its balance towards a position and catches itself with a few steps. Only the direction matters. `strength` is 0 to 1, where 1 is just before falling. The default is 0.5.",
                ),
                method(
                    "trip",
                    &[optional("toward", "place")],
                    "Task<bool>",
                    "Trips without an obstacle. A walking figure catches itself with a few steps, a running one continues bent over, and a standing one stumbles towards a position or forward.",
                ),
                method("fall", &[], "Task<bool>", "Falls over if its model has a `Ragdoll3D`. `await` waits until it is lying."),
                method("get_up", &[], "Task<bool>", "Gets up. `await` waits until it is standing."),
                method("stop", &[], "void", "Cancels the current order and stands still."),
                method("face", &[optional("place", "place")], "void", "Keeps the body turned towards a position or an entity, also while moving. Without an argument, it faces its direction of movement again."),
                method("look_at", &[optional("place", "place")], "void", "Same as `face`, but only for the head, within natural limits. Looks at the face of an entity with a head."),
                method("apply_impulse", &[param("impulse", "vec3"), optional("at", "vec3")], "void", "Applies an impulse in newton seconds at a world position or at the chest. The figure sways, takes a few steps, or falls if its model has a `Ragdoll3D`, depending on `balance` and the `mass` of the `Ragdoll3D`."),
            ],
        },
        Component {
            name: "Hair3D",
            doc: "Hair as strands on the head of a figure, on the entity with its `Mesh3D` and `Animator3D`. Replaces the hair cards of the model up to about 30 m from the camera. With the quality `performance` and in browsers, the hair cards are drawn.",
            members: &[
                ENABLED,
                field("groom", "asset", "\"\"", "The `.groom` file made for the model, for example `models/figure.groom`. It names the bones that the strands follow."),
                field("color", "color", "0x3c2e25", "Color of the hair in neutral light, near the roots."),
                field("tip_color", "color", "0x544032", "Color of the hair in neutral light, toward the tips."),
                share("root_darkness", 100, "0.35", "How much darker the hair is where it leaves the scalp, from 0 to 1. The painted scalp of the model takes the same color."),
                share("variation", 100, "0.3", "Difference in color from strand to strand, from 0 to 1."),
                share("gloss", 100, "0.5", "Gloss, from 0 (dull) to 1 (narrow, bright highlights)."),
                share("density", 200, "1", "Amount of hair, from 0 to 2. Up to 1, it is the fraction of the strands in the file. Above 1, the strands are wider."),
                share("length", 150, "1", "Length relative to the file, from 0.1 to 1.5. Hair tied into a ponytail keeps its length."),
                field("thickness", "float", "0.12", "Thickness of a strand at the root in millimeters."),
                field("tip_thickness", "float", "0.05", "Thickness of a strand at the tip in millimeters."),
                share("clumping", 100, "0", "How much strands join into locks toward the tips, from 0 (as in the file) to 1."),
                share("wave", 100, "0", "Strength of waves or curls, from 0 (as in the file) to 1."),
                field("wave_length", "float", "0.08", "Distance between two waves in meters, from 0.02 to 1. Short waves are curls."),
                share("frizz", 100, "0", "How far single strands stand off, from 0 to 1."),
                group("fringe", "Hair3D.fringe", HAIR_REGION, "Hair beside or over the face and the short hairs above the forehead."),
                group("crown", "Hair3D.crown", HAIR_REGION, "Hair on top of the head."),
                group("sides", "Hair3D.sides", HAIR_REGION, "Hair above and behind the ears."),
                group("nape", "Hair3D.nape", HAIR_REGION, "Hair at the back of the neck."),
                group("tail", "Hair3D.tail", HAIR_REGION, "The ponytail or braid: hair that hangs from bones of its own."),
            ],
        },
        Component {
            name: "Garment3D",
            doc: "A garment on a figure, on the entity with its `Mesh3D` and `Animator3D`. A figure has one for each garment. If two use the same slot and layer, the last one is worn.",
            members: &[
                ENABLED,
                field("garment", "asset", "\"\"", "The garment, for example `clothes/jacket.garment.hor`. The file names the model, the slot and the material. It can set a layer from 0 to 9."),
                field("tint", "color", "0xffffff", "Color multiplied with that of the fabric."),
                field("denier", "float", "0", "Density of a sheer fabric, from 5 to 100. 0 uses the value of the material."),
                share("wear", 100, "1", "How worn the garment is, from 0 (new) to 1. Multiplied with `wear.amount` of the material."),
            ],
        },
        Component {
            name: "Outfit3D",
            doc: "Lets scripts change the clothes of a figure, on the entity with its `Mesh3D` and `Animator3D`.",
            members: &[
                ENABLED,
                field("hide_covered", "bool", "true", "Whether the parts of the body that the clothes cover are not drawn, so they can't come through the clothes."),
                method(
                    "wear",
                    &[param("garment", "asset"), optional("tint", "color"), optional("denier", "float")],
                    "void",
                    "Puts on a garment, for example `me.outfit.wear(garments.jacket, tint: 0x443322)`. Replaces what is worn in the same slot and layer. A garment in the slot `full` also replaces `top` and `legs`.",
                ),
                method("take_off", &[one_of("slot", &GARMENT_SLOTS)], "void", "Takes off all garments in a slot, on every layer."),
            ],
        },
        Component {
            name: "BoneAttachment3D",
            doc: "Attaches its entity to a bone of the model on a parent entity, for example a hat to the head.",
            members: &[
                ENABLED,
                field(
                    "bone",
                    "text",
                    "\"\"",
                    "Name of the bone in the model file. If it isn't found, the entity doesn't move.",
                ),
            ],
        },
        Component {
            name: "PrototypeBlock3D",
            doc: "A simple shape for prototypes. Fields that a shape doesn't use are ignored.",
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
                field("size", "vec3", "(1, 1, 1)", "Size along X, Y and Z in meters."),
                field("material", "text", "\"putty\"", "`slate`, `putty`, `orange`, `red`, `blue` or `glass`."),
                field("collision", "bool", "true", "Whether it has a static collider."),
                surface("Surface type for footstep sounds and the look in rain. `auto` uses words in the names of its material, tag and entity."),
                count("steps", 0, MOST, "8", "Number of steps for stairs."),
                field(
                    "open_below",
                    "bool",
                    "false",
                    "Stairs with free space below, for stacked flights. If off, they are solid down to the ground.",
                ),
                count("sides", 0, MOST, "32", "Number of segments for round shapes."),
                field(
                    "thickness",
                    "float",
                    "0.3",
                    "Wall thickness of an archway, room or corridor, and height of the base and capital of a pillar.",
                ),
                field(
                    "opening",
                    "vec4",
                    "(0, 0, 1, 2)",
                    "x, y, width and height of an opening, from the center of the wall's bottom edge.",
                ),
                field("opening_back", "vec4", "(0, 0, 0, 0)", "The opening in the back wall of a room. None if the width is 0."),
                field("opening_left", "vec4", "(0, 0, 0, 0)", "The opening in the left wall."),
                field("opening_right", "vec4", "(0, 0, 0, 0)", "The opening in the right wall."),
                field(
                    "opening_floor",
                    "vec4",
                    "(0, 0, 0, 0)",
                    "The opening in the floor. x is measured from the center, y from the front wall to the back.",
                ),
                field("opening_ceiling", "vec4", "(0, 0, 0, 0)", "The opening in the ceiling, measured like in the floor."),
                field("angle", "angle", "90deg", "Angle of curved stairs."),
                field("radius", "float", "1", "Inner radius of curved stairs."),
                choice(
                    "csg",
                    &["none", "subtract", "union"],
                    "none",
                    "How it is combined with overlapping blocks.",
                ),
            ],
        },
        Component {
            name: "Material3D",
            doc: "Replaces a material of the mesh on the same entity.",
            members: &[
                ENABLED,
                field("slot", "text", "\"\"", "Name of the material slot to replace. Empty for the first one."),
                field("material", "asset", "\"\"", "Material file, for example `materials/brick.material.hor`. Fields that are set here override those of the file."),
                surface("Surface type for mass, friction, footstep sounds and the look in rain. `auto` uses words in names."),
                field("base_color", "color", "0xffffff", "Base color, or the reflection color of a metal."),
                field("metallic", "float", "0", "0 for paint, wood or stone, 1 for bare metal."),
                field("roughness", "float", "0.6", "0 is smooth, 1 is rough."),
                field("normal_strength", "float", "1", "Strength of `maps.normal`. 0 is flat."),
                field("occlusion", "float", "1", "Strength of the occlusion texture. 0 is off."),
                field("translucency", "float", "0", "Light that shines through thin material, for example leaves, paper or cloth."),
                field("alpha_cutout", "float", "0", "Alpha threshold. 0 turns the alpha test off."),
                field("two_sided", "bool", "false", "Whether back faces are visible."),
                field("unlit", "bool", "false", "Shows the color without light or shadow."),
                field("uv_scale", "vec2", "(1, 1)", "Tiling of the textures over the UVs of the mesh."),
                field("tile_size", "float", "0", "Size of one texture repeat in meters. Projects the textures from three sides, so the mesh doesn't need UVs. 0 uses the UVs."),
                field("model_maps", "bool", "false", "Keeps the textures of the model where none are set here. All other values are taken from here, so leaves still require `alpha_cutout` and `two_sided`."),
                group("maps", "Material3D.maps", MAPS, "Textures."),
                group("displacement", "Material3D.displacement", DISPLACEMENT, "Depth from the height map."),
                group("emission", "Material3D.emission", EMISSION, "Emitted light."),
                group("coat", "Material3D.coat", COAT, "Clear coat, for example on car paint."),
                group("glass", "Material3D.glass", GLASS, "Transparency and refraction."),
                group("detail", "Material3D.detail", DETAIL, "Fine textures that are visible up close."),
                group("layer", "Material3D.layer", LAYER, "A second material on top, for example snow, mud or worn edges."),
                group("fabric", "Material3D.fabric", FABRIC, "Threads and fuzz of cloth."),
                group("sheer", "Material3D.sheer", SHEER, "Transparency of thin fabric. Applies where the material is a `layer` on another one, for example tights on skin."),
                group("skin", "Material3D.skin", SKIN, "Subsurface scattering and oil of skin."),
                group("brushed", "Material3D.brushed", BRUSHED, "Stretched highlights of brushed metal."),
                group("weather", "Material3D.weather", WET, "Behavior in rain."),
                group("wear", "Material3D.wear", WEAR, "Scratches, rust, cracks and other wear."),
            ],
        },
        Component {
            name: "Terrain3D",
            doc: "Terrain with up to four materials, each a `TerrainLayer3D` on the same entity. Layers blend by height, so sand and grass fill the joints between stones first. Covers the mesh of the entity, or is a sculpted terrain of its own, see `heights`.",
            members: &[
                ENABLED,
                field("slot", "text", "\"\"", "Name of the material slot that shows the terrain. Empty for the first one."),
                field(
                    "mask",
                    "asset",
                    "\"\"",
                    "Texture with the layer weights: red, green and blue for the layers with these names, black for the base. X is right, Z is down.",
                ),
                field(
                    "size",
                    "vec2",
                    "(20, 20)",
                    "Size of the mask along x and z of the entity, in meters. Rotates with the entity, but isn't scaled with it. With `heights`, also the size of the terrain.",
                ),
                field(
                    "center",
                    "vec2",
                    "(0, 0)",
                    "Offset of the mask's center from the entity along x and z, in meters. Allows several pieces to share one mask.",
                ),
                share("sharpness", 100, "0.7", "Sharpness of the edge between two layers, from 0 (soft) to 1."),
                field(
                    "vertex_colors",
                    "bool",
                    "false",
                    "Uses vertex colors instead of the mask, for models painted in another program.",
                ),
                field(
                    "heights",
                    "asset",
                    "\"\"",
                    "Folder with the heights of a sculpted terrain, for example `terrain/Island`. The terrain has its own collisions and requires no mesh. It is flat if the folder has no file.",
                ),
                field("cell", "float", "0.5", "Distance between two heights in meters. Smaller values show more detail and are slower."),
                field("base_locked", "bool", "false", "Prevents sculpting the base in Hex. A layer can still be sculpted."),
                method(
                    "under",
                    &[param("place", "vec3")],
                    "GroundUnder?",
                    "The layer at a world position, for example for footstep sounds at `hit.point`. `null` until the mask is loaded.",
                ),
            ],
        },
        Component {
            name: "TerrainEditLayer3D",
            doc: "`TerrainEditLayer3D` holds height differences for the sculpted `Terrain3D` on the same entity. `TerrainLayer3D` holds a surface material. Up to eight edit layers are summed before rivers, roads and holes are applied.",
            members: &[
                ENABLED,
                field("heights", "asset", "\"\"", "Folder with height differences in meters at the terrain's grid spacing."),
                share("strength", 100, "1", "How much of the height difference to add, from 0 to 1. Set the strength before publishing a web build, which uses terrain geometry cooked at publish time."),
                field("locked", "bool", "false", "Prevents sculpting the layer in Hex."),
            ],
        },
        Component {
            name: "TerrainLayer3D",
            doc: "A layer of the `Terrain3D` on the same entity. An entity can have several.",
            members: &[
                ENABLED,
                choice(
                    "paint",
                    &["base", "red", "green", "blue"],
                    "base",
                    "Where the layer is used: the base where nothing is painted, the others where the mask has their color. If two layers use the same one, the first applies.",
                ),
                surface("Surface type for footstep sounds and the look in rain. `auto` uses words in its name, for example `gravel`."),
                field("base_color", "color", "0xffffff", "Factor for its texture."),
                field("roughness", "float", "1", "0 is smooth, 1 is rough."),
                field("normal_strength", "float", "1", "Strength of the normal map."),
                field("tile_size", "float", "2", "Size of one texture repeat in meters."),
                field("height", "float", "1", "Influence of its height where it meets another layer. 0 is flat."),
                field(
                    "variation",
                    "float",
                    "1",
                    "Large-scale variation of brightness and hue that hides texture repeats. 0 is off.",
                ),
                field(
                    "slope_min",
                    "angle",
                    "0deg",
                    "Also uses the layer on base ground steeper than this angle, for example `35deg` for rock. `0deg` only uses it where it is painted.",
                ),
                field(
                    "altitude_min",
                    "float",
                    "0",
                    "Also uses the layer on base ground above this height of the world in meters, for example `80` for snow. With `slope_min`, both must apply. `0` for both altitudes turns the rule off.",
                ),
                field(
                    "altitude_max",
                    "float",
                    "0",
                    "Highest ground for the rule of `altitude_min` in meters, for example `2` for a beach. There is no upper limit if it is below `altitude_min`.",
                ),
                field(
                    "scatter",
                    "bool",
                    "true",
                    "Offsets the texture in patches to hide repeats. Turn it off for regular patterns, for example cobbles or planks.",
                ),
                count("variants", 1, 4, "1", "Number of images in each texture, 1 or 4. With 4, each texture holds 2 x 2 variants of the ground, which are mixed in patches. The top left one covers about half of the ground. Each variant needs a border of 1/64 of its width that continues its opposite edge. Projected from above, so not suitable for steep rock."),
                field("base_color_map", "asset", "\"\"", "Color texture."),
                field("normal_map", "asset", "\"\"", "Normal map."),
                field("orm_map", "asset", "\"\"", "Occlusion in red, roughness in green and metallic in blue."),
                field(
                    "height_map",
                    "asset",
                    "\"\"",
                    "Height texture, white is highest. Without one, the layer is flat.",
                ),
            ],
        },
        Component {
            name: "DirectionalLight3D",
            doc: "Directional light along the entity's -Z, like the sun.",
            members: &[
                ENABLED,
                field("color", "color", "0xffffff", "Light color."),
                field("illuminance", "float", "90000", "Lux."),
                field(
                    "angular_size",
                    "angle",
                    "0.53deg",
                    "Apparent size in the sky. Larger values have softer shadows.",
                ),
                field("cast_shadows", "bool", "true", SHADOWS),
            ],
        },
        Component {
            name: "OmniLight3D",
            doc: "Light in all directions.",
            members: &[
                ENABLED,
                field("color", "color", "0xffffff", "Light color."),
                field("intensity", "float", "800", CANDELA),
                field("range", "float", "10", "Range in meters."),
                field("source_radius", "float", "0.05", "Size in meters. Larger lights have softer shadows and larger highlights. Glowing objects within 30 cm count as its lampshade and emit no light of their own."),
                field("cast_shadows", "bool", "false", SHADOWS),
            ],
        },
        Component {
            name: "SpotLight3D",
            doc: "Light in a cone along the entity's -Z.",
            members: &[
                ENABLED,
                field("color", "color", "0xffffff", "Light color."),
                field("intensity", "float", "800", CANDELA),
                field("range", "float", "10", "Range in meters."),
                field("source_radius", "float", "0.05", "Size in meters. Larger lights have softer shadows and larger highlights. Glowing objects within 30 cm count as its lampshade and emit no light of their own."),
                field("cast_shadows", "bool", "false", SHADOWS),
                field("inner_angle", "angle", "20deg", "Angle from the axis at which the light starts to fall off."),
                field("outer_angle", "angle", "35deg", "Angle from the axis at which the light ends."),
            ],
        },
        Component {
            name: "Environment3D",
            doc: "Sky, ambient light, fog, wind, weather and camera settings of the scene. Related values are grouped, for example `fog: { density: 0.02 }`. If several are enabled, the first is used.",
            members: ENVIRONMENT,
        },
        Component {
            name: "Water3D",
            doc: "A lake, pool or pond with waves created by the wind. The entity is at the center of its surface.",
            members: &[
                ENABLED,
                field("size", "vec3", "(10, 2, 10)", "Width along x, depth, and length along z, in meters."),
                choice("shape", &["box", "disc"], "box", "Shape from above. `disc` fills the rectangle of `size` with an ellipse."),
                field("waves", "float", "1", "Height of the waves. 1 is natural for the wind and the size of the water, 0 is flat."),
                field("visibility", "float", "1.25", "Visibility in the water in meters."),
                field("color", "color", "(0.063, 0.103, 0.089, 1)", "Color of deep water."),
                share("foam", 100, "1", "Amount of foam at the shore and around objects, from 0 to 1."),
            ],
        },
        Component {
            name: "Path3D",
            doc: "A path through the scene, for example for a river, a patrol or a moving platform. One per entity.",
            members: &[
                ENABLED,
                PATH_POINTS,
                PATH_WIDTHS,
                positive("width", "float", "4", "Width in meters where `widths` has no value."),
                field("closed", "bool", "false", "Connects the last point to the first. Requires three points."),
                choice("corners", &["smooth", "sharp"], "smooth", "Smooth interpolates a curve. Sharp connects points with straight segments."),
                read_only("length", "float", "Path length in meters. 0 if the points don't form a path."),
                method(
                    "position_at",
                    &[param("distance", "float")],
                    "vec3?",
                    "World position at a distance from the start in meters, for example `me.path.position_at(this.moved)`. Limited to the ends, or repeating for a `closed` path. `null` if the points don't form a path.",
                ),
                method(
                    "distance_at",
                    &[param("position", "vec3")],
                    "float?",
                    "Distance from the start to the nearest point on the path, in meters. `null` if the points don't form a path.",
                ),
            ],
        },
        Component {
            name: "River3D",
            doc: "A river or stream along the `Path3D` of the same entity, from its first to its last point. Carries floating objects.",
            members: &[
                ENABLED,
                positive("depth", "float", "1", "Depth in meters."),
                field("speed", "float", "1", "Speed at the center in m/s, where it is as wide as the `width` of its `Path3D`. It flows faster where it is narrower."),
                share("turbulence", 300, "1", "Turbulence of the water. 0 is smooth, 1 a normal stream, 3 white water."),
                field("rise", "float", "0", "Rise of the water level after minutes of maximum rain, in meters."),
                field("visibility", "float", "1.25", "Visibility in the water in meters."),
                field("color", "color", "(0.063, 0.103, 0.089, 1)", "Color of deep water."),
                share("foam", 100, "1", "Amount of foam in fast water and around objects, from 0 to 1."),
                field("carves_terrain", "bool", "true", "Carves a river bed into every `Terrain3D` it flows through. The sculpted terrain itself isn't changed, so the bed moves with the river and disappears without it."),
                field("bank_width", "float", "2", "Width of the transition from the river bed to the terrain, in meters."),
            ],
        },
        Component {
            name: "Road3D",
            doc: "A road along the `Path3D` of the same entity, as wide as the path. Levels and paints every `Terrain3D` below it. The sculpted and painted terrain itself isn't changed, so the ground follows the path and is as before without it.",
            members: &[
                ENABLED,
                field("shoulder", "float", "1.5", "Width of the transition from the road to the terrain on each side, in meters."),
                field("terrain_layer", "text", "\"\"", "Name of the `TerrainLayer3D` that the road is painted with, for example `\"earth\"`. If empty, the road isn't painted."),
                field("shapes_terrain", "bool", "true", "Levels the terrain below the road. It stays as it is below lakes and rivers."),
                field("follows_terrain", "bool", "true", "Whether the road is at the smoothed height of the terrain. If `false`, it is at the height of the path, for example for an embankment."),
                field("slope_limit", "angle", "10deg", "Maximum slope along the road, if it follows the terrain."),
                field("surface", "asset", "\"\"", "Material for the generated road surface. Empty leaves terrain grading and paint."),
                positive("surface_length", "float", "1", "Length of one surface repeat in meters."),
                field("junction_surface", "asset", "\"\"", "Material for junctions. Empty uses the road surface material."),
                field("corner_radius", "float", "2", "Junction corner radius in meters."),
            ],
        },
        Component {
            name: "TerrainHole3D",
            doc: "Cuts an opening into every `Terrain3D` above and below it, for example for a cellar or a tunnel entrance. The terrain isn't rendered there and has no collisions. The sculpted terrain itself isn't changed.",
            members: &[
                ENABLED,
                choice("shape", &["rectangle", "disc"], "rectangle", "Shape of the opening."),
                field("size", "vec2", "(4, 4)", "Size along x and z of the entity, in meters. The edge follows the cells of the terrain, see its `cell`."),
            ],
        },
        Component {
            name: "PathMesh3D",
            doc: "Places models along the `Path3D` of the same entity. Add several path meshes for curbs, walls or posts.",
            members: &[
                ENABLED,
                field("model", "asset", "\"\"", "The model of one section or post. Its longer side points along the path."),
                choice("side", &["center", "left", "right", "both"], "center", "Position: on the path, or beside it in the direction of its points."),
                field("edge_distance", "float", "0.5", "Distance to the edge of the path in meters. No effect with `side: center`."),
                field("spacing", "float", "0", "Distance between the models in meters. With 0, sections are joined without gaps."),
                field("ground_offset", "float", "0", "Height above the ground in meters. Negative values sink the models into it."),
                field("follow_slope", "bool", "true", "Whether the models tilt with the ground. If `false`, they stay upright."),
                field("collision", "bool", "true", "Whether objects collide with the models."),
                choice("fit", &["repeat", "bend"], "repeat", "Repeat places instances. Bend deforms a static model along the path."),
                field("start_model", "asset", "\"\"", "Optional model at the start of an open path."),
                field("end_model", "asset", "\"\"", "Optional model at the end of an open path."),
                field("at_points", "asset", "\"\"", "Optional model at each control point."),
            ],
        },
        Component {
            name: "Tube3D",
            doc: "Sweeps cables, ropes or pipes along the `Path3D` of the same entity.",
            members: &[
                ENABLED,
                positive("radius", "float", "0.05", "Tube radius in meters."),
                share("sag", 30, "0", "Sag as a fraction of the distance between supports."),
                count("count", 1, 32, "1", "Number of parallel tubes."),
                field("spacing", "float", "0.3", "Center-to-center spacing in meters."),
                field("height", "float", "0", "Height offset in meters."),
                field("follows_terrain", "bool", "false", "Measures the height offset from the terrain at each support."),
                field("bend_radius", "float", "0", "Bend radius at sharp corners in meters."),
                count("sides", 3, 32, "12", "Number of sides around the tube."),
                field("material", "asset", "\"\"", "Tube surface material."),
                field("collision", "bool", "true", "Generates a triangle collider."),
            ],
        },
        Component {
            name: "FloorPlan3D",
            doc: "Builds a house from the closed, sharp-cornered Path3D on the same entity.",
            members: &[
                ENABLED,
                positive("height", "float", "3", "Floor-to-floor height in meters."),
                positive("thickness", "float", "0.25", "Wall thickness in meters."),
                count("floors", 1, 64, "1", "Number of floors."),
                field("inner_walls", "list<vec4>", "[]", "Interior walls as pairs of XZ points in local coordinates."),
                choice("roof", &["none", "flat", "gable", "hip"], "flat", "Roof shape. Pitched roofs use a flat roof when the outline has non-right angles."),
                field("roof_pitch", "angle", "35deg", "Pitch of a gable or hip roof."),
                field("roof_overhang", "float", "0.4", "Overhang beyond the walls in meters."),
                positive("roof_thickness", "float", "0.18", "Vertical depth at the eaves in meters, from 0.01 to 2."),
                field("outer_material", "asset", "\"\"", "Exterior wall material."),
                field("inner_material", "asset", "\"\"", "Interior wall material."),
                field("floor_material", "asset", "\"\"", "Floor material."),
                field("roof_material", "asset", "\"\"", "Roof surface material. Its tile size gives the repeat distance along the eaves and up the slope."),
                field("roof_trim_material", "asset", "\"\"", "Underside and fascia material. Empty uses the roof material."),
                field("collision", "bool", "true", "Generates a triangle collider."),
            ],
        },
        Component {
            name: "Opening3D",
            doc: "Cuts a door or window through a wall of the parent floor plan.",
            members: &[
                ENABLED,
                count("wall", 0, MOST, "0", "Zero-based wall index. Outline walls precede interior walls."),
                field("along", "float", "1", "Distance from the wall start to the opening center in meters."),
                field("size", "vec2", "(0.9, 2.1)", "Width and height of the opening in meters."),
                field("sill", "float", "0", "Height of the lower edge above the floor in meters."),
                count("floor", 0, 63, "0", "Zero-based floor index."),
                field("model", "asset", "\"\"", "Optional model placed in the opening."),
            ],
        },
        Component {
            name: "BlockMesh3D",
            doc: "Draws an edited block from polygon faces stored in a shape file.",
            members: &[
                ENABLED,
                field("mesh", "asset", "\"\"", "Project-relative .block.json file containing polygon vertices, faces and material slots."),
                field("materials", "list<text>", "[]", "Material files in slot order."),
                field("collision", "bool", "true", "Generates a triangle collider."),
            ],
        },
        Component {
            name: "KitPiece3D",
            doc: "Names the connections on a prefab so Hex can snap kit pieces together.",
            members: &[
                ENABLED,
                field("size", "vec3", "(2, 3, 0.25)", "Dimensions along local X, Y and Z in meters."),
                field("sides", "list<text>", "[]", "Connection names for +X, -X, +Y, -Y, +Z and -Z."),
            ],
        },
        Component {
            name: "Scatter3D",
            doc: "Places many models or prefabs at random, for example rocks along a river. Hex and agents place them as ordinary entities below this one, so the game has nothing to do.",
            members: &[
                ENABLED,
                field("models", "list<text>", "[]", "Model files and prefabs, for example `[\"assets/models/rock.glb\"]`."),
                SCATTER_WEIGHTS,
                choice("shape", &["area", "along", "around"], "area", "Where they are placed: in `area`, along the `Path3D` of `target`, or around `target`. If `target` is a lake, distances start at its shore."),
                field("target", "text", "\"\"", "Path of the entity for `along` and `around`, for example `\"Valley/Brook\"`. If empty, `around` uses this entity."),
                field("area", "list<vec3>", "[]", "Discs as `(x, z, radius)` relative to the entity. A negative radius removes the area below. Edit it by painting in Hex."),
                choice("side", &["both", "left", "right"], "both", "Sides of the path, in the direction of its points."),
                field("from_edge", "bool", "true", "Whether distances start at the edge of the path or `target` instead of its center."),
                field("min_distance", "float", "0.3", "Minimum distance in meters. Negative values allow positions inside of a river, lake or road."),
                field("max_distance", "float", "5", "Maximum distance in meters."),
                count("count", 0, 2000, "20", "Number of objects. Those without a free position are left out."),
                field("spacing", "float", "0.2", "Minimum free distance between objects, and to everything that already exists, in meters."),
                share("clumping", 100, "0.5", "Fraction of objects placed in clusters, from 0 to 1."),
                field("scale", "float", "1", "Scale of the models."),
                share("scale_spread", 100, "0.3", "Random variation of the scale, from 0 to 1."),
                field("random_rotation", "angle", "360deg", "Range of the random rotation around the vertical axis."),
                field("random_tilt", "angle", "5deg", "Maximum random tilt."),
                share("follow_slope", 100, "1", "How far objects lean with the ground, from 0 to 1. `0` for trees and posts."),
                field("slope_limit", "angle", "40deg", "Maximum slope of the ground."),
                field("ground_offset", "float", "0", "Height above the ground in meters. Negative values sink objects in."),
                field("max_water_depth", "float", "0", "Maximum depth of water to place objects in, in meters."),
                field("avoid", "list<text>", "[]", "Paths of entities to keep clear, for example a road or a spawn point. Existing models and blocks are always avoided."),
                choice("collision", &["auto", "none", "all"], "auto", "Which models get a `Collider3D`. `auto` adds one above a height of 0.5 m. Prefabs keep their own."),
                count("seed", 0, MOST, "1", "Seed for the random positions."),
                field("placed", "text", "\"\"", "Checksums of the placed objects, to keep the ones you have changed. Written by Hex."),
            ],
        },
        Component {
            name: "Growth3D",
            doc: "Moss, lichen or ivy on the `Mesh3D` of the same entity, on walls and undersides too. An entity can have several, one for each kind of growth. The model file isn't changed.",
            members: &[
                ENABLED,
                field("material", "asset", "\"\"", "Material file of the cover, for example `materials/moss.material.hor`."),
                field("plants", "list<text>", "[]", "Model files of plants that stand on the surface where the cover is dense, for example `[\"assets/models/tuft.glb\"]`. They have no collisions."),
                field("weights", "list<float>", "[]", "How often each of the `plants` is used compared to the others, for example `[1, 4]`. Plants without a value use 1."),
                share("plant_density", 100, "0.5", "Fraction of positions with a plant where the cover is complete, from 0 to 1."),
                field("plant_scale", "float", "1", "Scale of the plants."),
                share("amount", 100, "0", "Fraction of the surface that is covered, from 0 to 1. With 0, only painted places are covered."),
                field("max_height", "float", "2", "Maximum height above the lowest point of the model in meters. The upper edge is uneven. `0` for no limit."),
                share("joints", 100, "0.6", "Preference for joints and other low places of the material below, from 0 to 1."),
                share("top_faces", 100, "0.5", "Growth on surfaces that face up, at every height, from 0 to 1."),
                share("damp_side", 100, "0.5", "How much less grows on the south side, from 0 to 1."),
                field("patch_size", "float", "0.8", "Distance between patches in meters. `0` for a uniform cover."),
                field("climbs", "bool", "false", "Whether the plants grow upward along the surface from `roots`, for example ivy."),
                field("roots", "list<vec3>", "[]", "Positions where climbing plants start, relative to the model. If empty, they start at its lowest point."),
                field("length", "float", "4", "Maximum length of climbing plants in meters."),
                field("draw_distance", "float", "40", "Maximum distance of the plants from the camera in meters. The cover is always drawn."),
                count("seed", 0, MOST, "1", "Seed for the patches and plants."),
                field("painted", "text", "\"\"", "File with the painted growth and the name of this kind in it, for example `growth/Yard_House.growth#moss`. Edit it by painting in Hex."),
            ],
        },
        Component {
            name: "ReflectionProbe3D",
            doc: "Reflections for everything inside its box.",
            members: &[
                ENABLED,
                field("size", "vec3", "(10, 10, 10)", "Size of the box around the entity."),
                field("blend", "float", "1", "Fade distance inside the edge of the box."),
                choice(
                    "refresh",
                    &["once", "always"],
                    "once",
                    "`once` updates it when it is placed or moved.",
                ),
                field("priority", "int", "0", "The highest priority applies where boxes overlap."),
            ],
        },
        Component {
            name: "LightProbeVolume3D",
            doc: "Bounced light for everything inside its box, including walls at its edge.",
            members: &[
                ENABLED,
                field("size", "vec3", "(10, 4, 10)", "Size of the box around the entity."),
                field("spacing", "float", "1", "Distance between two probes in meters."),
                field("blend", "float", "0.5", "Fade distance outside the box."),
                field("priority", "int", "0", "The highest priority applies where boxes overlap."),
            ],
        },
        Component {
            name: "EnvironmentVolume3D",
            doc: "An area with its own fog, exposure, bloom and color grading. Uses the shape of the `Collider3D` on the same entity: box, sphere, capsule or cylinder.",
            members: &[
                ENABLED,
                field("preset", "asset", "\"\"", "The preset for this area, for example `environments/cave.environment.hor`. Only its fog, exposure, bloom and color grading are used."),
                field("blend", "float", "2", "Fade distance outside the shape in meters."),
                field("priority", "int", "0", "Higher priorities override lower ones. Areas with the same priority are blended where they overlap."),
                field("intensity", "float", "1", "Weight of the preset, from 0 to 1."),
            ],
        },
        Component {
            name: "FogVolume3D",
            doc: "Fog in one place, for example mist over a pond or dust in a beam of light. Adds to the `fog` of the `Environment3D` and is lit by the sun and all lights.",
            members: &[
                ENABLED,
                choice("shape", &["box", "sphere"], "box", "Outline of the fog. `sphere` fills `size`, so three different sizes give an ellipsoid."),
                field("size", "vec3", "(10, 4, 10)", "Size around the entity in meters. Rotates and scales with the entity."),
                field("density", "float", "0.1", "Density, as for `fog.density` of the `Environment3D`. 0 is off."),
                field("color", "color", "0xffffff", "Color of the fog."),
                share("edge_fade", 100, "0.25", "Part of the volume over which the fog thins out toward the edge, from 0 (hard edge) to 1 (from the center on)."),
            ],
        },
        Component {
            name: "PlantField3D",
            doc: "Grass inside its box, plus the plants of every `PlantKind3D` on the same entity. Grows on static colliders.",
            members: &[
                ENABLED,
                field("size", "vec3", "(20, 10, 20)", "Size of the box around the entity. The ground is searched from top to bottom."),
                field("spacing", "float", "0.5", "Distance between two ground samples in meters."),
                field("slope_limit", "angle", "40deg", "Maximum slope for growth."),
                field("layer", "layers", "all", "Collision layers of the ground."),
                choice(
                    "grows_on",
                    &["any", "base", "red", "green", "blue"],
                    "any",
                    "The `Terrain3D` layer it grows on, thinner at the border to another one. `any` includes ground without layers.",
                ),
                share("density", 100, "1", "Density where nothing is painted, from 0 to 1."),
                field("blades", "float", "600", "Blades per square meter at full density. `0` for a field with only `PlantKind3D` plants."),
                share("leaf_share", 100, "0.375", "Fraction of broad leaves near the ground, from 0 to 1, for example clover. They cover the ground."),
                field("blade_height", "float", "0.35", "Average height in meters. Individual blades have 0.5 to 1.5 times this height."),
                field("blade_width", "float", "0.010", "Width of a blade in meters."),
                field("full_density_distance", "float", "8", "Distance up to which all blades are drawn, in meters."),
                field("draw_distance", "float", "80", "Distance of the last blades in meters."),
                field("root_color", "color", "0x30421f", "Color of a blade at the ground. By default, the color of a `Terrain3D` or textured ground."),
                field("tip_color", "color", "0x597335", "Color of a blade at the tip. By default, `ground_color` mixes in the color of a `Terrain3D` or texture."),
                share("ground_color", 100, "0.7", "How far the ground color reaches up the blade, from 0 to 1. If changed, plain-colored ground is used too."),
                field("patch_size", "float", "0", "Distance between patches of the meadow in meters, for example `12`. Grass is tall and green in patches, shorter and drier between them. `0` for uniform grass."),
                share("patch_height", 100, "0.5", "How much shorter the grass is between patches, from 0 to 1."),
                share("patch_color", 100, "0.5", "Color variation between patches, from 0 to 1."),
                field("painted", "text", "\"\"", "The painted density. Edit it by painting in Hex."),
            ],
        },
        Component {
            name: "PlantKind3D",
            doc: "Plants or stones that grow in the `PlantField3D` of the same entity, for example ferns, flowers or bushes. An entity can have several, each with its own model. They have no collisions.",
            members: &[
                ENABLED,
                field("asset", "asset", "\"\"", "The model file."),
                share("density", 100, "1", "Density where nothing is painted, from 0 to 1."),
                field("spacing", "float", "0.6", "Distance between two possible positions in meters."),
                share("weight", 100, "0.5", "Fraction of positions that are used at full density, from 0 to 1."),
                field("scale", "float", "1", "Scale of the model."),
                share("scale_spread", 100, "0.25", "Random variation of the scale, from 0 to 1."),
                field("slope_limit", "angle", "40deg", "Maximum slope of the ground."),
                field("slope_min", "angle", "0deg", "Minimum slope of the ground, for example for stones and dry grass on hillsides."),
                field("random_tilt", "angle", "8deg", "Maximum random tilt."),
                field("ground_offset", "float", "0", "Height above the ground in meters. Negative values sink it in, for example `-0.2` for a stone."),
                field("patch_size", "float", "0", "Distance between groups in meters, for example `8` for flowers. `0` distributes them evenly. Each kind has its own groups."),
                share("patch_cover", 100, "0.4", "Fraction of the ground covered by groups, from 0 to 1. `weight` applies inside of them."),
                field("draw_distance", "float", "60", "Maximum distance from the camera in meters. Some disappear earlier to avoid a visible line."),
                choice(
                    "wind",
                    &["none", "grass", "bush", "tree"],
                    "none",
                    "Movement in the `wind` of the `Environment3D`, as for a `Mesh3D`.",
                ),
                field("cast_shadows", "bool", "true", SHADOWS),
                field("scales_with_quality", "bool", "true", "Whether lower quality settings show fewer of them. Turn it off for bushes that hide players, so they are visible at every quality, distance and `foliage_amount`."),
                field("painted", "text", "\"\"", "The painted density. Edit it by painting in Hex."),
            ],
        },
        Component {
            name: "ParticleEmitter3D",
            doc: "Emits particles, for example smoke, sparks, dust or rain.",
            members: &[
                ENABLED,
                field("emitting", "bool", "true", "Whether it emits particles at its rate. Doesn't affect `burst`."),
                field("rate", "float", "20", "Particles per second."),
                count("burst_at_start", 0, MOST, "0", "Number of particles emitted when the entity appears."),
                field("duration", "float", "0", "Duration of emission in seconds. `0` is unlimited."),
                field("lifetime", "float", "2", "Lifetime of a particle in seconds."),
                share("lifetime_spread", 100, "0.2", "Random variation of the lifetime, from 0 to 1."),
                field("prewarm", "bool", "false", "Starts with all particles already in the air."),
                choice("shape", &["point", "box", "ball", "disc"], "point", "Where particles are emitted: at the entity or in a shape around it. `disc` is horizontal."),
                field("size", "vec3", "(1, 1, 1)", "Size of the shape in meters."),
                field("direction", "vec3", "(0, 1, 0)", "Direction of movement relative to the entity."),
                field("spread", "angle", "30deg", "Spread around `direction`. `360deg` is all directions."),
                field("speed", "float", "1", "Speed in m/s."),
                share("speed_spread", 100, "0.3", "Random variation of the speed, from 0 to 1."),
                field("gravity", "vec3", "(0, 0, 0)", "Gravity in m/s². `(0, -9.81, 0)` is natural, a small positive y suits warm smoke."),
                field("drag", "float", "0", "Air resistance. `1` reduces the speed by about two thirds per second."),
                share("wind", 100, "0", "Influence of the `wind` of the `Environment3D`, from 0 to 1. Requires `drag`."),
                field("turbulence", "float", "0", "Speed of turbulence in m/s. Requires `drag`."),
                field("turbulence_size", "float", "1", "Size of the turbulence in meters."),
                choice("sprite", &["dot", "smoke", "spark", "drop"], "dot", "Shape of a particle without an image."),
                field("asset", "asset", "\"\"", "The particle image."),
                field("start_size", "float", "0.1", "Size at the start of the lifetime in meters."),
                field("end_size", "float", "0.1", "Size at the end of the lifetime in meters."),
                share("size_spread", 100, "0.2", "Random variation of the size, from 0 to 1."),
                field("stretch", "float", "0", "Stretches particles by their speed, as seconds of movement. Smoke then looks like flames."),
                field("max_spin_speed", "angle", "0deg", "Maximum rotation speed, in both directions."),
                field("start_color", "color", "0xffffff", "Color at the start of their lifetime."),
                field("end_color", "color", "0xffffff", "Color at the end of their lifetime."),
                field("start_emissive_strength", "float", "0", "Emitted light at the start of the lifetime. Flames visible in daylight require several thousand."),
                field("end_emissive_strength", "float", "0", "Emitted light at the end of their lifetime."),
                share("fade_in", 100, "0.05", "Fraction of the lifetime for fading in, from 0 to 1."),
                share("fade_out", 100, "0.3", "Fraction of the lifetime for fading out, from 0 to 1."),
                share("lit", 100, "1", "How much surrounding light affects them, from 0 to 1. Use `0` for fire and sparks."),
                choice("blend_mode", &["alpha", "additive"], "alpha", "Blend mode. Use `additive` for fire and sparks."),
                field("softness", "float", "0.2", "Distance to a surface in meters at which they fade, to avoid hard edges."),
                choice("collision", &["passes", "ends", "bounces", "stays", "splashes"], "passes", "What happens when a particle reaches the ground. Only static colliders count, seen from above. With `space: local`, particles fall through."),
                share("bounce", 100, "0.4", "Bounce height with `collision: bounces`, from 0 to 1."),
                field("layer", "layers", "all", "Collision layers of the ground."),
                choice("space", &["world", "local"], "world", "`world` keeps particles in place when the entity moves, `local` moves them with it."),
                field("follows_camera", "bool", "false", "Moves the shape with the camera, for rain and dust that are everywhere. The position of the entity is then relative to the camera."),
                count("max_particles", 0, MOST, "1024", "Maximum number of particles."),
                count("seed", 0, MOST, "1", "Random seed. The same number creates the same particles."),
                BURST,
            ],
        },
        Component {
            name: "Camera3D",
            doc: "Looks along the entity's -Z.",
            members: &[
                ENABLED,
                field("fov", "angle", "70deg", "Vertical field of view of a perspective camera."),
                field("near", "float", "0.05", "Near plane in meters. Anything closer isn't drawn."),
                field("active", "bool", "true", "Whether this is the active camera."),
                choice("projection", &["perspective", "orthographic"], "perspective", ""),
                field(
                    "height",
                    "float",
                    "10",
                    "Height of the view of an orthographic camera.",
                ),
                worked_out("focal_length", "float?", "Focal length in millimeters for 35 mm film: 24 for wide angle, 50 for normal, 85 for portraits. An alternative to `fov`, so only one of the two can be set."),
                worked_out("aperture", "float?", "The f-number. 1.4 blurs strongly out of focus, 16 hardly. If not set, everything is in focus."),
                positive("focus_distance", "float", "10", "Focus distance in meters. Requires `aperture`."),
                count("bokeh_blades", 0, 12, "0", "Number of aperture blades, which shape blurred lights: 5 to 12, or 0 for a round aperture."),
                share("motion_blur", 100, "0", "Motion blur as the fraction of a frame the shutter is open, from 0 to 1. Film uses 0.5."),
                share("vignette", 100, "0", "Strength of darker corners, from 0 to 1."),
                share("chromatic_aberration", 100, "0", "Offset of red and blue towards the edge of the image, from 0 to 1."),
                share("lens_dirt_intensity", 100, "0", "Strength of lens dirt in glowing areas, from 0 to 1. Requires `bloom` of the `Environment3D`."),
                field("lens_dirt_texture", "asset", "\"\"", "Texture of the lens dirt, bright where the lens is dirty. By default, dust and dried spots."),
                SHOW,
                method("look_at", &[optional("place", "place")], "void", "Keeps the camera turned towards a world position or an entity, like the head of a `Locomotion3D`. Without an argument, it stops following."),
                method("screen_to_ray", &[param("point", "vec2")], "Ray3D?", "Converts viewport coordinates to a ray for `physics3d.raycast`. `(0, 0)` is the center and Y 1 the top edge, as in `input.pointer()`."),
                method("world_to_screen", &[param("place", "vec3")], "vec2?", "Converts a world position to viewport coordinates. Returns `null` behind the camera."),
            ],
        },
        Component {
            name: "SpringArm3D",
            doc: "Keeps a camera at a distance behind its pivot and moves it closer if something is in between.",
            members: &[
                ENABLED,
                field("length", "float", "4", "Maximum distance from the pivot to the camera in meters."),
                field("radius", "float", "0.2", "Minimum distance to walls in meters."),
                field("layer", "layers", "all", "The layers that block it."),
                field("return_speed", "float", "8", "Speed at which it returns to its full length, in m/s."),
            ],
        },
        Component {
            name: "Breakable3D",
            doc: "Breaks the model or block of the same entity into chunks on a strong impact. The shape of the chunks depends on the surface type: lumps for stone and brick, splinters for wood, shards for glass, clay and ice.",
            members: &[
                ENABLED,
                count("chunks", 2, 256, "24", "Approximate number of chunks."),
                field("strength", "float", "1", "Strength relative to the default of its surface type. 2 withstands an impact twice as strong."),
                count("seed", 0, MOST, "0", "Random seed for the shape of the chunks."),
                field("interior", "asset", "\"\"", "Texture of the fracture surfaces, repeated every meter. By default, the look of the object itself. A `Material3D` with the slot `interior` overrides it."),
                choice(
                    "pattern",
                    &["auto", "even", "point", "grain", "slabs"],
                    "auto",
                    "Fracture pattern. `auto` follows the surface type, `even` makes chunks of similar size, `point` makes them smaller towards `center`, `grain` cuts long splinters along the longest side, `slabs` cuts flat layers.",
                ),
                field("center", "vec3", "(0, 0, 0)", "Position of the smallest chunks with `pattern: point`, in the space of the model."),
                field("repair", "bool", "false", "Closes an open or flat model before it is cut. The model itself doesn't change. Without it, an open model doesn't break and the engine reports the number of open edges."),
                positive("thickness", "float", "0.02", "Thickness in meters that `repair` gives to flat surfaces."),
                field("anchored", "list<vec3>", "[]", "Positions in the space of the model. The chunks that contain them never come loose. Chunks that touch a static collider at the start hold without it."),
                field("baked", "asset", "\"\"", "Baked chunks (`.chunks.glb`) from Hex. The game loads them and cuts nothing, and `chunks`, `seed`, `pattern`, `center`, `repair` and `thickness` have no effect."),
                field("lifetime", "float", "0", "Time in seconds after which loose chunks disappear. With 0, they stay until the limit of the scene is reached."),
                read_only("broken", "float", "Fraction that has broken off, from 0 (intact) to 1. The largest part of a `RigidBody3D` counts as remaining, so check for `broken > 0.5` instead of 1."),
                method(
                    "shatter",
                    &[optional("at", "vec3"), optional("impulse", "float")],
                    "void",
                    "Breaks it. Without `impulse`, it breaks completely. With `impulse` in newton seconds, it breaks like after an impact of that strength at `at`, possibly not at all. The default for `at` is its center.",
                ),
            ],
        },
        Component {
            name: "Cut3D",
            doc: "Removes a part of the model or block of the same entity, for example a corner of a wall. Hex applies the cut and stores the result in a file, so it has no cost in the game. An entity can have several.",
            members: &[
                ENABLED,
                choice("shape", &["sphere", "box", "stroke"], "sphere", "Shape of the region. `stroke` follows `points`."),
                field("center", "vec3", "(0, 0, 0)", "Center of the region in the space of the model."),
                field("size", "vec3", "(1, 1, 1)", "Size of the region in meters. A stroke only uses x, its width."),
                field("rotation", "vec3", "(0, 0, 0)", "Pitch, yaw and roll of the region in degrees."),
                field("points", "list<vec3>", "[]", "Points of a stroke in the space of the model."),
                field("jaggedness", "float", "0.5", "Roughness of the fracture surface, from 0 (smooth) to 1."),
                field("interior", "asset", "\"\"", "Texture of the fracture surface, repeated every meter. A file with the same name and the ending `_normal` adds relief. By default, the look of the model."),
                positive("thickness", "float", "0.2", "Thickness in meters of walls that are modeled as flat surfaces."),
                field("support_width", "float", "0.25", "Minimum width in meters of a connection at the cut. Zero leaves any piece that is still connected."),
                field("masonry", "vec3", "(0, 0, 0)", "Repeating joint spacing in world meters along x, y (course height), and z, each between 0.025 and 0.6 m. For an upright sphere or box, this follows a running bond aligned with the region's rotation, with alternate courses offset by half a unit. With masonry on, `chunks` shifts how many bricks stay joined per rubble piece (up to 256 pieces). Zero uses the rough fracture."),
                field("masonry_origin", "vec3", "(0, 0, 0)", "The starting joint of an even course in model space. Match it to the brick or stone pattern on the wall."),
                choice("removed", &["vanish", "rubble"], "vanish", "What happens to the removed part. `rubble` leaves it on the ground in pieces."),
                count("chunks", 2, 256, "24", "Approximate number of pieces with `removed: rubble`."),
                count("seed", 0, MOST, "0", "Random seed for the fracture surface and the pieces."),
                field("model", "asset", "\"\"", "The model before the first cut. Set by Hex."),
                field("baked", "asset", "\"\"", "The model after all cuts (`.glb`). Set by Hex."),
            ],
        },
        Component {
            name: "Ruin3D",
            doc: "A recipe for turning the model or block beside it into a ruin. Hex applies the recipe and stores the result in a file.",
            members: &[
                ENABLED,
                field("amount", "float", "0.5", "Overall degree of damage, from 0 to 1."),
                field("missing", "float", "0.5", "Amount of large missing parts, from 0 to 1."),
                field("chips", "float", "0.5", "Amount of chipped edges, from 0 to 1."),
                field("cracks", "float", "0.3", "Amount of cracks across the surface, from 0 to 1."),
                field("lean", "float", "0", "How far a broken section leans, from 0 to 1."),
                field("rubble", "float", "0.5", "Amount of settled rubble, from 0 to 1."),
                field("growth", "float", "0.4", "Amount of growth where a preset is chosen in Hex, from 0 to 1."),
                count("seed", 0, MOST, "1", "Random seed of the ruin."),
                field("model", "asset", "\"\"", "The original model. Set by Hex."),
                field("baked", "asset", "\"\"", "The model after the ruin is applied (`.glb`). Set by Hex."),
            ],
        },
        Component {
            name: "Joint3D",
            doc: "Connects the body to another one or to the world, in their current position.",
            members: &[
                ENABLED,
                choice(
                    "kind",
                    &["hinge", "ball", "slider", "fixed"],
                    "hinge",
                    "`hinge` rotates around the axis, `ball` rotates freely, `slider` moves along the axis.",
                ),
                field(
                    "to",
                    "text",
                    "\"\"",
                    "Name of the connected entity. By default, the next body above, otherwise the world.",
                ),
                field("anchor", "vec3", "(0, 0, 0)", "Position of the joint relative to its entity."),
                field("axis", "vec3", "(0, 1, 0)", "Rotation axis of a hinge or direction of a slider."),
                field("limited", "bool", "false", "Limits the movement to min and max."),
                field("min", "float", "-90", "Minimum relative to the initial position, as a number: degrees for a hinge, meters for a slider."),
                field("max", "float", "90", "Maximum relative to the initial position, as a number: degrees for a hinge, meters for a slider."),
                field("motor_speed", "float", "0", "Target speed as a number: degrees per second for a hinge, m/s for a slider."),
                field("motor_force", "float", "0", "Maximum force of the motor. 0 turns the motor off."),
                field("spring", "float", "0", "Strength of the spring towards the initial position."),
                field("damping", "float", "0", "Damping of the spring."),
                field("collision", "bool", "false", "Whether the two bodies can collide with each other."),
            ],
        },
        Component {
            name: "RigidBody3D",
            doc: "A body moved by physics.",
            members: &[
                ENABLED,
                choice(
                    "kind",
                    &["dynamic", "kinematic"],
                    "dynamic",
                    "A kinematic body is moved by its transform and pushes others.",
                ),
                worked_out("mass", "float?", "Mass in kilograms. By default, calculated from the size of the colliders, their `surface` and `hollow`."),
                read_only("total_mass", "float", "Actual mass in kilograms, whether set or calculated."),
                share("hollow", 100, "0", "Fraction of air, from 0 to 1, for example for a crate or barrel. Only applies without `mass`."),
                field("wind", "float", "1", "Influence of the `wind` of the `Environment3D`. With 0, wind has no effect."),
                field("velocity", "vec3", "(0, 0, 0)", "Speed in m/s."),
                field("angular_velocity", "vec3", "(0, 0, 0)", "In radians per second."),
                field("friction", "float?", "null", "Friction. 0 slides. By default, taken from the `surface` of the collider, or 0.5 if unknown."),
                field("restitution", "float", "0", "Bounciness."),
                field("linear_damping", "float", "0", "Damping of the speed."),
                field("angular_damping", "float", "0", "Damping of the rotation."),
                field("gravity_scale", "float", "1", "Factor for gravity. 0 floats."),
                field("lock_rotation", "bool", "false", "Prevents rotation."),
                field("continuous", "bool", "false", "Continuous collision detection, for small, fast bodies."),
                method(
                    "apply_impulse",
                    &[param("impulse", "vec3"), optional("at", "vec3")],
                    "void",
                    "Applies an impulse to a dynamic body, at its center or at a world position.",
                ),
            ],
        },
        Component {
            name: "CharacterBody3D",
            doc: "A character that handles slopes, steps, platforms and walls.",
            members: &[
                ENABLED,
                field("slope_limit", "angle", "46deg", "Maximum slope it can stand on."),
                field("step_height", "float", "0.35", "Maximum step height without a jump, in meters."),
                field("snap_distance", "float", "0.25", "Maximum distance to the floor at which it stays on the ground, in meters, for stairs and slopes."),
                field("skin_width", "float", "0.02", "Minimum distance to obstacles in meters."),
                field("push_force", "float", "600", "Force for pushing objects, in newtons. A wooden crate of one meter requires 520 on a stone floor."),
                field("inherit_platform", "bool", "true", "Whether it moves with the platform it is on."),
                field("velocity", "vec3", "(0, 0, 0)", "Speed in m/s."),
                read_only("floor_normal", "vec3", "Normal of the floor."),
                read_only("platform_velocity", "vec3", "Velocity of the platform."),
                method("on_floor", &[], "bool", "Whether it was on a floor after the last step."),
                method("on_wall", &[], "bool", "Whether it touched a wall in the last step."),
                method("on_ceiling", &[], "bool", "Whether it touched a ceiling in the last step."),
                method("leave_floor", &[], "void", "Detaches from the floor, for a jump."),
            ],
        },
        Component {
            name: "NavMesh3D",
            doc: "The walkable area for every `NavMeshAgent3D` in this box. The entity is the center of the box, which doesn't rotate with it. Static colliders are ground, and bodies at rest are obstacles. Paths update when walls break, doors open or water rises. Agents larger than `radius` and `height` require their own `NavMesh3D`.",
            members: &[
                ENABLED,
                field("size", "vec3", "(60, 12, 60)", "Size in meters. Must be high enough to include every floor."),
                positive("radius", "float", "0.4", "Radius of an agent in meters. Agents keep this distance from walls."),
                positive("height", "float", "1.8", "Height of an agent in meters."),
                field("step_height", "float", "0.35", "Maximum step height in meters. Should match the `CharacterBody3D` of the agents."),
                field("slope_limit", "angle", "46deg", "Maximum slope. Should match the `CharacterBody3D` of the agents."),
                field("wade_depth", "float", "0.6", "Maximum water depth for walking, in meters. Agents avoid deeper water. With 0, they avoid all water."),
                field("layer", "layers", "all", "Collision layers of ground and obstacles."),
                method(
                    "path",
                    &[param("from", "vec3"), param("to", "vec3")],
                    "Task<list<vec3>?>",
                    "Finds the shortest path between two world positions, for example `await scene.Ground.nav_mesh.path(me.world_position, to: goal)`. The list includes the goal, but not the start. `null` if there is no path. After a scene starts, it waits until the navigation mesh is ready.",
                ),
                method(
                    "nearest",
                    &[param("position", "vec3"), param("within", "float")],
                    "vec3?",
                    "The nearest walkable position, at most `within` meters away. `null` if there is none, or if the navigation mesh isn't ready yet after a scene starts.",
                ),
            ],
        },
        Component {
            name: "NavMeshAgent3D",
            doc: "Moves a figure to a target along a path of its `NavMesh3D`. Belongs on the entity of the `CharacterBody3D`, whose `velocity` it sets while moving. Without a body, it is moved over the ground directly, which is faster but has no collisions or falling.",
            members: &[
                ENABLED,
                field("speed", "float", "3.5", "Speed in m/s."),
                field("acceleration", "float", "12", "Acceleration and deceleration in m/s²."),
                field("turn_speed", "angle", "540deg", "Maximum turning speed towards its direction. With 0, it doesn't turn automatically, for example to keep facing an enemy."),
                field("avoidance", "bool", "true", "Whether it avoids other `NavMeshAgent3D`."),
                read_only_choice("state", MOVES, "The current state. `standing` has no goal or has reached it. `stuck` has no path or makes no progress, until the next `move_to` or `stop`."),
                read_only("goal", "vec3?", "The current goal, or `null` if it isn't moving."),
                method(
                    "move_to",
                    &[param("position", "vec3"), optional("within", "float")],
                    "Task<bool>",
                    "Moves to a world position, for example `await me.agent.move_to(scene.Player.world_position, within: 1.5)`. `await` returns `true` when it is at most `within` meters away, or `false` if it can't get there, is stopped or gets another goal. Without `within`, it moves as close as possible. Can be called in every tick for a moving goal.",
                ),
                method(
                    "follow",
                    &[param("path", "Path3D"), optional("repeat", "bool")],
                    "Task<bool>",
                    "Moves along a `Path3D` of the scene, for example `me.agent.follow(scene.Round.path, repeat: true)`. Starts at the nearest point. `await` returns `true` at the end. With `repeat`, it loops on a `closed` path, turns around at the ends of an open one, and never returns `true`.",
                ),
                method("stop", &[], "void", "Stops. A waiting `move_to` or `follow` returns `false`."),
            ],
        },
        Component {
            name: "Collider3D",
            doc: "Static, unless the same entity has a `RigidBody3D` or `CharacterBody3D`.",
            members: &[
                ENABLED,
                choice(
                    "shape",
                    &["box", "sphere", "capsule", "cylinder", "convex", "mesh"],
                    "box",
                    "`convex` and `mesh` use the mesh of the same entity.",
                ),
                field("size", "vec3", "(1, 1, 1)", "Size of a box."),
                field("radius", "float", "0.5", "Radius of a sphere or capsule in meters."),
                field("height", "float", "2", "Total height of a capsule or cylinder."),
                field("offset", "vec3", "(0, 0, 0)", "Offset of its center from the entity."),
                field("sensor", "bool", "false", "Reports contacts without blocking."),
                surface("Surface type for mass, friction, footstep sounds and the look in rain. `auto` uses the painted ground, the material or words in a name."),
                field("layer", "layers", "[1]", "The layers this collider is in."),
                field("mask", "layers", "all", "The layers it collides with."),
            ],
        },
        Component {
            name: "AudioSource3D",
            doc: "A sound with a position.",
            members: &[
                ENABLED,
                field("audio", "asset", "\"\"", "The sound file."),
                choice("bus", BUSES, "effects", "The audio bus that controls its volume."),
                share("volume", 100, "1", "From 0 (silent) to 1."),
                field("pitch", "float", "1", "Playback speed. 2 is one octave higher."),
                field("loop", "bool", "false", "Repeats the sound."),
                field("autoplay", "bool", "false", "Starts with the scene."),
                field("spatialize", "bool", "true", "Plays at the position of the entity. If off, it is the same everywhere."),
                field("min_distance", "float", "1", "Distance up to which it has full volume."),
                field("max_distance", "float", "40", "Distance from which it is silent."),
                choice("rolloff", &["linear", "logarithmic"], "linear", "Volume curve between min_distance and max_distance."),
                field("fade_in", "float", "0", "Fade-in time in seconds."),
                field(
                    "cone_angle",
                    "angle",
                    "360deg",
                    "Full angle of the cone along -Z in which it is heard.",
                ),
                share("occlusion", 100, "1", "How much walls between it and the listener muffle it, from 0 to 1."),
                share("reverb", 100, "1", "Reverb of the room around the listener, from 0 to 1."),
                method("play", &[], "void", "Starts the sound."),
                method("stop", &[], "void", "Stops the sound."),
            ],
        },
        Component {
            name: "AudioArea3D",
            doc: "Plays a sound where the listener is inside an area. The sound and room reverb fade outside the area.",
            members: &[
                ENABLED,
                choice("shape", &["box", "sphere"], "box", "Shape of the area. A sphere with different dimensions is an ellipsoid."),
                field("size", "vec3", "(6, 6, 6)", "Full dimensions of the area in meters, before entity scale."),
                field("sound", "asset", "\"\"", "Sound file for the area. May be empty for a reverb-only area."),
                share("volume", 200, "1", "Volume inside the area, from 0 to 2."),
                field("fade", "float", "1", "Meters outside the area over which the sound and reverb fade to silence."),
                field("loop", "bool", "true", "Repeat the sound while the listener is inside."),
                choice("bus", BUSES, "effects", "The audio bus that controls the volume."),
                group("reverb", "AudioArea3D.reverb", &[
                    choice("preset", &["off", "room", "hall", "cave", "valley"], "off", "The decay used when the value below is zero."),
                    share("wet", 100, "0.25", "Amount of reverb applied to sounds heard inside."),
                    field("decay", "float", "0", "Seconds for the reverb to decay by 60 dB. Zero uses the preset."),
                ], "Reverb of the area."),
            ],
        },
        Component {
            name: "Footsteps3D",
            doc: "Footstep sounds for a `CharacterBody3D` or anything else that moves on the ground. With an `Animator3D` below it, steps follow the feet of the model, otherwise the distance moved. Add a `FootstepSound3D` for each surface type.",
            members: &[
                ENABLED,
                field("audio", "asset", "\"\"", "The step sound for ground without a matching `FootstepSound3D`."),
                share("volume", 100, "0.6", "Volume of a step at full speed, from 0 to 1."),
                field("full_speed", "float", "6", "Speed at which steps have full volume, in m/s. Slower steps are quieter."),
                share("variation", 50, "0.08", "Random variation of the pitch, from 0 to 0.5."),
                field("stride", "float", "1", "Length of a step without a visible model, relative to the default for that speed."),
                field("landing", "float", "1.3", "Volume of a landing relative to a step at full speed. 0 is off."),
                field("max_distance", "float", "25", "Distance from which it is silent."),
                field("layer", "layers", "all", "Collision layers of the ground."),
            ],
        },
        Component {
            name: "FootstepSound3D",
            doc: "The sound of `Footsteps3D` for a surface type. Several for the same type alternate.",
            members: &[
                ENABLED,
                choice(
                    "surface",
                    GROUNDS,
                    "any",
                    "The surface type, or `any` for all without a sound of their own. The ground sets it with `surface` or a word in the name of the painted layer, the material or the entity, for example `gravel`. Brick uses the sound for stone if it has none.",
                ),
                field("audio", "asset", "\"\"", "The step sound."),
            ],
        },
        Component {
            name: "Streaming3D",
            doc: "How much of a scene larger than 1 km is loaded around the camera. The scene is loaded in cells even without it. One per scene is enough.",
            members: &[
                ENABLED,
                field("distance", "float", "0", "Distance from the camera within which cells are loaded, in meters. Simplified meshes are displayed behind it. `0` uses the distance of the quality preset."),
            ],
        },
        Component {
            name: "Area3D",
            doc: "A part of the scene in its own scene file, which can also be opened alone. The entities of the file are children of this entity. Only an entity at the root of the scene can have an area.",
            members: &[
                ENABLED,
                field("scene", "asset", "\"\"", "The 3D scene file. Its `Camera3D`, `DirectionalLight3D`, `Environment3D` and `Streaming3D` at the root are used only when it is opened alone."),
            ],
        },
        Component {
            name: "Landscape3D",
            doc: "A generated landscape around the origin with hills, rivers, forest and meadows, loaded in cells around the camera. Its plants and ground come from a `biome` prefab. One per scene.",
            members: &[
                ENABLED,
                field("biome", "asset", "\"\"", "The prefab with the plants and the ground: an entity with a `TreeStand3D` for each group of trees, one with a `GroundCover3D` for each plant on the ground, and one with a `Terrain3D` and its layers."),
                count("seed", 0, MOST, "1", "Random seed. The same number creates the same landscape."),
                field("size", "float", "4096", "Length of a side in meters. Rounded to a multiple of 256."),
                field("tree_density", "float", "480", "Trees per hectare, averaged over the landscape including water and meadows."),
                field("bush_density", "float", "48", "Bushes per hectare, averaged over the landscape including water and meadows."),
                field("edits", "asset", "\"\"", "Folder with the changes made by hand in Hex: painted ground, and removed or added plants."),
            ],
        },
        Component {
            name: "TreeStand3D",
            doc: "A group of trees in the biome of a `Landscape3D`, repeated all over the landscape. Every entity below it with a `Mesh3D` is a tree.",
            members: &[
                ENABLED,
                choice(
                    "habitat",
                    &["mixed", "bank", "edge", "snag"],
                    "mixed",
                    "Where it grows: in the forest, on banks, at the edge of meadows, or rarely in the forest for a stand with dead trees. A biome needs a `mixed` one.",
                ),
            ],
        },
        Component {
            name: "GroundCover3D",
            doc: "A plant or stone on the ground of a `Landscape3D`, with the model of the `Mesh3D` on the same entity. Belongs in the biome.",
            members: &[
                ENABLED,
                choice(
                    "kind",
                    &[
                        "grass", "flower", "fern", "small_fern", "scrub", "bush", "sapling", "roots", "debris", "branch", "deadwood", "rock",
                        "gravel", "reed", "cattail", "sedge",
                    ],
                    "grass",
                    "What it is, which decides where and how densely it is placed. A biome can have several of `flower`, `bush`, `debris` and `rock`, and one of each other kind.",
                ),
                share("moisture", 100, "0.5", "Preferred moisture of the ground for a `bush`, from 0 to 1. The other kinds ignore it."),
            ],
        },
        Component {
            name: "AudioListener3D",
            doc: "The position from which sounds are heard.",
            members: &[ENABLED, field("active", "bool", "true", "Whether this is the active listener.")],
        },
    ],
    roots: &[
        Root { name: "me", members: ENTITY, doc: "The entity of this behaviour." },
        Root { name: "nodes", members: &[], doc: "The entities below `me`, if their name is unique. Use a path for nested ones: `me.Hand.Hat`." },
        Root { name: "scene", members: &[], doc: "The top-level entities of the scene, by name." },
        Root {
            name: "world",
            members: &[QUERY, ALL, LOAD_AROUND],
            doc: "Everything in the scene.",
        },
        Root { name: "prefabs", members: &[], doc: "The prefabs of the project, by name." },
        Root { name: "environments", members: &[], doc: "The environment presets of the project, by name, for `environment.blend_to`." },
        Root { name: "materials", members: &[], doc: "The material files of the project, by name, for `Material3D.material`." },
        Root { name: "garments", members: &[], doc: "The garments of the project, by name, for `Outfit3D.wear`." },
        Root { name: "scenes", members: &[], doc: "The scenes of the project, by name, for `change_scene`." },
        Root { name: "layers", members: &[], doc: "The project's layers." },
        Root { name: "tags", members: &[], doc: "The project's tags." },
        Root { name: "actions", members: &[], doc: "The project's input actions." },
        Root { name: "input", members: &[
                method(
                    "axis",
                    &[param("action", "action")],
                    "float",
                    "From -1 to 1. `look_x` and `look_y` are the mouse movement since the last tick in pixels.",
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
                method("pointer", &[], "vec2", "Pointer position in the viewport. `(0, 0)` is the center, Y 1 is the top edge, X uses the same unit. The center while the mouse is captured."),
                method("capture_mouse", &[param("on", "bool")], "void", "Captures and hides the pointer."),
            ], doc: "The player's input." },
        CUTSCENE,
        Root { name: "physics3d", members: PHYSICS, doc: "Queries of the physics world, and explosions." },
        Root { name: "pipeline3d", members: PIPELINE, doc: "How the scene is rendered." },
        Root { name: "environment", members: ENVIRONMENT, doc: "The `Environment3D` of the scene: sky, light, fog, wind, weather and camera settings, for example `environment.fog.density = 0.02;`." },
        Root { name: "weather", members: WEATHER, doc: "The current weather of the scene. The groups `weather` and `wind` of the `Environment3D` contain the target values." },
        Root { name: "water3d", members: WATER, doc: "Queries of the lakes, pools and rivers of the scene." },
    ],
    shapes: &[
        Shape { name: "Entity", members: ENTITY, doc: "" },
        Shape { name: "Transform3D", members: TRANSFORM, doc: "" },
        Shape { name: "WearEffect3D", members: WEAR_EFFECT, doc: "One effect in `wear.effects` of a `Material3D`." },
        Shape {
            name: "Pose3D",
            members: &[value("position", "vec3", ""), value("rotation", "vec3", ""), value("scale", "vec3", "")],
            doc: "",
        },
        Shape { name: "Hit3D", members: HIT, doc: "The hit of a ray or sweep." },
        Shape {
            name: "Ray3D",
            members: &[
                read_only("from", "vec3", "The start in the world."),
                read_only("direction", "vec3", "The direction, with length 1."),
            ],
            doc: "The result of `screen_to_ray` of a `Camera3D`.",
        },
        Shape { name: "GroundUnder", members: UNDER, doc: "The ground at a position." },
        Shape { name: "Contact3D", members: CONTACT, doc: "The argument of `on_contact`." },
        Shape { name: "WaterAt", members: WATER_AT, doc: "The result of `at` of `water3d`." },
        Shape { name: "WaterTouch3D", members: WATER_TOUCH, doc: "The argument of `on_water`." },
        Shape { name: "Impact3D", members: IMPACT, doc: "The argument of `on_break`." },
    ],
    calls: &[
        method(
            "on_contact",
            &[param("contact", "Contact3D")],
            "void",
            "Called when a contact with the entity begins or ends. The contact has `entity` (the other one), `began`, `sensor`, `point`, `normal` and `surface`.",
        ),
        method(
            "on_water",
            &[param("touch", "WaterTouch3D")],
            "void",
            "Called when the entity enters or leaves water, not for each wave. The touch has `entity` (the water), `began`, `point` and `speed`.",
        ),
        method(
            "on_break",
            &[param("impact", "Impact3D")],
            "void",
            "Called when a part of a `Breakable3D` breaks off. Can be called several times. The impact has `entity` (the one that hit it), `point`, `impulse` and `chunks`.",
        ),
        method(
            "on_finished",
            &[param("clip", "text")],
            "void",
            "Called when an animation with `loop` off ends, with its name. The `Animator3D` is on this entity or one below it.",
        ),
        method(
            "on_animation_event",
            &[param("name", "text")],
            "void",
            "Called for each named event of an animation, listed in `events` of `figure.clips.hor`. The `Animator3D` is on this entity or one below it.",
        ),
        method(
            "on_ragdoll",
            &[one_of("state", FALLS)],
            "void",
            "Called when the `state` of a `Ragdoll3D` changes: `falling`, `lying`, `rising` or `up`. It is on this entity or one below it. Without a clip for getting up, `up` follows immediately.",
        ),
        method(
            "on_navigation",
            &[one_of("state", MOVES)],
            "void",
            "Called when the `state` of a `NavMeshAgent3D` changes: `standing`, `moving` or `stuck`. It is on this entity or one below it.",
        ),
        method(
            "on_locomotion",
            &[one_of("state", STEPS)],
            "void",
            "Called when the `state` of a `Locomotion3D` changes: `standing`, `moving`, `stumbling` or `down`. It is on this entity or one below it.",
        ),
        method(
            "on_day_phase",
            &[one_of("phase", DAY_PHASES)],
            "void",
            "Called on every entity when the phase of the day changes in an environment with `time_of_day`: `night`, `dawn`, `day` or `dusk`. `environment.day_phase` is the current one.",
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
    ]), SIMULATE_AHEAD, SET_FULLSCREEN, IS_FULLSCREEN, TWEEN],
};
