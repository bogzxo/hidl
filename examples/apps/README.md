# HIDL v1 Persistent Test Apps

Standalone native desktop apps compiled with `D:\Dev\rust\bin\hidl.exe build --release` into this persistent folder so you can run and test them directly.

| App | Source | Executable | Screenshot |
| --- | --- | --- | --- |
| **Desktop Counter** | [counter_app.hor](file:///D:/Dev/rust/hidl/examples/apps/counter_app.hor) | [counter_app.exe](file:///D:/Dev/rust/hidl/examples/apps/counter_app.exe) | [counter_app.png](file:///D:/Dev/rust/hidl/examples/apps/counter_app.png) |
| **Horizon.UI Theme Showcase** | [theme_showcase.hor](file:///D:/Dev/rust/hidl/examples/apps/theme_showcase.hor) | [theme_showcase.exe](file:///D:/Dev/rust/hidl/examples/apps/theme_showcase.exe) | [theme_showcase.png](file:///D:/Dev/rust/hidl/examples/apps/theme_showcase.png) |

## Rebuild Commands

```powershell
D:\Dev\rust\bin\hidl.exe build --release D:\Dev\rust\hidl\examples\apps\counter_app.hor -o D:\Dev\rust\hidl\examples\apps\counter_app.exe
D:\Dev\rust\bin\hidl.exe build --release D:\Dev\rust\hidl\examples\apps\theme_showcase.hor -o D:\Dev\rust\hidl\examples\apps\theme_showcase.exe
```

## Headless Snapshot Mode (for automated visual verification)

```powershell
$env:HIDL_UI_HEADLESS = "1"
$env:HIDL_UI_SNAPSHOT = "D:\Dev\rust\hidl\examples\apps\counter_app.png"
D:\Dev\rust\hidl\examples\apps\counter_app.exe
```
