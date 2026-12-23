# Testing and publishing games

How a game is made stands in the guide, [2D](../../../../docs/guide/4-game-2d.md) and [3D](../../../../docs/guide/5-game-3d.md), and
[the rules](../../../../docs/spec/v1/games.md) say in which order things happen. This is about running one from the
command line.

- `horizon-player --project DIR` plays it. `--headless-ticks 600` runs ten seconds of it without a window.
- What a script prints, and where one fails, comes out on the terminal.
- `--verify-replay 60` plays the last 60 ticks once more and says if anything differs. Then a script reads
  something that isn't part of the game, such as the clock.
- `--emit-hni DIR/__hpak__/native/x86_64.hni` writes the machine code of the scripts. The player takes it if it fits them, and
  `--vm` leaves it aside.
- **Publish…** in Hex makes the finished game. `horizon-player --pack game.hpak` plays such a pack.
