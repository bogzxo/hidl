# HIDL protocol extensions for Hex (WP-3.9)

`hidl lsp` answers these `hidl/*` requests on the same JSON-RPC connection as standard LSP.
Standard editors never send them. Protocol version: `1`
(`capabilities.experimental.hidl.protocol` in the `initialize` result).

Source: `rust/crates/hidl-services/src/lsp/hex.rs` (wire),
`src/analysis/design.rs` (tree and values), `src/analysis/preview.rs` (previews),
`src/analysis/designer.rs` (write-back).

Status: production source and type checks only. No conformance, golden or round-trip test
has been run for these methods yet; the WP-3.9 exit gate is still open.

## Launch and setup

- Command: `hidl lsp --stdio` (or `hidl lsp`). Loopback TCP: `hidl lsp --tcp 127.0.0.1:0`.
- Language id `hidl`, files `*.hor` and `project.hor`.
- `initialize.initializationOptions` takes every WP-3.7 field, plus:
  - `assetRoots`: `string[]`, folders searched first by `hidl/assetThumbnail`. Each is a
    `file://` URI, an absolute path, or a path relative to the first workspace folder.
  - `componentKinds`: `Array<{ name, required?: string[], events?: string[], doc? }>`, the
    host's real component kinds, used by completion (IS10, IS18).
- `hidl/updateKnowledge` takes the same object later.
- Document versions come from `textDocument/didOpen` and `didChange`. Responses carry
  `version` (`null` when the document was never opened by the client).

## Values

Every property value is a tagged object. The tag is authoritative. `int` values are JSON
integers and `float` values always print with a point, so `1` stays an int and `1.0` a float.

| `type` | Fields | HIDL |
| --- | --- | --- |
| `int` | `value` (integer) | `1`, `0x10` on a non-colour property |
| `float` | `value` (number) | `1.0`, `2e3` |
| `measure` | `value`, `integral` (bool), `unit` | `50px` (`integral: true`), `0.5s` |
| `size` | `width`, `height` | `1600x900` |
| `version` | `value` | `1.2.3` |
| `bool` | `value` | `true` |
| `null` | | `null` |
| `text` | `value` | `"Start"` |
| `color` | `color {red, green, blue, alpha}` (0..1), `literal`? | `0xff8800` on a colour property |
| `locale` | `key`, `relative`, `arguments` | `$menu.start`, `$.start` |
| `asset` | `path` | `asset("ui/button.png")` |
| `word` | `value` | `horizontal`, a theme colour name |
| `path` | `value` | `theme.accent`, `state.title` |
| `reference` | `value` | `ref moves.jab` |
| `tuple` | `items` | `(8, 4)` |
| `list` | `items` | `["Ryu", "Ken"]` |
| `object` | `fields: [{name, value}]` | `{ hp: 100 }` |
| `component` | | value is a child component (see `slot`) |
| `expression` | `source` | anything only known by running it |

Units: `deg px em pt fr ms s %`. Colour properties are `color`, `colour`, `tint`, `outline`,
`accent` and names ending `_color` or `_colour`.

## `hidl/capabilities`

No params. Result: the `experimental.hidl` block: `protocol`, `methods`, `designer`
(`operations`, `versioned`, `atomic`, `preservesComments`, `maxOperations`), `preview`
(`evaluation: "static"`, `executesCode: false`, `maxTemplateItems: 64`,
`maxTemplateNesting: 2`, `samples: "@preview"`), `liveValues` (`available: false`,
`reason`), `assetThumbnail` (`imageFormats`, `maxInlineBytes`, `decodesPixels: false`),
`values` (`types`, `units`).

## `hidl/layoutTree`

Params `{ textDocument: { uri }, position? }`. Result:

```json
{ "uri": "...", "version": 7, "isLayout": true, "hasErrors": false, "truncated": false,
  "nodes": [Node], "styles": [{ "name", "range", "properties": [Property] }],
  "selected": "0.1" }
```

`selected` is the innermost component at `position` (or `null`). `Node`:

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

Ids are index paths over component children (`"0"` is the root). They are only valid for the
`version` they were read at.

## `hidl/nodeAt`

Params `{ textDocument: { uri }, position }`. Result `{ uri, version, node }`, `node` the
innermost component id or `null`. For syncing the tree, canvas and caret.

## `hidl/preview`

Params `{ textDocument: { uri }, maxItems?, templateNesting?, samples? }`. Static only: no
code runs, no host binding is called, no file is read outside the language server's
workspace. Styles (`: style` and `...style`) apply under the component's own values.
Localisation keys and theme colours resolve from host knowledge and workspace theme and
locale files. `@preview { ... }` sample data binds `for` repeats and names. Containers with
`template` and `preview_count` show stand-in items (at most 64, two template levels, each
item's `delay` is index times `stagger` seconds). An `include`'s `file` is shown read-only.
Nothing is invented: a value that needs running has `dynamic: true` and keeps its source.

Result `{ uri, version, isLayout, hasErrors, truncated, roots: [PNode], problems, files }`.
`PNode`: `id` (present only for components of the previewed document), `uri`, `sourceId`,
`range`, `origin` (`document|include|template|repeat`), `item`?, `delay`?, `standIn`,
`kind`, `name`, `style`, `slot`, `conditional`, `properties`, `handlers`, `children`.
Each property: `name`, `kind`, `value`, `layer` (`own|style|sample`, with `style` naming
the style), `dynamic`, `text`? (localised), `color`?, `asset`? (`path`, `kind`, `indexed`),
`warning`? (missing key, too wide), `uri`, `range` where it was written.
`problems[]`: `{ code, uri, range?, message }`, codes `syntax`, `missing-file`,
`include-cycle`, `include-depth`, `unknown-style`, `style-cycle`, `missing-locale`,
`item-limit`.

## `hidl/swatches`

Params `{ textDocument: { uri } }`. Result `{ uri, version, document, theme }`.
`document[]`: `{ range, color, literal, presentations }` for every colour literal.
`theme[]`: `{ name, hex, color, recent, source: "host"|"workspace" }`.

## `hidl/assetThumbnail`

Params `{ path, textDocument?: { uri }, inline?, maxInlineBytes? }`. `path` is relative and
may not contain `..`; it is looked up in `assetRoots`, then the document's folder, then the
workspace folders, and must resolve (after symlinks) inside the root it was found in.
Result `{ path, kind, indexed, exists }`, plus when found: `uri`, `bytes`, `modified`
(Unix ms), `cacheKey`, `image`? (`format`, `width`, `height`, from the file header; pixels
are not decoded, Hex draws and scales the file), `tooLarge`?, and with `inline: true`
`data` (base64, at most 4 MiB) or `inlineSkipped`.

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

`version` must equal the server's current client version, otherwise nothing is applied.
Operations run in order; each names ids of the tree after the operations before it. `index`
omitted appends; for `moveComponent` it counts siblings without the moved component.
`insertCode` adds one or more components as they are written, with everything in them. A name
that is taken gets a number behind it. `wrapComponents` puts components that are in the same one
into a new one, in the place of the first. An
empty `parent` inserts the root of a layout that has none.

Result:

```json
{ "uri", "version": 7, "changed": true,
  "edit": { "documentChanges": [{ "textDocument": { "uri", "version": 7 }, "edits": [TextEdit] }] },
  "nodes": ["0.1", null, "0.2"] }
```

`edit` is a standard `WorkspaceEdit` with at most one text edit covering the smallest changed
region. Hex applies it as one undo step and sends `didChange` with the next version. `nodes`
gives, per operation, the id it touched right after it ran (`null` for removals).

Comment preservation: values are replaced in place; new entries go on their own line with
the neighbours' indentation and a trailing comma; a removed or moved entry takes its leading
comments, annotations and same-line comment with it. No other byte changes. The result must
parse or the request fails with `syntaxBroken`. Documents with syntax errors are refused
(`syntaxErrors`): designer edits need code that parses.

## `hidl/migrate`

Params `{ textDocument: { uri } }`. Result `{ source, notes: [{ line, kind, message }] }`:
the document converted from legacy HIDL (nothing is executed and nothing is written).
`line` is one-based in `source`, `0` for the whole file; `kind` is `Change`, `Review` or
`Error`. An `Error` note means the conversion needs manual correction. Failures use
standard codes only (`-32602`, `-32603`), without `error.data`.

## `hidl/updateKnowledge`

Params: the same object as `initializationOptions` (any subset). Fields present replace the
server's copy; diagnostics of open documents are republished. Result `{ ok: true }`.

## `hidl/liveValues`

Always fails with `noSession` today. Live values are only reported from a real HIDL debug
session (WP-5.6), never estimated.

## Errors

Failures are JSON-RPC errors with `error.data.kind` (and `operation`, the failing index, for
designer errors):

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

`hidl design tree INPUT.hor` and `hidl design preview INPUT.hor` print the same JSON for the
file, with every `.hor` under its folder loaded. `hidl design edit INPUT.hor OPERATIONS.json`
prints the edited source (it never writes the file). `OPERATIONS.json` is the `operations`
array or an object holding it.
