# proto docs — wiki index

Reading order. Tasks tracked in
[issue tracker](https://github.com/ChemisTechlabs/proto/issues).

IR reference (tasks #1, #2):

1. [Proto IR — overview and core model](ir.md) — JSON format + combined JSON
   Schema (`schemas/ir.schema.json`); IR vs Rhai split; project > board > frame
   model; node envelope and field tables. Validated examples:
   [../examples/](../examples/):
   [hello_tabs_proto/](../examples/hello_tabs_proto/),
   [component_catalog_proto/](../examples/component_catalog_proto/) and
   [layout_gallery_proto/](../examples/layout_gallery_proto/) (flatten IR
   workspaces); pure HTML/CSS sketches:
   [hello_tabs_html/](../examples/hello_tabs_html/) and
   [component_catalog_html/](../examples/component_catalog_html/).
2. [IR workspace: project, board, design system](ir-project.md) — workspace
   layout; project.json entry point; themes (name + modes); board placements;
   viewport; component registry scan; directory load semantics; workspace
   validation; CLI; design system document; storage/collaboration decisions;
   bundle form.
3. [IR primitives](ir-primitives.md) — two-layer vocabulary; naming;
   GPUI/gpui-kit mapping; per-primitive reference (props, events, states, a11y,
   select options/templates, examples).
4. [IR styles, layout and tokens](ir-styles.md) —
   layout/sizing/scroll/scrollbar; token cascade; classes; variants; interaction
   states; shadows/borders/ dividers; DTCG mapping.
5. [IR data, events, accessibility, assets](ir-data-events.md) — state;
   bindings; repeat; select options; visibility; `@`-ref scoping rules; event
   payload contracts; action-model decision; a11y; asset registry (planned).
6. [IR custom components](ir-components.md) — Component rules; registries
   (frame-local > components/ dir > primitives); `radio_option` example.
7. [IR lifecycle](ir-lifecycle.md) — frame states; viewport/breakpoints;
   validation pipeline; versioning/migration; open points.

CLI surface (`src/main.rs`, single binary; default features include `gui` and,
through `gui`, `mcp`):

- `proto` (no args) — open the canvas app window (default build). A
  `--no-default-features` build has no app: it prints an error and exits.
- `proto <document.json>` — parse and describe one document; path must end in
  `.json`.
- `proto validate <project-dir>` — load project directory; print every finding
  as `severity path: [Kind] message`; exit 0 (no errors) / 1 (validation errors)
  / 2 (load errors).
- `proto validate --db <project-name>` — same validation, loading the project
  from the embedded store instead of the filesystem; same finding format and
  exit codes.
- `proto projects` — list projects in the embedded store (name and title).
- `proto schema [--check | path]` — print combined schema, write to `path`, or
  `--check` committed `schemas/ir.schema.json` against generated one (CI drift
  gate); `--check` and `path` are alternative forms.

Through cargo: `cargo run` (no args) opens the canvas app;
`cargo run -- <subcommand>` runs the headless commands above in the same binary;
`cargo run --no-default-features -- <subcommand>` gives a dependency-light
headless build.

`EXAMPLE_DOCUMENTS` manifest in `src/lib.rs` tests lists canonical example
documents as `(path, expected root kind)`. Unit tests parse, round-trip and
schema-validate every example IR document.

Planned pages as corresponding tasks land:

- SurrealDB schema (task #3)
- Architecture: app shell, canvas renderer, storage, MCP/ACP hosts (tasks #5,
  #8–#13, #47–#49)
- Export backends (per-target emitters)
- Rhai scripting on IR events (task #19)
- Collaboration and change history (tasks #20, #21)
