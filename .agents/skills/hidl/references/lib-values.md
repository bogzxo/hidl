# Library: numbers, text, lists, maps and colors

## Without a module

| Call | Gives | What it does |
| --- | --- | --- |
| `print(value: dynamic)` | unit | Writes to the output, without going to the next line. |
| `println(value: dynamic)` | unit | Writes a line to the output. |
| `read_line()` | text? | Waits for a line somebody types into the terminal and gives it without its end, or `null` when no more comes. A game has no terminal, so there it is always `null`. |

## Numbers, vectors and rotations

These need no module either. What these give for a `number` has the type that adding the numbers would give, so a `float` stays one and an `f32` too. Whole numbers stay whole in `abs`, `min`, `max` and `clamp`, and the others make a `float` of them. A unit is kept, as in `max(10deg, turn)`.

| Call | Gives | What it does |
| --- | --- | --- |
| `abs(x: number)` | number | The number without its sign. An `int` stays an `int`. |
| `min(a: number, b: number)` | number | The smaller of two numbers. |
| `max(a: number, b: number)` | number | The larger of two numbers. |
| `clamp(x: number, lo: number, hi: number)` | number | The number, but no smaller than `lo` and no larger than `hi`. Limits the wrong way round are swapped. |
| `lerp(a: number, b: number, t: number)` | number | The number between `a` and `b` at `t`, where 0 is `a` and 1 is `b`. A `t` outside of that goes on past them. `a` and `b` can be two vectors. |
| `move_toward(current: number, target: number, delta: number)` | number | A step from `current` to `target` by at most `delta`, which stops exactly there. Two vectors move along the line between them. |
| `floor(x: number)` | number | The next whole number down. |
| `ceil(x: number)` | number | The next whole number up. |
| `round(x: number)` | number | The nearest whole number. A half goes away from zero. |
| `sqrt(x: number)` | number | The square root. |
| `sin(x: number)` | number | The sine of an angle such as `90deg`. A number without a unit is in radians. |
| `cos(x: number)` | number | The cosine of an angle such as `90deg`. A number without a unit is in radians. |
| `tan(x: number)` | number | The tangent of an angle such as `90deg`. A number without a unit is in radians. |
| `asin(x: number)` | angle | The angle that has this sine, from `-90deg` to `90deg`. Takes -1 to 1. |
| `acos(x: number)` | angle | The angle that has this cosine, from `0deg` to `180deg`. Takes -1 to 1. |
| `atan(x: number)` | angle | The angle that has this tangent, from `-90deg` to `90deg`. |
| `atan2(y: number, x: number)` | angle | The angle of the direction `(x, y)`, from `-180deg` to `180deg`. `y` comes first. |
| `pi` | float | Half a turn in radians, 3.14159265. An angle such as `180deg` needs none. |
| `vec2(x: float, y: float)` | vec2 | A vector of two numbers. |
| `vec3(x: float, y: float, z: float)` | vec3 | A vector of three numbers. |
| `vec4(x: float, y: float, z: float, w: float)` | vec4 | A vector of four numbers. |
| `ivec2(x: int, y: int)` | ivec2 | A vector of two whole numbers. |
| `slerp(from: quat, to: quat, t: float)` | quat | The rotation between two at `t`, which turns at an even speed. |
| `nlerp(from: quat, to: quat, t: float)` | quat | The rotation between two at `t`. It costs less than `slerp`, and its speed isn't quite even. |
| `rotate_vec3(rotation: quat, v: vec3)` | vec3 | The vector turned by a rotation. The same as `rotation * v`. |
| `transform_point(m: mat4, point: vec3)` | vec3 | The point moved, turned and scaled by a matrix. |
| `transform_vector(m: mat4, v: vec3)` | vec3 | The vector turned and scaled by a matrix, but not moved. |
| `transpose(m: mat4)` | mat4 | The matrix with its rows as columns. |
| `inverse(of)` | dynamic | What undoes a `quat` or a `mat4`. |
| `normalize(v)` | dynamic | The same direction with a length of one, of a vector or a `quat`. |
| `dot(a, b)` | f32 | The dot product of two vectors of one size, or of two `quat`. |
| `cross(a: vec3, b: vec3)` | vec3 | The cross product of two `vec3`. For two `vec2` it is one number, the Z of that. |
| `length(v)` | f32 | How long a vector is. |
| `distance(a, b)` | f32 | How far two points are from each other. |

## math

| Call | Gives | What it does |
| --- | --- | --- |
| `math.exp(x: float)` | float | e to the power of the number. |
| `math.exp2(x: float)` | float | 2 to the power of the number. |
| `math.log(x: float)` | float | The natural logarithm. |
| `math.log2(x: float)` | float | The logarithm to the base 2. |
| `math.log10(x: float)` | float | The logarithm to the base 10. |
| `math.cbrt(x: float)` | float | The cube root. |
| `math.trunc(x: float)` | float | The number without what is behind its point. |
| `math.pow(x: float, y: float)` | float | The first number to the power of the second. |
| `math.hypot(x: float, y: float)` | float | How long the line from `(0, 0)` to `(x, y)` is. |

## random

| Call | Gives | What it does |
| --- | --- | --- |
| `random.int(from: int, to: int)` | int | A whole number by chance, from the first up to the second, with both. `random.int(1, 6)` throws a die. |
| `random.float(from: float, to: float)` | float | A number by chance, from the first up to the second. |
| `random.pick(items: list)` | dynamic | One item of the list by chance. An empty list is an error. |
| `random.shuffle(items: list)` | list | A new list with the items in an order by chance. |
| `random.seed(seed: int)` | unit | Where chance starts. The same number gives the same row of numbers again. |
| `random.bits(seed: int, index: int)` | int | A number that looks like chance, 64 bits of it. The same `seed` and `index` always give the same one. |
| `random.unit(seed: int, index: int)` | float | A number from 0 up to 1 that looks like chance. The same `seed` and `index` always give the same one. |

## value

| Call | Gives | What it does |
| --- | --- | --- |
| `core.value.typeof(value: dynamic)` | text | The name of the type a value has now, such as `"int"` or `"list"`. |

## format

| Call | Gives | What it does |
| --- | --- | --- |
| `core.format.render(template: text, values: list)` | text | Puts the values into the `{}` of the template, in their order. |

## text

| Call | Gives | What it does |
| --- | --- | --- |
| `core.text.trim(value: text)` | text | The text without the blanks at its start and end. |
| `core.text.upper(value: text)` | text | The text in capital letters. |
| `core.text.lower(value: text)` | text | The text in small letters. |
| `core.text.slice(value: text, start: int, end: int)` | text | The letters from `start` up to `end`, the first being 0. `end` isn't in it. |
| `core.text.starts_with(value: text, start: text)` | bool | Whether the text starts with the other one. |
| `core.text.ends_with(value: text, end: text)` | bool | Whether the text ends with the other one. |
| `core.text.replace(value: text, old: text, new: text)` | text | The text with `new` wherever `old` was. |
| `core.text.index_of(value: text, needle: text)` | int | How many letters are before the other text, or -1 if it is not in there. |
| `core.text.int(value: text)` | int | The whole number written in the text. `try core.text.int(typed) else 0` takes another one if there is none. |
| `core.text.float(value: text)` | float | The number written in the text, with or without a point. |
| `core.text.to_fixed(value: float, decimals: int)` | text | The number as a text with so many decimals. `core.text.to_fixed(2.5, 2)` is `"2.50"`. |
| `core.text.split(value: text, separator: text)` | list<text> | The parts of the text between the separators. |
| `core.text.join(items: list, separator: text)` | text | One text from the texts of a list, with the separator between them. |
| `core.text.repeat(value: text, times: int)` | text | The text so many times in a row. `core.text.repeat("-", 3)` is `"---"`. |

| Call | Gives | What it does |
| --- | --- | --- |
| `core.text.pad_end(value: text, width: int, fill: text?)` | text | The text with `fill` behind it until it has `width` letters, which are blanks if none is given. Makes columns. |
| `core.text.pad_start(value: text, width: int, fill: text?)` | text | The text with `fill` in front of it until it has `width` letters. `core.text.pad_start("7", 3, "0")` is `"007"`. |

## list

| Call | Gives | What it does |
| --- | --- | --- |
| `core.list.slice(value: list, start: int, end: int)` | list | The items from `start` up to `end`, the first being 0. `end` isn't in it. |
| `core.list.concat(left: list, right: list)` | list | A new list with the items of both. |
| `core.list.equal(left: list, right: list)` | bool | Whether both lists hold the same items in the same order, also in lists and maps inside of them. `==` only says whether they are one and the same list. |
| `core.list.reverse(value: list)` | list | A new list with the items from the last to the first. |
| `core.list.index_of(value: list, item: dynamic)` | int | The place of an item in the list, or -1 if it is not in there. |
| `core.list.sort(value: list)` | list | A new list with the smallest first. It holds numbers alone or texts alone. |

## map

| Call | Gives | What it does |
| --- | --- | --- |
| `core.map.keys(value: map)` | list<text> | The keys of the map as a list. |
| `core.map.values(value: map)` | list | The values of the map as a list. |
| `core.map.with(value: map, key: text, item: dynamic)` | map | A copy of the map in which the key has this value. |
| `core.map.without(value: map, key: text)` | map | A copy of the map that doesn't have the key. |
| `core.map.equal(left: map, right: map)` | bool | Whether both maps have the same keys with the same values, in any order. `==` only says whether they are one and the same map. |

## color

| Call | Gives | What it does |
| --- | --- | --- |
| `core.color.from_hex(hex: int)` | vec4 | The color of a number like `0xRRGGBB`, or `0xRRGGBBAA` with its opacity. |
| `core.color.oklch(l: float, c: float, h: angle)` | vec4 | A color from its lightness (0 to 1), its strength (from 0) and its hue as an angle. |
| `core.color.to_oklch(color: vec4)` | vec4 | The lightness, the strength, the hue in degrees and the opacity of a color. |
| `core.color.lighter(color: vec4, amount: float)` | vec4 | The color with this much more lightness, 0 to 1. |
| `core.color.darker(color: vec4, amount: float)` | vec4 | The color with this much less lightness, 0 to 1. |
| `core.color.gradient(from: vec4, to: vec4, steps: int)` | list | A list of `steps` colors that go evenly from one to the other. At least 2. |

## hidl

| Call | Gives | What it does |
| --- | --- | --- |
| `hidl.parse(source: text)` | dynamic | The value that a text in the way of HIDL stands for. |
| `hidl.stringify(value: dynamic)` | text | The value as a text in the way of HIDL, for `hidl.parse`. |
