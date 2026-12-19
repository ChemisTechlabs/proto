# proto

An agentic design tool with its own IR, written in Rust with gpui-kit: instead of generating HTML as an intermediate representation, the core is a versioned UI specification (IR) rendered on a custom canvas and exportable to any target — Flutter/Dart, SwiftUI, Jetpack Compose, React, Vue, Svelte, desktop and native.

Status: the **IR layer is implemented**; the canvas renderer, cloud collaboration, Rhai scripting and exporters are **planned** (marked per bullet below).

## Architecture

- **Versioned IR** — **implemented**: component tree with a closed vocabulary of primitives, declarative layout, token-based styles (DTCG), and events as named callbacks. Implemented today: the typed structs, a validator with Error/Warning severity, the combined JSON Schema generated from the structs with a committed-artifact drift gate, typed Theme documents with shared token resolution, a project-directory loader, and a smoke CLI (`proto <document.json>` — path must end in `.json` —, `proto validate <project-dir>`, `proto schema [--check | path]`).
- **Rust canvas (gpui-kit)** — **planned**: the canvas interprets the IR directly, no DOM — the same renderer that feeds the exporters, guaranteeing fidelity.
- **Cloud collaboration** — **planned**: SurrealDB as the source of truth (live queries with diffs, ACID transactions, changefeed for history), with embedded scripts (Rhai — also **planned**) written only by the agent.
- **Exporters** — **planned**: one emitter per target, walking the same IR and generating idiomatic code for each framework.
