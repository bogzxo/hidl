# Data files, layouts and checked literals

These rules reserve the syntax of F1, F4, F8, F9, F10, F12, F19, F24,
F32 and F34. They describe the intended input to later implementations.
F10 is covered in [build and references](build.md), F24 in
[evaluation](evaluation.md), and F34 in [construction](types.md).
Detailed validation below is proposed where SD decisions leave gaps.

## Literal contexts

- **SD1, F4.** A hex token becomes a color when the target is color or it
  is passed to the color constructor. Count digits without separators.
  Six digits mean RRGGBB with opaque alpha. Eight mean RRGGBBAA. Reject
  other widths in a color context. Interpret channels as unpremultiplied
  sRGB bytes and alpha as coverage, each divided by 255. A bare hex token
  with no target follows the [numeric rules](evaluation.md#numeric-core-and-q6).
  Support the three comma-separated OKLCH arguments (lightness from 0 to
  1, nonnegative chroma, hue in degrees), and percent adjustments such as
  lighter. The conversion algorithm belongs to the common math library.
- **SD2, SD33, F8.** Lengths carry px, pt, em or a relative percent where
  the target admits one. Angles use deg. Time uses ms or s with 1000 ms
  per second. Frames use integral fr. A target supplies its declared
  default unit to a bare field numeral, including tuple elements when the
  tuple target specifies units. A free-standing number remains numeric.
  Preserve the unit through arithmetic. Add, subtract and order only
  compatible dimensions. Convert seconds to ms for comparison. Resolve
  points, em and percentages only with explicit DPI, font or reference
  extent supplied by the layout host. An unresolved relative length may be
  stored. Evaluating an operation needing missing context fails. Multiply
  or divide by a dimensionless scalar where the representation permits it.
  Conversion between frames and time requires an explicit frame rate.
  Arbitrary unit products are rejected. See [units](examples/units.hor).
- **SD7, SD34.** Size tokens supply width and height in the target's default
  length unit. A pair has the same meaning in a size context. Padding and
  other heterogeneous component groups use tuples. A size is never a
  vector. Width zero uses a pair because the hex prefix wins.
- **SD8, SD9, F9.** A gradient takes two or more color arguments with
  explicit percent offsets introduced by `at`. Offsets must be nondecreasing
  in the closed interval from zero to one hundred percent. Equal offsets
  form a hard edge, with the later stop winning at that position. A curve
  takes at least two comma-separated x:y pairs. Proposed x coordinates
  strictly increase from 0 to 1. Allow finite y outside that interval.
  Interpolate linearly between keys and clamp beyond endpoints. See
  [theme](examples/theme.hor).
- **SD5, F32.** A motion is a compile-time text literal or text constant
  in a motion context. Proposed grammar is one or more directions 1–9
  followed by one or more uppercase button names separated by plus.
  Each button name contains ASCII letters A–Z. Validate against the host's
  declared button set and reject repeated chord buttons. The fixture allows
  P and K. Preserve the original source range for the first invalid segment.
  The check belongs to the literal conversion, leaving ordinary text alone.
  A window specified in frames is a separate field.

## Layout construction and localization

A layout uses the same construction checks as a data record. Resolve the
registered component kind as its struct. Build the tree in lexical child order
(F1, SD15, SD39). A root name is visible in the layout scope. Child names
are visible to the enclosing layout and its paired partial panel. Require
unique names for statically addressed elements. Repeated anonymous children
are legal. Proposed rule for generated names is iteration-local scope.
Only unconditionally present, unique static names satisfy an expects contract.
The host and layout must agree on kind and name (F2).

A style declaration defines an immutable property bundle (SD36). On
application, validate its entries against the receiver's struct. Apply the
bundle before explicit properties. An active state clause (F12) overrides
base entries. Resolve multiple true clauses in declaration order with the
last write winning. Re-evaluate when a dependency changes. A state changes
properties only. Reject cyclic dependencies and structural child insertion
inside a state. Flags and primary arguments follow SD31–32.

An event entry installs a closure in source order. A two-way binding (SD40)
requires a writable, type-compatible source and target. Initialize the target
from the source. Propagate later changes in event order, suppress the immediate
echo of the same change, and reject longer binding cycles. A preview annotation
provides typed sample data only during design-time evaluation (SD46). Validate
it in tools and exclude its values from runtime output. See
[layout](examples/layout.hor) and [partial panel](examples/panel.hor).

### A layout shown over a game

A file `*.layout.hor` is what a CanvasLayer shows over its scene, in 2D and in 3D. It
starts with `layout`. Below that stand styles, `@preview` and one part, which
holds the others.

    layout
    style warning { color: 0xff6b5e, bold }
    @preview { scene.Hero.stats.coins: 7, scene.Hero.stats.lives: 3 }
    stack hud {
        anchor: top_left,
        direction: horizontal,
        padding: (10, 6),
        label coins { text: $"COINS {scene.Hero.stats.coins}" },
        label lives {
            text: $"LIVES {scene.Hero.stats.lives}",
            when scene.Hero.stats.lives <= 1 { ...warning },
        },
        for i in [1, 2, 3] { label { text: $"{i}" } },
        if (world.query(enemy).length == 0) label { text: "Cleared" },
    }

- The parts and their properties are those of `layouts.txt` in hidl-syntax.
  Choices stand plainly, `top_left`. A colour is `0xRRGGBB` or `0xRRGGBBAA`.
- An expression reads. It has `scene.` with the names a script has there,
  `world.query(tag)`, the operators of the language, `??`, and the functions
  abs, ceil, clamp, floor, lerp, max, min, round, sign, sqrt and trunc. It
  can't write, call a function of the project or answer to an event.
- It is worked out again after every tick. A value that is gone, such as one of
  a destroyed entity, stays as it was last shown, and is reported once.
- `for` and `if` stand in front of a part, or of entries in braces. Without
  brackets around the condition the braces are needed, as in a script.
- `include name { file: "hp.layout.hor" }` puts another layout there. The path
  is from the folder of the layout that includes it. What is written next to
  `file` counts over what the other layout says.
- Without a running game the values of `@preview` count, and a text shows the
  names of the others.
- A part, property or written value that can't be is T011, and a name the
  scenes that show the layout don't have is T019.

A dollar-prefixed path outside strings is a localization reference (SD4,
SD35, F5). The dollar-dot prefix selects the file's localization namespace,
proposed to default to the file stem. When the path after the dot is absent,
append the enclosing component's instance name. An anonymous receiver with
no key is invalid. Interpolated strings use the distinct SD3 scanner mode.
Translation resource strings support plain text, doubled literal braces and
simple identifier placeholders only. Validate all referenced keys and named
arguments against every locale. A plural call names a count placeholder
followed by named forms including other. The locale chooses a category and
falls back to other. Require all referenced placeholders at the call site
and reject extra names. A locale can vary which form uses a placeholder.
See [locales](examples/locales.hor).

## Versioned data

The version header is an integer schema revision, distinct from a three-part
package version. A migration declares a directed, adjacent step from n to n+1
(F19). Reject duplicates, gaps needed by the input, or newer input than
supported. Before current-shape checking, run required steps in ascending
order against an immutable previous record bound to `old`. A step returns
the next record from its block. Use the [deterministic sandbox](build.md).
Validate the final result before publishing it. Migration alone writes no
source files. The legacy syntax migration tool is separate (R9). See
[versioned data](examples/versioned.hor).
