# Proto IR — overview and core model

The Proto intermediate representation (IR): **versioned, closed-vocabulary,
declarative document** describing a UI tree. Rendered on proto's own canvas.
Exportable to any target (Flutter, SwiftUI, Compose, web, ...). No HTML/DOM as
IR. Tasks #1 and #2.

**Formats.** JSON is the only format: `.json` files (written by hand or by
agent), storage/wire form in SurrealDB, exported JSON Schema. Every document
deserializes into typed Rust structs (crate `proto`): closed `enum NodeType`,
per-primitive prop structs with `deny_unknown_fields`, `Style` struct with
all-optional style keys, `schema_version` + migration chain.

**Canonical value shapes.** One canonical JSON shape per value kind: whole
numbers written as bare integers (`1`, not `1.0`). `Int`/`Float` split is
semantic — `1` and `1.0` are distinct values for diffing (a patch that changes
one to the other is a real change).

**Three layers accept or reject a document**, deliberately overlapping (pinned
gap list lives in negative-corpus test in `src/schema.rs`):

1. generated schema (`schemas/ir.schema.json`) is a **structural superset** —
   documents shape space of every struct; schema-valid does not mean accepted;
2. **parser is stricter** than schema — `props` parsed with dispatch on node's
   `type` (see §3), ref newtypes shape-check their strings, `ViewportPreset` is
   a closed enum, `repeat.key` is required;
3. **validator** enforces semantic and cross-field rules neither layer can
   express — id uniqueness per body, `$space.*` groups on spacing props, event
   contracts, `@`-ref scope, schema-version gate, cross-document integrity.

**Root kind tag.** Every whole document declares its kind at root, so parser
reads a file without being told type first. JSON uses serde externally-tagged
form:

| document                                      | JSON root                      |
| --------------------------------------------- | ------------------------------ |
| workspace entry point (`project.json`)        | `{"Project": {...}}`           |
| board document                                | `{"Board": {...}}`             |
| frame document (IR)                           | `{"Frame": {...}}`             |
| design system document                        | `{"DesignSystem": {...}}`      |
| theme document (one mode of a theme)          | `{"Theme": {...}}`             |
| component registry file (`components/*.json`) | `{"ComponentRegistry": {...}}` |

Rust side: single `enum Document` with one variant per kind, so
`serde_json::from_str::<Document>(..)` resolves kind from tag alone. Registry
variant carries named fields: optional `schema_version` + map
`components: { id: component, ... }`. Doc snippets showing only fields of one
document omit the tag.

File root may also carry an optional `$schema` key next to the tag —
`{"$schema": "../../schemas/ir.schema.json", "Project": {...}}` — editor/AI
validation hint (URL or path of JSON Schema that validates the document; tooling
convention, not version carrier). Not model state: parser accepts and drops it,
serialization never emits it. Every root branch of generated schema declares it
as an allowed property; inside the kind tag it is rejected by both schema and
parser. `$schema` is the only key allowed next to the tag.

Inside the kind tag, `schema_version` is **required on `Project`** — version
centralized at project root — and optional on every other document: absent means
document inherits project's version, and a present value is gated by same rules
([ir-lifecycle.md](ir-lifecycle.md) §3).

**JSON Schema.** Every IR struct derives `schemars::JsonSchema`; single combined
schema for whole IR generated from them and committed at
[`schemas/ir.schema.json`](../schemas/ir.schema.json) (`proto schema [path]`
exports it). Schema has one `$defs` entry per struct, so every struct — `Node`,
`Props`, each per-primitive prop struct, `Style`, ... — is independently
addressable by `$ref` and can be validated or edited on its own (groundwork for
per-struct lookup/patch in MCP host). Props of a primitive node documented as
optional properties of that primitive's struct
(`"props": {"button": {"label": ..., "variant": ...}}`, all optional); component
instance keeps a free props map validated against component's `props_schema`.
Test suite validates every example fixture against committed schema and fails
when file drifts from generated one.

**Map vs vec:** keyed map when id is address and order is not data
(`components`, `state`, `classes`, `variations` — uniqueness by construction);
vec when order is semantic data (`children`: layout renders in declared order,
and JSON objects carry no order guarantee across file → DB).

**Ids are short and un-namespaced** in files (`"login"`, `"custom_button"`):
kind already names table, references typed by field
(`parent: ( project: "app" )` on board), SurrealDB record id generated on ingest
(`rand()`), short id stored in `name` field ([ir-project.md](ir-project.md) §8).
Component id equal to primitive name is load error (would silently shadow
primitive).

JSON syntax notes: object keys always quoted (`"layout": ...`); no comments.

Validated examples (parse + serde round-trip checked against typed structs), all
under `../examples/`:

- `hello_tabs_proto/` — flatten-mode IR workspace of a two-screen app (centered
  Hello world + a simple text list) with a static bottom tab bar; two boards,
  each placing same frame twice — mobile (preset) and Apple Watch (explicit
  396×484 viewport; no watch preset exists in closed enum):
  - [hello_tabs_proto/project.json](../examples/hello_tabs_proto/project.json) —
    entry point (centralized `schema_version` + path lists)
  - [hello_tabs_proto/hello.board.json](../examples/hello_tabs_proto/hello.board.json)
    and
    [hello_tabs_proto/list.board.json](../examples/hello_tabs_proto/list.board.json)
    — board documents, two placements each (viewport-override axis)
  - [hello_tabs_proto/hello.frame.json](../examples/hello_tabs_proto/hello.frame.json)
    and
    [hello_tabs_proto/list.frame.json](../examples/hello_tabs_proto/list.frame.json)
    — frame documents; the list renders `repeat` over inline data
  - [hello_tabs_proto/brand.theme.json](../examples/hello_tabs_proto/brand.theme.json)
    — typed `Theme` document
  - [hello_tabs_proto/README.md](../examples/hello_tabs_proto/README.md) —
    structure notes
- `component_catalog_proto/` — flatten-mode IR workspace mapping HTML component
  catalog into one frame document (classes, frame-local components, inline data,
  repeats) plus `brand` theme in two modes — base `light` document and a `dark`
  override-mode document — covering every token ref it uses:
  - [component_catalog_proto/project.json](../examples/component_catalog_proto/project.json)
    — entry point
  - [component_catalog_proto/catalog.board.json](../examples/component_catalog_proto/catalog.board.json)
    — board document (two placements of one frame: light + `mode: "dark"`
    override)
  - [component_catalog_proto/catalog.frame.json](../examples/component_catalog_proto/catalog.frame.json)
    — frame (IR)
  - [component_catalog_proto/catalog.theme.json](../examples/component_catalog_proto/catalog.theme.json)
    — typed `Theme` document, base `light` mode
  - [component_catalog_proto/catalog.dark.theme.json](../examples/component_catalog_proto/catalog.dark.theme.json)
    — typed `Theme` document, `dark` override mode (`extends: "brand"`; carries
    only tokens that differ)
  - [component_catalog_proto/README.md](../examples/component_catalog_proto/README.md)
    — structure notes + HTML-to-IR mapping table
- `layout_gallery_proto/` — flatten-mode IR workspace exercising canvas
  renderer's structural layer (wrap, grid, stack, scroll, scrollbar, gradient,
  margin, style cases) in one frame:
  - [layout_gallery_proto/project.json](../examples/layout_gallery_proto/project.json)
    — entry point
  - [layout_gallery_proto/gallery.board.json](../examples/layout_gallery_proto/gallery.board.json)
    — board document
  - [layout_gallery_proto/gallery.frame.json](../examples/layout_gallery_proto/gallery.frame.json)
    — frame (IR)
  - [layout_gallery_proto/gallery.theme.json](../examples/layout_gallery_proto/gallery.theme.json)
    — typed `Theme` document
  - [layout_gallery_proto/README.md](../examples/layout_gallery_proto/README.md)
    — structure notes + coverage table
- `hello_tabs_html/` — pure HTML/CSS sketch
  ([index.html](../examples/hello_tabs_html/index.html)) `hello_tabs_proto`
  workspace maps from
- `component_catalog_html/` — legacy pure HTML/CSS reference page
  ([index.html](../examples/component_catalog_html/index.html))
  `component_catalog_proto` workspace maps from

## Reference pages

| page                                   | contents                                                                                                                           |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| [ir-project.md](ir-project.md)         | workspace layout, project.json, themes (name + modes), board placements, viewport, component registry scan, design system document |
| [ir-primitives.md](ir-primitives.md)   | two-layer primitive vocabulary, naming and target mapping, per-primitive reference (props tables, events, states, examples)        |
| [ir-styles.md](ir-styles.md)           | layout/sizing/scroll/scrollbar; style tokens, cascade, classes, variants, interaction states; DTCG mapping                         |
| [ir-data-events.md](ir-data-events.md) | data/state/bindings/repeat/visibility; event payload contracts; accessibility; assets                                              |
| [ir-components.md](ir-components.md)   | custom components, `props_schema` rules, registries, radio example                                                                 |
| [ir-lifecycle.md](ir-lifecycle.md)     | frame states, viewports/breakpoints; validation pipeline; versioning and migration; open points                                    |

## 1. Scope: what the IR owns vs. what Rhai owns

IR holds only **structure, named references, and token-based values**. Anything
with logic, computation, or generation belongs to **Rhai scripts**
(agent-written, stored in SurrealDB) — only logic language; no CEL, no inline
expression language (SVG is only exception, for vector assets). Test: if it can
be expressed as data with fixed schema, it goes in IR; if it requires a program
to evaluate, it goes in Rhai.

**In IR:** document envelope; nodes (`id`, `type`, `props`, `class`, `style`,
`states`, `bindings`, `events`, `visible`, `repeat`, `a11y`, `children`); closed
primitive vocabulary ([ir-primitives.md](ir-primitives.md)); custom components
([ir-components.md](ir-components.md)); declarative layout/sizing/scroll
([ir-styles.md](ir-styles.md)); token-based style with fixed cascade and
interaction states ([ir-styles.md](ir-styles.md)); named event callbacks with
per-primitive payload contracts ([ir-data-events.md](ir-data-events.md)); named
state bindings; declarative repeat.

**In Rhai:** event handler logic beyond declarative intents; data transforms
(filter, sort, computed collections); validation/lint; theme token and class
management; data fetching and binding resolution. Per recorded action-model
decision ([ir-data-events.md](ir-data-events.md)), common actions are
declarative intents — `navigate`, `set_state`, `submit` — with Rhai as escape
hatch; IR fields for intents arrive with first exporter.

**Explicitly out of IR:** raw CSS, pixel literals without token indirection,
handler bodies, animation timelines with logic, application data logic, any
third language.

## 2. Document model: project > board > frame

Hierarchy is a SurrealDB data structure, mirrored by workspace files
([ir-project.md](ir-project.md)). IR document is **frame**; `project.json` is
entry point; board documents hold placements of frames. Containment is
one-directional: placements reference frames, frame envelope carries **no
`parent` back-reference** — same frame can be placed in any number of boards,
and reverse lookup (frame → boards) is a query over placements, not stored data.
Placement composes orthogonal axes **theme mode × viewport × state** — e.g.
amoled mobile is same frame with different placement params, never a copy.

### Frame document (envelope)

| field            | required | type                                                                         | description                                                                                                                                                                                                                                                                                                  |
| ---------------- | -------- | ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `schema_version` | no       | semver string                                                                | optional; absent = inherits project's version (centralized at project root, [ir-project.md](ir-project.md) §3)                                                                                                                                                                                               |
| `id`             | yes      | string                                                                       | stable id, short and un-namespaced, e.g. `"login"`                                                                                                                                                                                                                                                           |
| `title`          | no       | string                                                                       | editor label / layers tree                                                                                                                                                                                                                                                                                   |
| `theme`          | yes      | `( name: "brand", mode: "light" )`                                           | theme name + mode; selects exactly one typed `Theme` document (`{"Theme": {...}}` with name/mode/extends/groups) — `themes/<name>.json` (base) + `themes/<name>.<mode>.json` (override, `extends`); flatten exports use `<name>.theme.json` / `<name>.<mode>.theme.json` ([ir-project.md](ir-project.md) §4) |
| `viewport`       | yes      | `( preset: "desktop" )` or `( width, height )`                               | render rectangle of frame; presets: desktop/laptop/tablet/mobile ([ir-project.md](ir-project.md) §2)                                                                                                                                                                                                         |
| `data`           | no       | `( source, fixtures?, schema?, endpoint? )` or `( source: "inline", value )` | `source: "mock"` + `fixtures` in prototypes; `"inline"` + value embedded; `"api"` + endpoint in production                                                                                                                                                                                                   |
| `state`          | no       | map path → `( type, default )`                                               | typed initial state; bindings resolve against these paths (see [ir-data-events.md](ir-data-events.md))                                                                                                                                                                                                       |
| `classes`        | no       | map name → `( style, states? )`                                              | named paint bundles (see [ir-styles.md](ir-styles.md))                                                                                                                                                                                                                                                       |
| `components`     | no       | map name → Component                                                         | page-local registry (see [ir-components.md](ir-components.md))                                                                                                                                                                                                                                               |
| `states`         | no       | map name → preset                                                            | named frame states (see [ir-lifecycle.md](ir-lifecycle.md)) — not node states                                                                                                                                                                                                                                |
| `breakpoints`    | no       | list of `( max, overrides? )`                                                | width ranges with id-keyed patches (see [ir-lifecycle.md](ir-lifecycle.md))                                                                                                                                                                                                                                  |
| `root`           | yes      | node                                                                         | top node; conventionally `type: "page"` (a container)                                                                                                                                                                                                                                                        |

### Board document and placements

Board is an **absolute canvas** (`layout: "absolute"`, only value in v1): no
viewport, no flow — placements carry `position: ( x, y )`. Full field tables:
[ir-project.md](ir-project.md) §5; example:
[../examples/hello_tabs_proto/hello.board.json](../examples/hello_tabs_proto/hello.board.json).

Placement entry: `( id, frame, position: (x, y), viewport?, mode?, state? )` —
optional overrides of frame's own `viewport`, theme `mode`, named frame `state`
([ir-lifecycle.md](ir-lifecycle.md)).

### Project

`project.json` is workspace entry point: `meta`, `defaults` (theme/mode only —
no viewport, size lives on frame), explicit ordered `boards` list (order = menu
order), optional `frames`/`themes` path lists, `components_dir` (scanned at
import), `design_system` ref, `assets_root`. Full reference:
[ir-project.md](ir-project.md) §3. Project-level components live in scanned
`components/` directory ([ir-components.md](ir-components.md)), which shows
content of one such registry file in an inline snippet.

## 3. Node envelope

Every node has same shape. Only `id` and `type` are required; every other field
is optional and defaults to empty (Rust: `#[serde(default)]`, plus
`skip_serializing_if` so files stay minimal).

| field      | required | type                                                                                                                                      | description                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ---------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `id`       | yes      | string                                                                                                                                    | unique within its body (see below); used for diff, state, patches                                                                                                                                                                                                                                                                                                                                                                                                 |
| `type`     | yes      | string                                                                                                                                    | primitive name (snake_case) or component name; resolved local > project > primitives                                                                                                                                                                                                                                                                                                                                                                              |
| `props`    | no       | `{"<type>": {...}}` for a primitive (tagged by node `type`; every prop an optional property); map string → value for a component instance | parsed with dispatch on node `type`: a primitive requires exactly `{"<type>": {...}}` (tag must equal the type); any other type parses props as a plain component map — a single-key map whose key is a primitive name is a component map, not tagged props. Typed by primitive's prop struct (`deny_unknown_fields` at parse); unknown prop = load error; instance map checked against component's `props_schema`. Parser is stricter than generated schema here |
| `class`    | no       | list of string                                                                                                                            | class names (see [ir-styles.md](ir-styles.md))                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `style`    | no       | Style object                                                                                                                              | local style as named optional properties (`align`, `background`, `border`, `border-color`, `color`, `justify`, `line-height`, `opacity`, `radius`, `scrollbar`, `shadow`, `typography` — closed `Style` vocabulary); token refs (`$...`) or literal composites                                                                                                                                                                                                    |
| `states`   | no       | map state → layer                                                                                                                         | interaction state layers (see [ir-styles.md](ir-styles.md)); interactive primitives only                                                                                                                                                                                                                                                                                                                                                                          |
| `bindings` | no       | map string → `@path`                                                                                                                      | named state refs; two-way cases in [ir-data-events.md](ir-data-events.md)                                                                                                                                                                                                                                                                                                                                                                                         |
| `events`   | no       | map string → fn name or `@events.x`                                                                                                       | named callbacks; payload per primitive contract                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `visible`  | no       | `@path` or `"fn:name"`                                                                                                                    | conditional visibility; no expressions                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `repeat`   | no       | `( over, as, key )` — `key` required                                                                                                      | declarative iteration; `key` is stable key field for diffing and native-list export (see [ir-data-events.md](ir-data-events.md))                                                                                                                                                                                                                                                                                                                                  |
| `options`  | no       | ref, `( items )`, or `( over, as, value, label, disabled?, template? )`                                                                   | option list of `select` — data, not nodes (see [ir-primitives.md](ir-primitives.md))                                                                                                                                                                                                                                                                                                                                                                              |
| `a11y`     | no       | `( label, role )`                                                                                                                         | role defaults from type; label required on interactive primitives                                                                                                                                                                                                                                                                                                                                                                                                 |
| `children` | no       | list of node                                                                                                                              | free composition on box primitives; leaves reject non-empty children                                                                                                                                                                                                                                                                                                                                                                                              |

**Id scope — bodies.** A _body_ is one id scope: a frame's root tree (including
inline children of component instances) is one body; each component definition
(frame-local or registry) is its own body. A component instance's internal ids
are encapsulated — not targetable from outside definition body. Node `id`s are
unique within each body, and id-keyed references (state-layer patch keys,
frame-state/breakpoint override keys, overlay `anchor` and stack
`position.anchor`) must reference ids in same body. Validator enforces both
rules (`walk_node`/`finish_body` in `src/validate.rs`).

PropValue = string (incl. token refs `$...`, state refs `@...`, fn refs
`fn:...`, `@props.x` holes inside component bodies), number (`Int` and `Float`
are distinct variants — `1` ≠ `1.0` for diffing), bool, or literal composite
(map/list) for sizing and inline data. Newtypes
`TokenRef`/`StateRef`/`FnRef`/`EventRef` document reference shapes, and
validation pass enforces them at load. Reference paths are dot-separated
segments of `[A-Za-z0-9_-]+`; theme token resolution uses exactly two-segment
`$group.name` form, with DTCG alias strings `"{group.name}"` inside `$value`.
Full `@`-ref scoping rules (alias vs state vs data vs component holes) are in
[ir-data-events.md](ir-data-events.md) §1. Per-prop value kinds constrained by
primitive's prop struct (e.g. `gap` accepts only `$space.*` refs; `placeholder`
only a literal); inside a component body a prop value may be an `@props.x` hole
instead of a literal.

**Which types accept what:**

| capability                                                                                     | types                                                                                                                                                                             |
| ---------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| layout / scroll / spacing props (`gap`, `padding`, `margin`, `align`, `justify`, `wrap`, grid) | box primitives: `container`, `overlay`, `button`, `checkbox`, `radio`, `switch` (`page` shares `container` set)                                                                   |
| sizing props (`width`, `height`, `min/max_width/height`)                                       | every node: a box sizes itself, a leaf declares its own size — geometry never goes in `style`                                                                                     |
| `children`                                                                                     | box primitives only; `text`, `image`, `text_input`, `select`, `slider` are leaves (non-empty children = validation error)                                                         |
| `states`                                                                                       | 7 interactive primitives (`button`, `text_input`, `select`, `checkbox`, `radio`, `switch`, `slider`)                                                                              |
| initial control state                                                                          | `disabled` on 7 interactive primitives; `readonly` on `text_input` — `disabled`/`invalid` interaction state stays styling layer                                                   |
| two-way bindings                                                                               | `text_input.value`, `select.value`, `slider.value`, `checkbox.checked`, `switch.checked`, `radio.value`                                                                           |
| `bindings` key                                                                                 | `style.<key>` (data-driven paint from a `repeat` alias or data record), a prop name of the type (one-way), or one of the two-way bindings above; any other key = validation error |
| `repeat`, `visible`                                                                            | any node                                                                                                                                                                          |
