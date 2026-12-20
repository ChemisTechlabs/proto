# proto

An agentic design tool with its own IR, written in Rust with gpui-kit: instead of generating HTML as an intermediate representation, the core is a versioned UI specification (IR) rendered on a custom canvas and exportable to any target — Flutter/Dart, SwiftUI, Jetpack Compose, React, Vue, Svelte, desktop and native.

Status: the **IR layer and a read-only canvas with structural frame rendering are implemented**; the full IR node-tree renderer (component instances, images, interactive primitives), cloud collaboration, Rhai scripting and exporters are **planned** (marked per bullet below).

## Architecture

- **Versioned IR** — **implemented**: component tree with a closed vocabulary of primitives, declarative layout, token-based styles (DTCG), and events as named callbacks. Implemented today: the typed structs, a validator with Error/Warning severity, the combined JSON Schema generated from the structs with a committed-artifact drift gate, typed Theme documents with shared token resolution, a project-directory loader, and a smoke CLI (`proto <document.json>` — path must end in `.json` —, `proto validate <project-dir>`, `proto schema [--check | path]`).
- **Rust canvas (gpui-kit)** — **structural rendering implemented**: a read-only project viewer — opens a project directory, shows one tab per board in project order, and renders the active board on a canvas: unresolved placements as rectangles with effective viewports and labels, resolved placements rendering the frame's IR node tree as real content (page/container/text nodes, row/column/grid/stack/wrap layouts, exact fixed/fill/hug sizing, spacing, alignment, stack anchors (center and parent corner), scrolling with clipping and scrollbars, resolved styles and stable element ids), a semantic app-chrome background and an optional grid. The full IR node-tree renderer — the same renderer that feeds the exporters, guaranteeing fidelity — remains **planned** (component instances, images/overlays, interactive primitives).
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

Resolved placements **render the frame's structural content** (wave 9): a pure evaluation/presentation layer (`src/canvas/eval.rs`, `eval_nodes.rs`, `presentation.rs`, `diagnostics.rs`) resolves the IR theme/mode, classes and local styles, tokens, repeats and visibility into diagnostics-carrying render plans, and `src/canvas/frame_render.rs` emits them as GPUI elements — `page`/`container`/`text` nodes with row, column, grid, stack and wrap layouts; exact fixed/fill/hug sizing with min/max (flex shrinking is disabled, so overflowing content clips or scrolls instead of collapsing); gap/padding/margin, align/justify and stack anchors (center and parent corner — any other anchor is identified and falls back to center; sibling anchoring is not implemented); scroll none/vertical/horizontal/both with clipping and the resolved `style.scrollbar` composite (or a default hover scrollbar matching `auto`); real two-stop linear gradients with in-range stop positions (other stop counts or out-of-range positions keep the identified first-stop fallback — declared positions are never clamped); uncolored text rendering in the theme's `color.on-surface` token or the fixed `#6b7280` fallback; and stable element ids namespaced by project generation + board path + placement id with a length-prefixed injective encoding, so inner scroll state is preserved per board across tab switches and reset on a successful project open. Unsupported or unresolved nodes produce an identified diagnostic and an explicit fallback — never a panic and never a silent rectangle. The `examples/layout_gallery_proto` fixture covers wrap, grid (including a hidden child that consumes no cell), stack (center and parent anchors), scrollbar, gradients, styles and the no-inheritance rule. Single-owner scroll routing (Wave A2) is implemented: each scroll gesture has exactly one owner, chosen by visible hit-testing (GPUI hit boxes respect ancestor clipping and paint order) — Ctrl/Cmd + wheel keeps board zoom precedence, otherwise the topmost inner frame scroller under the pointer wins, otherwise the board owns the gesture (board background and non-scrolling frame content); events outside the board viewport propagate untouched. Component expansion (wave 11), interactive primitives (wave 12) and images/overlays (wave 13) remain planned.

The app chrome (root and empty-state surfaces, title bar and tab surroundings, dialogs, board viewport surround, board canvas content background, editor-owned grid, placement outlines and labels, unresolved indicators) **follows the system appearance automatically** — light or dark, with no manual control and no persistence — through GPUI Component semantic tokens, chosen contrast-aware against the actual IR content so labels, borders and the restrained grid stay legible over any IR fill. The IR no longer carries a board background: the canvas content background is the semantic `background` token. IR-derived content colors (placement surface fills and the rendered frame content) stay controlled by the project's IR theme/mode and do not switch with the system appearance; only the board canvas content background and grid moved to semantic app chrome. The editor-owned fallback color is documented in `src/canvas/board_canvas.rs`.

The canvas supports **keyboard zoom** (wave 6): click the canvas to focus it, then `Cmd/Ctrl + =` (or `Cmd/Ctrl + Shift + =`) zooms in, `Cmd/Ctrl + -` zooms out, `Cmd/Ctrl + 0` resets to 100%, and `Cmd/Ctrl + Shift + 0` fits the content to the viewport. Zoom is canvas-only — the title bar, tabs, dialogs and all app chrome stay at fixed scale; the global theme font size is never touched. Zoom scale is clamped to 25–400% with a named stop list for deterministic keyboard steps, and zoom preserves the viewport center where geometry permits.

The canvas also supports **mouse and trackpad gestures** (wave 7): `Ctrl/Cmd + mouse wheel` zooms at the cursor position; unmodified wheel/two-finger scrolling is routed to a single owner by a capture-phase listener (Wave A2) — the topmost inner frame scroller under the pointer (visible hit-testing), else the board — and applied to that owner's scroll handle with GPUI's native per-axis behavior, so no gesture scrolls two containers at once and the board does not move at an inner scroller's limit; **trackpad pinch** zooms at the pinch center (positive delta zooms in, negative out, clamped to 25–400%); **Space + left-drag** and **middle-button drag** pan the active board (ordinary left-drag without Space does not pan). Pan tracking continues even when the pointer leaves the canvas region, and a stuck-state detector clears the pan if the button is no longer pressed or focus is lost. Wheel and pinch work from pointer position without stealing keyboard focus; Space+drag requires the canvas focus/key context. Viewport state is per board (keyed by stable board path), preserved when switching tabs and reset when another project is opened. Placement geometry, content bounds and grid spacing scale with zoom; label text keeps the theme font size and 1px borders/grid lines stay hairlines at every zoom so labels remain legible at 25%, 100% and 400%. The pure viewport model lives in `src/canvas/viewport.rs` and is independent of GPUI.

Dev/test entry points:

- `PROTO_CANVAS_PROJECT=<dir>` opens a project directory at startup through the same load/validate path as the Open button (automation cannot operate the native file picker).
- `--features driver` with `GPUI_KIT_DRIVER=stdin` (optionally `GPUI_KIT_DRIVER_SIZE=1400x900`) drives the window from a script — clicks, screenshots, `quit` — for visual verification; requires a debug build. See the gpui-kit driver docs.

### Justfile

Common entry points are collected in the `justfile` (run `just --list`): `just test`, `just test-gui`, `just check`, `just fmt-check`, `just schema` / `just schema-check`, `just validate`, `just describe <path>`, `just canvas` (GUI), `just canvas-open <dir>`.

`just schema` regenerates `schemas/ir.schema.json` from the structs and formats the generated artifact with `oxfmt`; the schema is never edited manually.
