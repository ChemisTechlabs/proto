//! Native fullscreen frame window (issue #42): the frame player
//! chrome's fullscreen button opens a platform fullscreen window that
//! shows ONLY the frame — like a video player or slides presentation.
//! The frame keeps its aspect ratio and fills the window up to the
//! largest side (letterboxed on the other axis, centered); Esc exits
//! (the platform also handles its native fullscreen exit).
//!
//! The geometry is the pure [`super::player::letterbox_fit`] (unit-tested
//! without a window); this view wires it into a window. The frame content
//! is built through the same evaluation/planning/paint pipeline as the
//! board canvas ([`super::custom_canvas::prototype_frame_content`]) at the
//! letterbox scale.
//!
//! Scope limits (documented, issue #42):
//!
//! - The fullscreen window has NO scroll router yet: inner scrollers
//!   render at their session-initial offsets and do not capture scroll
//!   gestures there. The window keeps its OWN scroll registry (hitboxes
//!   are window-scoped — sharing the board window's registry would
//!   corrupt the board router's hit-testing), so inner scroll state
//!   starts at (0, 0) for the fullscreen session and the board window's
//!   state is untouched.
//! - The platform fullscreen transition itself (and the native Esc
//!   handling) is platform behavior, not drivable in the headless
//!   harness; the letterbox geometry and the Esc key binding are what
//!   the tests pin.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, ColorTokens};
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _,
    Render, Styled as _, Window, div, px,
};

use super::frame_plan::{FrameScrollEntry, ScrollRegistry};
use super::{ExitFullscreen, LoadedProject, board_canvas, custom_canvas, player};
use crate::Placement;

/// The fullscreen frame view (issue #42): renders one frame placement
/// letterboxed into the window, Esc exits.
pub struct FullscreenFrameView {
    /// The project snapshot the frame renders from (cloned at open).
    project: LoadedProject,
    /// Stable board path of the placement (element-id namespacing).
    board_path: String,
    /// The placement to show (carries the viewport/mode overrides).
    placement: Placement,
    /// This window's OWN inner scroll registry (never shared with the
    /// board window — hitboxes are window-scoped).
    scroll_entries: RefCell<HashMap<String, FrameScrollEntry>>,
    /// This window's own owner-hitbox sequence counter.
    owner_counter: Rc<Cell<u64>>,
    /// Focus handle of the root element. GPUI dispatches key-bound
    /// actions UP from the focused node, so the fullscreen window must
    /// own focus for Esc to reach the root's [`ExitFullscreen`] handler
    /// (with no focus the dispatch starts at the window tree root, above
    /// this view). Grabbing focus on open is also the correct modal
    /// preview behavior.
    focus_handle: FocusHandle,
}

impl FullscreenFrameView {
    /// Create the view, bind Esc to [`ExitFullscreen`] (window-global
    /// binding: the fullscreen window holds nothing else that consumes
    /// Esc), and grab focus so the binding's action reaches the root
    /// element's handler. The handler lives on the root element
    /// ([`Render::render`]) and closes the window.
    pub fn new(
        project: LoadedProject,
        board_path: String,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.bind_keys([KeyBinding::new("escape", ExitFullscreen, None)]);
        let focus_handle = cx.focus_handle().tab_stop(true);
        focus_handle.focus(window, cx);
        Self {
            project,
            board_path,
            placement,
            scroll_entries: RefCell::new(HashMap::new()),
            owner_counter: Rc::new(Cell::new(0)),
            focus_handle,
        }
    }

    /// The frame's logical (unscaled) size: the placement's effective
    /// viewport. `None` when the frame reference dangles.
    fn frame_logical_size(&self) -> Option<(f32, f32)> {
        frame_logical_size(&self.project, &self.placement)
    }
}

/// The frame's logical (unscaled) size for one placement: the
/// placement's effective viewport ([`board_canvas::effective_viewport`]
/// — the placement's own `viewport` override when present, else the
/// frame's). `None` when the frame reference dangles. Free function so
/// the unit tests exercise it without constructing the view (which
/// needs a window for key binding and focus).
fn frame_logical_size(project: &LoadedProject, placement: &Placement) -> Option<(f32, f32)> {
    let frame = project
        .workspace
        .frames
        .iter()
        .find(|(path, _)| path == &placement.frame)
        .map(|(_, frame)| frame)?;
    let (w, h) = board_canvas::effective_viewport(placement, frame).size();
    Some((w as f32, h as f32))
}

impl Render for FullscreenFrameView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors: ColorTokens = cx.theme().semantic_tokens().colors;
        let viewport = window.viewport_size();
        let (win_w, win_h) = (viewport.width.as_f32(), viewport.height.as_f32());

        let mut root = div()
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(colors.background)
            // Esc exits the fullscreen window (the platform's native
            // fullscreen exit also applies).
            .on_action(cx.listener(|_, _: &ExitFullscreen, window, _cx| {
                window.remove_window();
            }));

        let Some((fw, fh)) = self.frame_logical_size() else {
            // Dangling frame reference: an identified fallback label,
            // never a panic (the board canvas shows the same class of
            // fallback for unresolved placements).
            return root.child(
                div()
                    .flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(Label::new(format!(
                        "unresolved frame: {}",
                        self.placement.frame
                    ))),
            );
        };

        // Fit the largest side, letterbox the other, centered.
        let geo = player::letterbox_fit(fw, fh, win_w, win_h);
        let content = {
            let mut entries = self.scroll_entries.borrow_mut();
            let mut registry = ScrollRegistry {
                entries: &mut entries,
                board_path: &self.board_path,
                owner_counter: self.owner_counter.clone(),
            };
            custom_canvas::prototype_frame_content(
                &self.project,
                &self.board_path,
                &self.placement,
                geo.scale,
                &colors,
                &mut registry,
            )
        };
        if let Some(canvas) = content {
            root = root.child(
                div()
                    .absolute()
                    .left(px(geo.x))
                    .top(px(geo.y))
                    .w(px(geo.width))
                    .h(px(geo.height))
                    .child(canvas),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ThemeSet, load_project};
    use std::path::Path;

    /// The example project plus one of its placements, without a window
    /// (the view itself needs a window for key binding and focus, so the
    /// unit tests exercise the free functions the render path calls).
    fn project_and_placement(
        project_name: &str,
        board_path: &str,
        placement_id: &str,
    ) -> (LoadedProject, Placement) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(project_name);
        let workspace = load_project(&dir).expect("load example project");
        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
        let placement = workspace
            .boards
            .iter()
            .find(|(path, _)| path == board_path)
            .and_then(|(_, board)| {
                board
                    .frames
                    .iter()
                    .find(|placement| placement.id == placement_id)
            })
            .expect("placement exists")
            .clone();
        (
            LoadedProject {
                workspace,
                themes,
                source_dir: Some(dir),
            },
            placement,
        )
    }

    #[test]
    fn frame_logical_size_uses_the_effective_viewport() {
        // hello-mobile places hello.frame.json at its 390x844 viewport.
        let (project, placement) =
            project_and_placement("hello_tabs_proto", "hello.board.json", "hello-mobile");
        assert_eq!(
            frame_logical_size(&project, &placement),
            Some((390.0, 844.0))
        );
        let (project, placement) =
            project_and_placement("hello_tabs_proto", "hello.board.json", "hello-watch");
        assert_eq!(
            frame_logical_size(&project, &placement),
            Some((396.0, 484.0))
        );
    }

    #[test]
    fn frame_logical_size_is_none_for_a_dangling_reference() {
        let (project, mut placement) =
            project_and_placement("hello_tabs_proto", "hello.board.json", "hello-mobile");
        placement.frame = "frames/missing.frame.json".to_string();
        assert_eq!(frame_logical_size(&project, &placement), None);
    }

    #[test]
    fn fullscreen_geometry_matches_the_pure_letterbox_fit() {
        // The view's geometry contract, pinned against the pure function
        // the render path calls: a 390x844 frame in a 1440x900 window
        // fits by height (scale ~1.066), letterboxing the width.
        let (project, placement) =
            project_and_placement("hello_tabs_proto", "hello.board.json", "hello-mobile");
        let (fw, fh) = frame_logical_size(&project, &placement).expect("frame resolves");
        let geo = player::letterbox_fit(fw, fh, 1440.0, 900.0);
        assert!((geo.height - 900.0).abs() < 0.01, "height fills");
        assert!(geo.width < 1440.0, "width letterboxes");
        assert!(
            (geo.x - (1440.0 - geo.width) / 2.0).abs() < 0.001,
            "centered"
        );
        assert!(geo.y.abs() < 0.001);
        assert!(
            (geo.width / geo.height - fw / fh).abs() < 0.001,
            "aspect kept"
        );
    }
}
