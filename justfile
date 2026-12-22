# Proto — common entry points. `just --list` shows all recipes.
# Recipes run from the repository root (the justfile directory).

# Run the default test suite (IR layer; no GUI dependencies).
test:
    cargo test

# Run the full test suite, including the canvas GUI tests and the
# UI integration tests (gated on the `driver` feature, which
# enables gpui-kit's test-support module).
test-gui:
    cargo test --features gui
    cargo test --features driver

# Compile every target under each feature set.
check:
    cargo build
    cargo build --features gui
    cargo build --features driver

# schemas/ir.schema.json is a generated artifact — regenerate and format it with `just schema`; never edit it manually.
# Format all supported files (Rust via cargo fmt; JSON/Markdown/JS/TS via oxfmt).
fmt:
    cargo fmt
    oxfmt .

# Format gates (no writes).
fmt-check:
    cargo fmt --check
    oxfmt --check .

# Regenerate the committed JSON Schema from the structs and format the
# generated artifact with oxfmt. Never edit the schema manually.
schema:
    cargo run --bin proto -- schema schemas/ir.schema.json
    oxfmt schemas/ir.schema.json

# Drift gate: the committed schema must match the generated one.
schema-check:
    cargo run --bin proto -- schema --check

# Validate the example projects with the CLI.
validate:
    cargo run --bin proto -- validate examples/hello_tabs_proto
    cargo run --bin proto -- validate examples/component_catalog_proto
    cargo run --bin proto -- validate examples/layout_gallery_proto
    cargo run --bin proto -- validate examples/image_gallery_proto

# Describe one IR document: just describe path/to/document.json
describe path:
    cargo run --bin proto -- {{path}}

# Run the canvas GUI app.
canvas:
    cargo run --features gui --bin proto-canvas

# Run the canvas GUI with a project directory auto-opened at startup.
canvas-open dir:
    PROTO_CANVAS_PROJECT={{dir}} cargo run --features gui --bin proto-canvas
