# HIDL for VS Code

Language support and debugging for `.hor` scripts, scenes, and prefabs via `hidl lsp` and DAP.

## Debugging

`F5` launches based on the active editor:

- A script defining `main` runs standalone.
- Any other script in a project starts that project's game with active breakpoints.
- With no open script, the workspace folder's project runs.
- Game debugging requires `horizon-player` beside `hidl`.
- Standalone scripts support reverse stepping.

Example `launch.json`:

```json
{ "type": "hidl", "request": "launch", "name": "Game", "program": "${workspaceFolder}" }
```

## Settings

- `hidl.serverPath`: path to the `hidl` executable when not on `PATH`.
- `hidl.trace.server`: logs LSP traffic between VS Code and `hidl lsp`.

## Building

Run `npm install`, `npm run compile`, then `npx @vscode/vsce package`.
