# IR custom components (Component)

Back to [ir.md](ir.md). Primitive vocabulary: [ir-primitives.md](ir-primitives.md).

Composites (tabs, sheets, dialogs, lists, tables, trees, charts, sidebars,
cards, **date pickers, autocomplete fields, steppers**) are `Component`s:
prop schema plus root node, built from primitives. An instance in `children` is
a node whose `type` is the component name — the subtree is never repeated.

**Def rules:**

- `props_schema` is **required** — it is the component's public API (a component is a new
  component type; `label` on `radio_option` is not a radio prop, it is the component's
  invention). Implicit/inferred schemas are rejected: they would make instances
  unvalidatable, types unprovable, defaults impossible, and renames inside the
  body would silently change the API. A type string is one of the scalar names
  (`string`, `number`, `bool` — the same vocabulary as state vars), an
  `enum(a, b, ...)` of literals, or a `list<{ field: type, ... }>` record shape;
  the validation pass checks keys against the schema, the runtime checks values
  against the type.
- Every `@props.x` in the body must be declared in `props_schema` — load error
  otherwise (typo guard). Declared but unreferenced prop → lint warning.
- Instance props outside the schema → load error.
- **Def metadata**: `title`, `description`, `usage` (generic, agent-authored)
  and official `variations` — a map `id → preset ( title, description,
  props )` — live on the component: they travel with it (template sharing) and the
  design system page inherits them; per-project overrides live on the design
  system entry ([ir-project.md](ir-project.md) §7). Variation props are
  validated against `props_schema` at load — an out-of-schema prop is a load
  error (same guard as `@props.x` in the body; documentation can never
  outlive its data).
- A component id equal to a primitive name is a load error — it would silently
  shadow the primitive (like naming an HTML component `div`).
- **Instance = component root**: the instance's `id` replaces `id: "self"`; its
  `class`, `style`, `states`, `bindings` merge onto the component root. `@props.x` /
  `@events.x` inside the body are the holes the instance fills.
- **Instance placement geometry**: the layout/sizing/spacing props of a
  component instance (`width`, `height`, `min/max_*`, `margin`, `padding`,
  `gap`, `layout`, `scroll`, `align`, `justify`, grid) apply to the component
  root, exactly like the merged `style` — placing a component in a layout is
  the instance's business, not the component's public API. They are accepted
  only when the root primitive itself carries that prop; every other instance
  prop must be declared in `props_schema` (load error otherwise).
- Registries: resolution order **frame-local `components` > project
  `components/` directory > primitives**. The project registry is the
  `components_dir` declared in `project.ron`, scanned at import: every `*.ron`
  file there is a registry document — `ComponentRegistry(schema_version,
  components: { id → component, ... })`, a versioned map ([ir.md](ir.md) Formats;
  full rules in [ir-project.md](ir-project.md) §6). The id is the map key
  (short, un-namespaced; `component:<id>` is the SurrealDB record id derived
  on ingest); uniqueness is structural — one key per map, an id duplicated
  across files is a load error; `_`-prefixed files are reserved system files,
  never scanned as user content. A component used by 2+ frames belongs in the
  project directory; one-offs stay frame-local.

## Example: `radio_option` in the project registry

Validated files: [../examples/full-project/components/radio_option.ron](../examples/full-project/components/radio_option.ron)
and [../examples/full-project/frames/signup.ron](../examples/full-project/frames/signup.ron).

```ron
// components/radio_option.ron (project registry file)
ComponentRegistry(
    schema_version: "1.0.0",
    components: {
        "radio_option": (
            title: "Radio option",
            description: "Radio row with label and dot.",
            usage: "Groups: same group + same two-way binding path per instance.",
            props_schema: {
                "label": "string",   // visible text
                "value": "string",   // payload written into state when selected
                "group": "string",   // exclusivity group
            },
            variations: {   // map id -> official preset (props within props_schema)
                "selected": ( title: "Selected", description: "Checked look.",
                              props: { "label": "Free", "value": "free", "group": "plan" } ),
                "plain":    ( title: "Plain",    description: "Unchecked default.",
                              props: { "label": "Pro",  "value": "pro",  "group": "plan" } ),
            },
            root: (
                id: "self",
                type: "radio",
                props: { "group": "@props.group", "value": "@props.value",
                         "layout": "row", "gap": "$space.2", "padding": "$space.1" },
                states: {
                    "checked": ( style: { "border-color": "$color.primary" },
                                 nodes: { "dot": ( style: { "background": "$color.primary" } ) } ),
                    "hover":   { "background": "$color.surface.hover" },
                },
                a11y: ( label: "@props.label", role: "radio" ),
                events: { "on_change": "@events.on_change" },   // payload: on_change(value)
                children: [
                    ( id: "dot",   type: "container",
                      props: { "width": "$size.4", "height": "$size.4" },
                      style: { "radius": "$radius.full", "border": "$border.radio" } ),
                    ( id: "label", type: "text", props: { "content": "@props.label" } ),
                ],
            ),
        ),
    },
)

// frame-signup.ron (frame using the project component)
state: { "form.plan": ( type: "string", default: "free" ) },
// in the tree — 3 instances, no subtree repeated, same group + same bound path:
(
    id: "plan-group", type: "container",
    props: { "layout": "column", "gap": "$space.1" },
    a11y: ( label: "Choose your plan", role: "radiogroup" ),
    children: [
        ( id: "plan-title", type: "text",
          props: { "content": "Choose your plan" },
          // typography is paint: a style entry, never a prop
          style: { "typography": "$type.heading-3" } ),
        ( id: "plan-free", type: "radio_option",
          props: { "label": "Free", "value": "free", "group": "plan" },
          bindings: { "value": "@form.plan" },        // lands on the component root
          events: { "on_change": "on_plan_change" } ),
        ( id: "plan-pro",  type: "radio_option",
          props: { "label": "Pro", "value": "pro", "group": "plan" },
          bindings: { "value": "@form.plan" },
          events: { "on_change": "on_plan_change" } ),
        ( id: "plan-team", type: "radio_option",
          props: { "label": "Team", "value": "team", "group": "plan" },
          bindings: { "value": "@form.plan" },
          events: { "on_change": "on_plan_change" } ),
    ],
)
```

The same pattern with `variant` propagation lives in the project registry file
[../examples/full-project/components/custom_button.ron](../examples/full-project/components/custom_button.ron),
used by [../examples/full-project/frames/login.ron](../examples/full-project/frames/login.ron).
