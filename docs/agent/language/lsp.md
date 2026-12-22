# HIDL Language Server (LSP 3.17, WP-3.7)

Use `hidl lsp` (backed by `hidl_services::lsp`) to connect Rust Hex, VS Code,
Neovim, JetBrains IDEs, Zed, or Helix to HIDL's incremental Salsa `Analysis`
engine and WP-3.8 completion catalogue.

## Launch command & transport (Hex integration contract)

- **Stdio (recommended for editor subprocesses and Rust Hex):**
  - `hidl lsp --stdio` (or `hidl lsp`, which defaults to `--stdio`)
- **Loopback TCP (local attach only; non-loopback addresses are rejected):**
  - `hidl lsp --tcp 127.0.0.1:0` (prints `hidl-lsp listening on 127.0.0.1:<port>` on stderr)
- **Language ID:** `hidl`
- **Filename patterns:** `*.hor`, `project.hor` (generated `project.lock.hor` is skipped during workspace indexing)
- **Wire framing:** standard LSP `Content-Length` headers (`\r\n\r\n`) over UTF-8 JSON-RPC 2.0 (16 MiB message cap).

## `initializationOptions` (all fields optional; `{}` works out of the box)

```json
{
  "packageRoots": ["."],
  "hostBindings": [
    {
      "name": "hex.save",
      "kind": "effect",
      "params": [{ "name": "path", "type": "text" }],
      "result": "bool",
      "doc": "Save the active buffer"
    }
  ],
  "contracts": [
    { "name": "card", "componentKind": "stack", "doc": "Main card container" }
  ],
  "locales": {
    "welcome.title": { "text": "Welcome to Hex", "maxWidth": 40 }
  },
  "assets": [
    { "path": "ryu/jab.png", "kind": "image" }
  ],
  "themeColors": [
    { "name": "accent", "hex": "#a99bff", "recent": false }
  ],
  "goldenTests": ["welcome_wide"],
  "gitRefs": ["main", "release"],
  "runtimeEvidence": { "health": 12 }
}
```

## Supported standard LSP 3.17 methods

- Lifecycle & sync: `initialize`, `initialized`, `shutdown`, `exit`, `$/cancelRequest`,
  `textDocument/didOpen`, `textDocument/didChange` (incremental + full), `textDocument/didSave`,
  `textDocument/didClose`, `workspace/didChangeWatchedFiles`.
- Diagnostics: push `textDocument/publishDiagnostics` and pull `textDocument/diagnostic`.
- IntelliSense & editing: `textDocument/completion`, `completionItem/resolve`,
  `textDocument/hover`, `textDocument/signatureHelp`, `textDocument/definition`,
  `textDocument/references`, `textDocument/prepareRename`, `textDocument/rename`,
  `textDocument/documentSymbol`, `workspace/symbol`, `textDocument/formatting`,
  `textDocument/rangeFormatting`, `textDocument/onTypeFormatting`,
  `textDocument/semanticTokens/full`, `textDocument/inlayHint`, `textDocument/codeAction`,
  `textDocument/codeLens`, `textDocument/documentColor`, `textDocument/colorPresentation`,
  `textDocument/documentLink`, `textDocument/foldingRange`, `textDocument/selectionRange`,
  `textDocument/linkedEditingRange`, `textDocument/prepareCallHierarchy`,
  `callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls`.

## HIDL custom LSP extensions (for Rust Hex; ignored by standard editors)

- `hidl/layoutTree` (`{ textDocument: { uri } }` -> `{ nodes }`): nested layout component tree.
- `hidl/migrate` (`{ textDocument: { uri } }` -> `{ source, notes }`): legacy source migration.
- `hidl/updateKnowledge` (same schema as `initializationOptions` -> `{ ok: true }`): hot-update
  host binding metadata, locales, assets, themes, or runtime evidence and refresh open diagnostics.

## Common mistakes and errors

- Sending requests before `initialize` returns JSON-RPC error `-32002` (`server not initialized`).
- Sending requests after `shutdown` returns `-32600`.
- Unknown methods return `-32601` (`unsupported LSP method`).
- Binding `--tcp` to a non-loopback address fails with `PermissionDenied`.

## Toolchain checks

Run `cargo check --locked --offline -j 2 -p hidl-services -p hidl-cli` in `hidl/rust`.
Automated LSP conformance tests and live editor smoke tests are deferred while core porting is in progress.
