# proto docs — wiki index

Reading order. Tasks tracked in the
[Proto GitHub Project](https://github.com/orgs/ChemisTechlabs/projects/8).

IR reference (tasks #1, #2):

1. [Proto IR — overview and core model](ir.md) — JSON format + combined JSON
   Schema (`schemas/ir.schema.json`), IR vs Rhai split, project > board > frame
   model, node envelope and field tables. Validated examples live in
   [../examples/](../examples/):
   [hello_tabs_proto/](../examples/hello_tabs_proto/),
   [component_catalog_proto/](../examples/component_catalog_proto/) and
   [layout_gallery_proto/](../examples/layout_gallery_proto/) (flatten IR
   workspaces), plus the pure HTML/CSS sketches
   [hello_tabs_html/](../examples/hello_tabs_html/) and
   [component_catalog_html/](../examples/component_catalog_html/).
2. [IR workspace: project, board, design system](ir-project.md) — workspace
   layout, project.json entry point, themes (name + modes), board placements,
   viewport, component registry scan, directory load semantics, workspace
   validation, the CLI, design system document, storage/collaboration decisions,
   bundle form.
3. [IR primitives](ir-primitives.md) — two-layer vocabulary, naming and
   GPUI/gpui-kit mapping, per-primitive reference (props, events, states, a11y,
   select options/templates, examples).
4. [IR styles, layout and tokens](ir-styles.md) —
   layout/sizing/scroll/scrollbar, token cascade, classes, variants, interaction
   states, shadows/borders/ dividers, DTCG mapping.
5. [IR data, events, accessibility, assets](ir-data-events.md) — state,
   bindings, repeat, select options, visibility, the `@`-ref scoping rules,
   event payload contracts, the action-model decision, a11y, asset registry
   (planned).
6. [IR custom components](ir-components.md) — Component rules, registries
   (frame-local > components/ dir > primitives), the `radio_option` example.
7. [IR lifecycle](ir-lifecycle.md) — frame states, viewport/breakpoints,
   validation pipeline, versioning/migration, open points.

CLI surface (`src/main.rs`):

- `proto <document.json>` — parse and describe one document (path must end in
  `.json`).
- `proto validate <project-dir>` — load a project directory, print every finding
  as `severity path: [Kind] message`; exit 0 (no errors) / 1 (validation errors)
  / 2 (load errors).
- `proto schema [--check | path]` — print the combined schema, write it to
  `path`, or `--check` the committed `schemas/ir.schema.json` against the
  generated one (CI drift gate); `--check` and `path` are alternative forms.

The canonical example-document list is the `EXAMPLE_DOCUMENTS` manifest in
`src/lib.rs` tests — every example IR document as `(path, expected root kind)`,
parsed, round-tripped and schema-validated by the unit tests.

Planned pages, as the corresponding tasks land:

- SurrealDB schema (task #3)
- Architecture: canvas renderer, storage, MCP/ACP hosts (tasks #4, #5, #8–#12)
- Export backends (per-target emitters)
- Rhai scripting on IR events (task #19)
- Collaboration and change history (tasks #20, #21)
