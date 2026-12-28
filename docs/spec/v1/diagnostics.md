# Codes

Each message has a code, a place and a sentence that says what is wrong or what to
write instead. The letter says where it was found:

| Letter | Found | Then |
| --- | --- | --- |
| L, P | while reading a file | nothing runs |
| R, T, C | while checking a project | nothing runs |
| W | while checking a project | it runs, and a line of it may not do what was meant |
| S | while compiling | it runs, and a line of it takes longer than it has to |
| V | while a script runs | the function ends, see [faults](evaluation.md#waiting-and-faults) |

The hints about speed stand in a [table of their own](#speed). A project sets with
[`lints`](build.md#the-project-file) how loud S001 to S007 and W004 to W024 are, and a
comment behind the line or above it, `// hidl: allow(W008)`, silences one there.
All that is wrong is told at once, in the order of the files. What only follows from
another mistake is left out.

## Diagnostics

| Code | What is wrong |
| --- | --- |
| L001 | A sign that no script has, a letter such as `é` in a name, a text in single quotes, or bytes that aren't UTF-8 |
| L002 | A number that isn't written right, such as `0x` or `9__8` |
| L003 | A text or a comment without an end, or a wrong `\` in a text |
| P001 | A bracket that is never closed |
| P002 | A `;` or a `,` is missing |
| P003 | Something else belongs here, such as a value, a type or a name |
| P004 | Something that can't stand in this place, or stands there twice |
| P005 | `=` behind something that can't be set, `return` outside a function, `break` outside a loop |
| P007 | An old form or one from another language. The message has the right one |
| R001 | A name that nobody knows, or that means several things |
| R002 | A name that isn't public |
| R003 | A name that is there already |
| R004 | Something is read before it has a value, or defaults or [type aliases](types.md#declarations) that need each other |
| T003 | A field that doesn't exist, is there twice, or is missing |
| T004 | Units that don't go together, such as a length and a time |
| T005 | A `motion` that isn't written right |
| T006 | A `match` that leaves a case out, or a case that is never reached |
| T007 | An `entry` of a project that isn't a function, or takes or gives something else than a program can. `@scene(…)` in front of something else than a test, or in front of a test with parameters |
| T008 | A row of a table with too many or too few values, or a wrong head |
| T009 | A number that doesn't fit its type |
| T010 | A value of the wrong type, or a call that doesn't fit |
| T011 | Something a layout can't show |
| T014 | A type is missing. It is an error in `strict` and a warning in `checked` |
| T015 | A `{ … }` without a struct. Only `strict` asks for it |
| T016 | A value that may be `null` is used as if it were there |
| T019 | A part of the game that doesn't exist, such as a file, a layer, a component or a member of the engine |
| T020 | HIDL [doesn't have this yet](README.md#not-there-yet) |
| T021 | A behaviour says `for` a prefab or a scene, and isn't there. A test in a scene that doesn't exist |
| T022 | An entity lacks what a behaviour on it expects |
| T023 | A prefab that an entity can't be made from: it doesn't exist, two have its name, it is a scene, it is made from itself, or one of the two is 2D and the other 3D. Or a preset of the environment that builds on itself |
| T024 | Something moves an entity that has to stay where it is, because one of its components has a [`@fixed`](games.md#what-has-to-stay-where-it-is). The error is at what moves it, and names the entity |
| T025 | The end of a [range](types.md#ranges) changes something, waits, reaches out of the program or gives something else each time. What stands behind an [`assert`](evaluation.md#assert) outside of a test does, or behind a [rule](evaluation.md#rules). An `invariant` names something that isn't part of the object |
| T026 | Only in an editor, and no mistake: the types of this script aren't checked yet, because another script can't be read. It names that one |
| C001 | An object is given to another thread, or a `thread func` uses its `this`, takes an object or gives one |
| C002 | A function for another thread uses a variable from around it |
| C003 | Another thread calls the engine, or what belongs to the thread of the program, or it makes an object whose `on change` waits, or waits for a time |
| C004 | A `var` of a file is used in another thread |
| C005 | An `@if` or an option that doesn't fit, or the scene is used in another thread |
| C006 | A field that `project.hor` doesn't know. The message names all of them |
| W004 | A line that a published game leaves out changes the game |
| W005 | A script puts the path of a file together, or takes a prefab from a plain `text`, so a published game may lack that file |
| W006 | A printed text holds the name of a value in braces and has no `$` in front of it |
| W007 | A value that nothing takes, such as `a == 4;` alone in a line or `"big"` at the end of an `if` that more lines follow |
| W008 | A `let` or a `var` in a function that nothing reads. A name that begins with `_` says that this is meant |
| W009 | A line that is never reached, because what stands above it always leaves, or because `destroy(me)` has ended the behaviour before a wait is over |
| W010 | An entity of a scene has a `NavMeshAgent3D`, and nothing in the scene has a `NavMesh3D` on which it could find a path |
| W011 | A scene lacks a marker that the `@needs` of its kind asks for |
| W012 | An `on_pressed` or `on_changed` of a layout with a name that no script asks for, so nothing happens there |
| W013 | An `async func` or a function that waits is called in `on tick` or `on fixed_tick` with nothing in front of it, so that a new one begins each time while the ones before still run |
| W014 | The condition of a `once` or a `when` in a loop asks for the item of the loop. There is one memory for all items, so the first one counts for the others too |
| W015 | A hook `on change` sets its own variable behind an `await`, where that calls the hook again |
| W016 | A hook `on change` belongs to a list or a map that nothing sets. What is put into it stays in the same one, so the hook never runs |
| W017 | A `bool` is only there to remember that something ran already, or whether a condition was true before. `once` and `when` do that by themselves. This one is a hint |
| W018 | A `while true` in a behaviour has nothing in it that ends it or waits, so the game would stand still. `await 1fr;` in it goes on in the next tick |
| W019 | `this.coins += await this.count();` reads the field before the wait and sets it behind it, so what others change in between is lost. `let more = await this.count(); this.coins += more;` keeps both |
| W020 | A component, a value or a call has no effect where it stands: an `Animator3D` without a `Mesh3D` beside it, `wind` for particles without `drag`, a value that its `@when` hides, or `on_contact` in a script on an entity that nothing can touch. It is told only where that is sure, so not for a value that a script sets and not in a prefab that others complete |
| W021 | `for i in 0 to items.length` with `items[i]` in it goes one place too far. `0..items.length` stops at the last one |
| W022 | A range between whole numbers that ends with `+ 1`, as `1..n + 1`. `1 to n` says the same. This one is a hint |
| W023 | A function `test_…` that nothing calls. A test is written `test "…" { … }` |
| W024 | A [test](build.md#tests) without `assert`, `throw` or a call, so that nothing in it can fail |
| V001 | A whole number divided by 0 |
| V002 | A value of the wrong type |
| V003 | An index outside the list, the text or the range |
| V004 | A member of `null`, one that doesn't exist, or a change to one that can only be read |
| V005 | Something that isn't there any more |
| V006 | Too many steps, too deep, too much memory, or stopped from outside |
| V007 | The computer said no, for example to a file, or a call of the engine failed |
| V008 | Something is read before it has a value |
| V009 | A function that a new version of the script doesn't have, or one that waited and can't go on beside it |
| V010 | What the script itself found wrong, with the text behind its `throw` |
| V011 | A value that is outside of its [range](types.md#ranges), or an [`ensures` or an `invariant`](evaluation.md#rules) that isn't so |
| V012 | A value outside of its range that a function was given, or a [`requires`](evaluation.md#rules) that isn't so. It is told at the line that called it |
| V013 | An [`assert`](evaluation.md#assert) that isn't so |

## Speed

`hidl check --perf-report` shows these for a project, and the editor and `hidl check`
for a script on its own. They never stop a program unless the
[project](build.md#the-project-file) says so with `lints`.

| Code | What costs time |
| --- | --- |
| S001 | Calculating with a value whose type isn't known |
| S002 | A parameter without a type, although all calls give the same one |
| S003 | `freeze` in a loop |
| S004 | A list, an object or a function is made in a loop |
| S005 | `f32` and `f64` in one calculation |
| S006 | An index of a buffer that is checked each time |
| S007 | A function that a built program doesn't have as machine code, and why. Without `--perf-report` only a project hears of it that sets it to `warn` or `deny` |
