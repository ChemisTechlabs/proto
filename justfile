# Proto — common entry points. `just --list` shows all recipes.
# Recipes run from the repository root (the justfile directory).

# Run the headless test suite (IR/storage without GUI or MCP).
test:
    cargo test --no-default-features

# Run the default GUI/MCP suite and the driver integration tests.
test-gui:
    cargo test
    cargo test --features driver

# Check default, headless, and driver combinations without codegen.
check:
    cargo check
    cargo check --no-default-features
    cargo check --features driver

# Remove targets belonging to disposable workspaces, retaining the main target.
clean-workspaces:
    if [ -d .workspaces ]; then find .workspaces -type d \( -name target -o -name 'target-*' \) -prune -exec rm -rf {} +; fi

# Remove the main target and all remaining workspace targets.
clean:
    cargo clean
    just clean-workspaces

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
    cargo run --no-default-features -- schema schemas/ir.schema.json
    oxfmt schemas/ir.schema.json

# Drift gate: the committed schema must match the generated one.
schema-check:
    cargo run --no-default-features -- schema --check

# Validate the example projects with the CLI.
validate:
    cargo run --no-default-features -- validate examples/hello_tabs_proto
    cargo run --no-default-features -- validate examples/component_catalog_proto
    cargo run --no-default-features -- validate examples/layout_gallery_proto
    cargo run --no-default-features -- validate examples/image_gallery_proto

# Describe one IR document: just describe path/to/document.json
describe path:
    cargo run --no-default-features -- {{path}}

# Temporary alias for `cargo run`; the app is the default binary.
canvas:
    cargo run

# Run the canvas GUI with a project directory auto-opened at startup.
canvas-open dir:
    PROTO_CANVAS_PROJECT={{dir}} cargo run
