# proto docs — wiki index

Reading order. Tasks tracked in the
[Proto GitHub Project](https://github.com/orgs/ChemisTechlabs/projects/8).

IR reference (tasks #1, #2):

1. [Proto IR — overview and core model](ir.md) — formats (RON/JSON), IR vs
   Rhai split, project > board > frame model, node envelope and field tables.
   Validated examples live in [../examples/](../examples/):
   [full-project/](../examples/full-project/) (complete workspace) and
   [component-catalog-ir/](../examples/component-catalog-ir/) (full HTML→IR
   mapping of the legacy [component-catalog/](../examples/component-catalog/)
   page).
2. [IR workspace: project, board, design system](ir-project.md) — workspace
   layout, project.ron entry point, themes (name + modes), board placements,
   viewport, component registry scan, design system document, bundle form.
3. [IR primitives](ir-primitives.md) — two-layer vocabulary, naming and
   GPUI/gpui-kit mapping, per-primitive reference (props, events, states, a11y,
   select options/templates, examples).
4. [IR styles, layout and tokens](ir-styles.md) — layout/sizing/scroll/scrollbar,
   token cascade, classes, variants, interaction states, shadows/borders/
   dividers, DTCG mapping.
5. [IR data, events, accessibility, assets](ir-data-events.md) — state,
   bindings, repeat, select options, visibility, event payload contracts,
   a11y, asset registry.
6. [IR custom components](ir-components.md) — Component rules, registries
   (frame-local > components/ dir > primitives), the `radio_option` example.
7. [IR lifecycle](ir-lifecycle.md) — frame states, viewport/breakpoints,
   validation pipeline, versioning/migration, open points.

Planned pages, as the corresponding tasks land:

- SurrealDB schema (task #3)
- Architecture: canvas renderer, storage, MCP/ACP hosts (tasks #4, #5, #8–#12)
- Export backends (per-target emitters)
- Rhai scripting on IR events (task #19)
- Collaboration and change history (tasks #20, #21)
