//! `proto-canvas` — GUI binary of the canvas MVP.
//!
//! Opens the canvas window with a [`TitleBar`] titled "Proto". The target is
//! gated by `required-features = ["gui"]` in Cargo.toml, so default builds
//! never compile GUI code. Do not run casually: it opens a window on the
//! host machine.
//!
//! Dev/test entry points:
//!
//! - The **Open** button (or `Cmd/Ctrl+O`) lists the projects stored in the
//!   embedded SurrealDB store and opens one from the database; "Import from
//!   directory…" keeps the native file picker for filesystem projects.
//! - The **New Project** button asks for a title, creates an empty project
//!   through the shared `Store::create_project` path, and opens its default
//!   Main board. The canvas stays read-only apart from creation.
//! - `PROTO_CANVAS_PROJECT=<dir>` ingests the project directory into the
//!   store at startup and opens it from the database through the same path
//!   as the picker (the gpui-kit driver cannot operate the native picker).
//! - `PROTO_CANVAS_DB=<dir>` overrides the store directory (default: the
//!   platform app-data directory under `proto/proto-db`, falling back to
//!   `./data/proto-db`, matching `surrealkit.toml`).
//! - When the store opens, the in-process MCP server (the `mcp` feature,
//!   implied by `gui`) starts alongside it, sharing the same store —
//!   `PROTO_MCP=0` disables it, `PROTO_MCP_PORT` overrides the default port
//!   8765. Agents connect at `http://127.0.0.1:<port>/mcp`; see `proto::mcp`.
//! - `GPUI_KIT_DRIVER=stdin` with `--features driver` drives the window from
//!   a script (clicks, screenshots, `quit`); see the gpui-kit driver docs.

// Explicit imports, not `use gpui_kit::*`: the kit re-exports a `test` attribute
// macro that would shadow the builtin `#[test]` in this file's test module.
use gpui_kit::{AppContext, TaskExt, application, assets, init, open_window};
use proto::canvas::{CanvasView, window_options};

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);

        open_window(window_options(), cx, |window, cx| {
            cx.new(|cx| CanvasView::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use proto::canvas::APP_TITLE;

    use super::window_options;

    #[test]
    fn bootstrap_uses_the_custom_title_bar_window_options() {
        // Guard against the bootstrap silently falling back to
        // `WindowOptions::default()`, which carries no titlebar config.
        let options = window_options();
        assert!(options.app_owns_titlebar_drag);
        let titlebar = options.titlebar.expect("titlebar options");
        assert!(titlebar.appears_transparent);
        assert_eq!(titlebar.title.as_ref().map(|t| t.as_str()), Some(APP_TITLE));
    }
}
