# Completion catalogue and static editor features (WP-3.8)

WP-3.8 extends `hidl_services::Analysis` with the static IntelliSense catalogue
(IS1–IS15, IS17–IS24 & IS26) and static editor features driven by Salsa queries, C2 resolution,
and host-supplied `Knowledge` metadata.

## Completion catalogue coverage

| ID | Context | Backing source |
| --- | --- | --- |
| IS1 | Unset struct fields inside `Type { \| }`, required first | C2 structs + `///` docs |
| IS2 | Bare enum members where target type is an enum (`loop_while: \|`) | Workspace enums |
| IS3 | Valid measurement units after numeric literals (`width: 50\|`) | `BUILTIN_UNITS` + field type |
| IS4 | Localisation keys `$...` and relative `$.` with text & width warning | `Knowledge.locales` + workspace locale files |
| IS5 | Asset paths in `asset("...")` and `assets.` | `Knowledge.assets` |
| IS6 | Theme & recent colours in `color` fields | `Knowledge.theme_colors` + theme files |
| IS7 | Motion strings (`"236P"`) with arrow previews (`↓↘→P`) | Workspace `Move` nodes + standard motions |
| IS8 | Typed cross-file references after `ref ` | Workspace declarations & moves |
| IS9 | Reusable `style` names after `:` on layout headers | Workspace `style` declarations |
| IS10 | Component kinds in layout bodies with required-property snippets | `Knowledge.component_kinds` / defaults |
| IS11 | Host API functions & types with `[effect]` / `[engine]` badges | Built-in `core.*`/`sys.*` + C7 `host_bindings` |
| IS12 | Unimported workspace symbols with auto-import `additional_edits` | Workspace top-level declarations |
| IS13 | Named call arguments with types and defaults | Workspace functions + host bindings |
| IS14 | Implicit `it.` members inside `.filter`/`.map` | Inferred collection element type |
| IS15 | Missing enum `match` arms as one snippet or individual arms | Workspace enums |
| IS17 | Annotations after `@` with parameter snippets | `BUILTIN_ANNOTATIONS` |
| IS18 | Component event handlers after `on ` | Component metadata |
| IS19 | State fields after `<=>` two-way binding | Visible variables & fields |
| IS20 | Capabilities inside `uses: [\|]` | `BUILTIN_CAPABILITIES` |
| IS21 | Golden test names inside `matches golden "\|"` | `Knowledge.golden_tests` |
| IS22 | Git tags/branches inside `at("\|", ...)` | `Knowledge.git_refs` |
| IS23 | Binding contracts inside `expects { \| }` | `Knowledge.contracts` |
| IS24 | Move timing frame values (`startup + active - 1` `fr`) | Workspace `Move` nodes |
| IS26 | Repeated property bundles & style suggestions | Workspace body frequency index |

After a dot the list has the members of what stands before it and nothing else. `analysis/receiver.rs` tells that
from the syntax trees alone, so the list doesn't wait until the file is resolved and works in the middle of an
unfinished expression. There are no postfix templates.

## Documents

Scenes, prefabs, `project.hor` and layouts have lists of their own, because what can be written there is not code.
They are tried first, in the order of `completions` in `analysis/completion.rs`. One that knows the place gives the
whole list, also an empty one, and nothing of the catalogue above is added.

| Where | What is offered | Code | Where it comes from |
| --- | --- | --- | --- |
| `*.scene.hor`, `*.prefab.hor` | entities, prefabs after `:`, components, their fields that aren't set yet, values, files between quotes, layers and tags | `analysis/world/documents.rs` | the engine tables `D2` and `D3`, the scripts of the workspace, the files of the project |
| `project.hor` | keys and values | `analysis/world/documents.rs` | the keys the engine reads |
| `*.layout.hor` | parts, properties, values, styles, what the scenes that show it have, after `include` the other layouts | `analysis/world/layouts.rs` | `layouts.txt` of `hidl-syntax` |
| `@if(`, `comptime if (` and what is behind `target.`, `config.`, `profile.` | names known while compiling | `analysis/world/staged.rs` | the compiler and the project |

- `layouts.txt` of `hidl-syntax` is written by a test of Hex from the code that reads a layout. The test fails when they
  differ. `HEX_WRITE_TABLES=1 cargo test --lib layout_table` in Hex writes it again.
- A test of the engine compares `D2` with what its components read, their types and their defaults.
- The space is a trigger character for the value behind `layer: ` and the event behind `on `. After anything else
  the answer is empty.
- Values bring the text of their field, and fields of scripts bring their `///` comment and their default.

(IS25 runtime-observed member ranking uses `Analysis::set_runtime_evidence` and completes in WP-5.6.)

## Places of a script

`analysis/world/places.rs` tells from the brackets and words around the caret whether a declaration, a statement or a
value can stand there, or only a word that goes on with a value. The words of the language, with what they do, are in
one table with their places. Some places have a list of their own: the events behind `on`, the members of a class and
a behaviour, the parts of `expects`, the names that stand for themselves, as the actions in `input.pressed()` and the tags in `world.query()`, and the values left in a `match`.
Where a new name is written nothing is offered.

## Whole lists

`tests/lists.rs` compares the list of each kind of place with the one in `tests/lists`, with its order and what
explains each entry. `HIDL_WRITE_LISTS=1 cargo test -p hidl-services --test lists` writes them again.

## Remaining gaps

- Live preview rendering (`hidl/preview`, `hidl/assetThumbnail`) and Hex designer write-back belong to WP-3.9 (Hex integration).
- Macro-expanded members in completion belong to WP-3.11 (depends on WP-6.7).
- Blame per value (`SC2`) and Git repo auto-indexing through `gix` belong to `hidl-git`.
