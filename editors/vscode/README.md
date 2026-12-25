# HIDL for VS Code

Messages, completion, hints, renaming and layout for the scripts, scenes and prefabs of Horizon games (`.hor`), all
from `hidl lsp`, and a debugger for scripts and running games.

## Debugging

F5 starts what the open file is about:

- a script with a `main` runs by itself,
- any other script starts the game its project makes, and breakpoints in it stop the game,
- without an open script it is the project of the folder.

A game needs `horizon-player` beside `hidl`. Scripts for themselves can be stepped backwards too. For a `launch.json`:

```json
{ "type": "hidl", "request": "launch", "name": "Game", "program": "${workspaceFolder}" }
```

## Settings

- `hidl.serverPath`: the `hidl` program, if it isn't in the `PATH`.
- `hidl.trace.server`: shows what VS Code and the language server say to each other.

## Building

`npm install`, `npm run compile`, then `npx @vscode/vsce package`.
