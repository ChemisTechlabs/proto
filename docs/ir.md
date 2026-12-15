# Proto IR — overview and core model

The Proto intermediate representation (IR): a **versioned, closed-vocabulary,
declarative document** describing a UI tree — rendered on proto's own canvas and
exportable to any target (Flutter, SwiftUI, Compose, web, ...). No HTML/DOM as
IR. Tasks #1 and #2.

**Formats.** RON is the human-facing format (`.ron` files, written by hand or by
the agent); JSON is the storage/wire format in SurrealDB. Both deserialize into
the same typed Rust structs (crate `proto`): closed `enum NodeType` with
PascalCase variants (`#[serde(rename_all = "snake_case")]`), per-primitive prop
structs with `deny_unknown_fields`, `VersionedIr` + migration chain.

**Root kind tag.** Every whole document declares its kind at the root, so the
parser reads a file without being told the type first. RON writes the struct
name before the parentheses; JSON uses the serde externally-tagged form:

| document | RON root | JSON root |
|---|---|---|
| workspace entry point (`project.ron`) | `Project(...)` | `{"Project": {...}}` |
| board document | `Board(...)` | `{"Board": {...}}` |
| frame document (the IR) | `Frame(...)` | `{"Frame": {...}}` |
| design system document | `DesignSystem(...)` | `{"DesignSystem": {...}}` |
| component registry file (`components/*.ron`) | `ComponentRegistry(schema_version: "1.0.0", components: { ... })` | `{"ComponentRegistry": {...}}` |

Rust side: a single `enum Document` with one variant per kind, so
`ron::from_str::<Document>(..)` and `serde_json::from_str::<Document>(..)`
resolve the kind from the tag alone. The registry variant carries named
fields: `schema_version` + a map `components: { id: component, ... }`. Doc snippets
that show only the fields of one document omit the tag.

**Map vs vec:** a keyed map when the id is the address and order is not data
(`components`, `state`, `classes`, `variations` — uniqueness by construction);
a vec when order is semantic data (`children`: layout renders in declared
order, and JSON objects carry no order guarantee across RON → JSON → DB).

**Ids are short and un-namespaced** in files (`"login"`, `"custom_button"`):
the kind already names the table, references are typed by field
(`parent: ( project: "app" )` on the board), and the SurrealDB record id is
derived on ingest (`frame:login`, `component:custom_button`). A component id equal
to a primitive name is a load error (it would silently shadow the primitive).

RON syntax notes: map keys are always quoted (`"layout": ...`); bare identifiers
only work as struct fields. `//` comments are allowed.

Validated examples (parse + serde round-trip checked against typed structs),
all under `../examples/` in two directories:

- `full-project/` — a complete workspace (project.ron, board, frames, registry
  files, themes):
  - [full-project/project.ron](../examples/full-project/project.ron) — workspace entry point
  - [full-project/boards/main.ron](../examples/full-project/boards/main.ron) — board document with
    frame placements (theme mode × viewport × state axes)
  - [full-project/design_system.ron](../examples/full-project/design_system.ron) — design system document
  - [full-project/themes/](../examples/full-project/themes/) — DTCG theme base + mode override (JSON)
  - [full-project/frames/login.ron](../examples/full-project/frames/login.ron) — full frame
  - [full-project/frames/settings.ron](../examples/full-project/frames/settings.ron) — frame with a
    `select` using a custom options template (countries + flag icons)
  - [full-project/components/radio_option.ron](../examples/full-project/components/radio_option.ron) +
    [full-project/frames/signup.ron](../examples/full-project/frames/signup.ron) — project-level
    component (`radio_option`) and a frame using it
- `component-catalog-ir/` — full mapping of the legacy HTML page into one frame
  document (+ JSON twin + mapping table):
  [catalog.ron](../examples/component-catalog-ir/catalog.ron) /
  [README.md](../examples/component-catalog-ir/README.md)
- `component-catalog/` — the legacy pure HTML/CSS reference page
  ([index.html](../examples/component-catalog/index.html))

## Reference pages

| page | contents |
|---|---|
| [ir-project.md](ir-project.md) | workspace layout, project.ron, themes (name + modes), board placements, viewport, component registry scan, design system document |
| [ir-primitives.md](ir-primitives.md) | two-layer primitive vocabulary, naming and target mapping, per-primitive reference (props tables, events, states, examples) |
| [ir-styles.md](ir-styles.md) | layout/sizing/scroll/scrollbar; style tokens, cascade, classes, variants, interaction states; DTCG mapping |
| [ir-data-events.md](ir-data-events.md) | data/state/bindings/repeat/visibility; event payload contracts; accessibility; assets |
| [ir-components.md](ir-components.md) | custom components, `props_schema` rules, registries, radio example |
| [ir-lifecycle.md](ir-lifecycle.md) | frame states, viewports/breakpoints; validation pipeline; versioning and migration; open points |

## 1. Scope: what the IR owns vs. what Rhai owns

The IR holds only **structure, named references, and token-based values**.
Anything with logic, computation, or generation belongs to **Rhai scripts**
(agent-written, stored in SurrealDB) — the only logic language; no CEL, no
inline expression language (SVG is the only exception, for vector assets).
The test: if it can be expressed as data with a fixed schema, it goes in the IR;
if it requires a program to evaluate, it goes in Rhai.

**In the IR:** document envelope; nodes (`id`, `type`, `props`, `class`,
`style`, `states`, `bindings`, `events`, `visible`, `repeat`, `a11y`,
`children`); the closed primitive vocabulary ([ir-primitives.md](ir-primitives.md));
custom components ([ir-components.md](ir-components.md)); declarative
layout/sizing/scroll ([ir-styles.md](ir-styles.md)); token-based style with a
fixed cascade and interaction states ([ir-styles.md](ir-styles.md)); named
event callbacks with per-primitive payload contracts
([ir-data-events.md](ir-data-events.md)); named state bindings; declarative repeat.

**In Rhai:** event handler logic, state mutations, navigation; data transforms
(filter, sort, computed collections); validation/lint; theme token and class
management; data fetching and binding resolution.

**Explicitly out of the IR:** raw CSS, pixel literals without token indirection,
handler bodies, animation timelines with logic, application data logic, any
third language.

## 2. Document model: project > board > frame

The hierarchy is a SurrealDB data structure, mirrored by the workspace files
([ir-project.md](ir-project.md)). The IR document is the **frame**; `project.ron`
is the entry point; board documents hold placements of frames. Containment is
one-directional: placements reference frames, the frame envelope carries **no
`parent` back-reference** — the same frame can be placed in any number of
boards, and the reverse lookup (frame → boards) is a query over placements, not
stored data. A placement composes the orthogonal axes **theme mode ×
viewport × state** — e.g. amoled mobile is the same frame with different
placement params, never a copy.

### Frame document (envelope)

| field | required | type | description |
|---|---|---|---|
| `schema_version` | yes | semver string | IR dialect; major = incompatible |
| `id` | yes | string | stable id, short and un-namespaced, e.g. `"login"` |
| `title` | no | string | editor label / layers tree |
| `theme` | yes | `( name: "brand", mode: "light" )` | theme name + mode; files `themes/<name>.json` (base) + `themes/<name>.<mode>.json` ([ir-project.md](ir-project.md) §4) |
| `viewport` | yes | `( preset: "desktop" )` or `( width, height )` | render rectangle of the frame; presets: desktop/laptop/tablet/mobile ([ir-project.md](ir-project.md) §2) |
| `data` | no | `( source, fixtures?, schema? )` or `( source: "inline", value )` | `source: "mock"` + `fixtures` in prototypes; `"inline"` + value embedded; `"api"` + endpoint in production |
| `state` | no | map path → `( type, default )` | typed initial state; bindings resolve against these paths (see [ir-data-events.md](ir-data-events.md)) |
| `classes` | no | map name → `( style, states? )` | named paint bundles (see [ir-styles.md](ir-styles.md)) |
| `components` | no | map name → Component | page-local registry (see [ir-components.md](ir-components.md)) |
| `states` | no | map name → preset | named frame states (see [ir-lifecycle.md](ir-lifecycle.md)) — not node states |
| `breakpoints` | no | list of `( max, overrides )` | width ranges with id-keyed patches (see [ir-lifecycle.md](ir-lifecycle.md)) |
| `root` | yes | node | top node; conventionally `type: "page"` (a container) |

### Board document and placements

The board is an **absolute canvas** (`layout: "absolute"`, the only value in
v1): no viewport, no flow — placements carry `position: ( x, y )`. Full field
tables: [ir-project.md](ir-project.md) §5; example:
[../examples/full-project/boards/main.ron](../examples/full-project/boards/main.ron).

Placement entry: `( id, frame, position: (x, y), viewport?, mode?, state? )` —
optional overrides of the frame's own `viewport`, theme `mode`, and named
frame `state` ([ir-lifecycle.md](ir-lifecycle.md)).

### Project

`project.ron` is the workspace entry point: `meta`, `defaults` (theme/mode
only — no viewport, size lives on the frame), the explicit ordered `boards`
list (order = menu order), `components_dir` (scanned at import),
`design_system` ref, `assets_root`.
Full reference: [ir-project.md](ir-project.md) §3. Project-level component
components live in the scanned `components/` directory
([ir-components.md](ir-components.md));
[../examples/full-project/components/radio_option.ron](../examples/full-project/components/radio_option.ron)
shows the content of one such registry file.

## 3. Node envelope

Every node has the same shape. Only `id` and `type` are required; every other
field is optional and defaults to empty (Rust: `#[serde(default)]`, plus
`skip_serializing_if` so files stay minimal).

| field | required | type | description |
|---|---|---|---|
| `id` | yes | string | unique in the document; used for diff, state, patches |
| `type` | yes | string | primitive name (snake_case) or component name; resolved local > project > primitives |
| `props` | no | map string → PropValue | typed by the node type's prop struct; unknown prop = load error |
| `class` | no | list of string | class names (see [ir-styles.md](ir-styles.md)) |
| `style` | no | map string → value | local style; token refs (`$...`) or literal composites |
| `states` | no | map state → layer | interaction state layers (see [ir-styles.md](ir-styles.md)); interactive primitives only |
| `bindings` | no | map string → `@path` | named state refs; two-way cases in [ir-data-events.md](ir-data-events.md) |
| `events` | no | map string → fn name or `@events.x` | named callbacks; payload per primitive contract |
| `visible` | no | `@path` or `"fn:name"` | conditional visibility; no expressions |
| `repeat` | no | `( over, as, key )` | declarative iteration (see [ir-data-events.md](ir-data-events.md)) |
| `options` | no | ref, `( items )`, or `( over, as, value, label, disabled?, template? )` | option list of a `select` — data, not nodes (see [ir-primitives.md](ir-primitives.md)) |
| `a11y` | no | `( label, role )` | role defaults from type; label required on interactive primitives |
| `children` | no | list of node | free composition on box primitives; leaves reject non-empty children |

PropValue = string (incl. token refs `$...`, state refs `@...`, fn refs
`fn:...`), number, bool, or a literal composite (map/list) for sizing and
inline data. Newtypes `TokenRef`/`StateRef`/`FnRef`/`EventRef` document the
reference shapes and the validation pass enforces them at load. Per-prop value
kinds are constrained by the prop struct
(e.g. `gap` accepts only `$space.*` refs; `placeholder` only a literal).

**Which types accept what:**

| capability | types |
|---|---|
| layout / scroll / spacing props (`gap`, `padding`, `margin`, `align`, `justify`, grid) | box primitives: `container`, `overlay`, `button`, `checkbox`, `radio`, `switch` (`page` shares the `container` set) |
| sizing props (`width`, `height`, `min/max_width/height`) | every node: a box sizes itself, a leaf declares its own size — geometry never goes in `style` |
| `children` | box primitives only; `text`, `image`, `text_input`, `select`, `slider` are leaves (non-empty children = validation error) |
| `states` | the 7 interactive primitives (`button`, `text_input`, `select`, `checkbox`, `radio`, `switch`, `slider`) |
| initial control state | `disabled` on the 7 interactive primitives; `readonly` on `text_input` — the `disabled`/`invalid` interaction state stays the styling layer |
| two-way bindings | `text_input.value`, `select.value`, `slider.value`, `checkbox.checked`, `switch.checked`, `radio.value` |
| `bindings` key | `style.<key>` (data-driven paint from a `repeat` alias or data record), a prop name of the type (one-way), or one of the two-way bindings above; any other key = validation error |
| `repeat`, `visible` | any node |
