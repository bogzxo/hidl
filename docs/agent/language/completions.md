# Completion catalogue and static editor features

`hidl_services::Analysis` implements static IntelliSense completions (`IS1`–`IS15`, `IS17`–`IS24`, `IS26`) backed by Salsa queries, name resolution, and host-supplied `Knowledge` metadata.

## Completion catalogue coverage

| ID | Context | Backing source |
| --- | --- | --- |
| IS1 | Unset struct fields inside `Type { \| }`, required first | Struct definitions + `///` docs |
| IS2 | Bare enum members where target type is an enum (`loop_while: \|`) | Workspace enums |
| IS3 | Valid measurement units after numeric literals (`width: 50\|`) | `BUILTIN_UNITS` + field type |
| IS4 | Localization keys `$...` and relative `$.` with text and width warning | `Knowledge.locales` + workspace locale files |
| IS5 | Asset paths in `asset("...")` | `Knowledge.assets` |
| IS6 | Theme and recent colors in `color` fields | `Knowledge.theme_colors` + theme files |
| IS7 | Motion strings (`"236P"`) with arrow previews (`↓↘→P`) | Workspace `Move` nodes + standard motions |
| IS8 | Typed cross-file references after `ref ` | Workspace declarations and moves |
| IS9 | Reusable `style` names after `:` on layout headers | Workspace `style` declarations |
| IS10 | Component kinds in layout bodies with required-property snippets | `Knowledge.component_kinds` / defaults |
| IS11 | Host API functions and types with `[effect]` / `[engine]` badges | Built-in `core.*`/`sys.*` + host bindings |
| IS12 | Unimported workspace symbols with auto-import `additional_edits` | Workspace top-level declarations |
| IS13 | Named call arguments with types and defaults | Workspace functions + host bindings |
| IS14 | Implicit `it.` members inside `.filter`/`.map` | Inferred collection element type |
| IS15 | Missing enum `match` arms as one snippet or individual arms | Workspace enums |
| IS17 | Annotations after `@` with parameter snippets | `BUILTIN_ANNOTATIONS` |
| IS18 | Component event handlers after `on ` | Component metadata |
| IS19 | State fields after `<=>` two-way binding | Visible variables and fields |
| IS20 | Capabilities inside `uses: [\|]` | `BUILTIN_CAPABILITIES` |
| IS21 | Golden test names inside `matches golden "\|"` | `Knowledge.golden_tests` |
| IS22 | Git tags and branches inside `at("\|", ...)` | `Knowledge.git_refs` |
| IS23 | Binding contracts inside `expects { \| }` | `Knowledge.contracts` |
| IS24 | Move timing frame values (`startup + active - 1` `fr`) | Workspace `Move` nodes |
| IS26 | Repeated property bundles and style suggestions | Workspace body frequency index |

- Member completion after `.` returns only receiver members using syntax trees via `analysis/receiver.rs`, working mid-expression before full resolution.
- Postfix templates aren't used.
- `IS25` runtime-observed member ranking reads evidence supplied through `Analysis::set_runtime_evidence`.

## Documents

Document handlers run before the general catalogue in the order listed in `completions` (`analysis/completion.rs`). When a document handler matches a position, it returns the complete list (even if empty) without merging general catalogue items.

| Document | Offered items | Implementation | Source |
| --- | --- | --- | --- |
| `*.scene.hor`, `*.prefab.hor` | Entities, prefabs after `:`, components, unset fields, values, quoted paths, layers, tags | `analysis/world/documents.rs` | Engine tables `D2`/`D3`, workspace scripts, project files |
| `project.hor` | Manifest keys and values | `analysis/world/documents.rs` | Engine manifest schema |
| `*.layout.hor` | Elements, properties, values, styles, scene members, layout paths after `include` | `analysis/world/layouts.rs` | `layouts.txt` in `hidl-syntax` |
| `@if(`, `comptime if (`, `target.`/`config.`/`profile.` | Compile-time symbols | `analysis/world/staged.rs` | Compiler and project manifest |

- `layouts.txt` in `hidl-syntax` is verified and regenerated in Hex via `HEX_WRITE_TABLES=1 cargo test --lib layout_table`.
- Engine tests check `D2` against component field names, types, and defaults.
- Space acts as a completion trigger only after `layer: ` and `on `, returning an empty list elsewhere.
- Value completions include field docs, and script field completions include `///` comments and defaults.

## Places of a script

- `analysis/world/places.rs` inspects surrounding tokens and brackets to classify whether a declaration, statement, expression, or continuation is valid at the caret.
- Language keywords and descriptions live in one table keyed by syntactic context.
- Dedicated lists cover `on` events, class and behaviour members, `expects` entries, bare names (`input.pressed()`, `world.query()`), and remaining `match` arms.
- Positions declaring a new identifier offer no completions.

## Whole lists

- `tests/lists.rs` verifies each context's full completion list, ordering, and descriptions against `tests/lists`.
- Regenerate golden lists with `HIDL_WRITE_LISTS=1 cargo test -p hidl-services --test all lists::`.

## Remaining gaps

- Live preview rendering (`hidl/preview`, `hidl/assetThumbnail`) and designer write-back are defined in [hex-protocol.md](hex-protocol.md).
- Macro-expanded completion members aren't implemented.
- Value-level Git blame (`SC2`) and `gix` indexing live in `hidl-git`.
