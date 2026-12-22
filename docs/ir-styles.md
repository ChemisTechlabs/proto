# IR styles, layout and tokens

Back to [ir.md](ir.md). Primitives and their props:
[ir-primitives.md](ir-primitives.md).

## 1. Layout, sizing, scroll

Layout kinds and target mapping (set covers SwiftUI, Flutter, GPUI):

| IR `layout` | SwiftUI                  | Flutter                | GPUI canvas                                                                            |
| ----------- | ------------------------ | ---------------------- | -------------------------------------------------------------------------------------- |
| `row`       | `HStack`                 | `Row`                  | `div().flex_row()`                                                                     |
| `column`    | `VStack`                 | `Column`               | `div().flex_col()`                                                                     |
| `grid`      | `Grid` / `LazyVGrid`     | `GridView` + delegate  | canvas implements (nested flex or custom `Element`); exporters emit target's real grid |
| `stack`     | `ZStack` + `.position()` | `Stack` + `Positioned` | `div().relative()` + children `.absolute()`                                            |

- Only container declares `layout`; children of `stack` may declare `position`
  (relative to parent, default center — pure ZStack case).
- Child sizing: `fixed` (own measurement), `fill` (expand to what parent gives),
  `hug` (intrinsic). Parent uses same enum for its own size.
- Sizing props (`width`, `height`, `min/max_width/height`) accepted by **every**
  node, leaves included (`text`, `image`, `text_input`, `select`, `slider`):
  leaf still declares its own size, `style` never carries geometry. Layout
  (`layout`, grid) and spacing (`gap`, `padding`, `margin`, `align`, `justify`)
  stay box-only.
- Flutter wrapper → IR prop: `SingleChildScrollView` → `scroll`, `Padding`
  inside box → `padding`, `Padding` wrapped around single child for outer space
  → child `margin`, `Expanded`/`Flexible` → child `fill`,
  `SizedBox`/`ConstrainedBox` → `fixed` + min/max, `Align`/`Center` → `align`,
  `DecoratedBox` → `style`.

### Margin (outer spacing)

`margin` layout prop on box primitives (box set of §1 layout/spacing props —
unlike `width`/`height`, which every node accepts), same value shape as
`padding`: one `$space.*` token ref or 1–4 refs (top/right/bottom/left).
Semantics closed to avoid CSS pitfalls:

- No collapsing, no negative values, no `auto`. Child's layout box its
  **margin-box**: parent lays out margin-boxes, `gap` adds between them —
  distance between two siblings = margin + gap + margin.
- Centering/alignment stays on parent (`align`/`justify`) — one way to do each
  thing.
- In `stack`, margin offsets child from its `position` anchor.
- Inside scroll container, margin applies per child, including first/last.
- `fill` child's margin reduces space parent offers it.
- Token refs only (`$space.*` group, enforced), like `gap`/`padding` — no
  literals in layout props.

Export mapping: GPUI native margin; web CSS `margin`; SwiftUI `.padding()` and
Compose `Modifier.padding` (from parent's perspective these occupy space outside
child, i.e. margin); Flutter emits `Padding` wrapper at codegen.

```json
// "16px around this button" without a wrapper container
{
  "id": "cta",
  "type": "button",
  "props": { "button": { "label": "Continue", "margin": "$space.4" } }
}
```

### Scrollbar

`scroll` container prop, so **canvas draws scrollbar itself** — unlike Figma
(presents no scrollbar) and Penpot (native OS scrollbar), which cannot style it.
Scrollbar style `style` entry, theme-driven by default:

```json
"style": {
    "scrollbar": "$scrollbar.default"
}
```

Per-node literal composite overrides also allowed in local `style` (e.g.
`"scrollbar": { "thumb": "$color.outline", "track": "$color.surface_dim", "width": 8, "radius": 4, "visibility": "auto" }`).

- `visibility`: `auto` (appears while scrolling / on hover), `always`, `none`.
- No arrows: legacy pattern absent from modern toolkits; excluded from schema.
- Canvas maps to gpui-kit `scroll::Scrollbar`. Export: web `::-webkit-scrollbar`
  / `scrollbar-color`; Flutter `ScrollbarThemeData`; **SwiftUI degrades** —
  native indicators only; emitter documents degradation.

### Per-target degradation (v1)

Small and factual, following scrollbar pattern above — where target cannot carry
v1 feature, emitter degrades and documents it; where IR itself forbids shape,
parse/validation error, not degradation case:

| feature                                        | targets without support       | behavior                                                                                                  |
| ---------------------------------------------- | ----------------------------- | --------------------------------------------------------------------------------------------------------- |
| scrollbar styling                              | SwiftUI                       | native indicators only; emitter documents degradation                                                     |
| `wrap` on `row`/`column`                       | targets without wrapping      | degrade to non-wrapping row/column; emitter documents degradation                                         |
| `text.wrap: nowrap`                            | targets without no-wrap text  | degrade to wrapping text; emitter documents degradation                                                   |
| `border` style `dotted`                        | GPUI canvas (solid/dashed)    | renders dashed; canvas records `unsupported-border-style`                                                 |
| `linear` gradient, stop count ≠ 2              | GPUI canvas (two stops)       | first stop color paints; canvas records `unsupported-gradient-paint`                                      |
| `linear` gradient stop position outside 0..=1  | GPUI canvas (0..=1 positions) | identified (`unsupported-gradient-paint`); first stop color paints; declared positions never clamped      |
| `position.anchor` other than stack node itself | all                           | identified (`unsupported-stack-anchor`); default center anchor paints (sibling anchoring not implemented) |
| `position` outside `stack` parent              | all (not a degradation case)  | validation error                                                                                          |
| `repeat` without `key`                         | all (not a degradation case)  | not possible — parse error (`key` required)                                                               |

## 2. Styles: tokens, cascade, classes, variants, states

- **Theme**: one theme per project (name) with N modes, held as typed `Theme`
  documents (`{"Theme": {...}}`, DTCG subset — [ir-project.md](ir-project.md)
  §4): base mode document (`themes/<name>.json`, no `extends`) plus one override
  document per mode (`themes/<name>.<mode>.json`, `extends: <name>`). Frame
  picks `theme: ( name, mode )`; board placements may override `mode`.
  `(name, mode)` pair selects exactly one document — unknown mode error, not
  silent fallback — resolution cascades per token: mode document wins, tokens it
  does not carry fall back through `extends` to base. Nodes store only
  references (`"$color.surface"`).
- **Variant**: typed prop of primitive, closed enum in its prop schema (e.g.
  button `primary | secondary | ghost`). Never a class. Renderer maps to
  primitive's built-in variant (gpui-kit `.primary()`); theme maps variant →
  tokens; exporters translate.
- **Class**: named, reusable paint bundle, not a variant of any primitive
  (`"card"`, `"screen"`, `"btn"`). Tokens are values, variants are looks of one
  primitive, states are interaction — class the reusable composition under one
  name. Lint (Rhai): referenced once → inline into local `style`; never
  referenced → `unused-class` warning.
- **Local `style`**: per-node overrides. No implicit inheritance — node declares
  its style explicitly via global or local tokens, so isolated component makes
  sense anywhere; complex changes are Rhai. `text` node without `style.color`
  renders in theme's `color.on-surface` token when it resolves, otherwise fixed
  neutral `#6b7280` (`FALLBACK_TEXT_COLOR` in `src/canvas/presentation.rs`) —
  never GPUI/system Label default, so IR content colors never follow system
  appearance (light/dark). Literals only in local `style`; provenance recorded
  at load. Spacing lives only in layout props — `gap` (between children),
  `padding` (inside box), `margin` (outer, §1) — never in `style`. Style
  vocabulary closed: unknown style keys **parse errors** (`deny_unknown_fields`
  on `Style` struct in `src/style.rs`; former flatten escape hatch removed) —
  forward compatibility (new paint keys in later IR versions) belongs to
  schema-version minor-bump mechanism.

**Cascade**, fixed and resolved **at load**: theme defaults (resolved through
mode cascade of [ir-project.md](ir-project.md) §4) < class styles (in listed
order) < local `style`. Canvas and exporters only ever see resolved values.
Data-driven paint bindings (`style.<key>` entries in `bindings`,
[ir-data-events.md](ir-data-events.md) §1) resolve at **render time** in node's
scope (repeat aliases, state, inline data), sit **above** local `style`, per
key: theme defaults < class styles (listed order) < local `style` < `style.*`
bindings.

**Interaction states** (`states` field) — per-node style layers applied at
runtime when canvas reports interaction state. Valid only on interactive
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

`nodes` form how component restyles its internals (e.g. radio dot) on root's
state — same id-keyed patch mechanism as frame states and breakpoints (see
[ir-lifecycle.md](ir-lifecycle.md)). Merge order: base cascade, then state
layers in fixed order `focus < hover < pressed < disabled`;
`checked`/`unchecked` mutually exclusive pair, `invalid` exists only on
`text_input` — no primitive exposes `valid` state (`state_names` in
`src/node.rs`). Theme and classes provide defaults (class entry may carry
`states` too). `invalid` on `text_input` derives from `input_type` validation or
optional `validator` Rhai ref.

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

**Dividers between items** compositional, not a primitive — 1px container node
between items (works inside `repeat` and `options.template`):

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

For static (non-repeated) menu, per-item border equivalent:
`style: { "border": "$border.divider" }` on each item. Rule of thumb: repeated
lists → divider node; static menus → item border.

### Per-side borders

`border` composite `{color, width, style}` — all-sides values — plus optional
**`sides`** map of per-side width overrides, keyed by `top` / `right` / `bottom`
/ `left`, each entry `{width}` map (a dimension; token refs allowed). Listed
side overrides all-sides `width` for that side; **unlisted sides keep all-sides
width**:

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

Requiredness (composite requiredness policy): `color`, `width` and `style`
remain required exactly as before — composite without `sides` backward
compatible, paints uniform all-sides border; `sides` optional, each side entry
requires its `width`. Theme `$border.*` tokens carry same shape (`sides` map
sits inside token's `$value`), so class can reference per-side token like any
other.

**Per-side color and style are not supported.** GPUI paints one border color and
one line style per quad (`gpui::quad` takes a single `border_color` /
`border_style`; only widths are per-side `Edges`), so per-side colors would need
one quad per side with corner-radius double-paint artifacts at corners. Side
entry carrying `color` or `style` (or any unknown field), unknown side name,
non-map `sides` value, or malformed entry **invalid composite**: canvas records
`invalid-composite` diagnostic, border does not resolve (same policy as broken
required field). Per-side color/style remain future work.

Canvas paints resolved per-side widths through GPUI's per-side `Edges` and
writes them into logical layout (`Style.border_widths`), so children are inset
only on sides that actually paint — bottom-only rule insets only bottom.
Overflow clip inset follows same per-side widths. `border-color` remains uniform
longhand override of composite's color across all painted sides.

## 3. DTCG token mapping (2025.10 spec)

Every styled value token reference (`$group.name`, analogous to DTCG alias
`{group.name}`), never raw value. Broken reference = validation error, never
silent fallback. Token resolution (pipeline step 6) implemented once in crate —
`ThemeSet::resolve_token` in `src/theme.rs` — so every consumer (canvas,
exporters, validator) shares one implementation: validates ref shape, resolves
through mode cascade, follows DTCG alias strings (`"{group.name}"` in `$value`)
with cycle detection, returns structured errors (malformed ref, unknown
theme/mode/group/token, alias cycle). Load-time validator resolves every `$...`
ref of **frame** document against frame's own `theme` through this
implementation when themes are loaded (`ValidationContext` in
`src/validate.rs`); without loaded themes, refs shape-checked at parse only.
Registries, design systems, boards and projects carry no theme context of their
own — their refs resolve at using frame and stay shape-checked only.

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
| `gradient`    | composite | `style.background` accepts gradient ref                                                 |
| `typography`  | composite | `style.typography` on text nodes                                                        |
| `transition`  | composite | node's default animation spec (duration + delay + easing)                               |

`$type` values carried on theme groups and leaves are DTCG type names of this
table — enforced set exactly these 13 types (`check_theme`/`DTCG_TYPES` in
`src/validate.rs`); leaf's `$type` overrides its group's. Token resolution uses
exactly two-segment `$group.name` form (nested groups outside typed subset),
alias-shaped `$value` string must be well-formed `"{group.name}"` — exactly two
segments (both enforced).

Structural DTCG features: groups → reference path (inherited `$type` allowed;
typed group nests its leaves under `tokens` — [ir-project.md](ir-project.md)
§4); aliases → `$...` refs, and `"{group.name}"` alias strings inside `$value`;
themes/modes → typed `Theme` documents indexed by `(name, mode)` with `extends`
cascade; `$extensions`, `$root`, and nested groups outside typed subset;
`$description` metadata. Animations (task #18): per node
`{ property, from, to, duration: "$time.fast", easing: "$easing.out", trigger: "on_press" }`.

### Unit policy

Canonical units for IR: **tokens carry px strings** (`"4px"`, `"14px"`, as in
fixtures) and **canvas works in px** — one IR px is one canvas point. Exporters
convert per target; IR itself never does unit algebra (no `calc()`, no mixed
units inside one value):

| target            | dimension unit         | conversion from IR px                         |
| ----------------- | ---------------------- | --------------------------------------------- |
| canvas (gpui-kit) | px                     | identity                                      |
| iOS (SwiftUI)     | pt                     | 1 px = 1 pt                                   |
| Android (Compose) | dp (sp for text sizes) | 1 px = 1 dp; text sizes in sp                 |
| web (CSS)         | px or rem              | 1 px = 1 px; `rem` = px / root font size (16) |

Token values stay in px end to end; only emitter converts, so dimension token
means same thing on every target.
