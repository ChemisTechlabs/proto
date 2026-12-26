# Chemis Proto

Native design tool written in Rust. Proto renders UI projects directly on custom
GPU-accelerated canvas — no browser engine, no DOM, no HTML intermediate step.
What you see on canvas is actual render output, not web approximation.

Performance model is deliberate: closed, typed specification parsed and
validated once at load time, resolved into render plans by pure evaluation
layer, and painted by custom engine emitting scaled geometry at paint time. No
runtime interpretation overhead, no layout thrashing, and no framework tax
between specification and pixels.

Projects are versioned JSON documents, intended to be exportable to any target
from same single source of truth.

## Status

Implemented: versioned IR layer (typed structs, validation, combined JSON
Schema, themes, project loading), CLI, and canvas that creates empty projects
and renders board placements and structural frame content read-only.

Planned: full IR node-tree renderer (component instances, images, interactive
primitives), cloud collaboration, embedded scripting, and exporters.

Normative IR specification: [docs/](docs/README.md). Change history:
[CHANGELOG.md](CHANGELOG.md).

## Build and run

Requires Rust toolchain. Common entry points in `justfile` (run `just --list`).

### Run

Single binary (`src/main.rs`). Default features include `gui` and, through
`gui`, `mcp`.

```sh
cargo run                                       # no args: open the canvas app window
cargo run -- validate examples/hello_tabs_proto # headless subcommand, same binary
cargo run -- <document.json>                    # parse and describe a single IR document
cargo run -- schema                             # print the combined JSON Schema
```

Canvas window: **New Project** creates an empty project from a title and opens
it; **Open** lists projects in embedded store and offers directory import.
Project boards render read-only. `just canvas-open <dir>` opens a project
directory directly at startup.

`cargo run --no-default-features -- <subcommand>` builds a dependency-light
headless binary (no GUI, no MCP); with no arguments it exits with an error
instead of opening a window.

### Development

- `just test` / `just test-gui` — run the headless suite / the default GUI+MCP
  and driver suites.
- `just check` — check default, headless, and driver combinations without
  codegen.
- `just schema` — regenerate `schemas/ir.schema.json` from structs; schema is
  generated artifact, never edited manually.
- `just fmt` / `just fmt-check` — format / verify formatting of all supported
  files.
- `just validate` — validate example projects with the CLI.

## Contributing

Read [AGENTS.md](AGENTS.md) for project rules and [AI_POLICY.md](AI_POLICY.md)
for AI contribution policy before changing anything in this repository. Tasks
and work items tracked in
[issue tracker](https://github.com/ChemisTechlabs/proto/issues).
