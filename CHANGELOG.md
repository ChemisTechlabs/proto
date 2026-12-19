# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Typed IR structs with JSON serialization, validation, and load-bearing JSON fixture files (`src/component.rs`, `src/document.rs`, `src/node.rs`, `src/primitives.rs`, `src/style.rs`, `src/validate.rs`, `src/values.rs`, `examples/`).
- Typed Theme documents (`{"Theme": {...}}`, a DTCG subset with modes and an `extends` cascade) and shared token resolution (`ThemeSet::resolve_token` in `src/theme.rs`), wired into frame validation when themes are loaded.
- A `props_schema` type-expression grammar (`src/prop_schema.rs`): scalars, `enum(...)`, `list<{...}>`; malformed expressions are load errors and instance/variation props are type-checked against them.
- Event payload contracts per primitive plus a `Component.events` declaration; structural primitives accept event keys only with an explicit `a11y.role`.
- Uniform `@`-reference classification and scope validation (`classify_ref` in `src/values.rs`; the scoping rules are recorded in `docs/ir-data-events.md`).
- Structured validation findings (`IrError { path, kind, severity, message }`; unresolved design-system refs are warnings) and a `ValidationContext` (components + optional themes).
- Workspace loading and cross-document validation (`load_project` in `src/loader.rs`, `Workspace`/`validate_workspace` in `src/validate.rs`), exposed as `proto validate <project-dir>`; `proto <document.json>` parses and describes a single document.
- The combined JSON Schema of the whole IR, generated from the typed structs with `schemars` (`src/schema.rs`), committed at `schemas/ir.schema.json` (one `$defs` entry per struct, each independently addressable by `$ref`) and exported by `proto schema [path]`.
- Centralized `schema_version` at the project root (`project.json`, required; structure documents carry it optionally, gated when present), an optional `$schema` editor/AI validation hint at the file root of every document (next to the root kind tag, declared as an allowed property on every root branch of the generated schema; inside the tag it is rejected by both the schema and the parser), optional `frames`/`themes` path lists and optional `components_dir`/`assets_root` on `Project`, and flatten-layout loading in `src/loader.rs` (listed paths at any level plus a recursive root-tag scan fallback).
- A schema-version gate and migration skeleton (`CURRENT_SCHEMA_VERSION`, `VersionedIr::migrate_to_latest` in `src/version.rs`).
- `proto schema --check` as a CI drift gate, a single `EXAMPLE_DOCUMENTS` fixture manifest, and a negative-corpus test pinning schema/parser/validator disagreements.
- Recorded architecture decisions in `docs/`: the storage and collaboration model (`docs/ir-project.md` §8) and the action model — declarative intents `navigate`/`set_state`/`submit` alongside the Rhai escape hatch (`docs/ir-data-events.md`).
- IR reference wiki under `docs/` covering components, data and events, lifecycle, primitives, project, styles, and themes (`docs(ir)`).
- Project conventions recorded in AGENTS.md: changelog entries state final outcomes rather than transitory steps (rule 7), and files are formatted and linted before commit with `oxfmt`/`oxlint` (rule 8; configs `.oxfmtrc.json`, `.oxlintrc.json`, whose `$schema` points at the oxc-project/oxc GitHub configuration schemas).
- The `proto-canvas` GUI binary (behind the `gui` cargo feature): the **Open** button picks a `project.json` through a native file picker and loads + validates the project directory, with blocking error dialogs on load failure, Error-severity findings, or theme-set failure (a platform error opening the picker itself also surfaces a dialog); one board tab per project board in project order; the active board renders read-only on a canvas — placements as positioned rectangles with effective viewport sizes and labels, the board background resolved through the project's default theme, and an optional snap grid. Dev/test affordances: the `PROTO_CANVAS_PROJECT` environment variable opens a project directory at startup through the same path (the gpui-kit driver cannot operate the native picker), and the `driver` cargo feature drives the window from a script (clicks, screenshots) for visual verification.
- `Viewport::size()` returning the `(width, height)` dimensions.

### Changed

- Props parsing dispatches on the node's `type` (a primitive's tag must equal its type; component instances keep a plain map, including single-key maps named like primitives); `Prop<T>` distinguishes typed values, `@props.`/`@events.` holes, and runtime refs.
- `Style` is a closed struct — unknown style keys are parse errors (the `extra` flatten escape hatch was removed); per-prop defaults are encoded as `<field>_or_default()` accessors, and the shared sizing/box prop blocks are generated once by the `props_struct!` macro.
- Node ids are unique per body and enforced, with component-instance internals encapsulated; the catalog fixture was repaired accordingly.
- `Viewport` presets are a parse-enforced enum, `repeat.key` is required, `wrap` was added to box props (row/column layouts only), and `StackPosition.anchor` is optional (absent = center anchor).
- Validation is reachable end-to-end (CLI + loader) with frames-only token resolution, a `$space.*` group rule on spacing props, patch/state/class/data checks, and parent-context rules (grid `columns` required, stack-only `position`, radio group exclusivity).
- The generated schema uses stable per-type `Prop_<T>` `$defs` names; the schema/parser/validator division of labor is documented in `src/schema.rs` and `docs/ir.md`.
- Fixtures use English sample data (proper nouns excepted), two-segment `$group.name` token refs, and declared component events; the example themes cover every token ref used by their frames. Example projects: `examples/hello_tabs_html` and `examples/component_catalog_html` (pure HTML/CSS sketches), `examples/hello_tabs_proto` and `examples/component_catalog_proto` (flatten-mode IR workspaces — `project.json` plus one `<name>.<kind>.json` per structure, each with a `README.md`).
- The docs wiki, README (planned components marked as such), and AGENTS.md (fixture-language proper-noun exception; required-props correction) match the implementation; every struct field carries a doc comment (the generated schema documents 100% of its 322 properties) and the docs tables cover the full supported vocabulary (per-primitive props incl. `disabled`/`readonly`, the closed 12-key `Style` set, all six root kind tags); stale references to removed example workspaces were removed from the docs and the HTML sketches.
- `IrError::format_finding` lives in the lib as the shared finding-line formatter (`severity path: [Kind] message`) used by both the CLI (`proto validate`) and the canvas GUI, so both render findings identically.
- `default-run = "proto"` makes `cargo run` build the CLI binary.
- The sources were reformatted repo-wide under rustfmt 1.11.0 (maintainer-accepted).
- A `justfile` collects the common entry points: `just test`, `just test-gui`, `just check`, `just fmt` / `just fmt-check`, `just schema` / `just schema-check`, `just validate`, `just describe <path>`, `just canvas`, `just canvas-open <dir>`.
