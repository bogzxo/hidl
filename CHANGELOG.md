# Change log

What is new in HIDL, and what a script or a project has to change when it takes a new version.

## Release 13, 26 December 2026

### What a project has to change

- **The wind belongs to the weather.** `wind_strength` and `wind_direction` are gone from the environment of a world. Add a `Weather` to the scene and set its wind there.
- **Leave out a mass or a friction that was only a guess.** The engine works both out from the size of a body and from `made_of`. A number in the scene still counts first, and `null` goes back to what the engine works out.
- **A strict script is asked about `null` wherever a value has to be there:** in a sum, an index, an argument, a result, a loop and a condition. Ask for it with `if x != null` or give a value for that case with `??`.
- **Units and names of layouts are no types any more.** A parameter of the type `s`, `ms`, `px`, `stack` or `label` is refused. Use `duration` for a time and `length` for a length in a layout.
- **A list isn't added to with a plus.** Write `core.list.concat(a, b)`, or `push` for one item.
- **A map has text as its key.** `map<int, text>` passed the check before and failed at the first write. It is refused now.
- **`hidl migrate` is gone.** Nothing is written in the oldest form of HIDL any more.
- Compiled files have a new version, so build a program again. A replay that was recorded with another build can take another course, and `hidl replay verify` says so.

### New

- Scenes and scripts know the weather with wind, rain, snow, mist, thunder and lightning, lakes and pools (`Water3D`) and rivers (`River3D`). `on_water` tells a script what falls into the water or comes out of it.
- `made_of` says what a collider, a material, a block or a painted layer consists of. A hit, a contact and the ground below a character tell it to scripts.
- `match` as a statement ends with its brace, as `if` does. The semicolon behind it isn't needed.
- Maps and comparisons take the name of an enum case alone, as in `{ door: Up }`, as lists did before.
- `@range` takes numbers with a point.
- `title_bar` and `button` can hold other parts in a layout.
- `Entity` is a type in 2D games too.
- `hidl build -o name` adds `.exe` on Windows.
- W006 warns of a printed text that has the name of a value in braces and no `$` in front of it.

### Better

- `hidl check` links the scripts of a project once and uses all cores.
- Many mistakes that only showed while the game ran are found by the check: a case that an enum doesn't have, a value of the wrong type for a field of a component, a misspelled annotation, a function that waits and is called outside of a function.
- A fault says which values don't go together. Many habits of other languages are answered with the way HIDL writes them.
- Functions that wait go on after a save, also when classes, structs or enums were added, moved or taken out.
- Seconds are a `duration` wherever one is wanted.
- The scripts keep their autocomplete while somebody writes in `project.hor`. Dependencies, lints, types, enum cases and imports are offered where they fit.
- The formatter leaves block comments where they were written.
- A settings or data file that has lost its last bracket is read when its lines say where everything belongs.
