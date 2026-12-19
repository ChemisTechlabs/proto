//! `proto-canvas` — GUI binary of the canvas MVP.
//!
//! Opens the canvas window with a [`TitleBar`] titled "Proto". The target is
//! gated by `required-features = ["gui"]` in Cargo.toml, so default builds
//! never compile GUI code. Do not run casually: it opens a window on the
//! host machine.
//!
//! Dev/test entry points:
//!
//! - `PROTO_CANVAS_PROJECT=<dir>` opens the project directory at startup
//!   through the same load/validate path as the Open button (the gpui-kit
//!   driver cannot operate the native file picker).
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
