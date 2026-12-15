# IR workspace: project, board, design system, viewport

Back to [ir.md](ir.md). Frame document (the IR itself): [ir.md](ir.md) §2.
Component registry rules: [ir-components.md](ir-components.md). Frame
states/breakpoints: [ir-lifecycle.md](ir-lifecycle.md).

The hierarchy **project > board > frame** is both a SurrealDB data structure
and a workspace directory layout. `project.ron` is the **entry point**: it
references other files by path; nothing is embedded inline (assets and boards
are never inlined into it).

## 1. Workspace layout and the two forms

```text
proj/
├── project.ron            entry point (meta, defaults, boards, components_dir, design_system, assets_root)
├── design_system.ron      design system document (referenced from project.ron)
├── boards/
│   └── main.ron           board documents — explicit ordered list in project.ron (order = menu order)
├── frames/
│   └── login.ron          frame documents (the IR; referenced by board placements)
├── components/            project component registry — directory scanned at import
│   ├── button.ron         each *.ron file is a registry: ComponentRegistry(<version>, { id → component })
│   └── _internal.ron      "_" prefix = reserved system file, never scanned as user content
├── themes/
│   ├── brand.json         base DTCG tokens for theme "brand"
│   └── brand.amoled.json  mode override (one file per mode; missing mode falls back to the base)
├── assets/                bitmaps/SVG referenced by asset id
└── fixtures/              mock data files
```

| form | use | content |
|---|---|---|
| workspace | authoring (human/agent) | multi-file directory above; RON for IR docs, JSON for DTCG themes, raw files for assets |
| bundle | interchange/export | single file (zip or custom binary — open point, [ir-lifecycle.md](ir-lifecycle.md)) with normalized JSON + asset bytes |

SurrealDB always stores the normalized JSON form. Assets are referenced by
path/id and are **never inlined into RON** — RON has no binary embedding.

Every `.ron` document opens with its **root kind tag** — `Project(...)`,
`Board(...)`, `Frame(...)`, `DesignSystem(...)`, `ComponentRegistry(...)` —
and the JSON twin carries the same tag as `{"<Kind>": ...}`
([ir.md](ir.md) Formats). The tag lets the loader parse any file without being
told its type first; ids are short and un-namespaced in files, and the
SurrealDB record id is derived on ingest (table per kind).

## 2. Viewport — who owns what

The viewport is the render rectangle — width × height (px or dp) — of the
surface a frame is drawn on. **Only the frame has a real size.** Project and
board never define one:

| level | viewport? | what it carries |
|---|---|---|
| `project.ron` | **no** | metadata + references only; `defaults` = `theme` + `mode` (theme references, not geometry) — §3 |
| board | **no** | infinite absolute canvas (`layout: "absolute"`, no flow); the only geometry is each placement's `position: ( x, y )` — §5 |
| placement | `viewport?` **override** | re-render the SAME frame at another size in the same board (desktop + mobile + tablet placements of one frame). It selects, never declares: the frame document keeps its own `viewport` |
| frame | `viewport` **required** | the canonical size of the frame (envelope, [ir.md](ir.md) §2) |
| design-system preview | `viewport: ( max_width, max_height )` | a maximum preview canvas for the component, not a frame viewport — §7 |

| kind | values |
|---|---|
| presets | `desktop` 1440×900, `laptop` 1280×800, `tablet` 834×1112, `mobile` 390×844 |
| explicit | `( width: 1440, height: 900 )` |

- Frame envelope: `viewport: ( preset: "desktop" )` or explicit size.
- A board placement may **override** `viewport` (plus `mode` and `state`) to
  show variants of the same frame — e.g. amoled mobile is the same frame with
  `viewport: ( preset: "mobile" )` + `mode: "amoled"`, never a copy. Calling a
  frame more than once in a board, each instance at its own size, is exactly
  what the override is for (example:
  [boards/main.ron](../examples/full-project/boards/main.ron)); the axes
  `viewport` × `mode` × `state` compose freely per placement.
- Breakpoints key off the frame's **effective** viewport width — the
  placement's `viewport?` override when present, otherwise the frame's own
  `viewport` ([ir-lifecycle.md](ir-lifecycle.md)).
- Design-system previews use a **maximum** viewport (`max_width`/`max_height`):
  the component decides its real size (`hug` shrinks, `fill` expands up to the
  limit) — §7.

## 3. project.ron

Validated example: [../examples/full-project/project.ron](../examples/full-project/project.ron).

| field | required | type | description |
|---|---|---|---|
| `schema_version` | yes | semver | |
| `meta` | yes | `( id, name, author, created, updated )` | e.g. `id: "app"` |
| `defaults` | yes | `( theme, mode )` | theme/mode defaults for frames/placements that don't override. **No viewport**: size lives exclusively on the frame's `viewport` (§2) |
| `boards` | yes | list of paths | explicit list; **order = menu order**; missing file = load error |
| `components_dir` | yes | path | directory scanned at import for project Components (§6) |
| `design_system` | no | path | design system document (§7) |
| `assets_root` | yes | path | base dir for the asset registry |

`themes/` is scanned by convention — no list needed: each file
`themes/<theme>.json` is the base of a theme, `themes/<theme>.<mode>.json` a
mode override (§4).

```ron
Project(
    schema_version: "1.0.0",
    meta: ( id: "app", name: "App", author: "gui",
            created: "2025-12-14", updated: "2025-12-14" ),
    defaults: ( theme: "brand", mode: "light" ),   // no viewport here — size lives on the frame
    boards: [ "boards/main.ron" ],          // order = menu order
    components_dir: "components",
    design_system: "design_system.ron",
    assets_root: "assets",
)
```

## 4. Themes: one theme, N modes

A project has **one theme** (by default; `defaults.theme` names it); modes
are variations inside it (`light`, `dark`, `amoled`, `catppuccin-latte`,
`rose-pine`, ...). Files are pure DTCG JSON (external token tooling emits
JSON; RON is only for IR documents):

- `themes/brand.json` — base tokens (DTCG 2025.10).
- `themes/brand.amoled.json` — mode override; missing mode falls back to the
  base file.

Frame picks `( theme: ( name: "brand", mode: "light" ) )`; a placement may
override `mode`. Mode files contain only the tokens that differ; the
cascade is base file < mode file. Examples: [../examples/full-project/themes/](../examples/full-project/themes/).

## 5. Board document and placements

Validated example: [../examples/full-project/boards/main.ron](../examples/full-project/boards/main.ron)
(full board document).

| field | required | type | description |
|---|---|---|---|
| `schema_version` | yes | semver | |
| `meta` | yes | `( id, title, ... )` | e.g. `"main"` |
| `parent` | yes | `( project: "app" )` | |
| `layout` | no (default `"absolute"`) | `"absolute"` | board canvas; frames positioned freely; only value supported in v1 |
| `background` | no | token ref | canvas background, e.g. `"$color.canvas"` |
| `grid` | no | `( size, visible )` | snap grid |
| `frames` | yes | list of placements | references, never copies |

Placement entry:

| field | required | description |
|---|---|---|
| `id` | yes | e.g. `"login-amoled-mobile"` |
| `frame` | yes | path/id of the frame document |
| `position` | yes | `( x, y )` on the absolute canvas |
| `viewport` | no | override of the frame's viewport (preset or explicit size) |
| `mode` | no | override of the frame's theme mode |
| `state` | no | named frame state to preview ([ir-lifecycle.md](ir-lifecycle.md)) |

Placements are the **only** frame references in the workspace: frame documents
store no `parent` back-reference ([ir.md](ir.md) §2) — a frame can be placed in
several boards, and the frame → board lookup is a query over placements.

```ron
frames: [
    ( id: "login-desktop", frame: "frames/login.ron",
      position: ( x: 0, y: 0 ) ),                                  // frame defaults
    ( id: "login-amoled-mobile", frame: "frames/login.ron",
      position: ( x: 1500, y: 0 ), viewport: ( preset: "mobile" ), mode: "amoled" ),
    ( id: "login-email-invalid", frame: "frames/login.ron",
      position: ( x: 0, y: 950 ), state: "email-invalid" ),
]
```

## 6. Project component registry: directory scan

At import/load the project scans `components_dir`: **every `*.ron` file** is
a registry document — a versioned map `id → Component`
([ir-components.md](ir-components.md)):

```ron
ComponentRegistry(
    schema_version: "1.0.0",
    components: {
        "custom_button": ( ... ),
        "radio_option": ( ... ),
    },
)
```

- The id is the map key — short, un-namespaced; `component:<id>` is the
  SurrealDB record id derived on ingest. Uniqueness is structural: one key
  per map; an id duplicated across files is a load error.
- The version is **per file** (the `schema_version` field): all components in a
  batch migrate together in the version chain
  ([ir-lifecycle.md](ir-lifecycle.md) §3).
- Files starting with `_` are reserved system files, never scanned as user
  content.
- A component id equal to a primitive name is a load error (it would silently
  shadow the primitive).
- Each component carries its own generic metadata (`title`, `description`, `usage`)
  and official `variations` — a map `id → preset`, validated against
  `props_schema` at load; the design system page inherits them (§7).
- Resolution order: frame-local `components` > project `components/` >
  primitives. Dropping a new file into the directory is enough — no central
  registry file to edit.

## 7. Design system document (first-class, not a board)

Validated example: [../examples/full-project/design_system.ron](../examples/full-project/design_system.ron).

A design system is a document with sections — title/description, palette,
fonts/typography, assets, and components. Each component entry is two columns:
**description** (per-project usage override) and **preview** (live component
where the user can switch theme mode and interact). The generic documentation
(title, description, usage) and the official variations live on the
`Component` itself ([ir-components.md](ir-components.md)) and are
**inherited** by the entry; fields present on the entry override per project.
The preview layout is **per component entry** — there is no single global
layout: button variations in a column with spacing, chips in a grid/row.

| top-level field | type | description |
|---|---|---|
| `schema_version` | semver | |
| `meta` | `( id, title, description )` | document title + description |
| `parent` | `( project: ... )` | |
| `theme` | theme name | the project's single theme; previews offer its modes |
| `palette` | `( theme, groups )` | palette section: swatches rendered from the theme's token groups (e.g. `["color"]`) |
| `typography` | `( theme, groups )` | fonts/typography section from groups `["type", "font"]` |
| `assets` | list of asset ids | logos/icons shown in the DS |
| `components` | list of entries | see below |

Component entry:

| field | required | description |
|---|---|---|
| `ref` | yes | Component name from `components/` or a primitive name |
| `title` | no | display title — defaults to the def's `title` |
| `description` | no | per-project usage override — defaults to the def's generic `description` |
| `preview` | no | preview config (below) |
| `variations` | no | map `id → ( props, title?, description? )` — extra per-project demos on top of the component's official variations |

Preview config:

| field | description |
|---|---|
| `modes` | modes the user can switch between in the preview; default = all modes of the theme |
| `viewport` | `( max_width, max_height )` — maximum preview canvas; the component sizes itself within it (`hug`/`fill`) |
| `frame` | container props wrapping the component in the preview: `( props: { "layout": "column", "gap": "$space.3", "padding": "$space.4", "align": "start" }, style: { "background": "$color.canvas" } )` — this is where column-vs-grid per component is declared |

The preview is **live**: mode switching re-renders with that mode's tokens,
and events dispatch against a preview-local state sandbox (Rhai), so the
component can be tried functioning, not just seen.

```ron
components: [
    (
        ref: "custom_button",   // title/description/variations inherited from the component
        preview: (
            modes: [ "light", "amoled" ],
            viewport: ( max_width: 480, max_height: 320 ),
            frame: (
                props: { "layout": "column", "gap": "$space.3", "padding": "$space.4", "align": "start" },
                style: { "background": "$color.canvas" },
            ),
        ),
    ),
    (
        ref: "chip", title: "Chip",   // per-project override on the entry
        preview: (
            frame: ( props: { "layout": "row", "gap": "$space.2", "padding": "$space.4" }, style: {} ),
        ),
        variations: {
            "on":  ( props: { "label": "On" } ),
            "off": ( props: { "label": "Off" } ),
        },
    ),
]
```
