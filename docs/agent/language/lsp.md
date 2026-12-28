# HIDL Language Server (LSP 3.17)

`hidl lsp` (implemented in `hidl_services::lsp`) serves LSP 3.17 over JSON-RPC 2.0 backed by incremental Salsa `Analysis` and the completion catalogue.

## Launch command and transport

- Stdio (default): `hidl lsp --stdio` or `hidl lsp`.
- Loopback TCP: `hidl lsp --tcp 127.0.0.1:0` prints `hidl-lsp listening on 127.0.0.1:<port>` to stderr and rejects non-loopback addresses.
- Language ID is `hidl`, matching `*.hor` and `project.hor` (generated `project.lock.hor` is skipped during workspace indexing).
- Wire framing uses LSP `Content-Length` headers (`\r\n\r\n`) over UTF-8 JSON-RPC 2.0 with a 16 MiB message cap.

## `initializationOptions`

All fields are optional (`{}` is valid):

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

- **Lifecycle and sync:** `initialize`, `initialized`, `shutdown`, `exit`, `$/cancelRequest`, `textDocument/didOpen`, `textDocument/didChange` (incremental and full), `textDocument/didSave`, `textDocument/didClose`, `workspace/didChangeWatchedFiles`.
- **Diagnostics:** push `textDocument/publishDiagnostics` and pull `textDocument/diagnostic`.
- **IntelliSense and editing:** `textDocument/completion`, `completionItem/resolve`, `textDocument/hover`, `textDocument/signatureHelp`, `textDocument/definition`, `textDocument/references`, `textDocument/prepareRename`, `textDocument/rename`, `textDocument/documentSymbol`, `workspace/symbol`, `textDocument/formatting`, `textDocument/rangeFormatting`, `textDocument/onTypeFormatting`, `textDocument/semanticTokens/full`, `textDocument/inlayHint`, `textDocument/codeAction`, `textDocument/codeLens`, `textDocument/documentColor`, `textDocument/colorPresentation`, `textDocument/documentLink`, `textDocument/foldingRange`, `textDocument/selectionRange`, `textDocument/linkedEditingRange`, `textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls`.

## HIDL custom LSP extensions

Custom requests used by Hex and ignored by standard editors (full schema in [hex-protocol.md](hex-protocol.md)):

- `hidl/layoutTree` (`{ textDocument: { uri } }` -> `{ nodes }`): returns the nested layout component tree.
- `hidl/updateKnowledge` (`initializationOptions` schema -> `{ ok: true }`): updates host bindings, locales, assets, themes, or runtime evidence and refreshes open diagnostics.

## Common mistakes and errors

- Requests sent before `initialize` return JSON-RPC error `-32002` (`server not initialized`).
- Requests sent after `shutdown` return `-32600`.
- Unknown methods return `-32601` (`unsupported LSP method`).
- Binding `--tcp` to a non-loopback address fails with `PermissionDenied`.

## Toolchain checks

- Run `cargo check --locked --offline -j 2 -p hidl-services -p hidl-cli` from `rust/`.
