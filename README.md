# proto

An agentic design tool with its own IR, written in Rust with gpui-kit: instead of generating HTML as an intermediate representation, the core is a versioned UI specification (IR) rendered on a custom canvas and exportable to any target — Flutter/Dart, SwiftUI, Jetpack Compose, React, Vue, Svelte, desktop and native.

Status: the **IR layer and a read-only canvas MVP are implemented**; the full IR node-tree renderer, cloud collaboration, Rhai scripting and exporters are **planned** (marked per bullet below).

## Architecture

- **Versioned IR** — **implemented**: component tree with a closed vocabulary of primitives, declarative layout, token-based styles (DTCG), and events as named callbacks. Implemented today: the typed structs, a validator with Error/Warning severity, the combined JSON Schema generated from the structs with a committed-artifact drift gate, typed Theme documents with shared token resolution, a project-directory loader, and a smoke CLI (`proto <document.json>` — path must end in `.json` —, `proto validate <project-dir>`, `proto schema [--check | path]`).
- **Rust canvas (gpui-kit)** — **MVP implemented**: a read-only project viewer — opens a project directory, shows one tab per board in project order, and renders the active board's placements as rectangles with effective viewports, a theme-resolved background and an optional grid. The full IR node-tree renderer — the same renderer that feeds the exporters, guaranteeing fidelity — remains **planned**.
- **Cloud collaboration** — **planned**: SurrealDB as the source of truth (live queries with diffs, ACID transactions, changefeed for history), with embedded scripts (Rhai — also **planned**) written only by the agent.
- **Exporters** — **planned**: one emitter per target, walking the same IR and generating idiomatic code for each framework.

## Usage

### CLI

`cargo run -- validate examples/hello_tabs_proto` (or `proto <document.json>`, `proto schema`).

### Canvas (GUI)

```sh
cargo run --features gui --bin proto-canvas
```

Opens the canvas window: the **Open** button picks a `project.json`, the project loads and validates (blocking error dialogs on failure), board tabs appear in project order, and the active board renders read-only.

Dev/test entry points:

- `PROTO_CANVAS_PROJECT=<dir>` opens a project directory at startup through the same load/validate path as the Open button (automation cannot operate the native file picker).
- `--features driver` with `GPUI_KIT_DRIVER=stdin` (optionally `GPUI_KIT_DRIVER_SIZE=1400x900`) drives the window from a script — clicks, screenshots, `quit` — for visual verification; requires a debug build. See the gpui-kit driver docs.

### Justfile

Common entry points are collected in the `justfile` (run `just --list`): `just test`, `just test-gui`, `just check`, `just fmt-check`, `just schema-check`, `just validate`, `just describe <path>`, `just canvas` (GUI), `just canvas-open <dir>`.
