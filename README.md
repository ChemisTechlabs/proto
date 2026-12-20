# Chemis Proto

A design tool written in Rust with gpui-kit. Instead of generating HTML as an
intermediate representation, the core of proto is a versioned UI specification
(IR): a project is a set of JSON documents describing boards, frames, components
and token-based styles, rendered on a custom canvas and intended to be
exportable to any target — Flutter/Dart, SwiftUI, Jetpack Compose, React, Vue,
Svelte, desktop and native.

## Status

Implemented: the versioned IR layer (typed structs, validation, combined JSON
Schema, themes, project loading), a CLI, and a read-only canvas that renders
board placements and structural frame content.

Planned: the full IR node-tree renderer (component instances, images,
interactive primitives), cloud collaboration, embedded scripting, and exporters.

The normative IR specification lives in [docs/](docs/README.md); the history of
changes lives in [CHANGELOG.md](CHANGELOG.md).

## Build and run

Requires a Rust toolchain. Common entry points are collected in the `justfile`
(run `just --list`).

### CLI

```sh
cargo run -- validate examples/hello_tabs_proto   # validate a project directory
cargo run -- <document.json>                      # parse and describe a single IR document
cargo run -- schema                               # print the combined JSON Schema
```

### Canvas (GUI)

```sh
cargo run --features gui --bin proto-canvas
```

Opens the canvas window: the **Open** button picks a `project.json`, and the
project's boards render read-only, one tab per board. `just canvas-open <dir>`
opens a project directory directly at startup.

### Development

- `just test` / `just test-gui` — run the test suites (IR layer / full suite
  including GUI).
- `just check` — compile every target under each feature set.
- `just schema` — regenerate `schemas/ir.schema.json` from the structs; the
  schema is a generated artifact, never edited manually.
- `just fmt` / `just fmt-check` — format / verify formatting of all supported
  files.
- `just validate` — validate the example projects with the CLI.

## Contributing

Read [AGENTS.md](AGENTS.md) for the project rules and
[AI_POLICY.md](AI_POLICY.md) for the AI contribution policy before changing
anything in this repository. Tasks and work items are tracked in the
[Proto GitHub Project](https://github.com/orgs/ChemisTechlabs/projects/8).
