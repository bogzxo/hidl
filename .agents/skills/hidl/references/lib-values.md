# Library: numbers, text, lists, maps and colors

## Without a module

| Call | Returns | Description |
| --- | --- | --- |
| `print(value: dynamic)` | unit | Writes to the output without a line break. |
| `println(value: dynamic)` | unit | Writes a line to the output. |
| `read_line()` | text? | Waits for a line of input in the terminal and returns it without the line break, or `null` at the end of the input. Always `null` in a game. |

## Numbers, vectors and rotations

Available without a module. For `number` arguments, the result has the type of their sum: `float` stays `float` and `f32` stays `f32`. `abs`, `min`, `max` and `clamp` keep integers, all others convert them to `float`. Units are kept, for example `max(10deg, turn)`.

| Call | Returns | Description |
| --- | --- | --- |
| `abs(x: number)` | number | The absolute value. Returns an `int` for an `int`. |
| `min(a: number, b: number)` | number | The smaller of two numbers. |
| `max(a: number, b: number)` | number | The larger of two numbers. |
| `clamp(x: number, lo: number, hi: number)` | number | Limits the number to the range `lo` to `hi`. Reversed limits are swapped. |
| `lerp(a: number, b: number, t: number)` | number | Interpolates linearly between `a` (at `t` 0) and `b` (at `t` 1). `t` outside of that range extrapolates. Also works with vectors. |
| `move_toward(current: number, target: number, delta: number)` | number | Moves `current` towards `target` by at most `delta`, without overshooting. Vectors move in a straight line. |
| `floor(x: number)` | number | Rounds down to an integer. |
| `ceil(x: number)` | number | Rounds up to an integer. |
| `round(x: number)` | number | Rounds to the nearest integer. Halves round away from zero. |
| `sqrt(x: number)` | number | The square root. |
| `sin(x: number)` | number | The sine of an angle, for example `90deg`. A number without a unit is in radians. |
| `cos(x: number)` | number | The cosine of an angle, for example `90deg`. A number without a unit is in radians. |
| `tan(x: number)` | number | The tangent of an angle, for example `90deg`. A number without a unit is in radians. |
| `asin(x: number)` | angle | The arcsine as an angle from `-90deg` to `90deg`. The argument must be -1 to 1. |
| `acos(x: number)` | angle | The arccosine as an angle from `0deg` to `180deg`. The argument must be -1 to 1. |
| `atan(x: number)` | angle | The arctangent as an angle from `-90deg` to `90deg`. |
| `atan2(y: number, x: number)` | angle | The angle of the direction `(x, y)`, from `-180deg` to `180deg`. `y` is the first argument. |
| `pi` | float | Pi, 3.14159265. Not needed for angles with a unit, for example `180deg`. |
| `vec2(x: float, y: float)` | vec2 | A vector of two numbers. |
| `vec3(x: float, y: float, z: float)` | vec3 | A vector of three numbers. |
| `vec4(x: float, y: float, z: float, w: float)` | vec4 | A vector of four numbers. |
| `ivec2(x: int, y: int)` | ivec2 | A vector of two integers. |
| `slerp(from: quat, to: quat, t: float)` | quat | Interpolates between two rotations at constant speed. |
| `nlerp(from: quat, to: quat, t: float)` | quat | Interpolates between two rotations. Faster than `slerp`, but the speed isn't constant. |
| `rotate_vec3(rotation: quat, v: vec3)` | vec3 | Rotates a vector. Same as `rotation * v`. |
| `transform_point(m: mat4, point: vec3)` | vec3 | Transforms a point with a matrix: position, rotation and scale. |
| `transform_vector(m: mat4, v: vec3)` | vec3 | Transforms a vector with a matrix: rotation and scale, without position. |
| `transpose(m: mat4)` | mat4 | The transposed matrix. |
| `inverse(of)` | dynamic | The inverse of a `quat` or a `mat4`. |
| `normalize(v)` | dynamic | The vector or `quat` with a length of 1. |
| `dot(a, b)` | f32 | The dot product of two vectors of the same size or of two `quat`. |
| `cross(a: vec3, b: vec3)` | vec3 | The cross product of two `vec3`. For two `vec2`, the Z component as a number. |
| `length(v)` | f32 | The length of a vector. |
| `distance(a, b)` | f32 | The distance between two points. |

## math

| Call | Returns | Description |
| --- | --- | --- |
| `math.exp(x: float)` | float | e raised to the power of the number. |
| `math.exp2(x: float)` | float | 2 raised to the power of the number. |
| `math.log(x: float)` | float | The natural logarithm. |
| `math.log2(x: float)` | float | The logarithm to the base 2. |
| `math.log10(x: float)` | float | The logarithm to the base 10. |
| `math.cbrt(x: float)` | float | The cube root. |
| `math.trunc(x: float)` | float | The number without its decimals. |
| `math.pow(x: float, y: float)` | float | The first number raised to the power of the second. |
| `math.hypot(x: float, y: float)` | float | The length of the vector `(x, y)`. |

## random

| Call | Returns | Description |
| --- | --- | --- |
| `random.int(from: int, to: int)` | int | A random integer between two numbers, both included. `random.int(1, 6)` rolls a die. |
| `random.float(from: float, to: float)` | float | A random number between two numbers. |
| `random.pick(items: list)` | dynamic | A random item of the list. Fails if the list is empty. |
| `random.shuffle(items: list)` | list | Returns a new list with the items in random order. |
| `random.seed(seed: int)` | unit | Sets the random seed. The same seed gives the same sequence. |
| `random.bits(seed: int, index: int)` | int | A 64-bit pseudorandom number. The same `seed` and `index` always give the same number. |
| `random.unit(seed: int, index: int)` | float | A pseudorandom number from 0 (inclusive) to 1 (exclusive). The same `seed` and `index` always give the same number. |

## value

| Call | Returns | Description |
| --- | --- | --- |
| `core.value.typeof(value: dynamic)` | text | The name of the value's type at runtime, for example `"int"` or `"list"`. |

## format

| Call | Returns | Description |
| --- | --- | --- |
| `core.format.render(template: text, values: list)` | text | Inserts the values into the `{}` placeholders of the template, in order. |

## text

| Call | Returns | Description |
| --- | --- | --- |
| `core.text.trim(value: text)` | text | Removes whitespace at the start and end. |
| `core.text.upper(value: text)` | text | Converts the text to uppercase. |
| `core.text.lower(value: text)` | text | Converts the text to lowercase. |
| `core.text.slice(value: text, start: int, end: int)` | text | The characters from `start` (inclusive, starting at 0) to `end` (exclusive). |
| `core.text.starts_with(value: text, start: text)` | bool | Whether the text starts with the other text. |
| `core.text.ends_with(value: text, end: text)` | bool | Whether the text ends with the other text. |
| `core.text.replace(value: text, old: text, new: text)` | text | Replaces every `old` with `new`. |
| `core.text.index_of(value: text, needle: text)` | int | The index of the other text, or -1 if it isn't found. |
| `core.text.int(value: text)` | int | Parses an integer. Use `try core.text.int(typed) else 0` for a fallback value. |
| `core.text.float(value: text)` | float | Parses a number, with or without decimals. |
| `core.text.to_fixed(value: float, decimals: int)` | text | Formats a number with a fixed number of decimals. `core.text.to_fixed(2.5, 2)` is `"2.50"`. |
| `core.text.split(value: text, separator: text)` | list<text> | Splits the text at each separator. |
| `core.text.join(items: list, separator: text)` | text | Joins the texts of a list with a separator. |
| `core.text.repeat(value: text, times: int)` | text | Repeats the text. `core.text.repeat("-", 3)` is `"---"`. |

| Call | Returns | Description |
| --- | --- | --- |
| `core.text.pad_end(value: text, width: int, fill: text?)` | text | Adds `fill` at the end until the text has `width` characters. The default is a space. |
| `core.text.pad_start(value: text, width: int, fill: text?)` | text | Adds `fill` at the start until the text has `width` characters. `core.text.pad_start("7", 3, "0")` is `"007"`. |

## list

| Call | Returns | Description |
| --- | --- | --- |
| `core.list.slice(value: list, start: int, end: int)` | list | The items from `start` (inclusive, starting at 0) to `end` (exclusive). |
| `core.list.concat(left: list, right: list)` | list | Returns a new list with the items of both lists. |
| `core.list.equal(left: list, right: list)` | bool | Whether both lists have the same items in the same order, including nested lists and maps. `==` compares lists by identity. |
| `core.list.reverse(value: list)` | list | Returns a new list with the items in reverse order. |
| `core.list.index_of(value: list, item: dynamic)` | int | The index of an item, or -1 if it isn't found. |
| `core.list.sort(value: list)` | list | Returns a new list in ascending order. The list must contain only numbers or only text. |

## map

| Call | Returns | Description |
| --- | --- | --- |
| `core.map.keys(value: map)` | list<text> | The keys of the map as a list. |
| `core.map.values(value: map)` | list | The values of the map as a list. |
| `core.map.with(value: map, key: text, item: dynamic)` | map | Returns a copy of the map with this value for the key. |
| `core.map.without(value: map, key: text)` | map | Returns a copy of the map without the key. |
| `core.map.equal(left: map, right: map)` | bool | Whether both maps have the same keys and values, in any order. `==` compares maps by identity. |

## color

| Call | Returns | Description |
| --- | --- | --- |
| `core.color.from_hex(hex: int)` | vec4 | Creates a color from a number, `0xRRGGBB` or `0xRRGGBBAA` with opacity. |
| `core.color.oklch(l: float, c: float, h: angle)` | vec4 | Creates a color from lightness (0 to 1), chroma (from 0) and hue (an angle). |
| `core.color.to_oklch(color: vec4)` | vec4 | The lightness, chroma, hue in degrees and opacity of a color. |
| `core.color.lighter(color: vec4, amount: float)` | vec4 | Increases the lightness by an amount from 0 to 1. |
| `core.color.darker(color: vec4, amount: float)` | vec4 | Decreases the lightness by an amount from 0 to 1. |
| `core.color.gradient(from: vec4, to: vec4, steps: int)` | list | Returns a list of `steps` colors evenly spaced between two colors. The minimum is 2. |

## hidl

| Call | Returns | Description |
| --- | --- | --- |
| `hidl.parse(source: text)` | dynamic | Parses HIDL data from text. |
| `hidl.stringify(value: dynamic)` | text | Converts the value to HIDL data text for `hidl.parse`. |
