# IR workspace: project, board, design system, viewport

Back to [ir.md](ir.md). Frame document (the IR itself): [ir.md](ir.md) §2.
Component registry rules: [ir-components.md](ir-components.md). Frame
states/breakpoints: [ir-lifecycle.md](ir-lifecycle.md).

The hierarchy **project > board > frame** is both a SurrealDB data structure and
a workspace directory layout. `project.json` is the **entry point**: it carries
the centralized `schema_version`, the metadata, the defaults, and the explicit
path lists that locate every other document. Documents may sit at the same level
as `project.json` (flatten layout) or in subdirectories; assets and Rhai scripts
always stay external files.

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

Files may equally sit in subdirectories (`boards/main.json`,
`frames/login.json`, `themes/brand.json`): listed paths resolve anywhere in the
tree, and the scan fallback discovers unlisted frames/themes recursively.
Loading rules (`load_project`, `src/loader.rs`):

- `project.json` is required; a missing listed file is a load error.
- Boards load exclusively from the explicit `boards` list (order = menu order).
- Frames and themes load from their optional `frames`/`themes` lists; when a
  list is absent, a recursive root-tag scan discovers them (dot/underscore-
  prefixed entries, the `assets_root` and `components_dir` subtrees,
  `project.json` and `design_system.json` are skipped; non-IR JSON such as mock
  fixtures is skipped).
- `components_dir` (when set) is scanned for registry files;
  `design_system.json` loads by fixed name when present.

Validated flatten example:
[../examples/hello_tabs_proto/](../examples/hello_tabs_proto/) (see its
`README.md`).

| form           | use                                             | content                                                                                                                                                |
| -------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| workspace      | authoring (human/agent)                         | directory above; JSON for every IR document (themes included), raw files for assets and Rhai                                                           |
| bundle         | interchange/export                              | single file (zip or custom binary — open point, [ir-lifecycle.md](ir-lifecycle.md)) with normalized JSON + asset bytes                                 |
| flatten export | granular consumption (AI, per-structure review) | one file per structure — `project.json`, `<name>.board.json`, `<name>.frame.json`, `<name>.theme.json` — plus a `README.md` (recorded export decision) |

SurrealDB always stores the normalized JSON form. Assets are referenced by
path/id and are **never inlined into the IR documents** — JSON has no binary
embedding.

Every `.json` document opens with its **root kind tag** — `{"Project": ...}`,
`{"Board": ...}`, `{"Frame": ...}`, `{"DesignSystem": ...}`, `{"Theme": ...}`,
`{"ComponentRegistry": ...}` — optionally preceded by a `$schema` hint at the
file root ([ir.md](ir.md) Formats). The tag lets the loader parse any file
without being told its type first; ids are short and un-namespaced in files, and
the SurrealDB record id is generated on ingest, with the short id stored in a
`name` field (table per kind, §8).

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
`src/values.rs`): an unknown preset is a parse error, not a validation finding.
Validation only checks that an explicit size is non-zero.

- Frame envelope: `viewport: ( preset: "desktop" )` or explicit size.
- A board placement may **override** `viewport` (plus `mode` and `state`) to
  show variants of the same frame — e.g. the watch placement in
  [hello.board.json](../examples/hello_tabs_proto/hello.board.json) re-renders
  the same frame at an explicit `viewport: ( width: 396, height: 484 )`, never a
  copy. Calling a frame more than once in a board, each instance at its own
  size, is exactly what the override is for; the axes `viewport` × `mode` ×
  `state` compose freely per placement.
- Breakpoints key off the frame's **effective** viewport width — the placement's
  `viewport?` override when present, otherwise the frame's own `viewport`
  ([ir-lifecycle.md](ir-lifecycle.md)).
- Design-system previews use a **maximum** viewport (`max_width`/`max_height`):
  the component decides its real size (`hug` shrinks, `fill` expands up to the
  limit) — §7.

## 3. project.json

Validated example:
[../examples/hello_tabs_proto/project.json](../examples/hello_tabs_proto/project.json).

The optional `$schema` editor/AI validation hint sits at the **file root**, next
to the `Project` tag — not inside it (it is not a `Project` field; see
[ir.md](ir.md) Formats). The table below lists the fields of the `Project`
object itself.

| field            | required | type                                     | description                                                                                                                                                                                                                                                        |
| ---------------- | -------- | ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `schema_version` | yes      | semver                                   | IR dialect version — **centralized here**; every other document may omit it (absent = inherits the project's version; present = gated by the same rules)                                                                                                           |
| `meta`           | yes      | `( id, name, author, created, updated )` | e.g. `id: "app"`                                                                                                                                                                                                                                                   |
| `defaults`       | yes      | `( theme, mode )`                        | theme/mode defaults for frames/placements that don't override. **No viewport**: size lives exclusively on the frame's `viewport` (§2)                                                                                                                              |
| `boards`         | yes      | list of paths                            | explicit list; **order = menu order**; the list is the board set; missing file = load error                                                                                                                                                                        |
| `frames`         | no       | list of paths                            | explicit frame list; absent = the loader discovers frames by recursive root-tag scan (§1)                                                                                                                                                                          |
| `themes`         | no       | list of paths                            | explicit theme list; absent = the loader discovers themes by recursive root-tag scan (§1)                                                                                                                                                                          |
| `components_dir` | no       | path                                     | directory scanned at import for project Components (§6); absent = no project registry                                                                                                                                                                              |
| `design_system`  | no       | path                                     | design system document (§7), loaded by fixed name `design_system.json`                                                                                                                                                                                             |
| `assets_root`    | no       | path                                     | base dir for project assets. The canvas resolves `image.src` against it directly (issue #36, PNG/JPEG — [ir-primitives.md](ir-primitives.md) `image`); the asset-registry type remains **planned** ([ir-data-events.md](ir-data-events.md) §4); absent = no assets |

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

### Empty-project creation (decided)

The canvas **New Project** dialog and the MCP `create_project` tool both call
`Store::create_project` (`src/storage/crud.rs`); neither surface implements its
own creation writes. The display title is trimmed and its short id is derived by
lowercasing ASCII letters/digits and replacing every other character run with
one `-`. A title with no ASCII letters or digits is rejected, and creation
rejects an existing derived short id rather than overwriting the project.

The new EMPTY workspace contains only:

- the project root: the current `schema_version`, `meta.id` = derived short id,
  `meta.name` = title, empty `meta.author` (no user system yet), current UTC
  `created`/`updated` dates (`yyyy-mm-dd`), placeholder `defaults`
  (`theme: "default"`, `mode: "light"`; no theme documents exist yet), and
  `boards: ["main.board.json"]`; frame/theme/component/design-system/asset
  references are absent;
- one empty board: `meta.id: "main"`, `meta.title: "Main"`, `parent.project` =
  the project short id, and no placements.

`Store::create_project` writes this workspace through the same transactional
ingest orchestration as every other workspace, including the dual project↔board
links and revision snapshots. Its flatten export therefore loads through
`load_project` and passes `validate_workspace` without changes to the IR structs
or schema.

## 4. Themes: one theme, N modes

A project has **one theme** (by default; `defaults.theme` names it); modes are
variations inside it (`light`, `dark`, `amoled`, `catppuccin-latte`,
`rose-pine`, ...). A theme is a first-class document kind — `{"Theme": {...}}`,
externally tagged like every other kind — holding a DTCG subset of tokens in
typed structs (`src/theme.rs`), so the generated schema covers the token
content:

| field            | required | type              | description                                                                             |
| ---------------- | -------- | ----------------- | --------------------------------------------------------------------------------------- |
| `schema_version` | no       | semver            | optional; absent = inherits the project's version (centralized at the project root, §3) |
| `name`           | yes      | string            | theme name (`brand`); shared by the base and every override mode                        |
| `mode`           | yes      | string            | mode name (`light`, `amoled`); the base mode document is the one with no `extends`      |
| `extends`        | no       | theme name        | base theme for an override mode; absent on the base mode document                       |
| `description`    | no       | string            | human-readable description of the theme document                                        |
| `groups`         | no       | map group → group | token content, one level of groups                                                      |

Token content (DTCG subset, **one level of groups**): each group carries an
optional inherited `$type` and a `tokens` map of name → leaf; each leaf carries
an optional `$type` override, a required `$value` (scalar, composite map/list,
or a DTCG alias string `"{group.name}"`), and an optional `$description`. The
DTCG flat group (where `$type` sits next to the token keys) maps to this typed
shape at ingest: the leaves live under `tokens`, while `$type` / `$value` /
`$description` keep their DTCG spellings. Nested groups, `$extensions`, and
`$root` are outside the subset.

**Ingest mapping** (file name → document): `themes/brand.json` → the base mode
document of theme `brand` (`extends` absent; its `mode` — `light` here — is the
mode frames reference by default); `themes/brand.<mode>.json` → the override
document `(name: "brand", mode: <mode>, extends: "brand")`. Flatten exports use
`<name>.theme.json` / `<name>.<mode>.theme.json` with the same mapping (§3).
Workspace validation indexes the loaded theme documents by `(name, mode)` and
rejects duplicates and missing bases (`ThemeSet::new`, `src/theme.rs`).

**Resolution**: a frame picks `theme: ( name: "brand", mode: "light" )`; a
placement may override `mode`. `ThemeRef { name, mode }` selects exactly one
document — an unknown name or mode is an Error-severity validation finding when
themes are loaded, never a silent fallback. Token resolution then cascades **per
token**: the mode document wins; a token it does not carry falls back through
`extends` to the base document, so mode files contain only the tokens that
differ. Alias strings (`"{group.name}"` in `$value`) resolve through the same
cascade with cycle detection. The shared implementation is
`ThemeSet::resolve_token` in `src/theme.rs` (pipeline step 6) — canvas,
exporters, and the validator all call it; see [ir-styles.md](ir-styles.md)
§2–§3. Examples:
[../examples/hello_tabs_proto/brand.theme.json](../examples/hello_tabs_proto/brand.theme.json),
the base
[../examples/component_catalog_proto/catalog.theme.json](../examples/component_catalog_proto/catalog.theme.json)
and its override-mode document
[../examples/component_catalog_proto/catalog.dark.theme.json](../examples/component_catalog_proto/catalog.dark.theme.json)
(`extends: "brand"`; the board's second placement selects it through a `mode`
override, §5 — the frame is never copied).

**Enforced at validation** (`check_theme`, `src/validate.rs`): group and token
names are non-empty `[A-Za-z0-9_-]` segments; `$type` values (group-level and
leaf-level) stay within the documented DTCG set — `color`, `dimension`,
`fontFamily`, `fontWeight`, `number`, `duration`, `cubicBezier`, `strokeStyle`,
`border`, `shadow`, `gradient`, `typography`, `transition`; alias-shaped
`$value` strings must be exactly `{group.name}` — two segments, no more;
`extends` must be non-empty when present. Target resolution of `extends` and of
token refs happens at workspace level (`ThemeSet::new` /
`ThemeSet::resolve_token`), not in this per-document pass.

## 5. Board document and placements

Validated example:
[../examples/hello_tabs_proto/hello.board.json](../examples/hello_tabs_proto/hello.board.json)
(full board document).

| field            | required                  | type                 | description                                                                             |
| ---------------- | ------------------------- | -------------------- | --------------------------------------------------------------------------------------- |
| `schema_version` | no                        | semver               | optional; absent = inherits the project's version (centralized at the project root, §3) |
| `meta`           | yes                       | `( id, title? )`     | e.g. `"main"`                                                                           |
| `parent`         | yes                       | `( project: "app" )` |                                                                                         |
| `layout`         | no (default `"absolute"`) | `"absolute"`         | board canvas; frames positioned freely; only value supported in v1                      |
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

At import/load the project scans `components_dir`: **every `*.json` file** is a
registry document — a versioned map `id → Component`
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

- The id is the map key — short, un-namespaced; on ingest it becomes the `name`
  field of a `component` record with a generated record id (§8). Uniqueness is
  structural: one key per map; an id duplicated across files is a load error.
- The IR dialect version is **centralized at the project root** (§3); a registry
  may still carry its own `schema_version`, gated when present
  ([ir-lifecycle.md](ir-lifecycle.md) §3).
- Files starting with `_` are reserved system files, never scanned as user
  content.
- A component id equal to a primitive name is a load error (it would silently
  shadow the primitive).
- Each component carries its own generic metadata (`title`, `description`,
  `usage`), its `listed` visibility flag (default true, opt-out; visibility only
  — resolution unaffected), and official `variations` — a map `id → preset`,
  validated against `props_schema` at load; the design system page inherits them
  (§7).
- Resolution order: frame-local `components` > project `components/` >
  primitives. Dropping a new file into the directory is enough — no central
  registry file to edit.

**Export convention (decided).** Ingest splits each registry file into one
`component` record per map entry; export rebuilds ONE registry document per
project — a single `ComponentRegistry` map of all the project's component
records, keyed by `name`. The original multi-file grouping is not preserved (§8
export mapping). The rebuilt registry is written to the fixed conventional
location `components/registry.json`, with the exported `project.json` carrying
`"components_dir": "components"` so the loader's directory scan discovers it.

### Directory load semantics

`load_project` (`src/loader.rs`) scans a project directory into a `Workspace`:
`project.json` is **required** (missing = load error); boards load from the
explicit `boards` list; frames and themes load from their optional lists or the
recursive root-tag scan fallback (§1); `components_dir` (when set) is scanned
for registry files; `design_system.json` is optional. A listed file's root kind
tag **must match the kind the reference expects** (a `Frame` document listed in
`boards` is a load error); scan-discovered documents are bucketed by their root
tag, so location never implies kind. Workspace keys are the relative file paths
with `/` separators (`boards/main.json`, `hello.frame.json`) — the path form the
cross-document references use — and discovery is sorted, so the workspace order
is deterministic. Non-JSON files are ignored; in scan mode, JSON files without
an IR root kind tag (mock fixtures, foreign documents, malformed JSON) are
skipped.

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

Checks 5 and 6 are skipped when no themes are loaded (themes-`None` mode: token
refs stay shape-checked only, like `ValidationContext::themes: None`).
Unresolved structural refs are Error-severity; design-system component refs stay
Warning (§7). Exact-duplicate findings — reported by both the namespace scan and
the document pass — are collapsed.

### CLI

- `proto validate <project-dir>` — load the directory and print every finding as
  `severity path: [Kind] message`; exit 0 when no Error-severity finding exists,
  1 when validation errors exist, 2 on load errors.
- `proto schema --check` — compare the committed `schemas/ir.schema.json`
  against the generated one (semantic JSON comparison); the CI drift gate.
- `proto schema [path]` — print the combined schema, or write it to `path`.
- `proto <document.json>` — parse and describe one document.

## 7. Design system document (first-class, not a board)

No example workspace carries a design system document yet; the snippets below
show the shape.

A design system is a document with sections — title/description, palette,
fonts/typography, assets, and components. Each component entry is two columns:
**description** (per-project usage override) and **preview** (live component
where the user can switch theme mode and interact). The generic documentation
(title, description, usage), the `listed` visibility flag, and the official
variations live on the `Component` itself ([ir-components.md](ir-components.md))
and are **inherited** by the entry; fields present on the entry override per
project. The preview layout is **per component entry** — there is no single
global layout: button variations in a column with spacing, chips in a grid/row.

| top-level field  | type                           | description                                                                                                                  |
| ---------------- | ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------- |
| `schema_version` | semver                         |                                                                                                                              |
| `meta`           | `( id, title?, description? )` | document title + description                                                                                                 |
| `parent`         | `( project: ... )`             |                                                                                                                              |
| `theme`          | theme name                     | the project's single theme; previews offer its modes                                                                         |
| `palette`        | `( theme, groups )`            | palette section: swatches rendered from the theme's token groups (e.g. `["color"]`)                                          |
| `typography`     | `( theme, groups )`            | fonts/typography section from groups `["type", "font"]`                                                                      |
| `assets`         | list of asset ids              | logos/icons shown in the DS — **planned**: no asset registry implemented yet (§3, [ir-data-events.md](ir-data-events.md) §4) |
| `components`     | list of entries                | see below                                                                                                                    |

Component entry:

| field         | required | description                                                                                                                                                                                    |
| ------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ref`         | yes      | Component name from `components/` or a primitive name. An unresolved ref is a **Warning**-severity finding at validate time (approved decision), not a load error — it surfaces at render time |
| `title`       | no       | display title — defaults to the def's `title`                                                                                                                                                  |
| `description` | no       | per-project usage override — defaults to the def's generic `description`                                                                                                                       |
| `listed`      | no       | per-project visibility override for this entry's listing — defaults to the component's `listed` (visibility only; resolution unaffected)                                                       |
| `preview`     | no       | preview config (below)                                                                                                                                                                         |
| `variations`  | no       | map `id → ( props?, title?, description? )` — extra per-project demos on top of the component's official variations                                                                            |

Preview config:

| field      | description                                                                                                                                                                                                                                               |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `modes`    | modes the user can switch between in the preview; default = all modes of the theme                                                                                                                                                                        |
| `viewport` | `( max_width, max_height )` — maximum preview canvas; the component sizes itself within it (`hug`/`fill`)                                                                                                                                                 |
| `frame`    | container props wrapping the component in the preview: `( props: { "layout": "column", "gap": "$space.3", "padding": "$space.4", "align": "start" }, style: { "background": "$color.canvas" } )` — this is where column-vs-grid per component is declared |

The preview is **live**: mode switching re-renders with that mode's tokens
(resolved through the §4 cascade), and events dispatch against a preview-local
state sandbox (Rhai), so the component can be tried functioning, not just seen.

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

The `chip` entry is the living example of the ref contract: no registry declares
`chip`, so validation reports a warning ("design-system entry ref `chip` does
not resolve to a registered component or primitive") and exits 0 — the entry
stays in the document and surfaces at render time.

## 8. Storage and collaboration (recorded decisions)

Recorded decisions for the SurrealDB backend (task #3), closed in the
single-user embedded planning pass. The IR layer implements none of this yet;
the decisions are recorded so the canvas, the loader and the exporters do not
encode opposite assumptions. The SurrealKit schema files that mirror them live
in `database/schema/*.surql`, with `surrealkit.toml` at the repo root.

**Topology (single-user, embedded).** One SurrealKV engine embedded in the app
process (Rust `surrealdb` crate, `kv-surrealkv` feature), one engine directory
in the app data directory, and one namespace + one database for all projects
(fixed labels `chemis`/`proto`, created at bootstrap). Multi-project tabs share
the engine; projects are logical partitions inside the single database, never
separate databases. The schema is applied at app startup through SurrealKit as a
Rust library (`embed_schema!`); the embedded engine takes an exclusive lock, so
the SurrealKit CLI operates on the store only while the app is closed.

**Startup sequence.** At app start: apply the DDL via SurrealKit
`embed_schema!`, read `meta:ddl_version`, run pending numbered Rust data
migrations in order, and record each as `meta:migration_<name>` (`val` =
migration name, `applied_at` DEFAULT `time::now()`). The Rust migration runner
is future work; `embed_schema!` is not yet wired (no `surrealdb`/`surrealkit`
dependency in `Cargo.toml`). Open: where `DEFINE NAMESPACE`/`DEFINE DATABASE`
live, the `ddl_version` source of truth, and the interaction of data migrations
with the IR-dialect chain ([ir-lifecycle.md](ir-lifecycle.md) §3) and the
rollback contract below.

**Tables.** One table per document kind, singular: `project`, `board`, `frame`,
`theme`, `component`, `design_system`, plus the `asset` registry table, the
`meta` store-state table, the `places` relation table (board → frame edges),
`revision` for history, and `user` (placeholder for future remote
collaboration). Tables are SCHEMALESS with a typed envelope: `DEFINE FIELD`
types only the fields the database queries, indexes or integrity-checks; the
document body (`root`, `groups`, `classes`, `state`, ...) stays a flexible
object validated by the Rust parser/validator at ingest. `docs/` and
`schemas/ir.schema.json` remain the single schema authority — the SurrealDB
schema is a storage mapping, not a second IR spec. Files and the wire keep the
externally-tagged root wrapper (`{"Frame": {...}}`); the database stores the
inner content with the kind encoded by the table name. Every document table, the
`asset` table, and the `places` relation table carry `CHANGEFEED 30d` (a
retention-bounded change stream for future live queries/diffs; the duration is a
starting default, see open points). `meta`, `revision`, and `user` carry none —
store state and history, not live document content.

**Record ids are generated; the short id is a field.** The record id is
generated by SurrealDB (`rand()`). The IR short id moves to a `name` field — the
user-visible identifier — and its uniqueness is enforced by unique indexes, not
by the primary key, so equal short ids in different projects do not collide:

| table           | `name` carries       | unique index                                     |
| --------------- | -------------------- | ------------------------------------------------ |
| `project`       | `meta.id`            | `UNIQUE(name)` (application-wide)                |
| `board`         | `meta.id`            | `UNIQUE(parent, name)`                           |
| `frame`         | `id`                 | `UNIQUE(project, name)`                          |
| `theme`         | `name` (+ `mode`)    | `UNIQUE(project, name, mode)`                    |
| `component`     | registry map key     | `UNIQUE(name)` (application-wide)                |
| `design_system` | `meta.id`            | `UNIQUE(parent, name)`                           |
| `asset`         | registry id          | `UNIQUE(project, name)`; `UNIQUE(project, hash)` |
| `meta`          | record id is the key | none (key = record id)                           |

`meta` is an explicit exception to the generated-id scheme: its record id IS the
key (`meta:ddl_version`, `meta:migration_<name>`).

Because `rand()` ids carry no chronological ordering, listings by date use the
`created`/`updated` fields (`project.created`/`project.updated`,
`revision.created`, and the storage timestamps on the document tables — see
Ingest and export mapping) plus indexes, not the key space.

**Ingest and export mapping.** Ingest resolves each file path / short id through
the unique indexes to the generated record id and stores references as record
links; export maps links back to short names via the `name` fields and rebuilds
the file form. This supersedes the earlier path-derived record ids
(`frames/login.json` → `frame:login`): files and the wire are unchanged (short
ids, root tags), only the storage mapping changed. Field-level mapping: the
short id moves to `name` (from `frame.id`, `board.meta.id`, `project.meta.id`,
`theme.name`, the component registry map key, `design_system.meta.id`);
`board.meta.title` and `design_system.meta.title`/`description` flatten to
`title`/`description`; `project.meta` flattens to top-level fields (`title` =
meta.name, `author`, `created`, `updated`) and export re-nests them into `meta`.
Storage `created`/`updated` on `board`, `frame`, `theme`, `component` and
`design_system` (and `created` on `asset`) are storage metadata only —
listing/sorting, never exported; the IR file forms carry no date fields outside
`project.meta`, whose `created`/`updated` stay IR strings round-tripped
verbatim. `updated` is written by the application on every save.

**Ownership.** Every document record carries a top-level ownership field
pointing at its project: `parent` on `board` and `design_system` (mirroring the
IR `parent: (project: ...)`), `project` on `frame`, `theme` and `component`
(storage metadata — the IR deliberately carries no back-reference on frames).
Ownership fields are trackable record links:
`TYPE record<project> ASSERT record::exists($value) REFERENCE ON DELETE CASCADE`.
Reverse lookups read the incoming side (`<~frame`, or a `COMPUTED <~frame` field
on `project`), so no scan is needed; deleting a project cascades to its
documents. `component` pulls its project directly from its own field even when
instantiated in frames. The `asset` registry table follows the same envelope
(`project` link, `ASSERT record::exists`, `ON DELETE CASCADE`). Outside
ownership, relation tables are used where order is not semantic and the edge
carries data (see References); deep recursive traversals stay reserved for
future node-level records.

**References.** References the IR types by field become record links on ingest:
`project.boards` → ordered `array<record<board>>` (order = menu order, semantic
data — kept as an array); `frame.theme` → `record<theme>` hardened with
`ASSERT record::exists($value) REFERENCE ON DELETE REJECT` — the link must exist
on write, and a referenced theme cannot be deleted (REJECT, not CASCADE:
deleting a shared theme must not delete frames; not IGNORE: that allows dangling
links). This supersedes the earlier plain-link decision; `project.boards` stays
a plain array link because order is semantic data and membership is deliberately
dual-encoded with `board.parent` (see normalization). Validated on engine 4.1.2,
including that a project CASCADE delete is not blocked by REJECT. Node `type`
component names, design-system entry `ref` and theme `extends` stay strings —
resolution (local > project > primitives) happens in Rust. **Placements are a
relation table** (`places`, `TYPE RELATION FROM board TO frame ENFORCED`):
placement order is not semantic (absolute canvas; `position` is the data), so
the edge carries the placement data (`name`, `position`, `viewport?`, `mode?`,
`state?`) instead of an embedded array. `ENFORCED` matches the IR rule that an
unresolved placement frame is a load error, and the frame → boards reverse
lookup is a graph traversal (`<-places<-board`), not a scan. This supersedes the
earlier embedded-placements decision.

**Components are unique application-wide**, stored in the `component` table
(`UNIQUE(name)`) and referenced Svelte-style — by other components and by nodes
in frames — passing parameters, never copied. In frames, nodes reference
already-declared components; changes to shared default style/props are made
directly at the component record and propagate to referencing nodes. The
`listed` visibility flag (default true, opt-out) is stored on the `component`
record (`TYPE bool DEFAULT true`); frame-local declarations carry it inside the
embedded `frame.components` map, and design-system entries carry their optional
per-project override inside the flexible `components` array.

**v1 stores whole documents as records**, with node-level diffs computed
client-side; placements are the one relation (edge) because their order is not
semantic.

**History.** Two mechanisms complement each other: the per-table `CHANGEFEED`
(retention-bounded) and a `revision` table holding full snapshots (`doc` link,
`version` int, `snapshot` object, `schema_version`, `created`; unique per
`(doc, version)`; the document kind is not stored — it is encoded in the `doc`
record id and derivable via `record::tb(doc)`). Stored documents keep their
version and originals stay in history, never rewritten in place — including
across IR dialect major migrations, where the changefeed may already have
expired.

**Rollback contract (application layer, not yet implemented).** The `revision`
table is the durable source for rollback; the changefeed is retention-bounded
and not a rollback source. Rollback is an application operation, in one
transaction: (1) read `revision.snapshot` for `(doc, version)`; (2)
`UPDATE <doc> CONTENT <snapshot>` to restore the head document; (3) append a new
`revision` recording the restored state — the rollback itself becomes a new
revision, so history is never rewritten (originals stay in history, never
rewritten in place). Node-level diffs remain client-side (v1). Asset bytes are
explicitly outside this contract: they live as content-addressed files, not in
the changefeed or `revision` snapshots.

**Users (placeholder).** A `user` table exists ahead of remote collaboration:
`name` (handle, `UNIQUE`), `display_name?`, `created`. No authentication yet (no
`DEFINE ACCESS`, no credentials) — the embedded single-user topology runs
locally. `revision.author` is an optional plain `record<user>` link (no cascade:
deleting a user must not delete history). The file-format `project.meta.author`
stays a string; when auth lands it resolves to a user record through the unique
`name` index. Attribution fields on other tables arrive with collaboration.

**Node ids are unique per body, with instance encapsulation** (unchanged): a
frame's root tree (including the inline children of component instances) is one
body; each component definition (frame-local or registry) is its own body; a
component instance's internal ids are encapsulated — not targetable from outside
the definition body. Id-keyed references (state-layer patch keys,
frame-state/breakpoint override keys, anchors) must reference ids in the same
body.

**Entity diagram and normalization review (recorded).** Reviewed against
SurrealDB 4.x relation semantics; mirrors `database/schema/*.surql`.

```text
┌──────────────┐
│   project    │ name UNIQUE · schema_version · title · author · created · updated · defaults
│              │ boards: array<record<board>>  (menu order — order is data)
└──────┬───────┘
       │ parent / project (child→parent · REFERENCE · ASSERT exists · CASCADE)
       ├──────────────┬───────────────┬───────────────┬───────────────────┐
       ▼              ▼               ▼               ▼                   ▼
┌────────────┐ ┌────────────┐ ┌──────────┐ ┌────────────┐ ┌─────────────────┐
│   board    │ │   frame    │ │  theme   │ │ component  │ │ design_system   │
└─────┬──────┘ └─────┬──────┘ └────▲─────┘ └────────────┘ └─────────────────┘
      │              │ theme ────────┘ (ASSERT exists · ON DELETE REJECT:
      │              │  selects one mode document)
      │ places       │
      │ TYPE RELATION│
      │ FROM board   │
      │ TO frame     │
      │ ENFORCED     │
      │ edge data:   │
      │ name,        │
      │ position,    │
      │ viewport?,   │
      │ mode?, state?│
      └─────────────►│

┌────────────┐
│ revision   │ doc ──► any document (plain polymorphic link)
│            │ author ──► user (plain optional link; placeholder, no auth)
│            │ version · snapshot · schema_version? · created
│            │ UNIQUE(doc, version) · kind not stored (record::tb(doc))
└────────────┘

┌────────────┐
│    user    │ name UNIQUE (handle) · display_name? · created
│            │ placeholder for remote collaboration — no authentication yet
└────────────┘

┌────────────┐
│   asset    │ project ──► project (ASSERT exists · CASCADE)
│            │ name · kind (bitmap|svg) · hash (sha256) · mime? · width? · height?
│            │ origin_path? (provenance only) · created
│            │ UNIQUE(project, name) · UNIQUE(project, hash)
│            │ bytes: content-addressed files assets/sha256/<hash>.<ext>
│            │ in the app data dir — NOT in SurrealKV
└────────────┘

┌────────────┐
│   meta     │ record id IS the key: meta:ddl_version · meta:migration_<name>
│            │ val? · applied_at (DEFAULT time::now())
│            │ store DDL version + applied data-migration log
└────────────┘

All five document tables plus `asset` carry storage `created`/`updated`
(`option<datetime>`; `created` DEFAULT `time::now()`) — storage metadata
only, never exported. `project` keeps IR-string `created`/`updated`.
`places` edges carry no timestamps (placement time is not semantic).
```

Normalization decisions from the review:

- **Arrays kept where order is semantic data**: `project.boards` (menu order),
  node `children` inside `root` / component roots (render order),
  `design_system.components` (page order), `frame.breakpoints` (application
  order).
- **Relation table where order is not semantic**: `places` (diagram above).
- **Edge lifecycle (observed on engine 4.1.2)**: deleting a board or frame
  record removes its `places` edges — no application-level edge cleanup is
  required. Re-verify on engine upgrades.
- **Child → parent references** on every document table (`parent`/`project` with
  `REFERENCE` + `ASSERT record::exists` + `ON DELETE CASCADE`); `revision.doc`
  stays a plain polymorphic link so history survives document deletion.
- **Selective links hardened**: `frame.theme` carries `ASSERT record::exists`
  - `ON DELETE REJECT` (supersedes the plain-link decision; REJECT so deleting a
    shared theme never removes frames). `project.boards` stays a plain array
    link — order is semantic data and membership is dual-encoded (below).
    Pre-existing dangling rows are NOT retroactively validated, but any UPDATE
    re-validates the whole record and fails — a repair pass is required if such
    rows exist (open point).
- **Redundant field removed**: `revision.kind` — the table name is encoded in
  the `doc` record id, derivable via `record::tb(doc)`.
- **Deliberate dual encoding, flagged**: `project.boards` (array, menu order)
  and `board.parent` (ownership link) store the same board↔project membership
  twice — order vs integrity. Ingest writes both in one transaction; export
  reads order from the array. If drift ever appears, the alternative is a
  relation table with an `order` edge field.
- **Checked and kept**: `name` fields (record ids are `rand()`; the short id is
  not derivable), per-record `schema_version` (IR allows present values on
  structure documents; absent = inherit), `board.layout` (constant in v1 but IR
  data), `design_system.theme` / `theme.extends` as strings (name-only
  references; the mode is not derivable), `frame.components` embedded (body
  encapsulation; normalizing would break app-wide `UNIQUE(name)`),
  `revision.snapshot` (deliberate immutable copy).

**Export mapping (for the exporter implementation).** Documents export by
rebuilding the file form from the record: `name` → the IR short id position,
record links → short names/paths, flexible body objects → as stored. Project
export re-nests `meta { id, name, author, created, updated }` from the flattened
top-level fields. Placements export from `->places->frame` edges back into the
board file's `frames` array: edge `name` → placement `id`, `out` → the frame
reference, edge data → `position` / `viewport?` / `mode?` / `state?`; emission
order is deterministic (by `name`) because placement order is not semantic.
`project.boards` exports in array order (menu order). Component registries
follow the same normalization: ingest splits each `components_dir` registry file
into one `component` record per map entry (map key → `name`); export rebuilds
ONE registry document per project — a single `ComponentRegistry` map of all the
project's component records. The original multi-file grouping is not preserved,
like source-path preservation.

**Open points.** Source-path preservation for round-trip export (flatten
convention `<name>.frame.json` vs arbitrary workspace layouts;
`asset.origin_path` is provenance only, never used for export); the changefeed
retention duration (starting default 30d); whether pre-existing store rows exist
— if they do, the storage timestamps need a backfill migration and the hardened
`frame.theme` link needs a repair pass (ASSERT/DEFAULT are not retroactive; any
UPDATE re-validates the whole record); asset file lifecycle (orphan GC, refcount
before deleting shared content-addressed files); the workspace↔store byte
round-trip (import/export copy semantics, bundle assembly, §1); the interaction
of numbered data migrations with the IR-dialect chain
([ir-lifecycle.md](ir-lifecycle.md) §3) and the rollback contract above; the
`meta` DDL-version source of truth and where
`DEFINE NAMESPACE`/`DEFINE DATABASE` live.
