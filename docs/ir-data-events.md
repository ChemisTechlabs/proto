# IR data, events, accessibility, assets

Back to [ir.md](ir.md). Node envelope: [ir.md](ir.md). Primitive contracts:
[ir-primitives.md](ir-primitives.md).

## 1. Data, state, bindings, repeat, visibility

- **Data**: the frame envelope declares `data` —
  `( source: "mock", fixtures: "fixtures/users.json", schema: "schemas/user.json" )`
  in prototypes, `( source: "inline", value: [...] )` for data embedded in the
  document, `source: "api"` + endpoint in production. The source contract is
  enforced at validation (`check_frame_data`, `src/validate.rs`): `inline`
  requires `value` and rejects `fixtures`/`endpoint`; `mock` requires `fixtures`
  and rejects `value`/`endpoint`; `api` requires `endpoint` and rejects
  `value`/`fixtures`; any other `source` string is rejected. Open question
  (product decision): whether `schema` applies beyond `mock` — it is documented
  with `mock` only and currently unenforced for the other sources.
- **State**: the frame envelope declares typed initial state; bindings resolve
  against these paths. Flow: event → Rhai fn → mutates state → canvas repaints
  nodes whose bindings point at the changed path. The declared kind vocabulary
  is enforced as exactly `{string, number, bool}`, with the default value
  matching the kind (`check_state_vars`, `src/validate.rs`). Open question
  (product decision): whether `enum(...)`/`list<{...}>` type expressions — valid
  in `props_schema` ([ir-components.md](ir-components.md)) — should also be
  valid state kinds; they are currently rejected.
- **Bindings** are pure references, no expressions:
  `bindings: { "value": "@form.email" }`. They are not scripts. One-way (state →
  UI), except the two-way cases (UI → state on the change event):
  `text_input.value`, `select.value`, `slider.value`, `checkbox.checked`,
  `switch.checked`, `radio.value`. A binding key is one of: a prop name of the
  node type (one-way), a `style.<key>` entry (data-driven paint from a `repeat`
  alias, e.g. `"style.background": "@row.bg"`), or the two-way combination of
  that type. Any other key is a load error.
- **Repeat** is declarative iteration in the IR — a prototype's mock is content,
  and exporters need it to emit native lists (`LazyColumn`, `List`):
  `repeat: ( over: "@data.users", as: "row", key: "id" )`. When the inline data
  (`source: "inline"`) is the list itself, the root alias addresses it:
  `over: "@data"` (see
  [../examples/hello_tabs_proto/list.frame.json](../examples/hello_tabs_proto/list.frame.json)).
  Transforms (filter, sort, computed collections) are Rhai; the IR references
  the result by name.
- **Select options** are the same idea at data level (option payloads, not
  rendered nodes):
  `options: ( over: "@data.countries", as: "c", value: "@c.code", label: "@c.name", template: [...] )`
  — full reference in [ir-primitives.md](ir-primitives.md) (`select`).
- **Visibility**: `visible: "@ui.menu_open"` (state ref) or
  `visible: "fn:has_error"` (named Rhai fn returning bool). Inside a component
  body a prop ref works too (`visible: "@props.dot"` — the instance decides). No
  inline expressions. **`visible` must be boolean**: the referenced state var
  must be declared `bool`, a `@props.x` hole must be declared in `props_schema`
  with type exactly `bool`, and a `fn:name` must return bool. The load-time
  validator enforces this as a `TypeMismatch` Error for direct state paths and
  `props_schema` declarations, and statically checks alias and `@data` refs when
  the inline data proves the value's type. The static boundary: `mock`/`api`
  data, alias-chained `over` refs, option aliases over inline `items`, and items
  missing the referenced field are **best-effort** — their types are only known
  at runtime and are never rejected by the static check.

### @-ref scoping rules

Every string-bearing position is classified by prefix into one namespace
(`classify_ref` / `RefScope`, `src/values.rs`) and validated against one set of
scope rules, innermost scope first (`scan_ref` and the scope checkers,
`src/validate.rs`):

| namespace    | spelling                       | meaning                                                                                                       |
| ------------ | ------------------------------ | ------------------------------------------------------------------------------------------------------------- |
| Token        | `$group.name`                  | theme token reference (two segments)                                                                          |
| Fn           | `fn:name`                      | named Rhai function (visibility, validator props)                                                             |
| PropsHole    | `@props.x`                     | component hole, filled by the instance                                                                        |
| EventsHole   | `@events.x`                    | component hole, filled by the instance                                                                        |
| DataRef      | `@data.<path>`                 | frame data reference; bare `@data` addresses the inline root and is valid when the frame declares data        |
| OptionRef    | `@option.*`                    | select-option template reference                                                                              |
| AliasOrState | `@<alias>.<field>` / `@<path>` | repeat/select-option alias ref when an enclosing alias matches the first segment, otherwise a frame state ref |

Resolution order, innermost-first:

1. **Repeat/select-option alias scope** — an alias scopes over the declaring
   node ITSELF plus its subtree; `repeat.over`/`options.over` are evaluated in
   the ENCLOSING scope.
2. **`@option.*`** — only inside select option templates.
3. **Component holes** `@props.x`/`@events.x` — only inside component bodies,
   checked against the component's `props_schema` / `events` declarations.
4. **Frame state vars** — any other `@<path>` must match a declared
   `frame.state` path.
5. **Frame data** — `@data.<path>` must match a declared data name (inline map
   keys; bare `@data` addresses the inline root).

An alias shadows a state var with the same first segment inside its scope.
Registry component bodies and design-system variations carry no frame context:
state and data refs there skip these checks and resolve at the using frame, like
tokens.

Prop-position ref roles: the holes are exactly `@props.x`/`@events.x`; any other
`@`-ref in prop position is a runtime ref (`Prop::Ref`, `src/values.rs`)
resolved per the rules above — repeat aliases (`@g.title`), state refs
(`@form.email`), data refs (`@data.users`).

## 2. Events: named callbacks with per-primitive payload contracts

The node only names the callback; the canvas dispatches with the declared
payload to the Rhai host. Validation checks the event NAME against the
per-primitive contract table below and, for component instances, against the
declaring component's `events` declaration; the Rhai function-signature registry
is NOT implemented yet — payload signatures are checked when the Rhai host
lands. An `events` value is a bare Rhai fn name (`"save_form"`) or an
`@events.x` hole in a component body that the instance fills — any other shape
is a load error.

Two spellings, by design: event values are bare fn names (or `@events.x` holes),
while visibility and validator refs carry the `fn:` prefix
(`visible: "fn:has_error"`, `text_input.validator: "fn:validate_email"`). The
prefix marks a function reference so it is never mistaken for a bare fn name or
an `@path` state ref (`EventRef`/`FnRef`, `src/values.rs`; `src/node.rs`).

| primitive             | events (payload)                           |
| --------------------- | ------------------------------------------ |
| `button`              | `on_press()`                               |
| `text_input`          | `on_change(text)`, `on_submit(text)`       |
| `slider`              | `on_change(number)`                        |
| `select`              | `on_select(value)`                         |
| `checkbox` / `switch` | `on_change(checked: bool)`                 |
| `radio`               | `on_change(value)` (the radio's own value) |
| `overlay`             | `on_dismiss()`                             |

Composites have no contracts of their own: a `Component` exposes its own event
names in its `events` field — a map event name → one-line payload description
(`src/component.rs`). Every `@events.x` hole in a body must be declared there,
and an instance's event keys must be within the declaring component's `events` —
validation errors otherwise (`check_events_hole`, `check_instance_events`,
`src/validate.rs`). The names are forwarded to composing primitives via
`@events.x` (e.g. a `date_picker` component exposes `on_select(date)` — see
[ir-components.md](ir-components.md)).

Escape hatch: the structural primitives (`page`, `container`, `text`, `image`)
have empty contract tables, but accept event keys when the node sets an explicit
non-empty `a11y.role` — the hand-composed control (`check_event_contract`,
`src/validate.rs`). Interactive primitives keep their contract tables unchanged;
the hatch never widens them.

### Action model (recorded decision)

Behavior beyond events currently exists only as opaque Rhai fn names. The
recorded decision is a small closed set of declarative intents — `navigate`,
`set_state`, `submit` — alongside the Rhai escape hatch for everything else. IR
fields for the intents will be implemented with the first exporter task; the
decision is recorded now so the canvas and the exporters do not encode opposite
assumptions.

## 3. Accessibility

`a11y: ( label, role )` on the node. `role` defaults from the primitive type;
`label` is **required** on interactive primitives — a validation error, not a
warning. Radio groups: the enclosing container carries `role: "radiogroup"` with
its label.

## 4. Assets

Status: **storage envelope defined, registry code not yet implemented** — the
`asset` table exists in `database/schema/asset.surql`
([ir-project.md](ir-project.md) §8); no asset-registry type exists in `src/`
yet, and ingest/validation code is future work. The project keeps an asset
registry (`id`, file, type). `image.src` references by id; crop/position/fit are
props. Bitmaps and SVG both supported; assets imported locally. SVG is the only
second format language in the project.

**Canvas interim (issue #36).** Until the registry exists, the canvas resolves
`image.src` directly against the project's `assets_root` directory as a
root-relative file path and paints PNG/JPEG only; every other form or format is
a render diagnostic with the identified placeholder, never a fetch. The exact
semantics are normative in [ir-primitives.md](ir-primitives.md) (`image`).

**Storage (decided).** Bytes live as content-addressed files in the app data dir
(`assets/sha256/<hash>.<ext>`), NOT inside SurrealKV; the `asset` record carries
metadata only (`name`, `project`, `kind`, sha256 `hash`, `mime`, optional
`width`/`height`, optional `origin_path` provenance, `created`). Records are
unique per `(project, name)` and per `(project, hash)`; identical bytes
deduplicate on disk via the shared content-addressed path. This resolves the
former blob-vs-file open point ([ir-lifecycle.md](ir-lifecycle.md) §4).

**Import policy (decided).** Never transcode on import — original bytes are kept
(re-encoding a lossy source loses quality). Accepted formats: PNG, JPEG, WebP,
AVIF, GIF, SVG. Rendering efficiency comes from gpui's decoded-image cache, not
the storage format. `kind=svg` also carries vector-drawing output referenced as
SVG assets (future work). `origin_path` records the original import
path/filename as provenance only — never used for rendering or export.

**Reference spelling (decided).** Bare id, resolved through the project asset
registry by name — e.g. `"src": "logo"` — consistent with how theme and
component references already work as bare names resolved in Rust; the
`asset:`-prefixed spelling is not used. No file under `examples/` currently
references asset ids; the inline Rust test constants in `src/document.rs` still
carry both spellings (`asset:flag-br` vs plain `logo`) and predate this
decision. Asset file lifecycle (orphan GC, refcount before deleting shared
content-addressed files, exclusion of asset bytes from the rollback contract) is
tracked in [ir-project.md](ir-project.md) §8 open points.
