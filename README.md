# proto

An agentic design tool with its own IR, written in Rust with gpui-kit: instead of generating HTML as an intermediate representation, the core is a versioned UI specification (IR) rendered on a custom canvas and exportable to any target — Flutter/Dart, SwiftUI, Jetpack Compose, React, Vue, Svelte, desktop and native.

## Architecture

- **Versioned IR**: component tree with a closed vocabulary of primitives, declarative layout, token-based styles (DTCG), and events as named callbacks.
- **Rust canvas (gpui-kit)**: the canvas interprets the IR directly, no DOM — the same renderer that feeds the exporters, guaranteeing fidelity.
- **Cloud collaboration**: SurrealDB as the source of truth (live queries with diffs, ACID transactions, changefeed for history), with embedded scripts (Rhai/CEL) written only by the agent.
- **Exporters**: one emitter per target, walking the same IR and generating idiomatic code for each framework.
