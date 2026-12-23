# HIDL v1 for VS Code

Provides language support, IntelliSense (via `hidl lsp`), and time-travel debugging (via `hidl debug --dap`) for HIDL v1 (`.hor`) files.

## Features
- TextMate syntax highlighting for HIDL v1 (`struct`, `class`, `interface`, `union`, `enum`, `layout`, `style`, `expects`, `comptime`, `macro`, `quote`, `match`, `when`, `await`, `try`/`else`, annotations `@...`, `$`/`$.` localisation keys, `0x` colour literals, units, size literals, `$"..."` interpolated strings, `///` doc comments).
- LSP integration for diagnostics, completions (IS1–IS26), hover, inlay hints, inline values, semantic tokens, formatting, rename, references, call hierarchy, and `hidl/*` custom extensions.
- Command `HIDL: Expand Macro at Cursor` (`hidl.expandMacro`) backed by `hidl/expandMacro`.
- DAP debugger (`type: "hidl"`) supporting launch/attach and reverse debugging (`stepBack`, `reverseContinue`).

## Settings
- `hidl.serverPath`: path to the `hidl` CLI executable (default `"hidl"`).
- `hidl.trace`: LSP message tracing level (`off` | `messages` | `verbose`).
