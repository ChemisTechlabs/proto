# Chemis Proto

A native design tool written in Rust. Proto renders UI projects directly on a
custom GPU-accelerated canvas — no browser engine, no DOM, no HTML intermediate
step. What you see on the canvas is the actual render output, not a web
approximation of it.

The performance model is deliberate: a closed, typed specification is parsed and
validated once at load time, resolved into render plans by a pure evaluation
layer, and painted by a custom engine that emits scaled geometry at paint time.
There is no runtime interpretation overhead, no layout thrashing, and no
framework tax between the specification and the pixels.

Projects are versioned JSON documents, intended to be exportable to any target
from the same single source of truth.

## Status

Implemented: the versioned IR layer (typed structs, validation, combined JSON
Schema, themes, project loading), a CLI, and a canvas that creates empty
projects and renders board placements and structural frame content read-only.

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

Opens the canvas window: **New Project** creates an empty project from a title
and opens it; **Open** lists projects in the embedded store and offers directory
import. Project boards render read-only. `just canvas-open <dir>` opens a
project directory directly at startup.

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
