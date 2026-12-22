# IR custom components (Component)

Back to [ir.md](ir.md); primitive vocabulary:
[ir-primitives.md](ir-primitives.md).

Composites (tabs, sheets, dialogs, lists, tables, trees, charts, sidebars,
cards, **date pickers, autocomplete fields, steppers**) are `Component`s: prop
schema plus root node, built from primitives. Instance in `children`: node whose
`type` is component name — subtree is never repeated.

**Def rules:**

- `props_schema` is **required** — component's public API. Component is a new
  component type; `label` on `radio_option` is not a radio prop; it is
  component's invention. Implicit/inferred schemas are rejected: they would make
  instances unvalidatable, types unprovable, defaults impossible; renames inside
  body would silently change API. Type string is one of scalar names (`string`,
  `number`, `bool` — same vocabulary as state vars), `enum(a, b, ...)` of
  literals (at least one member), or `list<{ field: type, ... }>` record shape
  whose field types recurse. Records are closed — every declared field is
  required in each item; undeclared fields are rejected. Malformed expressions
  are load errors at registry scan. Instance and variation prop values are
  type-checked against parsed expressions at validation (`TypeMismatch`);
  runtime refs (`@...`, `$...`, `fn:...` strings) skip check — their type is
  only known when resolved (`src/prop_schema.rs`).
- Every `@props.x` in body must be declared in `props_schema` — otherwise load
  error (typo guard). Declared but unreferenced prop → lint warning.
- **`events` declares component's event contract** — map event name → one-line
  payload description (default empty). Every `@events.x` hole in body must be
  declared here; instance's event keys must be within this map — validation
  errors otherwise ([ir-data-events.md](ir-data-events.md) §2).
- Instance props outside schema → load error.
- **Def metadata**: `title`, `description`, `usage` (generic, agent-authored)
  and official `variations` — map `id → preset ( title?, description?, props? )`
  — live on component. They travel with it (template sharing); design system
  page inherits them. Per-project overrides live on design system entry
  ([ir-project.md](ir-project.md) §7). Variation props are validated against
  `props_schema` at load — out-of-schema prop is a load error (same guard as
  `@props.x` in body; documentation can never outlive its data). Variation props
  are scanned as instance-fill presets, not body content: `@props.x`/`@events.x`
  hole inside variation's props is a validation error.
- **`listed` controls user-facing visibility only** — components palette/list
  and design-system component listings. Default `true` (explicit creation
  implies listed; opt-out hides): `listed: false` hides component from those
  listings. Resolution is unaffected — unlisted component still resolves by name
  and instances normally (complete screen body or sidebar menu may be
  technically a component but unlisted). Frame-local declarations carry same
  flag in frame's `components` map; design-system entries may override it per
  project ([ir-project.md](ir-project.md) §7).
- Component id equal to primitive name is a load error — it would silently
  shadow primitive (like naming an HTML component `div`).
- **Instance = component root**: instance's `id` replaces `id: "self"`; its
  `class`, `style`, `states`, `bindings` merge onto component root; inline
  `children` append after component root's own children. Instance composes
  content into component — e.g. `field` instance appends its input. `@props.x` /
  `@events.x` inside body are holes instance fills; prop value may itself be an
  `@...` ref, resolved in instance's scope (enclosing repeat aliases, frame
  state, inline data).
- **Instance placement geometry**: layout/sizing/spacing props of component
  instance apply to component root, exactly like merged `style` — placing
  component in layout is instance's business, not component's public API.
  Accepted set is implemented geometry props (`is_geometry_prop`,
  `src/primitives.rs`): sizing (`width`, `height`, `min_width`, `max_width`,
  `min_height`, `max_height`) plus box (`layout`, `scroll`, `gap`, `row_gap`,
  `col_gap`, `padding`, `margin`, `align`, `justify`, `columns`, `position`,
  `wrap`). They are accepted only when root primitive itself carries that prop;
  every other instance prop must be declared in `props_schema` (load error
  otherwise).
- Registries: resolution order **frame-local `components` > project
  `components/` directory > primitives**. Project registry is `components_dir`
  declared in `project.json`, scanned at import: every `*.json` file there is a
  registry document —
  `ComponentRegistry(schema_version, components: { id → component, ... })`, a
  versioned map ([ir.md](ir.md) Formats; full rules in
  [ir-project.md](ir-project.md) §6). Id is map key (short, un-namespaced; on
  ingest it becomes `name` field of a `component` record with a generated record
  id, [ir-project.md](ir-project.md) §8); uniqueness is structural — one key per
  map, an id duplicated across files is a load error; `_`-prefixed files are
  reserved system files, never scanned as user content. Component used by 2+
  frames belongs in project directory; one-offs stay frame-local.

## Example: `radio_option` in project registry

Inline snippet below; no example workspace carries a project registry yet.

```json
// components/radio_option.json (project registry file)
{
  "ComponentRegistry": {
    "schema_version": "1.0.0",
    "components": {
      "radio_option": {
        "title": "Radio option",
        "description": "Radio row with dot and label.",
        "usage": "Groups: same group + same two-way binding path per instance.",
        "props_schema": {
          "group": "string",
          "label": "string",
          "value": "string"
        },
        "events": {
          "on_change": "The radio's own `value` prop when the option is selected."
        },
        "variations": {
          "plain": { "title": "Plain", "description": "Unchecked default.",
                     "props": { "group": "plan", "label": "Pro", "value": "pro" } },
          "selected": { "title": "Selected", "description": "Checked look.",
                        "props": { "group": "plan", "label": "Free", "value": "free" } }
        },
        "root": {
          "id": "self",
          "type": "radio",
          "props": { "radio": { "gap": "$space.2", "group": "@props.group",
                                "layout": "row", "padding": "$space.1",
                                "value": "@props.value" } },
          "states": {
            "checked": { "style": { "border-color": "$color.primary" },
                         "nodes": { "dot": { "style": { "background": "$color.primary" } } } },
            "hover": { "background": "$color.surface-hover" }
          },
          "events": { "on_change": "@events.on_change" },
          "a11y": { "label": "@props.label", "role": "radio" },
          "children": [
            { "id": "dot", "type": "container",
              "props": { "container": { "height": "$size.4", "width": "$size.4" } },
              "style": { "border": "$border.radio", "radius": "$radius.full" } },
            { "id": "label", "type": "text",
              "props": { "text": { "content": "@props.label" } } }
          ]
        }
      }
    }
  }
}

// frames/signup.json (frame using the project component; abridged to the
// state declaration and the root tree — envelope fields and the page root's
// own props omitted)
// 3 instances, no subtree repeated, same group + same bound path:
{
  "state": { "form.plan": { "type": "string", "default": "free" } },
  "root": { "id": "root", "type": "page", "children": [
    { "id": "plan-group", "type": "container",
      "props": { "container": { "gap": "$space.1", "layout": "column" } },
      "a11y": { "label": "Choose your plan", "role": "radiogroup" },
      "children": [
        { "id": "plan-title", "type": "text",
          "props": { "text": { "content": "Choose your plan" } },
          "style": { "typography": "$type.heading-3" } },
        { "id": "plan-free", "type": "radio_option",
          "props": { "group": "plan", "label": "Free", "value": "free" },
          "bindings": { "value": "@form.plan" },
          "events": { "on_change": "on_plan_change" } },
        { "id": "plan-pro", "type": "radio_option",
          "props": { "group": "plan", "label": "Pro", "value": "pro" },
          "bindings": { "value": "@form.plan" },
          "events": { "on_change": "on_plan_change" } },
        { "id": "plan-team", "type": "radio_option",
          "props": { "group": "plan", "label": "Team", "value": "team" },
          "bindings": { "value": "@form.plan" },
          "events": { "on_change": "on_plan_change" } }
      ] }
  ] }
}
```

Same pattern with `variant` propagation lives in project registry file (inline
snippet above), used by frame instances.
