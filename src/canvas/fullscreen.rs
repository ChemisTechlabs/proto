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
//! Issue #46 step 2 (fullscreen enters real play mode):
//!
//! - ENTERING fullscreen activates play (preview mode) for the placement
//!   ON THE BOARD — the open path in [`super::CanvasView`] sets the shared
//!   [`super::player::FrameViewStore`] flag before opening the window, so
//!   the board chrome turns to its stop glyph and the board frame's inner
//!   scrollers own scroll gestures. EXITING (Esc) is a ONE-WAY DOOR: play
//!   stays active on the board, no sync-back on exit.
//! - The fullscreen window runs REAL play behavior: it shares the board's
//!   `FrameViewStore` (through an `Rc<RefCell<..>>` clone — the store is
//!   per-project view state, and both windows are on the same thread) and
//!   routes scroll gestures over its OWN scroll registry through the same
//!   single-owner policy as the board ([`super::scroll_router::select_owner`],
//!   via a [`super::ScrollCapture`] capture-phase listener and the same
//!   gesture-start latch). Semantics stay uniform with the board:
//!   play-active = the topmost compatible ranged inner scroller owns the
//!   gesture; play-inactive = no owner (there is no board pan in this
//!   window), so the event propagates untouched — and the paint-only
//!   canvas engine registers no native scroll handlers, so nothing
//!   scrolls. Ctrl/Cmd + wheel selects no owner here either (the board's
//!   zoom precedence has no fullscreen counterpart; fullscreen has no
//!   zoom feature).
//! - The window keeps its OWN scroll registry (hitboxes are window-scoped
//!   — sharing the board window's registry would corrupt the board
//!   router's hit-testing), so inner scroll state starts at (0, 0) for
//!   the fullscreen session and the board window's state is untouched.
//! - The platform fullscreen transition itself (and the native Esc
//!   handling) is platform behavior, not drivable in the headless
//!   harness; the letterbox geometry, the Esc key binding and the scroll
//!   routing are what the tests pin (the window tests live in
//!   `canvas::tests::production_tests` in `mod.rs`, with the other
//!   window tests).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme as _, ColorTokens};
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _,
    Render, ScrollEvent, Styled as _, Window, div, point, px,
};

use super::frame_plan::{FrameScrollEntry, ScrollRegistry};
use super::{ExitFullscreen, LoadedProject, board_canvas, custom_canvas, player, scroll_router};
use crate::Placement;

/// The fullscreen frame view (issue #42): renders one frame placement
/// letterboxed into the window, Esc exits. Issue #46 step 2: entering
/// fullscreen activated play on the board, and this window routes scroll
/// gestures to the frame's inner scrollers while that shared play flag is
/// active ([`FullscreenFrameView::handle_scroll_capture`]).
pub struct FullscreenFrameView {
    /// The project snapshot the frame renders from (cloned at open).
    project: LoadedProject,
    /// Stable board path of the placement (element-id namespacing).
    board_path: String,
    /// The placement to show (carries the viewport/mode overrides).
    placement: Placement,
    /// Issue #46 step 2: the BOARD's per-project play view-state store,
    /// shared by `Rc` clone (GPUI windows live on one thread). Entering
    /// fullscreen set this placement's flag before the window opened;
    /// the scroll router below reads the same flag the board's router
    /// reads, so play state stays consistent across both windows (Esc
    /// never writes back — the door is one-way).
    frame_view: Rc<RefCell<player::FrameViewStore>>,
    /// This window's OWN inner scroll registry (never shared with the
    /// board window — hitboxes are window-scoped).
    scroll_entries: RefCell<HashMap<String, FrameScrollEntry>>,
    /// This window's own owner-hitbox sequence counter.
    owner_counter: Rc<Cell<u64>>,
    /// This window's own shaping cache (issue #61), lent into the canvas
    /// the render builds each frame so shaped lines survive across frames.
    shaping_cache: Rc<RefCell<custom_canvas::ShapingCache>>,
    /// Scroll gesture owner latch (issue #46 step 2): the owner selected
    /// at the first event of a non-zoom scroll gesture, kept fixed for
    /// the whole gesture — the same policy as the board's latch
    /// ([`super::SCROLL_GESTURE_TIMEOUT`] expiry, zero-delta and
    /// zoom-modifier clearing).
    scroll_gesture_owner: Option<scroll_router::ScrollOwner>,
    /// Time of the last scroll event in the current gesture (latch
    /// expiry, see [`super::SCROLL_GESTURE_TIMEOUT`]).
    scroll_gesture_last_instant: Option<std::time::Instant>,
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
    ///
    /// `frame_view` is the board project's SHARED play view-state store
    /// (issue #46 step 2): the open path activated this placement's play
    /// flag before opening the window, and the scroll router reads it at
    /// event time.
    pub fn new(
        project: LoadedProject,
        board_path: String,
        placement: Placement,
        frame_view: Rc<RefCell<player::FrameViewStore>>,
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
            frame_view,
            scroll_entries: RefCell::new(HashMap::new()),
            owner_counter: Rc::new(Cell::new(0)),
            shaping_cache: Rc::new(RefCell::new(custom_canvas::ShapingCache::new())),
            scroll_gesture_owner: None,
            scroll_gesture_last_instant: None,
            focus_handle,
        }
    }

    /// The frame's logical (unscaled) size: the placement's effective
    /// viewport. `None` when the frame reference dangles.
    fn frame_logical_size(&self) -> Option<(f32, f32)> {
        frame_logical_size(&self.project, &self.placement)
    }

    /// Issue #46 step 2: the fullscreen window's scroll router — the
    /// same single-owner policy as the board's
    /// [`super::CanvasView::handle_scroll_capture`], minus the board
    /// paths (no board pan, no zoom feature in this window).
    ///
    /// Every scroll event is hit-tested against THIS window's own scroll
    /// registry (visible regions via the hitboxes the canvas engine
    /// registered at prepaint) and routed through
    /// [`scroll_router::select_owner`] with `board_hovered = false`:
    ///
    /// - play ACTIVE (the shared [`super::player::FrameViewStore`] flag
    ///   this window shares with the board): the topmost hovered inner
    ///   scroller whose overflow axis handles the gesture's primary axis
    ///   AND that has a real scroll range owns the gesture; the delta is
    ///   applied manually to its retained `ScrollHandle` with GPUI's
    ///   native per-axis distribution
    ///   ([`scroll_router::native_axis_delta`]) and clamped
    ///   ([`scroll_router::clamped_offset`]). Returns `true` — the
    ///   [`super::ScrollCapture`] listener stops propagation, so no
    ///   native handler runs (the paint-only engine registers none
    ///   anyway: no double scroll is possible).
    /// - play INACTIVE, an incompatible axis, a zero-range scroller, or
    ///   a Ctrl/Cmd zoom modifier: no owner exists in this window (there
    ///   is no board to fall through to), so the event propagates
    ///   UNTOUCHED (returns `false`) — uniform with the board, where the
    ///   same situations fall through to the board pan.
    ///
    /// Gesture-start latch: like the board, the owner selected at the
    /// first event of a non-zoom gesture is kept fixed for the whole
    /// gesture (content scrolling under the pointer cannot change the
    /// owner mid-gesture); the latch expires after
    /// [`super::SCROLL_GESTURE_TIMEOUT`] of inactivity, on a zero-delta
    /// event, or on a zoom modifier.
    fn handle_scroll_capture(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let zoom_modifier = event.modifiers.control || event.modifiers.platform;
        let delta = event.delta.pixel_delta(window.line_height());
        let (delta_x, delta_y) = (delta.x.as_f32(), delta.y.as_f32());
        let has_delta = delta_x != 0.0 || delta_y != 0.0;
        let now = std::time::Instant::now();

        // Gesture-start latch (same policy as the board's).
        let latch_valid = !zoom_modifier
            && has_delta
            && self.scroll_gesture_owner.is_some()
            && self
                .scroll_gesture_last_instant
                .is_some_and(|t| now.duration_since(t) < super::SCROLL_GESTURE_TIMEOUT);

        // Zero-delta event: the gesture ended. Clear the latch and let
        // the event propagate (no scrolling to apply).
        if !has_delta {
            self.scroll_gesture_owner = None;
            self.scroll_gesture_last_instant = None;
            return false;
        }

        // A zoom modifier clears any scroll latch; with no board in this
        // window the zoom path selects no owner (see below).
        if zoom_modifier {
            self.scroll_gesture_owner = None;
            self.scroll_gesture_last_instant = None;
        }

        // Hit-test this window's own registry (skipped while the latch
        // is valid). Every entry belongs to this one placement; the play
        // gate reads the SHARED store at event time.
        let hovered_inners: Vec<scroll_router::InnerCandidate> = if latch_valid {
            Vec::new()
        } else {
            let registry = self.scroll_entries.borrow();
            let view_states = self.frame_view.borrow();
            let mut hovered = Vec::new();
            for (key, entry) in registry.iter() {
                let entry_state = entry.owner.borrow();
                if let Some(hitbox) = &entry_state.hitbox
                    && hitbox.is_hovered_at(event.position, window)
                {
                    let max = entry.effective_max_offset();
                    let play_active = view_states.is_play_active(&player::placement_key(
                        &entry.board_path,
                        &entry.placement_id,
                    ));
                    hovered.push(scroll_router::InnerCandidate {
                        key: key.clone(),
                        sequence: entry_state.sequence,
                        mode: entry.mode,
                        max_offset: (max.x.as_f32(), max.y.as_f32()),
                        play_active,
                    });
                }
            }
            hovered
        };

        // Determine the owner: from the latch when valid, otherwise from
        // fresh hit-testing. `board_hovered` is always false — this
        // window has no board scroll area, so with no capturing inner
        // scroller `select_owner` returns `None` and the event propagates
        // untouched (the fullscreen fall-through).
        let owner = if latch_valid {
            self.scroll_gesture_owner.clone()
        } else {
            let selected = scroll_router::select_owner(
                zoom_modifier,
                false,
                &hovered_inners,
                delta_x,
                delta_y,
            );
            if !zoom_modifier {
                self.scroll_gesture_owner = selected.clone();
                self.scroll_gesture_last_instant = Some(now);
            }
            selected
        };

        // Keep the latch alive across continuous trackpad events.
        if !zoom_modifier && self.scroll_gesture_owner.is_some() {
            self.scroll_gesture_last_instant = Some(now);
        }

        let Some(scroll_router::ScrollOwner::Inner(key)) = owner else {
            // No owner (play inactive, incompatible axis, zero range,
            // zoom modifier, or pointer over the letterbox bars):
            // propagate untouched. `ScrollOwner::Board` is unreachable
            // here (board_hovered is always false).
            return false;
        };

        // Apply the delta manually to the selected owner's retained
        // handle — GPUI's native per-axis distribution, clamped to the
        // entry's effective max offset (the same phase-2 as the board's
        // router, inner-owner arm).
        let entry = self.scroll_entries.borrow().get(&key).map(|entry| {
            (
                entry.handle.clone(),
                entry.mode,
                entry.effective_max_offset(),
            )
        });
        let Some((handle, mode, max)) = entry else {
            // The registry entry vanished mid-gesture: consume without
            // scrolling (same defensive arm as the board's router).
            return true;
        };
        let (dx, dy) = scroll_router::native_axis_delta(mode, delta_x, delta_y);
        let offset = handle.offset();
        let (current_x, current_y) = (offset.x.as_f32(), offset.y.as_f32());
        let (max_x, max_y) = (max.x.as_f32(), max.y.as_f32());
        let (nx, ny) =
            scroll_router::clamped_offset((current_x, current_y), (dx, dy), (max_x, max_y));
        handle.set_offset(point(px(nx), px(ny)));
        // Notify only when the clamped offset actually changed (issue #60
        // dedupe): the notify schedules the frame whose prepaint applies
        // the offset (the paint engine reads the handle at prepaint).
        // These inner scrollers use gpui-base Scrollbar elements whose
        // show-on-scroll is detected during their own prepaint and still
        // works because real offset changes still notify.
        if scroll_router::offset_effectively_changed(
            (current_x, current_y),
            (nx, ny),
            (max_x, max_y),
        ) {
            cx.notify();
        }
        true
    }

    /// Test helper: access this window's own inner scroll registry
    /// (issue #46 step 2 window tests read the retained handles and the
    /// published scroller metrics through it).
    #[cfg(test)]
    pub(crate) fn test_scroll_entries(&self) -> &RefCell<HashMap<String, FrameScrollEntry>> {
        &self.scroll_entries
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
                &self.shaping_cache,
            )
        };
        if let Some(canvas) = content {
            // Issue #46 step 2: route scroll gestures through the same
            // single-owner policy as the board. `ScrollCapture`
            // registers a capture-phase scroll listener on THIS window
            // at paint; events the router handled (a play-active inner
            // scroller owns the gesture) stop propagation, everything
            // else (play inactive, letterbox bars, zoom modifier)
            // propagates untouched.
            let weak_view = cx.weak_entity();
            let canvas = super::ScrollCapture::new(canvas, move |event, window, cx| {
                weak_view
                    .update(cx, |view, cx| view.handle_scroll_capture(event, window, cx))
                    .unwrap_or(false)
            });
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
