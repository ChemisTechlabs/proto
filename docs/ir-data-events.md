# IR data, events, accessibility, assets

Back to [ir.md](ir.md). Node envelope: [ir.md](ir.md). Primitive contracts:
[ir-primitives.md](ir-primitives.md).

## 1. Data, state, bindings, repeat, visibility

- **Data**: the frame envelope declares `data` — `( source: "mock", fixtures:
  "fixtures/users.json", schema: "schemas/user.json" )` in prototypes,
  `( source: "inline", value: [...] )` for data embedded in the document,
  `source: "api"` + endpoint in production.
- **State**: the frame envelope declares typed initial state; bindings resolve
  against these paths. Flow: event → Rhai fn → mutates state → canvas repaints
  nodes whose bindings point at the changed path.
- **Bindings** are pure references, no expressions: `bindings: { "value":
  "@form.email" }`. They are not scripts. One-way (state → UI), except the
  two-way cases (UI → state on the change event): `text_input.value`,
  `select.value`, `slider.value`, `checkbox.checked`, `switch.checked`,
  `radio.value`. A binding key is one of: a prop name of the node type
  (one-way), a `style.<key>` entry (data-driven paint from a `repeat` alias,
  e.g. `"style.background": "@row.bg"`), or the two-way combination of that
  type. Any other key is a load error.
- **Repeat** is declarative iteration in the IR — a prototype's mock is
  content, and exporters need it to emit native lists (`LazyColumn`, `List`):
  `repeat: ( over: "@data.users", as: "row", key: "id" )`. When the inline data
  (`source: "inline"`) is the list itself, the root alias addresses it:
  `over: "@data"` (see [../examples/full-project/frames/settings.ron](../examples/full-project/frames/settings.ron)).
  Transforms (filter, sort, computed collections) are Rhai; the IR references
  the result by name.
- **Select options** are the same idea at data level (option payloads, not
  rendered nodes): `options: ( over: "@data.countries", as: "c", value:
  "@c.code", label: "@c.name", template: [...] )` — full reference in
  [ir-primitives.md](ir-primitives.md) (`select`).
- **Visibility**: `visible: "@ui.menu_open"` (state ref) or `visible:
  "fn:has_error"` (named Rhai fn returning bool). Inside a component body a
  prop ref works too (`visible: "@props.dot"` — the instance decides). No
  inline expressions.

## 2. Events: named callbacks with per-primitive payload contracts

The node only names the callback; the canvas dispatches with the declared payload
to the Rhai host; validation checks the function signature at load. An
`events` value is a bare Rhai fn name (`"save_form"`) or an `@events.x` hole in
a component body that the instance fills — any other shape is a load error.

| primitive | events (payload) |
|---|---|
| `button` | `on_press()` |
| `text_input` | `on_change(text)`, `on_submit(text)` |
| `slider` | `on_change(number)` |
| `select` | `on_select(value)` |
| `checkbox` / `switch` | `on_change(checked: bool)` |
| `radio` | `on_change(value)` (the radio's own value) |
| `overlay` | `on_dismiss()` |

Composites have no contracts of their own: a `Component` exposes its own
event names in its schema, forwarded to composing primitives via `@events.x`
(e.g. a `date_picker` component exposes `on_select(date)` — see
[ir-components.md](ir-components.md)).

## 3. Accessibility

`a11y: ( label, role )` on the node. `role` defaults from the primitive type;
`label` is **required** on interactive primitives — a validation error, not a
warning. Radio groups: the enclosing container carries `role: "radiogroup"`
with its label.

## 4. Assets

The project keeps an asset registry (`id`, file, type). `image.src` references by
id; crop/position/fit are props. Bitmaps and SVG both supported; assets imported
locally. SVG is the only second format language in the project. Storage (binary
in SurrealDB vs local files) is an open point (see [ir-lifecycle.md](ir-lifecycle.md)).
