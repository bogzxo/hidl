# Samples

Standalone CLI and desktop app projects demonstrating HIDL. Game samples live in the Hex repository.

| Sample | Description |
| --- | --- |
| [`sales`](sales/scripts/Main.hor) | Parses CSV sales data and reports top revenue (walkthrough in [7-program.md](../docs/guide/7-program.md)) |
| [`apps/counter`](apps/counter/scripts/Main.hor) | Minimal desktop window with a counter and two buttons |
| [`apps/notebook`](apps/notebook/scripts/Main.hor) | Persistent note app with search, input validation, dialogs, and light/dark themes |

```sh
hidl run examples/sales -- examples/sales/sales.csv
hidl test examples/sales
hidl run examples/apps/counter
hidl run examples/apps/notebook
hidl test examples/apps/notebook
```
