# IR data, events, accessibility, assets

Back to [ir.md](ir.md). Node envelope: [ir.md](ir.md). Primitive contracts:
[ir-primitives.md](ir-primitives.md).

## 1. Data, state, bindings, repeat, visibility

- **Data**: frame envelope declares `data` —
  `( source: "mock", fixtures: "fixtures/users.json", schema: "schemas/user.json" )`
  in prototypes, `( source: "inline", value: [...] )` embedded in document,
  `source: "api"` + endpoint in production. Validation enforces source contract
  (`check_frame_data`, `src/validate.rs`): `inline` requires `value`, rejects
  `fixtures`/`endpoint`; `mock` requires `fixtures`, rejects `value`/`endpoint`;
  `api` requires `endpoint`, rejects `value`/`fixtures`; any other `source`
  string rejected. Open question (product decision): whether `schema` applies
  beyond `mock` — documented with `mock` only, currently unenforced for other
  sources.
- **State**: frame envelope declares typed initial state; bindings resolve
  against these paths. Flow: event → Rhai fn → mutates state → canvas repaints
  nodes whose bindings point at changed path. Declared kind vocabulary enforced
  as exactly `{string, number, bool}`, default value matching kind
  (`check_state_vars`, `src/validate.rs`). Open question (product decision):
  whether `enum(...)`/`list<{...}>` type expressions — valid in `props_schema`
  ([ir-components.md](ir-components.md)) — should also be valid state kinds;
  currently rejected.
- **Bindings** pure references, no expressions:
  `bindings: { "value": "@form.email" }`. Not scripts. One-way (state → UI),
  except two-way cases (UI → state on change event): `text_input.value`,
  `select.value`, `slider.value`, `checkbox.checked`, `switch.checked`,
  `radio.value`. Binding key one of: prop name of node type (one-way),
  `style.<key>` entry (data-driven paint from `repeat` alias, e.g.
  `"style.background": "@row.bg"`), or two-way combination of that type. Any
  other key load error.
- **Repeat** declarative iteration in IR — prototype's mock content, exporters
  need it to emit native lists (`LazyColumn`, `List`):
  `repeat: ( over: "@data.users", as: "row", key: "id" )`. When inline data
  (`source: "inline"`) is list itself, root alias addresses it: `over: "@data"`
  (see
  [../examples/hello_tabs_proto/list.frame.json](../examples/hello_tabs_proto/list.frame.json)).
  Transforms (filter, sort, computed collections) are Rhai; IR references result
  by name.
- **Select options** same idea at data level (option payloads, not rendered
  nodes):
  `options: ( over: "@data.countries", as: "c", value: "@c.code", label: "@c.name", template: [...] )`
  — full reference in [ir-primitives.md](ir-primitives.md) (`select`).
- **Visibility**: `visible: "@ui.menu_open"` (state ref) or
  `visible: "fn:has_error"` (named Rhai fn returning bool). Inside component
  body prop ref works too (`visible: "@props.dot"` — instance decides). No
  inline expressions. **`visible` must be boolean**: referenced state var must
  be declared `bool`, `@props.x` hole must be declared in `props_schema` with
  type exactly `bool`, `fn:name` must return bool. Load-time validator enforces
  this as `TypeMismatch` Error for direct state paths and `props_schema`
  declarations, statically checks alias and `@data` refs when inline data proves
  value's type. Static boundary: `mock`/`api` data, alias-chained `over` refs,
  option aliases over inline `items`, items missing referenced field are
  **best-effort** — types only known at runtime, never rejected by static check.

### @-ref scoping rules

Every string-bearing position classified by prefix into one namespace
(`classify_ref` / `RefScope`, `src/values.rs`), validated against one set of
scope rules, innermost scope first (`scan_ref` and scope checkers,
`src/validate.rs`):

| namespace    | spelling                       | meaning                                                                                              |
| ------------ | ------------------------------ | ---------------------------------------------------------------------------------------------------- |
| Token        | `$group.name`                  | theme token ref (two segments)                                                                       |
| Fn           | `fn:name`                      | named Rhai fn (visibility, validator props)                                                          |
| PropsHole    | `@props.x`                     | component hole, filled by instance                                                                   |
| EventsHole   | `@events.x`                    | component hole, filled by instance                                                                   |
| DataRef      | `@data.<path>`                 | frame data ref; bare `@data` addresses inline root, valid when frame declares data                   |
| OptionRef    | `@option.*`                    | select-option template ref                                                                           |
| AliasOrState | `@<alias>.<field>` / `@<path>` | repeat/select-option alias ref when enclosing alias matches first segment, otherwise frame state ref |

Resolution order, innermost-first:

1. **Repeat/select-option alias scope** — alias scopes over declaring node
   ITSELF plus its subtree; `repeat.over`/`options.over` evaluated in ENCLOSING
   scope.
2. **`@option.*`** — only inside select option templates.
3. **Component holes** `@props.x`/`@events.x` — only inside component bodies,
   checked against component's `props_schema`/`events` declarations.
4. **Frame state vars** — any other `@<path>` must match declared `frame.state`
   path.
5. **Frame data** — `@data.<path>` must match declared data name (inline map
   keys; bare `@data` addresses inline root).

Alias shadows state var with same first segment inside its scope. Registry
component bodies and design-system variations carry no frame context: state and
data refs there skip checks, resolve at using frame, like tokens.

Prop-position ref roles: holes exactly `@props.x`/`@events.x`; any other `@`-ref
in prop position runtime ref (`Prop::Ref`, `src/values.rs`) resolved per rules
above — repeat aliases (`@g.title`), state refs (`@form.email`), data refs
(`@data.users`).

## 2. Events: named callbacks with per-primitive payload contracts

Node only names callback; canvas dispatches with declared payload to Rhai host.
Validation checks event NAME against per-primitive contract table below; for
component instances, against declaring component's `events` declaration. Rhai
function-signature registry NOT implemented yet — payload signatures checked
when Rhai host lands. `events` value bare Rhai fn name (`"save_form"`) or
`@events.x` hole in component body that instance fills — any other shape load
error.

Two spellings, by design: event values bare fn names (or `@events.x` holes),
while visibility and validator refs carry `fn:` prefix
(`visible: "fn:has_error"`, `text_input.validator: "fn:validate_email"`). Prefix
marks function ref so never mistaken for bare fn name or `@path` state ref
(`EventRef`/`FnRef`, `src/values.rs`; `src/node.rs`).

| primitive             | events (payload)                       |
| --------------------- | -------------------------------------- |
| `button`              | `on_press()`                           |
| `text_input`          | `on_change(text)`, `on_submit(text)`   |
| `slider`              | `on_change(number)`                    |
| `select`              | `on_select(value)`                     |
| `checkbox` / `switch` | `on_change(checked: bool)`             |
| `radio`               | `on_change(value)` (radio's own value) |
| `overlay`             | `on_dismiss()`                         |

Composites have no contracts of their own: `Component` exposes its own event
names in its `events` field — map event name → one-line payload description
(`src/component.rs`). Every `@events.x` hole in body must be declared there,
instance's event keys must be within declaring component's `events` — validation
errors otherwise (`check_events_hole`, `check_instance_events`,
`src/validate.rs`). Names forwarded to composing primitives via `@events.x`
(e.g. `date_picker` component exposes `on_select(date)` — see
[ir-components.md](ir-components.md)).

Escape hatch: structural primitives (`page`, `container`, `text`, `image`) have
empty contract tables, but accept event keys when node sets explicit non-empty
`a11y.role` — hand-composed control (`check_event_contract`, `src/validate.rs`).
Interactive primitives keep contract tables unchanged; hatch never widens them.

### Action model (recorded decision)

Behavior beyond events currently exists only as opaque Rhai fn names. Recorded
decision: small closed set of declarative intents — `navigate`, `set_state`,
`submit` — alongside Rhai escape hatch for everything else. IR fields for
intents will be implemented with first exporter task; decision recorded now so
canvas and exporters do not encode opposite assumptions.

## 3. Accessibility

`a11y: ( label, role )` on node. `role` defaults from primitive type; `label`
**required** on interactive primitives — validation error, not warning. Radio
groups: enclosing container carries `role: "radiogroup"` with its label.

## 4. Assets

Status: **storage envelope defined, registry code not yet implemented** —
`asset` table exists in `database/schema/asset.surql`
([ir-project.md](ir-project.md) §8); no asset-registry type exists in `src/`
yet, ingest/validation code future work. Project keeps asset registry (`id`,
file, type). `image.src` references by id; crop/position/fit are props. Bitmaps
and SVG both supported; assets imported locally. SVG only second format language
in project.

**Canvas interim (issue #36).** Until registry exists, canvas resolves
`image.src` directly against project's `assets_root` directory as root-relative
file path, paints PNG/JPEG only; every other form or format render diagnostic
with identified placeholder, never a fetch. Exact semantics normative in
[ir-primitives.md](ir-primitives.md) (`image`).

**Storage (decided).** Bytes live as content-addressed files in app data dir
(`assets/sha256/<hash>.<ext>`), NOT inside SurrealKV; `asset` record carries
metadata only (`name`, `project`, `kind`, sha256 `hash`, `mime`, optional
`width`/`height`, optional `origin_path` provenance, `created`). Records unique
per `(project, name)` and per `(project, hash)`; identical bytes deduplicate on
disk via shared content-addressed path. Resolves former blob-vs-file open point
([ir-lifecycle.md](ir-lifecycle.md) §4).

**Import policy (decided).** Never transcode on import — original bytes kept
(re-encoding lossy source loses quality). Accepted formats: PNG, JPEG, WebP,
AVIF, GIF, SVG. Rendering efficiency comes from gpui's decoded-image cache, not
storage format. `kind=svg` also carries vector-drawing output referenced as SVG
assets (future work). `origin_path` records original import path/filename as
provenance only — never used for rendering or export.

**Reference spelling (decided).** Bare id, resolved through project asset
registry by name — e.g. `"src": "logo"` — consistent with how theme and
component references already work as bare names resolved in Rust;
`asset:`-prefixed spelling not used. No file under `examples/` currently
references asset ids; inline Rust test constants in `src/document.rs` still
carry both spellings (`asset:flag-br` vs plain `logo`), predate this decision.
Asset file lifecycle (orphan GC, refcount before deleting shared
content-addressed files, exclusion of asset bytes from rollback contract)
tracked in [ir-project.md](ir-project.md) §8 open points.
