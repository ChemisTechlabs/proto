# Hello Tabs (flatten IR example)

A two-screen tabbed app (Hello / List) expressed in the **flatten** IR project
format: every document lives at the same level as `project.json`, no
subdirectories. This is a content-preserving conversion of the older multi-file
`hello-tabs` example — same UI, new layout.

## Files

| File               | Role                                                                                                                     |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------ |
| `project.json`     | Project root: metadata, defaults, and the explicit board/frame/theme lists. The only file that carries `schema_version`. |
| `hello.board.json` | Board "hello": canvas that places the Hello frame twice (mobile + watch).                                                |
| `list.board.json`  | Board "list": canvas that places the List frame twice (mobile + watch).                                                  |
| `hello.frame.json` | Frame "hello": the Hello screen node tree (text + tab bar, Hello tab active).                                            |
| `list.frame.json`  | Frame "list": the List screen node tree (8 inline data items repeated over `@data`, List tab active).                    |
| `brand.theme.json` | Theme "brand" (light mode): all design tokens — color, space, radius, text groups.                                       |
| `README.md`        | This file.                                                                                                               |

## Naming convention

Structure files are named `<name>.<kind>.json` — `hello.board.json`,
`hello.frame.json`, `brand.theme.json` — where `<kind>` is `board`, `frame`, or
`theme`. All files sit at the **same level** as `project.json` (the "flatten"
layout); there are no `boards/`, `frames/`, or `themes/` subdirectories.

## Document shape

Every JSON file is an **externally-tagged document**: a root key naming the kind
— `{"Project": {...}}`, `{"Board": {...}}`, `{"Frame": {...}}`,
`{"Theme": {...}}` — plus the optional `$schema` hint next to it (below). The
root kind tag is always kept, so the file's kind is visible at a glance and
self-describing.

- **`schema_version` is centralized in `project.json`.** Structure files
  (Board/Frame/Theme) omit it entirely; they inherit the dialect version from
  the project root.
- **`$schema` is an editor/AI validation hint.** Each file carries
  `"$schema": "../../schemas/ir.schema.json"` as the first key of the file, next
  to the root kind tag (not inside it), so editors and AI tools can offer
  completion and structural validation. Validate with any JSON Schema validator
  for the **structural layer**, and run `proto validate <dir>` for the
  **semantic layer** — the schema alone only checks structure (field shapes,
  types, enums); it cannot catch broken references, missing files, or token refs
  that don't resolve.

## How references work

- **Project lists**: `project.json` holds explicit `boards`, `frames`, and
  `themes` arrays of relative paths (`"hello.board.json"`). The lists _are_ the
  project — boards load exclusively from the `boards` list; a listed file that
  is missing is a load error.
- **Placement → frame**: a board's `frames` array holds placements, and each
  placement's `frame` field is a relative path to a frame document
  (`"hello.frame.json"`). A frame can be placed multiple times (here: mobile and
  watch) with different positions and viewport overrides.
- **Frame → theme**: a frame references its theme **by name and mode**, not by
  path: `"theme": {"name": "brand", "mode": "light"}`. `project.json` `defaults`
  supplies the theme/mode for frames that don't override it.
- **Board → project**: a board's `parent` is `{"project": "hello-tabs"}` and
  must match `project.json`'s `meta.id` exactly.

## Why the watch placement has an explicit viewport

Both boards place their frame a second time as a "watch" placement with an
explicit `"viewport": {"width": 396, "height": 484}` override. The IR viewport
**preset enum is closed** — `desktop`, `laptop`, `tablet`, `mobile` — and there
is no `watch` preset, so a watch-sized preview can only be expressed as an
explicit width/height override on the placement.

## Provenance

`../hello_tabs_html/index.html` is the pure HTML/CSS sketch this IR maps from —
a hand-written static mockup of the same two-tab app. This directory is the same
design expressed as IR documents instead of HTML.
