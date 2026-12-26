# Samples

| | |
| --- | --- |
| [`sales`](sales/scripts/Main.hor) | Reads a table and says what earned the most. [The guide](../docs/guide/7-program.md) explains every line of it |
| [`windows/counter.hor`](windows/counter.hor) | A window with a text box, two buttons and a label that shows a number |
| [`windows/theme.hor`](windows/theme.hor) | The controls a window has, in colours of its own |

```sh
hidl run examples/sales -- examples/sales/sales.csv
hidl test examples/sales
hidl run examples/windows/counter.hor
hidl build examples/windows/counter.hor -o counter
```

The games are samples of Hex, the editor.
