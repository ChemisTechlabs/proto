# IR styles, layout and tokens

Back to [ir.md](ir.md). Primitives and their props:
[ir-primitives.md](ir-primitives.md).

## 1. Layout, sizing, scroll

Layout kinds and their target mapping (the set covers SwiftUI, Flutter, GPUI):

| IR `layout` | SwiftUI                  | Flutter                | GPUI canvas                                                                                |
| ----------- | ------------------------ | ---------------------- | ------------------------------------------------------------------------------------------ |
| `row`       | `HStack`                 | `Row`                  | `div().flex_row()`                                                                         |
| `column`    | `VStack`                 | `Column`               | `div().flex_col()`                                                                         |
| `grid`      | `Grid` / `LazyVGrid`     | `GridView` + delegate  | canvas implements (nested flex or custom `Element`); exporters emit the target's real grid |
| `stack`     | `ZStack` + `.position()` | `Stack` + `Positioned` | `div().relative()` + children `.absolute()`                                                |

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
  inside the box → `padding`, `Padding` wrapped around a single child for outer
  space → child `margin`, `Expanded`/`Flexible` → child `fill`,
  `SizedBox`/`ConstrainedBox` → `fixed` + min/max, `Align`/`Center` → `align`,
  `DecoratedBox` → `style`.

### Margin (outer spacing)

`margin` is a layout prop on box primitives (the box set of §1 layout/spacing
props — unlike `width`/`height`, which every node accepts), with the same value
shape as `padding`: one `$space.*` token ref or 1–4 refs
(top/right/bottom/left). Semantics are closed to avoid CSS pitfalls:

- No collapsing, no negative values, no `auto`. The child's layout box is its
  **margin-box**: the parent lays out margin-boxes, and `gap` adds between them
  — distance between two siblings = margin + gap + margin.
- Centering/alignment stays on the parent (`align`/`justify`) — one way to do
  each thing.
- In `stack`, margin offsets the child from its `position` anchor.
- Inside a scroll container, margin applies per child, including first/last.
- A `fill` child's margin reduces the space the parent offers it.
- Token refs only (`$space.*` group, enforced), like `gap`/`padding` — no
  literals in layout props.

Export mapping: GPUI native margin; web CSS `margin`; SwiftUI `.padding()` and
Compose `Modifier.padding` (from the parent's perspective these occupy space
outside the child, i.e. margin); Flutter emits a `Padding` wrapper at codegen.

```json
// "16px around this button" without a wrapper container
{
  "id": "cta",
  "type": "button",
  "props": { "button": { "label": "Continue", "margin": "$space.4" } }
}
```

### Scrollbar

`scroll` is a container prop, so **the canvas draws the scrollbar itself** —
unlike Figma (presents no scrollbar) and Penpot (native OS scrollbar), which
cannot style it. The scrollbar style is a `style` entry, theme-driven by
default:

```json
"style": {
    "scrollbar": "$scrollbar.default"
}
```

Per-node literal composite overrides are also allowed in local `style` (e.g.
`"scrollbar": { "thumb": "$color.outline", "track": "$color.surface_dim", "width": 8, "radius": 4, "visibility": "auto" }`).

- `visibility`: `auto` (appears while scrolling / on hover), `always`, `none`.
- No arrows: legacy pattern absent from modern toolkits; excluded from the
  schema.
- Canvas maps to gpui-kit `scroll::Scrollbar`. Export: web `::-webkit-scrollbar`
  / `scrollbar-color`; Flutter `ScrollbarThemeData`; **SwiftUI degrades** —
  native indicators only; the emitter documents the degradation.

### Per-target degradation (v1)

Small and factual, following the scrollbar pattern above — where a target cannot
carry a v1 feature, the emitter degrades and documents it; where the IR itself
forbids the shape, it is a parse/validation error, not a degradation case:

| feature                                            | targets without support       | behavior                                                                                                         |
| -------------------------------------------------- | ----------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| scrollbar styling                                  | SwiftUI                       | native indicators only; the emitter documents the degradation                                                    |
| `wrap` on `row`/`column`                           | targets without wrapping      | degrade to a non-wrapping row/column; the emitter documents the degradation                                      |
| `text.wrap: nowrap`                                | targets without no-wrap text  | degrade to wrapping text; the emitter documents the degradation                                                  |
| `border` style `dotted`                            | GPUI canvas (solid/dashed)    | renders dashed; the canvas records `unsupported-border-style`                                                    |
| `linear` gradient, stop count ≠ 2                  | GPUI canvas (two stops)       | first stop color paints; the canvas records `unsupported-gradient-paint`                                         |
| `linear` gradient stop position outside 0..=1      | GPUI canvas (0..=1 positions) | identified (`unsupported-gradient-paint`); first stop color paints; declared positions are never clamped         |
| `position.anchor` other than the stack node itself | all                           | identified (`unsupported-stack-anchor`); the default center anchor paints (sibling anchoring is not implemented) |
| `position` outside a `stack` parent                | all (not a degradation case)  | validation error                                                                                                 |
| `repeat` without `key`                             | all (not a degradation case)  | not possible — parse error (`key` is required)                                                                   |

## 2. Styles: tokens, cascade, classes, variants, states

- **Theme**: one theme per project (name) with N modes, held as typed `Theme`
  documents (`{"Theme": {...}}`, DTCG subset — [ir-project.md](ir-project.md)
  §4): a base mode document (`themes/<name>.json`, no `extends`) plus one
  override document per mode (`themes/<name>.<mode>.json`, `extends: <name>`).
  Frame picks `theme: ( name, mode )`; board placements may override `mode`. The
  `(name, mode)` pair selects exactly one document — an unknown mode is an
  error, not a silent fallback — and resolution cascades per token: the mode
  document wins, tokens it does not carry fall back through `extends` to the
  base. Nodes store only references (`"$color.surface"`).
- **Variant**: typed prop of the primitive, closed enum in its prop schema (e.g.
  button `primary | secondary | ghost`). Never a class. Renderer maps to the
  primitive's built-in variant (gpui-kit `.primary()`); theme maps variant →
  tokens; exporters translate.
- **Class**: a named, reusable paint bundle that is not a variant of any
  primitive (`"card"`, `"screen"`, `"btn"`). Tokens are values, variants are
  looks of one primitive, states are interaction — a class is the reusable
  composition under one name. Lint (Rhai): referenced once → inline into local
  `style`; never referenced → `unused-class` warning.
- **Local `style`**: per-node overrides. No implicit inheritance — a node
  declares its style explicitly via global or local tokens, so an isolated
  component makes sense anywhere; complex changes are Rhai. A `text` node
  without `style.color` renders in the theme's `color.on-surface` token when it
  resolves, otherwise the fixed neutral `#6b7280` (`FALLBACK_TEXT_COLOR` in
  `src/canvas/presentation.rs`) — never the GPUI/system Label default, so IR
  content colors never follow the system appearance (light/dark). Literals only
  in local `style`; provenance recorded at load. Spacing lives only in layout
  props — `gap` (between children), `padding` (inside the box), `margin` (outer,
  §1) — never in `style`. The style vocabulary is closed: unknown style keys are
  **parse errors** (`deny_unknown_fields` on the `Style` struct in
  `src/style.rs`; the former flatten escape hatch was removed) — forward
  compatibility (new paint keys in later IR versions) belongs to the
  schema-version minor-bump mechanism.

**Cascade**, fixed and resolved **at load**: theme defaults (resolved through
the mode cascade of [ir-project.md](ir-project.md) §4) < class styles (in listed
order) < local `style`. Canvas and exporters only ever see resolved values.
Data-driven paint bindings (`style.<key>` entries in `bindings`,
[ir-data-events.md](ir-data-events.md) §1) resolve at **render time** in the
node's scope (repeat aliases, state, inline data) and sit **above** local
`style`, per key: theme defaults < class styles (listed order) < local `style` <
`style.*` bindings.

**Interaction states** (`states` field) — per-node style layers applied at
runtime when the canvas reports an interaction state. Valid only on interactive
primitives (validation error elsewhere). Two forms:

```json
"states": {
    "hover":   { "background": "$color.primary.hover" },
    "checked": {
        "style": { "border-color": "$color.primary" },
        "nodes": { "dot": { "style": { "background": "$color.primary" } } }
    }
}
```

The `nodes` form is how a component restyles its internals (e.g. the radio dot)
on the root's state — the same id-keyed patch mechanism as frame states and
breakpoints (see [ir-lifecycle.md](ir-lifecycle.md)). Merge order: base cascade,
then state layers in fixed order `focus < hover < pressed < disabled`;
`checked`/`unchecked` are a mutually exclusive pair, and `invalid` exists only
on `text_input` — no primitive exposes a `valid` state (`state_names` in
`src/node.rs`). Theme and classes provide defaults (a class entry may carry
`states` too). `invalid` on `text_input` derives from `input_type` validation or
the optional `validator` Rhai ref.

| primitive                       | exposed states                                      |
| ------------------------------- | --------------------------------------------------- |
| `button`                        | hover, pressed, focus, disabled                     |
| `text_input`                    | hover, focus, disabled, invalid                     |
| `select`                        | hover, pressed, focus, disabled, open               |
| `checkbox` / `switch` / `radio` | hover, pressed, focus, disabled, checked, unchecked |
| `slider`                        | hover, focus, disabled, dragging                    |

```json
"classes": {
    "screen": { "style": { "background": "$color.surface" } },
    "btn":    { "style": { "background": "$color.primary", "color": "$color.on-primary", "radius": "$radius.md" } }
}
```

### Shadows, borders, dividers (open-menu example)

Paint-only concerns, all via tokens in `style` — no new primitives:

```json
// open menu / popover panel
"style": {
    "background": "$color.surface-raised",
    "radius": "$radius.lg",
    "shadow": "$shadow.menu",
    "border": "$border.subtle"
}
```

**Dividers between items** are compositional, not a primitive — a 1px container
node between items (works inside `repeat` and `options.template`):

```json
{
  "id": "divider",
  "type": "container",
  "props": {
    "container": {
      "width": { "mode": "fill" },
      "height": { "mode": "fixed", "value": 1 }
    }
  },
  "style": { "background": "$color.divider" }
}
```

For a static (non-repeated) menu, a per-item border is equivalent:
`style: { "border": "$border.divider" }` on each item. Rule of thumb: repeated
lists → divider node; static menus → item border.

### Per-side borders

The `border` composite is `{color, width, style}` — the all-sides values — plus
an optional **`sides`** map of per-side width overrides, keyed by `top` /
`right` / `bottom` / `left`, each entry a `{width}` map (a dimension; token refs
allowed). A listed side overrides the all-sides `width` for that side;
**unlisted sides keep the all-sides width**:

```json
// CSS `border-bottom: 1px solid #d8dee6` (a bottom-only rule):
"border": {
  "color": "#d8dee6", "width": "0px", "style": "solid",
  "sides": { "bottom": { "width": "1px" } }
}

// CSS `border: 1px solid; border-bottom-width: 2px` (kbd-style): the
// unlisted sides keep the all-sides 1px, only the bottom overrides:
"border": {
  "color": "#b9c2cd", "width": "1px", "style": "solid",
  "sides": { "bottom": { "width": "2px" } }
}
```

Requiredness (the composite requiredness policy): `color`, `width` and `style`
remain required exactly as before — a composite without `sides` is backward
compatible and paints a uniform all-sides border; `sides` is optional, and each
side entry requires its `width`. Theme `$border.*` tokens carry the same shape
(the `sides` map sits inside the token's `$value`), so a class can reference a
per-side token like any other.

**Per-side color and style are not supported.** GPUI paints one border color and
one line style per quad (`gpui::quad` takes a single `border_color` /
`border_style`; only the widths are per-side `Edges`), so per-side colors would
need one quad per side with corner-radius double-paint artifacts at the corners.
A side entry carrying `color` or `style` (or any unknown field), an unknown side
name, a non-map `sides` value, or a malformed entry is an **invalid composite**:
the canvas records an `invalid-composite` diagnostic and the border does not
resolve (the same policy as a broken required field). Per-side color/style
remain future work.

The canvas paints the resolved per-side widths through GPUI's per-side `Edges`
and writes them into the logical layout (`Style.border_widths`), so children are
inset only on the sides that actually paint — a bottom-only rule insets only the
bottom. The overflow clip inset follows the same per-side widths. `border-color`
remains the uniform longhand override of the composite's color across all
painted sides.

## 3. DTCG token mapping (2025.10 spec)

Every styled value is a token reference (`$group.name`, analogous to the DTCG
alias `{group.name}`), never a raw value. Broken reference = validation error,
never a silent fallback. Token resolution (pipeline step 6) is implemented once
in the crate — `ThemeSet::resolve_token` in `src/theme.rs` — so every consumer
(canvas, exporters, validator) shares one implementation: it validates the ref
shape, resolves through the mode cascade, follows DTCG alias strings
(`"{group.name}"` in `$value`) with cycle detection, and returns structured
errors (malformed ref, unknown theme/mode/group/token, alias cycle). The
load-time validator resolves every `$...` ref of a **frame** document against
the frame's own `theme` through this implementation when themes are loaded
(`ValidationContext` in `src/validate.rs`); without loaded themes, refs are
shape-checked at parse only. Registries, design systems, boards and projects
carry no theme context of their own — their refs resolve at the using frame and
stay shape-checked only.

| DTCG type     | kind      | maps to                                                                                 |
| ------------- | --------- | --------------------------------------------------------------------------------------- |
| `color`       | scalar    | `style` paint: `color`, `background`, `border-color` → `$color.*`                       |
| `dimension`   | scalar    | layout props (`gap`, `padding`, fixed sizes) and `style.radius` → `$space.*`, `$size.*` |
| `fontFamily`  | scalar    | via composite `typography` token → `style.typography` on text                           |
| `fontWeight`  | scalar    | via composite `typography` token                                                        |
| `number`      | scalar    | `opacity`, `line-height` → `$number.*`                                                  |
| `duration`    | scalar    | animation declarations → `$time.*`                                                      |
| `cubicBezier` | scalar    | animation easing → `$easing.*`                                                          |
| `strokeStyle` | scalar    | `style` border/line style                                                               |
| `border`      | composite | `style.border` (composite token ref; optional `sides` per-side width overrides — §2)    |
| `shadow`      | composite | `style.shadow`                                                                          |
| `gradient`    | composite | `style.background` accepts a gradient ref                                               |
| `typography`  | composite | `style.typography` on text nodes                                                        |
| `transition`  | composite | node's default animation spec (duration + delay + easing)                               |

The `$type` values carried on theme groups and leaves are the DTCG type names of
this table — the enforced set is exactly these 13 types
(`check_theme`/`DTCG_TYPES` in `src/validate.rs`); a leaf's `$type` overrides
its group's. Token resolution uses exactly the two-segment `$group.name` form
(nested groups are outside the typed subset), and an alias-shaped `$value`
string must be well-formed `"{group.name}"` — exactly two segments (both
enforced).

Structural DTCG features: groups → reference path (inherited `$type` allowed;
the typed group nests its leaves under `tokens` — [ir-project.md](ir-project.md)
§4); aliases → `$...` refs, and `"{group.name}"` alias strings inside `$value`;
themes/modes → typed `Theme` documents indexed by `(name, mode)` with an
`extends` cascade; `$extensions`, `$root`, and nested groups are outside the
typed subset; `$description` is metadata. Animations (task #18): per node
`{ property, from, to, duration: "$time.fast", easing: "$easing.out", trigger: "on_press" }`.

### Unit policy

Canonical units for the IR: **tokens carry px strings** (`"4px"`, `"14px"`, as
in the fixtures) and **the canvas works in px** — one IR px is one canvas point.
Exporters convert per target; the IR itself never does unit algebra (no
`calc()`, no mixed units inside one value):

| target            | dimension unit         | conversion from IR px                         |
| ----------------- | ---------------------- | --------------------------------------------- |
| canvas (gpui-kit) | px                     | identity                                      |
| iOS (SwiftUI)     | pt                     | 1 px = 1 pt                                   |
| Android (Compose) | dp (sp for text sizes) | 1 px = 1 dp; text sizes in sp                 |
| web (CSS)         | px or rem              | 1 px = 1 px; `rem` = px / root font size (16) |

Token values stay in px end to end; only the emitter converts, so a dimension
token means the same thing on every target.
