# component_catalog_proto — the HTML component catalog as a flatten IR project

The pure HTML/CSS component catalog of
[../component_catalog_html/index.html](../component_catalog_html/index.html)
mapped into the proto IR, in the **flatten project layout**: one file per
structure, all sitting at the same level as `project.json`. Same page, same
sections, same fictional data — expressed with the closed primitive vocabulary,
classes, frame-local components, `repeat` over inline data, and token refs
instead of CSS.

`catalog.frame.json` is a **content-preserving conversion** of the previous
single-file catalog fixture (`catalog.json`, root tag `{"Frame": ...}` with an
inline `schema_version`): the envelope's `schema_version` was removed (the IR
dialect version is centralized in `project.json`) and a `$schema` hint was added
as the first key of the file, next to the root tag; every other byte of content
— id, title, theme, viewport, data, state, 70 classes, 7 frame-local components,
and the root tree — is unchanged.

## Files

| file                 | role                                                                                                                        |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `project.json`       | workspace entry point: centralized `schema_version`, meta, defaults, and the explicit `boards`/`frames`/`themes` path lists |
| `catalog.board.json` | the board: absolute canvas placing `catalog.frame.json` at `(0, 0)` on an 8px snap grid                                     |
| `catalog.frame.json` | the frame document: the whole catalog page as one IR tree (envelope + root node)                                            |
| `catalog.theme.json` | the `brand` / `light` theme: every token ref used by the frame, as DTCG-typed groups                                        |
| `README.md`          | this file: structure notes (flatten-export convention)                                                                      |

## Conventions

**Naming.** `<name>.<kind>.json` — `catalog.board.json`, `catalog.frame.json`,
`catalog.theme.json` — plus the fixed entry point `project.json`. In the flatten
layout every file sits at the **same level** as `project.json`; the classic
subdirectory layout (`boards/main.json`, `themes/brand.json`) loads equally. An
override mode would be `<name>.<mode>.theme.json`.

**Root kind tags.** Every document is externally tagged: `{"Project": {...}}`,
`{"Board": {...}}`, `{"Frame": {...}}`, `{"Theme": {...}}`. The tag alone
resolves the document kind — the file name carries no kind information for the
loader.

**Version.** `schema_version` ("1.0.0") lives **only** in `project.json`.
Structure files (Board/Frame/Theme) carry no `schema_version`; absent means
"inherits the project's".

**`$schema` hint.** Every file carries
`"$schema": "../../schemas/ir.schema.json"` as the first key of the file, next
to the root kind tag (not inside it). It is an editor/AI validation hint, not
the version carrier, and it points at the committed combined JSON Schema, which
declares it as an allowed property on every root branch. Two layers of checking:

- **Structural** — any JSON Schema validator against `schemas/ir.schema.json`
  (generated from the Rust structs; editors pick it up via `$schema`).
- **Semantic** — `proto validate <dir>` (from the repo root:
  `cargo run --quiet -- validate examples/component_catalog_proto`) loads the
  whole directory and runs the semantic pass: type/prop resolution, `@`-ref
  scopes, token resolution against the loaded themes, and cross-document
  referential integrity. Exit 0 and no output means no findings.

**References.**

- `project.json` lists `boards`/`frames`/`themes` as **relative paths**
  (`"catalog.board.json"`); boards load exclusively from that list.
- A board placement's `frame` field holds a **relative path**
  (`"catalog.frame.json"`) — placements reference frames, never copy them.
- A frame's `theme` is `{"name": "brand", "mode": "light"}` — **by name**, not
  path. It selects exactly one loaded `Theme` document indexed by
  `(name, mode)`; an unknown pair is an error, never a silent fallback.
- A board's `parent` is `{"project": "component-catalog"}` and must match
  `project.json`'s `meta.id` exactly (cross-document check).
- Inside the frame, nodes store only **token refs** (`$group.name`, e.g.
  `$color.primary`, `$space.4`) and **`@` refs** (`@data.members` inline data,
  `@ui.tab` state paths, `@props.x` component holes, repeat aliases like
  `@g.links`). Token refs resolve through the frame's theme
  (`ThemeSet::resolve_token`); every `$...` ref in every file of this directory
  must resolve — the test suite checks this with the themes loaded.

**Theme.** `catalog.theme.json` is the base mode document of theme `brand`
(`extends` absent). Its groups cover all 97 distinct refs used by the frame:
`$color.*` (33, palette from the CSS custom properties of
`../component_catalog_html/styles.css`), `$border.*` (11, border composites),
`$gradient.*` (1), `$radius.*` (3), `$space.*` (19, spacing props must reference
this group), and `$type.*` (30, typography composites). Tokens added for exact
CSS fidelity are named by their exact value — `$space.*`/`$text.*` by px with
the decimal point written as a hyphen (`$space.10px`, `$text.12-75px` = 12.75px)
and `$type.*` composites as `<size>px-w<weight>-lh<unitless>`, the line-height
carried as its px equivalent because the IR does no unit algebra
(`$type.15-75px-w650-lh1-55` = 15.75px/650, lh 24.4125px). The exact `$type.*`
composites carry size AND weight AND line-height, so every typography use
matches its CSS rule exactly and no node needs the `$text.*` size scale — those
tokens stay declared but unreferenced. Group and token names are
`[A-Za-z0-9_-]+`; `$type` values stay within the documented DTCG set. There is
no `$shadow` group — the CSS has no box-shadows. The theme additionally declares
tokens the frame does not reference yet: CSS custom properties with no current
use (`$color.danger-hover`, `$color.sidebar-border`, `$color.sidebar-hover-bg`,
`$color.tooltip-bg`, `$color.tooltip-text` — hover states are unmapped), scale
tokens staged for later passes (the `$text.*` size scale, `$space.11px`,
`$type.15px-w600-lh1-55`), and legacy tokens kept at their original values
(`$radius.lg`, `$type.body-lg`, `$type.body-sm`, `$type.display`,
`$type.heading-2`, `$type.heading-4`, `$type.label`, `$type.lead`).

## Mapping table (HTML/CSS → IR)

| HTML/CSS in `../component_catalog_html/`                                                                                                                                                                                                  | IR in `catalog.frame.json`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `<div class="app">` with `grid-template-columns: 250px 1fr`                                                                                                                                                                               | root `page` → `sidebar` container (fixed 250 width) + `main` container (fill), row layout                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `.sidebar { position: sticky; overflow-y: auto }`                                                                                                                                                                                         | container props `scroll: "vertical"` + fixed width (sticky is a board-placement concern, not a node prop)                                                                                                                                                                                                                                                                                                                                                                                                          |
| `<a href="#x">` nav links                                                                                                                                                                                                                 | `button` `variant: "ghost"` + `events: { "on_press": "nav_go" }` — no link primitive; navigation is a Rhai handler. Repeated links → one node with `repeat` over `@data.nav`                                                                                                                                                                                                                                                                                                                                       |
| `<table><thead><tr><th>` + `<tbody><tr><td>`                                                                                                                                                                                              | `table` component: `columns` prop drives the header (`repeat` over `@props.columns`); each `<tr>` block becomes ONE row node with `repeat` over `@data.members`. No table primitive — a table is a column of row containers                                                                                                                                                                                                                                                                                        |
| `.table-wrap { overflow-x: auto }`                                                                                                                                                                                                        | `scroll: "horizontal"` on the table component root; canvas draws the scrollbar (`style.scrollbar`)                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `<ul>/<ol>/<li>`, nested lists                                                                                                                                                                                                            | container + one repeated node; nesting = `repeat` inside `repeat`                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `<dl><dt><dd>`                                                                                                                                                                                                                            | repeated row container with two `text` children (`@data.dl`)                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `class="alert alert-info"` (dark text, bright border)                                                                                                                                                                                     | `alert` component + `repeat` over `@data.alerts`; the instance passes `fg: "@a.fg"` (prop hole → icon/title/body `style.color` bindings paint the dark `--alert-*-text` color) and binds `style.background: "@a.bg"` + `style.border: "@a.border"` on the root — the record's `border` field carries the `$border.*` composite token (1px solid bright tone), the channel that actually paints a per-record border (a bare `style.border-color` binding resolves but the engine does not consume it at paint time) |
| `class="badge badge-success"`, `.badge-dot::before`                                                                                                                                                                                       | `badge` component + instance class `["badge-success"]` (root paint: background/border; the class `color` key is kept for export); dot = child container with `visible: "@props.dot"`. The label text and the dot paint the per-instance `fg` prop hole (`bindings: { "style.color": "@props.fg" }` / `{ "style.background": "@props.fg" }`) — the dot paints the same color as the label, which is exactly the CSS `currentColor` behavior                                                                         |
| `class="box alt"`                                                                                                                                                                                                                         | `box` component + instance class `["box-alt"]`                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `.btn .btn-primary`                                                                                                                                                                                                                       | primitive `button` with typed prop `variant: "primary"` (variant is never a class on a primitive)                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `.btn-danger`, `.btn-success`, `.btn-sm`, `.btn-lg` (paint-only looks)                                                                                                                                                                    | classes merged onto the button instance (`btn-danger`, `btn-sm`, …)                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `.btn:disabled`, `.disabled`                                                                                                                                                                                                              | `props: { "disabled": true }` (the `disabled` state layer paints it)                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `.pagination .disabled` (item visible, opacity 0.5)                                                                                                                                                                                       | data `disabled` flag bound to the button `disabled` prop (`bindings: { "disabled": "@p.disabled" }`) — every item stays visible; the engine paints the disabled state layer. Residual delta: engine disabled opacity 0.55 vs CSS 0.5                                                                                                                                                                                                                                                                               |
| `.btn-block` (full width)                                                                                                                                                                                                                 | `width: ( mode: "fill" )` — no wrapper                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `.mt { margin-top: 16px }` and CSS `margin-bottom`                                                                                                                                                                                        | `margin` layout prop with a `$space.*` token — margin-box semantics, no collapsing                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| CSS measures on text leaves (`.field > label` margin-bottom, `.help`/`.error-text` margin-top, `.demo-label` padding, `.section-title` padding-bottom/margin, `.stat-value` margin, `.accordion-body` padding, `.sidebar .brand` padding) | wrapper `container` nodes carry the spacing prop (text leaves accept no box props); the text keeps its paint class/local style inside. Single-edge CSS shorthands use the `$space.0px` token for the zero edges                                                                                                                                                                                                                                                                                                    |
| `.demo-body` wrapping a layout div (`.lay`, `.lay-grid`, `.btn-row`, …)                                                                                                                                                                   | two nested containers, as in the CSS: the outer node carries `class: ["demo-body"]` + padding `$space.18px`; the inner node carries the layout class with its own exact padding/gap (`.lay` 10px/10px, `.lay-sidebar`/`.lay-split` gap 14px, `.btn-row` gap 10px). Nodes where the inner class contributes no padding (`.btn-row`) stay merged on one node                                                                                                                                                         |
| `:hover`, `:focus`, `:active`                                                                                                                                                                                                             | not mapped in this file: hover/focus/active paint stays a theme concern; explicit `states: { "hover": … }` layers exist on the 7 interactive primitives, but the catalog buttons keep the theme defaults                                                                                                                                                                                                                                                                                                           |
| `input[type=radio]:checked ~ …` tabs                                                                                                                                                                                                      | `radio` group (shared two-way binding `@ui.tab`) + panels with `visible: "fn:tab_is_specs"`                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `<details>/<summary>` accordion                                                                                                                                                                                                           | `button` (summary) + body `text` with `visible: "@ui.faq_1"`                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `.modal:target { display: flex }`                                                                                                                                                                                                         | `overlay` primitive with `visible: "@ui.modal_open"`, `on_dismiss`, scrim = overlay `style.background` (`$color.overlay`)                                                                                                                                                                                                                                                                                                                                                                                          |
| `.tooltip:hover .tooltip-text`                                                                                                                                                                                                            | styled `text` with `class: ["tooltip"]` (dotted underline via `$border.dotted`); the hover-revealed `overlay` with `anchor` is future work                                                                                                                                                                                                                                                                                                                                                                         |
| `flex-wrap: wrap`                                                                                                                                                                                                                         | no v1 equivalent → `layout: "grid"` with `columns: [ ( track: "adaptive", min: 120 ) ]`                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `grid-template-areas`                                                                                                                                                                                                                     | nested row/column composition in v1; areas map to `span` at export                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| CSS multi-column (`columns: 3`, masonry)                                                                                                                                                                                                  | no v1 equivalent → grid adaptive fallback                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `display: inline-block` tags                                                                                                                                                                                                              | `layout: "row"` with hug-sized children                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `linear-gradient(135deg, …)` card media                                                                                                                                                                                                   | gradient token: `style: { "background": "$gradient.card-media" }`                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| inline `style="width: 72%"`                                                                                                                                                                                                               | layout prop `width: ( mode: "fixed", value: 72 )` — the IR `Measure` has no percentage mode, so the px value is a documented approximation (open point, see below)                                                                                                                                                                                                                                                                                                                                                 |
| `<input type="date"/"color"/"file">`                                                                                                                                                                                                      | composites (component over `text_input`/`button`/`overlay`), not primitives                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `prefers-color-scheme: dark` media query                                                                                                                                                                                                  | theme modes: an override-mode Theme document (`extends: "brand"`) + placement `mode` override; the frame is never copied. This project ships the `light` base mode only                                                                                                                                                                                                                                                                                                                                            |
| `<strong>/<em>/<mark>/<code>` inline                                                                                                                                                                                                      | rich text runs — open point                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| CSS custom properties (`--primary`…)                                                                                                                                                                                                      | DTCG tokens in `catalog.theme.json`; nodes only store `$...` refs                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| ~1000 lines of repeated markup                                                                                                                                                                                                            | 1 frame document: components (`alert`, `badge`, `box`, `demo`, `field`, `section`, `table`) written once + `repeat` over inline data (`data.value`)                                                                                                                                                                                                                                                                                                                                                                |

## Open points and accepted deviations (fidelity audit)

Verified against `../component_catalog_html/styles.css` (base font 15px, 1rem =
15px). Items the current IR vocabulary cannot express, or that remain for later
passes. The no-implicit-inheritance wiring (docs/ir-styles.md §2), the
`badge-dot` `currentColor` dot paint, and the pagination `.disabled` re-map are
RESOLVED — see the mapping table rows above for the mechanisms (per-node local
style, component `@props` holes, `style.*` bindings).

- **Percentage widths** (progress bars `style="width: 72%"`): the `Measure`
  vocabulary has no percentage mode; fixed px values are kept and documented.
- **`btn-sm` / `error-text` typography** keep `$type.caption`: size and weight
  match the CSS exactly (12px/600); the composite's 16px line-height vs the
  CSS-computed 16.8px (`.btn` lh 1.4) / 18.6px (body lh 1.55) is an accepted
  delta.
- **`mono` class**: the CSS size is context-dependent (`code` 0.86em vs
  family-only `.text-mono`/`td.text-mono` inheriting 15px/13.5px); one composite
  cannot match every context, so the 13px composite is retained.
- **Per-side borders and per-corner radii** are inexpressible: `section-title`
  and `demo-label` use full-perimeter border composites (CSS paints
  border-bottom only; the IR paints all four sides) and `quote` keeps
  `$radius.md` (CSS `0 8px 8px 0`).
- **Remaining fidelity gaps** (later passes; the exact tokens for most are
  already declared in the theme): the missing `dl-horizontal` demo; avatar
  sm/lg/square variants (the fixture renders every avatar at 40px; card3's 64px
  avatar carries the exact avatar-lg 18px initials); `input[type=date]`/
  `[type=color]` (no `InputType` variants); list-group rows 2–4 badge variant
  paints (row `bg`/`fg` drive both the row and the badge; the CSS wants
  per-badge variant colors); the thead 2px bottom border and tab strip
  border-bottom; `brand` border-bottom (needs a `$border.*` composite in the
  sidebar-border color); fieldset legend padding `0 6px`; badge label typography
  11.25px/650 (needs a `$type.11-25px-w650-lh1-55` composite); table cell
  typography 13.5px and per-cell padding (the fixture pads rows, not cells);
  `file-btn` 13.2px/600 label typography (engine default 13.5px/600); pagination
  item measures (min-width 34px, padding 6px 10px, 13.2px); quote and
  accordion-summary text colors (container/button-level paint does not reach the
  text leaves); `.nav-section` margins and nested-list indents; progress-bar
  track height/border details.
- **Accepted deviations** (already mapped, kept consistent): inline-list links
  as ghost buttons (no link primitive), hover/focus/active states unmapped,
  light base mode only, rich inline text runs, tooltip hover bubble,
  text-transform/letter-spacing/list markers/negative margins inexpressible.

## Efficiency summary

The HTML page repeats the same markup for every nav item, list item, table row,
badge, alert and avatar. In the IR each of those is **data** (`data.value`, 18
collections) rendered by **one node with `repeat`**, and each repeated _pattern_
is a **component** whose subtree is written once (7 frame-local components).
Node count in the IR is proportional to structure, not to data rows.
