# HIDL v1 Specification Proof Programs & Syntax Quirks Reference

Persistent `.hor` proof suite covering the HIDL v1 architecture plan (SD1–SD46, WP-1.x through WP-7.x, F1–F10, D15–D16).

## Proof Files

| File | Covers |
| --- | --- |
| [01_literals_units_colors.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/01_literals_units_colors.hor) | Hex colors `0x...`, `color()`, `oklch()`, `.lighter()`, `gradient(... at ...)`, checked units `px`/`%`/`em`/`pt`/`deg`/`fr`/`ms`/`s`, target-typed unitless numbers, size literals `764x28` vs `(0, 48)`, tuples, `vec()`, swizzles, ranges `0..n` / `1..^1`, chained comparisons, numeric separators, curves, motion strings |
| [02_shapes_data_tables_layers.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/02_shapes_data_tables_layers.hor) | `version 3`, `shape`, `///` doc comments, `@primary`, `@range`, computed `=>` members, `this`, dependent field defaults (`pivot = this.anchor`), `with` record copy, `enum` bare vs qualified, `new { ... }`, `table { \| ... \| }`, `list<T>` / `map<K, V>`, `layer(...)`, `ref` |
| [03_layouts_styles_localisation.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/03_layouts_styles_localisation.hor) | `layout;`, `expects { ... }`, `style` + `: style`, nested components, bare bool props (`bold, wrap`), `$key` / `$.` / `$.name` / `$key(n: 3)`, `plural(...)`, `for`/`if` in layout bodies, `on click => ...`, `<=>` two-way binding, `@preview`, `partial panel` code-behind |
| [04_control_flow_closures_coroutines.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/04_control_flow_closures_coroutines.hor) | `let`/`var`/`const`, implicit last-expression return + early `return`, `switch` with `when` guards, method chaining, implicit `it` lambda, reference-capturing closures, `await` coroutines without `async`, `try expr else fallback` |
| [05_namespaces_oop_generics_strict.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/05_namespaces_oop_generics_strict.hor) | `namespace`, `using`, `public`/`internal`/`private`, `class` primary constructors + C++-style `public:`/`internal:`/`private:` labels, sealed-by-default + `open`/`abstract`/`override`, `interface` default methods, tagged `union` + exhaustive `switch`, generics `<T: IScored>`, `extend`, `event` + `+=`, strict flow typing for `T?`, `as` checked casts, `dynamic` |
| [06_comptime_macros_project.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/06_comptime_macros_project.hor) | `comptime` values/blocks/branches/functions, `compile_error`, `@if(config.trace)`, `macro annotation`, `macro func` + `!`, `quote { ... }` with backtick splices, `generator`, `nameof(x)`, `@reflect`, `project.hor` + `build(b: Build)` reference |
| [07_stdlib_capabilities_standalone.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/07_stdlib_capabilities_standalone.hor) | `std/core` (`math`, `random`, `json`), `std/sys` (`fs`, `time`, `log`), standalone `func main(args: list<text>): int` |
| [08_horizon_ui_desktop_app.hor](file:///D:/Dev/rust/hidl/examples/spec-proofs/08_horizon_ui_desktop_app.hor) | Standalone cross-platform desktop app leveraging Horizon.UI (`ui.state`, `ui.theme`, `ui.stack`/`row`/`label`/`textbox`/`button`, `ui.bind`, `ui.window`, `ui.run`), built natively via `hidl build --release` |

## Syntax Quirks & Edge Cases to Watch

| Area | Rule / Quirk | Example |
| --- | --- | --- |
| **Size vs Hex (SD34)** | `0x...` ALWAYS lexes as a hex literal, never a zero-width size. Use a tuple for zero width. | `764x28` (size) vs `(0, 48)` (zero width) |
| **Anonymous Objects vs Blocks (SD18)** | Braces after `=>` are ALWAYS a block. Use `new { ... }` for an anonymous object expression. | `x => new { a: x }` vs `x => { x + 1 }` |
| **Colors (SD1)** | Bare `0xa99bff` is a `color` only where `color` is expected; otherwise wrap with `color(0x...)`. | `accent: 0xa99bff` vs `let c = color(0x00000019);` |
| **Commas vs Semicolons (SD16)** | Shape/layout properties use required `,` (trailing `,` allowed). Statements end with `;`. Whitespace is never significant. | `stack s { spacing: 8, }` vs `let x = 1;` |
| **Units (SD33, F8)** | Bare numbers inherit the field's declared unit; explicit units are checked and incompatible units are a compile error. | `spacing: px = 8` is `8px`; `4fr + 8px` is an error |
| **Access Defaults (WP-6.5)** | Top-level items default to `public`; **shape** members default to `public`; **class** members default to `private` (switched via C++-style `public:`/`internal:`/`private:` labels). | `class C { var x = 1; public: func get() => x; }` |
| **Bare Enum & Bool Props (SD22, SD31)** | Enum members are bare only when the target type is known, else `Enum.member`. Bare identifiers in a shape/layout body mean `prop: true`. | `loop_while: held` vs `Loop.held`; `label { bold, wrap }` |
| **Localisation Keys (SD4, SD35)** | `$name` is absolute; `$.name` is relative to file namespace; `$.` alone uses the component's own name. | `label title { $. }` -> `welcome.title` |
| **No `async` Keyword (SD24)** | Any function may `await` directly on VM coroutines; `await` is the sole suspension point. | `await wait(40fr);` |
| **Backticks (WP-6.7, SD3)** | Backticks are reserved for splices inside `quote { ... }` — string interpolation uses `$"..."`. | ``quote { let `name = `val; }`` vs `$"{x}"` |
