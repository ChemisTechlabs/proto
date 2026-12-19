# IR workspace: project, board, design system, viewport

Back to [ir.md](ir.md). Frame document (the IR itself): [ir.md](ir.md) §2.
Component registry rules: [ir-components.md](ir-components.md). Frame
states/breakpoints: [ir-lifecycle.md](ir-lifecycle.md).

The hierarchy **project > board > frame** is both a SurrealDB data structure
and a workspace directory layout. `project.json` is the **entry point**: it
carries the centralized `schema_version`, the metadata, the defaults, and the
explicit path lists that locate every other document. Documents may sit at the
same level as `project.json` (flatten layout) or in subdirectories; assets and
Rhai scripts always stay external files.

## 1. Workspace layout and the two forms

```text
proj/
├── project.json            entry point: schema_version (centralized at the root),
│                           meta, defaults, and the boards/frames/themes path lists
├── <name>.board.json       Board documents — explicit "boards" list (order = menu order)
├── <name>.frame.json       Frame documents — "frames" list, or scan-discovered when absent
├── <name>.theme.json       Theme documents — "themes" list, or scan-discovered when absent
├── design_system.json      optional design system document (loaded by fixed name)
├── components/             optional registry directory (components_dir scan, when set)
├── scripts.rhai            Rhai scripts — always external files
├── assets/                 bitmaps/SVG — always external files
└── README.md               structure notes (flatten-export convention)
```

Files may equally sit in subdirectories (`boards/main.json`, `frames/login.json`,
`themes/brand.json`): listed paths resolve anywhere in the tree, and the scan
fallback discovers unlisted frames/themes recursively. Loading rules
(`load_project`, `src/loader.rs`):

- `project.json` is required; a missing listed file is a load error.
- Boards load exclusively from the explicit `boards` list (order = menu order).
- Frames and themes load from their optional `frames`/`themes` lists; when a
  list is absent, a recursive root-tag scan discovers them (dot/underscore-
  prefixed entries, the `assets_root` and `components_dir` subtrees,
  `project.json` and `design_system.json` are skipped; non-IR JSON such as
  mock fixtures is skipped).
- `components_dir` (when set) is scanned for registry files;
  `design_system.json` loads by fixed name when present.

Validated flatten example: [../examples/hello_tabs_proto/](../examples/hello_tabs_proto/)
(see its `README.md`).

| form           | use                                             | content                                                                                                                                                |
| -------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| workspace      | authoring (human/agent)                         | directory above; JSON for every IR document (themes included), raw files for assets and Rhai                                                           |
| bundle         | interchange/export                              | single file (zip or custom binary — open point, [ir-lifecycle.md](ir-lifecycle.md)) with normalized JSON + asset bytes                                 |
| flatten export | granular consumption (AI, per-structure review) | one file per structure — `project.json`, `<name>.board.json`, `<name>.frame.json`, `<name>.theme.json` — plus a `README.md` (recorded export decision) |

SurrealDB always stores the normalized JSON form. Assets are referenced by
path/id and are **never inlined into the IR documents** — JSON has no binary embedding.

Every `.json` document opens with its **root kind tag** — `{"Project": ...}`,
`{"Board": ...}`, `{"Frame": ...}`, `{"DesignSystem": ...}`, `{"Theme": ...}`,
`{"ComponentRegistry": ...}` — optionally preceded by a `$schema` hint at the
file root ([ir.md](ir.md) Formats). The tag lets the loader parse any file without being
told its type first; ids are short and un-namespaced in files, and the
SurrealDB record id is derived on ingest (table per kind).

## 2. Viewport — who owns what

The viewport is the render rectangle — width × height (px or dp) — of the
surface a frame is drawn on. **Only the frame has a real size.** Project and
board never define one:

| level                 | viewport?                             | what it carries                                                                                                                                                                         |
| --------------------- | ------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `project.json`        | **no**                                | metadata + references only; `defaults` = `theme` + `mode` (theme references, not geometry) — §3                                                                                         |
| board                 | **no**                                | infinite absolute canvas (`layout: "absolute"`, no flow); the only geometry is each placement's `position: ( x, y )` — §5                                                               |
| placement             | `viewport?` **override**              | re-render the SAME frame at another size in the same board (desktop + mobile + tablet placements of one frame). It selects, never declares: the frame document keeps its own `viewport` |
| frame                 | `viewport` **required**               | the canonical size of the frame (envelope, [ir.md](ir.md) §2)                                                                                                                           |
| design-system preview | `viewport: ( max_width, max_height )` | a maximum preview canvas for the component, not a frame viewport — §7                                                                                                                   |

| kind     | values                                                                     |
| -------- | -------------------------------------------------------------------------- |
| presets  | `desktop` 1440×900, `laptop` 1280×800, `tablet` 834×1112, `mobile` 390×844 |
| explicit | `( width: 1440, height: 900 )`                                             |

Preset names are a closed, **parse-enforced** enum (`ViewportPreset`,
`src/values.rs`): an unknown preset is a parse error, not a validation
finding. Validation only checks that an explicit size is non-zero.

- Frame envelope: `viewport: ( preset: "desktop" )` or explicit size.
- A board placement may **override** `viewport` (plus `mode` and `state`) to
  show variants of the same frame — e.g. the watch placement in
  [hello.board.json](../examples/hello_tabs_proto/hello.board.json) re-renders
  the same frame at an explicit `viewport: ( width: 396, height: 484 )`, never a
  copy. Calling a frame more than once in a board, each instance at its own
  size, is exactly what the override is for; the axes `viewport` × `mode` ×
  `state` compose freely per placement.
- Breakpoints key off the frame's **effective** viewport width — the
  placement's `viewport?` override when present, otherwise the frame's own
  `viewport` ([ir-lifecycle.md](ir-lifecycle.md)).
- Design-system previews use a **maximum** viewport (`max_width`/`max_height`):
  the component decides its real size (`hug` shrinks, `fill` expands up to the
  limit) — §7.

## 3. project.json

Validated example: [../examples/hello_tabs_proto/project.json](../examples/hello_tabs_proto/project.json).

The optional `$schema` editor/AI validation hint sits at the **file root**,
next to the `Project` tag — not inside it (it is not a `Project` field; see
[ir.md](ir.md) Formats). The table below lists the fields of the `Project`
object itself.

| field            | required | type                                     | description                                                                                                                                              |
| ---------------- | -------- | ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `schema_version` | yes      | semver                                   | IR dialect version — **centralized here**; every other document may omit it (absent = inherits the project's version; present = gated by the same rules) |
| `meta`           | yes      | `( id, name, author, created, updated )` | e.g. `id: "app"`                                                                                                                                         |
| `defaults`       | yes      | `( theme, mode )`                        | theme/mode defaults for frames/placements that don't override. **No viewport**: size lives exclusively on the frame's `viewport` (§2)                    |
| `boards`         | yes      | list of paths                            | explicit list; **order = menu order**; the list is the board set; missing file = load error                                                              |
| `frames`         | no       | list of paths                            | explicit frame list; absent = the loader discovers frames by recursive root-tag scan (§1)                                                                |
| `themes`         | no       | list of paths                            | explicit theme list; absent = the loader discovers themes by recursive root-tag scan (§1)                                                                |
| `components_dir` | no       | path                                     | directory scanned at import for project Components (§6); absent = no project registry                                                                    |
| `design_system`  | no       | path                                     | design system document (§7), loaded by fixed name `design_system.json`                                                                                   |
| `assets_root`    | no       | path                                     | base dir for the asset registry — **planned**: no asset-registry type is implemented yet ([ir-data-events.md](ir-data-events.md) §4); absent = no assets |

Theme documents load from the `themes` list or the scan fallback (§1). File
naming convention: `<name>.theme.json` holds the base mode and
`<name>.<mode>.theme.json` an override mode in flatten exports (§4); classic
subdirectory layouts use `themes/<name>.json` + `themes/<name>.<mode>.json`.

```json
{
  "$schema": "../../schemas/ir.schema.json",
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "hello-tabs",
      "name": "Hello Tabs",
      "author": "gui",
      "created": "2026-12-18",
      "updated": "2026-12-18"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["hello.board.json", "list.board.json"],
    "frames": ["hello.frame.json", "list.frame.json"],
    "themes": ["brand.theme.json"]
  }
}
```

## 4. Themes: one theme, N modes

A project has **one theme** (by default; `defaults.theme` names it); modes
are variations inside it (`light`, `dark`, `amoled`, `catppuccin-latte`,
`rose-pine`, ...). A theme is a first-class document kind —
`{"Theme": {...}}`, externally tagged like every other kind — holding a DTCG
subset of tokens in typed structs (`src/theme.rs`), so the generated schema
covers the token content:

| field            | required | type              | description                                                                             |
| ---------------- | -------- | ----------------- | --------------------------------------------------------------------------------------- |
| `schema_version` | no       | semver            | optional; absent = inherits the project's version (centralized at the project root, §3) |
| `name`           | yes      | string            | theme name (`brand`); shared by the base and every override mode                        |
| `mode`           | yes      | string            | mode name (`light`, `amoled`); the base mode document is the one with no `extends`      |
| `extends`        | no       | theme name        | base theme for an override mode; absent on the base mode document                       |
| `description`    | no       | string            | human-readable description of the theme document                                        |
| `groups`         | no       | map group → group | token content, one level of groups                                                      |

Token content (DTCG subset, **one level of groups**): each group carries an
optional inherited `$type` and a `tokens` map of name → leaf; each leaf
carries an optional `$type` override, a required `$value` (scalar, composite
map/list, or a DTCG alias string `"{group.name}"`), and an optional
`$description`. The DTCG flat group (where `$type` sits next to the token
keys) maps to this typed shape at ingest: the leaves live under `tokens`,
while `$type` / `$value` / `$description` keep their DTCG spellings. Nested
groups, `$extensions`, and `$root` are outside the subset.

**Ingest mapping** (file name → document): `themes/brand.json` → the base
mode document of theme `brand` (`extends` absent; its `mode` — `light`
here — is the mode frames reference by default); `themes/brand.<mode>.json`
→ the override document `(name: "brand", mode: <mode>, extends: "brand")`.
Flatten exports use `<name>.theme.json` / `<name>.<mode>.theme.json` with the
same mapping (§3).
Workspace validation indexes the loaded theme documents by `(name, mode)`
and rejects duplicates and missing bases (`ThemeSet::new`, `src/theme.rs`).

**Resolution**: a frame picks `theme: ( name: "brand", mode: "light" )`; a
placement may override `mode`. `ThemeRef { name, mode }` selects exactly one
document — an unknown name or mode is an Error-severity validation finding
when themes are loaded, never a silent fallback. Token resolution then cascades **per token**: the mode document
wins; a token it does not carry falls back through `extends` to the base
document, so mode files contain only the tokens that differ. Alias strings
(`"{group.name}"` in `$value`) resolve through the same cascade with cycle
detection. The shared implementation is `ThemeSet::resolve_token` in
`src/theme.rs` (pipeline step 6) — canvas, exporters, and the validator all
call it; see [ir-styles.md](ir-styles.md) §2–§3. Examples:
[../examples/hello_tabs_proto/brand.theme.json](../examples/hello_tabs_proto/brand.theme.json)
and [../examples/component_catalog_proto/catalog.theme.json](../examples/component_catalog_proto/catalog.theme.json).

**Enforced at validation** (`check_theme`, `src/validate.rs`): group and token
names are non-empty `[A-Za-z0-9_-]` segments; `$type` values (group-level and
leaf-level) stay within the documented DTCG set — `color`, `dimension`,
`fontFamily`, `fontWeight`, `number`, `duration`, `cubicBezier`,
`strokeStyle`, `border`, `shadow`, `gradient`, `typography`, `transition`;
alias-shaped `$value` strings must be exactly `{group.name}` — two segments,
no more; `extends` must be non-empty when present. Target resolution of
`extends` and of token refs happens at workspace level (`ThemeSet::new` /
`ThemeSet::resolve_token`), not in this per-document pass.

## 5. Board document and placements

Validated example: [../examples/hello_tabs_proto/hello.board.json](../examples/hello_tabs_proto/hello.board.json)
(full board document).

| field            | required                  | type                 | description                                                                             |
| ---------------- | ------------------------- | -------------------- | --------------------------------------------------------------------------------------- |
| `schema_version` | no                        | semver               | optional; absent = inherits the project's version (centralized at the project root, §3) |
| `meta`           | yes                       | `( id, title? )`     | e.g. `"main"`                                                                           |
| `parent`         | yes                       | `( project: "app" )` |                                                                                         |
| `layout`         | no (default `"absolute"`) | `"absolute"`         | board canvas; frames positioned freely; only value supported in v1                      |
| `background`     | no                        | token ref            | canvas background, e.g. `"$color.canvas"`                                               |
| `grid`           | no                        | `( size, visible )`  | snap grid                                                                               |
| `frames`         | yes                       | list of placements   | references, never copies                                                                |

Placement entry:

| field      | required | description                                                       |
| ---------- | -------- | ----------------------------------------------------------------- |
| `id`       | yes      | e.g. `"login-amoled-mobile"`                                      |
| `frame`    | yes      | path/id of the frame document                                     |
| `position` | yes      | `( x, y )` on the absolute canvas                                 |
| `viewport` | no       | override of the frame's viewport (preset or explicit size)        |
| `mode`     | no       | override of the frame's theme mode                                |
| `state`    | no       | named frame state to preview ([ir-lifecycle.md](ir-lifecycle.md)) |

Placements are the **only** frame references in the workspace: frame documents
store no `parent` back-reference ([ir.md](ir.md) §2) — a frame can be placed in
several boards, and the frame → board lookup is a query over placements.

```json
"frames": [
    { "id": "login-desktop", "frame": "frames/login.json",
      "position": { "x": 0, "y": 0 } },
    { "id": "login-amoled-mobile", "frame": "frames/login.json",
      "position": { "x": 1500, "y": 0 }, "viewport": { "preset": "mobile" }, "mode": "amoled" },
    { "id": "login-email-invalid", "frame": "frames/login.json",
      "position": { "x": 0, "y": 950 }, "state": "email-invalid" }
]
```

## 6. Project component registry: directory scan

At import/load the project scans `components_dir`: **every `*.json` file** is
a registry document — a versioned map `id → Component`
([ir-components.md](ir-components.md)):

```json
{ "ComponentRegistry": {
    "schema_version": "1.0.0",
    "components": {
        "custom_button": { ... },
        "radio_option": { ... }
    }
} }
```

- The id is the map key — short, un-namespaced; `component:<id>` is the
  SurrealDB record id derived on ingest. Uniqueness is structural: one key
  per map; an id duplicated across files is a load error.
- The IR dialect version is **centralized at the project root** (§3); a registry
  may still carry its own `schema_version`, gated when present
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

### Directory load semantics

`load_project` (`src/loader.rs`) scans a project directory into a `Workspace`:
`project.json` is **required** (missing = load error); boards load from the
explicit `boards` list; frames and themes load from their optional lists or
the recursive root-tag scan fallback (§1); `components_dir` (when set) is
scanned for registry files; `design_system.json` is optional. A listed file's
root kind tag **must match the kind the reference expects** (a `Frame`
document listed in `boards` is a load error); scan-discovered documents are
bucketed by their root tag, so location never implies kind. Workspace keys are
the relative file paths with `/` separators (`boards/main.json`,
`hello.frame.json`) — the path form the cross-document references use — and
discovery is sorted, so the workspace order is deterministic. Non-JSON files
are ignored; in scan mode, JSON files without an IR root kind tag (mock
fixtures, foreign documents, malformed JSON) are skipped.

### Workspace validation

`validate_workspace` (`src/validate.rs`) validates every loaded document in one
shared context (project components from the registries, themes when loaded),
then runs six cross-document checks:

1. `project.boards` paths exist among the loaded boards;
2. every board placement's `frame` ref resolves to a loaded frame;
3. `parent.project` (boards and the design system) matches the project id;
4. `placement.state` names exist in the referenced frame's `states`;
5. `placement.mode` overrides exist as loaded `(name, mode)` theme documents;
6. design-system `TokenSection.theme` refs (palette, typography) resolve to a
   loaded theme.

Checks 5 and 6 are skipped when no themes are loaded (themes-`None` mode:
token refs stay shape-checked only, like `ValidationContext::themes: None`).
Unresolved structural refs are Error-severity; design-system component refs
stay Warning (§7). Exact-duplicate findings — reported by both the namespace
scan and the document pass — are collapsed.

### CLI

- `proto validate <project-dir>` — load the directory and print every finding
  as `severity path: [Kind] message`; exit 0 when no Error-severity finding
  exists, 1 when validation errors exist, 2 on load errors.
- `proto schema --check` — compare the committed `schemas/ir.schema.json`
  against the generated one (semantic JSON comparison); the CI drift gate.
- `proto schema [path]` — print the combined schema, or write it to `path`.
- `proto <document.json>` — parse and describe one document.

## 7. Design system document (first-class, not a board)

No example workspace carries a design system document yet; the snippets below show the shape.

A design system is a document with sections — title/description, palette,
fonts/typography, assets, and components. Each component entry is two columns:
**description** (per-project usage override) and **preview** (live component
where the user can switch theme mode and interact). The generic documentation
(title, description, usage) and the official variations live on the
`Component` itself ([ir-components.md](ir-components.md)) and are
**inherited** by the entry; fields present on the entry override per project.
The preview layout is **per component entry** — there is no single global
layout: button variations in a column with spacing, chips in a grid/row.

| top-level field  | type                         | description                                                                                                                  |
| ---------------- | ---------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `schema_version` | semver                       |                                                                                                                              |
| `meta`           | `( id, title, description )` | document title + description                                                                                                 |
| `parent`         | `( project: ... )`           |                                                                                                                              |
| `theme`          | theme name                   | the project's single theme; previews offer its modes                                                                         |
| `palette`        | `( theme, groups )`          | palette section: swatches rendered from the theme's token groups (e.g. `["color"]`)                                          |
| `typography`     | `( theme, groups )`          | fonts/typography section from groups `["type", "font"]`                                                                      |
| `assets`         | list of asset ids            | logos/icons shown in the DS — **planned**: no asset registry implemented yet (§3, [ir-data-events.md](ir-data-events.md) §4) |
| `components`     | list of entries              | see below                                                                                                                    |

Component entry:

| field         | required | description                                                                                                                                                                                    |
| ------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ref`         | yes      | Component name from `components/` or a primitive name. An unresolved ref is a **Warning**-severity finding at validate time (approved decision), not a load error — it surfaces at render time |
| `title`       | no       | display title — defaults to the def's `title`                                                                                                                                                  |
| `description` | no       | per-project usage override — defaults to the def's generic `description`                                                                                                                       |
| `preview`     | no       | preview config (below)                                                                                                                                                                         |
| `variations`  | no       | map `id → ( props, title?, description? )` — extra per-project demos on top of the component's official variations                                                                             |

Preview config:

| field      | description                                                                                                                                                                                                                                               |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `modes`    | modes the user can switch between in the preview; default = all modes of the theme                                                                                                                                                                        |
| `viewport` | `( max_width, max_height )` — maximum preview canvas; the component sizes itself within it (`hug`/`fill`)                                                                                                                                                 |
| `frame`    | container props wrapping the component in the preview: `( props: { "layout": "column", "gap": "$space.3", "padding": "$space.4", "align": "start" }, style: { "background": "$color.canvas" } )` — this is where column-vs-grid per component is declared |

The preview is **live**: mode switching re-renders with that mode's tokens
(resolved through the §4 cascade),
and events dispatch against a preview-local state sandbox (Rhai), so the
component can be tried functioning, not just seen.

```json
"components": [
    {
        "ref": "custom_button",
        "preview": {
            "modes": [ "light", "amoled" ],
            "viewport": { "max_width": 480, "max_height": 320 },
            "frame": {
                "props": { "container": { "layout": "column", "gap": "$space.3", "padding": "$space.4", "align": "start" } },
                "style": { "background": "$color.canvas" }
            }
        }
    },
    {
        "ref": "chip", "title": "Chip",
        "description": "Compact label. Prefer a row/grid of chips for filters.",
        "preview": {
            "frame": { "props": { "container": { "layout": "row", "gap": "$space.2", "padding": "$space.4" } } }
        },
        "variations": {
            "off": { "props": { "label": "Off" } },
            "on":  { "props": { "label": "On" } }
        }
    }
]
```

The `chip` entry is the living example of the ref contract: no registry
declares `chip`, so validation reports a warning
("design-system entry ref `chip` does not resolve to a registered component or
primitive") and exits 0 — the entry stays in the document and surfaces at
render time.

## 8. Storage and collaboration (recorded decisions)

Recorded decisions for the SurrealDB backend (task #3). The IR layer
implements none of this yet; they are recorded now so the canvas, the loader
and the exporters do not encode opposite assumptions.

- **One table per document kind**: `components`, `frames`, `boards`,
  `projects`, `design systems`, `themes`. Files and the wire keep the
  externally-tagged root wrapper (`{"Frame": {...}}`); the database stores the
  inner content with the kind encoded by the table/record id.
- **Ingest maps file paths to record ids**: `frames/login.json` →
  `frame:login`, `components/custom_button.json` → `component:custom_button`.
- **Components are unique application-wide**, stored in the `components`
  table and referenced Svelte-style — by other components and by nodes in
  frames — passing parameters, never copied. In frames, nodes reference
  already-declared components; changes to shared default style/props are made
  directly at `component:<id>` and propagate to referencing nodes.
- **v1 stores whole documents as records**, with node-level diffs computed
  client-side.
- **Node ids are unique per body, with instance encapsulation**: a frame's
  root tree (including the inline children of component instances) is one
  body; each component definition (frame-local or registry) is its own body; a
  component instance's internal ids are encapsulated — not targetable from
  outside the definition body. Id-keyed references (state-layer patch keys,
  frame-state/breakpoint override keys, anchors) must reference ids in the
  same body.
