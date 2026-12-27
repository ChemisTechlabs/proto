# IR primitives — vocabulary and per-primitive reference

Back to [ir.md](ir.md). Style/layout details: [ir-styles.md](ir-styles.md).
Events/a11y contracts: [ir-data-events.md](ir-data-events.md).

## 1. Primitive vocabulary

Closed set in two explicit layers. **A primitive is a contract, not a widget:**
bundles named events with payloads, two-way bindings, interaction states it
exposes, a11y role, export mapping. Carries **zero default paint and zero child
structure** — styles exactly like a container, children free. This is SwiftUI's
`Button` (any content, styles external), not HTML's native `button` (fighting
`appearance: none`).

| layer       | primitives                                                                | content                              |
| ----------- | ------------------------------------------------------------------------- | ------------------------------------ |
| structural  | `container`, `text`, `image`, `overlay`                                   | paint and layout only, zero behavior |
| interactive | `button`, `text_input`, `select`, `checkbox`, `radio`, `switch`, `slider` | behavior contracts only              |

`page` completes the structural set as conventional root alias of `container`
(the envelope's `root` node, [ir.md](ir.md) §2) — accepted wherever `container`
is, including the box prop set below.

Consequences: any node that needs `on_press` is a `button` (no "clickable
container" outside the primitive). Escape hatches both directions: primitive
never restricts customization; hand-composed control is possible under the
implemented rule — structural primitives (`page`, `container`, `text`, `image`)
accept event keys ONLY when the node sets an explicit non-empty `a11y.role`;
without it they are validation errors (`check_event_contract` in
`src/validate.rs`). Interactive primitives keep their per-type contract tables;
the hatch never widens them.

**Litmus test for the interactive layer:** behavior the live canvas cannot fake
from containers/text/images/styles/Rhai — or whose loss would degrade exported
code and screen-reader semantics. Engine-level = primitive: text entry (IME,
cursor, selection, clipboard, mobile keyboard → `text_input`), drag quantization
(`slider`), value-list selection (`select`), toggles (`checkbox`/`switch`),
group exclusivity (`radio`), press (`button`). Composition-level complexity is
**not** primitive: a date picker is `text_input` + `overlay` + a `grid` of
containers + Rhai for month navigation — a `Component` (see
[ir-components.md](ir-components.md)), every part individually styleable. Same
for autocomplete, steppers, time/color pickers.

**Naming:** file format uses snake_case strings (`type: "text_input"`); Rust
enum variants are PascalCase (`NodeType::TextInput`), mapped manually
(`as_str`/`try_from` in `src/node.rs` — not a serde rename). IR is data
(snake_case, like every other enum value in the document: `layout: "column"`,
`scroll: "none"`); Rust API is code (PascalCase). Def names are user-defined
snake_case (`radio_option`) — the string `type` field makes dynamic registry
resolution possible.

**Canvas/target mapping:**

| IR           | GPUI core                                      | gpui-kit                                                                                                      |
| ------------ | ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `container`  | `div()` ("the all-in-one element")             | —                                                                                                             |
| `text`       | `SharedString`/`StyledText` (text.rs)          | `TextView`, `Label`                                                                                           |
| `image`      | `img()` (`ImageSource`, `ObjectFit`) + `svg()` | re-exports `img`; `Icon`                                                                                      |
| `overlay`    | none (window-level)                            | `Dialog`/`Sheet`/`Notification` via `WindowExt` (`open_dialog`, `open_sheet`, `push_notification`), `Popover` |
| `button`     | — (`.on_click()` trait on div)                 | `button::Button`                                                                                              |
| `text_input` | — (not in core)                                | `input::{Input, InputState}`; `Textarea`; `Editor`                                                            |
| `select`     | —                                              | `select::{Select, SelectState}`; `Combobox`                                                                   |
| `checkbox`   | —                                              | `checkbox::Checkbox`                                                                                          |
| `radio`      | —                                              | `radio::{Radio, RadioGroup}` (`group` prop ↔ `RadioGroup`)                                                    |
| `switch`     | —                                              | `switch::Switch`                                                                                              |
| `slider`     | —                                              | `slider::{Slider, SliderState}`                                                                               |

Two-layer model mirrors the GPUI ecosystem itself: core = elements + traits,
gpui-kit = widgets. `text_input` covers the `Input`/`Textarea` family via the
`multiline` prop (exporters branch at codegen: SwiftUI `TextField`/`TextEditor`/
`SecureField`; Flutter `TextField`; Compose `TextField`; web `input`/`textarea`;
Qt `QLineEdit`/`QTextEdit`; GTK `Entry`/`TextView`). Scroll maps to
`overflow_scroll()` in core and `scroll::Scrollbar` in gpui-kit. `canvas()`
exists in core for low-level paint but is deliberately **not** an IR primitive
(imperative paint callbacks are not declarative) — the mechanism proto's own
canvas uses underneath.

New primitives are added by bumping `schema_version` (major), never ad hoc.

## 2. Primitive reference

In a document, a primitive node's `props` is the **tagged** prop struct of its
type — `"props": {"button": {"label": "Save", "variant": "primary"}}` — every
prop of the table below is optional (the required column marks the exceptions,
enforced at parse). Each per-primitive struct is its own `$defs` entry in the
combined schema (`schemas/ir.schema.json`). A component instance instead keeps a
plain props map validated against the component's `props_schema`
([ir-components.md](ir-components.md)).

Two prop sets cut across the per-primitive tables below and apply to every
primitive of the stated layer:

- **sizing** — `width`, `height`, `min_width`, `max_width`, `min_height`,
  `max_height` accepted by **every** node, leaves included: a `select`,
  `slider`, `text_input` or `image` has to declare its own size, `style` holds
  no geometry ([ir-styles.md](ir-styles.md) §1).
- **grid child placement** — `span` accepted by **every** node, leaves included
  (a grid child can be a leaf): `[col, row]`, 1-based, a `null` or omitted
  element auto for that axis; only valid inside a `layout: "grid"` parent
  (enforced) — semantics and error rules in the `container` section below.
- **layout / scroll / spacing** — `layout`, `scroll`, `gap`, `padding`,
  `margin`, `align`, `justify`, `columns`, `row_gap`, `col_gap`, `position`,
  `wrap` stay **box-only** (`container`, `overlay`, `button`, `checkbox`,
  `radio`, `switch`, `page` as the `container` alias). Box block's `wrap` is the
  flex-line bool; `text` leaf carries its own `wrap` enum prop — same JSON key,
  different meaning (see the `text` table below), like `image.position` vs the
  box block's `position`.
- **initial control state** — `disabled` on the 7 interactive primitives and
  `readonly` on `text_input` declare how the control starts; interaction state
  layers (`disabled`, `invalid`) stay the styling channel
  ([ir-styles.md](ir-styles.md) §2).

Value kinds are closed per prop (`deny_unknown_fields` + typed fields): token
ref is `$group.name`; `gap`/`row_gap`/`col_gap`/`padding`/`margin` refs must be
in the `$space.*` group (enforced at validation) — `padding`/`margin` take one
ref or 1–4, `gap`/`row_gap`/`col_gap` one ref; `width`/`height` a token ref or
`( mode: fixed | fill | hug )`, `min/max_*` a token ref or a number.

Documented per-prop defaults are encoded in code as `<field>_or_default()`
accessors generated on each props struct by the `props_struct!` macro
(`src/primitives.rs`) — single source for the renderer and exporters; an
accessor returns `None` when the prop holds an unresolved hole or ref. Plain
`bool` props (`disabled`, `readonly`) default to `false` by serde absence — they
carry no accessor.

Inside a component body, holes are exactly `@props.x` / `@events.x`; any other
`@`-ref in prop position is a runtime ref (repeat-alias/state/data) resolved per
the scoping rules in [ir-data-events.md](ir-data-events.md) §1 (`Prop`
Value/Hole/Ref in `src/values.rs`).

### `container` — box, structural

One rectangle on the canvas. Layout and scroll are **props, never wrapper
nodes** (Flutter's
`SingleChildScrollView`/`Padding`/`Expanded`/`Align`/`DecoratedBox` become
props; exporters re-inject wrappers at codegen). Details:
[ir-styles.md](ir-styles.md).

| prop                   | required                                          | type / valid values                                                                                | description                                                                                               |
| ---------------------- | ------------------------------------------------- | -------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `layout`               | no (default `column`)                             | `row \| column \| grid \| stack`                                                                   | flex/grid/in-flow overlay; target mapping in [ir-styles.md](ir-styles.md)                                 |
| `scroll`               | no (default `none`)                               | `none \| vertical \| horizontal \| both`                                                           | canvas draws the scroll itself; scrollbar style in [ir-styles.md](ir-styles.md)                           |
| `gap`                  | no                                                | TokenRef `$space.*`                                                                                | between children                                                                                          |
| `padding`              | no                                                | TokenRef `$space.*` or 1–4 `$space.*` refs                                                         | inside the box                                                                                            |
| `margin`               | no                                                | TokenRef `$space.*` or 1–4 `$space.*` refs                                                         | outer spacing; margin-box semantics, no collapsing/auto ([ir-styles.md](ir-styles.md) §1)                 |
| `align`                | no                                                | `start \| center \| end \| stretch`                                                                | cross axis                                                                                                |
| `justify`              | no                                                | `start \| center \| end \| between \| around`                                                      | main axis                                                                                                 |
| `wrap`                 | no (default `false`)                              | bool                                                                                               | wrap children onto multiple lines/columns; valid only on `row`/`column` layouts (enforced)                |
| `width` / `height`     | no                                                | `{ "mode": "fixed", "value": n }` \| `{ "mode": "fill" }` \| `{ "mode": "hug" }`, or `$size.*` ref | own sizing; same enum for parent and children                                                             |
| `min/max_width/height` | no                                                | TokenRef or number                                                                                 | constraints                                                                                               |
| `position`             | no                                                | `{ "anchor"?: id, "offset"?: { "x": n, "y": n } }`                                                 | only inside a parent `layout: "stack"` (enforced); `anchor` optional — absent means default center anchor |
| grid props             | `columns` required if `layout: "grid"` (enforced) | `columns: [track...]`, `row_gap`, `col_gap`; child `span: [col, row]` (placement semantics below)  | track = `fixed` value \| `fill` \| `adaptive` (SwiftUI `GridItem` styles); column-count resolution below  |

Stacking order is **tree order** everywhere (GPUI paints later siblings above;
Flutter `Stack` by index; SwiftUI by order). No `z_index`.

**Grid track resolution.** Declared `columns` list is the track pattern;
rendered column count resolves from it:

- A **single adaptive track** (`columns: [{ "track": "adaptive", "min": m }]`)
  is the auto-fit case — CSS `repeat(auto-fit, minmax(m, 1fr))`. Grid fits as
  many columns as available width allows, each at least `m`, growing to fill its
  row (the `1fr` half of `minmax`):
  `count = floor((width + col_gap) / (m + col_gap))`, clamped to
  `[1, child_count]` (auto-fit collapses empty tracks, so capacity beyond the
  children is not rendered as empty columns — children grow instead). Count
  re-resolves whenever available width changes (for example a different viewport
  preset or placement width); zoom alone does not change it because the canvas
  lays out at the logical scale. This needs a definite width (a `fill`/`fixed`
  grid); an indefinite (`hug`) width cannot wrap and degrades to a single line,
  matching CSS flex-wrap behavior.
- **Any other track list** — multiple tracks, or no adaptive track — is
  declaration-authoritative: grid renders `columns.len()` columns and track list
  repeats per row. An adaptive track inside a multi-track list contributes its
  `min` as that cell's min-width, so three adaptive tracks render three columns
  when the width allows; on a narrower width the cells honor their min-widths
  and the box clips or overflows per its `scroll`.

**Grid child placement (`span`).** A child of a `layout: "grid"` box may declare
`span: [col, row]` — 1–2 element array of 1-based integers; a `null` or omitted
element is auto for that axis. `"span": [2, 1]` places the child in column 2,
row 1; `"span": [null, 2]` auto-places the column and fixes row 2; `"span": [3]`
fixes column 3 and auto-places the row. Every primitive accepts the prop (a grid
child can be a leaf). Malformed shapes (wrong arity, non-integer or non-positive
elements, a non-array value) are parse errors.

Placement runs in three passes: explicit claims always win over auto flow
regardless of source order:

1. **Fully explicit** spans (both axes fixed) claim their declared cell, in
   source order.
2. **Partial** spans (exactly one axis fixed) take first free cell satisfying
   their fixed axis, in source order: a fixed column takes earliest row with
   that column free; a fixed row takes first free column in that row.
3. Every remaining child auto-flows into first free cell in row-major order.

Rows are implicit and unbounded — placement extends the grid downward; auto flow
never runs out of cells. Cells no child occupies render as empty tracks:
interior gaps keep their track sizing; trailing empty cells are not rendered;
fully empty rows collapse to zero height (like CSS implicit tracks). A child
with `visible: false` consumes no cell at render time; an `overlay` child never
does (it escapes the flow).

**Error rules — hard load/validation errors, no fallback, no overlap:**

- `span` outside a `layout: "grid"` parent (body root included);
- `span` on an `overlay` node (overlays escape the flow and consume no cell);
- `span` combined with `repeat` on the same node (every instance would claim the
  same cell);
- a column beyond the grid's declared track count;
- two children whose explicit spans claim the same cell, or a row claimed by
  more children than the grid has columns;
- any `span` on an **auto-fit grid** (a single adaptive track): its column count
  resolves from available width at layout time, so span can be neither validated
  nor honored there. Multi-track list containing an adaptive track is
  declaration-authoritative (the column count is the track count) and accepts
  `span`.

Checks run the same placement algorithm the renderer uses (`assign_grid_cells`
in `src/primitives.rs`) over the declared child list. They are
**visibility-blind** (a `visible` prop is runtime state: a hidden child still
participates in the static conflict checks) and skip spans holding a hole/ref
(unresolved at validation time; the renderer resolves them at render time and
diagnoses — never silently misplaces — any it cannot honor). `span` is not
component-instance placement geometry: instance props are untyped value trees
that cannot represent the shape's null elements, so an instance prop named
`span` is rejected unless the component declares it in `props_schema`; the null
element form is available in literal typed props only.

### `text` — leaf

| prop      | required            | type               | description                                              |
| --------- | ------------------- | ------------------ | -------------------------------------------------------- |
| `content` | yes                 | string             | literal, or a `@...` ref via bindings                    |
| `size`    | no                  | TokenRef `$text.*` | typography scale; full typography via `style.typography` |
| `wrap`    | no (default `wrap`) | `wrap \| nowrap`   | text wrapping mode; semantics below                      |

```json
{
  "id": "title",
  "type": "text",
  "props": { "text": { "content": "Welcome back", "size": "$text.lg" } },
  "style": { "color": "$color.on-surface" }
}
```

**Wrapping (`wrap`).** `wrap` (the default) soft-wraps the text at the available
width, so the leaf never exceeds its container — existing documents render
unchanged. `nowrap` never soft-wraps: the text measures and reports its **full
unwrapped width** as its laid-out width and paints one line per explicit
newline, overflowing instead of wrapping. A scroller's scroll range is the union
of its direct children's layout bounds, so a `nowrap` text wider than the
viewport gives an enclosing `scroll: "horizontal"` container a positive scroll
range (the codeblock case in `examples/component_catalog_proto`). The text node
itself applies no wrapping or clipping of its content; whether the overflow is
visible at an ancestor's edge follows that ancestor's own `scroll`/clip
behavior. An explicit `width` sizing prop on the text still wins over the nowrap
default — the unwrapped content then overflows that width.

**Glyph rasterization at zoom (engine decision, issue #62).** The canvas lays
out at the logical scale and applies the zoom only at paint time, so a text
node's painted font size is `size * zoom`. Before rasterizing, the engine snaps
that painted size to whole device pixels —
`round(painted * window scale factor) / window scale factor`, 0.5 ties toward
zero, matching GPUI's `pixel_snap` (`snap_painted_font_size_to_device_px` in
`src/canvas/viewport.rs`). Trade-off: sub-pixel sizes round to the nearest
device pixel, so glyphs stay near-natively sharp with no visible stepping, while
zoom steps that land on the same device pixel share one glyph-cache entry
instead of re-rasterizing every glyph at every continuous zoom step. Layout,
wrapping and glyph positions are unaffected — only the rasterization size is
quantized. Screen-space chrome (frame titles, player buttons, label chips) is
not zoom-scaled and is not snapped.

### `image` — leaf

| prop       | required            | type                                             | description                                                                                                                                                                                                 |
| ---------- | ------------------- | ------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `src`      | yes                 | asset id                                         | project asset registry — storage envelope defined (`database/schema/asset.surql`), registry code not yet implemented (see [ir-data-events.md](ir-data-events.md) §4); bitmap or SVG. Canvas semantics below |
| `fit`      | no (default `fill`) | `fill \| cover \| contain \| none \| scale-down` | object-fit; canvas semantics below                                                                                                                                                                          |
| `crop`     | no                  | `( x, y, width, height )`                        | local import cropping rectangle (px); canvas semantics below                                                                                                                                                |
| `position` | no                  | point                                            | local import focal point; canvas semantics below                                                                                                                                                            |

**Canvas painting (implemented, issue #36).** Canvas resolves `src` against the
project's `assets_root` directory ONLY: a plain relative path
(`"src": "stripe.png"` → `<project>/<assets_root>/stripe.png`). Absolute paths,
URL/scheme spellings, and paths escaping the root (lexically or through a
symlink) record an `invalid-image-src` render diagnostic and keep the identified
placeholder — never a fetch. Only PNG and JPEG paint in this implementation; any
other format records `unsupported-image-format` with the placeholder, as do
missing files (`missing-image-asset`) and undecodable bytes
(`image-decode-failed`). A resolvable image always paints. Asset-registry lookup
by bare id ([ir-data-events.md](ir-data-events.md) §4) remains future work;
until then `src` is the root-relative file path.

- `fit` maps to CSS object-fit over the (cropped) source region: `fill`
  stretches it to the box (independent per-axis scales); `contain` scales
  uniformly to fit inside the box; `cover` scales uniformly to cover the box
  (overflow is clipped to the box); `none` paints at intrinsic size (image px
  scale with the canvas zoom like every other IR metric); `scale-down` is
  `contain` or `none`, whichever results in the smaller size.
- `crop` selects the source region painted, in image px. Declared rect is
  clamped to the image bounds; any alteration — clamping, or a degenerate/empty
  rect that is ignored so the full image paints — records an
  `invalid-image-crop` diagnostic: declared values are never altered silently,
  and the image still paints.
- `position` is the focal point in image px: painted region aligns so the focal
  point sits at the same RELATIVE position inside the box as inside the source
  region (CSS `object-position` with the fraction
  `(focal − source origin) / source size`); the default is the source region's
  center. The fraction is not clamped — a focal point outside the source region
  extrapolates the alignment, like CSS percentages outside 0–100%.
- Sizing follows the shared sizing props with a replaced-element default: `hug`
  (the default on both axes, including at the viewport root) resolves to
  intrinsic size of the applied source region, preserving the aspect ratio
  against a fixed other axis (like gpui's `img()` element). `min/max_*` clamp
  the box and the fit geometry resolves against the clamped box.

Fixture: [../examples/image_gallery_proto/](../examples/image_gallery_proto/)
exercises every fit mode, crop, focal position, hug sizing, the placeholder
fallbacks.

### `overlay` — box, escapes the flow

Root-level layer painted last, with focus/dismissal semantics — the IR's answer
to window-level overlays (`window.open_dialog` etc.). **Stack vs overlay:**
`stack` = in-flow layering inside a rectangle (tooltips over icons, scrims over
images — use stack). `overlay` is needed when the node must escape the tree:
window-relative placement, paint above all subtrees, focus trap +
Esc/click-outside dismiss, modal input blocking, native modal export
(`.sheet()`, `showDialog`, top-layer `<dialog>`). No toolkit composes modals
from stack — all use a window layer (Flutter literally calls it `Overlay`; web:
top layer).

| prop          | required            | type           | description                                  |
| ------------- | ------------------- | -------------- | -------------------------------------------- |
| `anchor`      | no                  | node id        | popover-style anchoring to a trigger         |
| `dismissible` | no (default `true`) | bool           | Esc / click-outside dismiss                  |
| events        | —                   | `on_dismiss()` |                                              |
| states        | —                   | —              | none (content inside carries its own states) |

### `button` — box + press contract

| prop       | required             | type / valid values                     | description                                                                                         |
| ---------- | -------------------- | --------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `label`    | no                   | string                                  | convenience text (gpui-kit `Button::label`); children are free for custom composition               |
| `variant`  | no                   | `primary \| secondary \| ghost`         | typed prop, never a class; renderer maps to gpui-kit `.primary()` etc.; theme maps variant → tokens |
| `disabled` | no (default `false`) | bool                                    | initial disabled state (data, not paint; `disabled` interaction state stays in styling layer)       |
| events     | —                    | `on_press()`                            |                                                                                                     |
| states     | —                    | `hover`, `pressed`, `focus`, `disabled` |                                                                                                     |
| a11y       | label required       | role `button`                           |                                                                                                     |

```json
{
  "id": "save",
  "type": "button",
  "props": { "button": { "label": "Save", "variant": "primary" } },
  "class": ["btn"],
  "events": { "on_press": "save_form" },
  "a11y": { "label": "Save", "role": "button" },
  "children": []
}
```

### `text_input` — leaf + text-engine contract

Strongest primitive case: typing cannot be composed from containers (IME,
cursor, selection, clipboard, mobile keyboard). Canvas embeds a real text
element.

| prop          | required             | type / valid values                             | description                                                                                               |
| ------------- | -------------------- | ----------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `placeholder` | no                   | string literal                                  |                                                                                                           |
| `input_type`  | no (default `text`)  | `text \| email \| password \| number \| search` | format validation + keyboard hint; `password` obscures                                                    |
| `multiline`   | no (default `false`) | bool                                            | canvas maps to `Textarea`/`Editor` class element; exporters branch (SwiftUI `TextEditor`, web `textarea`) |
| `validator`   | no                   | `"fn:name"`                                     | optional Rhai fn → bool; drives the `invalid` state (with `input_type` rules)                             |
| `readonly`    | no (default `false`) | bool                                            | start read-only (the user cannot edit; the value still binds)                                             |
| `disabled`    | no (default `false`) | bool                                            | initial disabled state (data, not paint)                                                                  |
| bindings      | —                    | `"value": "@form.x"`                            | **two-way** (UI → state on `on_change`)                                                                   |
| events        | —                    | `on_change(text)`, `on_submit(text)`            |                                                                                                           |
| states        | —                    | `hover`, `focus`, `disabled`, `invalid`         |                                                                                                           |
| a11y          | label required       | role `textbox`                                  |                                                                                                           |

### `select` — leaf + value-selection contract

| prop          | required             | type                                                 | description                              |
| ------------- | -------------------- | ---------------------------------------------------- | ---------------------------------------- |
| `placeholder` | no                   | string                                               |                                          |
| `disabled`    | no (default `false`) | bool                                                 | initial disabled state (data, not paint) |
| bindings      | —                    | `"value": "@form.x"`                                 | two-way                                  |
| events        | —                    | `on_select(value)`                                   |                                          |
| states        | —                    | `hover`, `pressed`, `focus`, `disabled`, `open`      |                                          |
| a11y          | label required       | role `combobox` (default; explicit override allowed) |                                          |

**`options` field** (sibling of `props`, like `repeat`): option list is **data,
not nodes**. Three forms:

```json
// 1. plain data ref — items are { label, value }
"options": "@data.plans"

// 2. static inline items
"options": { "items": [
    { "value": "br", "label": "Brazil" },
    { "value": "pt", "label": "Portugal", "disabled": true }
] }

// 3. data-driven, with field mapping and optional custom item template
"options": {
    "over": "@data.countries",   // or "items": [...] as in form 2
    "as": "c",
    "value": "@c.code",
    "label": "@c.name",
    "disabled": "@c.disabled",     // optional
    "template": [ /* nodes, rendered per option */ ]
}
```

`template` is a node tree rendered per option (custom rows, e.g. flag icon +
label). Scope: `as` variable (`@c`) plus `@option.value`, `@option.label`,
`@option.selected`, `@option.disabled`, `@option.index`. No `events` and no
nested `repeat` inside a template; refs only to the option scope or to global
data; node ids inside the template get an automatic per-item suffix. Without
`template`, the default row is a single `text` with the label. Validation at
load is best-effort (`check_select_option_types` in `src/validate.rs`): inline
option items are checked against the bound declared state var's kind; the check
skips silently when the state var is undeclared/unknown or the options are in
mapped/ref form (runtime refs, not statically checkable).

### `checkbox` / `switch` — box + toggle contract

| prop       | required             | type                                                            | description                              |
| ---------- | -------------------- | --------------------------------------------------------------- | ---------------------------------------- |
| `label`    | no                   | string                                                          | convenience; visuals are free children   |
| `disabled` | no (default `false`) | bool                                                            | initial disabled state (data, not paint) |
| bindings   | —                    | `"checked": "@form.x"`                                          | two-way (bool)                           |
| events     | —                    | `on_change(checked: bool)`                                      |                                          |
| states     | —                    | `hover`, `pressed`, `focus`, `disabled`, `checked`, `unchecked` |                                          |
| a11y       | label required       | role `checkbox` / `switch`                                      |                                          |

### `radio` — box + group-exclusivity contract

Same semantics as HTML `name` + `value`: all radios of a group that declare a
two-way `value` binding must bind the **same state path** (enforced); selecting
writes the radio's own `value` into it; the runtime unchecks the others;
`checked` is derived per node (`bound == own value`).

| prop       | required             | type                                                            | description                               |
| ---------- | -------------------- | --------------------------------------------------------------- | ----------------------------------------- |
| `group`    | yes                  | string                                                          | exclusivity group (gpui-kit `RadioGroup`) |
| `value`    | yes                  | string                                                          | payload written into state when selected  |
| `disabled` | no (default `false`) | bool                                                            | initial disabled state (data, not paint)  |
| bindings   | —                    | `"value": "@form.plan"`                                         | two-way, shared across the group          |
| events     | —                    | `on_change(value)`                                              | the radio's own value                     |
| states     | —                    | `hover`, `pressed`, `focus`, `disabled`, `checked`, `unchecked` |                                           |
| a11y       | label required       | role `radio`; enclosing container gets `radiogroup`             |                                           |

Full component + usage example: [ir-components.md](ir-components.md) (inline
snippets).

### `slider` — leaf + drag-quantization contract

| prop                   | required             | type                                     | description                              |
| ---------------------- | -------------------- | ---------------------------------------- | ---------------------------------------- |
| `min` / `max` / `step` | no (0 / 100 / 1)     | number                                   |                                          |
| `disabled`             | no (default `false`) | bool                                     | initial disabled state (data, not paint) |
| bindings               | —                    | `"value": "@form.x"`                     | two-way (number)                         |
| events                 | —                    | `on_change(number)`                      |                                          |
| states                 | —                    | `hover`, `focus`, `disabled`, `dragging` |                                          |
| a11y                   | label required       | role `slider`                            |                                          |
