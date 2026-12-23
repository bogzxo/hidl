# Completion catalogue and static editor features (WP-3.8)

WP-3.8 extends `hidl_services::Analysis` with the static IntelliSense catalogue
(IS1–IS15, IS17–IS24 & IS26) and static editor features driven by Salsa queries, C2 resolution,
and host-supplied `Knowledge` metadata.

## Completion catalogue coverage

| ID | Context | Backing source |
| --- | --- | --- |
| IS1 | Unset shape fields inside `Type { \| }`, required first | C2 shapes + `///` docs |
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
| IS15 | Missing enum `switch` arms as one snippet or individual arms | Workspace enums |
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

(IS25 runtime-observed member ranking uses `Analysis::set_runtime_evidence` and completes in WP-5.6.)

## Remaining gaps

- Live preview rendering (`hidl/preview`, `hidl/assetThumbnail`) and Hex designer write-back belong to WP-3.9 (Hex integration).
- Macro-expanded members in completion belong to WP-3.11 (depends on WP-6.7).
- Blame per value (`SC2`) and Git repo auto-indexing through `gix` belong to `hidl-git`.
- Golden completion tests per IS item are deferred while core porting is in progress.
