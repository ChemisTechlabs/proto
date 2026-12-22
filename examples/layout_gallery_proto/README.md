# layout_gallery_proto — the Wave 9 structural rendering fixture

A focused IR project exercising the canvas renderer's structural layer (Wave 9):
every layout and paint case the renderer implements, in one frame. Flatten
project layout — every document sits at the same level as `project.json`,
following the same conventions as
[../hello_tabs_proto](../hello_tabs_proto/README.md).

## Files

| file                 | role                                                                                                                    |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `project.json`       | workspace entry point: `schema_version`, meta, defaults, path lists                                                     |
| `gallery.board.json` | the board: places `gallery.frame.json` once at `(0, 0)` on an 8px grid                                                  |
| `gallery.frame.json` | the frame: the gallery node tree (envelope + root node + classes)                                                       |
| `gallery.theme.json` | the `gallery` / `light` theme: color, space, size, radius, text, number, border, shadow, typography and gradient groups |
| `README.md`          | this file                                                                                                               |

## What the frame covers

The frame viewport is 960x1160 so the whole gallery fits without root clipping;
inner clipping and scrolling are demonstrated by `scroll-box` only.

| section             | node(s)                                                  | case                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ------------------- | -------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| header              | `title`, `subtitle`                                      | `text` leaves with `$text.*` sizes and `$color.*` paint                                                                                                                                                                                                                                                                                                                                                                                                            |
| `wrap-row`          | `chip-1`..`chip-6`                                       | `layout: "row"` with `wrap: true`; six 160px chips wrap onto two lines in the 960px-wide viewport                                                                                                                                                                                                                                                                                                                                                                  |
| `grid-box`          | `cell-1`..`cell-5`, `cell-hidden`                        | `layout: "grid"` with `fixed` / `fill` / `adaptive` tracks, `row_gap` / `col_gap`; five cells over three tracks, plus `cell-hidden` (`visible: "@ui.hide-cell"`, default `false`) which consumes no grid cell. Explicit child placement via `span`: `cell-3` declares `span: [3, 1]` (pinned to row 1, column 3 — the adaptive track) and `cell-4` declares `span: [null, 2]` (auto column, fixed row 2); the remaining cells auto-flow around the explicit claims |
| `stack-box`         | `stack-base`, `stack-badge`, `stack-corner`, `stack-tag` | `layout: "stack"`: default center anchor, `position.offset`, and `position.anchor` naming the stack node itself (parent corner) at both corners (`stack-corner`, `stack-tag`); any other anchor is identified (`unsupported-stack-anchor`) and falls back to center — sibling anchoring is not implemented                                                                                                                                                         |
| `scroll-box`        | `scroll-row-1`..`scroll-row-12`                          | `scroll: "vertical"` with clipping and a **literal** `scrollbar` composite (`thumb`/`track`/`width`/`radius`/`visibility: "always"`) — the `scrollbar` DTCG group type is outside the enforced token set, so the composite is written inline                                                                                                                                                                                                                       |
| `style-card`        | `style-card`, `card-title`, `card-body`, `card-meta`     | the `card` class (background/radius/`$border.subtle`/`$shadow.menu`), a `$size.card` width token, `min_width`/`max_width`, the `$type.body` typography composite, and `$number.*` tokens for `opacity` and `line-height`                                                                                                                                                                                                                                           |
| `gradient-box`      | `gradient-box`                                           | a `$gradient.fade` background: a real two-stop GPUI linear gradient (angle and stop positions preserved); other stop counts or stop positions outside 0..=1 keep the identified `unsupported-gradient-paint` first-stop fallback — declared positions are never clamped                                                                                                                                                                                            |
| `margin-box`        | `margin-box`                                             | `margin: "$space.4"` outer spacing (margin-box semantics)                                                                                                                                                                                                                                                                                                                                                                                                          |
| `inheritance-probe` | `inheritance-probe`, `probe-label`                       | no implicit inheritance (docs/ir-styles.md §2): the container declares `color: $color.danger`, but the child text declares no color and renders in the theme's `color.on-surface` token (the fixed `#6b7280` fallback when the token is missing) — not the container's red                                                                                                                                                                                         |

## Conventions

Same as the other examples: externally tagged root kind (`{"Project": ...}`,
`{"Board": ...}`, `{"Frame": ...}`, `{"Theme": ...}`), `schema_version`
centralized in `project.json`, and a `$schema` hint next to the root tag.
Validate with `cargo run --bin proto -- validate examples/layout_gallery_proto`
from the repository root — exit 0 and no output means no findings.
