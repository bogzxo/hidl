# HIDL protocol extensions for Hex

`hidl lsp` serves `hidl/*` JSON-RPC requests alongside standard LSP on the same connection. Protocol version `1` is advertised in `capabilities.experimental.hidl.protocol` of the `initialize` response.

- Implementation files live in `rust/crates/hidl-services/src/lsp/hex.rs` for wire handlers, `src/analysis/design.rs` for tree and values, `src/analysis/preview.rs` for static preview, and `src/analysis/designer.rs` for write-back edits.

## Launch and setup

- Transport uses `hidl lsp --stdio` by default, or loopback-only `hidl lsp --tcp 127.0.0.1:0`.
- Language ID is `hidl`, covering `*.hor` and `project.hor`.
- `initialize.initializationOptions` accepts all standard [lsp.md](lsp.md) fields plus `assetRoots` and `componentKinds`.
- `assetRoots` is a `string[]` of `file://` URIs, absolute paths, or workspace-relative paths searched first by `hidl/assetThumbnail`.
- `componentKinds` supplies `Array<{ name, required?: string[], events?: string[], doc? }>` for `IS10` and `IS18` completions.
- `hidl/updateKnowledge` accepts the same options object at run time.
- Document versions come from `textDocument/didOpen` and `didChange`, and responses return `version: null` for unopened documents.

## Values

Every property value is a tagged JSON object whose `type` tag is authoritative. `int` values are JSON integers, while `float` values always print with a decimal point (`1` vs `1.0`).

| `type` | Fields | HIDL |
| --- | --- | --- |
| `int` | `value` (integer) | `1`, `0x10` on a non-color property |
| `float` | `value` (number) | `1.0`, `2e3` |
| `measure` | `value`, `integral` (bool), `unit` | `50px` (`integral: true`), `0.5s` |
| `size` | `width`, `height` | `1600x900` |
| `version` | `value` | `1.2.3` |
| `bool` | `value` | `true` |
| `null` | | `null` |
| `text` | `value` | `"Start"` |
| `color` | `color {red, green, blue, alpha}` (0..1), `literal`? | `0xff8800` on a color property |
| `locale` | `key`, `relative`, `arguments` | `$menu.start`, `$.start` |
| `asset` | `path` | `asset("ui/button.png")` |
| `word` | `value` | `horizontal`, a theme color name |
| `path` | `value` | `theme.accent`, `state.title` |
| `reference` | `value` | `ref moves.jab` |
| `tuple` | `items` | `(8, 4)` |
| `list` | `items` | `["Ryu", "Ken"]` |
| `object` | `fields: [{name, value}]` | `{ hp: 100 }` |
| `component` | | Value is a child component (see `slot`) |
| `expression` | `source` | Anything requiring runtime evaluation |

- Valid units: `deg`, `px`, `em`, `pt`, `fr`, `ms`, `s`, `%`.
- Color properties are `color`, `tint`, `outline`, `accent`, and names ending in `_color`.

## `hidl/capabilities`

Takes no parameters and returns the `experimental.hidl` capability block: `protocol`, `methods`, `designer` (`operations`, `versioned`, `atomic`, `preservesComments`, `maxOperations`), `preview` (`evaluation: "static"`, `executesCode: false`, `maxTemplateItems: 64`, `maxTemplateNesting: 2`, `samples: "@preview"`), `liveValues` (`available: false`, `reason`), `assetThumbnail` (`imageFormats`, `maxInlineBytes`, `decodesPixels: false`), and `values` (`types`, `units`).

## `hidl/layoutTree`

Params: `{ textDocument: { uri }, position? }`. Result:

```json
{ "uri": "...", "version": 7, "isLayout": true, "hasErrors": false, "truncated": false,
  "nodes": [Node], "styles": [{ "name", "range", "properties": [Property] }],
  "selected": "0.1" }
```

`selected` is the innermost component ID at `position` (or `null`). `Node` schema:

```json
{ "id": "0.1", "kind": "stack", "name": "menu", "style": "panel_style", "slot": null,
  "range", "kindRange", "nameRange", "styleRange", "bodyRange",
  "properties": { "direction": "vertical" },
  "propertyList": [{ "name", "kind": "field|flag|computed|binding|spread",
                     "value": Value, "source", "range", "valueRange" }],
  "handlers": ["click"], "annotations": [{ "name", "source", "range" }],
  "preview": [{ "name", "value": Value }],
  "repeat": { "variable", "index", "iterable", "range" },
  "condition": { "source", "negated", "range" },
  "comments": ["// Main menu column"], "children": [Node] }
```

- Node IDs are dot-separated child index paths (`"0"` is the root) valid only for the returned `version`.

## `hidl/nodeAt`

Params: `{ textDocument: { uri }, position }`. Result: `{ uri, version, node }`, where `node` is the innermost component ID or `null`.

## `hidl/preview`

Params: `{ textDocument: { uri }, maxItems?, templateNesting?, samples? }`.

- Evaluation is strictly static: no code executes, no host binding runs, and no file outside the server workspace is read.
- Styles (`: style` and `...style`) apply underneath a component's own properties.
- Localization keys and theme colors resolve from host knowledge plus workspace theme and locale files.
- `@preview { ... }` sample data drives `for` repeats and identifier bindings.
- Containers with `template` and `preview_count` emit stand-in items (capped at 64 items and 2 template levels, with `delay = index * stagger` seconds).
- Included files (`include`) render read-only, and runtime-only values set `dynamic: true` while preserving their source text.
- Result: `{ uri, version, isLayout, hasErrors, truncated, roots: [PNode], problems, files }`.
- `PNode` fields: `id` (present only for components in the previewed document), `uri`, `sourceId`, `range`, `origin` as `document|include|template|repeat`, `item`?, `delay`?, `standIn`, `kind`, `name`, `style`, `slot`, `conditional`, `properties`, `handlers`, and `children`.
- Each property holds `name`, `kind`, `value`, `layer` (`own|style|sample`, with `style` naming the source style), `dynamic`, `text`?, `color`?, `asset`? with `path`/`kind`/`indexed`, `warning`?, `uri`, and `range`.
- `problems[]` entries hold `{ code, uri, range?, message }` with codes `syntax`, `missing-file`, `include-cycle`, `include-depth`, `unknown-style`, `style-cycle`, `missing-locale`, and `item-limit`.

## `hidl/swatches`

Params: `{ textDocument: { uri } }`. Result: `{ uri, version, document, theme }`, where `document[]` holds `{ range, color, literal, presentations }` for every color literal and `theme[]` holds `{ name, hex, color, recent, source: "host"|"workspace" }`.

## `hidl/assetThumbnail`

Params: `{ path, textDocument?: { uri }, inline?, maxInlineBytes? }`.

- `path` must be relative with no `..` segments.
- Lookup searches `assetRoots`, then the document's directory, then workspace folders, verifying after symlink resolution that the target remains inside its matched root.
- Result holds `{ path, kind, indexed, exists }`, plus when found `uri`, `bytes`, `modified` in Unix ms, `cacheKey`, optional header-only `image` with `format`/`width`/`height` (without pixel decoding), and `tooLarge`?.
- When `inline: true` is passed, the result includes base64 `data` up to 4 MiB or `inlineSkipped`.

## `hidl/designerEdit`

Params:

```json
{ "textDocument": { "uri": "...", "version": 7 },
  "operations": [
    { "op": "setProperty", "node": "0.1", "name": "spacing", "value": { "type": "int", "value": 8 } },
    { "op": "removeProperty", "node": "0.1", "name": "padding" },
    { "op": "insertComponent", "parent": "0", "index": 2, "kind": "button", "name": "quit",
      "style": "menu_button", "properties": [{ "name": "text", "value": { "type": "locale", "key": "menu.quit" } }] },
    { "op": "removeComponent", "node": "0.3" },
    { "op": "moveComponent", "node": "0.2", "parent": "0.1", "index": 0 },
    { "op": "renameComponent", "node": "0.1", "name": "column" },
    { "op": "setStyle", "node": "0.1", "style": null },
    { "op": "insertCode", "parent": "0", "index": 1, "code": "label a { text: \"A\" }" },
    { "op": "wrapComponents", "nodes": ["0.1", "0.2"], "kind": "panel", "name": "group" }
  ] }
```

- `version` must match the server's current document version or nothing is applied (`staleVersion`).
- Operations execute sequentially, each addressing node IDs produced by preceding operations.
- Omitting `index` appends, and `moveComponent` counts target siblings excluding the moved node.
- `insertCode` inserts one or more parsed components verbatim, appending a numeric suffix if a name collides.
- `wrapComponents` wraps sibling nodes into a new container at the first node's position.
- An empty `parent` inserts a root into an empty layout.

Result:

```json
{ "uri", "version": 7, "changed": true,
  "edit": { "documentChanges": [{ "textDocument": { "uri", "version": 7 }, "edits": [TextEdit] }] },
  "nodes": ["0.1", null, "0.2"] }
```

- `edit` is a standard `WorkspaceEdit` containing at most one minimal text edit applied as a single undo step by Hex, followed by `didChange`.
- `nodes` reports each operation's resulting ID (`null` for removals).
- Formatting and comments stay intact: values replace in place, new entries match neighbor indentation with trailing commas, removed or moved entries carry leading comments, annotations, and inline comments, and untouched bytes never change.
- Documents with syntax errors fail with `syntaxErrors`, and any edit that produces unparseable output fails atomically with `syntaxBroken`.

## `hidl/updateKnowledge`

Params match `initializationOptions` (any subset). Present fields replace the server's copy, open document diagnostics republish, and the result is `{ ok: true }`.

## `hidl/liveValues`

Always fails with `noSession` when no active HIDL debug session is attached (live values are never estimated).

## Errors

Failures return JSON-RPC errors with `error.data.kind` (plus failing `operation` index for designer edits):

| Code | `kind` |
| --- | --- |
| -32602 | `invalidParams` |
| -33001 | `staleVersion` (`expected`, `received`) |
| -33002 | `unknownNode` |
| -33003 | `invalidValue` |
| -33004 | `invalidName` |
| -33005 | `syntaxBroken` |
| -33006 | `unsupported` (computed or bound values, conditional or slot components, the root) |
| -33007 | `noSession` |
| -33008 | `assetOutsideRoots` |
| -33009 | `documentNotOpen` |
| -33010 | `syntaxErrors` |
| -33011 | `duplicateName` |
| -33012 | `invalidMove` |
| -33013 | `unknownProperty` |
| -33014 | `unknownDocument` |

## CLI

- `hidl design tree INPUT.hor` and `hidl design preview INPUT.hor` print the same JSON after loading every `.hor` file under the input folder.
- `hidl design edit INPUT.hor OPERATIONS.json` prints the edited source to stdout without modifying the file (`OPERATIONS.json` may be an `operations` array or an object containing one).
