# IR styles, layout and tokens

Back to [ir.md](ir.md). Primitives and their props: [ir-primitives.md](ir-primitives.md).

## 1. Layout, sizing, scroll

Layout kinds and their target mapping (the set covers SwiftUI, Flutter, GPUI):

| IR `layout` | SwiftUI | Flutter | GPUI canvas |
|---|---|---|---|
| `row` | `HStack` | `Row` | `div().flex_row()` |
| `column` | `VStack` | `Column` | `div().flex_col()` |
| `grid` | `Grid` / `LazyVGrid` | `GridView` + delegate | canvas implements (nested flex or custom `Element`); exporters emit the target's real grid |
| `stack` | `ZStack` + `.position()` | `Stack` + `Positioned` | `div().relative()` + children `.absolute()` |

- Only the container declares `layout`; children of `stack` may declare
  `position` (relative to parent, default center — the pure ZStack case).
- Child sizing: `fixed` (own measurement), `fill` (expand to what the parent
  gives), `hug` (intrinsic). The parent uses the same enum for its own size.
- Sizing props (`width`, `height`, `min/max_width/height`) are accepted by
  **every** node, leaves included (`text`, `image`, `text_input`, `select`,
  `slider`): a leaf still declares its own size, and `style` never carries
  geometry. Layout (`layout`, grid) and spacing (`gap`, `padding`, `margin`,
  `align`, `justify`) stay box-only.
- Flutter wrapper → IR prop: `SingleChildScrollView` → `scroll`, `Padding`
  inside the box → `padding`, `Padding` wrapped around a single child for
  outer space → child `margin`, `Expanded`/`Flexible` → child `fill`,
  `SizedBox`/`ConstrainedBox` → `fixed` + min/max, `Align`/`Center` → `align`,
  `DecoratedBox` → `style`.

### Margin (outer spacing)

`margin` is a layout prop on box primitives (the box set of §1 layout/spacing
props — unlike `width`/`height`, which every node accepts),
with the same value shape as `padding`: one `$space.*` token ref or 1–4 refs
(top/right/bottom/left). Semantics are closed to avoid CSS pitfalls:

- No collapsing, no negative values, no `auto`. The child's layout box is its
  **margin-box**: the parent lays out margin-boxes, and `gap` adds between
  them — distance between two siblings = margin + gap + margin.
- Centering/alignment stays on the parent (`align`/`justify`) — one way to do
  each thing.
- In `stack`, margin offsets the child from its `position` anchor.
- Inside a scroll container, margin applies per child, including first/last.
- A `fill` child's margin reduces the space the parent offers it.
- Token refs only (`$space.*`), like `gap`/`padding` — no literals in layout
  props.

Export mapping: GPUI native margin; web CSS `margin`; SwiftUI `.padding()` and
Compose `Modifier.padding` (from the parent's perspective these occupy space
outside the child, i.e. margin); Flutter emits a `Padding` wrapper at codegen.

```ron
// "16px around this button" without a wrapper container
( id: "cta", type: "button",
  props: { "label": "Continue", "margin": "$space.4" } )
```

### Scrollbar

`scroll` is a container prop, so **the canvas draws the scrollbar itself** —
unlike Figma (presents no scrollbar) and Penpot (native OS scrollbar), which
cannot style it. The scrollbar style is a `style` entry, theme-driven by default:

```ron
style: {
    "scrollbar": "$scrollbar.default",   // composite token covers most nodes
    // per-node literal composite override (local-style rule applies):
    // ( thumb: "$color.outline", track: "$color.surface_dim",
    //   width: 8, radius: 4, visibility: "auto" )
}
```

- `visibility`: `auto` (appears while scrolling / on hover), `always`, `none`.
- No arrows: legacy pattern absent from modern toolkits; excluded from the schema.
- Canvas maps to gpui-kit `scroll::Scrollbar`. Export: web `::-webkit-scrollbar`
  / `scrollbar-color`; Flutter `ScrollbarThemeData`; **SwiftUI degrades** — native
  indicators only; the emitter documents the degradation.

## 2. Styles: tokens, cascade, classes, variants, states

- **Theme**: one theme per project (name) with N modes. Files are pure DTCG
  JSON: `themes/<name>.json` (base tokens) + `themes/<name>.<mode>.json`
  (override; a missing mode falls back to the base file). Frame picks
  `theme: ( name, mode )`; board placements may override `mode`
  ([ir-project.md](ir-project.md) §4). Nodes store only references
  (`"$color.surface"`).
- **Variant**: typed prop of the primitive, closed enum in its prop schema
  (e.g. button `primary | secondary | ghost`). Never a class. Renderer maps to
  the primitive's built-in variant (gpui-kit `.primary()`); theme maps variant
  → tokens; exporters translate.
- **Class**: a named, reusable paint bundle that is not a variant of any
  primitive (`"card"`, `"screen"`, `"btn"`). Tokens are values, variants are
  looks of one primitive, states are interaction — a class is the reusable
  composition under one name. Lint (Rhai): referenced once → inline into local
  `style`; never referenced → `unused-class` warning.
- **Local `style`**: per-node overrides. No implicit inheritance — a node declares
  its style explicitly via global or local tokens, so an isolated component makes
  sense anywhere; complex changes are Rhai. Literals only in local `style`;
  provenance recorded at load. Spacing lives only in layout props — `gap`
  (between children), `padding` (inside the box), `margin` (outer, §1) — never
  in `style`.

**Cascade**, fixed and resolved **at load**: theme defaults < class styles (in
listed order) < local `style`. Canvas and exporters only ever see resolved
values.

**Interaction states** (`states` field) — per-node style layers applied at
runtime when the canvas reports an interaction state. Valid only on interactive
primitives (validation error elsewhere). Two forms:

```ron
states: {
    "hover":   { "background": "$color.primary.hover" },      // sugar: self only
    "checked": (                                               // full: self + subtree by id
        style: { "border-color": "$color.primary" },
        nodes: { "dot": ( style: { "background": "$color.primary" } ) },
    ),
}
```

The `nodes` form is how a component restyles its internals (e.g. the radio dot) on the
root's state — the same id-keyed patch mechanism as frame states and breakpoints
(see [ir-lifecycle.md](ir-lifecycle.md)). Merge order: base cascade, then state
layers in fixed order `focus < hover < pressed < disabled`; `checked`/`unchecked`
and `valid`/`invalid` are mutually exclusive pairs. Theme and classes provide
defaults (a class entry may carry `states` too). `invalid` on `text_input` derives
from `input_type` validation or the optional `validator` Rhai ref.

| primitive | exposed states |
|---|---|
| `button` | hover, pressed, focus, disabled |
| `text_input` | hover, focus, disabled, invalid |
| `select` | hover, pressed, focus, disabled, open |
| `checkbox` / `switch` / `radio` | hover, pressed, focus, disabled, checked, unchecked |
| `slider` | hover, focus, disabled, dragging |

```ron
classes: {
    "screen": ( style: { "background": "$color.surface" } ),
    "btn":    ( style: { "background": "$color.primary", "color": "$color.on-primary", "radius": "$radius.md" } ),
}
```

### Shadows, borders, dividers (open-menu example)

Paint-only concerns, all via tokens in `style` — no new primitives:

```ron
// open menu / popover panel
style: {
    "background": "$color.surface-raised",
    "radius": "$radius.lg",       // dimension token
    "shadow": "$shadow.menu",      // DTCG shadow composite token
    "border": "$border.subtle",    // DTCG border composite token (color + width + style)
}
```

**Dividers between items** are compositional, not a primitive — a 1px
container node between items (works inside `repeat` and `options.template`):

```ron
( id: "divider", type: "container",
  props: { "width": ( mode: "fill" ), "height": ( mode: "fixed", value: 1 ) },
  style: { "background": "$color.divider" } )
```

For a static (non-repeated) menu, a per-item border is equivalent:
`style: { "border": "$border.divider" }` on each item. Rule of thumb: repeated
lists → divider node; static menus → item border.

## 3. DTCG token mapping (2025.10 spec)

Every styled value is a token reference (`$group.name`, analogous to the DTCG
alias `{group.name}`), never a raw value. Broken reference = validation error,
never a silent fallback — enforced once pipeline step 6 (token resolution,
[ir-lifecycle.md](ir-lifecycle.md) §2) lands; today the pass checks the `$...`
prefix only.

| DTCG type | kind | maps to |
|---|---|---|
| `color` | scalar | `style` paint: `color`, `background`, `border-color` → `$color.*` |
| `dimension` | scalar | layout props (`gap`, `padding`, fixed sizes) and `style.radius` → `$space.*`, `$size.*` |
| `fontFamily` | scalar | via composite `typography` token → `style.typography` on text |
| `fontWeight` | scalar | via composite `typography` token |
| `number` | scalar | `opacity`, `lineHeight` → `$number.*` |
| `duration` | scalar | animation declarations → `$time.*` |
| `cubicBezier` | scalar | animation easing → `$easing.*` |
| `strokeStyle` | scalar | `style` border/line style |
| `border` | composite | `style.border` (composite token ref) |
| `shadow` | composite | `style.shadow` |
| `gradient` | composite | `style.background` accepts a gradient ref |
| `typography` | composite | `style.typography` on text nodes |
| `transition` | composite | node's default animation spec (duration + delay + easing) |

Structural DTCG features: groups → reference path (inherited `$type` allowed);
aliases → `$...` refs; themes/modes → named theme documents; `$extensions`
preserved in the token file, ignored by the canvas; `$description` is metadata.
Animations (task #18): per node `{ property, from, to, duration: "$time.fast",
easing: "$easing.out", trigger: "on_press" }`.
