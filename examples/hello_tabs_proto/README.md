# Hello Tabs (flatten IR example)

Two-screen tabbed app (Hello / List) in **flatten** IR project format: every
document at same level as `project.json`, no subdirectories. Content-preserving
conversion of older multi-file `hello-tabs` example — same UI, new layout.

## Files

| File               | Role                                                                                                     |
| ------------------ | -------------------------------------------------------------------------------------------------------- |
| `project.json`     | Project root: metadata, defaults, explicit board/frame/theme lists. Only file carrying `schema_version`. |
| `hello.board.json` | Board "hello": canvas placing Hello frame twice (mobile + watch).                                        |
| `list.board.json`  | Board "list": canvas placing List frame twice (mobile + watch).                                          |
| `hello.frame.json` | Frame "hello": Hello screen node tree (text + tab bar, Hello tab active).                                |
| `list.frame.json`  | Frame "list": List screen node tree (8 inline data items repeated over `@data`, List tab active).        |
| `brand.theme.json` | Theme "brand" (light mode): all design tokens — color, space, radius, text groups.                       |
| `README.md`        | This file.                                                                                               |

## Naming convention

Structure files named `<name>.<kind>.json` — `hello.board.json`,
`hello.frame.json`, `brand.theme.json` — where `<kind>` is `board`, `frame`, or
`theme`. All files sit at **same level** as `project.json` (the "flatten"
layout); no `boards/`, `frames/`, or `themes/` subdirectories.

## Document shape

Every JSON file is an **externally-tagged document**: root key naming the kind —
`{"Project": {...}}`, `{"Board": {...}}`, `{"Frame": {...}}`, `{"Theme": {...}}`
— plus optional `$schema` hint next to it (below). Root kind tag always kept, so
file's kind visible at a glance and self-describing.

- **`schema_version` is centralized in `project.json`.** Structure files
  (Board/Frame/Theme) omit it entirely; inherit dialect version from project
  root.
- **`$schema` is an editor/AI validation hint.** Each file carries
  `"$schema": "../../schemas/ir.schema.json"` as first key, next to root kind
  tag (not inside it), so editors and AI tools can offer completion and
  structural validation. Validate with any JSON Schema validator for the
  **structural layer**, and run `proto validate <dir>` for the **semantic
  layer** — schema alone only checks structure (field shapes, types, enums); it
  cannot catch broken references, missing files, or token refs that don't
  resolve.

## How references work

- **Project lists**: `project.json` holds explicit `boards`, `frames`, and
  `themes` arrays of relative paths (`"hello.board.json"`). Lists _are_ the
  project — boards load exclusively from `boards` list; a listed file missing is
  a load error.
- **Placement → frame**: board's `frames` array holds placements, and each
  placement's `frame` field is relative path to frame document
  (`"hello.frame.json"`). Frame can be placed multiple times (here: mobile and
  watch) with different positions and viewport overrides.
- **Frame → theme**: a frame references its theme **by name and mode**, not by
  path: `"theme": {"name": "brand", "mode": "light"}`. `project.json` `defaults`
  supplies theme/mode for frames that don't override it.
- **Board → project**: board's `parent` is `{"project": "hello-tabs"}` and must
  match `project.json`'s `meta.id` exactly.

## Why the watch placement has an explicit viewport

Both boards place their frame a second time as a "watch" placement with an
explicit `"viewport": {"width": 396, "height": 484}` override. IR viewport
**preset enum is closed** — `desktop`, `laptop`, `tablet`, `mobile` — and no
`watch` preset exists, so watch-sized preview can only be expressed as explicit
width/height override on the placement.

## Provenance

`../hello_tabs_html/index.html` is the pure HTML/CSS sketch this IR maps from —
hand-written static mockup of the same two-tab app. This directory: the same
design as IR documents instead of HTML.
