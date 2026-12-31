//! Canvas MVP: open project flow (wave 1) and board tabs (wave 2).
//!
//! Module root for the canvas renderer that interprets the IR directly
//! on top of gpui-kit (no DOM). Wave 1 adds the "Open project" flow:
//! the [`TitleBar`] carries an "Open" button that opens a native file
//! picker for a `project.json`; the picked file's parent directory is
//! loaded through [`proto::load_project`], validated through
//! [`proto::validate_workspace`], and stored in the root view state on
//! full success. Load errors, Error-severity validation findings, and
//! theme-set construction failures surface as alert dialogs; the current
//! state stays untouched. Picker cancel is a no-op.
//!
//! Wave 2 adds a [`TabBar`] directly below the [`TitleBar`] with one tab
//! per board of the open project, in `workspace.boards` order. Tab labels
//! come from the board's `meta.title`, falling back to `meta.id`. The
//! active-tab state lives in [`CanvasView`] through the pure
//! [`BoardTabs`] structure.
//!
//! Wave 3 ([`board_canvas`]) replaces the wave-2 placeholder with the real
//! board canvas: the active board renders in a scrollable container with
//! each placement as a positioned rectangle (effective viewport size and
//! label), on an editor-owned semantic background. The canvas is read-only.
//!
//! Wave 4 (verification) adds two dev/test affordances and one fix: the
//! [`AUTO_OPEN_ENV`] environment variable opens a project directory at
//! startup through the same [`try_open_project`] path as the picker (the
//! gpui-kit driver cannot operate the native file picker), and a platform
//! error opening the picker now surfaces an alert dialog instead of being
//! silently dropped. The post-pick decision logic ([`try_open_project`]),
//! the picker-result classification ([`classify_picker_outcome`]) and the
//! tab state ([`BoardTabs`]) are pure — no display, no picker — so they are
//! unit-tested without a window. The native picker and dialogs themselves
//! stay untested.
//!
//! Wave 5 makes the app chrome follow the system appearance: no manual
//! Light/Dark control and no persistence. [`CanvasView::new`] syncs the
//! gpui-component theme with the window appearance once at construction
//! ([`Theme::sync_system_appearance`]) and registers a window-appearance
//! observer ([`Context::observe_window_appearance`]) whose [`Subscription`]
//! is retained in the view for its lifetime; every appearance change
//! re-syncs the theme and refreshes the window. All chrome colors — the
//! root and empty-state surfaces, the TitleBar/tab surroundings and dialogs
//! (component-owned), the board viewport surround, the board canvas content
//! background, and the placement outlines/labels
//! and unresolved indicators — read GPUI Component semantic tokens from
//! `cx.theme()`. Because IR fills are independent of the app theme, the board
//! canvas chooses that chrome contrast-aware against the actual IR content
//! ([`board_canvas`]'s [`placement_chrome`]): labels sit on
//! opaque semantic chips, borders and unresolved indicators pick tokens that
//! contrast with the fill. IR-derived content colors
//! (placement surface fills and the rendered frame content) stay controlled
//! by the project IR theme/mode and never switch with the system
//! appearance; only the board canvas content background moved to
//! semantic app chrome. The editor-owned fallback color is documented
//! separately in [`board_canvas`].
//!
//! Wave 6 adds canvas-only keyboard zoom. The pure viewport model
//! ([`viewport`]) holds a per-board zoom scale clamped to 10–400% with a
//! named stop list for deterministic keyboard steps, anchor-preserving
//! zoom math, coordinate conversion and fit-to-content. The canvas view
//! owns a [`ViewportStore`] keyed by stable board path (preserved across
//! tab switches, reset on a new project open; failed opens leave state
//! untouched), a [`FocusHandle`] and a [`ScrollHandle`]. The canvas region
//! carries a `key_context` and `on_action` handlers for `ZoomIn`
//! (Cmd/Ctrl+= or Cmd/Ctrl+Shift+=), `ZoomOut` (Cmd/Ctrl+-),
//! `ZoomReset` (Cmd/Ctrl+0) and `ZoomFit` (Cmd/Ctrl+Shift+0); clicking the
//! canvas focuses it and a semantic ring shows focus. Only board geometry
//! scales — title bar, tabs, dialogs and all app chrome stay at fixed
//! scale; the global theme font size is never touched. Label text keeps
//! the theme font size and 1px borders stay hairlines at every
//! zoom (policy documented in [`board_canvas`]).
//!
//! Wave 7 adds mouse and trackpad gestures. Ctrl/Cmd + mouse wheel zooms
//! at the cursor via a [`ScrollCapture`] custom element that intercepts
//! the event in the capture phase (before the scroll area's native
//! handler). Trackpad pinch zooms at the pinch center via `on_pinch`, with a
//! [`PINCH_SCROLL_SUPPRESS_WINDOW`] guard that suppresses the duplicate
//! Ctrl+ScrollEvent some platforms emit for the same physical pinch,
//! preventing double zoom. Space+left-drag and middle-button drag pan the
//! active board; ordinary left-drag without Space does not pan. Pan
//! tracking uses `on_mouse_move`/`on_mouse_up` on the root div (always
//! hovered) so the drag continues even when the pointer leaves the canvas,
//! and a stuck-state detector clears the pan if the button is no longer
//! pressed. All gesture math lives in the pure [`viewport`] module:
//! [`Viewport::anchor_preserving_offset_at`] for arbitrary-anchor zoom,
//! [`Viewport::wheel_zoom_scale_lines`]/[`wheel_zoom_scale_pixels`] for
//! wheel delta-to-scale, [`Viewport::pinch_zoom_scale`] for pinch, and
//! [`Viewport::pan_offset`] for pan deltas.
//!
//! Wave A2 turns the same [`ScrollCapture`] capture listener into the
//! single-owner scroll router ([`scroll_router`]): every scroll gesture is
//! routed to exactly one owner. The owner is selected at the gesture's
//! first event by VISIBLE hit-testing — Ctrl/Cmd + wheel keeps board zoom
//! precedence, otherwise the topmost inner frame scroller whose visible
//! region (GPUI hit boxes: bounds ∩ ancestor clip masks, paint order and
//! occlusion, registered at prepaint by [`OwnerHitbox`]) contains the
//! pointer AND whose overflow axis can handle the gesture's primary axis
//! wins (single-axis scrollers are skipped when the primary axis is
//! orthogonal: vertical-only scrollers do not capture horizontal board
//! pans), otherwise the board owns the gesture (board background and
//! non-scrolling frame content). A gesture-start latch keeps that owner
//! fixed for the whole gesture: content moving under the pointer (board
//! pan or inner scroll) cannot change the owner mid-gesture. The latch
//! expires after [`SCROLL_GESTURE_TIMEOUT`] of inactivity, on a zero-delta
//! event, on a zoom modifier, or when gesture state is cleared. The delta
//! is applied manually to the owner's `ScrollHandle`, so no native scroll
//! handler runs for a routed event: no inner+outer double scrolling and no
//! board movement at an inner scroller's limit. Inner scrollers receive
//! GPUI's native per-axis distribution (behavior-identical to native
//! scrolling); the board instead pans TRANSVERSALLY — a diagonal trackpad
//! scroll moves it on both axes concurrently by the full delta vector
//! (clamped per axis), not on the primary axis alone. Where nothing visible is under the pointer
//! (app chrome) the event propagates untouched. Owner selection is pure
//! and unit-tested in [`scroll_router`]; the registry entries carry the
//! overflow axis, owning board path and shared hitbox state so
//! clipped-away or lower-z-order scrollers cannot capture points and
//! inactive boards' stale state cannot win after a tab switch.
//!
//! Wave 8 adds the pure renderer-foundation seam for the future IR
//! node-tree renderer: static evaluation ([`eval`], [`eval_nodes`]) and
//! token/style presentation ([`presentation`]), with structured render
//! diagnostics ([`diagnostics`]). No window, element tree, driver scenario
//! or screenshot is involved: the modules evaluate one frame placement
//! read-only (inline data, state defaults, repeat aliases with stable
//! domain keys, strict `@` visibility with an identified `fn:` placeholder)
//! and resolve the style cascade (classes in listed order, then local
//! style) through `ThemeSet::resolve_token` with the effective IR
//! theme/mode. Every unsupported or malformed input produces a diagnostic
//! with a stable node path and a documented fallback — never a panic.
//!
//! Wave 9 consumes that foundation for structural rendering: each
//! resolved board placement renders its frame root as real content —
//! `page`/`container` boxes (row/column/grid/stack layout, fixed/fill/hug
//! sizing, min/max, gap/padding/margin, align/justify, stack anchor/offset,
//! scroll none/vertical/horizontal/both with clipping and resolved
//! `style.scrollbar` presentation) and `text` leaves with real content and
//! resolved paint. All IR geometry scales with the canvas zoom; app chrome
//! does not. Since issue #36, `image` leaves paint too — `src` resolves
//! against the project's assets root (PNG/JPEG only); unresolvable,
//! missing, unsupported-format or undecodable sources render identified
//! placeholders with diagnostics. Unresolved placements keep the wave-3
//! rectangle/label/indicator behavior.
//!
//! The primitive-defaults step paints `button`: a button plans as a box
//! (background/border/radius/opacity) plus its convenience label text
//! child or its free children. The built-in base measures live in
//! [`primitive_defaults`] (pure, per primitive type) and wire in as the
//! bottom cascade layer (built-in defaults < frame classes < local style
//! < `style.*` bindings) and as planner layout defaulting; a disabled
//! button paints with group opacity 0.55. Dynamic behavior (events,
//! hover/focus/pressed states) remains out of scope.
//!
//! The leaf-controls step paints `text_input` and `select` (static
//! initial paint only): each plans as a chrome box — the shared `.input`
//! built-in defaults of [`primitive_defaults`] as the cascade base —
//! plus a synthetic content text child carrying the bound initial value
//! ([`eval_nodes::InitialControlState`]; passwords masked) or the
//! placeholder. A select resolves its `options` (inline items, a plain
//! data ref, or the over/as/value/label mapping) to paint the matched
//! option's label; the option list itself is not painted (closed
//! control). No events, no hover/focus states.
//!
//! The composite-controls step paints `checkbox`, `radio`, `switch` and
//! `slider` (static initial paint only, same binding policy): each plans
//! as a row box whose indicator shapes are synthetic child boxes planned
//! in [`frame_plan`] (box + check glyph, circle + inner dot, track +
//! offset knob, fill + thumb + remainder tiling) — the cascade base
//! carries the label color and the disabled group opacity, and the
//! shape colors resolve through the frame theme with literal fallbacks.
//! The slider look is an engine approximation (the IR carried no
//! measures for it — documented at `frame_plan::plan_slider`).
//!
//! Wave 11 adds component instance expansion ([`eval_components`]): a node
//! whose `type` names a registered component plans as the component's
//! subtree — the instance id replaces the root's `self`, class/style/
//! states/bindings merge onto the root, `@props.x` holes fill from the
//! instance props (resolved in the instance's scope), instance children
//! append, and nested instances expand recursively with cycle detection.
//! Unknown component names keep the identified placeholder. Frame
//! states/breakpoints remain Wave 11 work; `image` paints since
//! issue #36 (assets-root PNG/JPEG, fit/crop/position).
//!
//! The overlay step paints `overlay` (static only — no events, no focus
//! trap, no Esc handling; visibility follows the strict boolean
//! evaluation): an overlay plans as a full-placement box — the resolved
//! `style.background` scrim plus its children laid out per its
//! align/justify/padding props — and escapes the flow through
//! [`frame_plan::hoist_overlays`], which lifts every overlay out of the
//! plan tree; the placement builder appends them as the placement box's
//! last children inside absolute full-placement wrapper groups, so they
//! cover the whole placement and paint above all non-overlay content.
//! `anchor` (popover anchoring) is future work — identified with an
//! `unsupported-overlay-anchor` diagnostic and a placement-relative
//! fallback; `dismissible`/`on_dismiss` are not executed.
//!
//! Canvas-engine migration (phases 1-3, final): the pure, unit-tested
//! planner, plan types, element-id helpers and the view-owned inner scroll
//! registry were extracted to [`frame_plan`]; the legacy thin GPUI Div
//! emitter (`frame_render`) is DELETED — the application-rendered
//! paint-only engine (`custom_canvas`, private) is now the default and
//! only board content construction under the plain `gui` feature, with no
//! environment variable or renderer-selection switch.
//! `custom_canvas::prototype_content` is total (empty boards yield an
//! empty content root), so no fallback path exists; window tests remain
//! gated on the `driver` feature.
//!
//! Phase 3b-2 (live updates, issue #5): the canvas opens projects from the
//! embedded store, not only the filesystem. [`live_bridge`] owns one
//! lazily-opened [`Store`] and a [`LiveHub`]; the Open button lists
//! `Store::list_projects()` in a picker dialog (the native file picker
//! stays as the import action), and the [`AUTO_OPEN_ENV`] directory is
//! ingested into the store and then opened from the DB. Live-query
//! [`Change`] events cross from the store's tokio runtime to the GPUI
//! executor through runtime-agnostic edges (broadcast `recv()` awaited in
//! `cx.spawn_in`; store reads spawned on the store runtime and awaited via
//! `JoinHandle`). Each event resolves through the pure
//! [`crate::live_update`] brain — affected-set resolution plus the
//! record-id-keyed render cache — so only the affected placements are
//! invalidated and recomputed; `cx.notify()` fires only at the edges.
//! Issue #81 (filesystem open ingests into DB): picking a project directory
//! from the filesystem now ingests it into the embedded store
//! ([`Store::ingest_workspace`]) and opens it from the DB through the same
//! pipeline as any store project — the project becomes editable and
//! persisted. The previous read-only direct render path is retained only
//! for CLI/import and tests ([`try_open_project`]).
//!
//! Issue #43 (empty-project creation): the New Project button next to Open
//! asks for a title only, then calls the same [`Store::create_project`] path
//! as the MCP `create_project` tool and opens the result through the store
//! pipeline above.
//!
//! Issue #42/#46 (frame player controls): each resolved frame on the
//! board carries an ALWAYS-VISIBLE player chrome on its frame-title line
//! above the frame's top edge (issue #46; issue #42 originally
//! hover-revealed it inside the frame's top-right corner) — play/stop,
//! reset and fullscreen buttons, painted by the canvas engine as
//! screen-space chrome ([`custom_canvas::ChromeKind::PlayerButton`])
//! with hitboxes for the buttons themselves. The pure model and geometry
//! live in [`player`]: the per-placement play view state
//! ([`player::FrameViewStore`]), the button strip layout and the
//! fullscreen letterbox fit. Play is a PREVIEW-MODE TOGGLE, not an animation transport (no
//! animations exist yet — issue #18 is Backlog): with play INACTIVE (the
//! default), scroll gestures over a frame fall through to the board pan;
//! with play ACTIVE, the frame's inner scrollers own the gesture — the
//! gate is a skip rule in [`scroll_router::select_owner`], and the same
//! gate is reserved for animations later. Reset restores VIEW STATE ONLY
//! ([`ProjectState::reset_frame_view`]): the placement's inner scroll
//! offsets and its play flag (component states join when interactivity
//! lands); it never reverts content edits, and board zoom/pan —
//! BOARD-scoped shared state — is deliberately untouched. Fullscreen
//! opens a NATIVE fullscreen window showing only the frame
//! ([`fullscreen::FullscreenFrameView`]): aspect ratio preserved
//! (letterboxed on the other axis), Esc exits. Issue #46 step 2:
//! ENTERING fullscreen activates play for the placement ON THE BOARD
//! (one-way door — Esc keeps it active), and the fullscreen window
//! shares this project's [`player::FrameViewStore`] (via an `Rc` clone)
//! and routes scroll gestures over its OWN scroll registry through the
//! same [`scroll_router::select_owner`] policy — play-active inner
//! scrollers capture gestures there too; play-inactive propagates
//! untouched (no board pan exists in that window). Clicks route through
//! [`PlayerChromeCapture`], a capture-phase mouse-down listener that
//! hit-tests the button rects the engine publishes at prepaint.
//!
//! Gated behind the `gui` cargo feature (see `src/lib.rs`); `gui` is in the
//! default feature set, while `--no-default-features` excludes GUI dependencies.

// Explicit imports, not `use gpui_kit::*`: the kit re-exports a `test` attribute
// macro that would shadow the builtin `#[test]` in this module's test submodule.
use crate::live_update::{CachedGeometry, CachedRect, RecordIndex, RenderCache};
use crate::storage::Store;
use crate::storage::live::LiveHub;
use crate::{IrError, Severity, ThemeSet, Workspace, load_project, validate_workspace};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::dock::{DockArea, DockLayout, DockPlacement, DockSkin, panel_handle};
use gpui_kit::component::label::Label;
use gpui_kit::component::tree::{TreeEvent, TreeItem, TreeState};
use gpui_kit::component::{
    ActiveTheme as _, ColorTokens, Icon, IconName, Sizable as _, Theme, TitleBar, WindowExt as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, FocusHandle, InteractiveElement, IntoElement, KeyBinding,
    KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, PathPromptOptions, PinchEvent, Render, ScrollDelta, ScrollEvent, ScrollHandle,
    StatefulInteractiveElement, Styled, Subscription, TitlebarOptions, WeakEntity, Window,
    WindowOptions, div, px,
};
use gpui_kit::{Entity, Menu, MenuItem};
// Element trait types for the ScrollCapture custom element (wave 7).
use gpui_kit::{
    Bounds, DispatchPhase, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Point,
};
use std::path::{Path, PathBuf};

mod board_canvas;
pub mod diagnostics;
pub mod eval;
pub mod eval_components;
pub mod eval_nodes;
pub mod frame_plan;
mod fullscreen;
pub mod image_asset;
mod live_bridge;
pub mod player;
pub mod presentation;
pub mod primitive_defaults;
pub mod scroll_router;
pub mod viewport;

// The application-rendered (paint-only) canvas engine. Since phase 3 of
// the canvas-engine migration (final) this is the DEFAULT and ONLY board
// content construction under the plain `gui` feature:
// `render_board_canvas` builds all board content through
// `custom_canvas::prototype_content`, which is total (empty boards yield
// an empty content root); the legacy native Div emitter (`frame_render`)
// is deleted and no fallback path or renderer-selection switch exists.
// Private on purpose: no new public API.
mod custom_canvas;
mod panels;
mod tree_model;

use tree_model::{BoardTreeState, RowInfo, TreeRow};

use viewport::{Viewport, ViewportStore};

/// Key context for the canvas region. Zoom key bindings are scoped to this
/// context so they only fire while the canvas owns focus.
pub const CANVAS_KEY_CONTEXT: &str = "Canvas";

/// Time window (wave 7) within which a Ctrl+ScrollEvent is suppressed after
/// a handled PinchEvent. Some platforms (macOS trackpad) emit both a
/// PinchEvent and a Ctrl+ScrollEvent for a single physical pinch gesture;
/// this guard prevents double zoom by preferring the dedicated pinch path.
pub const PINCH_SCROLL_SUPPRESS_WINDOW: std::time::Duration = std::time::Duration::from_millis(100);

/// Maximum gap between consecutive scroll events for them to be considered
/// part of the same gesture. Trackpad two-finger scrolls emit events every
/// few milliseconds, so a 100ms gap safely ends a gesture while keeping
/// continuous trackpad input latched. Mouse wheel notches spaced further
/// apart than this are treated as separate gestures (re-evaluating the
/// owner at each notch, which is correct since the pointer may have moved).
const SCROLL_GESTURE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(100);

/// Fallback scroll-viewport size (screen px) used by the wave-B' dynamic
/// canvas margin when the scroll handle's bounds are not yet resolved
/// (first frame) and no zoom/fit handler has cached a real size yet.
const FALLBACK_VIEWPORT_SIZE: (f32, f32) = (1024.0, 768.0);

/// Log Wave 9 render diagnostics once per (kind, node path) pair per
/// process. Planning runs on every repaint, so without dedupe a persistent
/// diagnostic (for example an unsupported gradient paint) would spam the
/// terminal on every frame.
fn log_render_diagnostics(diags: &diagnostics::RenderDiagnostics, id_prefix: &str) {
    thread_local! {
        static LOGGED: std::cell::RefCell<std::collections::HashSet<(String, String)>> =
            std::cell::RefCell::new(std::collections::HashSet::new());
    }
    for d in diags.items() {
        // The node path is frame-relative; the injectively namespaced
        // prefix keeps diagnostics from distinct placements/boards/
        // projects from suppressing each other in the dedupe set.
        let key = (
            d.kind().as_str().to_string(),
            frame_plan::namespaced_element_id(id_prefix, d.node_path()),
        );
        let is_new = LOGGED.with(|logged| logged.borrow_mut().insert(key.clone()));
        if is_new {
            eprintln!(
                "[proto-canvas] render diagnostic {} at {}: {}",
                d.kind().as_str(),
                key.1,
                d.message()
            );
        }
    }
}

// ------------------------------------------------------------------
// Wave 7/A2: ScrollCapture element
// ------------------------------------------------------------------
//
// GPUI's `on_scroll` handler only fires in the bubble phase. The scroll
// area's native scroll handler is registered during `paint_scroll_listener`,
// which runs after `paint_mouse_listeners` within the same element. In the
// bubble phase (reverse registration order), the native handler fires
// before any user `on_scroll` handler, so calling `cx.stop_propagation()`
// from `on_scroll` is too late to prevent native scrolling.
//
// `ScrollCapture` is a minimal wrapper element that registers a
// capture-phase scroll listener via `window.on_mouse_event` during paint.
// Capture-phase listeners fire in forward registration order, so this
// handler runs before the scroll area's native handler and can
// `cx.stop_propagation()` to prevent native scrolling.
//
// Wave 7 used it for Ctrl/Cmd + wheel zoom; Wave A2 extends the same
// capture listener into the single-owner scroll router: every scroll
// event is routed to exactly one owner by visible hit-testing (the
// topmost inner frame scroller under the pointer per GPUI hit boxes,
// else the board) and applied manually to that owner's `ScrollHandle`,
// so no native scroll handler ever runs for a routed event and
// inner+outer double scrolling is impossible. Where nothing visible is
// under the pointer the event propagates untouched.

/// A wrapper element that intercepts scroll events in the capture phase.
/// The wrapped child is laid out, prepainted, and painted normally. The
/// capture-phase listener calls `on_scroll_capture` with the event; if the
/// callback returns `true` (handled — zoom or a routed single-owner
/// scroll), propagation is stopped so NO native scroll handler runs.
struct ScrollCapture {
    child: gpui_kit::AnyElement,
    on_scroll_capture: std::rc::Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App) -> bool + 'static>,
}

impl ScrollCapture {
    fn new(
        child: impl IntoElement,
        on_scroll_capture: impl Fn(&ScrollEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        Self {
            child: child.into_any_element(),
            on_scroll_capture: std::rc::Rc::new(on_scroll_capture),
        }
    }
}

impl Element for ScrollCapture {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let _ = self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Register a capture-phase scroll listener. Capture-phase listeners
        // fire in forward registration order, so this runs before the scroll
        // area's native scroll handler (registered later during the child's
        // paint). If the callback handles the event, stop propagation.
        let callback = self.on_scroll_capture.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                if callback(event, window, cx) {
                    cx.stop_propagation();
                }
            }
        });
        self.child.paint(window, cx);
    }
}

// ------------------------------------------------------------------
// Issue #42: PlayerChromeCapture element
// ------------------------------------------------------------------
//
// The frame player buttons (play/stop, reset, fullscreen) are painted by
// the paint-only canvas engine (`custom_canvas`), which has no per-element
// event listeners. Mirroring `ScrollCapture`, this wrapper registers a
// capture-phase mouse-down listener via `window.on_mouse_event` during
// paint; the callback hit-tests the event position against the button
// rects the engine published at prepaint (topmost = last published =
// latest painted) and dispatches the button's action. When a button is
// hit, propagation is stopped so the click neither starts a pan nor
// moves focus through the canvas region's own handlers.

/// A wrapper element that intercepts left mouse-down events in the
/// capture phase for the frame player chrome (issue #42). The wrapped
/// child is laid out, prepainted, and painted normally. The
/// capture-phase listener calls `on_mouse_down_capture` with the event;
/// if the callback returns `true` (a player button was hit and its
/// action dispatched), propagation is stopped.
struct PlayerChromeCapture {
    child: gpui_kit::AnyElement,
    on_mouse_down_capture:
        std::rc::Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App) -> bool + 'static>,
}

impl PlayerChromeCapture {
    fn new(
        child: impl IntoElement,
        on_mouse_down_capture: impl Fn(&MouseDownEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        Self {
            child: child.into_any_element(),
            on_mouse_down_capture: std::rc::Rc::new(on_mouse_down_capture),
        }
    }
}

impl Element for PlayerChromeCapture {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let _ = self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let callback = self.on_mouse_down_capture.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                if callback(event, window, cx) {
                    cx.stop_propagation();
                }
            }
        });
        self.child.paint(window, cx);
    }
}

// ------------------------------------------------------------------
// Wave A2: OwnerHitbox element
// ------------------------------------------------------------------
//
// The single-owner scroll router selects owners by VISIBLE hit-testing,
// not by raw bounds: GPUI's hit test intersects each hitbox with its
// content mask (ancestor clipping) and walks hitboxes in reverse paint
// order with BlockMouse occlusion (gpui-0.3.0 src/window.rs:1185-1207).
// Every scrollable container therefore registers a hitbox at prepaint
// via `Window::insert_hitbox` (window.rs:6284), and the router later asks
// `Hitbox::is_hovered_at` (window.rs:884-891) whether the hitbox's
// VISIBLE region contains the event position. A prepaint sequence number
// records paint order so the topmost hovered owner wins.

/// Shared per-owner hitbox state: filled at prepaint by [`OwnerHitbox`],
/// read by the scroll router at event time.
#[derive(Default, Debug)]
pub(crate) struct OwnerHitState {
    /// The registered hitbox; its visible region is bounds ∩ content mask.
    hitbox: Option<gpui_kit::Hitbox>,
    /// Prepaint sequence: higher = painted later = topmost.
    sequence: u64,
    /// Issue #84: the owner element's bounds in window coordinates,
    /// captured at prepaint. Read by the selection overlay to convert
    /// screen coordinates to canvas-region-relative coordinates.
    pub(crate) bounds: Option<Bounds<Pixels>>,
}

/// Custom-path scroll metrics published by the canvas engine at
/// prepaint and read by the scroll router at event time (item 5). All
/// values are SCREEN px. Cloneable: the `Rc`s are shared between the
/// registry entry, the canvas tree and the native scrollbar
/// handle the canvas drives, so one prepaint publish is visible to
/// every reader without re-registration. `patch_scroll_handles` assigns
/// FRESH `Rc`s to the canvas tree every frame before sharing them with
/// the registry entry (issue #74 review), so a conversion-cached subtree
/// original never shares live metrics `Rc`s with its per-frame clones.
/// Since phase 3 the canvas
/// engine is the only writer of these (the native Div emitter is
/// deleted), which is why the router reads
/// [`frame_plan::FrameScrollEntry::effective_max_offset`].
#[derive(Clone, Debug, Default)]
pub(crate) struct CustomScrollMetrics {
    /// The scroller's viewport bounds in screen px (its border box).
    pub viewport: std::rc::Rc<std::cell::RefCell<Bounds<Pixels>>>,
    /// The maximum scroll offset in screen px (>= 0 per axis).
    pub max_offset: std::rc::Rc<std::cell::RefCell<Point<Pixels>>>,
}

impl OwnerHitState {
    /// The last registered paint-order sequence (higher = painted later
    /// = topmost). Read by custom-canvas tests; the router reads the fields
    /// directly. Only the driver-gated window tests read these accessors,
    /// so non-`driver` test builds allow the resulting dead code.
    #[cfg(test)]
    #[cfg_attr(not(feature = "driver"), allow(dead_code))]
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The last registered hitbox (visible region = bounds ∩ content
    /// mask). Read by custom-canvas tests; the router reads the fields
    /// directly. Only the driver-gated window tests read these accessors,
    /// so non-`driver` test builds allow the resulting dead code.
    #[cfg(test)]
    #[cfg_attr(not(feature = "driver"), allow(dead_code))]
    pub(crate) fn hitbox(&self) -> Option<gpui_kit::Hitbox> {
        self.hitbox.clone()
    }
    /// Register the visible-region hitbox and allocate the paint-order
    /// sequence, in tree order (parents before children). Shared by
    /// [`OwnerHitbox`] (the board scroll area) and the canvas engine's
    /// scroller prepaint (item 5), so both feed the same router state
    /// and the same sequence counter. Must run during prepaint:
    /// `insert_hitbox` captures the content mask active at insertion
    /// (ancestor clipping) and asserts the prepaint phase
    /// (gpui-0.3.0 window.rs:6284-6294).
    pub(crate) fn register(
        state: &std::rc::Rc<std::cell::RefCell<OwnerHitState>>,
        counter: &std::rc::Rc<std::cell::Cell<u64>>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        let hitbox = window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal);
        let sequence = counter.get();
        counter.set(sequence + 1);
        *state.borrow_mut() = OwnerHitState {
            hitbox: Some(hitbox),
            sequence,
            bounds: Some(bounds),
        };
    }

    /// Whether a live (routable) hitbox is currently registered. Read by
    /// the scroll router's latch revalidation (issue #59): a culled
    /// placement keeps its retained scroll entry but has no live hitbox,
    /// so a latched gesture must not be honored for it.
    pub(crate) fn is_live(&self) -> bool {
        self.hitbox.is_some()
    }

    /// Invalidate the registered hitbox (issue #59 placement culling): a
    /// culled placement keeps its retained scroll entry (handle, offset,
    /// custom metrics, owner counter) but its hitbox must no longer route
    /// wheel events, so fresh hit-testing cannot use stale offscreen
    /// positions. The next VISIBLE prepaint re-registers a fresh hitbox
    /// through [`OwnerHitState::register`], so a cull->visible transition
    /// refreshes the hitbox and preserves the inner scroll offset held by
    /// the retained handle.
    pub(crate) fn invalidate(&mut self) {
        self.hitbox = None;
        self.bounds = None;
    }
}

/// One-time board scroll offset initialization data (wave C'), carried
/// by the board scroll area's [`OwnerHitbox`]. Inner frame scrollers
/// pass `None`: only the board viewport is initialized to the placements
/// bbox top-left.
pub(crate) struct BoardOffsetInit {
    handle: ScrollHandle,
    // Inputs captured by render for virtual bounds and placement culling.
    // Prepaint compares them with the resolved handle state and schedules a
    // healing frame when layout or scrolling changed either input mid-frame.
    render_size: (f32, f32),
    render_offset: gpui_kit::Point<gpui_kit::Pixels>,
    /// The placements bbox captured by render; the prepaint computes the
    /// home view (scale + offset) from it and the resolved viewport size.
    bbox: (f32, f32, f32, f32),
    /// The view entity, used by the prepaint to set the home-view scale on
    /// the board's viewport store (the store is a plain field, reachable
    /// only through the view).
    weak_view: gpui_kit::WeakEntity<CanvasView>,
    board_path: String,
    initialized: std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
}

/// Issue #85: state of an in-progress placement drag (drag-to-move).
#[derive(Debug, Clone)]
pub(crate) struct DragState {
    /// The placement being dragged.
    pub placement_id: String,
    /// The board path captured at drag start.
    pub board_path: String,
    /// Mouse position (window coords) at drag start.
    pub start_mouse: gpui_kit::Point<gpui_kit::Pixels>,
    /// The placement's board-logical position at drag start.
    pub start_placement_pos: (f32, f32),
    /// Current drag delta in board-logical coordinates.
    pub delta: (f32, f32),
    /// Whether the drag has moved beyond the click threshold.
    pub moved: bool,
}

/// Issue #86: which resize handle is grabbed on the selection overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

/// Issue #86: size of a resize handle square in screen px.
pub(crate) const RESIZE_HANDLE_SIZE: f32 = 8.0;

/// Issue #86: hit-test a screen position against the 8 resize handles
/// of a selection overlay rect. Returns the handle whose square
/// contains the position, if any. Pure and unit-testable.
pub(crate) fn hit_test_resize_handle(
    rect: gpui_kit::Bounds<gpui_kit::Pixels>,
    position: gpui_kit::Point<gpui_kit::Pixels>,
) -> Option<ResizeHandle> {
    let half = RESIZE_HANDLE_SIZE / 2.0;
    let left = rect.origin.x.as_f32();
    let top = rect.origin.y.as_f32();
    let right = left + rect.size.width.as_f32();
    let bottom = top + rect.size.height.as_f32();
    let mid_x = (left + right) / 2.0;
    let mid_y = (top + bottom) / 2.0;
    let px = position.x.as_f32();
    let py = position.y.as_f32();
    let near = |v: f32, target: f32| (v - target).abs() <= half;
    // Corners first (they take priority over edges on overlap).
    if near(px, left) && near(py, top) {
        return Some(ResizeHandle::TopLeft);
    }
    if near(px, right) && near(py, top) {
        return Some(ResizeHandle::TopRight);
    }
    if near(px, right) && near(py, bottom) {
        return Some(ResizeHandle::BottomRight);
    }
    if near(px, left) && near(py, bottom) {
        return Some(ResizeHandle::BottomLeft);
    }
    // Edges.
    if near(px, mid_x) && near(py, top) {
        return Some(ResizeHandle::Top);
    }
    if near(px, right) && near(py, mid_y) {
        return Some(ResizeHandle::Right);
    }
    if near(px, mid_x) && near(py, bottom) {
        return Some(ResizeHandle::Bottom);
    }
    if near(px, left) && near(py, mid_y) {
        return Some(ResizeHandle::Left);
    }
    None
}

/// Default a11y for a primitive kind: interactive primitives require
/// `a11y.label` (validation error otherwise); structural primitives
/// need none. Returns `Some(A11y { label: kind, role: None })` for
/// interactive kinds, `None` otherwise. Pure and unit-testable.
pub(crate) fn default_a11y_for_kind(kind: &str) -> Option<crate::A11y> {
    match kind {
        "button" | "text_input" | "select" | "checkbox" | "radio" | "switch" | "slider" => {
            Some(crate::A11y {
                label: kind.to_string(),
                role: None,
            })
        }
        _ => None,
    }
}

/// Build a new primitive node with the given id, kind and a11y. All
/// other fields are defaults (empty props, no classes, no bindings).
/// Pure and unit-testable.
pub(crate) fn build_primitive_node(id: &str, kind: &str, a11y: Option<crate::A11y>) -> crate::Node {
    crate::Node {
        id: id.to_string(),
        kind: kind.to_string(),
        props: crate::Props::default(),
        class: Vec::new(),
        style: crate::Style::default(),
        states: Default::default(),
        bindings: Default::default(),
        events: Default::default(),
        visible: None,
        repeat: None,
        options: None,
        a11y,
        children: Vec::new(),
    }
}

/// Find a node by id in a frame tree and push `child` onto its
/// children. Returns `true` when the node was found and the child
/// added, `false` when the id does not exist in the tree. Pure and
/// unit-testable.
pub(crate) fn add_child_to_node(
    node: &mut crate::Node,
    target_id: &str,
    child: crate::Node,
) -> bool {
    if node.id == target_id {
        node.children.push(child);
        return true;
    }
    for existing in node.children.iter_mut() {
        if add_child_to_node(existing, target_id, child.clone()) {
            return true;
        }
    }
    false
}

/// Issue #89: find a node by id in a frame tree and replace its props.
/// Returns `true` when the node was found, `false` when the id does not
/// exist in the tree. Pure and unit-testable.
pub(crate) fn set_node_props(node: &mut crate::Node, target_id: &str, props: crate::Props) -> bool {
    if node.id == target_id {
        node.props = props;
        return true;
    }
    for existing in node.children.iter_mut() {
        if set_node_props(existing, target_id, props.clone()) {
            return true;
        }
    }
    false
}

/// Issue #33: the raw plan path of the IR node carrying `id` within a
/// frame tree — the id path joined from the root (e.g.
/// `root/content/hello-text`). Content nodes keep this raw path as
/// their paint-tree path, so it is the key the canvas engine's
/// node-level highlight matches against (hierarchically inside the
/// owning placement, because raw paths repeat across placements of
/// the same frame). `None` when no node carries the id. Pure and
/// unit-testable.
pub(crate) fn find_node_path(node: &crate::Node, id: &str) -> Option<String> {
    if node.id == id {
        return Some(node.id.clone());
    }
    node.children
        .iter()
        .find_map(|child| find_node_path(child, id).map(|path| format!("{}/{path}", node.id)))
}

/// Issue #86: compute the predicted rect during a resize drag, given
/// the start rect, the active handle and the pointer delta in
/// board-logical coordinates. Pure and unit-testable — shared by the
/// live preview (handle_mouse_move) and the commit
/// (commit_placement_resize) so preview and persistence never
/// disagree. Returns `(x, y, w, h)` clamped to a 40px minimum size.
pub(crate) fn resize_rect_for_handle(
    handle: ResizeHandle,
    start_rect: (f32, f32, f32, f32),
    delta: (f32, f32),
) -> (f32, f32, f32, f32) {
    let (start_x, start_y, start_w, start_h) = start_rect;
    let (dx, dy) = delta;
    let (mut x, mut y, mut w, mut h) = (start_x, start_y, start_w, start_h);
    match handle {
        ResizeHandle::Right => w = start_w + dx,
        ResizeHandle::Bottom => h = start_h + dy,
        ResizeHandle::BottomRight => {
            w = start_w + dx;
            h = start_h + dy;
        }
        ResizeHandle::Left => {
            x = start_x + dx;
            w = start_w - dx;
        }
        ResizeHandle::Top => {
            y = start_y + dy;
            h = start_h - dy;
        }
        ResizeHandle::TopLeft => {
            x = start_x + dx;
            y = start_y + dy;
            w = start_w - dx;
            h = start_h - dy;
        }
        ResizeHandle::TopRight => {
            y = start_y + dy;
            w = start_w + dx;
            h = start_h - dy;
        }
        ResizeHandle::BottomLeft => {
            x = start_x + dx;
            w = start_w - dx;
            h = start_h + dy;
        }
    }
    (x, y, w.max(40.0), h.max(40.0))
}

/// Issue #86: state of an in-progress placement resize.
#[derive(Debug, Clone)]
pub(crate) struct ResizeState {
    pub placement_id: String,
    pub board_path: String,
    pub handle: ResizeHandle,
    pub start_mouse: gpui_kit::Point<gpui_kit::Pixels>,
    /// The placement's board-logical rect at resize start.
    pub start_rect: (f32, f32, f32, f32),
    /// Current size delta in board-logical coordinates.
    pub delta: (f32, f32),
    pub moved: bool,
}

/// Issue #83: pure hit-test of a screen position against the placement
/// screen rects the canvas engine published at prepaint. The sink is in
/// board order (later = topmost = latest painted), so the search
/// iterates in reverse and the first containing rect wins. Returns the
/// placement id of the topmost hit, or `None` when the position misses
/// every placement.
pub(crate) fn hit_test_placements(
    hits: &[(String, gpui_kit::Bounds<gpui_kit::Pixels>)],
    position: gpui_kit::Point<gpui_kit::Pixels>,
) -> Option<String> {
    hits.iter()
        .rev()
        .find(|(_, bounds)| bounds.contains(&position))
        .map(|(placement_id, _)| placement_id.clone())
}

/// Issue #91: convert a drop screen position (window coordinates) to
/// board-logical coordinates through a reference placement whose board
/// position and published screen-rect origin are both known.
///
/// The canvas engine maps board-logical coordinates to screen coordinates
/// affinely with a uniform scale — `screen = constant + board * scale`
/// (`custom_canvas::map_point_with_offset`; the constant absorbs the
/// element origin, the logical-root origin, the scroll offset and the
/// stable virtual-origin shift) — so the constant cancels against the
/// reference: `board = ref_board + (screen - ref_screen_origin) / scale`.
/// A non-positive or non-finite scale returns the reference board position
/// unchanged. Pure and unit-testable.
pub(crate) fn screen_to_board_via_reference(
    drop_screen: (f32, f32),
    ref_board_pos: (f32, f32),
    ref_screen_origin: (f32, f32),
    scale: f32,
) -> (f32, f32) {
    if !scale.is_finite() || scale <= 0.0 {
        return ref_board_pos;
    }
    (
        ref_board_pos.0 + (drop_screen.0 - ref_screen_origin.0) / scale,
        ref_board_pos.1 + (drop_screen.1 - ref_screen_origin.1) / scale,
    )
}

/// Issue #91: pick the reference placement for drop-position conversion —
/// the first published selection hit whose placement still exists on the
/// board — as `(board_position, screen_rect_origin)`. Any published hit
/// works (the mapping is affine), so the first resolvable one keeps the
/// choice deterministic. Returns `None` when no hit resolves (e.g. an
/// empty board); callers then fall back to the click-insert cascading
/// offset. Pure and unit-testable.
pub(crate) fn drop_reference(
    hits: &[(String, gpui_kit::Bounds<gpui_kit::Pixels>)],
    board: &crate::Board,
) -> Option<((f32, f32), (f32, f32))> {
    hits.iter().find_map(|(placement_id, rect)| {
        board
            .frames
            .iter()
            .find(|p| &p.id == placement_id)
            .map(|p| {
                (
                    (p.position.x as f32, p.position.y as f32),
                    (rect.origin.x.as_f32(), rect.origin.y.as_f32()),
                )
            })
    })
}

/// Wraps a scrollable container and registers a router hitbox for its
/// visible region at prepaint. Layout, prepaint and paint are forwarded
/// to the child, so the element tree and rendering are unchanged.
pub(crate) struct OwnerHitbox {
    child: gpui_kit::AnyElement,
    state: std::rc::Rc<std::cell::RefCell<OwnerHitState>>,
    counter: std::rc::Rc<std::cell::Cell<u64>>,
    init: Option<BoardOffsetInit>,
}

impl OwnerHitbox {
    pub(crate) fn new(
        child: impl IntoElement,
        state: std::rc::Rc<std::cell::RefCell<OwnerHitState>>,
        counter: std::rc::Rc<std::cell::Cell<u64>>,
        init: Option<BoardOffsetInit>,
    ) -> Self {
        Self {
            child: child.into_any_element(),
            state,
            counter,
            init,
        }
    }
}

impl Element for OwnerHitbox {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Register the visible-region hitbox and allocate the paint-order
        // sequence BEFORE the child prepaints, so both follow tree order
        // (parents before children): nested scrollers and later placements
        // get higher sequences and win as topmost. insert_hitbox must be
        // called during prepaint (window.rs:6284); the hitbox captures the
        // current content mask, so ancestor clipping is reflected in its
        // visible region. The custom canvas scroller prepaint registers
        // through the same helper (item 5).
        OwnerHitState::register(&self.state, &self.counter, bounds, window);
        // Wave C': initialize the board's home view once, at the first
        // prepaint with resolved bounds. Prepaint runs after layout, so
        // these bounds are always current; render-time bounds can lag one
        // frame (e.g. right after the project opens), which left the
        // offset at (0, 0) with the placements outside the viewport.
        // A FRESH board (no explicit viewport entry) gets the home view:
        // fit-all scale capped at 100%, or the MIN_SCALE left-padded
        // vertically-centered fallback when the content is too large to
        // fit. A board with an explicit scale (zoom action, restored
        // session, test pin) keeps it and gets the legacy top-left home
        // offset at that scale. The home scale never exceeds the scale
        // the frame was rendered at (fresh boards open at 100%), so the
        // offset always fits the current content's clamp range; the scale
        // change is picked up by the healing frame requested below.
        if let Some(init) = &self.init {
            let w = bounds.size.width.as_f32();
            let h = bounds.size.height.as_f32();
            if w > 0.0 && h > 0.0 && !init.initialized.borrow().contains(&init.board_path) {
                let offset = init.handle.offset();
                if offset.x.as_f32() == 0.0 && offset.y.as_f32() == 0.0 {
                    init.weak_view
                        .update(cx, |view, _vcx| {
                            #[cfg(test)]
                            let force_legacy = view.test_legacy_home_init;
                            #[cfg(not(test))]
                            let force_legacy = false;
                            let Some(state) = view.active_project_state_mut() else {
                                return;
                            };
                            // Fresh board (no explicit scale, not forced
                            // legacy): the fit-all home view, with the
                            // padding achieved via zoom. Otherwise the
                            // legacy top-left home offset at the current
                            // scale, creating no viewport entries.
                            let fresh =
                                !force_legacy && !state.viewports.contains(&init.board_path);
                            let (scale, ox, oy) = if fresh {
                                board_canvas::home_view_for_bbox(init.bbox, w, h)
                            } else {
                                let s = state.viewports.get_or_default(&init.board_path).scale();
                                let vb = board_canvas::virtual_content_bounds_for_bbox(
                                    init.bbox, w, h, s,
                                );
                                let (ox, oy) =
                                    board_canvas::home_offset_for_bbox(init.bbox, &vb, s);
                                (s, ox, oy)
                            };
                            if fresh {
                                state
                                    .viewports
                                    .get_or_create(&init.board_path)
                                    .set_scale(scale);
                            }
                            init.handle
                                .set_offset(gpui_kit::point(gpui_kit::px(ox), gpui_kit::px(oy)));
                        })
                        .ok();
                }
                init.initialized
                    .borrow_mut()
                    .insert(init.board_path.clone());
            }
        }
        let _ = self.child.prepaint(window, cx);
        // Render chose the virtual bounds and culling viewport from the
        // captured inputs. Prepaint can resolve newer scroll bounds or
        // clamp the offset, so request a healing frame instead of leaving
        // culling in the stale coordinate space until an unrelated redraw.
        if let Some(init) = &self.init {
            let size = init.handle.bounds().size;
            let offset = init.handle.offset();
            let w = size.width.as_f32();
            let h = size.height.as_f32();
            // Render substitutes a nonzero fallback while bounds are zero.
            // Comparing that fallback with a persistently zero resolved size
            // would request frames forever; a later positive size heals.
            if w > 0.0 && h > 0.0 && ((w, h) != init.render_size || offset != init.render_offset) {
                window.request_animation_frame();
            }
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

gpui_kit::actions!(
    canvas,
    [
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ZoomFit,
        OpenProject,
        SaveProject,
        ExitFullscreen,
        ToggleProfiling
    ]
);

/// Application and window title of the canvas app.
pub const APP_TITLE: &str = "Proto";

/// Window options for the canvas window.
///
/// Based on [`TitleBar::window_options()`] so the custom title bar owns
/// dragging and double clicks; the system titlebar stays hidden
/// (`appears_transparent`) and the window title is [`APP_TITLE`].
pub fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(APP_TITLE.into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

/// A successfully loaded and validated project, ready to be stored in the
/// root view state.
#[derive(Debug)]
pub struct LoadedProject {
    /// The loaded workspace (all project documents).
    pub workspace: Workspace,
    /// The resolved theme set built from the workspace's theme documents.
    pub themes: ThemeSet,
    /// The filesystem directory the project was loaded (or ingested) from,
    /// when known. `image.src` resolves against this directory's
    /// `assets_root` (issue #36); store-opened projects without a source
    /// directory have no filesystem assets and diagnose image srcs.
    pub source_dir: Option<PathBuf>,
}

impl LoadedProject {
    /// The resolved assets root directory: the source directory joined
    /// with the project's declared `assets_root`. `None` when the project
    /// declares no `assets_root` or has no known source directory.
    pub fn assets_root_dir(&self) -> Option<PathBuf> {
        let assets_root = self.workspace.project.as_ref()?.assets_root.as_ref()?;
        Some(self.source_dir.as_ref()?.join(assets_root))
    }
}

/// Per-project state, keyed by project directory path in [`CanvasView`].
/// Each open project carries its own board tabs, viewport (zoom) state,
/// scroll handles, and element-id generation so that switching between
/// projects preserves each project's independent canvas state.
pub struct ProjectState {
    /// The loaded and validated project data.
    pub loaded: LoadedProject,
    /// Unique generation for this project instance. Part of every emitted
    /// frame element id prefix, so element identity and inner scroll state
    /// from one project can never collide with another.
    pub generation: u64,
    /// Board tabs of this project; the active tab selects the board shown
    /// in the canvas.
    pub tabs: BoardTabs,
    /// Phase 3b-2: the live-update state of a store-opened project — the
    /// record-id index and render cache the live bridge maintains. `None`
    /// for filesystem-opened projects (no record ids, no live bridge).
    pub db: Option<DbProjectState>,
    /// Phase 3b-2: bumped on every applied live change; part of the tree
    /// sync key so content changes rebuild the component tree.
    pub(crate) content_revision: u64,
    /// GPUI-side frame-plan cache (issues #58, #74): each entry holds the
    /// scale-independent plan AND the converted subtree for one app-color
    /// fingerprint. The render path borrows this behind a `RefCell` because
    /// it holds `&self`; the live bridge invalidates planning through
    /// `content_revision`, while editor-color changes invalidate only the
    /// cached conversion via the fingerprint comparison on hit.
    pub(crate) plan_cache: std::cell::RefCell<custom_canvas::FramePlanCache>,
    /// View-owned shaping cache (issue #61), shared into the canvas element
    /// every render by `Rc` clone (the element is rebuilt each frame; the
    /// cache must survive across frames). Keyed on the shaping inputs
    /// themselves, so live-bridge content changes invalidate automatically.
    pub(crate) shaping_cache: std::rc::Rc<std::cell::RefCell<custom_canvas::ShapingCache>>,
    /// Per-board viewport (zoom scale) state, keyed by stable board path.
    /// Preserved when switching board tabs within this project.
    pub viewports: ViewportStore,
    /// Per-board scroll handles, keyed by stable board path. Each board's
    /// scroll container tracks its own handle so the scroll offset is
    /// preserved independently per board when switching tabs.
    pub scroll_handles: std::collections::HashMap<String, ScrollHandle>,
    /// Last resolved scroll-viewport size per board, in screen pixels,
    /// Viewport size cache per board, keyed by board path. Written only by
    /// the render path (behind a `RefCell` because render holds `&self`):
    /// later renders track the size for the zero-bounds margin fallback.
    pub(crate) viewport_sizes: std::cell::RefCell<std::collections::HashMap<String, (f32, f32)>>,
    /// Boards whose initial scroll offset was already set (wave C'). The
    /// first prepaint with resolved bounds positions the viewport at the
    /// placements bbox top-left; later frames never touch the offset, so
    /// per-board scrolling is preserved. Shared with the `OwnerHitbox`
    /// prepaint via `Rc`.
    pub(crate) offset_initialized:
        std::rc::Rc<std::cell::RefCell<std::collections::HashSet<String>>>,
    /// Per-frame (inner) scroll registry, keyed by the injectively
    /// namespaced element id. Lives behind a `RefCell` so the `&self`
    /// render path can retain handles.
    pub(crate) frame_scroll_handles:
        std::cell::RefCell<std::collections::HashMap<String, frame_plan::FrameScrollEntry>>,
    /// Issue #42: per-placement player view state (play active), keyed
    /// by [`player::placement_key`]. Behind a `RefCell` so the `&self`
    /// render path reads the play flag for the always-visible chrome.
    /// Shared through `Rc` (issue #46 step 2): the fullscreen window
    /// clones this `Rc` into its [`fullscreen::FullscreenFrameView`], so
    /// both windows' scroll routers read the SAME play flags (entering
    /// fullscreen activates play on the board; Esc never writes back).
    pub(crate) frame_view: std::rc::Rc<std::cell::RefCell<player::FrameViewStore>>,
    /// Issue #42: the player-button hit rects the canvas engine
    /// publishes at prepaint (cleared by the view at render time,
    /// republished every frame), read by the capture-phase click router
    /// at event time. Shared through `Rc` so the chrome plans and the
    /// click capture element reach the same sink.
    pub(crate) player_button_hits: std::rc::Rc<std::cell::RefCell<Vec<player::PlayerButtonHit>>>,
    /// Hitbox state of this project's ACTIVE board scroll area, filled at
    /// prepaint and read by the scroll router at event time.
    pub(crate) board_owner: std::rc::Rc<std::cell::RefCell<OwnerHitState>>,
    /// Wave D': per-board component-tree state (expansion + selection),
    /// keyed by stable board path. Preserved across board switches; the
    /// wave-E' inspector reads the selection.
    pub(crate) tree: std::collections::HashMap<String, BoardTreeState>,
    /// Issue #83: the placement screen rects the canvas engine
    /// publishes at prepaint (cleared by the view at render time,
    /// republished every frame), read by the click handler at event
    /// time. Each entry is `(placement_id, screen_bounds)` in board
    /// order (later = topmost). Shared through `Rc` so the canvas
    /// element and the click handler reach the same sink.
    pub(crate) selection_hits:
        std::rc::Rc<std::cell::RefCell<Vec<(String, gpui_kit::Bounds<gpui_kit::Pixels>)>>>,
    /// Issue #85: live drag offset for visual feedback during
    /// drag-to-move. `(placement_id, dx, dy)` in board-logical
    /// coordinates. Applied to the placement's rect during render;
    /// cleared on drag commit or cancel.
    pub(crate) drag_offset: std::cell::RefCell<Option<(String, f32, f32)>>,
    /// Issue #86: live resize rect for visual feedback during
    /// resize drag. `(placement_id, x, y, w, h)` in board-logical
    /// coordinates — the full predicted rect, not just a delta, so
    /// edge/corner handles that also move the origin render
    /// correctly. Applied during render; cleared on commit or cancel.
    pub(crate) resize_offset: std::cell::RefCell<Option<(String, f32, f32, f32, f32)>>,
}

/// Phase 3b-2: the store identity and live-update state of an open project
/// (present only for projects opened from the embedded store).
pub struct DbProjectState {
    /// The project short name (the key the store getters take).
    pub name: String,
    /// The record-id index the live bridge maintains.
    pub index: RecordIndex,
    /// The render cache, behind a `RefCell` because the render path holds
    /// `&self` while the bridge mutates it from update tasks.
    pub cache: std::cell::RefCell<RenderCache>,
    /// Whether the live bridge has finished subscribing every observable
    /// table and run its initial resync. Set by the bridge task; readers
    /// (the driver test) use it to order writes after the bridge is
    /// listening, so a write can never land in the open→subscribe window
    /// where no receiver exists yet.
    pub live_ready: bool,
}

impl ProjectState {
    /// Create a new project state from a loaded project. Assigns a unique
    /// generation and pre-creates scroll handles for all boards.
    pub fn new(loaded: LoadedProject, generation: u64) -> Self {
        let mut scroll_handles = std::collections::HashMap::new();
        for (board_path, _) in &loaded.workspace.boards {
            scroll_handles.insert(board_path.clone(), ScrollHandle::new());
        }
        let tabs = BoardTabs::from_workspace(&loaded.workspace);
        Self {
            loaded,
            generation,
            tabs,
            db: None,
            content_revision: 0,
            plan_cache: std::cell::RefCell::new(custom_canvas::FramePlanCache::new()),
            shaping_cache: std::rc::Rc::new(std::cell::RefCell::new(
                custom_canvas::ShapingCache::new(),
            )),
            viewports: ViewportStore::new(),
            scroll_handles,
            viewport_sizes: std::cell::RefCell::new(std::collections::HashMap::new()),
            offset_initialized: std::rc::Rc::new(std::cell::RefCell::new(
                std::collections::HashSet::new(),
            )),
            frame_scroll_handles: std::cell::RefCell::new(std::collections::HashMap::new()),
            frame_view: std::rc::Rc::new(std::cell::RefCell::new(player::FrameViewStore::new())),
            player_button_hits: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            board_owner: std::rc::Rc::new(std::cell::RefCell::new(OwnerHitState::default())),
            tree: std::collections::HashMap::new(),
            selection_hits: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            drag_offset: std::cell::RefCell::new(None),
            resize_offset: std::cell::RefCell::new(None),
        }
    }

    /// Issue #42: reset one placement's VIEW state — its inner scroll
    /// offsets (every retained scroller entry of the placement back to
    /// (0, 0)) and its [`player::FrameViewState`] (play active;
    /// component states join this state when interactivity lands — no
    /// component state can change yet). Content edits are never
    /// reverted. Board zoom/pan is BOARD-scoped shared state
    /// ([`ViewportStore`] is keyed by board path), not per-frame state,
    /// so a per-frame reset deliberately does not touch it.
    ///
    /// Pure state manipulation (no window, no notify): unit-tested
    /// without a window; the view's button handler wraps this with
    /// gesture-latch clearing and `cx.notify()`. Returns whether
    /// anything changed.
    pub(crate) fn reset_frame_view(&mut self, board_path: &str, placement_id: &str) -> bool {
        let mut changed = false;
        for entry in self.frame_scroll_handles.borrow().values() {
            if entry.board_path == board_path && entry.placement_id == placement_id {
                let offset = entry.handle.offset();
                if offset.x.as_f32() != 0.0 || offset.y.as_f32() != 0.0 {
                    entry
                        .handle
                        .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
                    changed = true;
                }
            }
        }
        let key = player::placement_key(board_path, placement_id);
        if self.frame_view.borrow_mut().reset(&key) {
            changed = true;
        }
        changed
    }

    /// The display name of this project, from `workspace.project.meta.name`.
    /// Falls back to the project id, then to "Untitled Project".
    pub fn display_name(&self) -> &str {
        self.loaded
            .workspace
            .project
            .as_ref()
            .map(|p| p.meta.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled Project")
    }
}

/// The outcome of attempting to open a project directory. Pure: no GUI,
/// no picker, no I/O beyond the project directory read itself.
#[derive(Debug)]
pub enum OpenProjectResult {
    /// The project loaded, validated clean (no Error-severity findings),
    /// and the theme set built successfully.
    Opened(LoadedProject),
    /// `load_project` failed; the message is ready for a dialog.
    LoadFailed(String),
    /// Error-severity validation findings block opening; each line is
    /// formatted via [`IrError::format_finding`] and ready for a dialog.
    /// Warnings are ignored this wave.
    ValidationBlocked(Vec<String>),
    /// `ThemeSet::new` failed; the message is ready for a dialog.
    ThemeFailed(String),
}

/// Attempt to load and validate a project directory. Pure and testable
/// without a display or the native picker.
///
/// The picked file's parent directory is the project directory; callers
/// pass that directory. On success returns [`OpenProjectResult::Opened`]
/// with the workspace and theme set; on any failure returns the
/// corresponding variant with dialog-ready message(s).
///
/// Since issue #81 the GUI open flow ingests the directory into the
/// embedded store ([`Store::ingest_workspace`]) and opens from the DB;
/// this function remains as the pure load+validate path used by CLI,
/// tests, and the ingest flow's filesystem load step.
pub fn try_open_project(dir: &Path) -> OpenProjectResult {
    let workspace = match load_project(dir) {
        Ok(ws) => ws,
        Err(e) => return OpenProjectResult::LoadFailed(e.to_string()),
    };
    match validate_loaded(workspace, Some(dir.to_path_buf())) {
        Ok(loaded) => OpenProjectResult::Opened(loaded),
        Err(failure) => failure,
    }
}

/// The shared open pipeline (Phase 3b-2): validate a loaded workspace and
/// build its theme set. Used by both the filesystem flow
/// ([`try_open_project`]) and the store flow (`live_bridge`), so both open
/// paths validate identically.
fn validate_loaded(
    workspace: Workspace,
    source_dir: Option<PathBuf>,
) -> Result<LoadedProject, OpenProjectResult> {
    let findings = validate_workspace(&workspace);
    let errors: Vec<String> = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .map(IrError::format_finding)
        .collect();
    if !errors.is_empty() {
        return Err(OpenProjectResult::ValidationBlocked(errors));
    }

    let themes = match ThemeSet::new(&workspace.themes) {
        Ok(set) => set,
        Err(e) => return Err(OpenProjectResult::ThemeFailed(e.to_string())),
    };

    Ok(LoadedProject {
        workspace,
        themes,
        source_dir,
    })
}

/// Environment variable of the dev/test auto-open affordance: when set to a
/// project directory, [`CanvasView::new`] ingests that directory into the
/// embedded store and opens the project from the DB at startup (Phase
/// 3b-2), through the same validate/theme pipeline as the picker flow. The
/// gpui-kit driver cannot operate the native file picker, so driver-driven
/// visual verification uses this variable instead.
pub const AUTO_OPEN_ENV: &str = "PROTO_CANVAS_PROJECT";

/// Pure classification of an awaited file-picker result (the receiver of
/// `cx.prompt_for_paths`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerOutcome {
    /// The user picked one or more files.
    Picked(Vec<PathBuf>),
    /// The user cancelled the picker: a silent no-op.
    Cancelled,
    /// The picker channel was canceled (the picker never responded): a
    /// silent no-op.
    ChannelCanceled,
    /// The platform failed to open the picker; the message is ready for an
    /// alert dialog.
    PlatformError(String),
}

/// Classify the awaited result of a `prompt_for_paths` receiver:
///
/// - outer `Err` — the channel was canceled: [`PickerOutcome::ChannelCanceled`];
/// - inner `Err` — the platform failed to open the picker:
///   [`PickerOutcome::PlatformError`];
/// - `Ok(None)` — the user cancelled: [`PickerOutcome::Cancelled`];
/// - `Ok(Some)` — the user picked files: [`PickerOutcome::Picked`].
///
/// Generic over both error types so the decision stays pure and
/// unit-testable without gpui types.
fn classify_picker_outcome<E: std::fmt::Display, C>(
    result: Result<Result<Option<Vec<PathBuf>>, E>, C>,
) -> PickerOutcome {
    match result {
        Ok(Ok(Some(paths))) => PickerOutcome::Picked(paths),
        Ok(Ok(None)) => PickerOutcome::Cancelled,
        Ok(Err(error)) => PickerOutcome::PlatformError(error.to_string()),
        Err(_) => PickerOutcome::ChannelCanceled,
    }
}

/// Pure, unit-testable board tab state for the canvas.
///
/// One tab per board of the open project, in `workspace.boards` order.
/// The tab label is the board's `meta.title` when present, else `meta.id`.
/// The active-tab index is always valid for the current tab list:
/// building or resetting from a workspace selects the first board, and
/// selecting an out-of-range index is ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardTabs {
    /// Tab labels in board order.
    labels: Vec<String>,
    /// Workspace-relative paths of the boards behind the tabs, parallel to
    /// `labels`. Used to find the active board for the wave-3 canvas.
    paths: Vec<String>,
    /// Index of the active tab.
    active: usize,
}

impl BoardTabs {
    /// No tabs: no project is open.
    pub fn empty() -> Self {
        Self {
            labels: Vec::new(),
            paths: Vec::new(),
            active: 0,
        }
    }

    /// One tab per board of `workspace`, in board order; the active tab is
    /// the first board.
    pub fn from_workspace(workspace: &Workspace) -> Self {
        let labels = workspace
            .boards
            .iter()
            .map(|(_, board)| {
                board
                    .meta
                    .title
                    .clone()
                    .unwrap_or_else(|| board.meta.id.clone())
            })
            .collect();
        let paths = workspace
            .boards
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        Self {
            labels,
            paths,
            active: 0,
        }
    }

    /// Replace the tabs with those of a newly opened project; the active
    /// tab resets to the first board.
    pub fn reset(&mut self, workspace: &Workspace) {
        *self = Self::from_workspace(workspace);
    }

    /// Replace the tabs with those of `workspace`, preserving the active
    /// board when its path is still present (Phase 3b-2: live updates
    /// rebuild the tabs on board changes without stealing the user's tab).
    pub fn reset_preserving(&mut self, workspace: &Workspace) {
        let active = self.active_path().map(str::to_owned);
        *self = Self::from_workspace(workspace);
        if let Some(path) = active
            && let Some(index) = self.paths.iter().position(|p| p == &path)
        {
            self.active = index;
        }
    }

    /// Tab labels in board order.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Index of the active tab (0 when there are no tabs).
    pub fn active(&self) -> usize {
        self.active
    }

    /// Label of the active tab; `None` when no project is open or the
    /// project has no boards.
    pub fn active_label(&self) -> Option<&str> {
        self.labels.get(self.active).map(String::as_str)
    }

    /// Workspace-relative path of the active tab's board; `None` when
    /// there is no active tab.
    pub fn active_path(&self) -> Option<&str> {
        self.paths.get(self.active).map(String::as_str)
    }

    /// Select a tab by index. An out-of-range index is ignored and returns
    /// `false`; the active tab is unchanged.
    pub fn select(&mut self, index: usize) -> bool {
        if index < self.labels.len() {
            self.active = index;
            true
        } else {
            false
        }
    }
}

/// Root view of the canvas window.
///
/// Holds the [`TitleBar`] with a home button (LayoutDashboard icon) and
/// one tab per open project (each with a close button), plus an "Open"
/// button. Below the title bar, the wave-C' dock area holds the Boards
/// panel (left dock) and the Canvas panel (center); the board TabBar was
/// removed in wave C' (D4). The content region shows the active board's
/// canvas (wave 3), or a home/empty state when no project is active.
///
/// The app chrome follows the system appearance (wave 5): the view retains
/// the window-appearance observer registered in [`CanvasView::new`] so the
/// gpui-component theme stays in sync with the window appearance.
///
/// Wave 6 adds canvas-only zoom: each project carries its own per-board
/// viewport state keyed by stable board path (preserved across tab
/// switches within a project); [`canvas_focus`] backs the canvas region's
/// focus; the zoom actions are handled by [`CanvasView::zoom_in`],
/// [`CanvasView::zoom_out`], [`CanvasView::zoom_reset`] and
/// [`CanvasView::zoom_fit`].
pub struct CanvasView {
    /// All open projects, keyed by project directory path.
    projects: std::collections::HashMap<PathBuf, ProjectState>,
    /// Order of open projects for tab display (project directory paths).
    project_order: Vec<PathBuf>,
    /// Currently active project directory path. `None` means the home
    /// screen is shown (no project selected).
    active_project: Option<PathBuf>,
    /// Counter for assigning unique generations to newly opened projects.
    /// Each project gets its own generation so element IDs never collide
    /// across projects.
    next_generation: u64,
    /// Focus handle for the canvas region. Clicking the canvas focuses it;
    /// zoom shortcuts fire only while it owns focus (key context).
    canvas_focus: FocusHandle,
    /// Shared prepaint sequence counter for owner hitboxes (Wave A2):
    /// every [`OwnerHitbox`] allocates the next sequence at prepaint, so
    /// the router can pick the topmost (latest painted) hovered owner.
    owner_counter: std::rc::Rc<std::cell::Cell<u64>>,
    /// Whether the Space key is currently held (wave 7). Tracked via
    /// key down/up events on the canvas region; requires canvas focus.
    space_held: bool,
    /// Whether a pan drag is currently in progress (wave 7).
    pan_active: bool,
    /// Which mouse button started the current pan drag.
    pan_button: Option<MouseButton>,
    /// Last mouse position during the current pan drag (window coords).
    pan_last_position: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    /// Time of the last handled PinchEvent (wave 7). Used to suppress
    /// the duplicate Ctrl+ScrollEvent that some platforms emit for the
    /// same physical trackpad pinch, preventing double zoom.
    last_pinch_instant: Option<std::time::Instant>,
    /// Board path captured when a pan drag starts (wave 7). The pan
    /// applies to this board for its entire duration, even if the active
    /// tab changes mid-drag. Prevents pan migration to another board.
    pan_board_path: Option<String>,
    /// Issue #85: placement drag state for drag-to-move. `None` when no
    /// placement drag is in progress.
    drag_state: Option<DragState>,
    /// Issue #86: placement resize state. `None` when no resize is in
    /// progress.
    resize_state: Option<ResizeState>,
    /// Scroll gesture owner latch: the owner selected at the start of the
    /// current scroll gesture, kept fixed for the whole gesture so that
    /// content moving under the pointer (board pan, inner scroll) cannot
    /// change the owner mid-gesture. Cleared on zero-delta events, zoom
    /// modifier, gesture timeout, or gesture state reset.
    scroll_gesture_owner: Option<scroll_router::ScrollOwner>,
    /// Time of the last scroll event in the current gesture. Used with
    /// [`SCROLL_GESTURE_TIMEOUT`] to detect gesture boundaries: a gap
    /// longer than the timeout starts a new gesture.
    scroll_gesture_last_instant: Option<std::time::Instant>,
    /// Retains the window-appearance observer registered in
    /// [`CanvasView::new`]; dropping it would unsubscribe the callback.
    /// Never read — the subscription's drop is the unsubscribe.
    _appearance_subscription: Subscription,
    /// Retains the canvas-blur subscription (wave 7). Clears gesture
    /// state when the canvas loses focus (dialog, other view, etc.).
    _blur_subscription: Subscription,
    /// Retains the window-activation subscription (wave 7). Clears
    /// gesture state when the window is deactivated by the OS.
    _activation_subscription: Subscription,
    /// Wave C': dock area in the content region below the top bar. The
    /// area holds the panel entities (Boards in the left dock, Canvas in
    /// the center) through its layout, so no separate fields are needed.
    dock_area: Entity<DockArea>,
    /// Wave D': the component tree's retained state. Items are rebuilt by
    /// [`CanvasView::sync_tree`] whenever the active project or board
    /// changes; the Tree panel renders from this entity.
    tree_state: Entity<TreeState>,
    /// Wave D': key of the last synced tree — (project dir, board path,
    /// generation, content revision). `sync_tree` rebuilds only when it
    /// changes; the content revision (Phase 3b-2) makes live-update content
    /// changes rebuild the tree too.
    tree_synced: Option<(PathBuf, String, u64, u64)>,
    /// Wave D': item-id keyed row info of the currently synced tree
    /// (selection mapping + kind suffixes). Shared with the Tree panel's
    /// row renderer via `Rc`.
    tree_rows: std::rc::Rc<std::collections::HashMap<String, RowInfo>>,
    /// Retains the wave-D' tree event subscription (expansion tracking).
    /// Never read — the subscription's drop is the unsubscribe.
    _tree_event_subscription: Subscription,
    /// Retains the wave-D' tree observe subscription (selection tracking).
    /// Never read — the subscription's drop is the unsubscribe.
    _tree_observe_subscription: Subscription,
    /// Phase 3b-2: the embedded store, opened lazily on first DB use (the
    /// auto-open flow or a store project open). Shared with the bridge
    /// tasks through `Arc`.
    pub(crate) store: Option<std::sync::Arc<Store>>,
    /// Phase 3b-2: the live-query hub over the store.
    pub(crate) live_hub: Option<std::sync::Arc<LiveHub>>,
    /// Phase 3b-2: whether a store open is in flight (a second request
    /// while opening is dropped — the auto-open is the only startup op).
    pub(crate) store_open_pending: bool,
    /// Phase 3b-2: the store directory (see `live_bridge::default_store_path`).
    pub(crate) store_path: PathBuf,
    /// Phase 4: the in-process MCP server over the same store, started when
    /// the store opens (unless `PROTO_MCP=0`). The `gui` feature implies
    /// `mcp`; the gate keeps the canvas compilable without it.
    #[cfg(feature = "mcp")]
    pub(crate) mcp_server: Option<crate::mcp::McpServer>,
    /// Issue #80: whether the runtime frame-time profiling HUD is
    /// enabled (Debug > Profiling Overlay, or Cmd/Ctrl+Shift+P). Mirrors
    /// the live probe's enabled flag;
    /// [`CanvasView::toggle_profiling`] is the single writer of both.
    profiling_enabled: bool,
    /// Test-only observation hook (driver-gated): when set, the canvas
    /// element is built with this probe attached, so driver tests can
    /// assert what the paint pass actually drew (e.g. the selection
    /// highlight) through the real view → panel → paint path.
    #[cfg(all(test, feature = "driver"))]
    pub(crate) test_probe: Option<std::rc::Rc<custom_canvas::Probe>>,
    /// Test-only: force the legacy top-left home init (scale untouched)
    /// instead of the fit-all home view, for fixture tests that assert
    /// screen coordinates derived from scale 1.0. Reads as false in
    /// non-test builds.
    #[cfg(test)]
    pub(crate) test_legacy_home_init: bool,
    /// Issue #80: the app-wide live frame-time probe, lent into the
    /// canvas element each render while profiling is enabled (the same
    /// ownership pattern as `owner_counter` / the shaping cache). When
    /// profiling is disabled no probe is attached and no clock reads
    /// execute.
    live_probe: std::rc::Rc<custom_canvas::LiveFrameProbe>,
    /// Issue #80: weak handle to the Canvas panel entity, used to drive
    /// the profiling frame loop (see [`CanvasView::render`]). The frame
    /// callback must notify the PANEL, not this view: the dock embeds
    /// panels as CACHED views (gpui-component `tab_panel.rs`:
    /// `.child(panel.cached(..))`) and GPUI's `mark_view_dirty` dirties
    /// only the notified view and its ANCESTORS — notifying CanvasView
    /// would re-render this view but leave the cached panel subtree
    /// (which rebuilds the board content and opens the probe's frame
    /// entry) untouched. Notifying the panel dirties it AND its
    /// ancestors (this view included), so both re-render each driven
    /// frame. Weak so the panel's lifetime stays owned by the dock area.
    profiling_panel: WeakEntity<panels::CanvasPanel>,
    /// Issue #89: the inspector edit rejection (validation or persist
    /// failure) the Inspector panel renders inline under the offending
    /// field. `None` when the last edit applied cleanly. Scoped to the
    /// subject it belongs to, so a stale error never renders under
    /// another selection's same-named field.
    pub(crate) inspector_error: Option<panels::InspectorError>,
}

/// Map one component-tree model row to a gpui-kit tree item, applying the
/// stored expansion state (wave D'). Rows with children are folders by the
/// `TreeItem` contract; leaves stay leaves.
fn tree_item(row: &TreeRow, expanded: &std::collections::HashSet<String>) -> TreeItem {
    let mut item = TreeItem::new(row.item_id.clone(), row.label.clone())
        .expanded(expanded.contains(&row.item_id));
    for child in &row.children {
        item = item.child(tree_item(child, expanded));
    }
    item
}

/// The app menu bar (issue #80): the wave-C' File menu plus the Debug
/// menu whose checkable "Profiling Overlay" item toggles the runtime
/// frame-time profiling HUD. Pure builder so the checked state is
/// unit-testable without a window; `CanvasView::new` and
/// [`CanvasView::toggle_profiling`] both build the bar through here.
///
/// `set_menus` replaces the WHOLE app-wide menu bar (on macOS it
/// rebuilds the native NSMenu bar), so every call must re-include all
/// menus — the File menu included. The checkmark refresh works by
/// re-calling `set_menus` with the current state: verified against
/// gpui_platform_macos 0.3.0 (`set_menus` -> `create_menu_bar` ->
/// `setMainMenu:`; the checked flag is baked into each NSMenuItem at
/// creation via `setState(NSControlStateValueOn)`), while the
/// platform's validate-menu callback only gates enabled state, never
/// the checkmark.
///
/// Multi-window caveat (review P7): the menu bar is app-wide while the
/// toggle state is per-`CanvasView`, so with more than one canvas
/// window the checkmark would reflect whichever view toggled last.
/// Accepted: the app opens a single canvas window today.
fn canvas_menus(profiling_enabled: bool) -> [Menu; 2] {
    [
        Menu::new("File").items([
            MenuItem::action("Open", OpenProject),
            MenuItem::action("Save", SaveProject),
        ]),
        Menu::new("Debug").items([
            MenuItem::action("Profiling Overlay", ToggleProfiling).checked(profiling_enabled)
        ]),
    ]
}

impl CanvasView {
    /// Create the root view. Called once per window by
    /// [`gpui_kit::open_window`], which wraps it in the kit `Root`.
    ///
    /// System-following app appearance (wave 5): the gpui-component theme is
    /// synced with the window's appearance once here, and a window-appearance
    /// observer re-syncs it on every later appearance change. The observer's
    /// [`Subscription`] is retained in the view; dropping it unsubscribes.
    /// The theme change refreshes every window, so the chrome re-renders with
    /// the new semantic tokens.
    ///
    /// Dev/test entry point: when the [`AUTO_OPEN_ENV`] environment variable
    /// is set, its value is treated as a project directory, ingested into
    /// the embedded store, and opened from the DB at startup (Phase 3b-2;
    /// success stores the project and rebuilds the tabs, failure shows the
    /// same alert dialogs).
    ///
    /// The apply is deferred through a spawned task: dialogs need the kit
    /// `Root`'s component window state, which only exists after this
    /// constructor returns.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Theme::sync_system_appearance(Some(&mut *window), cx);
        let appearance_subscription =
            cx.observe_window_appearance(&mut *window, |_view, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            });

        // Wave 6: canvas-only keyboard zoom. Bindings are scoped to the
        // canvas key context so they fire only while the canvas owns focus.
        // `cmd` is the platform modifier (Cmd on macOS); `ctrl` is bound
        // alongside for Windows/Linux and for users who prefer it on macOS.
        // Both `=` and `shift-=` are bound for zoom in because on a US
        // keyboard `+` is Shift+=.
        cx.bind_keys([
            KeyBinding::new("cmd-=", ZoomIn, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("ctrl-=", ZoomIn, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("cmd-shift-=", ZoomIn, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("ctrl-shift-=", ZoomIn, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("cmd--", ZoomOut, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("ctrl--", ZoomOut, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("cmd-0", ZoomReset, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("ctrl-0", ZoomReset, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("cmd-shift-0", ZoomFit, Some(CANVAS_KEY_CONTEXT)),
            KeyBinding::new("ctrl-shift-0", ZoomFit, Some(CANVAS_KEY_CONTEXT)),
            // Wave C' (D12): Open is global (no key context) so it fires
            // from the home screen and from any panel, like the menu item.
            KeyBinding::new("cmd-o", OpenProject, None),
            KeyBinding::new("ctrl-o", OpenProject, None),
            // Issue #82: Save is global like Open, firing from anywhere.
            KeyBinding::new("cmd-s", SaveProject, None),
            KeyBinding::new("ctrl-s", SaveProject, None),
            // Issue #80: the profiling overlay toggle is global (no key
            // context) like OpenProject, so it fires from anywhere,
            // matching the Debug menu item's dispatch path. Decision
            // (review P7): kept global for consistency with cmd-o —
            // accepted tradeoff: like cmd-o, it also fires while typing
            // in a text field (toggling the overlay mid-typing is
            // harmless and reversible).
            KeyBinding::new("cmd-shift-p", ToggleProfiling, None),
            KeyBinding::new("ctrl-shift-p", ToggleProfiling, None),
        ]);

        let canvas_focus = cx.focus_handle().tab_stop(true);

        // Wave 7: clear gesture state when the canvas loses focus or the
        // window is deactivated, so space_held/pan_active never go stale.
        let blur_subscription = cx.on_blur(&canvas_focus, window, |view, _window, cx| {
            view.clear_gesture_state(cx);
        });
        let activation_subscription = cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() {
                view.clear_gesture_state(cx);
            }
        });

        // Wave C' (D12 revised): native File > Open menu alongside the top
        // bar's Open button. The action dispatches through the focus path
        // to the root's on_action handler; the key bindings above are global.
        // Issue #80: the Debug menu carries the checkable Profiling Overlay
        // item. The checkmark is refreshed by re-calling `set_menus` on
        // toggle — verified against gpui_platform_macos 0.3.0: `set_menus`
        // rebuilds the whole native menu bar (`create_menu_bar` ->
        // `setMainMenu:`) and the checked state is baked into each
        // NSMenuItem at creation (`setState(NSControlStateValueOn)`); the
        // platform's validate-menu callback only gates ENABLED state, never
        // the checkmark, so re-setting the menus is the correct refresh.
        // Note `set_menus` replaces the app-wide menu bar, so the File menu
        // is always re-included here.
        cx.set_menus(canvas_menus(false));

        // Wave C': dock area in the content region. Panels delegate to this
        // view through a weak handle created here, before Self exists.
        // The Canvas panel is wrapped in a `panel_handle` so the skin
        // recovers its presentation (`Panel::title_bar` false: the center
        // keeps the full region with no title strip); the Boards and Tree
        // panels stay bare entities, whose fallback chrome draws their
        // `panel_name` ("Boards", "Tree") as the title.
        let weak_self = cx.weak_entity();
        let boards_panel = panels::BoardsPanel::new(weak_self.clone(), cx);
        let tree_panel = panels::TreePanel::new(weak_self.clone(), cx);
        let primitives_panel = panels::PrimitivesPanel::new(weak_self.clone(), cx);
        let inspector_panel = panels::InspectorPanel::new(weak_self.clone(), cx);
        let canvas_panel = panels::CanvasPanel::new(weak_self, cx);
        // Issue #80: retained for the profiling frame-loop drive (see the
        // `profiling_panel` field doc).
        let profiling_panel = canvas_panel.downgrade();
        // Wave D': retained tree state, plus the subscriptions that keep
        // the per-board expansion and selection in the project state.
        let tree_state = cx.new(|cx| TreeState::new(cx));
        let tree_event_subscription = cx.subscribe(&tree_state, |view, _state, event, cx| {
            view.on_tree_event(event, cx);
        });
        let tree_observe_subscription = cx.observe(&tree_state, |view, _state, cx| {
            view.on_tree_selection_changed(cx);
        });
        let (dock_area, _skin) = DockSkin::dock_area("canvas-dock", Some(1), window, cx);
        dock_area.update(cx, |area, cx| {
            area.set_center(
                DockLayout::tabs().panel_view(panel_handle(canvas_panel.clone()), cx),
                window,
                cx,
            );
            // Wave D': the left dock stacks the Boards list above the
            // component Tree in a vertical split. The dock skin renders a
            // draggable divider between the split children, so either pane
            // can be resized; the Boards slot starts at 140px and the Tree
            // takes the remainder.
            area.set_dock(
                DockPlacement::Left,
                DockLayout::v_split()
                    .child(
                        DockLayout::tabs().panel(boards_panel.clone()),
                        Some(px(140.0)),
                    )
                    .child(
                        DockLayout::v_split()
                            .child(DockLayout::tabs().panel(tree_panel.clone()), None)
                            .child(
                                DockLayout::tabs().panel(primitives_panel.clone()),
                                Some(px(200.0)),
                            ),
                        None,
                    ),
                window,
                cx,
            );
            // v5 proposal: the left dock starts at ~280px.
            area.set_dock_size(DockPlacement::Left, px(280.0), window, cx);
            // Issue #88: the right dock holds the Inspector panel.
            area.set_dock(
                DockPlacement::Right,
                DockLayout::tabs().panel(inspector_panel.clone()),
                window,
                cx,
            );
            area.set_dock_size(DockPlacement::Right, px(240.0), window, cx);
        });

        let mut view = Self {
            projects: std::collections::HashMap::new(),
            project_order: Vec::new(),
            active_project: None,
            next_generation: 0,
            canvas_focus,
            owner_counter: std::rc::Rc::new(std::cell::Cell::new(0)),
            space_held: false,
            pan_active: false,
            pan_button: None,
            pan_last_position: None,
            last_pinch_instant: None,
            pan_board_path: None,
            drag_state: None,
            resize_state: None,
            scroll_gesture_owner: None,
            scroll_gesture_last_instant: None,
            _appearance_subscription: appearance_subscription,
            _blur_subscription: blur_subscription,
            _activation_subscription: activation_subscription,
            dock_area,
            tree_state,
            tree_synced: None,
            tree_rows: std::rc::Rc::new(std::collections::HashMap::new()),
            _tree_event_subscription: tree_event_subscription,
            _tree_observe_subscription: tree_observe_subscription,
            store: None,
            live_hub: None,
            store_open_pending: false,
            store_path: live_bridge::default_store_path(),
            #[cfg(feature = "mcp")]
            mcp_server: None,
            // Issue #80: profiling starts disabled — no probe attached,
            // no clock reads, no driven frames.
            profiling_enabled: false,
            #[cfg(all(test, feature = "driver"))]
            test_probe: None,
            #[cfg(test)]
            test_legacy_home_init: false,
            live_probe: std::rc::Rc::new(custom_canvas::LiveFrameProbe::new()),
            profiling_panel,
            inspector_error: None,
        };
        // Dev/test entry point (Phase 3b-2): when the [`AUTO_OPEN_ENV`]
        // environment variable is set, its directory is ingested into the
        // embedded store and the project is then opened from the DB through
        // the same pipeline as any store project. The apply is deferred
        // through a spawned task: dialogs need the kit `Root`'s component
        // window state, which only exists after this constructor returns.
        if let Some(dir) = std::env::var_os(AUTO_OPEN_ENV) {
            view.ensure_store(
                window,
                cx,
                live_bridge::PendingStoreOp::IngestAndOpen(PathBuf::from(&dir)),
            );
        }
        view
    }

    /// Apply the outcome of [`try_open_project`] exactly like the picker
    /// flow: on success add the project to the open-projects collection
    /// and make it the active project; on any failure show the matching
    /// alert dialog and leave the current state untouched.
    ///
    /// `dir` is the project directory path, used as the key for the
    /// project in the collection.
    ///
    /// Returns `true` when a project was stored — the caller should notify.
    ///
    /// Test-only since issue #81: the GUI open flow now ingests into the
    /// store via `open_project_filesystem` -> `PendingStoreOp::IngestAndOpen`.
    #[cfg(test)]
    fn apply_open_result(
        &mut self,
        dir: &Path,
        window: &mut Window,
        cx: &mut App,
        result: OpenProjectResult,
    ) -> bool {
        match result {
            OpenProjectResult::Opened(loaded) => {
                self.store_open_project(dir.to_path_buf(), loaded, None, cx)
            }
            failure => {
                show_open_failure(window, cx, failure);
                false
            }
        }
    }

    /// The shared success path of both open flows (Phase 3b-2): store the
    /// project state under `key`, make it the active project, clear gesture
    /// state and rebuild the component tree. `db` carries the live-update
    /// state for store-opened projects (`None` for filesystem opens).
    ///
    /// Returns `true` — a project was stored; the caller should notify.
    fn store_open_project(
        &mut self,
        key: PathBuf,
        loaded: LoadedProject,
        db: Option<DbProjectState>,
        cx: &mut App,
    ) -> bool {
        // If this project is already open, replace its state with a fresh
        // generation (reload). Otherwise add it as new.
        let generation = self.next_generation;
        self.next_generation += 1;
        let mut state = ProjectState::new(loaded, generation);
        state.db = db;
        if !self.projects.contains_key(&key) {
            self.project_order.push(key.clone());
        }
        self.projects.insert(key.clone(), state);
        self.active_project = Some(key);
        // Wave 7: clear gesture state on successful project open
        // so a drag/pinch/scroll cannot migrate to another project.
        self.space_held = false;
        self.pan_active = false;
        self.pan_button = None;
        self.pan_last_position = None;
        self.pan_board_path = None;
        self.last_pinch_instant = None;
        self.scroll_gesture_owner = None;
        self.scroll_gesture_last_instant = None;
        // Wave D': rebuild the component tree for the new project.
        self.sync_tree(cx);
        true
    }

    /// The filesystem open flow (issue #81): prompt for a `project.json`
    /// file, then ingest the picked file's parent directory into the
    /// embedded store and open it from the DB — the same pipeline as the
    /// [`AUTO_OPEN_ENV`] flow. The project becomes editable and persisted.
    /// The Open button itself lists the store's projects
    /// (`live_bridge::CanvasView::open_project`); this flow stays reachable
    /// through the picker dialog's import action.
    fn open_project_filesystem(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open project.json".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match classify_picker_outcome(receiver.await) {
                PickerOutcome::Picked(paths) => {
                    let Some(picked) = paths.into_iter().next() else {
                        return;
                    };
                    let Some(dir) = picked.parent() else {
                        return;
                    };
                    let dir = dir.to_path_buf();

                    // Ingest into the embedded store and open from the DB
                    // (issue #81): the project becomes editable and persisted.
                    let _ = cx.update(|window, app| {
                        let _ = this.update(app, |view, vcx| {
                            view.ensure_store(
                                window,
                                vcx,
                                live_bridge::PendingStoreOp::IngestAndOpen(dir),
                            );
                        });
                    });
                }
                PickerOutcome::PlatformError(message) => {
                    // The platform failed to open the picker at all: surface
                    // it in a dialog instead of dropping it silently.
                    let _ = cx.update(|window, app| {
                        show_error_dialog(window, app, "Cannot open file picker", &message);
                    });
                }
                // Picker cancel and channel cancellation stay silent no-ops.
                PickerOutcome::Cancelled | PickerOutcome::ChannelCanceled => {}
            }
        })
        .detach();
    }

    /// Select the home screen (no active project). The home screen is shown
    /// when no project tab is selected.
    fn select_home(&mut self, cx: &mut Context<Self>) {
        self.active_project = None;
        self.clear_gesture_state(cx);
        // Wave D': clear the component tree on the home screen.
        self.sync_tree(cx);
        cx.notify();
    }

    /// Select a project tab by its directory path. Makes the project the
    /// active one and shows its board tabs and canvas.
    fn select_project(&mut self, dir: &Path, cx: &mut Context<Self>) {
        if self.projects.contains_key(dir) {
            self.active_project = Some(dir.to_path_buf());
            self.clear_gesture_state(cx);
            // Wave D': rebuild the component tree for the newly active
            // project.
            self.sync_tree(cx);
        }
        cx.notify();
    }

    /// Close a project tab. Removes the project from the collection. If the
    /// closed project was active, activates the next project in order (or
    /// home if none remain).
    fn close_project(&mut self, dir: &Path, cx: &mut Context<Self>) {
        if self.projects.remove(dir).is_some() {
            self.project_order.retain(|p| p != dir);
            if self.active_project.as_ref() == Some(&dir.to_path_buf()) {
                // Activate the next project in order, or home if none left.
                self.active_project = self.project_order.first().cloned();
            }
            self.clear_gesture_state(cx);
            // Wave D': rebuild the component tree for the remaining
            // active project (or clear it on home).
            self.sync_tree(cx);
        }
        cx.notify();
    }

    /// The home screen shown when no project is active. Displays a welcome
    /// message and an Open button.
    fn home_screen(&self, cx: &mut Context<Self>, colors: &ColorTokens) -> impl IntoElement {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                Icon::new(IconName::LayoutDashboard)
                    .size_16()
                    .text_color(colors.muted_foreground),
            )
            .child(Label::new("Welcome to Proto").text_color(colors.foreground))
            .child(
                Label::new("Open a project to start designing.")
                    .text_color(colors.muted_foreground),
            )
            .child(
                Button::new("open-project-home")
                    .label("Open Project")
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_project(window, cx);
                    })),
            )
    }

    /// Get a read-only reference to the active project's state, if any.
    fn active_project_state(&self) -> Option<&ProjectState> {
        self.active_project
            .as_ref()
            .and_then(|path| self.projects.get(path))
    }

    /// Get a mutable reference to the active project's state, if any.
    fn active_project_state_mut(&mut self) -> Option<&mut ProjectState> {
        self.active_project
            .as_ref()
            .and_then(|path| self.projects.get_mut(path))
    }

    /// The board path of the active tab in the active project, if any.
    fn active_board_path(&self) -> Option<&str> {
        self.active_project_state()
            .and_then(|p| p.tabs.active_path())
    }

    /// Get or create the scroll handle for a board path in the active
    /// project. Each board has its own retained `ScrollHandle`, so the
    /// scroll offset is preserved independently per board when switching
    /// tabs. Handles are pre-created on project open; this is a fallback
    /// for safety.
    fn scroll_handle_for(&mut self, board_path: &str) -> ScrollHandle {
        if let Some(state) = self.active_project_state_mut() {
            state
                .scroll_handles
                .entry(board_path.to_string())
                .or_insert_with(ScrollHandle::new)
                .clone()
        } else {
            ScrollHandle::new()
        }
    }

    /// Read-only access to a board's scroll handle in the active project.
    /// Returns `None` if there is no active project or the handle has not
    /// been created.
    fn scroll_handle_read(&self, board_path: &str) -> Option<ScrollHandle> {
        self.active_project_state()
            .and_then(|p| p.scroll_handles.get(board_path))
            .cloned()
    }

    /// Zoom in one keyboard step (next stop above the current scale),
    /// preserving the viewport center where geometry permits.
    fn zoom_in(&mut self, _: &ZoomIn, _window: &mut Window, cx: &mut Context<Self>) {
        self.apply_zoom(|v| v.zoom_in(), cx);
    }

    /// Issue #80: toggle the runtime frame-time profiling HUD (Debug >
    /// Profiling Overlay, or Cmd/Ctrl+Shift+P). Flips the view flag and
    /// the live probe's enabled flag together (this method is the single
    /// writer of both) and refreshes the menu bar so the native
    /// checkmark follows the state. The `cx.notify()` schedules the next
    /// frame; that frame's [`CanvasView::render`] schedules a
    /// next-frame callback notifying the canvas panel (legal only
    /// during the draw phases, so the loop kick cannot happen here in
    /// the action handler) — starting the driven-frame loop that keeps
    /// the HUD live (gated on a board being displayed, see
    /// [`CanvasView::render`]). When disabling, no probe is attached on
    /// subsequent renders and no clock reads execute; one
    /// already-scheduled callback may still fire after toggle-off
    /// (harmless — the probe is disabled, so it records nothing), but
    /// the loop terminates because a disabled render schedules no
    /// further callback.
    ///
    /// Profiling-mode overhead (documented per the issue): while enabled
    /// and a board is displayed, every frame pays six `Instant` reads
    /// (build, request_layout, prepaint, compute_layout, paint, frame
    /// start), one bounded ring push per frame, and a continuously
    /// driven frame loop (the app renders even when nothing changed).
    /// All of it stops the moment profiling is disabled.
    fn toggle_profiling(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.profiling_enabled = !self.profiling_enabled;
        self.live_probe.set_enabled(self.profiling_enabled);
        // Refresh the native checkmark: set_menus rebuilds the app-wide
        // menu bar with the current state baked in (see `canvas_menus`).
        cx.set_menus(canvas_menus(self.profiling_enabled));
        cx.notify();
    }

    /// Zoom out one keyboard step (previous stop below the current scale),
    /// preserving the viewport center where geometry permits.
    fn zoom_out(&mut self, _: &ZoomOut, _window: &mut Window, cx: &mut Context<Self>) {
        self.apply_zoom(|v| v.zoom_out(), cx);
    }

    /// Reset the zoom to 100%, preserving the viewport center where
    /// geometry permits.
    fn zoom_reset(&mut self, _: &ZoomReset, _window: &mut Window, cx: &mut Context<Self>) {
        self.apply_zoom(|v| v.reset(), cx);
    }

    /// Fit the board content into the canvas viewport. Needs the resolved
    /// scroll-container bounds, which are only available after layout; when
    /// the action fires before the first paint, the fit is deferred to the
    /// next frame via `window.on_next_frame`.
    fn zoom_fit(&mut self, _: &ZoomFit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.active_board_path().map(str::to_string) else {
            return;
        };
        let scroll_handle = self.scroll_handle_for(&path);
        let bounds = scroll_handle.bounds();
        let vw = bounds.size.width.as_f32();
        let vh = bounds.size.height.as_f32();
        if vw <= 0.0 || vh <= 0.0 {
            // Bounds not resolved yet: defer to after the next frame.
            let weak = cx.weak_entity();
            window.on_next_frame(move |_window, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.zoom_fit_deferred(&path, cx);
                });
            });
            return;
        }
        self.apply_fit(&path, vw, vh, cx);
    }

    /// Deferred fit: bounds are now resolved; recompute and apply. Checks
    /// that the captured board is still the active tab — a tab switch
    /// before the callback runs must not apply stale fit/offset behavior.
    fn zoom_fit_deferred(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.active_board_path() != Some(path) {
            return;
        }
        let scroll_handle = self.scroll_handle_for(path);
        let bounds = scroll_handle.bounds();
        let vw = bounds.size.width.as_f32();
        let vh = bounds.size.height.as_f32();
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        self.apply_fit(path, vw, vh, cx);
    }

    /// Apply a scale transition that preserves the viewport center.
    /// Reads the current scale and scroll offset, computes the new scale
    /// and the anchor-preserving offset, then applies both.
    fn apply_zoom(
        &mut self,
        transition: impl FnOnce(&mut Viewport) -> f32,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.active_board_path().map(str::to_string) else {
            return;
        };
        let Some(state) = self.active_project_state_mut() else {
            return;
        };
        let old_scale = state.viewports.get_or_default(&path).scale();
        let viewport = state.viewports.get_or_create(&path);
        let new_scale = transition(viewport);
        if new_scale == old_scale {
            return;
        }
        let scroll_handle = state
            .scroll_handles
            .entry(path.clone())
            .or_insert_with(ScrollHandle::new)
            .clone();
        // Anchor-preserving offset: keep the viewport center on the same
        // content point. Bounds may be zero before the first paint; in that
        // case skip the offset adjustment (the next zoom will correct it).
        let bounds = scroll_handle.bounds();
        let vw = bounds.size.width.as_f32();
        let vh = bounds.size.height.as_f32();
        if vw > 0.0 && vh > 0.0 {
            let offset = scroll_handle.offset();
            let (nx, ny) = Viewport::anchor_preserving_offset(
                old_scale,
                new_scale,
                vw,
                vh,
                offset.x.as_f32(),
                offset.y.as_f32(),
            );
            // The virtual content origin is the stable constant
            // (board_canvas::VIRTUAL_ORIGIN), so zoom no longer shifts
            // it and the anchor-preserving offset needs no margin
            // correction (the wave-B' dynamic-margin correction was
            // removed with the stable-origin infinite canvas).
            scroll_handle.set_offset(gpui_kit::point(gpui_kit::px(nx), gpui_kit::px(ny)));
        }
        cx.notify();
    }

    /// Apply fit-to-content for the board at `path`: compute the fit scale
    /// from the unscaled content bounds and the resolved viewport size,
    /// set the scale, and reset the scroll offset to the top-left.
    fn apply_fit(&mut self, path: &str, viewport_w: f32, viewport_h: f32, cx: &mut Context<Self>) {
        let Some(state) = self.active_project_state_mut() else {
            return;
        };
        let Some((_, board)) = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(bp, _)| bp == path)
        else {
            return;
        };
        let rects = board_canvas::placement_rects(&state.loaded.workspace, board);
        // Fit the placements bounding box, not the virtual content
        // (which includes the infinite-canvas margin).
        let (min_x, min_y, max_x, max_y) = board_canvas::placements_bbox(&rects);
        let bbox_w = (max_x - min_x).max(1.0);
        let bbox_h = (max_y - min_y).max(1.0);
        let viewport = state.viewports.get_or_create(path);
        viewport.fit(bbox_w, bbox_h, viewport_w, viewport_h);
        // Show the fitted bbox from the top-left of the viewport: the
        // home offset under the stable-origin scheme puts the bbox's
        // top-left exactly at the viewport's top-left. GPUI clamps the
        // offset to [-max_offset, 0]; the fitted bbox always fits.
        let fitted_scale = viewport.scale();
        let virtual_bounds =
            board_canvas::virtual_content_bounds(&rects, viewport_w, viewport_h, fitted_scale);
        let (home_x, home_y) = board_canvas::home_offset(&rects, &virtual_bounds, fitted_scale);
        let scroll_handle = state
            .scroll_handles
            .entry(path.to_string())
            .or_insert_with(ScrollHandle::new)
            .clone();
        scroll_handle.set_offset(gpui_kit::point(gpui_kit::px(home_x), gpui_kit::px(home_y)));
        cx.notify();
    }

    /// Reset the active board's view to home: the home view — fit every
    /// placement into the viewport (capped at 100%), or, when the content
    /// is too large to fit even at MIN_SCALE, MIN_SCALE with the bbox's
    /// left edge padded and vertically centered. Bound to the floating
    /// reset-view button so the user cannot get lost on the infinite
    /// canvas.
    fn reset_view(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_board_path().map(str::to_string) else {
            return;
        };
        {
            let Some(state) = self.active_project_state_mut() else {
                return;
            };
            let Some((_, board)) = state
                .loaded
                .workspace
                .boards
                .iter()
                .find(|(p, _)| p == &path)
            else {
                return;
            };
            let rects = board_canvas::placement_rects(&state.loaded.workspace, board);
            let scroll_handle = state
                .scroll_handles
                .entry(path.clone())
                .or_insert_with(ScrollHandle::new)
                .clone();
            // Viewport size for the home view: resolved bounds, else the
            // size cached by earlier renders, else the fallback (the
            // same chain render_board_canvas uses).
            let bounds = scroll_handle.bounds();
            let (vw, vh) = if bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0
            {
                (bounds.size.width.as_f32(), bounds.size.height.as_f32())
            } else {
                state
                    .viewport_sizes
                    .borrow()
                    .get(&path)
                    .copied()
                    .unwrap_or(FALLBACK_VIEWPORT_SIZE)
            };
            let (scale, home_x, home_y) = board_canvas::home_view(&rects, vw, vh);
            state.viewports.get_or_create(&path).set_scale(scale);
            scroll_handle.set_offset(gpui_kit::point(gpui_kit::px(home_x), gpui_kit::px(home_y)));
        }
        cx.notify();
    }

    // ------------------------------------------------------------------
    // Wave 7: mouse and trackpad gestures
    // ------------------------------------------------------------------

    /// Convert a window-coordinate point to scroll-viewport-local
    /// coordinates using the scroll handle's resolved bounds.
    /// Returns `None` if bounds are not yet resolved (zero size) or if
    /// the point is outside the scroll viewport bounds.
    fn window_to_viewport_local(
        &self,
        board_path: &str,
        window_point: gpui_kit::Point<gpui_kit::Pixels>,
    ) -> Option<(f32, f32)> {
        let handle = self.scroll_handle_read(board_path)?;
        let bounds = handle.bounds();
        let w = bounds.size.width.as_f32();
        let h = bounds.size.height.as_f32();
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        // Only convert if the point is inside the scroll viewport.
        // This prevents Ctrl+scroll over chrome (title bar, tabs,
        // dialogs) from zooming/consuming the board event.
        if !bounds.contains(&window_point) {
            return None;
        }
        Some((
            window_point.x.as_f32() - bounds.origin.x.as_f32(),
            window_point.y.as_f32() - bounds.origin.y.as_f32(),
        ))
    }

    /// Apply a zoom transition anchored at a viewport-local screen point
    /// (wave 7). Computes the new scale, then the anchor-preserving offset.
    fn apply_zoom_at_anchor(
        &mut self,
        board_path: &str,
        anchor_x: f32,
        anchor_y: f32,
        new_scale: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.active_project_state_mut() else {
            return;
        };
        let old_scale = state.viewports.get_or_default(board_path).scale();
        if new_scale == old_scale {
            return;
        }
        state
            .viewports
            .get_or_create(board_path)
            .set_scale(new_scale);
        let scroll_handle = state
            .scroll_handles
            .entry(board_path.to_string())
            .or_insert_with(ScrollHandle::new)
            .clone();
        let offset = scroll_handle.offset();
        let (nx, ny) = Viewport::anchor_preserving_offset_at(
            old_scale,
            new_scale,
            anchor_x,
            anchor_y,
            offset.x.as_f32(),
            offset.y.as_f32(),
        );
        // The virtual content origin is the stable constant
        // (board_canvas::VIRTUAL_ORIGIN), so zoom no longer shifts it
        // and no margin correction applies (removed with the
        // stable-origin infinite canvas).
        scroll_handle.set_offset(gpui_kit::point(gpui_kit::px(nx), gpui_kit::px(ny)));
        cx.notify();
    }

    /// Route a scroll (wheel/trackpad) event to its single owner in the
    /// capture phase (wave 7 zoom, Wave A2 routing + gesture-start latch).
    ///
    /// Wave A2 policy: each physical scroll gesture has exactly one owner,
    /// selected by VISIBLE hit-testing ([`scroll_router::select_owner`]) —
    /// Ctrl/Cmd + wheel keeps board zoom precedence; issue #42 play gate:
    /// an inner scroller whose owning placement's play (preview mode) is
    /// INACTIVE is skipped, so with play inactive scroll gestures over a
    /// frame fall through to the board pan and with play active the
    /// routing below applies unchanged; otherwise the topmost
    /// inner frame scroller whose VISIBLE region (bounds ∩ ancestor clip
    /// masks, paint order and occlusion per GPUI's hit test) contains the
    /// event position AND whose overflow axis can handle the gesture's
    /// primary axis wins (single-axis scrollers are skipped when the
    /// primary axis is orthogonal — vertical-only scrollers do not capture
    /// horizontal board pans); a scroller whose EFFECTIVE MAX OFFSET is
    /// zero on the gesture's primary axis cannot move, so it is skipped
    /// too — the gesture falls through to the next candidate (an outer
    /// scrollable ancestor) or to the board pan, instead of being swallowed
    /// by a scroller that cannot scroll; otherwise the board owns the
    /// gesture (board background and non-scrolling frame content); where
    /// nothing visible is under the pointer (app chrome) there is no owner.
    ///
    /// Gesture-start latch: the owner is selected at the FIRST event of a
    /// non-zoom scroll gesture (non-zero delta, no zoom modifier) and kept
    /// fixed for the whole gesture. Content moving under the pointer —
    /// whether the board is panning or an inner scroller is scrolling —
    /// cannot change the owner mid-gesture. The latch expires after
    /// [`SCROLL_GESTURE_TIMEOUT`] of inactivity, on a zero-delta event, on
    /// a zoom modifier, or when gesture state is cleared (blur, tab
    /// switch, project open).
    ///
    /// Returns `true` when the event was handled — zoom, or a manual scroll
    /// applied to the selected owner's handle — in which case `ScrollCapture`
    /// stops propagation so NO native scroll handler runs (no inner+outer
    /// double scroll, and no board movement at an inner scroller's limit).
    /// Returns `false` only where nothing visible is under the pointer
    /// (app chrome or an occluded region), letting the event propagate
    /// untouched.
    ///
    /// Delta distribution is owner-dependent: inner scrollers replicate
    /// GPUI's native per-axis distribution exactly
    /// ([`scroll_router::native_axis_delta`], gpui-0.3.0
    /// `src/elements/div.rs:3478-3502` under the current defaults
    /// `restrict_scroll_to_axis = false` / `allow_concurrent_scroll =
    /// false`), while the board pans TRANSVERSALLY — it follows the full
    /// trackpad vector on both axes at once
    /// ([`scroll_router::board_pan_delta`]). Both clamp to
    /// `[-max_offset, 0]` per axis (one axis may sit at its limit while
    /// the other keeps moving). The board scroll area is a plain core
    /// div with no painted scrollbar (`scrollbar_width` defaults to
    /// `px(0)`); `cx.notify()` schedules the frame whose prepaint
    /// applies the offset and republishes hitboxes/player-button rects.
    /// Inner frame scrollers use gpui-base `Scrollbar` elements whose
    /// show-on-scroll is detected during their own prepaint — that
    /// still works because real offset changes still notify. The notify
    /// is skipped when the clamped offset is unchanged (issue #60
    /// dedupe, [`scroll_router::offset_effectively_changed`]).
    ///
    /// A Ctrl+ScrollEvent arriving within [`PINCH_SCROLL_SUPPRESS_WINDOW`]
    /// of a handled PinchEvent is consumed (returns `true`) without zooming
    /// to prevent double zoom on platforms that emit both for one pinch.
    fn handle_scroll_capture(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.active_board_path().map(str::to_string) else {
            return false;
        };
        let zoom_modifier = event.modifiers.control || event.modifiers.platform;

        // Compute the pixel delta early so owner selection can filter
        // single-axis inner scrollers that cannot handle the gesture's
        // primary axis (vertical-only scrollers ignore horizontal pans).
        let delta = event.delta.pixel_delta(window.line_height());
        let (delta_x, delta_y) = (delta.x.as_f32(), delta.y.as_f32());
        let has_delta = delta_x != 0.0 || delta_y != 0.0;
        let now = std::time::Instant::now();

        // Gesture-start latch: a non-zoom scroll gesture with non-zero
        // delta keeps the owner selected at its first event for the whole
        // gesture, so content moving under the pointer (board pan or inner
        // scroll) cannot change the owner mid-gesture. The latch expires
        // after SCROLL_GESTURE_TIMEOUT of inactivity, zero-delta events,
        // or a zoom modifier (which switches to the zoom path).
        let mut latch_valid = !zoom_modifier
            && has_delta
            && self.scroll_gesture_owner.is_some()
            && self
                .scroll_gesture_last_instant
                .is_some_and(|t| now.duration_since(t) < SCROLL_GESTURE_TIMEOUT);

        // Zero-delta event: the gesture ended. Clear the latch and let the
        // event propagate (no scrolling to apply).
        if !has_delta {
            self.scroll_gesture_owner = None;
            self.scroll_gesture_last_instant = None;
            return false;
        }

        // A zoom modifier switches to the zoom path; clear any scroll latch.
        if zoom_modifier {
            self.scroll_gesture_owner = None;
            self.scroll_gesture_last_instant = None;
        }

        // Issue #59 latch revalidation: a present Inner(key) entry is
        // honored only while it belongs to the active board and still has a
        // live/routable hitbox. Placement culling retains the entry but
        // invalidates its hitbox; that present-but-not-routable case clears
        // the latch and falls through to fresh hit-testing for THIS event.
        // A MISSING entry is different: preserve the latch so phase 2 runs
        // its missing-entry consume arm without scrolling or board fallback.
        // Board latches are unaffected (the board hitbox is always live).
        if latch_valid {
            let latched_inner = match &self.scroll_gesture_owner {
                Some(scroll_router::ScrollOwner::Inner(key)) => Some(key.clone()),
                _ => None,
            };
            if let Some(key) = latched_inner {
                let routable = self.active_project_state().and_then(|state| {
                    state
                        .frame_scroll_handles
                        .borrow()
                        .get(&key)
                        .map(|entry| entry.is_routable_for(&path))
                });
                if routable == Some(false) {
                    self.scroll_gesture_owner = None;
                    self.scroll_gesture_last_instant = None;
                    latch_valid = false;
                }
            }
        }

        // Phase 1: read-only hit-testing using an immutable borrow.
        // Skipped entirely when the gesture latch is valid.
        let (board_hovered, hovered_inners) = if latch_valid {
            (false, Vec::new())
        } else {
            let Some(state) = self.active_project_state() else {
                return false;
            };
            let board_hovered = state
                .board_owner
                .borrow()
                .hitbox
                .as_ref()
                .is_some_and(|hitbox| hitbox.is_hovered_at(event.position, window));
            let mut hovered_inners: Vec<scroll_router::InnerCandidate> = Vec::new();
            {
                let registry = state.frame_scroll_handles.borrow();
                let view_states = state.frame_view.borrow();
                for (key, entry) in registry.iter() {
                    if entry.board_path != path {
                        continue;
                    }
                    let entry_state = entry.owner.borrow();
                    if let Some(hitbox) = &entry_state.hitbox
                        && hitbox.is_hovered_at(event.position, window)
                    {
                        // The effective max offset (the published custom
                        // metrics when present) feeds the router's
                        // zero-range rule: an owner that cannot move on
                        // the gesture axis must not consume the event.
                        let max = entry.effective_max_offset();
                        // Issue #42 play gate: the owning placement's
                        // preview-mode state (absent = inactive) travels
                        // with the candidate; the router skips
                        // play-inactive scrollers so the gesture falls
                        // through to the board pan.
                        let play_active = view_states.is_play_active(&player::placement_key(
                            &entry.board_path,
                            &entry.placement_id,
                        ));
                        hovered_inners.push(scroll_router::InnerCandidate {
                            key: key.clone(),
                            sequence: entry_state.sequence,
                            mode: entry.mode,
                            max_offset: (max.x.as_f32(), max.y.as_f32()),
                            play_active,
                        });
                    }
                }
            }
            (board_hovered, hovered_inners)
        };

        // Determine the owner: from the latch when valid, otherwise from
        // fresh hit-testing. Non-zoom scroll gestures latch their owner.
        let owner = if latch_valid {
            self.scroll_gesture_owner.clone()
        } else {
            let selected = scroll_router::select_owner(
                zoom_modifier,
                board_hovered,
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

        // Update the latch timestamp while a non-zoom scroll gesture is
        // active, keeping it alive across continuous trackpad events.
        if !zoom_modifier && self.scroll_gesture_owner.is_some() {
            self.scroll_gesture_last_instant = Some(now);
        }

        let Some(owner) = owner else {
            // No visible owner (app chrome or an occluded region):
            // propagate untouched, so events over the title bar, tabs or
            // dialogs are never consumed and never change scale/offset.
            return false;
        };

        if zoom_modifier {
            // Board zoom precedence (wave 7): anchor at the cursor inside
            // the board viewport. The owner selection above already
            // guarantees the position is inside the viewport.
            let Some((anchor_x, anchor_y)) = self.window_to_viewport_local(&path, event.position)
            else {
                return false;
            };
            // Suppress duplicate Ctrl+ScrollEvent from a trackpad pinch.
            if let Some(last) = self.last_pinch_instant {
                if last.elapsed() < PINCH_SCROLL_SUPPRESS_WINDOW {
                    return true; // consume to prevent double zoom
                }
            }
            let Some(state) = self.active_project_state() else {
                return false;
            };
            let old_scale = state.viewports.get_or_default(&path).scale();
            let new_scale = match event.delta {
                ScrollDelta::Lines(delta) => Viewport::wheel_zoom_scale_lines(old_scale, delta.y),
                ScrollDelta::Pixels(delta) => {
                    Viewport::wheel_zoom_scale_pixels(old_scale, delta.y.as_f32())
                }
            };
            if new_scale == old_scale {
                // Already at the clamp limit; still consume to prevent native scroll.
                return true;
            }
            self.apply_zoom_at_anchor(&path, anchor_x, anchor_y, new_scale, cx);
            return true;
        }

        // Phase 2: single-owner manual scroll. Get a mutable borrow to
        // resolve the selected owner's handle and apply the owner-dependent
        // delta distribution. The clamp max is owner-specific: the board uses
        // its handle's native max, while an inner entry uses its
        // EFFECTIVE max — the custom-path override published at the
        // custom prepaint when present (the native div prepaint never
        // runs for a replaced custom scroller, so its handle's native
        // max would be stale), else the handle's native max.
        let Some(state) = self.active_project_state_mut() else {
            return false;
        };
        let (handle, mode, max) = match &owner {
            scroll_router::ScrollOwner::Board => {
                let handle = state
                    .scroll_handles
                    .entry(path.clone())
                    .or_insert_with(ScrollHandle::new)
                    .clone();
                let max = handle.max_offset();
                (handle, frame_plan::OverflowMode::ScrollBoth, max)
            }
            scroll_router::ScrollOwner::Inner(key) => {
                let entry = state.frame_scroll_handles.borrow().get(key).map(|entry| {
                    (
                        entry.handle.clone(),
                        entry.mode,
                        entry.effective_max_offset(),
                    )
                });
                let Some(entry) = entry else {
                    // The registry entry vanished mid-gesture (project
                    // open resets it): consume without scrolling so no
                    // native handler can double-scroll either.
                    return true;
                };
                entry
            }
        };
        // Owner-dependent delta distribution: the board pans transversally
        // (the full trackpad vector on both axes concurrently), while inner
        // scrollers keep GPUI's native per-axis distribution so manual
        // routing stays behavior-identical to native scrolling for inner
        // content.
        let (dx, dy) = match &owner {
            scroll_router::ScrollOwner::Board => scroll_router::board_pan_delta(delta_x, delta_y),
            scroll_router::ScrollOwner::Inner(_) => {
                scroll_router::native_axis_delta(mode, delta_x, delta_y)
            }
        };
        let offset = handle.offset();
        let (current_x, current_y) = (offset.x.as_f32(), offset.y.as_f32());
        let (max_x, max_y) = (max.x.as_f32(), max.y.as_f32());
        let (nx, ny) =
            scroll_router::clamped_offset((current_x, current_y), (dx, dy), (max_x, max_y));
        handle.set_offset(gpui_kit::point(gpui_kit::px(nx), gpui_kit::px(ny)));
        // Notify only when the clamped offset actually changed (issue #60
        // dedupe): the board scroll area is a plain core div with no
        // painted scrollbar (scrollbar_width defaults to px(0)), so the
        // notify schedules the frame whose prepaint applies the offset
        // and republishes hitboxes/player-button rects — an unchanged
        // clamped offset needs no frame. Inner frame scrollers use
        // gpui-base Scrollbar elements whose show-on-scroll is detected
        // during their own prepaint and still works because real offset
        // changes still notify.
        if scroll_router::offset_effectively_changed(
            (current_x, current_y),
            (nx, ny),
            (max_x, max_y),
        ) {
            cx.notify();
        }
        true
    }

    /// Handle a pinch gesture event on the canvas region (wave 7).
    ///
    /// Zooms at the pinch center. Positive delta zooms in, negative zooms
    /// out. Records the event time to suppress the duplicate
    /// Ctrl+ScrollEvent that some platforms emit for the same pinch.
    fn handle_pinch(&mut self, event: &PinchEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // Only act on active phases of the gesture.
        if event.phase == gpui_kit::TouchPhase::Ended
            || event.phase == gpui_kit::TouchPhase::Cancelled
        {
            return;
        }
        let Some(path) = self.active_board_path().map(str::to_string) else {
            return;
        };
        let Some((anchor_x, anchor_y)) = self.window_to_viewport_local(&path, event.position)
        else {
            return;
        };
        self.last_pinch_instant = Some(std::time::Instant::now());
        let Some(state) = self.active_project_state() else {
            return;
        };
        let old_scale = state.viewports.get_or_default(&path).scale();
        let new_scale = Viewport::pinch_zoom_scale(old_scale, event.delta);
        if new_scale != old_scale {
            self.apply_zoom_at_anchor(&path, anchor_x, anchor_y, new_scale, cx);
        }
        // Pinch is always a zoom gesture: consume it so it does not also
        // trigger native scrolling.
        cx.stop_propagation();
    }

    /// Handle mouse down on the canvas region (wave 7, issue #85).
    ///
    /// Middle-button drag starts a pan. Left-button drag starts a pan only
    /// when Space is held and the canvas owns focus. Ordinary left-button
    /// down on a placement starts a placement drag (drag-to-move).
    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.active_board_path().map(str::to_string) else {
            return;
        };
        let wants_pan = match event.button {
            MouseButton::Middle => true,
            MouseButton::Left => self.space_held && self.canvas_focus.is_focused(window),
            _ => false,
        };
        if wants_pan {
            self.pan_active = true;
            self.pan_button = Some(event.button);
            self.pan_last_position = Some(event.position);
            // Capture the board path at pan start so a tab switch mid-drag
            // cannot migrate the pan to another board.
            self.pan_board_path = Some(path);
            // Focus the canvas so subsequent key events (e.g. Space release)
            // are delivered to this region.
            self.canvas_focus.focus(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // Issue #86: left-button down on a resize handle starts a resize.
        if event.button == MouseButton::Left && !self.space_held {
            if let Some(state) = self.active_project_state() {
                let selected_id = state
                    .tree
                    .get(&path)
                    .and_then(|t| t.selection.as_ref())
                    .and_then(|sel| match sel {
                        tree_model::SelectionId::Placement(id) => Some(id.clone()),
                        // Issue #33: resize handles are drawn only for
                        // placement selections (a node selection
                        // highlights the node itself), so the hit-test
                        // applies only to them as well.
                        tree_model::SelectionId::Node { .. } => None,
                    });
                if let Some(id) = selected_id {
                    let hit_rect = state
                        .selection_hits
                        .borrow()
                        .iter()
                        .find(|(pid, _)| pid == &id)
                        .map(|(_, bounds)| *bounds);
                    if let Some(rect) = hit_rect {
                        if let Some(handle) = hit_test_resize_handle(rect, event.position) {
                            // Find the placement's current board-logical rect.
                            if let Some(board) = state
                                .loaded
                                .workspace
                                .boards
                                .iter()
                                .find(|(p, _)| p == &path)
                                .map(|(_, b)| b)
                            {
                                if let Some(placement) = board.frames.iter().find(|p| p.id == id) {
                                    // The rendered placement size is the
                                    // EFFECTIVE viewport (the placement's
                                    // override when present, else the
                                    // frame's) — the same source
                                    // `board_canvas::placement_rect` uses.
                                    // Using the frame viewport here made
                                    // the first preview frame jump to the
                                    // wrong size whenever an override
                                    // existed.
                                    let (w, h) = state
                                        .loaded
                                        .workspace
                                        .frames
                                        .iter()
                                        .find(|(path, _)| path == &placement.frame)
                                        .map(|(_, f)| {
                                            board_canvas::effective_viewport(placement, f).size()
                                        })
                                        .unwrap_or((800, 600));
                                    self.resize_state = Some(ResizeState {
                                        placement_id: id,
                                        board_path: path.clone(),
                                        handle,
                                        start_mouse: event.position,
                                        start_rect: (
                                            placement.position.x as f32,
                                            placement.position.y as f32,
                                            w as f32,
                                            h as f32,
                                        ),
                                        delta: (0.0, 0.0),
                                        moved: false,
                                    });
                                    self.canvas_focus.focus(window, cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
        // Issue #85: left-button down on a placement starts a drag-to-move.
        // Does NOT stop propagation: the subsequent ClickEvent must still
        // fire so handle_canvas_click performs the selection. Drag commit
        // happens in handle_mouse_up only when the pointer moved beyond
        // the click threshold.
        if event.button == MouseButton::Left && !self.space_held {
            let drag_info = self.active_project_state().and_then(|state| {
                let hit = hit_test_placements(&state.selection_hits.borrow(), event.position)?;
                let board = state
                    .loaded
                    .workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == &path)
                    .map(|(_, b)| b)?;
                let placement = board.frames.iter().find(|p| p.id == hit)?;
                Some((
                    hit,
                    (placement.position.x as f32, placement.position.y as f32),
                ))
            });
            if let Some((placement_id, start_pos)) = drag_info {
                self.drag_state = Some(DragState {
                    placement_id,
                    board_path: path.clone(),
                    start_mouse: event.position,
                    start_placement_pos: start_pos,
                    delta: (0.0, 0.0),
                    moved: false,
                });
                self.canvas_focus.focus(window, cx);
                cx.notify();
            }
        }
    }

    /// Issue #83: handle a click on the canvas region for
    /// click-to-select. Hit-tests the click position against the
    /// placement screen rects the canvas engine published at prepaint
    /// (topmost = last published = latest painted). On a hit, updates
    /// the active board's `BoardTreeState.selection` and syncs the Tree
    /// panel selection. Clicks that miss every placement clear the
    /// selection.
    fn handle_canvas_click(
        &mut self,
        event: &gpui_kit::ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.active_project_state_mut() else {
            return;
        };
        let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
            return;
        };
        let hit = hit_test_placements(&state.selection_hits.borrow(), event.position());
        let selection = hit.map(tree_model::SelectionId::Placement);
        let tree = state.tree.entry(board_path.clone()).or_default();
        if tree.selection == selection {
            return;
        }
        tree.selection = selection.clone();
        // Sync the gpui-kit tree panel selection to match.
        if let Some(sel) = &selection {
            let probe = TreeItem::new(sel.item_id(), "");
            self.tree_state.update(cx, |ts, cx| {
                ts.set_selected_item(Some(&probe), cx);
            });
        } else {
            self.tree_state.update(cx, |ts, cx| {
                ts.set_selected_item(None, cx);
            });
        }
    }

    /// Handle mouse move on the root view (wave 7).
    ///
    /// Registered on the root div (which is always hovered) so pan tracking
    /// continues even when the pointer leaves the canvas region. Applies
    /// the pan delta to the active board's scroll offset. Also detects and
    /// clears a stuck pan state if the pressed button is no longer down.
    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Issue #86: track resize delta and update the live preview
        // rect so the placement resizes visually during the drag.
        if let Some(resize) = self.resize_state.clone() {
            if event.pressed_button != Some(MouseButton::Left) {
                self.resize_state = None;
                if let Some(state) = self.active_project_state() {
                    *state.resize_offset.borrow_mut() = None;
                }
                cx.notify();
                return;
            }
            let scale = self
                .active_project_state()
                .map(|s| s.viewports.get_or_default(&resize.board_path).scale())
                .unwrap_or(1.0);
            let dx = (event.position.x.as_f32() - resize.start_mouse.x.as_f32()) / scale;
            let dy = (event.position.y.as_f32() - resize.start_mouse.y.as_f32()) / scale;
            let moved = dx.abs() > 2.0 || dy.abs() > 2.0;
            if let Some(r) = self.resize_state.as_mut() {
                r.delta = (dx, dy);
                r.moved = moved;
            }
            if moved {
                let (nx, ny, nw, nh) =
                    resize_rect_for_handle(resize.handle, resize.start_rect, (dx, dy));
                if let Some(state) = self.active_project_state() {
                    *state.resize_offset.borrow_mut() =
                        Some((resize.placement_id.clone(), nx, ny, nw, nh));
                }
                cx.notify();
            }
            return;
        }
        // Issue #85: track placement drag delta for visual feedback.
        if let Some(drag) = self.drag_state.clone() {
            if event.pressed_button != Some(MouseButton::Left) {
                // Button released outside — cancel the drag.
                self.drag_state = None;
                if let Some(state) = self.active_project_state() {
                    *state.drag_offset.borrow_mut() = None;
                }
                cx.notify();
                return;
            }
            let scale = self
                .active_project_state()
                .map(|s| s.viewports.get_or_default(&drag.board_path).scale())
                .unwrap_or(1.0);
            let dx_screen = event.position.x.as_f32() - drag.start_mouse.x.as_f32();
            let dy_screen = event.position.y.as_f32() - drag.start_mouse.y.as_f32();
            let dx = dx_screen / scale;
            let dy = dy_screen / scale;
            let moved = dx.abs() > 2.0 || dy.abs() > 2.0;
            if let Some(d) = self.drag_state.as_mut() {
                d.delta = (dx, dy);
                d.moved = moved;
            }
            if moved {
                if let Some(state) = self.active_project_state() {
                    *state.drag_offset.borrow_mut() = Some((drag.placement_id.clone(), dx, dy));
                }
                cx.notify();
            }
            return;
        }
        if !self.pan_active {
            return;
        }
        // Stuck-state detection: if the button that started the pan is no
        // longer pressed (mouse-up was missed, e.g. focus loss), clear it.
        if event.pressed_button != self.pan_button {
            self.pan_active = false;
            self.pan_button = None;
            self.pan_last_position = None;
            self.pan_board_path = None;
            cx.notify();
            return;
        }
        let Some(last) = self.pan_last_position else {
            self.pan_last_position = Some(event.position);
            return;
        };
        let dx = event.position.x.as_f32() - last.x.as_f32();
        let dy = event.position.y.as_f32() - last.y.as_f32();
        self.pan_last_position = Some(event.position);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        // Use the board path captured at pan start, NOT the active tab,
        // so a tab switch mid-drag cannot migrate the pan.
        let Some(path) = self.pan_board_path.clone() else {
            self.pan_active = false;
            self.pan_button = None;
            self.pan_last_position = None;
            cx.notify();
            return;
        };
        let scroll_handle = self.scroll_handle_for(&path);
        let offset = scroll_handle.offset();
        let (current_x, current_y) = (offset.x.as_f32(), offset.y.as_f32());
        let (nx, ny) = Viewport::pan_offset(current_x, current_y, dx, dy);
        let max = scroll_handle.max_offset();
        // Issue #60 dedupe: when the clamped offset is unchanged, skip
        // BOTH the write and the notify. Writing the UNCLAMPED
        // pan_offset result while skipping the notify would let an
        // out-of-range offset persist in the handle across frames —
        // prepaint's in-place clamp (gpui-0.3.0 div.rs:2593-2601) only
        // runs on frames that actually happen, and render_board_canvas
        // reads the RAW stored offset for the cull viewport, so an
        // unrelated frame (e.g. hover) would render with a shifted cull
        // viewport for one frame. The intra-batch wind-back this removes
        // only ever existed within a single frame batch (~16ms) because
        // prepaint write-back clamps the stored offset every frame.
        // When the offset effectively changed, keep the exact previous
        // behavior: write the UNCLAMPED result (wind-back within the
        // batch) and notify.
        if scroll_router::offset_effectively_changed(
            (current_x, current_y),
            (nx, ny),
            (max.x.as_f32(), max.y.as_f32()),
        ) {
            scroll_handle.set_offset(gpui_kit::point(gpui_kit::px(nx), gpui_kit::px(ny)));
            cx.notify();
        }
    }

    /// Handle mouse up on the root view (wave 7).
    ///
    /// Registered on the root div (always hovered) so the pan state is
    /// cleared even when the pointer is released outside the canvas.
    /// Always clears pan state for the matching button, preventing a
    /// stuck drag after mouse-up, focus loss, or gesture cancellation.
    fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Issue #86: commit placement resize on mouse up.
        if let Some(resize) = self.resize_state.take() {
            if let Some(state) = self.active_project_state() {
                *state.resize_offset.borrow_mut() = None;
            }
            if resize.moved && event.button == MouseButton::Left {
                self.commit_placement_resize(resize, window, cx);
            }
            cx.notify();
            return;
        }
        // Issue #85: commit placement drag on mouse up.
        if let Some(drag) = self.drag_state.take() {
            if let Some(state) = self.active_project_state() {
                *state.drag_offset.borrow_mut() = None;
            }
            if drag.moved && event.button == MouseButton::Left {
                self.commit_placement_move(drag, window, cx);
            }
            cx.notify();
            return;
        }
        if !self.pan_active {
            return;
        }
        if self.pan_button == Some(event.button) {
            self.pan_active = false;
            self.pan_button = None;
            self.pan_last_position = None;
            self.pan_board_path = None;
            cx.notify();
        }
    }

    /// Issue #85: persist a placement move to the IR via the Store.
    /// Clones the board, updates the placement position, and saves
    /// through `Store::save_board` on the store's runtime. The live
    /// bridge picks up the change and repaints.
    /// Optimistic local apply of a placement mutation: update the
    /// workspace placement and invalidate the render caches exactly
    /// like the live bridge's `apply_place_edge` does, so the next
    /// render shows the committed geometry immediately. Without this,
    /// releasing a drag/resize cleared the live preview and the canvas
    /// blinked back to the pre-save state until the async DB write and
    /// the bridge delivery landed (the reported A→B→A flicker).
    /// Idempotent: the bridge's own delivery re-applies the same values.
    fn apply_placement_optimistic(
        state: &mut ProjectState,
        board_path: &str,
        placement: &crate::Placement,
    ) {
        if let Some((_, board)) = state
            .loaded
            .workspace
            .boards
            .iter_mut()
            .find(|(p, _)| p == board_path)
        {
            if let Some(existing) = board.frames.iter_mut().find(|p| p.id == placement.id) {
                *existing = placement.clone();
            } else {
                board.frames.push(placement.clone());
            }
        }
        // Part of the tree sync key; bumping mirrors the bridge and
        // invalidates the GPUI-side plan cache (a resize changes the
        // effective viewport the plan is built from).
        state.content_revision += 1;
        let Some(db) = state.db.as_mut() else {
            return;
        };
        let edge_rid = db
            .index
            .edge_rid(board_path, &placement.id)
            .map(str::to_owned);
        let frame_rid = db.index.frame_rid(&placement.frame).map(str::to_owned);
        if let Some(edge_rid) = edge_rid {
            let mut cache = db.cache.borrow_mut();
            cache.invalidate_geometry(&edge_rid);
            if let Some(frame_rid) = frame_rid
                && cache.plan_matches(&frame_rid, &edge_rid)
            {
                cache.invalidate_plan(&frame_rid);
            }
        }
    }

    /// Issue #89: optimistic local apply of a node-prop mutation: replace
    /// the node's props in the in-memory workspace frame so the next
    /// render — and any follow-up edit — builds on the edited content
    /// immediately (without this, two rapid edits would each clone the
    /// stale frame and the later save would clobber the earlier one).
    /// Invalidates exactly like the live bridge's frame-change apply;
    /// idempotent: the bridge's own delivery re-applies the same frame.
    /// Roll back by re-applying with the previous props.
    fn apply_node_props_optimistic(
        state: &mut ProjectState,
        frame_key: &str,
        node_id: &str,
        props: &crate::Props,
    ) {
        if let Some((_, frame)) = state
            .loaded
            .workspace
            .frames
            .iter_mut()
            .find(|(k, _)| k == frame_key)
        {
            set_node_props(&mut frame.root, node_id, props.clone());
        }
        // Part of the tree sync key; bumping mirrors the bridge.
        state.content_revision += 1;
        let Some(db) = state.db.as_mut() else {
            return;
        };
        let frame_rid = db.index.frame_rid(frame_key).map(str::to_owned);
        // The placements instantiating this frame repaint with the new
        // content, exactly like the bridge's frame-change apply.
        let mut edge_rids = Vec::new();
        for (board_key, board) in &state.loaded.workspace.boards {
            for placement in &board.frames {
                if placement.frame == frame_key
                    && let Some(edge_rid) = db.index.edge_rid(board_key, &placement.id)
                {
                    edge_rids.push(edge_rid.to_string());
                }
            }
        }
        let mut cache = db.cache.borrow_mut();
        for edge_rid in edge_rids {
            cache.invalidate_geometry(&edge_rid);
        }
        if let Some(frame_rid) = frame_rid {
            cache.invalidate_plan(&frame_rid);
        }
    }

    fn commit_placement_move(
        &mut self,
        drag: DragState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(key) = self.active_project.clone() else {
            return;
        };
        let board_path = drag.board_path.clone();
        let prepared = {
            let Some(state) = self.active_project_state() else {
                return;
            };
            let Some(db) = state.db.as_ref() else {
                return;
            };
            let project_name = db.name.clone();
            let Some((_, board)) = state
                .loaded
                .workspace
                .boards
                .iter()
                .find(|(p, _)| p == &drag.board_path)
            else {
                return;
            };
            let board_name = board.meta.id.clone();
            let Some(placement) = board.frames.iter().find(|p| p.id == drag.placement_id) else {
                return;
            };
            let frame_key = placement.frame.clone();
            let previous = placement.clone();
            let mut updated = placement.clone();
            updated.position.x = (drag.start_placement_pos.0 + drag.delta.0) as i64;
            updated.position.y = (drag.start_placement_pos.1 + drag.delta.1) as i64;
            (project_name, board_name, frame_key, previous, updated)
        };
        let (project_name, board_name, frame_key, previous, updated) = prepared;
        // Optimistic state: apply locally now so the release frame shows
        // the definitive position; roll back if the DB write fails.
        if let Some(state) = self.active_project_state_mut() {
            Self::apply_placement_optimistic(state, &board_path, &updated);
        }
        cx.notify();
        // Placements live as `places` graph edges, not in the board body.
        // Persist via relate_place (upsert by edge name), resolving
        // record ids through the project's record index.
        cx.spawn_in(window, async move |this, cx| {
            let store2 = store.clone();
            let task = store.runtime().spawn(async move {
                let records = store2.record_index(&project_name).await?;
                let board_rid = records
                    .boards
                    .iter()
                    .find(|(_, name)| name == &board_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("board `{board_name}` not found"),
                    })?;
                let frame_name = frame_key
                    .strip_suffix(".frame.json")
                    .unwrap_or(&frame_key)
                    .to_string();
                let frame_rid = records
                    .frames
                    .iter()
                    .find(|(_, name)| name == &frame_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("frame `{frame_name}` not found"),
                    })?;
                store2.relate_place(&board_rid, &frame_rid, &updated).await
            });
            let result = task.await;
            let _ = cx.update(|_window, app| {
                if let Err(e) = result {
                    eprintln!("proto: failed to move placement: {e}");
                    // Roll back the optimistic local apply.
                    let _ = this.update(app, |v, vcx| {
                        if let Some(state) = v.projects.get_mut(&key) {
                            Self::apply_placement_optimistic(state, &board_path, &previous);
                        }
                        vcx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Handle key down on the canvas region (wave 7).
    ///
    /// Tracks the Space key for Space+left-drag panning. Only fires while
    /// the canvas owns focus (key context).
    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key.as_str() == "space" && !self.space_held {
            self.space_held = true;
            cx.notify();
            return;
        }
        // Issue #87: Delete/Backspace removes the selected placement.
        let key = event.keystroke.key.as_str();
        if key == "delete" || key == "backspace" {
            self.delete_selection(window, cx);
        }
    }

    /// Issue #88: the inspector's current subject, derived from the
    /// active board's selection and workspace. Called by the Inspector
    /// panel's render.
    pub(crate) fn inspector_subject(&self) -> panels::InspectorSubject {
        let Some(state) = self.active_project_state() else {
            return panels::InspectorSubject::None;
        };
        let Some(board_path) = state.tabs.active_path() else {
            return panels::InspectorSubject::None;
        };
        let selection = state.tree.get(board_path).and_then(|t| t.selection.clone());
        let Some((_, board)) = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(p, _)| p == board_path)
        else {
            return panels::InspectorSubject::None;
        };
        panels::inspector_subject(selection.as_ref(), &state.loaded.workspace, board)
    }

    /// Issue #89: record an inspector edit rejection and repaint so the
    /// Inspector panel renders it inline under the offending field.
    fn reject_inspector_edit(&mut self, error: panels::InspectorError, cx: &mut Context<Self>) {
        self.inspector_error = Some(error);
        cx.notify();
    }

    /// Issue #89: apply an inspector placement-position edit. Parses the
    /// edited text (whole pixels); a parse failure sets the inline error
    /// and persists nothing. A valid edit applies optimistically and
    /// persists via `Store::relate_place` with rollback on failure —
    /// mirroring [`CanvasView::commit_placement_move`]. Runs on
    /// `cx.spawn` (no window handle needed) so the Inspector panel can
    /// submit from an input subscription.
    pub(crate) fn update_placement_position(
        &mut self,
        placement_id: &str,
        axis: panels::PositionAxis,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let value = match panels::parse_position_input(&text) {
            Ok(value) => value,
            Err(message) => {
                self.reject_inspector_edit(
                    panels::InspectorError::placement(placement_id, axis, message),
                    cx,
                );
                return;
            }
        };
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(key) = self.active_project.clone() else {
            return;
        };
        let placement_id = placement_id.to_string();
        let prepared = {
            let Some(state) = self.active_project_state() else {
                return;
            };
            let Some(db) = state.db.as_ref() else {
                return;
            };
            let project_name = db.name.clone();
            let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
                return;
            };
            let Some((_, board)) = state
                .loaded
                .workspace
                .boards
                .iter()
                .find(|(p, _)| p == &board_path)
            else {
                return;
            };
            let board_name = board.meta.id.clone();
            let Some(placement) = board.frames.iter().find(|p| p.id == placement_id) else {
                return;
            };
            let frame_key = placement.frame.clone();
            let previous = placement.clone();
            let mut updated = placement.clone();
            match axis {
                panels::PositionAxis::X => updated.position.x = value,
                panels::PositionAxis::Y => updated.position.y = value,
            }
            (
                project_name,
                board_name,
                board_path,
                frame_key,
                previous,
                updated,
            )
        };
        let (project_name, board_name, board_path, frame_key, previous, updated) = prepared;
        // Optimistic state: apply locally now so the canvas shows the
        // definitive position immediately; roll back if the DB write
        // fails.
        if let Some(state) = self.active_project_state_mut() {
            Self::apply_placement_optimistic(state, &board_path, &updated);
        }
        self.inspector_error = None;
        cx.notify();
        // Placements live as `places` graph edges, not in the board body.
        // Persist via relate_place (upsert by edge name), resolving
        // record ids through the project's record index.
        cx.spawn(async move |this, cx| {
            let store2 = store.clone();
            let task = store.runtime().spawn(async move {
                let records = store2.record_index(&project_name).await?;
                let board_rid = records
                    .boards
                    .iter()
                    .find(|(_, name)| name == &board_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("board `{board_name}` not found"),
                    })?;
                let frame_name = frame_key
                    .strip_suffix(".frame.json")
                    .unwrap_or(&frame_key)
                    .to_string();
                let frame_rid = records
                    .frames
                    .iter()
                    .find(|(_, name)| name == &frame_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("frame `{frame_name}` not found"),
                    })?;
                store2.relate_place(&board_rid, &frame_rid, &updated).await
            });
            let result = task.await;
            let _ = cx.update(|app| {
                if let Err(e) = result {
                    eprintln!("proto: failed to update placement position: {e}");
                    // Roll back the optimistic local apply.
                    let _ = this.update(app, |v, vcx| {
                        if let Some(state) = v.projects.get_mut(&key) {
                            Self::apply_placement_optimistic(state, &board_path, &previous);
                        }
                        v.inspector_error = Some(panels::InspectorError::placement(
                            &placement_id,
                            axis,
                            format!("failed to persist: {e}"),
                        ));
                        vcx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Issue #89: apply an inspector node-prop edit. Validates the edited
    /// text against the node's contract — the typed primitive-props serde
    /// round-trip for primitives, the component's `props_schema` for
    /// component instances — and persists valid edits via
    /// `Store::save_frame` (clone-mutate-save, the
    /// [`CanvasView::insert_primitive`] pattern; the live bridge repaints
    /// when the write lands). Rejections set the inline error and persist
    /// nothing.
    pub(crate) fn update_node_prop(
        &mut self,
        placement_id: &str,
        node_id: &str,
        prop: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        // Resolve the edit target and its validation contract from the
        // active project state.
        let resolved = {
            let Some(state) = self.active_project_state() else {
                return;
            };
            let Some(db) = state.db.as_ref() else {
                return;
            };
            let project_name = db.name.clone();
            let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
                return;
            };
            let placement = state
                .loaded
                .workspace
                .boards
                .iter()
                .find(|(p, _)| p == &board_path)
                .and_then(|(_, board)| board.frames.iter().find(|p| p.id == placement_id));
            let frame = placement.and_then(|p| {
                state
                    .loaded
                    .workspace
                    .frames
                    .iter()
                    .find(|(key, _)| key == &p.frame)
                    .map(|(_, frame)| frame)
            });
            match (placement, frame) {
                (Some(placement), Some(frame)) => match panels::find_node(&frame.root, node_id) {
                    Some(node) => {
                        let schema =
                            panels::component_schema(frame, &state.loaded.workspace, &node.kind)
                                .cloned();
                        let field = panels::node_prop_fields(node, schema.as_ref())
                            .into_iter()
                            .find(|f| f.name == prop);
                        Ok((
                            project_name,
                            placement.frame.clone(),
                            frame.clone(),
                            node.clone(),
                            schema,
                            field,
                        ))
                    }
                    None => Err(format!(
                        "node `{node_id}` not found in the placement's frame"
                    )),
                },
                _ => Err(format!("placement `{placement_id}` or its frame not found")),
            }
        };
        let (project_name, frame_key, frame, node, schema, field) = match resolved {
            Ok(resolved) => resolved,
            Err(message) => {
                self.reject_inspector_edit(
                    panels::InspectorError::node_prop(placement_id, node_id, prop, message),
                    cx,
                );
                return;
            }
        };
        let Some(field) = field else {
            self.reject_inspector_edit(
                panels::InspectorError::node_prop(
                    placement_id,
                    node_id,
                    prop,
                    format!("prop `{prop}` not found on node `{node_id}`"),
                ),
                cx,
            );
            return;
        };
        if field.kind == panels::FieldKind::ReadOnly {
            self.reject_inspector_edit(
                panels::InspectorError::node_prop(
                    placement_id,
                    node_id,
                    prop,
                    format!("prop `{prop}` is read-only in the inspector"),
                ),
                cx,
            );
            return;
        }
        let value = match panels::parse_field_input(field.kind, &text) {
            Ok(value) => value,
            Err(message) => {
                self.reject_inspector_edit(
                    panels::InspectorError::node_prop(placement_id, node_id, prop, message),
                    cx,
                );
                return;
            }
        };
        // Validate + build the new props per the node's contract.
        let updated_props = match &node.props {
            crate::Props::Primitive(_) => {
                match panels::apply_primitive_prop_edit(&node.props, prop, &value) {
                    Ok(props) => props,
                    Err(message) => {
                        self.reject_inspector_edit(
                            panels::InspectorError::node_prop(placement_id, node_id, prop, message),
                            cx,
                        );
                        return;
                    }
                }
            }
            crate::Props::Component(map) => {
                let Some(schema) = schema else {
                    self.reject_inspector_edit(
                        panels::InspectorError::node_prop(
                            placement_id,
                            node_id,
                            prop,
                            format!(
                                "component `{}` not found: cannot validate the edit",
                                node.kind
                            ),
                        ),
                        cx,
                    );
                    return;
                };
                if let Err(message) =
                    panels::check_component_prop(&schema, &node.kind, prop, &value)
                {
                    self.reject_inspector_edit(
                        panels::InspectorError::node_prop(placement_id, node_id, prop, message),
                        cx,
                    );
                    return;
                }
                let mut map = map.clone();
                map.insert(prop.to_string(), value);
                crate::Props::Component(map)
            }
        };
        // Clone-mutate-save: persist the owning frame; the live bridge
        // repaints when the write lands.
        let mut updated_frame = frame.clone();
        if !set_node_props(&mut updated_frame.root, node_id, updated_props.clone()) {
            self.reject_inspector_edit(
                panels::InspectorError::node_prop(
                    placement_id,
                    node_id,
                    prop,
                    format!("node `{node_id}` not found in the placement's frame"),
                ),
                cx,
            );
            return;
        }
        // Optimistic local apply so the canvas and any follow-up edit
        // build on the new content immediately; roll back if the DB
        // write fails.
        let previous_props = node.props.clone();
        if let Some(state) = self.active_project_state_mut() {
            Self::apply_node_props_optimistic(state, &frame_key, node_id, &updated_props);
        }
        self.inspector_error = None;
        cx.notify();
        let placement_id = placement_id.to_string();
        let node_id = node_id.to_string();
        let prop = prop.to_string();
        cx.spawn(async move |this, cx| {
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.save_frame(&project_name, &updated_frame).await });
            let result = task.await;
            let _ = cx.update(|app| {
                if let Err(e) = result {
                    eprintln!("proto: failed to save prop edit: {e}");
                    let _ = this.update(app, |v, vcx| {
                        if let Some(state) = v.active_project_state_mut() {
                            Self::apply_node_props_optimistic(
                                state,
                                &frame_key,
                                &node_id,
                                &previous_props,
                            );
                        }
                        v.inspector_error = Some(panels::InspectorError::node_prop(
                            &placement_id,
                            &node_id,
                            &prop,
                            format!("failed to persist: {e}"),
                        ));
                        vcx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Issue #90/#91: insert a primitive into the active board. Creates
    /// a new frame whose root node is the primitive kind, adds a
    /// placement referencing it at a cascading offset, and persists
    /// both via the Store. The live bridge repaints on the change.
    pub(crate) fn insert_primitive(
        &mut self,
        kind: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(state) = self.active_project_state() else {
            return;
        };
        let Some(db) = state.db.as_ref() else {
            return;
        };
        let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
            return;
        };
        let project_name = db.name.clone();

        // Build the primitive node with a11y defaults for interactive
        // kinds (validation requires a11y.label on interactive
        // primitives).
        let a11y = default_a11y_for_kind(&kind);
        let new_node = build_primitive_node(&kind, &kind, a11y);

        // If a node is selected in the tree, add the primitive as its
        // child and save the owning frame. Otherwise fall through to
        // creating a new frame + placement on the board.
        let selection = state
            .tree
            .get(&board_path)
            .and_then(|t| t.selection.clone());
        if let Some(tree_model::SelectionId::Node {
            placement: ref placement_id,
            node: ref node_id,
        }) = selection
        {
            let Some((_, board)) = state
                .loaded
                .workspace
                .boards
                .iter()
                .find(|(p, _)| p == &board_path)
            else {
                return;
            };
            let Some(placement) = board.frames.iter().find(|p| &p.id == placement_id) else {
                return;
            };
            let frame_key = placement.frame.clone();
            let Some((_, frame)) = state
                .loaded
                .workspace
                .frames
                .iter()
                .find(|(key, _)| key == &frame_key)
            else {
                return;
            };
            Self::append_node_to_frame_and_save(
                &store,
                &project_name,
                frame,
                &frame_key,
                node_id,
                new_node,
                window,
                cx,
            );
            return;
        }

        // No node selected: create a new frame + placement on the board
        // at the cascading offset (the original insert behavior).
        let Some((_, board)) = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(p, _)| p == &board_path)
        else {
            return;
        };
        let offset = (board.frames.len() as i64 % 8) * 24;
        let position = (40 + offset, 40 + offset);
        self.insert_primitive_new_frame(&kind, position, window, cx);
    }

    /// Issue #91: create a new frame holding a single primitive node
    /// plus a board placement at `position` (board-logical px),
    /// persisting both via the Store (save_frame + relate_place). Shared
    /// by click-insert ([`CanvasView::insert_primitive`], cascading
    /// offset position) and drag-drop ([`CanvasView::handle_primitive_drop`],
    /// drop position). The live bridge repaints on the change.
    fn insert_primitive_new_frame(
        &mut self,
        kind: &str,
        position: (i64, i64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(state) = self.active_project_state() else {
            return;
        };
        let Some(db) = state.db.as_ref() else {
            return;
        };
        let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
            return;
        };
        let project_name = db.name.clone();
        let Some((_, board)) = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(p, _)| p == &board_path)
        else {
            return;
        };
        // Build the primitive node with a11y defaults for interactive
        // kinds (validation requires a11y.label on interactive
        // primitives).
        let a11y = default_a11y_for_kind(kind);
        let new_node = build_primitive_node(kind, kind, a11y);
        let existing: std::collections::HashSet<&str> = state
            .loaded
            .workspace
            .frames
            .iter()
            .map(|(_, f)| f.id.as_str())
            .collect();
        let mut n = 1u32;
        let frame_id = loop {
            let candidate = format!("{kind}-{n}");
            if !existing.contains(candidate.as_str()) {
                break candidate;
            }
            n += 1;
        };
        let placement_id = {
            let existing_p: std::collections::HashSet<&str> =
                board.frames.iter().map(|p| p.id.as_str()).collect();
            let mut m = 1u32;
            loop {
                let candidate = format!("{kind}-{m}");
                if !existing_p.contains(candidate.as_str()) {
                    break candidate;
                }
                m += 1;
            }
        };
        let Some((_, first_frame)) = state.loaded.workspace.frames.first() else {
            return;
        };
        let theme = first_frame.theme.clone();
        let viewport = first_frame.viewport.clone();
        let root_node = crate::Node {
            id: "root".to_string(),
            kind: "container".to_string(),
            props: crate::Props::default(),
            class: Vec::new(),
            style: crate::Style::default(),
            states: Default::default(),
            bindings: Default::default(),
            events: Default::default(),
            visible: None,
            repeat: None,
            options: None,
            a11y: None,
            children: vec![new_node],
        };
        let new_frame = crate::Frame {
            schema_version: None,
            id: frame_id.clone(),
            title: Some(format!("{kind} {frame_id}")),
            theme,
            viewport,
            data: None,
            state: Default::default(),
            classes: Default::default(),
            components: Default::default(),
            states: Default::default(),
            breakpoints: Vec::new(),
            root: root_node,
        };
        let new_placement = crate::Placement {
            id: placement_id.clone(),
            frame: format!("{frame_id}.frame.json"),
            position: crate::Position {
                x: position.0,
                y: position.1,
            },
            viewport: None,
            mode: None,
            state: None,
        };
        let board_name = board.meta.id.clone();
        cx.spawn_in(window, async move |_this, cx| {
            let store2 = store.clone();
            let task = store.runtime().spawn(async move {
                store2.save_frame(&project_name, &new_frame).await?;
                let records = store2.record_index(&project_name).await?;
                let board_rid = records
                    .boards
                    .iter()
                    .find(|(_, name)| name == &board_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("board `{board_name}` not found"),
                    })?;
                let frame_rid = records
                    .frames
                    .iter()
                    .find(|(_, name)| name == &frame_id)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("frame `{frame_id}` not found"),
                    })?;
                store2
                    .relate_place(&board_rid, &frame_rid, &new_placement)
                    .await
            });
            let result = task.await;
            let _ = cx.update(|_window, _app| {
                if let Err(e) = result {
                    eprintln!("proto: failed to insert primitive: {e}");
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Issue #91: append `new_node` as a child of the node `target_node_id`
    /// in `frame` and persist the frame via clone-mutate-save_frame.
    /// Shared by click-insert ([`CanvasView::insert_primitive`],
    /// tree-selection target) and drag-drop
    /// ([`CanvasView::handle_primitive_drop`], the hit frame's root node).
    /// Returns false when the target node does not exist in the frame
    /// (nothing is persisted then).
    fn append_node_to_frame_and_save(
        store: &std::sync::Arc<Store>,
        project_name: &str,
        frame: &crate::Frame,
        frame_key: &str,
        target_node_id: &str,
        new_node: crate::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut updated_frame = frame.clone();
        if !add_child_to_node(&mut updated_frame.root, target_node_id, new_node) {
            eprintln!("proto: node `{target_node_id}` not found in frame `{frame_key}`");
            return false;
        }
        let store = store.clone();
        let project_name = project_name.to_string();
        cx.spawn_in(window, async move |_this, cx| {
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.save_frame(&project_name, &updated_frame).await });
            let result = task.await;
            let _ = cx.update(|_window, _app| {
                if let Err(e) = result {
                    eprintln!("proto: failed to add child node: {e}");
                }
            });
        })
        .detach();
        cx.notify();
        true
    }

    /// Issue #91: handle a primitive dragged from the Primitives panel
    /// and dropped on the canvas region (GPUI in-window drag and drop:
    /// the panel rows are the drag sources carrying the kind name, this
    /// region is the drop target). The drop position is the window mouse
    /// position at mouse-up, converted to board-logical coordinates
    /// through a reference placement ([`screen_to_board_via_reference`]).
    /// A drop that hits an existing placement appends the primitive to
    /// that frame's ROOT node (clone-mutate-save_frame); a drop on empty
    /// canvas creates a new frame + placement at the drop position.
    fn handle_primitive_drop(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let drop_screen = window.mouse_position();
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(state) = self.active_project_state() else {
            return;
        };
        let Some(db) = state.db.as_ref() else {
            return;
        };
        let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
            return;
        };
        let project_name = db.name.clone();
        let Some((_, board)) = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(p, _)| p == &board_path)
        else {
            return;
        };
        let scale = state.viewports.get_or_default(&board_path).scale();
        let hits = state.selection_hits.borrow().clone();

        // A drop on an existing placement inserts the primitive as a
        // child of that frame's root node.
        if let Some(placement_id) = hit_test_placements(&hits, drop_screen) {
            let Some(placement) = board.frames.iter().find(|p| p.id == placement_id) else {
                return;
            };
            let frame_key = placement.frame.clone();
            let Some((_, frame)) = state
                .loaded
                .workspace
                .frames
                .iter()
                .find(|(key, _)| key == &frame_key)
            else {
                return;
            };
            let a11y = default_a11y_for_kind(kind);
            let new_node = build_primitive_node(kind, kind, a11y);
            let root_id = frame.root.id.clone();
            Self::append_node_to_frame_and_save(
                &store,
                &project_name,
                frame,
                &frame_key,
                &root_id,
                new_node,
                window,
                cx,
            );
            return;
        }

        // Empty-canvas drop: new frame + placement at the drop position.
        // The screen->board conversion needs one reference placement
        // whose screen rect and board position are both known; a board
        // with no published placement rects (empty board) falls back to
        // the click-insert cascading offset.
        let position = match drop_reference(&hits, board) {
            Some((ref_board_pos, ref_screen_origin)) => {
                let (x, y) = screen_to_board_via_reference(
                    (drop_screen.x.as_f32(), drop_screen.y.as_f32()),
                    ref_board_pos,
                    ref_screen_origin,
                    scale,
                );
                (x.round() as i64, y.round() as i64)
            }
            None => {
                let offset = (board.frames.len() as i64 % 8) * 24;
                (40 + offset, 40 + offset)
            }
        };
        self.insert_primitive_new_frame(kind, position, window, cx);
    }

    /// Persist a placement resize to the IR via the Store.
    /// Computes the new viewport size from the handle and drag delta,
    /// sets the placement's viewport override, and persists via
    /// `relate_place` (placements are `places` edges, not board body).
    fn commit_placement_resize(
        &mut self,
        resize: ResizeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(key) = self.active_project.clone() else {
            return;
        };
        let board_path = resize.board_path.clone();
        let prepared = {
            let Some(state) = self.active_project_state() else {
                return;
            };
            let Some(db) = state.db.as_ref() else {
                return;
            };
            let project_name = db.name.clone();
            let Some((_, board)) = state
                .loaded
                .workspace
                .boards
                .iter()
                .find(|(p, _)| p == &resize.board_path)
            else {
                return;
            };
            let board_name = board.meta.id.clone();
            let Some(placement) = board.frames.iter().find(|p| p.id == resize.placement_id) else {
                return;
            };
            let frame_key = placement.frame.clone();
            let previous = placement.clone();
            let (new_x, new_y, new_w, new_h) =
                resize_rect_for_handle(resize.handle, resize.start_rect, resize.delta);
            let mut updated = placement.clone();
            updated.position.x = new_x as i64;
            updated.position.y = new_y as i64;
            updated.viewport = Some(crate::Viewport::Size {
                width: new_w as u32,
                height: new_h as u32,
            });
            (project_name, board_name, frame_key, previous, updated)
        };
        let (project_name, board_name, frame_key, previous, updated) = prepared;
        // Optimistic state: apply locally now so the release frame shows
        // the definitive size; roll back if the DB write fails.
        if let Some(state) = self.active_project_state_mut() {
            Self::apply_placement_optimistic(state, &board_path, &updated);
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let store2 = store.clone();
            let task = store.runtime().spawn(async move {
                let records = store2.record_index(&project_name).await?;
                let board_rid = records
                    .boards
                    .iter()
                    .find(|(_, name)| name == &board_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("board `{board_name}` not found"),
                    })?;
                let frame_name = frame_key
                    .strip_suffix(".frame.json")
                    .unwrap_or(&frame_key)
                    .to_string();
                let frame_rid = records
                    .frames
                    .iter()
                    .find(|(_, name)| name == &frame_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("frame `{frame_name}` not found"),
                    })?;
                store2.relate_place(&board_rid, &frame_rid, &updated).await
            });
            let result = task.await;
            let _ = cx.update(|_window, app| {
                if let Err(e) = result {
                    eprintln!("proto: failed to resize placement: {e}");
                    // Roll back the optimistic local apply.
                    let _ = this.update(app, |v, vcx| {
                        if let Some(state) = v.projects.get_mut(&key) {
                            Self::apply_placement_optimistic(state, &board_path, &previous);
                        }
                        vcx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// Issue #82: save the active DB-backed project back to its source
    /// directory. Exports the store state via `Store::export_project`
    /// on the store runtime. Projects without a source directory (e.g.
    /// created via New Project) cannot be saved to disk — shows an
    /// error dialog instead.
    pub(crate) fn save_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(state) = self.active_project_state() else {
            return;
        };
        let Some(db) = state.db.as_ref() else {
            return;
        };
        let name = db.name.clone();
        let Some(target) = state.loaded.source_dir.clone() else {
            show_error_dialog(
                window,
                cx,
                "Cannot save project",
                "This project has no source directory. Use New Project from a directory or open one from disk first.",
            );
            return;
        };
        cx.spawn_in(window, async move |_this, cx| {
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.export_project(&name, &target).await });
            let result = task.await;
            let _ = cx.update(|window, app| {
                let _ = _this.update(app, |_view, vcx| match result {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        show_error_dialog(window, vcx, "Cannot save project", &e.to_string());
                    }
                    Err(join) => {
                        show_error_dialog(window, vcx, "Cannot save project", &join.to_string());
                    }
                });
            });
        })
        .detach();
    }

    /// Issue #87: delete the selected placement from the active board.
    /// Clones the board, removes the placement from `frames`, saves via
    /// `Store::save_board`, and clears the selection. The live bridge
    /// repaints on the change event.
    fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(state) = self.active_project_state() else {
            return;
        };
        let Some(db) = state.db.as_ref() else {
            return;
        };
        let project_name = db.name.clone();
        let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
            return;
        };
        let selection = state
            .tree
            .get(&board_path)
            .and_then(|t| t.selection.clone());
        let placement_id = match selection {
            Some(tree_model::SelectionId::Placement(id)) => id,
            Some(tree_model::SelectionId::Node { placement, .. }) => placement,
            None => return,
        };
        let Some((_, board)) = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(p, _)| p == &board_path)
        else {
            return;
        };
        let board_name = board.meta.id.clone();
        // Clear the selection immediately for responsive feedback.
        if let Some(state_mut) = self.active_project_state_mut() {
            state_mut
                .tree
                .entry(board_path.clone())
                .or_default()
                .selection = None;
        }
        self.tree_state.update(cx, |ts, cx| {
            ts.set_selected_item(None, cx);
        });
        // Placements are `places` edges; remove via unrelate_place.
        cx.spawn_in(window, async move |_this, cx| {
            let store2 = store.clone();
            let task = store.runtime().spawn(async move {
                let records = store2.record_index(&project_name).await?;
                let board_rid = records
                    .boards
                    .iter()
                    .find(|(_, name)| name == &board_name)
                    .map(|(rid, _)| rid.clone())
                    .ok_or_else(|| crate::storage::StorageError::Data {
                        message: format!("board `{board_name}` not found"),
                    })?;
                store2.unrelate_place(&board_rid, &placement_id).await
            });
            let result = task.await;
            let _ = cx.update(|_window, _app| {
                if let Err(e) = result {
                    eprintln!("proto: failed to delete placement: {e}");
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Handle key up on the canvas region (wave 7).
    ///
    /// Clears the Space key state. Also clears any active pan when Space
    /// is released, so a Space+left-drag pan ends cleanly.
    fn handle_key_up(&mut self, event: &KeyUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key.as_str() == "space" && self.space_held {
            self.space_held = false;
            // If a Space+left-drag pan is active, end it.
            if self.pan_active && self.pan_button == Some(MouseButton::Left) {
                self.pan_active = false;
                self.pan_button = None;
                self.pan_last_position = None;
                self.pan_board_path = None;
            }
            cx.notify();
        }
    }

    /// Clear all gesture state (wave 7). Called on canvas blur, window
    /// deactivation, tab switch, and successful project open so that
    /// space_held, pan_active, pan_button, pan_last_position,
    /// pan_board_path, last_pinch_instant, and the scroll gesture latch
    /// never go stale.
    fn clear_gesture_state(&mut self, cx: &mut Context<Self>) {
        let changed = self.space_held
            || self.pan_active
            || self.pan_button.is_some()
            || self.pan_last_position.is_some()
            || self.pan_board_path.is_some()
            || self.last_pinch_instant.is_some()
            || self.scroll_gesture_owner.is_some();
        self.space_held = false;
        self.pan_active = false;
        self.pan_button = None;
        self.pan_last_position = None;
        self.pan_board_path = None;
        self.last_pinch_instant = None;
        self.scroll_gesture_owner = None;
        self.scroll_gesture_last_instant = None;
        if changed {
            cx.notify();
        }
    }
}

/// Issue #42: frame player controls (play/stop, reset, fullscreen).
impl CanvasView {
    /// Dispatch one player-chrome button action (issue #42). Called from
    /// the [`PlayerChromeCapture`] capture-phase listener when the click
    /// hit-tests a published button rect. Returns whether the hit was
    /// acted on (a stale hit — e.g. its board is no longer active after
    /// a tab switch — is NOT acted on and the event propagates).
    fn on_player_button(
        &mut self,
        hit: player::PlayerButtonHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active_board_path() != Some(hit.board_path.as_str()) {
            return false;
        }
        match hit.button {
            player::PlayerButton::Play => {
                self.toggle_frame_play(&hit.board_path, &hit.placement_id, cx);
            }
            player::PlayerButton::Reset => {
                self.reset_frame_view(&hit.board_path, &hit.placement_id, cx);
            }
            player::PlayerButton::Fullscreen => {
                self.open_frame_fullscreen(&hit.board_path, &hit.placement_id, window, cx);
            }
        }
        true
    }

    /// Issue #42: toggle the placement's play (preview mode). Play is a
    /// VIEW-STATE toggle, not an animation transport (no animations exist
    /// yet — issue #18 is Backlog): it gates scroll capture
    /// ([`scroll_router::select_owner`]) and selects the play/stop glyph
    /// of the always-visible chrome. The scroll gesture latch is cleared
    /// so the next gesture re-selects its owner under the new gate state
    /// (a gesture latched to an inner scroller must not survive the toggle).
    fn toggle_frame_play(&mut self, board_path: &str, placement_id: &str, cx: &mut Context<Self>) {
        self.scroll_gesture_owner = None;
        self.scroll_gesture_last_instant = None;
        let Some(state) = self.active_project_state() else {
            return;
        };
        let key = player::placement_key(board_path, placement_id);
        let mut view_states = state.frame_view.borrow_mut();
        let active = !view_states.is_play_active(&key);
        view_states.set_play_active(&key, active);
        drop(view_states);
        cx.notify();
    }

    /// Issue #42: reset the placement's VIEW state — inner scroll offsets
    /// and the play flag (see [`ProjectState::reset_frame_view`]). Content
    /// edits are never reverted; board zoom/pan is board-scoped shared
    /// state and deliberately untouched. The scroll gesture latch is
    /// cleared so no gesture keeps scrolling a reset scroller.
    fn reset_frame_view(&mut self, board_path: &str, placement_id: &str, cx: &mut Context<Self>) {
        self.scroll_gesture_owner = None;
        self.scroll_gesture_last_instant = None;
        let Some(state) = self.active_project_state_mut() else {
            return;
        };
        state.reset_frame_view(board_path, placement_id);
        cx.notify();
    }

    /// Issue #42: open the NATIVE fullscreen window for one frame — like
    /// a video player or slides presentation: the window opens in the
    /// platform fullscreen state (Esc exits), shows ONLY the frame, and
    /// keeps its aspect ratio (letterboxed on the other axis — the
    /// geometry lives in [`player::letterbox_fit`] and
    /// [`fullscreen::FullscreenFrameView`]).
    ///
    /// Issue #46 step 2: ENTERING fullscreen activates play (preview
    /// mode) for the placement ON THE BOARD — the board chrome turns to
    /// its stop glyph and the board frame's inner scrollers own scroll
    /// gestures — and the fullscreen window shares this project's
    /// [`player::FrameViewStore`] (via an `Rc` clone) so its own scroll
    /// router reads the same flag. EXITING (Esc) is a one-way door: play
    /// stays active on the board, nothing syncs back on exit.
    ///
    /// No-op for dangling frame references or unknown placements (never
    /// a panic) — and those no-ops leave the play flag untouched (the
    /// activation below runs only when the open actually proceeds).
    fn open_frame_fullscreen(
        &mut self,
        board_path: &str,
        placement_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.active_project_state() else {
            return;
        };
        let Some(placement) = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(path, _)| path == board_path)
            .and_then(|(_, board)| {
                board
                    .frames
                    .iter()
                    .find(|placement| placement.id == placement_id)
            })
            .cloned()
        else {
            return;
        };
        if !state
            .loaded
            .workspace
            .frames
            .iter()
            .any(|(path, _)| path == &placement.frame)
        {
            return;
        }
        let project = LoadedProject {
            workspace: state.loaded.workspace.clone(),
            themes: state.loaded.themes.clone(),
            source_dir: state.loaded.source_dir.clone(),
        };
        // Issue #46 step 2: the fullscreen window shares the board's
        // play view-state store, so both windows' scroll routers read
        // the same flags.
        let frame_view = state.frame_view.clone();
        let board_path = board_path.to_string();
        // Issue #46 step 2: ENTERING fullscreen activates play mode for
        // the placement ON THE BOARD (one-way door — Esc keeps it
        // active). Mirrors toggle_frame_play: clear the scroll-gesture
        // latch so no in-flight gesture keeps its pre-fullscreen owner,
        // set the flag, and notify so the board chrome repaints with the
        // stop glyph and the board router's play gate opens. Runs only
        // here, after the no-op guards above.
        self.scroll_gesture_owner = None;
        self.scroll_gesture_last_instant = None;
        let key = player::placement_key(&board_path, &placement.id);
        frame_view.borrow_mut().set_play_active(&key, true);
        cx.notify();
        // The restore bounds are the current window's bounds; the
        // platform takes care of the fullscreen transition and Esc.
        let restore = window.window_bounds().get_bounds();
        let options = WindowOptions {
            window_bounds: Some(gpui_kit::WindowBounds::Fullscreen(restore)),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                fullscreen::FullscreenFrameView::new(
                    project, board_path, placement, frame_view, window, cx,
                )
            })
        })
        .detach();
    }
}

/// Show an error alert dialog with the given title and message.
fn show_error_dialog(window: &mut Window, cx: &mut App, title: &str, message: &str) {
    let title = title.to_string();
    let message = message.to_string();
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .title(title.clone())
            .description(message.clone())
            .confirm()
    });
}

/// Show the alert dialog of a failed open (Phase 3b-2: shared by the
/// filesystem and the store open flows, so both surface failures
/// identically). `Opened` is not a failure and shows nothing.
fn show_open_failure(window: &mut Window, cx: &mut App, result: OpenProjectResult) {
    match result {
        OpenProjectResult::LoadFailed(message) => {
            show_error_dialog(window, cx, "Cannot open project", &message);
        }
        OpenProjectResult::ValidationBlocked(lines) => {
            show_error_dialog(window, cx, "Project has errors", &lines.join("\n"));
        }
        OpenProjectResult::ThemeFailed(message) => {
            show_error_dialog(window, cx, "Cannot load themes", &message);
        }
        OpenProjectResult::Opened(_) => {}
    }
}

impl Render for CanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Issue #80: while the profiling overlay is enabled AND a board
        // is actually displayed, drive the next frame so the HUD stays
        // live. The drive notifies the CANVAS PANEL (see the
        // `profiling_panel` field doc): the dock embeds panels as cached
        // views and GPUI dirties only the notified view and its
        // ancestors, so notifying this view would re-render it without
        // rebuilding the board content — the probe would never record a
        // frame. Notifying the panel dirties it and its ancestors (this
        // view included), so the board content rebuilds (opening the
        // probe's frame entry) and this drive re-registers every frame.
        // Pinned by profiling_frame_loop_sustains_and_terminates with
        // draw-only cycles — render_frame forces a full re-render
        // (refreshing=true) and cannot catch a wrong notify target.
        // The board gate (review P2c) keeps the home screen and the
        // no-board fallbacks from burning full-app re-renders with zero
        // probe data; the loop resumes on its own when a board is
        // displayed again. When disabled nothing is scheduled, so the
        // app returns to on-demand rendering. Overhead of profiling
        // mode: a continuously driven frame loop plus the probe's
        // guarded clock reads — see `toggle_profiling`.
        if self.profiling_enabled && self.board_displayed() {
            if let Some(panel) = self.profiling_panel.upgrade() {
                let panel_id = panel.entity_id();
                window.on_next_frame(move |_, cx| cx.notify(panel_id));
            }
        }
        // The app theme's semantic color tokens: every chrome color in this
        // view and in the board canvas reads from here, so the chrome follows
        // the system-following appearance. IR content colors never do.
        let colors = cx.theme().semantic_tokens().colors;

        // Build the project tab bar: a home button (LayoutDashboard icon)
        // on the left, then one tab per open project (each showing the
        // project name with a close button), then the Open button.
        let mut project_tabs_row = div()
            .flex()
            .flex_row()
            .gap_1()
            .items_center()
            .child(
                Button::new("home-button")
                    .icon(IconName::LayoutDashboard)
                    .tooltip("Home")
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.select_home(cx);
                    })),
            )
            .child(div().w(px(1.)).h(px(20.)).bg(colors.border));

        for path in &self.project_order {
            if let Some(state) = self.projects.get(path) {
                let is_active = self.active_project.as_ref() == Some(path);
                let name = state.display_name().to_string();
                let path_for_select = path.clone();
                let path_for_close = path.clone();
                let tab_button = div()
                    .id(format!("project-tab-{}", path.display()))
                    .flex()
                    .flex_row()
                    .gap_1()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(is_active, |div| {
                        div.bg(colors.accent).text_color(colors.accent_foreground)
                    })
                    .when(!is_active, |div| div.text_color(colors.foreground))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.select_project(&path_for_select, cx);
                    }))
                    .child(Label::new(name))
                    .child(
                        Button::new(format!("close-{}", path.display()))
                            .icon(IconName::Close)
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _window, cx| {
                                this.close_project(&path_for_close, cx);
                            })),
                    );
                project_tabs_row = project_tabs_row.child(tab_button);
            }
        }

        project_tabs_row =
            project_tabs_row.child(Button::new("open-project").label("Open").on_click(
                cx.listener(|this, _, window, cx| {
                    this.open_project(window, cx);
                }),
            ));
        project_tabs_row =
            project_tabs_row.child(Button::new("new-project").label("New Project").on_click(
                cx.listener(|this, _, window, cx| {
                    this.new_project(window, cx);
                }),
            ));

        let title_bar = TitleBar::new().child(project_tabs_row);

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(colors.background)
            // Wave 7: pan tracking on the root div (always hovered) so
            // mouse move/up events are received even when the pointer
            // leaves the canvas region during a drag.
            .on_mouse_move(cx.listener(|this, event, window, cx| {
                this.handle_mouse_move(event, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.handle_mouse_up(event, window, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, event, window, cx| {
                    this.handle_mouse_up(event, window, cx);
                }),
            )
            // Wave C' (D12): the native menu File > Open and the global
            // Cmd/Ctrl+O key binding dispatch OpenProject through the
            // focus path; the root is the common ancestor of every
            // focusable region, so the action bubbles here.
            .on_action(cx.listener(|this, _: &OpenProject, window, cx| {
                this.open_project(window, cx);
            }))
            // Issue #82: File > Save and Cmd/Ctrl+S dispatch SaveProject
            // through the focus path, same as OpenProject.
            .on_action(cx.listener(|this, _: &SaveProject, window, cx| {
                this.save_project(window, cx);
            }))
            // Issue #80: the Debug menu's Profiling Overlay item and the
            // global Cmd/Ctrl+Shift+P binding dispatch ToggleProfiling
            // through the focus path; the root is the common ancestor of
            // every focusable region, so the action bubbles here.
            .on_action(cx.listener(|this, _: &ToggleProfiling, window, cx| {
                this.toggle_profiling(window, cx);
            }))
            .child(title_bar);

        if self.active_project.is_some() {
            // Wave C' (D4): the board TabBar is removed; the content
            // region is the dock area — Boards panel in the left dock,
            // Canvas panel in the center. Board switching happens in the
            // Boards panel (D8). R1: the docks sit below the top bar, so
            // the window buttons (in the top bar row) never overlap dock
            // chrome. R2: window dragging stays with the top bar (the
            // TitleBar owns the drag region); panel drag-and-drop lives
            // inside the content region below it.
            root = root.child(div().flex_1().min_h_0().child(self.dock_area.clone()));
        } else {
            // Home screen: shown when no project is active (all closed or
            // home button clicked).
            root = root.child(self.home_screen(cx, &colors));
        }
        root
    }
}

impl CanvasView {
    /// Select a board tab by index in the active project (wave 7 production
    /// method).
    ///
    /// Owns the full selection flow: updates `BoardTabs::active`, clears
    /// gesture state on successful selection (so a drag/pinch cannot
    /// migrate to another board), and notifies. Out-of-range indices are
    /// ignored and do NOT clear gesture state.
    ///
    /// Used by both the TabBar `on_click` listener and production tests,
    /// ensuring the test exercises the same code path as the UI.
    pub fn select_board(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(state) = self.active_project_state_mut() {
            if state.tabs.select(index) {
                // Wave 7: clear gesture state on tab switch so a
                // drag/pinch cannot migrate to another board.
                self.clear_gesture_state(cx);
            }
        }
        // Wave D': rebuild the component tree for the newly active board
        // (no-op when the board did not change).
        self.sync_tree(cx);
        cx.notify();
    }

    /// Boards list model for the Boards dock panel (wave C'): board labels
    /// in workspace order plus the active index of the active project.
    /// `None` when no project is active (home screen). The panel renders
    /// this model and routes clicks back through
    /// [`CanvasView::select_board`], replacing the removed board TabBar
    /// (D4/D8).
    pub(crate) fn boards_model(&self) -> Option<(Vec<String>, usize)> {
        self.active_project_state()
            .map(|state| (state.tabs.labels().to_vec(), state.tabs.active()))
    }

    /// Wave D': what the Tree panel shows for the current active state.
    pub(crate) fn tree_panel_state(&self) -> panels::TreePanelState {
        let Some(state) = self.active_project_state() else {
            return panels::TreePanelState::NoProject;
        };
        let Some(board_path) = state.tabs.active_path() else {
            return panels::TreePanelState::NoBoards;
        };
        let board = state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(path, _)| path == board_path)
            .map(|(_, board)| board);
        match board {
            Some(board) if board.frames.is_empty() => panels::TreePanelState::EmptyBoard,
            Some(_) => panels::TreePanelState::Ready,
            // Unreachable in practice (validation loads every listed
            // board); treated as no boards rather than panicking.
            None => panels::TreePanelState::NoBoards,
        }
    }

    /// Wave D': rebuild the component tree for the active project and
    /// board when either changed. Called from every path that changes the
    /// active project or board (open, select, close, board switch); the
    /// synced key makes repeated calls no-ops. Restores the board's stored
    /// expansion and selection after the rebuild.
    fn sync_tree(&mut self, cx: &mut App) {
        let key = self.active_project.as_ref().and_then(|dir| {
            let state = self.projects.get(dir)?;
            let board_path = state.tabs.active_path()?.to_string();
            Some((
                dir.clone(),
                board_path,
                state.generation,
                state.content_revision,
            ))
        });
        if key == self.tree_synced {
            return;
        }
        self.tree_synced = key.clone();
        let rows = key.as_ref().and_then(|(dir, board_path, _, _)| {
            let state = self.projects.get(dir)?;
            let (_, board) = state
                .loaded
                .workspace
                .boards
                .iter()
                .find(|(path, _)| path == board_path)?;
            Some(tree_model::board_tree(&state.loaded.workspace, board))
        });
        let Some(rows) = rows else {
            // No active board (home screen, project without boards, or an
            // unresolvable board path): clear the tree.
            self.tree_rows = std::rc::Rc::new(std::collections::HashMap::new());
            self.tree_state
                .update(cx, |state, cx| state.set_items(Vec::new(), cx));
            return;
        };
        let (dir, board_path, _, _) = key.expect("rows imply a key");
        // Per-board tree state: on first show, the top-level placement
        // rows start expanded so the frame roots are visible immediately.
        {
            let project = self.projects.get_mut(&dir).expect("active project");
            project
                .tree
                .entry(board_path.clone())
                .or_insert_with(|| BoardTreeState {
                    expanded: rows
                        .iter()
                        .filter(|row| row.depth == 0 && !row.children.is_empty())
                        .map(|row| row.item_id.clone())
                        .collect(),
                    selection: None,
                });
        }
        let (expanded, selection) = {
            let project = &self.projects[&dir];
            let board_tree = &project.tree[&board_path];
            (board_tree.expanded.clone(), board_tree.selection.clone())
        };
        let items: Vec<TreeItem> = rows.iter().map(|row| tree_item(row, &expanded)).collect();
        self.tree_rows = std::rc::Rc::new(tree_model::row_info_map(&rows));
        self.tree_state.update(cx, |state, cx| {
            state.set_items(items, cx);
            if let Some(selection) = selection {
                // set_selected_item reads only the item id: it selects the
                // row and expands any collapsed ancestors, so the stored
                // selection is visible again after the rebuild.
                let probe = TreeItem::new(selection.item_id(), "");
                state.set_selected_item(Some(&probe), cx);
            }
        });
    }

    /// Wave D': record user-visible expansion changes in the active
    /// board's tree state, so switching boards and back restores them.
    /// Tree events arrive at the effect flush, when the active board is
    /// already the one the event belongs to.
    fn on_tree_event(&mut self, event: &TreeEvent, _cx: &mut Context<Self>) {
        let Some(state) = self.active_project_state_mut() else {
            return;
        };
        let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
            return;
        };
        let tree = state.tree.entry(board_path).or_default();
        match event {
            TreeEvent::Expanded(id) => {
                tree.expanded.insert(id.to_string());
            }
            TreeEvent::Collapsed(id) => {
                tree.expanded.remove(id.as_str());
            }
        }
    }

    /// Wave D': mirror the gpui-kit tree's internal selection into the
    /// active board's tree state. The tree owns the visual selection; this
    /// keeps the domain [`tree_model::SelectionId`] authoritative for the
    /// wave-E' inspector. Runs on every tree notify; the comparison makes
    /// no-change notifications no-ops, so sync-driven restores do not
    /// loop.
    fn on_tree_selection_changed(&mut self, cx: &mut Context<Self>) {
        let selected = self
            .tree_state
            .read(cx)
            .selected_item()
            .map(|item| item.id.to_string());
        let Some(item_id) = selected else {
            // No selection (cleared tree): nothing to store.
            return;
        };
        let Some(selection) = self
            .tree_rows
            .get(&item_id)
            .map(|info| info.selection.clone())
        else {
            return;
        };
        let changed = {
            let Some(state) = self.active_project_state_mut() else {
                return;
            };
            let Some(board_path) = state.tabs.active_path().map(str::to_string) else {
                return;
            };
            let tree = state.tree.entry(board_path).or_default();
            if tree.selection.as_ref() != Some(&selection) {
                tree.selection = Some(selection);
                true
            } else {
                false
            }
        };
        // Issue #84/#33: the canvas is rendered inside the dock-cached
        // CanvasPanel, which re-renders only when this view notifies.
        // Without this notify a sidebar selection updated the state but
        // never repainted the canvas, so the selection highlight (and the
        // resize handles) never appeared.
        if changed {
            // Issue #89: a new selection drops the previous subject's
            // inline edit error.
            self.inspector_error = None;
            cx.notify();
        }
    }

    /// The active board's canvas: placements as positioned rectangles
    /// inside a scrollable container, with wave-6 zoom, focus and scroll
    /// handling. Falls back to a plain hint when the project has no boards
    /// or the active tab's board path does not resolve to a loaded board.
    ///
    /// `colors` are the app theme's semantic color tokens, threaded in so
    /// the board canvas can paint its editor chrome (viewport surround,
    /// placement outlines and labels) without reaching into the
    /// context itself. IR content colors resolve inside the canvas from the
    /// project's IR theme/mode only.
    /// Issue #80 (review P2c): whether a board canvas is actually
    /// displayed right now — mirrors the condition chain of
    /// [`CanvasView::board_content`]'s fallbacks (no active project,
    /// no active board, board path not found). The profiling frame
    /// loop is gated on this so those states do not drive full-app
    /// re-renders with zero probe data; the probe's gap handling
    /// ([`custom_canvas::LIVE_PROBE_GAP_THRESHOLD`]) covers the
    /// interval spanning such a span.
    fn board_displayed(&self) -> bool {
        let Some(state) = self.active_project_state() else {
            return false;
        };
        let Some(path) = state.tabs.active_path() else {
            return false;
        };
        state
            .loaded
            .workspace
            .boards
            .iter()
            .any(|(board_path, _)| board_path == path)
    }

    fn board_content(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: &ColorTokens,
    ) -> impl IntoElement {
        let Some(state) = self.active_project_state() else {
            return div()
                .flex_1()
                .p_4()
                .child(Label::new("No project selected."))
                .into_any_element();
        };
        let Some(path) = state.tabs.active_path() else {
            return div()
                .flex_1()
                .p_4()
                .child(Label::new("This project has no boards."))
                .into_any_element();
        };
        match state
            .loaded
            .workspace
            .boards
            .iter()
            .find(|(board_path, _)| board_path == path)
        {
            Some((_, board)) => self
                .render_board_canvas(state, board, path, window, cx, colors)
                .into_any_element(),
            None => div()
                .flex_1()
                .p_4()
                .child(Label::new(format!("Board not found: {path}")))
                .into_any_element(),
        }
    }

    /// Render the board canvas for wave 6+: a focusable, key-context-scoped
    /// region holding a scroll container whose content geometry is scaled
    /// by the board's viewport zoom. The canvas region carries the zoom
    /// `on_action` handlers and a semantic focus ring; clicking it focuses
    /// it. Title bar, tabs and dialogs are outside this region and stay at
    /// fixed scale.
    ///
    /// Waves 8-9 + canvas-engine migration (final): each resolved
    /// placement renders its frame root as real structural content inside
    /// the placement outline, built by the custom paint engine
    /// (`custom_canvas::prototype_content`) from the shared planner
    /// ([`frame_plan::plan_frame`]); rect-only/unresolved placements keep
    /// the wave-3 rectangle, label chip and indicator treatment.
    fn render_board_canvas(
        &self,
        state: &ProjectState,
        board: &crate::Board,
        board_path: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
        colors: &ColorTokens,
    ) -> impl IntoElement {
        // Issue #80: time the board-content build into the live probe
        // when profiling is enabled — the production equivalent of the
        // #78 harness host's build-phase timing (the content-construction
        // region runs inside the view render, before the canvas element's
        // own phases). Guarded on the view flag, so a disabled overlay
        // executes zero clock reads here.
        let build_start = self.profiling_enabled.then(std::time::Instant::now);
        let project = &state.loaded;
        let viewport = state.viewports.get_or_default(board_path);
        let scale = viewport.scale();

        // Phase 3b-2: store-opened projects resolve placement geometry
        // through the render cache keyed by places-edge record id, so a
        // live update recomputes only the invalidated placements;
        // filesystem-opened projects keep the direct computation.
        let rects = match &state.db {
            Some(db) => {
                let mut cache = db.cache.borrow_mut();
                board
                    .frames
                    .iter()
                    .map(|placement| {
                        let edge_rid = db.index.edge_rid(board_path, &placement.id);
                        let cached = edge_rid
                            .and_then(|rid| cache.geometry(rid).map(|entry| entry.rect.clone()));
                        match cached {
                            Some(rect) => rect.to_rect(&placement.id),
                            None => {
                                let rect =
                                    board_canvas::placement_rect(&project.workspace, placement);
                                if let Some(rid) = edge_rid {
                                    cache.put_geometry(
                                        rid.to_string(),
                                        CachedGeometry {
                                            board_key: board_path.to_string(),
                                            placement_id: placement.id.clone(),
                                            rect: CachedRect::from_rect(&rect),
                                        },
                                    );
                                }
                                rect
                            }
                        }
                    })
                    .collect::<Vec<_>>()
            }
            None => board_canvas::placement_rects(&project.workspace, board),
        };
        // Issue #85: apply the live drag offset for visual feedback
        // during drag-to-move. The dragged placement's rect is shifted
        // by the current drag delta (board-logical coordinates).
        let mut rects = rects;
        if let Some((drag_id, dx, dy)) = state.drag_offset.borrow().as_ref() {
            for rect in rects.iter_mut() {
                if &rect.id == drag_id {
                    rect.x += dx;
                    rect.y += dy;
                }
            }
        }
        // Issue #86: apply the live resize preview rect. The resizing
        // placement's rect is replaced by the predicted rect (position
        // and size), giving real-time visual feedback during the drag.
        if let Some((resize_id, nx, ny, nw, nh)) = state.resize_offset.borrow().as_ref() {
            for rect in rects.iter_mut() {
                if &rect.id == resize_id {
                    rect.x = *nx;
                    rect.y = *ny;
                    rect.w = *nw;
                    rect.h = *nh;
                }
            }
        }
        // Wave B' (D2): the scrollable content is the placements bbox
        // expanded by a dynamic margin of one viewport per side, so any
        // placement can be scrolled completely out of view at any zoom.
        // The viewport size comes from the scroll handle's resolved
        // bounds; before the first layout they are zero, so fall back to
        // the size cached by earlier renders, then to a constant.
        // The initial scroll offset is set once by the OwnerHitbox
        // prepaint (post-layout bounds, always current); this cache only
        // tracks the size for the zero-bounds margin fallback.
        let scroll_handle = state
            .scroll_handles
            .get(board_path)
            .cloned()
            .unwrap_or_else(ScrollHandle::new);
        let bounds = scroll_handle.bounds();
        let bounds_w = bounds.size.width.as_f32();
        let bounds_h = bounds.size.height.as_f32();
        let (viewport_w, viewport_h) = if bounds_w > 0.0 && bounds_h > 0.0 {
            state
                .viewport_sizes
                .borrow_mut()
                .insert(board_path.to_string(), (bounds_w, bounds_h));
            (bounds_w, bounds_h)
        } else {
            state
                .viewport_sizes
                .borrow()
                .get(board_path)
                .copied()
                .unwrap_or(FALLBACK_VIEWPORT_SIZE)
        };
        let virtual_bounds =
            board_canvas::virtual_content_bounds(&rects, viewport_w, viewport_h, scale);
        let shifted_rects: Vec<board_canvas::PlacementRect> = rects
            .iter()
            .map(|r| board_canvas::PlacementRect {
                x: r.x - virtual_bounds.origin_x,
                y: r.y - virtual_bounds.origin_y,
                ..r.clone()
            })
            .collect();
        // The optional culling viewport shares shifted_rects' shifted,
        // unscaled logical coordinate space. The initial offset is applied
        // later by OwnerHitbox::prepaint, so do not expose a viewport until
        // that initialization has completed for this board.
        let render_offset = scroll_handle.offset();
        let culling_viewport = if state.offset_initialized.borrow().contains(board_path) {
            Some(board_canvas::PlacementViewport::from_scroll_offset(
                render_offset.x.as_f32(),
                render_offset.y.as_f32(),
                viewport_w,
                viewport_h,
                scale,
            ))
        } else {
            None
        };
        // Per-board scroll handle: each board retains its own ScrollHandle
        // keyed by stable board path, so switching tabs restores that
        // board's own offset. The ElementId is namespaced by project
        // generation + board path (length-prefixed, separator-safe) so
        // GPUI does not share element state across boards or project
        // reopens. Handles are pre-created on project open; fall back to
        // a fresh handle if somehow missing.
        let scroll_element_id = frame_plan::board_scroll_element_id(state.generation, board_path);
        // Canvas-engine migration phase 3 (final): the custom paint-only
        // engine (`custom_canvas`) is the ONLY board content construction
        // — the legacy native Div emitter (`frame_render`) is deleted and
        // no eager native build runs anymore. `prototype_content` is
        // total: it always returns a canvas (an empty board yields an
        // empty content root with zero placement children), so no
        // fallback path exists. The custom engine renders ALL placements
        // in board order (rect-only placements get a screen-space chip,
        // multiline text is supported); the placement outline is a 1px
        // screen-space hairline at any zoom while IR box borders scale
        // with the zoom.
        //
        // Item 5: the custom path owns the view-owned inner scroll
        // registry (same keys, same retained handles).
        // `patch_scroll_handles` is the registry's only writer since the
        // native emitter was deleted, so the old override-clearing
        // semantics are gone: with a single total engine there is no
        // second writer and no fallback frame that skips registry writes.
        // Issue #42: the player-button hit sink is cleared at render
        // time and republished by the canvas engine's prepaints later
        // this frame, so the click router always reads the latest
        // frame's rects.
        state.player_button_hits.borrow_mut().clear();
        // Issue #83: the selection hit sink is cleared at render time
        // and republished by the canvas engine at prepaint. The click
        // router reads it at event time (after prepaint); the selection
        // highlight is drawn inside the canvas engine's paint pass and
        // needs no view-layer snapshot.
        state.selection_hits.borrow_mut().clear();
        let content: gpui_kit::AnyElement = {
            let mut entries = state.frame_scroll_handles.borrow_mut();
            let mut plan_cache = state.plan_cache.borrow_mut();
            let mut registry = frame_plan::ScrollRegistry {
                entries: &mut entries,
                board_path,
                owner_counter: self.owner_counter.clone(),
            };
            // Issue #42/#46: always-visible player chrome — every
            // resolved placement builds its three buttons and publishes
            // their rects at prepaint.
            let view_states = state.frame_view.borrow();
            let canvas = custom_canvas::prototype_content_with_cache(
                project,
                board,
                board_path,
                &shifted_rects,
                culling_viewport,
                scale,
                virtual_bounds.width,
                virtual_bounds.height,
                state.generation,
                colors,
                &mut registry,
                Some(custom_canvas::PlayerChromeInput {
                    view_states: &view_states,
                    hits: state.player_button_hits.clone(),
                }),
                &mut plan_cache,
                state.content_revision,
                &state.shaping_cache,
            );
            // Issue #80: lend the live probe into the canvas element only
            // while profiling is enabled — when disabled no probe is
            // attached and every guarded clock site stays inert.
            let canvas = if self.profiling_enabled {
                canvas.with_live_probe(self.live_probe.clone())
            } else {
                canvas
            };
            // Issue #83: lend the selection hit sink and the placement
            // box paths so the canvas engine publishes placement screen
            // rects at prepaint for click-to-select hit-testing.
            let selection_paths: Vec<(String, String)> = board
                .frames
                .iter()
                .map(|placement| {
                    let id_prefix = frame_plan::placement_id_prefix(
                        state.generation,
                        board_path,
                        &placement.id,
                    );
                    (placement.id.clone(), format!("{id_prefix}/placement"))
                })
                .collect();
            let canvas = canvas.with_selection_hits(state.selection_hits.clone(), selection_paths);
            // Issue #84: pass the selected placement's box path and the
            // ring color so the canvas engine draws the highlight border
            // at paint time — inside the engine, where screen
            // coordinates are exact.
            let selection = state.tree.get(board_path).and_then(|t| t.selection.clone());
            let selected_path = selection.as_ref().and_then(|sel| {
                let placement_id = match sel {
                    tree_model::SelectionId::Placement(id) => id,
                    tree_model::SelectionId::Node { placement, .. } => placement,
                };
                board
                    .frames
                    .iter()
                    .find(|p| &p.id == placement_id)
                    .map(|p| {
                        let id_prefix =
                            frame_plan::placement_id_prefix(state.generation, board_path, &p.id);
                        format!("{id_prefix}/placement")
                    })
            });
            // Issue #33: a sidebar node selection highlights the node
            // itself inside the owning placement, not only the
            // placement box. The engine matches the raw node path
            // hierarchically inside the placement subtree (raw paths
            // repeat across placements of the same frame). Falls back
            // to the placement-box highlight when the node path cannot
            // be resolved.
            let selected_node = match &selection {
                Some(tree_model::SelectionId::Node { placement, node }) => {
                    selected_path.clone().and_then(|placement_box| {
                        let frame =
                            board
                                .frames
                                .iter()
                                .find(|p| &p.id == placement)
                                .and_then(|p| {
                                    state
                                        .loaded
                                        .workspace
                                        .frames
                                        .iter()
                                        .find(|(path, _)| path == &p.frame)
                                        .map(|(_, f)| f)
                                })?;
                        find_node_path(&frame.root, node)
                            .map(|node_path| (placement_box, node_path))
                    })
                }
                _ => None,
            };
            let canvas = match selected_node {
                Some((placement_box, node_path)) => {
                    canvas.with_selected_node(placement_box, node_path, colors.ring)
                }
                None => canvas.with_selected_path(selected_path, colors.ring),
            };
            // Driver-gated test hook: attach the observation probe so
            // tests can assert what the paint pass actually drew.
            #[cfg(all(test, feature = "driver"))]
            let canvas = match &self.test_probe {
                Some(probe) => canvas.with_probe(probe.clone()),
                None => canvas,
            };
            canvas.into_any_element()
        };
        // Issue #80: open this frame's live-probe entry with the measured
        // build phase. The canvas element's request_layout / prepaint /
        // paint fill in the remaining phases later in this same frame
        // (the same pairing the #78 harness relies on).
        if let Some(start) = build_start {
            self.live_probe.begin_frame_time(start.elapsed());
        }
        // Editor-owned app chrome: the board canvas content background is
        // the semantic `background` token, so it follows the system
        // appearance. The IR no longer carries a board background; the
        // custom canvas root paints no background of its own, so this
        // shows through wherever no placement covers it.
        // Token contract (pinning test declined: gpui-kit test support
        // does not inspect painted backgrounds, and this wiring is an
        // inline `.bg(...)` with no helper to extract without changing
        // production code): the scroll area paints `colors.background`,
        // the same semantic token the deleted content div used; the
        // custom canvas root must keep painting no background of its own
        // so this token shows through.
        let scroll_area = div()
            .id(scroll_element_id)
            .flex_1()
            .overflow_scroll()
            .track_scroll(&scroll_handle)
            .bg(colors.background)
            .child(content);

        // Wave 7/A2: ScrollCapture wraps the scroll area; its capture-phase
        // listener routes every scroll event to a single owner (Wave A2)
        // or to board zoom (wave 7) and stops propagation when handled, so
        // no native scroll handler runs for a routed event. Events outside
        // the board viewport return false and propagate untouched.
        let weak_view = cx.weak_entity();
        let scroll_capture = ScrollCapture::new(scroll_area, move |event, window, cx| {
            weak_view
                .update(cx, |view, cx| view.handle_scroll_capture(event, window, cx))
                .unwrap_or(false)
        });
        // Wave A2: the OwnerHitbox wrapper registers the board scroll
        // area's visible-region hitbox for the router at prepaint and
        // initializes the board's home view once (wave C'): the prepaint
        // computes the home view (fit-all scale, or the MIN_SCALE
        // left-padded vertically-centered fallback) from the captured
        // placements bbox and the resolved viewport bounds, sets the
        // scale on the view's viewport store and applies the offset.
        let scroll_capture = OwnerHitbox::new(
            scroll_capture,
            state.board_owner.clone(),
            self.owner_counter.clone(),
            Some(BoardOffsetInit {
                handle: scroll_handle.clone(),
                render_size: (viewport_w, viewport_h),
                render_offset,
                bbox: board_canvas::placements_bbox(&rects),
                weak_view: cx.weak_entity(),
                board_path: board_path.to_string(),
                initialized: state.offset_initialized.clone(),
            }),
        );
        // Issue #42/#46: capture-phase click routing for the always-visible
        // player buttons. The callback hit-tests the left mouse-down
        // position against the button rects the canvas engine published
        // at prepaint (topmost = last published = latest painted) and
        // dispatches the action; non-button clicks propagate untouched.
        let weak_view = cx.weak_entity();
        let hits = state.player_button_hits.clone();
        let scroll_capture = PlayerChromeCapture::new(scroll_capture, move |event, window, cx| {
            if event.button != MouseButton::Left {
                return false;
            }
            let position = (event.position.x.as_f32(), event.position.y.as_f32());
            let hit = hits
                .borrow()
                .iter()
                .rev()
                .find(|hit| player::rect_contains(hit.rect, position))
                .cloned();
            let Some(hit) = hit else {
                return false;
            };
            weak_view
                .update(cx, |view, cx| view.on_player_button(hit, window, cx))
                .unwrap_or(false)
        });

        let mut canvas_region = div()
            .id("board-canvas-region")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .track_focus(&self.canvas_focus)
            .key_context(CANVAS_KEY_CONTEXT)
            .on_action(cx.listener(|this, action: &ZoomIn, window, cx| {
                this.zoom_in(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &ZoomOut, window, cx| {
                this.zoom_out(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &ZoomReset, window, cx| {
                this.zoom_reset(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &ZoomFit, window, cx| {
                this.zoom_fit(action, window, cx);
            }))
            // Wave 7: mouse and trackpad gesture handlers.
            .on_pinch(cx.listener(|this, event, window, cx| {
                this.handle_pinch(event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.handle_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event, window, cx| {
                    this.handle_mouse_down(event, window, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.handle_key_down(event, window, cx);
            }))
            .on_key_up(cx.listener(|this, event, window, cx| {
                this.handle_key_up(event, window, cx);
            }))
            .on_click(
                cx.listener(|this, event: &gpui_kit::ClickEvent, window, cx| {
                    this.canvas_focus.focus(window, cx);
                    this.handle_canvas_click(event, window, cx);
                    cx.notify();
                }),
            )
            // Issue #91: the canvas region is the drop target for
            // primitives dragged from the Primitives panel (GPUI
            // in-window drag and drop; the panel rows are the drag
            // sources carrying the kind name as a String).
            .on_drop::<String>(cx.listener(|this, kind: &String, window, cx| {
                this.handle_primitive_drop(kind, window, cx);
            }))
            .child(scroll_capture);

        // Issue #34: no focus border on pointer interaction with the
        // board canvas. The previous `is_focused` border drew an
        // input-style ring around the entire canvas region on every
        // click, which read as an unwanted frame around the board and
        // confused selection feedback. Keyboard focus indication is
        // handled by the key-context/action system, not a visual ring.

        // Issue #84/#86: the selection highlight border and resize
        // handles are now drawn inside the canvas engine's paint pass
        // (CustomCanvas::draw_selection_highlight), where screen
        // coordinates are exact — the view-layer overlay with its
        // window-coordinate conversion was unreliable.

        // Issue #80: the profiling HUD paints above the canvas as an
        // absolutely positioned sibling AFTER the scroll capture, so it
        // is unaffected by board scroll and zoom. Rendered only while
        // profiling is enabled.
        if self.profiling_enabled {
            canvas_region = canvas_region.child(profiling_hud(&self.live_probe, colors));
        }

        // Floating reset-view button (bottom-right of the canvas):
        // returns the view to the home offset and 100% zoom so the user
        // cannot get lost on the infinite canvas. Same overlay pattern
        // as the profiling HUD — an absolutely positioned sibling after
        // the scroll capture, unaffected by board scroll and zoom. The
        // click stops propagation so it neither selects nor clears a
        // placement through the canvas region's own click handler.
        let reset_view_button = div().absolute().bottom(px(16.0)).right(px(16.0)).child(
            Button::new("reset-view-button")
                .icon(IconName::Frame)
                .tooltip("Reset view")
                .xsmall()
                .ghost()
                .on_click(
                    cx.listener(|this, _event: &gpui_kit::ClickEvent, _window, cx| {
                        cx.stop_propagation();
                        this.reset_view(cx);
                    }),
                ),
        );
        canvas_region = canvas_region.child(reset_view_button);

        canvas_region
    }
}

/// Number of recent frames the profiling HUD's median covers (issue
/// #80: "median of last 30").
const PROFILING_HUD_MEDIAN_WINDOW: usize = 30;

/// Issue #80 (review P4): a monospace family that actually RESOLVES on
/// each platform. gpui's `font_name_with_fallbacks`
/// (gpui-0.3.0 text_system.rs:1385-1396) maps only `.SystemUIFont`,
/// `.ZedSans` and `.ZedMono`; any other name passes through to the
/// platform font DB, and an unresolvable family silently falls back to
/// the proportional fallback stack (text_system.rs:616-631) — which is
/// what plain "monospace" did on macOS (gpui_platform_apple
/// text_system.rs `load_family` resolves via `select_family_by_name`
/// against real system families; "monospace" is not one), breaking the
/// padded column alignment. Menlo ships with macOS, Consolas with
/// Windows, and "monospace" is a fontconfig alias on Linux.
fn hud_monospace_family() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Menlo"
    }
    #[cfg(target_os = "windows")]
    {
        "Consolas"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "monospace"
    }
}

/// Format an optional duration as milliseconds for the HUD, with a
/// placeholder for gaps (excluded intervals, review P2b).
fn hud_ms(value: Option<std::time::Duration>) -> String {
    match value {
        Some(duration) => format!("{:>7.2}", duration.as_secs_f64() * 1000.0),
        None => "    —  ".to_string(),
    }
}

/// Issue #80: build the runtime frame-time profiling HUD — a small
/// absolutely positioned overlay in the canvas region's top-right
/// corner showing the #78/#76 phase split (build / request_layout /
/// prepaint / compute_layout / paint) plus two honestly labeled wall
/// quantities (issue #80 review P2a), each as last-completed-frame and
/// median-of-last-30 milliseconds:
///
/// - `wall interval`: the display frame period (delta between
///   consecutive render starts, ~16.7 ms at 60 Hz plus pacing) — NOT
///   CPU work; gaps above the probe's threshold are excluded and shown
///   as "—".
/// - `cpu work`: the sum of the measured phases (build +
///   request_layout + prepaint + paint; compute_layout is a sub-split
///   of prepaint, not added).
///
/// Both read only COMPLETED frames from the probe ring — the in-flight
/// entry (opened by this very render, phases filled only after it
/// returns) is never displayed (issue #80 review P1), so the first
/// frame of a session shows the "waiting for frames" branch.
///
/// CPU-side only: these phases cover the synchronous CPU frame work;
/// GPU rasterization, compositing and present are NOT visible here
/// (Instruments remains needed for that half).
///
/// The overlay div carries `.test_support()` so driver tests can query
/// its presence; outside `test-support` builds that call is a no-op
/// passthrough with zero overhead.
fn profiling_hud(probe: &custom_canvas::LiveFrameProbe, colors: &ColorTokens) -> impl IntoElement {
    use gpui_kit::TestSupportExt as _;
    let frames = probe.snapshot();
    let median = probe.median_times(PROFILING_HUD_MEDIAN_WINDOW);
    let mut hud = div()
        .flex()
        .flex_col()
        .absolute()
        .top(px(4.0))
        .right(px(4.0))
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.background.opacity(0.85))
        .text_color(colors.foreground)
        .font_family(hud_monospace_family())
        .text_size(px(11.0));
    match (frames.last(), median) {
        (Some(last), Some(median)) => {
            hud = hud.child(format!(
                "ms — last / med{} (completed frames)",
                PROFILING_HUD_MEDIAN_WINDOW
            ));
            // Two honestly labeled wall quantities (review P2a): the
            // display frame interval (wall, gaps excluded) and the CPU
            // work (sum of the measured phases).
            hud = hud.child(format!(
                "{:<15} {} / {}",
                "wall interval",
                hud_ms(last.frame_interval),
                hud_ms(median.frame_interval),
            ));
            hud = hud.child(format!(
                "{:<15} {:>7.2} / {:>7.2}",
                "cpu work",
                last.cpu_work().as_secs_f64() * 1000.0,
                median.cpu_work().as_secs_f64() * 1000.0,
            ));
            for (name, last_phase, median_phase) in [
                ("build", last.phases.build, median.phases.build),
                (
                    "request_layout",
                    last.phases.request_layout,
                    median.phases.request_layout,
                ),
                ("prepaint", last.phases.prepaint, median.phases.prepaint),
                (
                    "compute_layout",
                    last.phases.compute_layout,
                    median.phases.compute_layout,
                ),
                ("paint", last.phases.paint, median.phases.paint),
            ] {
                hud = hud.child(format!(
                    "{name:<15} {:>7.2} / {:>7.2}",
                    last_phase.as_secs_f64() * 1000.0,
                    median_phase.as_secs_f64() * 1000.0,
                ));
            }
        }
        _ => {
            // Live on the first frame of a session: the ring holds only
            // completed frames and the first begin leaves its entry in
            // flight (review P1).
            hud = hud.child("profiling: waiting for frames");
        }
    }
    hud.id("profiling-hud").test_support()
}

// Test-only accessors that mimic the old single-project field interface,
// so existing tests can be updated minimally. Each method delegates to the
// active project's state.
#[cfg(test)]
impl CanvasView {
    /// Test helper: access the active project's viewports store.
    fn test_viewports(&self) -> &ViewportStore {
        &self
            .active_project_state()
            .expect("no active project in test")
            .viewports
    }

    /// Test helper: access the active project's viewports store mutably.
    fn test_viewports_mut(&mut self) -> &mut ViewportStore {
        &mut self
            .active_project_state_mut()
            .expect("no active project in test")
            .viewports
    }

    /// Test helper: access the active project's loaded project.
    fn test_project(&self) -> &LoadedProject {
        &self
            .active_project_state()
            .expect("no active project in test")
            .loaded
    }

    /// Test helper: access the active project's board tabs.
    fn test_tabs(&self) -> &BoardTabs {
        &self
            .active_project_state()
            .expect("no active project in test")
            .tabs
    }

    /// Test helper: access the active project's board tabs mutably.
    fn test_tabs_mut(&mut self) -> &mut BoardTabs {
        &mut self
            .active_project_state_mut()
            .expect("no active project in test")
            .tabs
    }

    /// Test helper: access the active project's scroll handles map.
    fn test_scroll_handles(&self) -> &std::collections::HashMap<String, ScrollHandle> {
        &self
            .active_project_state()
            .expect("no active project in test")
            .scroll_handles
    }

    /// Test helper: access the active project's frame scroll registry.
    fn test_frame_scroll_handles(
        &self,
    ) -> &std::cell::RefCell<std::collections::HashMap<String, frame_plan::FrameScrollEntry>> {
        &self
            .active_project_state()
            .expect("no active project in test")
            .frame_scroll_handles
    }

    /// Test helper: access the active project's player view states
    /// (issue #42).
    fn test_frame_view(&self) -> &std::rc::Rc<std::cell::RefCell<player::FrameViewStore>> {
        &self
            .active_project_state()
            .expect("no active project in test")
            .frame_view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A unique temp directory for one test (tests run in parallel threads).
    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("proto-canvas-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, content: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn window_options_title_the_window_proto() {
        let options = window_options();
        let titlebar = options.titlebar.expect("titlebar options");
        assert_eq!(titlebar.title.as_ref().map(|t| t.as_str()), Some(APP_TITLE));
        assert_eq!(APP_TITLE, "Proto");
    }

    /// Issue #80: the menu bar always carries File + Debug, and the
    /// Debug menu's "Profiling Overlay" item's checkmark reflects the
    /// toggle state passed to `canvas_menus` (the state `set_menus`
    /// bakes into the native menu item on refresh).
    #[test]
    fn debug_menu_profiling_item_checked_reflects_toggle_state() {
        for (enabled, expected) in [(false, false), (true, true)] {
            let menus = canvas_menus(enabled);
            assert_eq!(menus.len(), 2, "File + Debug menus");
            assert_eq!(menus[0].name.as_str(), "File");
            assert_eq!(menus[1].name.as_str(), "Debug");
            assert_eq!(menus[1].items.len(), 1, "one Debug item");
            assert_eq!(
                menus[1].items[0].is_checked(),
                expected,
                "Profiling Overlay checkmark follows the toggle state"
            );
        }
    }

    /// default_a11y_for_kind: interactive kinds get a label, structural
    /// kinds get None.
    #[test]
    fn default_a11y_for_kind_covers_interactive_and_structural() {
        for kind in [
            "button",
            "text_input",
            "select",
            "checkbox",
            "radio",
            "switch",
            "slider",
        ] {
            let a11y = default_a11y_for_kind(kind);
            assert!(a11y.is_some(), "{kind} should have a11y");
            assert_eq!(a11y.unwrap().label, kind);
        }
        for kind in ["container", "text", "image", "overlay", "page"] {
            assert!(
                default_a11y_for_kind(kind).is_none(),
                "{kind} needs no a11y"
            );
        }
    }

    /// add_child_to_node: finds the target at any depth and appends;
    /// returns false when the id is absent.
    #[test]
    fn add_child_to_node_finds_target_at_any_depth() {
        let mut root = build_primitive_node("root", "container", None);
        let mut child = build_primitive_node("child", "container", None);
        child
            .children
            .push(build_primitive_node("grandchild", "text", None));
        root.children.push(child);

        // Add to the root.
        assert!(add_child_to_node(
            &mut root,
            "root",
            build_primitive_node("new1", "button", default_a11y_for_kind("button")),
        ));
        assert_eq!(root.children.len(), 2);

        // Add to a nested node.
        assert!(add_child_to_node(
            &mut root,
            "grandchild",
            build_primitive_node("new2", "text", None),
        ));
        assert_eq!(root.children[0].children[0].children.len(), 1);

        // Missing id returns false and changes nothing.
        let before = root.children.len();
        assert!(!add_child_to_node(
            &mut root,
            "nonexistent",
            build_primitive_node("new3", "text", None),
        ));
        assert_eq!(root.children.len(), before);
    }

    /// Issue #89: set_node_props replaces the props of the node carrying
    /// the target id at any depth and leaves everything else untouched.
    #[test]
    fn set_node_props_replaces_props_at_any_depth() {
        let mut root = build_primitive_node("root", "container", None);
        let mut child = build_primitive_node("child", "container", None);
        child
            .children
            .push(build_primitive_node("grandchild", "text", None));
        root.children.push(child);

        let props: crate::Props = serde_json::from_str(r#"{"text": {"content": "Hi"}}"#).unwrap();
        // Replace at depth 2.
        assert!(set_node_props(&mut root, "grandchild", props.clone()));
        assert_eq!(root.children[0].children[0].props, props);
        // The root and the middle node keep their (empty) props.
        assert_eq!(root.props, crate::Props::default());
        assert_eq!(root.children[0].props, crate::Props::default());
        // Replace at the root.
        assert!(set_node_props(&mut root, "root", crate::Props::default()));
        // Missing id returns false and changes nothing.
        let before = root.clone();
        assert!(!set_node_props(&mut root, "nonexistent", props));
        assert_eq!(root, before);
    }

    /// Issue #33: find_node_path returns the id path joined from the
    /// root — the raw plan path the canvas engine matches the
    /// node-level highlight against.
    #[test]
    fn find_node_path_joins_ids_from_the_root() {
        let root = build_primitive_node("root", "container", None);
        let mut content = build_primitive_node("content", "container", None);
        content
            .children
            .push(build_primitive_node("hello-text", "text", None));
        let mut root = root;
        root.children.push(content);
        root.children
            .push(build_primitive_node("sidebar", "container", None));

        assert_eq!(find_node_path(&root, "root").as_deref(), Some("root"));
        assert_eq!(
            find_node_path(&root, "hello-text").as_deref(),
            Some("root/content/hello-text")
        );
        assert_eq!(
            find_node_path(&root, "content").as_deref(),
            Some("root/content")
        );
        assert_eq!(
            find_node_path(&root, "sidebar").as_deref(),
            Some("root/sidebar")
        );
        assert_eq!(find_node_path(&root, "missing"), None);
    }

    /// Issue #86: resize rect computation — right handle increases
    /// width, left handle moves origin and decreases width, corners
    /// adjust both axes, minimum size is clamped.
    #[test]
    fn resize_rect_for_handle_computes_correct_rects() {
        let start = (100.0, 100.0, 200.0, 150.0);

        // Right handle: drag right (+dx) increases width.
        assert_eq!(
            resize_rect_for_handle(ResizeHandle::Right, start, (50.0, 0.0)),
            (100.0, 100.0, 250.0, 150.0)
        );
        // Right handle: drag left (-dx) decreases width.
        assert_eq!(
            resize_rect_for_handle(ResizeHandle::Right, start, (-50.0, 0.0)),
            (100.0, 100.0, 150.0, 150.0)
        );
        // Left handle: drag right (+dx) moves origin right and
        // decreases width.
        assert_eq!(
            resize_rect_for_handle(ResizeHandle::Left, start, (50.0, 0.0)),
            (150.0, 100.0, 150.0, 150.0)
        );
        // Left handle: drag left (-dx) moves origin left and increases
        // width.
        assert_eq!(
            resize_rect_for_handle(ResizeHandle::Left, start, (-50.0, 0.0)),
            (50.0, 100.0, 250.0, 150.0)
        );
        // BottomRight corner: both axes grow.
        assert_eq!(
            resize_rect_for_handle(ResizeHandle::BottomRight, start, (50.0, 30.0)),
            (100.0, 100.0, 250.0, 180.0)
        );
        // TopLeft corner: origin moves, both dimensions shrink.
        assert_eq!(
            resize_rect_for_handle(ResizeHandle::TopLeft, start, (20.0, 10.0)),
            (120.0, 110.0, 180.0, 140.0)
        );
        // Minimum size clamp: dragging far past the origin clamps to
        // 40px.
        let (_, _, w, h) = resize_rect_for_handle(ResizeHandle::Right, start, (-500.0, 0.0));
        assert_eq!(w, 40.0, "width clamps to 40px minimum");
        let (_, _, _, h) = resize_rect_for_handle(ResizeHandle::Bottom, start, (0.0, -500.0));
        assert_eq!(h, 40.0, "height clamps to 40px minimum");
    }

    /// Issue #86: resize handle hit-test finds each corner and edge.
    #[test]
    fn hit_test_resize_handle_covers_all_eight_handles() {
        let rect = gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(100.0), gpui_kit::px(100.0)),
            gpui_kit::size(gpui_kit::px(200.0), gpui_kit::px(150.0)),
        );
        let at = |x: f32, y: f32| gpui_kit::point(gpui_kit::px(x), gpui_kit::px(y));
        assert_eq!(
            hit_test_resize_handle(rect, at(100.0, 100.0)),
            Some(ResizeHandle::TopLeft)
        );
        assert_eq!(
            hit_test_resize_handle(rect, at(200.0, 100.0)),
            Some(ResizeHandle::Top)
        );
        assert_eq!(
            hit_test_resize_handle(rect, at(300.0, 100.0)),
            Some(ResizeHandle::TopRight)
        );
        assert_eq!(
            hit_test_resize_handle(rect, at(300.0, 175.0)),
            Some(ResizeHandle::Right)
        );
        assert_eq!(
            hit_test_resize_handle(rect, at(300.0, 250.0)),
            Some(ResizeHandle::BottomRight)
        );
        assert_eq!(
            hit_test_resize_handle(rect, at(200.0, 250.0)),
            Some(ResizeHandle::Bottom)
        );
        assert_eq!(
            hit_test_resize_handle(rect, at(100.0, 250.0)),
            Some(ResizeHandle::BottomLeft)
        );
        assert_eq!(
            hit_test_resize_handle(rect, at(100.0, 175.0)),
            Some(ResizeHandle::Left)
        );
    }

    /// Issue #86: positions away from handles return None.
    #[test]
    fn hit_test_resize_handle_miss_returns_none() {
        let rect = gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(100.0), gpui_kit::px(100.0)),
            gpui_kit::size(gpui_kit::px(200.0), gpui_kit::px(150.0)),
        );
        let center = gpui_kit::point(gpui_kit::px(200.0), gpui_kit::px(175.0));
        // Center is on the mid axes but far from edges — no handle.
        // (mid_x=200 is the Top/Bottom handle x, but y=175 is mid_y,
        // not near top=100 or bottom=250.)
        assert_eq!(hit_test_resize_handle(rect, center), None);
        let outside = gpui_kit::point(gpui_kit::px(500.0), gpui_kit::px(500.0));
        assert_eq!(hit_test_resize_handle(rect, outside), None);
    }

    /// Issue #83: hit-test returns the placement whose screen rect
    /// contains the position.
    #[test]
    fn hit_test_placements_finds_the_containing_placement() {
        let hits = vec![
            (
                "a".to_string(),
                gpui_kit::Bounds::new(
                    gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
                    gpui_kit::size(gpui_kit::px(100.0), gpui_kit::px(100.0)),
                ),
            ),
            (
                "b".to_string(),
                gpui_kit::Bounds::new(
                    gpui_kit::point(gpui_kit::px(200.0), gpui_kit::px(0.0)),
                    gpui_kit::size(gpui_kit::px(100.0), gpui_kit::px(100.0)),
                ),
            ),
        ];
        let inside_a = gpui_kit::point(gpui_kit::px(50.0), gpui_kit::px(50.0));
        let inside_b = gpui_kit::point(gpui_kit::px(250.0), gpui_kit::px(50.0));
        assert_eq!(hit_test_placements(&hits, inside_a), Some("a".to_string()));
        assert_eq!(hit_test_placements(&hits, inside_b), Some("b".to_string()));
    }

    /// Issue #83: hit-test returns `None` when the position misses
    /// every placement.
    #[test]
    fn hit_test_placements_miss_returns_none() {
        let hits = vec![(
            "a".to_string(),
            gpui_kit::Bounds::new(
                gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
                gpui_kit::size(gpui_kit::px(100.0), gpui_kit::px(100.0)),
            ),
        )];
        let outside = gpui_kit::point(gpui_kit::px(500.0), gpui_kit::px(500.0));
        assert_eq!(hit_test_placements(&hits, outside), None);
        assert_eq!(hit_test_placements(&[], outside), None);
    }

    /// Issue #83: when placements overlap, the later entry in the sink
    /// (topmost in paint order) wins.
    #[test]
    fn hit_test_placements_topmost_wins_on_overlap() {
        let rect = gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
            gpui_kit::size(gpui_kit::px(100.0), gpui_kit::px(100.0)),
        );
        let hits = vec![("bottom".to_string(), rect), ("top".to_string(), rect)];
        let inside = gpui_kit::point(gpui_kit::px(50.0), gpui_kit::px(50.0));
        assert_eq!(hit_test_placements(&hits, inside), Some("top".to_string()));
    }

    /// Issue #91: the drop-position conversion inverts the canvas affine
    /// mapping exactly at any scale — the reference's constants cancel.
    #[test]
    fn screen_to_board_via_reference_inverts_the_affine_mapping() {
        // Reference placement at board (100, 50) whose published screen
        // rect origin is (700, 300) — an arbitrary affine constant.
        // Scale 1: a drop 30px right and 20px down lands at board (130, 70).
        assert_eq!(
            screen_to_board_via_reference((730.0, 320.0), (100.0, 50.0), (700.0, 300.0), 1.0),
            (130.0, 70.0)
        );
        // Scale 2: the same screen delta is half the board delta.
        assert_eq!(
            screen_to_board_via_reference((730.0, 320.0), (100.0, 50.0), (700.0, 300.0), 2.0),
            (115.0, 60.0)
        );
        // Scale 0.5: double the board delta; negative deltas work too.
        assert_eq!(
            screen_to_board_via_reference((670.0, 280.0), (100.0, 50.0), (700.0, 300.0), 0.5),
            (40.0, 10.0)
        );
        // Dropping exactly on the reference origin returns its position.
        assert_eq!(
            screen_to_board_via_reference((700.0, 300.0), (100.0, 50.0), (700.0, 300.0), 1.5),
            (100.0, 50.0)
        );
    }

    /// Issue #91: an invalid scale never produces NaN coordinates — the
    /// reference board position passes through unchanged.
    #[test]
    fn screen_to_board_via_reference_guards_invalid_scale() {
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                screen_to_board_via_reference((730.0, 320.0), (100.0, 50.0), (700.0, 300.0), scale),
                (100.0, 50.0),
                "scale {scale}"
            );
        }
    }

    /// Issue #91: the drop reference is the first published hit whose
    /// placement still exists on the board.
    #[test]
    fn drop_reference_picks_the_first_resolvable_hit() {
        let board = crate::Board {
            schema_version: None,
            meta: crate::BoardMeta {
                id: "main".into(),
                title: None,
            },
            parent: crate::ParentRef {
                project: "app".into(),
            },
            layout: None,
            grid: None,
            frames: vec![
                crate::Placement {
                    id: "p1".into(),
                    frame: "f1.frame.json".into(),
                    position: crate::Position { x: 10, y: 20 },
                    viewport: None,
                    mode: None,
                    state: None,
                },
                crate::Placement {
                    id: "p2".into(),
                    frame: "f2.frame.json".into(),
                    position: crate::Position { x: 30, y: 40 },
                    viewport: None,
                    mode: None,
                    state: None,
                },
            ],
        };
        let rect = |x: f32, y: f32| {
            gpui_kit::Bounds::new(
                gpui_kit::point(gpui_kit::px(x), gpui_kit::px(y)),
                gpui_kit::size(gpui_kit::px(100.0), gpui_kit::px(100.0)),
            )
        };
        // "ghost" no longer exists on the board; "p2" is the first
        // resolvable hit and wins over the later "p1".
        let hits = vec![
            ("ghost".to_string(), rect(0.0, 0.0)),
            ("p2".to_string(), rect(500.0, 600.0)),
            ("p1".to_string(), rect(100.0, 200.0)),
        ];
        assert_eq!(
            drop_reference(&hits, &board),
            Some(((30.0, 40.0), (500.0, 600.0)))
        );
    }

    /// Issue #91: no resolvable hit (empty board or stale hits) yields no
    /// reference — callers fall back to the cascading offset.
    #[test]
    fn drop_reference_returns_none_without_resolvable_hits() {
        let board = crate::Board {
            schema_version: None,
            meta: crate::BoardMeta {
                id: "main".into(),
                title: None,
            },
            parent: crate::ParentRef {
                project: "app".into(),
            },
            layout: None,
            grid: None,
            frames: Vec::new(),
        };
        assert_eq!(drop_reference(&[], &board), None);
        let hits = vec![(
            "ghost".to_string(),
            gpui_kit::Bounds::new(
                gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
                gpui_kit::size(gpui_kit::px(10.0), gpui_kit::px(10.0)),
            ),
        )];
        assert_eq!(drop_reference(&hits, &board), None);
    }

    #[test]
    fn window_options_let_the_title_bar_own_dragging() {
        let options = window_options();
        // Required on macOS, otherwise the system also handles title bar
        // double clicks and delays title bar clicks (TitleBar docs).
        assert!(options.app_owns_titlebar_drag);
        let titlebar = options.titlebar.expect("titlebar options");
        // The custom TitleBar replaces the system titlebar.
        assert!(titlebar.appears_transparent);
    }

    #[test]
    fn picker_outcome_classification_covers_every_await_result() {
        type Awaited = Result<Result<Option<Vec<PathBuf>>, String>, ()>;

        let picked: Awaited = Ok(Ok(Some(vec![PathBuf::from("/tmp/project.json")])));
        assert_eq!(
            classify_picker_outcome(picked),
            PickerOutcome::Picked(vec![PathBuf::from("/tmp/project.json")])
        );

        let cancelled: Awaited = Ok(Ok(None));
        assert_eq!(classify_picker_outcome(cancelled), PickerOutcome::Cancelled);

        let platform_error: Awaited = Ok(Err("no portal available".to_string()));
        assert_eq!(
            classify_picker_outcome(platform_error),
            PickerOutcome::PlatformError("no portal available".to_string())
        );

        let channel_canceled: Awaited = Err(());
        assert_eq!(
            classify_picker_outcome(channel_canceled),
            PickerOutcome::ChannelCanceled
        );
    }

    #[test]
    fn auto_open_env_var_name_is_stable() {
        assert_eq!(AUTO_OPEN_ENV, "PROTO_CANVAS_PROJECT");
    }

    #[test]
    fn malformed_project_directory_produces_a_load_error_message() {
        let dir = temp_dir("malformed");
        // A directory with no project.json at all.
        match try_open_project(&dir) {
            OpenProjectResult::LoadFailed(message) => {
                assert!(
                    message.contains("project.json"),
                    "expected project.json in message, got: {message}"
                );
            }
            other => panic!("expected LoadFailed, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unparseable_project_json_produces_a_load_error_message() {
        let dir = temp_dir("parse-error");
        write(&dir, "project.json", "{ not json");
        match try_open_project(&dir) {
            OpenProjectResult::LoadFailed(message) => {
                assert!(
                    message.contains("project.json"),
                    "expected project.json in message, got: {message}"
                );
            }
            other => panic!("expected LoadFailed, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn error_severity_findings_block_opening() {
        let dir = temp_dir("dangling-ref");
        // A project whose board references a frame that does not exist:
        // the loader succeeds (the board file exists) but validation
        // reports a DanglingRef error for the missing frame ref.
        write(
            &dir,
            "project.json",
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["boards/main.json"]
            } }"#,
        );
        write(
            &dir,
            "boards/main.json",
            r#"{ "Board": {
                "schema_version": "1.0.0",
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": [ { "id": "p1", "frame": "frames/missing.frame.json", "position": { "x": 0, "y": 0 } } ]
            } }"#,
        );
        match try_open_project(&dir) {
            OpenProjectResult::ValidationBlocked(lines) => {
                assert!(
                    !lines.is_empty(),
                    "expected at least one error line, got: {lines:?}"
                );
                assert!(
                    lines.iter().all(|l| l.starts_with("error ")),
                    "expected all error prefixes, got: {lines:?}"
                );
                assert!(
                    lines.iter().any(|l| l.contains("[DanglingRef]")),
                    "expected a DanglingRef kind, got: {lines:?}"
                );
            }
            other => panic!("expected ValidationBlocked, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn valid_project_loads_and_opens() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        match try_open_project(&dir) {
            OpenProjectResult::Opened(loaded) => {
                assert!(loaded.workspace.project.is_some());
                assert_eq!(loaded.workspace.boards.len(), 2);
                assert_eq!(loaded.workspace.frames.len(), 2);
                assert_eq!(loaded.workspace.themes.len(), 1);
            }
            OpenProjectResult::LoadFailed(m) => panic!("unexpected load error: {m}"),
            OpenProjectResult::ValidationBlocked(lines) => {
                panic!("unexpected validation errors: {lines:?}")
            }
            OpenProjectResult::ThemeFailed(m) => panic!("unexpected theme error: {m}"),
        }
    }

    #[test]
    fn hello_tabs_proto_yields_hello_and_list_tabs() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let workspace = load_project(&dir).expect("load hello_tabs_proto");
        let tabs = BoardTabs::from_workspace(&workspace);
        assert_eq!(tabs.labels(), &["Hello".to_string(), "List".to_string()]);
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.active_label(), Some("Hello"));
        assert_eq!(tabs.active_path(), Some("hello.board.json"));
    }

    #[test]
    fn board_without_title_falls_back_to_its_id() {
        let dir = temp_dir("no-title");
        write(
            &dir,
            "project.json",
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["boards/main.json"]
            } }"#,
        );
        write(
            &dir,
            "boards/main.json",
            r#"{ "Board": {
                "schema_version": "1.0.0",
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": []
            } }"#,
        );
        let workspace = load_project(&dir).expect("load temp project");
        let tabs = BoardTabs::from_workspace(&workspace);
        assert_eq!(tabs.labels(), &["main".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_a_new_project_resets_active_to_the_first_board() {
        let hello = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let catalog =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/component_catalog_proto");
        let hello_ws = load_project(&hello).expect("load hello_tabs_proto");
        let catalog_ws = load_project(&catalog).expect("load component_catalog_proto");
        let mut tabs = BoardTabs::from_workspace(&hello_ws);
        assert!(tabs.select(1));
        assert_eq!(tabs.active(), 1);
        tabs.reset(&catalog_ws);
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.labels(), &["Component Catalog".to_string()]);
        assert_eq!(tabs.active_label(), Some("Component Catalog"));
    }

    #[test]
    fn selecting_a_tab_changes_the_active_index() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let workspace = load_project(&dir).expect("load hello_tabs_proto");
        let mut tabs = BoardTabs::from_workspace(&workspace);
        assert!(tabs.select(1));
        assert_eq!(tabs.active(), 1);
        assert_eq!(tabs.active_label(), Some("List"));
        assert_eq!(tabs.active_path(), Some("list.board.json"));
        assert!(tabs.select(0));
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.active_label(), Some("Hello"));
    }

    #[test]
    fn selecting_an_out_of_range_tab_is_ignored() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let workspace = load_project(&dir).expect("load hello_tabs_proto");
        let mut tabs = BoardTabs::from_workspace(&workspace);
        assert!(!tabs.select(2));
        assert!(!tabs.select(usize::MAX));
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.active_label(), Some("Hello"));

        let mut empty = BoardTabs::empty();
        assert!(!empty.select(0));
        assert_eq!(empty.active_label(), None);
        assert_eq!(empty.active_path(), None);
    }

    #[test]
    fn theme_set_failure_surfaces_as_validation_blocking() {
        let dir = temp_dir("bad-themes");
        // Two theme documents sharing the same (name, mode) pair:
        // ThemeSet::new rejects them, and validate_workspace surfaces
        // the failure as an Error-severity finding, so opening is
        // blocked at the validation step (the ThemeFailed variant is
        // defense-in-depth and unreachable while validate_workspace
        // checks themes first).
        write(
            &dir,
            "project.json",
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["boards/main.json"],
                "themes": ["a.theme.json", "b.theme.json"]
            } }"#,
        );
        write(
            &dir,
            "boards/main.json",
            r#"{ "Board": {
                "schema_version": "1.0.0",
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": []
            } }"#,
        );
        let theme =
            r#"{ "Theme": { "schema_version": "1.0.0", "name": "brand", "mode": "light" } }"#;
        write(&dir, "a.theme.json", theme);
        write(&dir, "b.theme.json", theme);
        match try_open_project(&dir) {
            OpenProjectResult::ValidationBlocked(lines) => {
                assert!(
                    lines
                        .iter()
                        .any(|l| l.contains("DuplicateId") || l.contains("duplicate theme")),
                    "expected a duplicate-theme error, got: {lines:?}"
                );
            }
            other => panic!("expected ValidationBlocked, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- issue #42: frame player view-state reset (pure state level) ---

    /// Build a ProjectState over the hello example project with three
    /// registered inner scrollers: two of `hello-mobile`, one of
    /// `hello-watch` (all on `hello.board.json`).
    fn project_state_with_inner_scrollers() -> ProjectState {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let workspace = load_project(&dir).expect("load hello_tabs_proto");
        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
        let state = ProjectState::new(
            LoadedProject {
                workspace,
                themes,
                source_dir: Some(dir),
            },
            1,
        );
        {
            let mut entries = state.frame_scroll_handles.borrow_mut();
            for (placement, node) in [
                ("hello-mobile", "root/a"),
                ("hello-mobile", "root/b"),
                ("hello-watch", "root/a"),
            ] {
                let element_id = frame_plan::namespaced_element_id(
                    &frame_plan::placement_id_prefix(1, "hello.board.json", placement),
                    node,
                );
                entries.insert(
                    frame_plan::scroll_registry_key(&element_id),
                    frame_plan::FrameScrollEntry {
                        handle: ScrollHandle::new(),
                        mode: frame_plan::OverflowMode::ScrollY,
                        board_path: "hello.board.json".to_string(),
                        placement_id: placement.to_string(),
                        owner: std::rc::Rc::new(std::cell::RefCell::new(OwnerHitState::default())),
                        custom_metrics: None,
                    },
                );
            }
        }
        state
    }

    #[test]
    fn reset_frame_view_restores_only_that_placements_view_state() {
        let mut state = project_state_with_inner_scrollers();
        // Scroll every inner scroller and activate play on both placements.
        for entry in state.frame_scroll_handles.borrow().values() {
            entry
                .handle
                .set_offset(gpui_kit::point(gpui_kit::px(-10.0), gpui_kit::px(-20.0)));
        }
        for placement in ["hello-mobile", "hello-watch"] {
            state
                .frame_view
                .borrow_mut()
                .set_play_active(&player::placement_key("hello.board.json", placement), true);
        }

        // Reset hello-mobile only.
        assert!(state.reset_frame_view("hello.board.json", "hello-mobile"));
        for (key, entry) in state.frame_scroll_handles.borrow().iter() {
            if entry.placement_id == "hello-mobile" {
                assert_eq!(
                    entry.handle.offset(),
                    gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
                    "{key} reset to zero"
                );
            } else {
                assert_eq!(
                    entry.handle.offset(),
                    gpui_kit::point(gpui_kit::px(-10.0), gpui_kit::px(-20.0)),
                    "{key} untouched"
                );
            }
        }
        assert!(
            !state
                .frame_view
                .borrow()
                .is_play_active(&player::placement_key("hello.board.json", "hello-mobile")),
            "play flag reset to inactive"
        );
        assert!(
            state
                .frame_view
                .borrow()
                .is_play_active(&player::placement_key("hello.board.json", "hello-watch")),
            "the other placement's play flag is untouched"
        );

        // Resetting again is a no-op (nothing changed).
        assert!(!state.reset_frame_view("hello.board.json", "hello-mobile"));
    }

    #[test]
    fn reset_frame_view_ignores_other_boards_and_unknown_placements() {
        let mut state = project_state_with_inner_scrollers();
        for entry in state.frame_scroll_handles.borrow().values() {
            entry
                .handle
                .set_offset(gpui_kit::point(gpui_kit::px(-10.0), gpui_kit::px(-20.0)));
        }
        // A different board path with the same placement id: untouched.
        assert!(!state.reset_frame_view("list.board.json", "hello-mobile"));
        // An unknown placement: untouched, no panic.
        assert!(!state.reset_frame_view("hello.board.json", "nope"));
        for entry in state.frame_scroll_handles.borrow().values() {
            assert_eq!(
                entry.handle.offset(),
                gpui_kit::point(gpui_kit::px(-10.0), gpui_kit::px(-20.0)),
                "untouched"
            );
        }
    }

    /// Production UI integration tests for wave 6. These run only when the
    /// `driver` cargo feature is enabled (which pulls in gpui-kit's
    /// `test-support` module via `gpui-kit/driver`). They mount the real
    /// `CanvasView` through `gpui_kit::open_window`, load a project through
    /// the production open-result path, focus the production canvas, and
    /// dispatch real key events.
    ///
    /// Run with: `cargo test --features driver`
    ///
    /// Canvas-engine migration (phases 2-3, final): the custom paint
    /// engine is the only renderer, so these tests previously asserted
    /// native-emitter behavior. Inner scroller geometry is read via
    /// [`scroller_viewport_bounds`] (the entry's `CustomScrollMetrics`
    /// viewport; the retained handle's own bounds stay stale because no
    /// native div prepaint runs anymore), and offsets via the shared
    /// retained handles. Assertions deleted because they have no
    /// custom-engine equivalent:
    /// - `pan_invalidates_cached_canvas_panel_production`: the native
    ///   emitter Label element lookup (by emitter element id) and its
    ///   position-delta assertion were deleted — the custom engine paints
    ///   glyphs directly and creates no Label elements, and its canvas
    ///   element is not registered in gpui-kit's element-observation map.
    ///   The test keeps its engine-agnostic coverage: the pan gesture must
    ///   update the board's model offset immediately by the drag delta,
    ///   and the notification-scheduled draw must not reset it.
    #[cfg(all(test, feature = "driver"))]
    mod production_tests {
        use super::*;
        use crate::canvas::tree_model::SelectionId;
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{
            Bounds, InputEvent as _, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
            WindowBounds, WindowOptions, point, px, size,
        };
        use std::path::{Path, PathBuf};

        /// Helper: open a headless window with the real CanvasView, load
        /// the project directory through the production open-result path,
        /// and return the window handle and view entity.
        /// Force the legacy top-left home init (scale untouched) for the
        /// open project's view — for fixture tests that assert screen
        /// coordinates derived from scale 1.0 and are not about the
        /// initial fit. Sets the test-only flag before the first frame
        /// renders, so the prepaint home-view init takes its legacy
        /// branch for every board.
        fn pin_legacy_home_init(view: &gpui_kit::Entity<CanvasView>, cx: &mut gpui_kit::App) {
            view.update(cx, |v, _vcx| {
                v.test_legacy_home_init = true;
            });
        }

        async fn open_project_dir(
            cx: &mut TestAppContext,
            dir: PathBuf,
        ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<CanvasView>) {
            open_project_dir_impl(cx, dir, false).await
        }

        /// Open a fixture project and pin the legacy 100% initial scale
        /// (see pin_legacy_scale) — for routing/culling fixture tests that
        /// assert screen coordinates derived from scale 1.0. The pin runs
        /// inside the window builder, before the first frame: a frame
        /// renders during open_window, and the home-view init must already
        /// see the pinned scale entries.
        async fn open_project_dir_legacy_scale(
            cx: &mut TestAppContext,
            dir: PathBuf,
        ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<CanvasView>) {
            open_project_dir_impl(cx, dir, true).await
        }

        async fn open_project_dir_impl(
            cx: &mut TestAppContext,
            dir: PathBuf,
            legacy_scale: bool,
        ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<CanvasView>) {
            cx.update(gpui_kit::init);
            let (handle, view) = cx
                .update(move |cx| {
                    gpui_kit::open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                Default::default(),
                                size(px(1400.0), px(900.0)),
                            ))),
                            ..Default::default()
                        },
                        cx,
                        move |window, cx| {
                            let view = cx.new(|cx| CanvasView::new(window, cx));
                            // Load the project synchronously through the production path.
                            let result = try_open_project(&dir);
                            view.update(cx, |v, cx| {
                                v.apply_open_result(&dir, window, cx, result);
                            });
                            if legacy_scale {
                                pin_legacy_home_init(&view, cx);
                            }
                            view
                        },
                    )
                })
                .await
                .expect("open test window");
            (handle.into(), view)
        }

        /// Helper: open a headless window with the real CanvasView, load
        /// hello_tabs_proto through the production open-result path, and
        /// return the window handle and view entity.
        async fn open_hello_project(
            cx: &mut TestAppContext,
        ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<CanvasView>) {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("examples/hello_tabs_proto")
                .to_path_buf();
            // Legacy init: hello fixture tests assert screen coordinates
            // derived from scale 1.0 and are not about the initial fit.
            open_project_dir_legacy_scale(cx, dir).await
        }

        /// Wave C': the Boards panel model tracks the active project and
        /// board — labels in workspace order, first board active on open
        /// (D7), selection routed through select_board (D8), and None on
        /// the home screen.
        #[gpui_kit::test]
        async fn boards_model_tracks_active_project_and_board(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                let (labels, active) = view.read(cx).boards_model().expect("active project");
                assert_eq!(active, 0, "first board active on open (D7)");
                assert_eq!(labels.len(), 2, "hello project has two boards");
                view.update(cx, |v, cx| v.select_board(1, cx));
                assert_eq!(
                    view.read(cx).boards_model().expect("model").1,
                    1,
                    "select_board moves the active index (D8)"
                );
                view.update(cx, |v, cx| v.select_home(cx));
                assert_eq!(
                    view.read(cx).boards_model(),
                    None,
                    "home screen has no boards model"
                );
            })
            .unwrap();
        }

        /// Wave D' helper: a minimal valid project whose only board has no
        /// placements (the EmptyBoard tree panel state).
        fn write_empty_board_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "empty-board-project",
      "name": "Empty Board",
      "author": "test",
      "created": "2026-12-19",
      "updated": "2026-12-19"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["empty.board.json"],
    "frames": [],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{ "Theme": { "name": "brand", "mode": "light",
  "groups": { "color": { "$type": "color", "tokens": {
    "surface": { "$value": "#ffffff" },
    "canvas": { "$value": "#f0f0f2" },
    "on-surface": { "$value": "#1a1a1a" }
  } } } } }"##,
            );
            write(
                dir,
                "empty.board.json",
                r##"{
  "Board": {
    "meta": { "id": "empty", "title": "Empty" },
    "parent": { "project": "empty-board-project" },
    "layout": "absolute",
    "frames": []
  }
}"##,
            );
        }

        /// Wave D': the Tree panel state tracks the active project and
        /// board — Ready with a synced tree on open, NoProject with a
        /// cleared tree on the home screen, EmptyBoard for a board
        /// without placements.
        #[gpui_kit::test]
        async fn tree_panel_state_tracks_active_state(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                assert_eq!(
                    view.read(cx).tree_panel_state(),
                    panels::TreePanelState::Ready
                );
                {
                    let v = view.read(cx);
                    let state = v.tree_state.read(cx);
                    assert!(state.entry(0).is_some(), "tree has rows on open");
                    assert_eq!(
                        state
                            .entry(0)
                            .map(|entry| entry.item().label.to_string())
                            .as_deref(),
                        Some("hello-mobile"),
                        "first row is the first placement"
                    );
                }
                view.update(cx, |v, cx| v.select_home(cx));
                assert_eq!(
                    view.read(cx).tree_panel_state(),
                    panels::TreePanelState::NoProject
                );
                assert!(
                    view.read(cx).tree_state.read(cx).entry(0).is_none(),
                    "tree is cleared on the home screen"
                );
            })
            .unwrap();

            let dir = temp_dir("empty-board");
            write_empty_board_project(&dir);
            let (window_handle, view) = open_project_dir(cx, dir).await;
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                assert_eq!(
                    view.read(cx).tree_panel_state(),
                    panels::TreePanelState::EmptyBoard
                );
            })
            .unwrap();
        }

        /// Wave D': selecting a tree row stores the domain SelectionId in
        /// the active board's project state (via the observe subscription,
        /// which runs at the effect flush), expanding collapsed ancestors
        /// on demand; switching boards preserves each board's selection and
        /// expansion, and switching back restores both in the rebuilt tree.
        #[gpui_kit::test]
        async fn tree_selection_and_expansion_are_per_board(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            let hello_text = SelectionId::Node {
                placement: "hello-mobile".into(),
                node: "hello-text".into(),
            };
            let hello_text_id = hello_text.item_id();
            // Select the deep hello-text row: set_selected_item expands its
            // collapsed ancestors, exactly like the restore path.
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                let tree = view.read(cx).tree_state.clone();
                tree.update(cx, |state, cx| {
                    let probe = TreeItem::new(hello_text_id.clone(), "");
                    state.set_selected_item(Some(&probe), cx);
                });
            })
            .unwrap();
            // Effect flush ran at the end of the update: the observe and
            // event subscriptions mirrored selection and expansion into
            // the project state.
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                let v = view.read(cx);
                let project = v.active_project_state().expect("active project");
                let board_path = project
                    .tabs
                    .active_path()
                    .expect("active board")
                    .to_string();
                let tree = project.tree.get(&board_path).expect("board tree state");
                assert_eq!(tree.selection, Some(hello_text.clone()));
                for id in [
                    SelectionId::Placement("hello-mobile".into()).item_id(),
                    SelectionId::Node {
                        placement: "hello-mobile".into(),
                        node: "content".into(),
                    }
                    .item_id(),
                ] {
                    assert!(tree.expanded.contains(&id), "expanded contains {id}");
                }
            })
            .unwrap();
            // Switch to the List board: its tree syncs with no selection;
            // the Hello board's stored state is untouched.
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                view.update(cx, |v, cx| v.select_board(1, cx));
            })
            .unwrap();
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                let v = view.read(cx);
                let project = v.active_project_state().expect("active project");
                assert_eq!(project.tabs.active(), 1);
                assert_eq!(
                    project
                        .tree
                        .get("hello.board.json")
                        .and_then(|t| t.selection.clone()),
                    Some(hello_text.clone()),
                    "first board's selection is preserved"
                );
                assert_eq!(
                    project
                        .tree
                        .get("list.board.json")
                        .and_then(|t| t.selection.clone()),
                    None,
                    "second board has no selection"
                );
                let state = v.tree_state.read(cx);
                assert_eq!(
                    state
                        .entry(0)
                        .map(|entry| entry.item().label.to_string())
                        .as_deref(),
                    Some("list-mobile"),
                    "the visible tree now shows the List board"
                );
            })
            .unwrap();
            // Switch back: the stored selection and expansion are restored
            // in the rebuilt tree.
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                view.update(cx, |v, cx| v.select_board(0, cx));
            })
            .unwrap();
            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                let v = view.read(cx);
                let state = v.tree_state.read(cx);
                assert_eq!(
                    state
                        .selected_item()
                        .map(|item| item.id.to_string())
                        .as_deref(),
                    Some(hello_text_id.as_str()),
                    "selection is restored on switch back"
                );
                assert!(
                    state
                        .index_of(&gpui_kit::SharedString::from(hello_text_id.as_str()))
                        .is_some(),
                    "the restored row is visible (ancestors rebuilt expanded)"
                );
            })
            .unwrap();
        }

        /// Issue #83 end-to-end: a simulated mouse click on a placement
        /// (down + up at the same point synthesizes the ClickEvent the
        /// canvas region listens to) selects that placement, and a
        /// click on board background clears the selection.
        #[gpui_kit::test]
        async fn canvas_click_selects_placement_and_miss_clears_production(
            cx: &mut TestAppContext,
        ) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
                window.render_frame(cx);

                // The placement screen rects the engine published at
                // prepaint drive both the click point and the
                // expectation.
                let hits = view
                    .read(cx)
                    .active_project_state()
                    .expect("active project")
                    .selection_hits
                    .borrow()
                    .clone();
                assert!(hits.len() >= 2, "hello board has two placements");
                let (placement_id, rect) = hits.first().expect("at least one placement hit");
                let center = point(
                    px(rect.origin.x.as_f32() + rect.size.width.as_f32() / 2.0),
                    px(rect.origin.y.as_f32() + rect.size.height.as_f32() / 2.0),
                );

                let selected = |cx: &gpui_kit::App| {
                    let v = view.read(cx);
                    let project = v.active_project_state().expect("active project");
                    let board_path = project
                        .tabs
                        .active_path()
                        .expect("active board")
                        .to_string();
                    project
                        .tree
                        .get(&board_path)
                        .and_then(|t| t.selection.clone())
                };
                assert_eq!(selected(cx), None, "no selection initially");

                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    center,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    center,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                assert_eq!(
                    selected(cx),
                    Some(SelectionId::Placement(placement_id.clone())),
                    "clicking a placement selects it"
                );

                // A click on board background clears the selection.
                let away = board_background_point(&view, cx, "hello.board.json");
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    away,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    away,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                assert_eq!(
                    selected(cx),
                    None,
                    "clicking board background clears the selection"
                );
            })
            .unwrap();
        }

        /// Regression test for the reported "highlights never appear":
        /// a sidebar (tree panel) selection must notify the view so the
        /// dock-cached CanvasPanel re-renders and the paint pass actually
        /// draws the highlight border. Observes the real paint through
        /// the driver-gated probe hook (Probe::highlight_draws).
        #[gpui_kit::test]
        async fn sidebar_selection_repaints_canvas_highlight_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            let probe = std::rc::Rc::new(super::super::custom_canvas::Probe::default());

            cx.update_window(window_handle, |_, window, cx| {
                view.update(cx, |v, _| v.test_probe = Some(probe.clone()));
                window.render_frame(cx);
                // Sidebar path: select the placement row through the
                // tree panel state, exactly like a user click on the
                // Tree panel row does.
                let tree = view.read(cx).tree_state.clone();
                let item_id = SelectionId::Placement("hello-mobile".into()).item_id();
                tree.update(cx, |state, cx| {
                    let row = TreeItem::new(item_id, "");
                    state.set_selected_item(Some(&row), cx);
                });
            })
            .unwrap();
            // The tree notify flushes at the end of the update; the view
            // observer mirrors the selection into the domain state and
            // (with the fix) notifies the view, so the next frames
            // repaint the canvas with the highlight attached.
            cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
            })
            .unwrap();

            assert!(
                probe.highlight_draws.get() > 0,
                "sidebar selection must repaint the canvas and draw the highlight border"
            );
            let rect = probe
                .last_highlight_rect
                .get()
                .expect("highlight rect recorded");
            assert!(
                (rect.size.width.as_f32() - 390.0).abs() < 1.0
                    && (rect.size.height.as_f32() - 844.0).abs() < 1.0,
                "placement highlight must be the placement box (390x844): {rect:?}"
            );
        }

        /// End-to-end node highlight: a sidebar NODE selection must draw
        /// the highlight around the node's own rect inside the placement,
        /// not the placement box. Regression cover for the frame lookup
        /// keyed by file path (the meta-id lookup never matched, so the
        /// node target never resolved and no node highlight ever drew).
        #[gpui_kit::test]
        async fn sidebar_node_selection_highlights_the_node_rect_production(
            cx: &mut TestAppContext,
        ) {
            let (window_handle, view) = open_hello_project(cx).await;
            let probe = std::rc::Rc::new(super::super::custom_canvas::Probe::default());

            cx.update_window(window_handle, |_, window, cx| {
                view.update(cx, |v, _| v.test_probe = Some(probe.clone()));
                window.render_frame(cx);
                let tree = view.read(cx).tree_state.clone();
                let item_id = SelectionId::Node {
                    placement: "hello-mobile".into(),
                    node: "tab-hello-dot".into(),
                }
                .item_id();
                tree.update(cx, |state, cx| {
                    let row = TreeItem::new(item_id, "");
                    state.set_selected_item(Some(&row), cx);
                });
            })
            .unwrap();
            cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
            })
            .unwrap();

            assert!(
                probe.highlight_draws.get() > 0,
                "node selection must draw a highlight"
            );
            let rect = probe
                .last_highlight_rect
                .get()
                .expect("highlight rect recorded");
            // The dot node is strictly smaller than the placement box
            // (390x844 at scale 1): the highlight is on the node itself.
            assert!(
                rect.size.width.as_f32() < 390.0 && rect.size.height.as_f32() < 844.0,
                "node highlight must be the node rect, not the placement box: {rect:?}"
            );
        }

        /// Issue #33: a sidebar NODE selection paints the full selection
        /// overlay — the geometry label, the child bounds outlines and
        /// the dashed parent guides — not just the highlight border.
        /// Selects `tab-hello`, which has two children (dot + label)
        /// and a parent (`tabbar`) inset by the tabbar padding, so both
        /// child outlines and both parent guides have positive spans.
        #[gpui_kit::test]
        async fn sidebar_node_selection_paints_geometry_overlay_production(
            cx: &mut TestAppContext,
        ) {
            let (window_handle, view) = open_hello_project(cx).await;
            let probe = std::rc::Rc::new(super::super::custom_canvas::Probe::default());

            cx.update_window(window_handle, |_, window, cx| {
                view.update(cx, |v, _| v.test_probe = Some(probe.clone()));
                window.render_frame(cx);
                let tree = view.read(cx).tree_state.clone();
                let item_id = SelectionId::Node {
                    placement: "hello-mobile".into(),
                    node: "tab-hello".into(),
                }
                .item_id();
                tree.update(cx, |state, cx| {
                    let row = TreeItem::new(item_id, "");
                    state.set_selected_item(Some(&row), cx);
                });
            })
            .unwrap();
            cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
            })
            .unwrap();

            assert!(
                probe.highlight_draws.get() > 0,
                "node selection must draw the highlight border"
            );
            assert!(
                probe.geometry_label_draws.get() > 0,
                "node selection must paint the geometry label"
            );
            let label = probe
                .last_geometry_label
                .borrow()
                .clone()
                .expect("geometry label text recorded");
            assert!(
                label.contains('·') && label.contains('×'),
                "label must show x, y · w × h: {label}"
            );
            assert!(
                probe.child_outline_draws.get() >= 2,
                "tab-hello has two children (dot + label), each outlined: {}",
                probe.child_outline_draws.get()
            );
            assert!(
                probe.parent_guide_draws.get() > 0,
                "node selection must paint the dashed parent guides"
            );
        }

        /// Issue #33: a PLACEMENT selection keeps the border + resize
        /// handles and additionally paints the geometry label; child
        /// outlines and parent guides stay node-selection-only (they
        /// would duplicate the frame border).
        #[gpui_kit::test]
        async fn placement_selection_paints_border_handles_and_label_production(
            cx: &mut TestAppContext,
        ) {
            let (window_handle, view) = open_hello_project(cx).await;
            let probe = std::rc::Rc::new(super::super::custom_canvas::Probe::default());

            cx.update_window(window_handle, |_, window, cx| {
                view.update(cx, |v, _| v.test_probe = Some(probe.clone()));
                window.render_frame(cx);
                let tree = view.read(cx).tree_state.clone();
                let item_id = SelectionId::Placement("hello-mobile".into()).item_id();
                tree.update(cx, |state, cx| {
                    let row = TreeItem::new(item_id, "");
                    state.set_selected_item(Some(&row), cx);
                });
            })
            .unwrap();
            cx.update_window(window_handle, |_, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
            })
            .unwrap();

            assert!(
                probe.highlight_draws.get() > 0,
                "placement selection must draw the highlight border"
            );
            assert!(
                probe.resize_handle_draws.get() >= 8,
                "placement selection must paint the 8 resize handles per frame: {}",
                probe.resize_handle_draws.get()
            );
            assert!(
                probe.geometry_label_draws.get() > 0,
                "placement selection must paint the geometry label"
            );
            assert_eq!(
                probe.child_outline_draws.get(),
                0,
                "placement selections paint no child outlines"
            );
            assert_eq!(
                probe.parent_guide_draws.get(),
                0,
                "placement selections paint no parent guides"
            );
        }

        /// Regression test: the resize preview must start from the
        /// placement's EFFECTIVE viewport (the override when present),
        /// not the frame viewport — otherwise the first preview frame
        /// jumps to the wrong size. hello-watch overrides the frame
        /// viewport (396x484 against the frame's 390x844).
        #[gpui_kit::test]
        async fn resize_preview_starts_from_effective_viewport_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
                // Select hello-watch in the domain state (the resize
                // hit-test reads the domain selection).
                view.update(cx, |v, vcx| {
                    if let Some(state) = v.active_project_state_mut() {
                        state
                            .tree
                            .entry("hello.board.json".to_string())
                            .or_default()
                            .selection = Some(SelectionId::Placement("hello-watch".into()));
                    }
                    vcx.notify();
                });
                window.render_frame(cx);

                let hits = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                let (_, rect) = hits
                    .iter()
                    .find(|(id, _)| id == "hello-watch")
                    .expect("hello-watch hit");
                // Effective viewport override at the default scale 1.
                assert!(
                    (rect.size.width.as_f32() - 396.0).abs() < 1.0,
                    "override width: {rect:?}"
                );
                assert!(
                    (rect.size.height.as_f32() - 484.0).abs() < 1.0,
                    "override height: {rect:?}"
                );

                // Grab the bottom-right resize handle and drag +60/+40.
                let handle_pt = point(
                    px(rect.origin.x.as_f32() + rect.size.width.as_f32() - 2.0),
                    px(rect.origin.y.as_f32() + rect.size.height.as_f32() - 2.0),
                );
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    handle_pt,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                let target = point(
                    px(handle_pt.x.as_f32() + 60.0),
                    px(handle_pt.y.as_f32() + 40.0),
                );
                dispatch_mouse_move(
                    window,
                    target,
                    Some(gpui_kit::MouseButton::Left),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                let hits2 = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                let (_, rect2) = hits2
                    .iter()
                    .find(|(id, _)| id == "hello-watch")
                    .expect("hello-watch hit");
                // The preview must grow FROM the effective viewport
                // (396+60 x 484+40), not jump to the frame viewport
                // (390x844) first.
                assert!(
                    (rect2.size.width.as_f32() - 456.0).abs() < 1.0,
                    "preview width must start from the override: {rect2:?}"
                );
                assert!(
                    (rect2.size.height.as_f32() - 524.0).abs() < 1.0,
                    "preview height must start from the override: {rect2:?}"
                );

                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    target,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
            })
            .unwrap();
        }

        /// Infinite canvas: the board pans ~50k px beyond home in every
        /// direction without the prepaint clamp pulling the offset back
        /// (the old one-viewport margin clamped at ~1k px).
        #[gpui_kit::test]
        async fn board_pans_far_beyond_the_old_margin_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            cx.update_window(window_handle, |_, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
                let handle = view
                    .read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("handle");
                let home = handle.offset();
                let max = handle.max_offset();
                assert!(
                    max.x.as_f32() > 100_000.0 && max.y.as_f32() > 100_000.0,
                    "pan range must be effectively infinite: {max:?}"
                );
                // Pan 50k px right/down from home.
                let far = point(
                    px(home.x.as_f32() - 50_000.0),
                    px(home.y.as_f32() - 50_000.0),
                );
                view.update(cx, |v, cx| {
                    v.scroll_handle_for("hello.board.json").set_offset(far);
                    cx.notify();
                });
                window.render_frame(cx);
                window.render_frame(cx);
                let after = view
                    .read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("handle")
                    .offset();
                assert_eq!(
                    after, far,
                    "the prepaint clamp must not pull the far offset back"
                );
                // And 50k px left/up from home (toward offset 0).
                let far_up = point(
                    px(home.x.as_f32() + 50_000.0),
                    px(home.y.as_f32() + 50_000.0),
                );
                view.update(cx, |v, cx| {
                    v.scroll_handle_for("hello.board.json").set_offset(far_up);
                    cx.notify();
                });
                window.render_frame(cx);
                window.render_frame(cx);
                let after_up = view
                    .read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("handle")
                    .offset();
                assert_eq!(
                    after_up, far_up,
                    "the up/left pan must also survive the clamp"
                );
            })
            .unwrap();
        }

        /// Regression test for the reported drag defect: dragging a
        /// placement must move the placement with the pointer while the
        /// board (scroll offset and pan range) stays put. The old
        /// bbox-tracking origin pinned the dragged frame on screen and
        /// slid the board instead.
        #[gpui_kit::test]
        async fn drag_move_moves_frame_without_moving_board_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            cx.update_window(window_handle, |_, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
                window.render_frame(cx);

                let hits = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                // hello-mobile is the extremal top-left placement — the
                // case that triggered the old origin-tracking defect.
                let (_, rect) = hits
                    .iter()
                    .find(|(id, _)| id == "hello-mobile")
                    .expect("hello-mobile hit");
                let start = point(
                    px(rect.origin.x.as_f32() + rect.size.width.as_f32() / 2.0),
                    px(rect.origin.y.as_f32() + rect.size.height.as_f32() / 2.0),
                );
                let handle = view
                    .read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("handle");
                let board_before = handle.offset();
                let max_before = handle.max_offset();

                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                let target = point(px(start.x.as_f32() + 120.0), px(start.y.as_f32() + 80.0));
                dispatch_mouse_move(
                    window,
                    target,
                    Some(gpui_kit::MouseButton::Left),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                let handle = view
                    .read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("handle");
                assert_eq!(
                    handle.offset(),
                    board_before,
                    "board must not pan during a placement drag"
                );
                assert_eq!(
                    handle.max_offset(),
                    max_before,
                    "pan range must not change during the drag"
                );

                let hits2 = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                let (_, rect2) = hits2
                    .iter()
                    .find(|(id, _)| id == "hello-mobile")
                    .expect("hello-mobile hit");
                assert!(
                    (rect2.origin.x.as_f32() - rect.origin.x.as_f32() - 120.0).abs() < 1.0,
                    "dragged frame must follow the pointer on x: {rect2:?} vs {rect:?}"
                );
                assert!(
                    (rect2.origin.y.as_f32() - rect.origin.y.as_f32() - 80.0).abs() < 1.0,
                    "dragged frame must follow the pointer on y: {rect2:?} vs {rect:?}"
                );

                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    target,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
            })
            .unwrap();
        }

        /// The floating reset-view button handler returns the view to
        /// home: 100% zoom and the offset that puts the placements bbox
        /// top-left at the viewport top-left.
        #[gpui_kit::test]
        async fn reset_view_returns_to_home_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            cx.update_window(window_handle, |_, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
                // Pan and zoom far away from home.
                view.update(cx, |v, vcx| {
                    if let Some(state) = v.active_project_state_mut() {
                        state
                            .viewports
                            .get_or_create("hello.board.json")
                            .set_scale(2.0);
                    }
                    v.scroll_handle_for("hello.board.json")
                        .set_offset(point(px(-123_000.0), px(-45_000.0)));
                    vcx.notify();
                });
                window.render_frame(cx);

                // Invoke the same handler the floating button calls.
                view.update(cx, |v, vcx| v.reset_view(vcx));
                window.render_frame(cx);

                let scale = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();

                let (offset, vw, vh) = view.update(cx, |v, _cx| {
                    let handle = v.scroll_handle_read("hello.board.json").expect("handle");
                    let bounds = handle.bounds();
                    (
                        handle.offset(),
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                    )
                });
                let (expected, rects) = view
                    .read(cx)
                    .active_project_state()
                    .map(|state| {
                        let board = state
                            .loaded
                            .workspace
                            .boards
                            .iter()
                            .find(|(p, _)| p == "hello.board.json")
                            .map(|(_, b)| b)
                            .expect("hello board");
                        let rects = board_canvas::placement_rects(&state.loaded.workspace, board);
                        (board_canvas::home_view(&rects, vw, vh), rects)
                    })
                    .expect("active project");
                // Reset restores the home view scale (the padded fit,
                // capped at 100%) — not necessarily 100%.
                assert!(
                    (scale - expected.0).abs() < 0.001,
                    "reset restores the home scale: {scale} expected {}",
                    expected.0
                );
                assert!(
                    (offset.x.as_f32() - expected.1).abs() < 1.0,
                    "reset restores the home x: {offset:?} expected {expected:?}"
                );
                assert!(
                    (offset.y.as_f32() - expected.2).abs() < 1.0,
                    "reset restores the home y: {offset:?} expected {expected:?}"
                );
                // Hello (846x844) with the padded fit leaves vertical
                // space in the viewport: the home view centers it.
                let vb = board_canvas::virtual_content_bounds(&rects, vw, vh, expected.0);
                let sy = |y: f32| (y - vb.origin_y) * expected.0 + offset.y.as_f32();
                let (min_y, max_y) = (0.0f32, 844.0f32);
                let center = (sy(min_y) + sy(max_y)) / 2.0;
                assert!(
                    (center - vh / 2.0).abs() < 1.0,
                    "home view centers the bbox vertically: {center} vs {}",
                    vh / 2.0
                );
            })
            .unwrap();
        }

        /// Fixture with one board whose single placement (400x20000) is
        /// too large to fit the test viewport even at MIN_SCALE — the
        /// home-view fallback case.
        fn write_huge_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "huge-project",
      "name": "Huge",
      "author": "test",
      "created": "2026-12-19",
      "updated": "2026-12-19"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["huge.board.json"],
    "frames": ["huge.frame.json"],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{ "Theme": { "name": "brand", "mode": "light",
  "groups": { "color": { "$type": "color", "tokens": {
    "surface": { "$value": "#ffffff" },
    "canvas": { "$value": "#f0f0f2" },
    "on-surface": { "$value": "#1a1a1a" }
  } } } } }"##,
            );
            write(
                dir,
                "huge.board.json",
                r##"{
  "Board": {
    "meta": { "id": "huge", "title": "Huge" },
    "parent": { "project": "huge-project" },
    "layout": "absolute",
    "frames": [
      { "id": "main", "frame": "huge.frame.json", "position": { "x": 0, "y": 0 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "huge.frame.json",
                r##"{
  "Frame": {
    "id": "huge",
    "title": "Huge",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 400, "height": 20000 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "style": { "background": "$color.surface" },
      "children": [
        { "id": "block", "type": "container",
          "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 100 } } } }
      ]
    }
  }
}"##,
            );
        }

        /// Home view on first display, fit case: a board whose content
        /// overflows the viewport at 100% (router fixture, 600x2000)
        /// opens fitted — the scale is the fit (capped at 100%) and every
        /// placement is visible. The router bbox is height-limited, so the
        /// vertical centering degenerates to top-aligned; the horizontal
        /// stays left-aligned. The reset button returns to the same home
        /// view after the user zooms and pans away.
        #[gpui_kit::test]
        async fn initial_home_view_fits_and_reset_returns_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("home-view-fit");
            write_router_project(&dir);
            // Unpinned open: the home-view init applies (no legacy scale
            // pin), so this test exercises the feature end to end.
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "router.board.json");
                // Land the healing frame scheduled by the init.
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "router.board.json");
                let vw = bounds.size.width.as_f32();
                let vh = bounds.size.height.as_f32();
                let (scale, offset, rects) = view
                    .read(cx)
                    .active_project_state()
                    .map(|st| {
                        let board = st
                            .loaded
                            .workspace
                            .boards
                            .iter()
                            .find(|(p, _)| p == "router.board.json")
                            .map(|(_, b)| b)
                            .expect("router board");
                        let rects = board_canvas::placement_rects(&st.loaded.workspace, board);
                        let h = st.scroll_handles.get("router.board.json").unwrap();
                        (
                            st.viewports.get_or_default("router.board.json").scale(),
                            h.offset(),
                            rects,
                        )
                    })
                    .expect("active project");

                // Router board: one 600x2000 placement at (0, 0). The
                // fit discounts the padding on every side (padding via
                // zoom), so margins appear on all sides.
                let pad = board_canvas::HOME_PADDING;
                let expected_fit = ((vw - 2.0 * pad) / 600.0f32)
                    .min((vh - 2.0 * pad) / 2000.0f32)
                    .min(1.0);
                assert!(
                    (scale - expected_fit).abs() < 0.001,
                    "home scale {scale} expected fit {expected_fit}"
                );
                // Margins on every side: left edge at the padding,
                // vertically centered (height-limited here, so the
                // centering degenerates to padded-top), and the bbox max
                // inside the padded area.
                let vb = board_canvas::virtual_content_bounds(&rects, vw, vh, scale);
                let sx = |x: f32| (x - vb.origin_x) * scale + offset.x.as_f32();
                let sy = |y: f32| (y - vb.origin_y) * scale + offset.y.as_f32();
                assert!(
                    (sx(0.0) - pad).abs() < 1.0,
                    "bbox left at padding: {}",
                    sx(0.0)
                );
                let center = (sy(0.0) + sy(2000.0)) / 2.0;
                assert!(
                    (center - vh / 2.0).abs() < 1.0,
                    "bbox vertically centered: {center}"
                );
                assert!(
                    sx(600.0) <= vw - pad + 1.0,
                    "bbox right inside padding: {}",
                    sx(600.0)
                );
                assert!(
                    sy(2000.0) <= vh - pad + 1.0,
                    "bbox bottom inside padding: {}",
                    sy(2000.0)
                );

                // Zoom and pan away, then reset: back to the same home
                // view (fit scale + home offset).
                view.update(cx, |v, vcx| {
                    v.test_viewports_mut()
                        .get_or_create("router.board.json")
                        .set_scale(2.0);
                    let h = v.scroll_handle_for("router.board.json");
                    h.set_offset(point(px(-50_000.0), px(-50_000.0)));
                    vcx.notify();
                });
                window.render_frame(cx);
                view.update(cx, |v, vcx| v.reset_view(vcx));
                window.render_frame(cx);

                let (scale2, offset2) = view
                    .read(cx)
                    .active_project_state()
                    .map(|st| {
                        let h = st.scroll_handles.get("router.board.json").unwrap();
                        (
                            st.viewports.get_or_default("router.board.json").scale(),
                            h.offset(),
                        )
                    })
                    .expect("active project");
                assert!(
                    (scale2 - expected_fit).abs() < 0.001,
                    "reset scale {scale2} expected fit {expected_fit}"
                );
                assert!(
                    (offset2.x.as_f32() - offset.x.as_f32()).abs() < 1.0
                        && (offset2.y.as_f32() - offset.y.as_f32()).abs() < 1.0,
                    "reset offset {offset2:?} expected home {offset:?}"
                );
            })
            .unwrap();
        }

        /// Home view on first display, fallback case: content too large
        /// to fit even at MIN_SCALE (huge fixture, 400x20000) opens at
        /// MIN_SCALE with the bbox's left edge at HOME_PADDING from the
        /// viewport's left, vertically centered.
        #[gpui_kit::test]
        async fn initial_home_view_fallback_left_padded_centered_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("home-view-fallback");
            write_huge_project(&dir);
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "huge.board.json");
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "huge.board.json");
                let vw = bounds.size.width.as_f32();
                let vh = bounds.size.height.as_f32();
                let (scale, offset, rects) = view
                    .read(cx)
                    .active_project_state()
                    .map(|st| {
                        let board = st
                            .loaded
                            .workspace
                            .boards
                            .iter()
                            .find(|(p, _)| p == "huge.board.json")
                            .map(|(_, b)| b)
                            .expect("huge board");
                        let rects = board_canvas::placement_rects(&st.loaded.workspace, board);
                        let h = st.scroll_handles.get("huge.board.json").unwrap();
                        (
                            st.viewports.get_or_default("huge.board.json").scale(),
                            h.offset(),
                            rects,
                        )
                    })
                    .expect("active project");

                assert_eq!(scale, crate::canvas::viewport::MIN_SCALE);
                let vb = board_canvas::virtual_content_bounds(&rects, vw, vh, scale);
                let sx = |x: f32| (x - vb.origin_x) * scale + offset.x.as_f32();
                let sy = |y: f32| (y - vb.origin_y) * scale + offset.y.as_f32();
                // Left edge with padding, vertically centered (bbox
                // 400x20000 at (0, 0)).
                assert!(
                    (sx(0.0) - board_canvas::HOME_PADDING).abs() < 1.0,
                    "bbox left at padding: {}",
                    sx(0.0)
                );
                let center = (sy(0.0) + sy(20000.0)) / 2.0;
                assert!(
                    (center - vh / 2.0).abs() < 1.0,
                    "bbox vertically centered: {center} vs {}",
                    vh / 2.0
                );
                // The offset stays inside GPUI's clamp range.
                assert!(offset.x.as_f32() <= 0.0 && offset.y.as_f32() <= 0.0);
                assert!(offset.x.as_f32() >= -(vb.width * scale - vw));
                assert!(offset.y.as_f32() >= -(vb.height * scale - vh));
            })
            .unwrap();
        }

        /// Open the hello fixture through the DB path (store + live hub +
        /// PendingStoreOp::Open), replicating the production app
        /// environment where projects are ingested into the embedded
        /// store on open. Returns the window, view, store and the temp
        /// store directory (kept alive by the caller).
        async fn open_fixture_project_db(
            cx: &mut TestAppContext,
        ) -> (
            gpui_kit::AnyWindowHandle,
            gpui_kit::Entity<CanvasView>,
            std::sync::Arc<Store>,
            tempfile::TempDir,
        ) {
            cx.executor().allow_parking();
            let store_dir = tempfile::tempdir().expect("temp store dir");
            let store =
                std::sync::Arc::new(Store::open(store_dir.path()).await.expect("open store"));
            let ws = load_project(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto"),
            )
            .expect("load fixture");
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.ingest_workspace(&ws).await });
            task.await.expect("ingest task").expect("ingest");

            cx.update(gpui_kit::init);
            let hub = std::sync::Arc::new(LiveHub::new(&store));
            let (handle, view) = cx
                .update(|cx| {
                    let store = store.clone();
                    let hub = hub.clone();
                    gpui_kit::open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                Default::default(),
                                size(px(1400.0), px(900.0)),
                            ))),
                            ..Default::default()
                        },
                        cx,
                        move |window, cx| {
                            let view = cx.new(|cx| CanvasView::new(window, cx));
                            view.update(cx, |v, _| {
                                v.store = Some(store.clone());
                                v.live_hub = Some(hub.clone());
                                // Legacy init: fixture tests assert screen
                                // coordinates derived from scale 1.0.
                                v.test_legacy_home_init = true;
                            });
                            view
                        },
                    )
                })
                .await
                .expect("open test window");
            let handle = handle.into();

            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    v.ensure_store(
                        window,
                        vcx,
                        super::super::live_bridge::PendingStoreOp::Open("hello-tabs".to_string()),
                    )
                });
            })
            .unwrap();
            flush_until_db(cx, "the project to open", |cx| {
                cx.update(|cx| view.read(cx).active_project_state().is_some())
            });
            flush_until_db(cx, "the live bridge to become ready", |cx| {
                cx.update(|cx| {
                    view.read(cx)
                        .active_project_state()
                        .and_then(|state| state.db.as_ref())
                        .is_some_and(|db| db.live_ready)
                })
            });
            (handle, view, store, store_dir)
        }

        /// Run the foreground executor until `condition` holds, yielding
        /// real time between passes so the store's tokio runtime can
        /// deliver live events to the bridge task (same pattern as the
        /// live_bridge driver tests).
        fn flush_until_db(
            cx: &mut TestAppContext,
            stage: &'static str,
            mut condition: impl FnMut(&mut TestAppContext) -> bool,
        ) {
            cx.executor().allow_parking();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                cx.run_until_parked();
                if condition(cx) {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for {stage}"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }

        /// Optimistic state regression test (drag): releasing a drag must
        /// show the definitive position on the very next frame — not blink
        /// back to the pre-save position until the async DB write and the
        /// bridge delivery land. Goes through the real mouse path in the
        /// DB-backed environment.
        #[gpui_kit::test]
        async fn drag_release_shows_optimistic_position_production(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project_db(cx).await;

            cx.update_window(handle, |_, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
                window.render_frame(cx);

                let hits = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                let (_, rect) = hits
                    .iter()
                    .find(|(id, _)| id == "hello-mobile")
                    .expect("hello-mobile hit");
                let start = point(
                    px(rect.origin.x.as_f32() + rect.size.width.as_f32() / 2.0),
                    px(rect.origin.y.as_f32() + rect.size.height.as_f32() / 2.0),
                );
                let target = point(px(start.x.as_f32() + 120.0), px(start.y.as_f32() + 80.0));

                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                dispatch_mouse_move(
                    window,
                    target,
                    Some(gpui_kit::MouseButton::Left),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    target,
                    gpui_kit::Modifiers::none(),
                    cx,
                );

                // Immediately after the release — WITHOUT flushing the
                // store runtime — the next frame must already show the
                // definitive position (optimistic local apply), not the
                // pre-save position.
                window.render_frame(cx);
                let hits2 = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                let (_, rect2) = hits2
                    .iter()
                    .find(|(id, _)| id == "hello-mobile")
                    .expect("hello-mobile hit");
                assert!(
                    (rect2.origin.x.as_f32() - rect.origin.x.as_f32() - 120.0).abs() < 1.0
                        && (rect2.origin.y.as_f32() - rect.origin.y.as_f32() - 80.0).abs() < 1.0,
                    "release frame must show the definitive position (optimistic), got {rect2:?} vs start {rect:?}"
                );
                // The workspace itself must already carry the new position.
                let position = view.read(cx).active_project_state().and_then(|state| {
                    state
                        .loaded
                        .workspace
                        .boards
                        .iter()
                        .find(|(p, _)| p == "hello.board.json")
                        .and_then(|(_, b)| {
                            b.frames
                                .iter()
                                .find(|p| p.id == "hello-mobile")
                                .map(|p| (p.position.x, p.position.y))
                        })
                });
                assert_eq!(
                    position,
                    Some((120, 80)),
                    "workspace must carry the optimistic position immediately"
                );
            })
            .unwrap();

            // The async write still persists. Poll the STORE directly:
            // the optimistic apply already satisfies any workspace-based
            // condition, so only the store itself proves persistence.
            cx.executor().allow_parking();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("hello-tabs")
                    .await
                    .expect("load workspace");
                let pos = workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-mobile"))
                    .map(|p| (p.position.x, p.position.y));
                if pos == Some((120, 80)) {
                    break pos;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for the moved position to persist in the store"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            assert_eq!(persisted, Some((120, 80)), "position persisted");

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Optimistic state regression test (resize): releasing a resize
        /// must show the definitive size on the very next frame.
        #[gpui_kit::test]
        async fn resize_release_shows_optimistic_size_production(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project_db(cx).await;

            cx.update_window(handle, |_, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
                // Select hello-watch in the domain state (the resize
                // hit-test reads the domain selection). hello-watch sits
                // at (450, 0) with a 396x484 override, so its bottom-right
                // handle and the +60/+40 drag target stay inside the
                // 1400x900 test window — mouse events outside the window
                // bounds are never dispatched by GPUI.
                view.update(cx, |v, vcx| {
                    if let Some(state) = v.active_project_state_mut() {
                        state
                            .tree
                            .entry("hello.board.json".to_string())
                            .or_default()
                            .selection = Some(SelectionId::Placement("hello-watch".into()));
                    }
                    vcx.notify();
                });
                window.render_frame(cx);

                let hits = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                let (_, rect) = hits
                    .iter()
                    .find(|(id, _)| id == "hello-watch")
                    .expect("hello-watch hit");
                let handle_pt = point(
                    px(rect.origin.x.as_f32() + rect.size.width.as_f32() - 2.0),
                    px(rect.origin.y.as_f32() + rect.size.height.as_f32() - 2.0),
                );
                let target = point(
                    px(handle_pt.x.as_f32() + 60.0),
                    px(handle_pt.y.as_f32() + 40.0),
                );

                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    handle_pt,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                dispatch_mouse_move(
                    window,
                    target,
                    Some(gpui_kit::MouseButton::Left),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    target,
                    gpui_kit::Modifiers::none(),
                    cx,
                );

                // Immediately after the release — WITHOUT flushing the
                // store runtime — the next frame must show the definitive
                // size (396+60 x 484+40 at scale 1).
                window.render_frame(cx);
                let hits2 = view
                    .read(cx)
                    .active_project_state()
                    .expect("project")
                    .selection_hits
                    .borrow()
                    .clone();
                let (_, rect2) = hits2
                    .iter()
                    .find(|(id, _)| id == "hello-watch")
                    .expect("hello-watch hit");
                assert!(
                    (rect2.size.width.as_f32() - 456.0).abs() < 1.0
                        && (rect2.size.height.as_f32() - 524.0).abs() < 1.0,
                    "release frame must show the definitive size (optimistic), got {rect2:?}"
                );
                let viewport = view.read(cx).active_project_state().and_then(|state| {
                    state
                        .loaded
                        .workspace
                        .boards
                        .iter()
                        .find(|(p, _)| p == "hello.board.json")
                        .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-watch"))
                        .and_then(|p| p.viewport.clone())
                });
                assert_eq!(
                    viewport,
                    Some(crate::Viewport::Size {
                        width: 456,
                        height: 524
                    }),
                    "workspace must carry the optimistic viewport immediately"
                );
            })
            .unwrap();

            // The async write still persists. Poll the STORE directly:
            // the optimistic apply already satisfies any workspace-based
            // condition, so only the store itself proves persistence.
            cx.executor().allow_parking();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("hello-tabs")
                    .await
                    .expect("load workspace");
                let vp = workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-watch"))
                    .and_then(|p| p.viewport.clone());
                if vp
                    == Some(crate::Viewport::Size {
                        width: 456,
                        height: 524,
                    })
                {
                    break vp;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for the resized viewport to persist in the store"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            assert_eq!(
                persisted,
                Some(crate::Viewport::Size {
                    width: 456,
                    height: 524
                }),
                "viewport override persisted"
            );

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Dispatch a key down + key up through a direct KeyDownEvent with
        /// `prefer_character_input: false`, avoiding `with_simulated_ime()`.
        /// This is the enter/tab branch of gpui-kit's `press_key`
        /// (src/test.rs:531) applied to an arbitrary keystroke.
        fn dispatch_key_direct(
            window: &mut gpui_kit::Window,
            keystroke_str: &str,
            cx: &mut gpui_kit::App,
        ) {
            let keystroke = Keystroke::parse_with_os(keystroke_str, cx.platform_info().os)
                .expect("valid keystroke");
            window.dispatch_event(
                KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                KeyUpEvent {
                    keystroke: keystroke.clone(),
                }
                .to_platform_input(),
                cx,
            );
        }

        /// Issue #80: the profiling overlay toggle through the actual
        /// Cmd+Shift+P key binding on the production CanvasView. While
        /// enabled, rendered frames complete entries into the bounded
        /// live-probe ring (one frame still in flight) and the HUD
        /// overlay element is observed; while disabled, the ring stays
        /// empty and no HUD element exists. The test must fail if the
        /// key binding, the action handler, the probe attach or the HUD
        /// render is broken. Scope note (review P5): `render_frame` is
        /// refresh+draw and does NOT deliver next-frame callbacks, so
        /// this test does not exercise the production RAF loop — that
        /// is pinned by `profiling_frame_loop_sustains_and_terminates`
        /// below via `simulate_next_frame`.
        #[gpui_kit::test]
        async fn cmd_shift_p_toggles_profiling_probe_and_hud(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Focus the production canvas so the action dispatch
                // path is deterministic.
                view.update(cx, |v, cx| {
                    v.canvas_focus.focus(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);

                // Disabled (initial state): frames render, but no probe
                // entries are recorded and no HUD element is observed.
                assert!(!view.read(cx).profiling_enabled);
                assert!(view.read(cx).live_probe.snapshot().is_empty());
                assert!(
                    window.try_find("profiling-hud").is_none(),
                    "no HUD overlay while profiling is disabled"
                );

                // Enable through the production key binding.
                dispatch_key_direct(window, "cmd-shift-p", cx);
                assert!(
                    view.read(cx).profiling_enabled,
                    "Cmd-Shift-P enables profiling"
                );
                assert!(view.read(cx).live_probe.is_enabled());

                // Driven frames complete entries into the bounded ring
                // and the HUD overlay renders. Ring semantics (review
                // P1): each begin closes the PREVIOUS frame, so N
                // renders yield N-1 completed entries plus one in
                // flight.
                for _ in 0..3 {
                    window.render_frame(cx);
                }
                let frames = view.read(cx).live_probe.snapshot();
                assert_eq!(
                    frames.len(),
                    2,
                    "3 renders complete 2 entries; the newest is in flight"
                );
                // Every COMPLETED entry has its element phases filled
                // (they were recorded after that frame's render
                // returned) — the HUD never reads a zeroed partial
                // entry.
                for frame in &frames {
                    assert!(
                        frame.phases.build > std::time::Duration::ZERO,
                        "completed entry has its build phase"
                    );
                    assert!(
                        frame.phases.request_layout > std::time::Duration::ZERO
                            || frame.phases.prepaint > std::time::Duration::ZERO
                            || frame.phases.paint > std::time::Duration::ZERO,
                        "completed entry has its element phases filled"
                    );
                }
                assert!(
                    window.try_find("profiling-hud").is_some(),
                    "HUD overlay observed while profiling is enabled"
                );

                // Disable again through the same binding: the ring and
                // the in-flight entry are cleared on the transition and
                // the HUD disappears.
                dispatch_key_direct(window, "cmd-shift-p", cx);
                assert!(!view.read(cx).profiling_enabled);
                assert!(!view.read(cx).live_probe.is_enabled());
                window.render_frame(cx);
                window.render_frame(cx);
                assert!(
                    view.read(cx).live_probe.snapshot().is_empty(),
                    "disabling clears the probe ring"
                );
                assert!(
                    window.try_find("profiling-hud").is_none(),
                    "HUD overlay gone after profiling is disabled"
                );
            })
            .unwrap();
        }

        /// Issue #80 (review P5): the production next-frame callback
        /// loop, which `render_frame` does NOT exercise (it is
        /// refresh+draw, and the refresh forces a full re-render of
        /// every view; production runs next-frame callbacks at frame
        /// start, gpui window.rs:2337-2350, and tests must deliver them
        /// via `simulate_next_frame`, window.rs:3404-3412). This test
        /// therefore uses bare `draw` cycles — a bare draw re-renders
        /// ONLY views notified since the last draw, the production
        /// semantics the RAF loop relies on — and pins both loop
        /// sustainability (each delivered callback re-drives the board
        /// render, growing the completed-entry ring) and termination on
        /// toggle-off (no callback re-registers afterwards).
        ///
        /// Note on strays: other gpui-base components (scrollbars,
        /// motion, ...) can register one-shot next-frame callbacks of
        /// their own, so window-wide callback counts are noisy; the
        /// termination phase drains one-shot strays before asserting
        /// zero, and the sustainability phase asserts on the ring
        /// growth our callback causes, not on raw counts.
        #[gpui_kit::test]
        async fn profiling_frame_loop_sustains_and_terminates(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                view.update(cx, |v, cx| {
                    v.canvas_focus.focus(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);

                // Baseline: drain any one-shot strays, then confirm a
                // disabled draw-only cycle delivers no callback.
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                assert_eq!(
                    window.simulate_next_frame(cx),
                    0,
                    "disabled baseline: no next-frame callback pending"
                );

                // Enable through the production key binding (the
                // toggle's cx.notify() marks this view dirty).
                dispatch_key_direct(window, "cmd-shift-p", cx);
                assert!(view.read(cx).profiling_enabled);

                // Prime cycle 1: this view re-renders (dirty from the
                // toggle) and schedules the panel-notifying callback;
                // the cached panel subtree is not dirty yet, so no
                // frame entry opens.
                window.draw(cx).clear(cx);
                assert!(
                    window.simulate_next_frame(cx) >= 1,
                    "enabled: the render scheduled the frame callback"
                );
                // Prime cycle 2: the delivered callback notified the
                // panel, so the panel re-renders and opens the first
                // frame entry (still in flight); this view re-renders
                // as an ancestor and re-schedules the callback.
                window.draw(cx).clear(cx);
                assert!(
                    window.simulate_next_frame(cx) >= 1,
                    "enabled: the drive re-schedules every frame"
                );
                assert!(
                    view.read(cx).live_probe.snapshot().is_empty(),
                    "the first frame is still in flight"
                );

                // Sustainability: each cycle is draw (re-renders only
                // the notified views — the panel rebuilds the board
                // content and closes the previous frame entry into the
                // ring; this view re-renders as an ancestor and
                // re-schedules the callback) then deliver (the callback
                // notifies the panel again). The ring must complete
                // exactly one more entry per cycle: proof the delivered
                // callback re-drove the board render, since a bare draw
                // re-renders ONLY notified views.
                let mut completed = view.read(cx).live_probe.snapshot().len();
                for _ in 0..3 {
                    window.draw(cx).clear(cx);
                    let fired = window.simulate_next_frame(cx);
                    assert!(
                        fired >= 1,
                        "enabled: each render re-schedules the frame callback"
                    );
                    let now = view.read(cx).live_probe.snapshot().len();
                    assert_eq!(
                        now,
                        completed + 1,
                        "the delivered callback re-drove exactly one board render"
                    );
                    completed = now;
                }

                // Termination: toggle off (its notify dirties the view
                // one last time), draw once to consume it — the
                // disabled render registers no RAF callback — then
                // drain one-shot strays from other components.
                dispatch_key_direct(window, "cmd-shift-p", cx);
                assert!(!view.read(cx).profiling_enabled);
                window.draw(cx).clear(cx);
                window.simulate_next_frame(cx);
                // After that, full draw+deliver cycles must deliver
                // ZERO callbacks: if our loop were still alive, each
                // cycle would fire at least our callback.
                for _ in 0..2 {
                    window.draw(cx).clear(cx);
                    assert_eq!(
                        window.simulate_next_frame(cx),
                        0,
                        "terminated: no next-frame callback re-registers"
                    );
                }
                assert!(
                    view.read(cx).live_probe.snapshot().is_empty(),
                    "no frame entries while disabled"
                );
            })
            .unwrap();
        }

        /// Test 1: Fit through the actual Cmd+Shift+0 key binding on the
        /// production CanvasView. The test must fail if the key binding or
        /// handler is broken.
        #[gpui_kit::test]
        async fn cmd_shift_0_dispatches_production_fit(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Focus the production canvas.
                view.update(cx, |v, cx| {
                    v.canvas_focus.focus(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);

                // Set a non-fit scale so the fit action has an observable effect.
                // Use 2.0 (zoomed in) which clearly differs from the fit scale.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(2.0);
                    cx.notify();
                });
                window.render_frame(cx);

                let scale_before = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(scale_before, 2.0, "precondition: scale is 2.0");

                // Independently compute the expected fit scale from the
                // production view's resolved scroll bounds.
                let expected_fit = view.update(cx, |v, _cx| {
                    let project = v.test_project();
                    let (_, board) = project
                        .workspace
                        .boards
                        .iter()
                        .find(|(p, _)| p == "hello.board.json")
                        .expect("hello board");
                    let rects = board_canvas::placement_rects(&project.workspace, board);
                    let (min_x, min_y, max_x, max_y) = board_canvas::placements_bbox(&rects);
                    let (cw, ch) = ((max_x - min_x).max(1.0), (max_y - min_y).max(1.0));
                    let handle = v
                        .scroll_handle_read("hello.board.json")
                        .expect("scroll handle exists");
                    let bounds = handle.bounds();
                    let vw = bounds.size.width.as_f32();
                    let vh = bounds.size.height.as_f32();
                    assert!(vw > 0.0 && vh > 0.0, "scroll bounds must be resolved");
                    Viewport::fit_scale(cw, ch, vw, vh)
                });
                assert!(
                    expected_fit != 2.0,
                    "fit scale must differ from 2.0 for this test to be meaningful, got {expected_fit}"
                );

                // Dispatch the actual Cmd+Shift+0 key through a direct
                // KeyDownEvent (not dispatch_keystroke/with_simulated_ime).
                dispatch_key_direct(window, "cmd-shift-0", cx);
                window.render_frame(cx);

                // Assert the production ViewportStore scale equals the
                // independently computed fit.
                let scale_after = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(
                    scale_after, expected_fit,
                    "Cmd+Shift+0 should set scale to fit ({expected_fit}), got {scale_after}"
                );

                // Assert the active board offset shows the fitted bbox
                // from the viewport's top-left: the home offset under
                // the stable-origin scheme (bbox top-left at the
                // viewport top-left), computed independently here from
                // the same pure helpers the production path uses.
                let (offset, vw, vh) = view.update(cx, |v, _cx| {
                    let handle = v
                        .scroll_handle_read("hello.board.json")
                        .expect("handle");
                    let bounds = handle.bounds();
                    (
                        handle.offset(),
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                    )
                });
                let expected_home = view.read(cx).active_project_state().map(|state| {
                    let board = state
                        .loaded
                        .workspace
                        .boards
                        .iter()
                        .find(|(p, _)| p == "hello.board.json")
                        .map(|(_, b)| b)
                        .expect("hello board");
                    let rects = board_canvas::placement_rects(&state.loaded.workspace, board);
                    let vb = board_canvas::virtual_content_bounds(&rects, vw, vh, scale_after);
                    board_canvas::home_offset(&rects, &vb, scale_after)
                });
                if let Some((hx, hy)) = expected_home {
                    assert!(
                        (offset.x.as_f32() - hx).abs() < 1.0,
                        "fit aligns the bbox top-left: offset.x {offset:?} expected home {hx}"
                    );
                    assert!(
                        (offset.y.as_f32() - hy).abs() < 1.0,
                        "fit aligns the bbox top-left: offset.y {offset:?} expected home {hy}"
                    );
                }
            })
            .unwrap();
        }

        /// Test 2: Per-board scale and offset preserved through the
        /// production view across tab switches. Uses distinct nonzero
        /// offsets and different scales for Hello and List, switches tabs
        /// through the production tab-selection path, and asserts the
        /// production state is restored. Catches the old single-handle
        /// shared-ElementId implementation.
        #[gpui_kit::test]
        async fn per_board_scale_and_offset_preserved_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Arrange distinct scales and nonzero offsets per board.
                // Each board must be rendered at its scale before its
                // offset is set, so the ScrollHandle's max_offset reflects
                // the scaled content size and does not clamp the offset.

                // Hello is active: set scale 1.5, render, then set offset.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(1.5);
                    cx.notify();
                });
                window.render_frame(cx);
                view.update(cx, |v, cx| {
                    let hh = v.scroll_handle_for("hello.board.json");
                    hh.set_offset(point(px(-200.0), px(-100.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                // Switch to List through the production tab-selection path.
                view.update(cx, |v, cx| {
                    assert!(v.test_tabs_mut().select(1), "select List tab");
                    cx.notify();
                });
                window.render_frame(cx);

                // List is now active: set scale 2.0, render, then set offset.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("list.board.json")
                        .set_scale(2.0);
                    cx.notify();
                });
                window.render_frame(cx);
                view.update(cx, |v, cx| {
                    let lh = v.scroll_handle_for("list.board.json");
                    lh.set_offset(point(px(-400.0), px(-300.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                // Assert List's production state: scale 2.0, offset (-400, -300).
                view.update(cx, |v, cx| {
                    assert_eq!(v.test_tabs().active_path(), Some("list.board.json"));
                    assert_eq!(
                        v.test_viewports().get_or_default("list.board.json").scale(),
                        2.0
                    );
                    let lh = v.scroll_handle_read("list.board.json").unwrap();
                    assert_eq!(lh.offset().x.as_f32(), -400.0);
                    assert_eq!(lh.offset().y.as_f32(), -300.0);
                    cx.notify();
                });
                window.render_frame(cx);

                // Switch back to Hello through the production tab-selection path.
                view.update(cx, |v, cx| {
                    assert!(v.test_tabs_mut().select(0), "select Hello tab");
                    cx.notify();
                });
                window.render_frame(cx);

                // Assert Hello's production state is restored: scale 1.5, offset (-200, -100).
                view.update(cx, |v, cx| {
                    assert_eq!(v.test_tabs().active_path(), Some("hello.board.json"));
                    assert_eq!(
                        v.test_viewports()
                            .get_or_default("hello.board.json")
                            .scale(),
                        1.5
                    );
                    let hh = v.scroll_handle_read("hello.board.json").unwrap();
                    assert_eq!(hh.offset().x.as_f32(), -200.0);
                    assert_eq!(hh.offset().y.as_f32(), -100.0);
                    cx.notify();
                });
                window.render_frame(cx);

                // Switch to List again and assert List's state is still preserved.
                view.update(cx, |v, cx| {
                    assert!(v.test_tabs_mut().select(1));
                    cx.notify();
                });
                window.render_frame(cx);
                view.update(cx, |v, cx| {
                    assert_eq!(
                        v.test_viewports().get_or_default("list.board.json").scale(),
                        2.0
                    );
                    let lh = v.scroll_handle_read("list.board.json").unwrap();
                    assert_eq!(lh.offset().x.as_f32(), -400.0);
                    cx.notify();
                });
            })
            .unwrap();
        }

        /// Test 3: Successful project open clears both scale and offset
        /// state; failed open preserves them — at the production-state layer.
        #[gpui_kit::test]
        async fn project_open_reset_and_failed_open_preserves_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                view.update(cx, |v, cx| {
                    // Set state on Hello.
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(1.5);
                    let hh = v.scroll_handle_for("hello.board.json");
                    hh.set_offset(point(px(-500.0), px(-400.0)));
                    assert_eq!(v.test_viewports().len(), 1);
                    assert_eq!(v.test_scroll_handles().len(), 2); // pre-created on open

                    // Failed open: malformed project directory.
                    let bad_dir = std::env::temp_dir().join("proto-wave6-bad-prod-test");
                    std::fs::create_dir_all(&bad_dir).unwrap();
                    std::fs::write(bad_dir.join("project.json"), "{ not json").unwrap();
                    let result = try_open_project(&bad_dir);
                    let applied = v.apply_open_result(&bad_dir, window, cx, result);
                    assert!(!applied, "failed open should not apply");

                    // State must be untouched.
                    assert_eq!(
                        v.test_viewports()
                            .get_or_default("hello.board.json")
                            .scale(),
                        1.5
                    );
                    let hh = v.scroll_handle_read("hello.board.json").unwrap();
                    assert_eq!(hh.offset().x.as_f32(), -500.0);
                    assert_eq!(v.test_viewports().len(), 1);
                    assert_eq!(v.test_scroll_handles().len(), 2);
                    let _ = std::fs::remove_dir_all(&bad_dir);

                    // Successful open of a different project: resets all state.
                    let catalog_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("examples/component_catalog_proto");
                    let result = try_open_project(&catalog_dir);
                    let applied = v.apply_open_result(&catalog_dir, window, cx, result);
                    assert!(applied, "successful open should apply");

                    // All state reset: viewports empty, scroll handles
                    // re-created only for the new project's boards (1 board).
                    assert_eq!(v.test_viewports().len(), 0, "viewports cleared");
                    assert_eq!(
                        v.test_scroll_handles().len(),
                        1,
                        "only catalog board handle"
                    );
                    assert!(
                        v.scroll_handle_read("hello.board.json").is_none(),
                        "old board handle cleared"
                    );
                    cx.notify();
                });
                window.render_frame(cx);
            })
            .unwrap();
        }

        // ------------------------------------------------------------------
        // Wave 7: mouse and trackpad gesture production tests
        // ------------------------------------------------------------------

        /// Get the scroll viewport bounds (window coords) for a board.
        fn scroll_bounds(
            view: &gpui_kit::Entity<CanvasView>,
            cx: &gpui_kit::App,
            board_path: &str,
        ) -> Bounds<gpui_kit::Pixels> {
            view.read(cx)
                .scroll_handle_read(board_path)
                .expect("scroll handle exists")
                .bounds()
        }

        /// Board-background point: inside the board viewport but outside
        /// every placement screen rect, computed from the live geometry
        /// (the placement rects the canvas engine publishes at prepaint)
        /// so dock and layout changes cannot invalidate it. Panics when no
        /// such point exists.
        fn board_background_point(
            view: &gpui_kit::Entity<CanvasView>,
            cx: &gpui_kit::App,
            board_path: &str,
        ) -> gpui_kit::Point<gpui_kit::Pixels> {
            let bounds = scroll_bounds(view, cx, board_path);
            let hits: Vec<Bounds<gpui_kit::Pixels>> = view
                .read(cx)
                .active_project_state()
                .map(|s| s.selection_hits.borrow().iter().map(|(_, r)| *r).collect())
                .unwrap_or_default();
            let w = bounds.size.width.as_f32();
            let h = bounds.size.height.as_f32();
            for y_frac in [0.5f32, 0.25, 0.75, 0.1, 0.9] {
                for inset in [24f32, 64.0, 128.0] {
                    let at = point(
                        px(bounds.origin.x.as_f32() + w - inset),
                        px(bounds.origin.y.as_f32() + h * y_frac),
                    );
                    if bounds.contains(&at) && hits.iter().all(|r| !r.contains(&at)) {
                        return at;
                    }
                }
            }
            panic!("precondition: no board-background point inside the viewport");
        }

        /// Render until the board's scroll bounds resolve and the wave-B'
        /// initial offset (placements bbox top-left) has been applied,
        /// then return that starting offset. Tests that assert board
        /// offsets must capture this start and assert relative to it,
        /// because the dynamic margin (wave B') initializes the offset to
        /// (-viewport_w, -viewport_h) on the first render with resolved
        /// bounds and an untouched (0, 0) offset.
        fn settle_board(
            window: &mut gpui_kit::Window,
            cx: &mut gpui_kit::App,
            view: &gpui_kit::Entity<CanvasView>,
            board_path: &str,
        ) -> gpui_kit::Point<gpui_kit::Pixels> {
            for _ in 0..8 {
                window.render_frame(cx);
                let handle = view
                    .read(cx)
                    .scroll_handle_read(board_path)
                    .expect("scroll handle exists");
                let bounds = handle.bounds();
                if bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0 {
                    // One more frame so the render path sees the resolved
                    // bounds and applies the initial offset.
                    window.render_frame(cx);
                    return view
                        .read(cx)
                        .scroll_handle_read(board_path)
                        .expect("scroll handle exists")
                        .offset();
                }
            }
            panic!("board bounds never resolved for {board_path}");
        }

        /// Dispatch a ScrollEvent through the window at the given position
        /// with the given modifiers and delta.
        fn dispatch_scroll(
            window: &mut gpui_kit::Window,
            position: gpui_kit::Point<gpui_kit::Pixels>,
            modifiers: gpui_kit::Modifiers,
            delta: gpui_kit::ScrollDelta,
            cx: &mut gpui_kit::App,
        ) -> gpui_kit::DispatchEventResult {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position,
                    delta,
                    modifiers,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            )
        }

        /// Dispatch a PinchEvent through the window at the given position.
        fn dispatch_pinch(
            window: &mut gpui_kit::Window,
            position: gpui_kit::Point<gpui_kit::Pixels>,
            delta: f32,
            cx: &mut gpui_kit::App,
        ) {
            window.dispatch_event(
                gpui_kit::PinchEvent {
                    position,
                    delta,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        }

        /// Dispatch a MouseDownEvent through the window.
        fn dispatch_mouse_down(
            window: &mut gpui_kit::Window,
            button: gpui_kit::MouseButton,
            position: gpui_kit::Point<gpui_kit::Pixels>,
            modifiers: gpui_kit::Modifiers,
            cx: &mut gpui_kit::App,
        ) {
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        }

        /// Dispatch a MouseMoveEvent through the window.
        fn dispatch_mouse_move(
            window: &mut gpui_kit::Window,
            position: gpui_kit::Point<gpui_kit::Pixels>,
            pressed_button: Option<gpui_kit::MouseButton>,
            modifiers: gpui_kit::Modifiers,
            cx: &mut gpui_kit::App,
        ) {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position,
                    pressed_button,
                    modifiers,
                }
                .to_platform_input(),
                cx,
            );
        }

        /// Dispatch a MouseUpEvent through the window.
        fn dispatch_mouse_up(
            window: &mut gpui_kit::Window,
            button: gpui_kit::MouseButton,
            position: gpui_kit::Point<gpui_kit::Pixels>,
            modifiers: gpui_kit::Modifiers,
            cx: &mut gpui_kit::App,
        ) {
            window.dispatch_event(
                gpui_kit::MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        }

        /// Test 4: Ctrl+ScrollEvent zooms at the cursor position on the
        /// production CanvasView, preserving the content point under the
        /// cursor. Also asserts that an unmodified ScrollEvent does NOT
        /// change the scale (native scroll is left to GPUI).
        #[gpui_kit::test]
        async fn ctrl_scroll_zooms_at_cursor_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Focus the canvas so key context is active.
                view.update(cx, |v, cx| {
                    v.canvas_focus.focus(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);

                // Set scale 1.5 (headroom below MAX_SCALE 2.0 so the
                // zoom-in notch below does not clamp). The stable-origin
                // virtual extent overflows both axes at any scale, so the
                // anchor-preserving offset stays observable.
                // Also set a known negative offset.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(1.5);
                    let h = v.scroll_handle_for("hello.board.json");
                    h.set_offset(point(px(-100.0), px(-100.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                // Get the scroll viewport bounds to compute a cursor position.
                let bounds = scroll_bounds(&view, cx, "hello.board.json");
                assert!(
                    bounds.size.width.as_f32() > 0.0,
                    "scroll bounds must be resolved"
                );
                // Cursor at 1/4 width, 1/3 height from the top-left of the
                // scroll viewport (an arbitrary anchor, not the center).
                let anchor_window = point(
                    px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() * 0.25),
                    px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 3.0),
                );

                // Precondition: scale is 1.5, offset is (-100, -100).
                let scale_before = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(scale_before, 1.5);
                let offset_before = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(offset_before.x.as_f32(), -100.0);
                assert_eq!(offset_before.y.as_f32(), -100.0);

                // Dispatch Ctrl+scroll up (negative delta.y = zoom in) at the
                // cursor. Use Lines delta of -3 (one notch up).
                // At scale 1.5, one notch up (factor 1.1) gives 1.65.
                let ctrl = gpui_kit::Modifiers {
                    control: true,
                    ..Default::default()
                };
                dispatch_scroll(
                    window,
                    anchor_window,
                    ctrl,
                    gpui_kit::ScrollDelta::Lines(point(-3.0, -3.0)),
                    cx,
                );
                window.render_frame(cx);

                // Assert scale increased (1 notch up = 1.1x: 1.5 * 1.1 = 1.65).
                let scale_after = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert!(
                    scale_after > 1.5,
                    "Ctrl+scroll up should zoom in, got scale {scale_after}"
                );
                assert!(
                    (scale_after - 1.65).abs() < 0.001,
                    "expected ~1.65 scale, got {scale_after}"
                );

                // Assert the offset was adjusted to preserve the anchor.
                // Anchor local coords:
                let anchor_local_x = bounds.size.width.as_f32() * 0.25;
                let anchor_local_y = bounds.size.height.as_f32() / 3.0;
                // Anchor content at old scale 1.5, offset (-100, -100):
                //   anchor_content = (anchor_local - offset) / old_scale
                //                  = (anchor_local + 100) / 1.5
                // New offset at scale 1.65: the standard anchor term.
                // The virtual content origin is the stable constant, so
                // zoom no longer shifts it and no margin correction
                // applies (removed with the stable-origin infinite
                // canvas).
                let anchor_content_x = (anchor_local_x - (-100.0)) / 1.5;
                let anchor_content_y = (anchor_local_y - (-100.0)) / 1.5;
                let expected_ox = anchor_local_x - anchor_content_x * 1.65;
                let expected_oy = anchor_local_y - anchor_content_y * 1.65;
                let offset = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert!(
                    (offset.x.as_f32() - expected_ox).abs() < 1.0,
                    "offset.x {offset:?} expected ~{expected_ox}"
                );
                assert!(
                    (offset.y.as_f32() - expected_oy).abs() < 1.0,
                    "offset.y {offset:?} expected ~{expected_oy}"
                );

                // Now dispatch an UNMODIFIED scroll event. Scale must not change.
                let scale_before_unmodified = scale_after;
                dispatch_scroll(
                    window,
                    anchor_window,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Lines(point(0.0, 3.0)),
                    cx,
                );
                window.render_frame(cx);
                let scale_after_unmodified = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(
                    scale_after_unmodified, scale_before_unmodified,
                    "unmodified scroll must not change zoom scale"
                );
            })
            .unwrap();
        }

        /// Regression: the dock skin caches `CanvasPanel`, so notifying
        /// `CanvasView` must invalidate that panel too. Drawing without an
        /// explicit refresh must recompute the scroll geometry at the new
        /// scale instead of replaying the previous frame.
        #[gpui_kit::test]
        async fn zoom_invalidates_cached_canvas_panel_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;
            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "hello.board.json");
            })
            .unwrap();

            let max_before = cx.update(|cx| {
                view.read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("scroll handle exists")
                    .max_offset()
            });
            assert!(max_before.x.as_f32() > 0.0);
            assert!(max_before.y.as_f32() > 0.0);

            // Apply the production zoom and let the update's effect flush
            // run before drawing, as happens between a real event and the
            // frame it schedules.
            cx.update_window(window_handle, |_any_view, _window, cx| {
                view.update(cx, |view, cx| {
                    view.apply_zoom(|viewport| viewport.zoom_in(), cx);
                });
                assert!(
                    view.read(cx)
                        .test_viewports()
                        .get_or_default("hello.board.json")
                        .scale()
                        > 1.0
                );
            })
            .unwrap();

            cx.update_window(window_handle, |_any_view, window, cx| {
                // Deliberately no `refresh()` / `render_frame()`: this is
                // the frame scheduled by the zoom notification alone.
                window.draw(cx).clear(cx);
                let max_after = view
                    .read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("scroll handle exists")
                    .max_offset();
                assert!(
                    max_after.x.as_f32() > max_before.x.as_f32(),
                    "horizontal scroll geometry must reflect the new scale: before {max_before:?}, after {max_after:?}"
                );
                assert!(
                    max_after.y.as_f32() > max_before.y.as_f32(),
                    "vertical scroll geometry must reflect the new scale: before {max_before:?}, after {max_after:?}"
                );
            })
            .unwrap();
        }

        /// Regression: a pan changes the scroll offset immediately, but the
        /// cached canvas panel must also repaint so the rendered content
        /// moves by the same delta in the notification-scheduled frame.
        ///
        /// Phase 2 migration: the original test also looked up a native
        /// emitter Label element by its emitter element id and asserted
        /// its position delta after the scheduled draw. That assertion is
        /// DELETED: the custom engine paints glyphs directly and creates
        /// no Label elements, and the custom canvas element is not
        /// registered in gpui-kit's element-observation map, so the
        /// native element-id lookup has no custom-engine equivalent (the
        /// custom engine's per-node paint positions are only observable
        /// through its test-only `Probe`, which the production hook does
        /// not attach). What remains is engine-agnostic: the pan gesture
        /// must update the board's model offset immediately by the drag
        /// delta, and the notification-scheduled draw must run without
        /// resetting that model state.
        #[gpui_kit::test]
        async fn pan_invalidates_cached_canvas_panel_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            let (start, end, offset_before) = cx
                .update_window(window_handle, |_any_view, window, cx| {
                    // Focus before the baseline so the canvas focus ring is
                    // already painted; mouse down must not add a 2px layout
                    // delta to the pan measurement.
                    view.update(cx, |view, cx| {
                        view.canvas_focus.focus(window, cx);
                        cx.notify();
                    });
                    settle_board(window, cx, &view, "hello.board.json");
                    let bounds = scroll_bounds(&view, cx, "hello.board.json");
                    let start = point(
                        px(bounds.origin.x.as_f32() + 100.0),
                        px(bounds.origin.y.as_f32() + 100.0),
                    );
                    let end = point(
                        px(bounds.origin.x.as_f32() + 160.0),
                        px(bounds.origin.y.as_f32() + 140.0),
                    );
                    let offset_before = view
                        .read(cx)
                        .scroll_handle_read("hello.board.json")
                        .expect("scroll handle exists")
                        .offset();
                    (start, end, offset_before)
                })
                .unwrap();

            // Each input is a separate app update, so notifications and
            // observers flush before the next event or the scheduled draw.
            cx.update_window(window_handle, |_any_view, window, cx| {
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
            })
            .unwrap();
            cx.update_window(window_handle, |_any_view, window, cx| {
                dispatch_mouse_move(
                    window,
                    end,
                    Some(gpui_kit::MouseButton::Middle),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
            })
            .unwrap();

            let offset_after_event = cx.update(|cx| {
                view.read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("scroll handle exists")
                    .offset()
            });
            assert!(
                (offset_after_event.x.as_f32() - offset_before.x.as_f32() - 60.0).abs() < 0.01,
                "the pan must update the model offset before the draw"
            );
            assert!(
                (offset_after_event.y.as_f32() - offset_before.y.as_f32() - 40.0).abs() < 0.01,
                "the pan must update the model offset before the draw"
            );

            cx.update_window(window_handle, |_any_view, window, cx| {
                // Deliberately no `refresh()` / `render_frame()`: this is
                // the frame scheduled by the pan notification alone. The
                // draw must run cleanly and must not reset the model
                // offset the gesture just wrote.
                window.draw(cx).clear(cx);
                let offset_after_draw = view
                    .read(cx)
                    .scroll_handle_read("hello.board.json")
                    .expect("scroll handle exists")
                    .offset();
                assert_eq!(
                    offset_after_draw, offset_after_event,
                    "the scheduled draw must not reset the panned model offset"
                );
            })
            .unwrap();

            cx.update_window(window_handle, |_any_view, window, cx| {
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Middle,
                    end,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
            })
            .unwrap();
        }

        /// Test 5: PinchEvent zooms at the pinch center on the production
        /// CanvasView. Positive delta zooms in, negative zooms out.
        #[gpui_kit::test]
        async fn pinch_zooms_at_center_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "hello.board.json");
                assert!(bounds.size.width.as_f32() > 0.0);
                // Pinch center at the viewport center.
                let pinch_center = point(
                    px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0),
                    px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
                );

                let scale_before = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(scale_before, 1.0);

                // Positive delta 0.2 = +20% zoom in.
                dispatch_pinch(window, pinch_center, 0.2, cx);
                window.render_frame(cx);

                let scale_after = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert!(
                    (scale_after - 1.2).abs() < 0.001,
                    "pinch +0.2 should give scale 1.2, got {scale_after}"
                );

                // Negative delta -0.1 = -10% zoom out from 1.2 → 1.08.
                dispatch_pinch(window, pinch_center, -0.1, cx);
                window.render_frame(cx);
                let scale_after2 = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert!(
                    (scale_after2 - 1.08).abs() < 0.001,
                    "pinch -0.1 from 1.2 should give 1.08, got {scale_after2}"
                );
            })
            .unwrap();
        }

        /// Test 6: Middle-button drag pans the active board on the
        /// production CanvasView. Asserts the scroll offset changes by
        /// the drag delta.
        #[gpui_kit::test]
        async fn middle_drag_pans_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Set a scale > 1 so the content overflows and offset can move.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(2.0);
                    cx.notify();
                });
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "hello.board.json");
                assert!(bounds.size.width.as_f32() > 0.0);
                let start = point(
                    px(bounds.origin.x.as_f32() + 100.0),
                    px(bounds.origin.y.as_f32() + 100.0),
                );
                let end = point(
                    px(bounds.origin.x.as_f32() + 160.0),
                    px(bounds.origin.y.as_f32() + 140.0),
                );

                // Wave B': the initial offset is the initialized
                // bbox-top-left position (-viewport per axis), not (0, 0);
                // the pan assertions below set explicit offsets first, so
                // no precondition on the initial offset is needed here.

                // Middle-button down, move, up.
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_move(
                    window,
                    end,
                    Some(gpui_kit::MouseButton::Middle),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Middle,
                    end,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                // Drag right 60, down 40 → offset should become (+60, +40).
                // (Offset starts at 0, dragging right/down makes it less negative
                // or positive — GPUI clamps to [-max_offset, 0], but since we
                // started at 0 and content overflows at scale 2.0, the offset
                // can go positive only if GPUI allows it. In practice GPUI
                // clamps offset to <= 0, so dragging right from 0 keeps it at 0.
                // To test panning properly, we should first scroll down/right
                // to a negative offset, then drag further.)
                // GPUI clamps offset to [-max_offset, 0]. Starting from (0,0),
                // dragging right/down (positive delta) would make offset positive,
                // which GPUI clamps to 0. So we need to first set a negative
                // offset to observe panning. Let's verify the pan state was
                // at least started and ended cleanly.
                assert!(
                    !view.read(cx).pan_active,
                    "pan should be inactive after mouse up"
                );
                assert_eq!(
                    view.read(cx).pan_button,
                    None,
                    "pan button should be cleared"
                );

                // Now test panning from a negative offset: set offset to (-100, -100),
                // then middle-drag right/down by (60, 40) → offset should become (-40, -60).
                view.update(cx, |v, cx| {
                    let h = v.scroll_handle_for("hello.board.json");
                    h.set_offset(point(px(-100.0), px(-100.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_move(
                    window,
                    end,
                    Some(gpui_kit::MouseButton::Middle),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Middle,
                    end,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                let offset_final = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                // Drag delta is (+60, +40) from (-100, -100) → (-40, -60).
                assert!(
                    (offset_final.x.as_f32() - (-40.0)).abs() < 1.0,
                    "offset.x {offset_final:?} expected ~-40"
                );
                assert!(
                    (offset_final.y.as_f32() - (-60.0)).abs() < 1.0,
                    "offset.y {offset_final:?} expected ~-60"
                );
            })
            .unwrap();
        }

        /// Test 7: Space+left-drag pans the active board; left-drag without
        /// Space does NOT pan (negative case). Also tests focus-loss cleanup.
        #[gpui_kit::test]
        async fn space_left_drag_pans_and_negative_cases_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Set scale > 1 and a negative offset so panning is observable.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(2.0);
                    let h = v.scroll_handle_for("hello.board.json");
                    h.set_offset(point(px(-100.0), px(-100.0)));
                    v.canvas_focus.focus(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "hello.board.json");
                assert!(bounds.size.width.as_f32() > 0.0);
                let start = point(
                    px(bounds.origin.x.as_f32() + 100.0),
                    px(bounds.origin.y.as_f32() + 100.0),
                );
                let end = point(
                    px(bounds.origin.x.as_f32() + 160.0),
                    px(bounds.origin.y.as_f32() + 140.0),
                );

                // --- Negative case: left-drag WITHOUT Space must not pan. ---
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_move(
                    window,
                    end,
                    Some(gpui_kit::MouseButton::Left),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    end,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                let offset_after_plain = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(
                    offset_after_plain.x.as_f32(),
                    -100.0,
                    "left-drag without Space must not pan (x)"
                );
                assert_eq!(
                    offset_after_plain.y.as_f32(),
                    -100.0,
                    "left-drag without Space must not pan (y)"
                );
                assert!(!view.read(cx).pan_active, "pan should not be active");

                // --- Positive case: Space+left-drag MUST pan. ---
                // Press Space (key down).
                dispatch_key_direct(window, "space", cx);
                // Note: dispatch_key_direct sends both down and up. We need
                // only the key down to set space_held. Let's dispatch key down
                // manually.
                let space_keystroke = Keystroke::parse_with_os("space", cx.platform_info().os)
                    .expect("valid space keystroke");
                window.dispatch_event(
                    KeyDownEvent {
                        keystroke: space_keystroke.clone(),
                        is_held: false,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);

                // Verify space_held is now true.
                assert!(view.read(cx).space_held, "space_held should be true");

                // Left-button down with Space held.
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    view.read(cx).pan_active,
                    "pan should be active after Space+left down"
                );

                // Move.
                dispatch_mouse_move(
                    window,
                    end,
                    Some(gpui_kit::MouseButton::Left),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                // Up.
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    end,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                // Release Space.
                window.dispatch_event(
                    KeyUpEvent {
                        keystroke: space_keystroke.clone(),
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);

                assert!(!view.read(cx).space_held, "space_held should be false");
                assert!(!view.read(cx).pan_active, "pan should be inactive");

                // Drag delta is (+60, +40) from (-100, -100) → (-40, -60).
                let offset_final = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert!(
                    (offset_final.x.as_f32() - (-40.0)).abs() < 1.0,
                    "offset.x {offset_final:?} expected ~-40"
                );
                assert!(
                    (offset_final.y.as_f32() - (-60.0)).abs() < 1.0,
                    "offset.y {offset_final:?} expected ~-60"
                );

                // --- Focus-loss cleanup: start a pan, then simulate a mouse
                // move with no button pressed (stuck-state detection). ---
                view.update(cx, |v, cx| {
                    let h = v.scroll_handle_for("hello.board.json");
                    h.set_offset(point(px(-100.0), px(-100.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                // Press Space again and start a middle-drag pan.
                window.dispatch_event(
                    KeyDownEvent {
                        keystroke: space_keystroke.clone(),
                        is_held: false,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(view.read(cx).pan_active, "pan should be active");

                // Simulate stuck state: mouse move with NO button pressed
                // (mouse-up was missed). The handler should detect and clear.
                dispatch_mouse_move(
                    window,
                    end,
                    None, // no button pressed — stuck state
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !view.read(cx).pan_active,
                    "stuck pan should be cleared by mouse move with no button"
                );
                assert_eq!(
                    view.read(cx).pan_button,
                    None,
                    "pan button should be cleared"
                );

                // Release Space to clean up.
                window.dispatch_event(
                    KeyUpEvent {
                        keystroke: space_keystroke,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            })
            .unwrap();
        }

        /// Test 8: Per-board gesture-driven state is preserved across tab
        /// switches. Set distinct scales/offsets on Hello and List via
        /// gestures, switch tabs, and assert each board restores its own
        /// state through the production view.
        #[gpui_kit::test]
        async fn per_board_gesture_state_preserved_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // --- Hello: set scale 1.5 (headroom below MAX_SCALE 2.0),
                // then Ctrl+scroll to zoom further, then set a distinct offset. ---
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(1.5);
                    cx.notify();
                });
                window.render_frame(cx);

                let bounds_h = scroll_bounds(&view, cx, "hello.board.json");
                let center_h = point(
                    px(bounds_h.origin.x.as_f32() + bounds_h.size.width.as_f32() / 2.0),
                    px(bounds_h.origin.y.as_f32() + bounds_h.size.height.as_f32() / 2.0),
                );
                let ctrl = gpui_kit::Modifiers {
                    control: true,
                    ..Default::default()
                };
                dispatch_scroll(
                    window,
                    center_h,
                    ctrl,
                    gpui_kit::ScrollDelta::Lines(point(-3.0, -3.0)),
                    cx,
                );
                window.render_frame(cx);
                let hello_scale = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert!(hello_scale > 1.5, "Hello should be zoomed in beyond 1.5");

                // Set a distinct offset on Hello. The stable-origin virtual
                // extent overflows both axes at any scale, so the offset is
                // not clamped.
                view.update(cx, |v, cx| {
                    let h = v.scroll_handle_for("hello.board.json");
                    h.set_offset(point(px(-50.0), px(-30.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                // --- Switch to List tab. ---
                view.update(cx, |v, cx| {
                    assert!(v.test_tabs_mut().select(1), "select List tab");
                    cx.notify();
                });
                window.render_frame(cx);

                // --- List: set scale 1.0, pinch to zoom, then set a different offset. ---
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("list.board.json")
                        .set_scale(1.0);
                    cx.notify();
                });
                window.render_frame(cx);

                let bounds_l = scroll_bounds(&view, cx, "list.board.json");
                let center_l = point(
                    px(bounds_l.origin.x.as_f32() + bounds_l.size.width.as_f32() / 2.0),
                    px(bounds_l.origin.y.as_f32() + bounds_l.size.height.as_f32() / 2.0),
                );
                dispatch_pinch(window, center_l, 0.5, cx);
                window.render_frame(cx);
                let list_scale = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("list.board.json")
                    .scale();
                assert!(list_scale > 1.0, "List should be zoomed in beyond 1.0");
                assert!(
                    (list_scale - hello_scale).abs() > 0.01,
                    "Hello and List should have different scales"
                );

                view.update(cx, |v, cx| {
                    let h = v.scroll_handle_for("list.board.json");
                    h.set_offset(point(px(-200.0), px(-150.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                // --- Switch back to Hello. Assert Hello's state is restored. ---
                view.update(cx, |v, cx| {
                    assert!(v.test_tabs_mut().select(0), "select Hello tab");
                    cx.notify();
                });
                window.render_frame(cx);

                let hello_scale_restored = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(
                    hello_scale_restored, hello_scale,
                    "Hello scale should be restored"
                );
                let hello_offset = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(hello_offset.x.as_f32(), -50.0, "Hello offset.x restored");
                assert_eq!(hello_offset.y.as_f32(), -30.0, "Hello offset.y restored");

                // --- Switch to List again. Assert List's state is restored. ---
                view.update(cx, |v, cx| {
                    assert!(v.test_tabs_mut().select(1), "select List tab again");
                    cx.notify();
                });
                window.render_frame(cx);

                let list_scale_restored = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("list.board.json")
                    .scale();
                assert_eq!(
                    list_scale_restored, list_scale,
                    "List scale should be restored"
                );
                let list_offset = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("list.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(list_offset.x.as_f32(), -200.0, "List offset.x restored");
                assert_eq!(list_offset.y.as_f32(), -150.0, "List offset.y restored");
            })
            .unwrap();
        }

        // ------------------------------------------------------------------
        // Wave 7 negative tests: out-of-bounds, focus-loss, tab-switch
        // ------------------------------------------------------------------

        /// Test 9: Ctrl+scroll at a point OUTSIDE the scroll viewport
        /// (but inside the window, over chrome) must NOT zoom, NOT change
        /// offset, and NOT consume propagation. Inside handled scroll
        /// should still be consumed; unmodified inside scroll propagates.
        #[gpui_kit::test]
        async fn ctrl_scroll_outside_viewport_does_not_zoom_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Set a known scale and offset (1.5 leaves headroom below
                // MAX_SCALE 2.0 for the zoom-in assertions below).
                view.update(cx, |v, cx| {
                    v.test_viewports_mut().get_or_create("hello.board.json").set_scale(1.5);
                    let h = v.scroll_handle_for("hello.board.json");
                    h.set_offset(point(px(-100.0), px(-100.0)));
                    cx.notify();
                });
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "hello.board.json");
                assert!(bounds.size.width.as_f32() > 0.0);

                // A point in the title bar area (above the scroll viewport).
                // The title bar is at the top of the window, y < bounds.origin.y.
                let outside_point = point(
                    px(bounds.origin.x.as_f32() + 50.0),
                    px(bounds.origin.y.as_f32() - 20.0), // above scroll viewport
                );

                let ctrl = gpui_kit::Modifiers {
                    control: true,
                    ..Default::default()
                };
                let scale_before = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                let offset_before = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });

                // Dispatch Ctrl+scroll at the outside point.
                // It must propagate (not consumed) and not change state.
                let result_outside = dispatch_scroll(
                    window,
                    outside_point,
                    ctrl,
                    gpui_kit::ScrollDelta::Lines(point(-3.0, -3.0)),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    result_outside.propagate,
                    "Ctrl+scroll outside viewport must propagate (not be consumed)"
                );

                // Scale and offset must be unchanged.
                let scale_after = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(
                    scale_after, scale_before,
                    "Ctrl+scroll outside viewport must not change scale"
                );
                let offset_after = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(
                    offset_after.x.as_f32(),
                    offset_before.x.as_f32(),
                    "Ctrl+scroll outside viewport must not change offset.x"
                );
                assert_eq!(
                    offset_after.y.as_f32(),
                    offset_before.y.as_f32(),
                    "Ctrl+scroll outside viewport must not change offset.y"
                );

                // Now dispatch Ctrl+scroll at an INSIDE point — should zoom
                // and must NOT propagate (consumed by ScrollCapture).
                let inside_point = point(
                    px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0),
                    px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
                );
                let result_inside = dispatch_scroll(
                    window,
                    inside_point,
                    ctrl,
                    gpui_kit::ScrollDelta::Lines(point(-3.0, -3.0)),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !result_inside.propagate,
                    "Ctrl+scroll inside viewport must NOT propagate (consumed for zoom)"
                );
                let scale_after_inside = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert!(
                    scale_after_inside > scale_after,
                    "Ctrl+scroll inside viewport should zoom in"
                );

                // Unmodified scroll inside the viewport is now ROUTED
                // (Wave A2): the router consumes it (no propagation) and
                // pans the board handle manually with GPUI's native axis
                // distribution; the scale must not change.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut().get_or_create("hello.board.json").set_scale(1.5);
                    let h = v.scroll_handle_for("hello.board.json");
                    h.set_offset(point(px(-100.0), px(-100.0)));
                    cx.notify();
                });
                window.render_frame(cx);
                let scale_before_unmodified = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                let offset_before_unmodified = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                let result_unmodified = dispatch_scroll(
                    window,
                    inside_point,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Lines(point(0.0, 3.0)),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !result_unmodified.propagate,
                    "Unmodified scroll inside viewport is routed and consumed (Wave A2)"
                );
                let scale_after_unmodified = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("hello.board.json")
                    .scale();
                assert_eq!(
                    scale_after_unmodified, scale_before_unmodified,
                    "Unmodified scroll must not change scale"
                );
                let offset_after_unmodified = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert!(
                    offset_after_unmodified.y.as_f32() > offset_before_unmodified.y.as_f32(),
                    "routed unmodified scroll pans the board handle (positive delta.y moves the offset toward 0)"
                );
            })
            .unwrap();
        }

        /// Test 10: Start a middle-drag pan, then trigger the same cleanup
        /// that the canvas-blur subscription performs (clear_gesture_state).
        /// All gesture state must clear. A subsequent left-drag without
        /// physically held Space must not pan.
        ///
        /// Note: the test harness cannot trigger GPUI focus-change events
        /// (window.blur does not fire on_blur listeners in test mode), so
        /// this test calls clear_gesture_state directly — the same method
        /// the on_blur and observe_window_activation subscriptions call.
        #[gpui_kit::test]
        async fn focus_loss_clears_gesture_state_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Set scale 2.0 and focus the canvas.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(2.0);
                    v.canvas_focus.focus(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "hello.board.json");
                assert!(bounds.size.width.as_f32() > 0.0);
                let start = point(
                    px(bounds.origin.x.as_f32() + 100.0),
                    px(bounds.origin.y.as_f32() + 100.0),
                );

                // Start a middle-drag pan.
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(view.read(cx).pan_active, "pan should be active");

                // Simulate what the canvas-blur subscription does:
                // call clear_gesture_state directly.
                view.update(cx, |v, cx| {
                    v.clear_gesture_state(cx);
                });
                window.render_frame(cx);

                // All gesture state must be cleared.
                assert!(
                    !view.read(cx).pan_active,
                    "pan should be cleared after clear_gesture_state"
                );
                assert_eq!(
                    view.read(cx).pan_button,
                    None,
                    "pan_button should be cleared"
                );
                assert!(
                    view.read(cx).pan_last_position.is_none(),
                    "pan_last_position should be cleared"
                );
                assert!(
                    view.read(cx).pan_board_path.is_none(),
                    "pan_board_path should be cleared"
                );
                assert!(!view.read(cx).space_held, "space_held should be cleared");

                // Subsequent left-drag without Space must not pan.
                let offset_before = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_move(
                    window,
                    point(px(start.x.as_f32() + 50.0), px(start.y.as_f32() + 50.0)),
                    Some(gpui_kit::MouseButton::Left),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Left,
                    point(px(start.x.as_f32() + 50.0), px(start.y.as_f32() + 50.0)),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                let offset_after = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(
                    offset_after.x.as_f32(),
                    offset_before.x.as_f32(),
                    "left-drag without Space after cleanup must not pan (x)"
                );
                assert_eq!(
                    offset_after.y.as_f32(),
                    offset_before.y.as_f32(),
                    "left-drag without Space after cleanup must not pan (y)"
                );
            })
            .unwrap();
        }

        /// Test 11: Start a drag on Hello, switch to List before mouse-up.
        /// The drag must end and List's offset must not be changed by the
        /// old drag. Also cover stale Space state across tab selection.
        #[gpui_kit::test]
        async fn tab_switch_during_drag_ends_pan_production(cx: &mut TestAppContext) {
            let (window_handle, view) = open_hello_project(cx).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);

                // Set scale 2.0 on both boards with distinct offsets.
                view.update(cx, |v, cx| {
                    v.test_viewports_mut()
                        .get_or_create("hello.board.json")
                        .set_scale(2.0);
                    v.test_viewports_mut()
                        .get_or_create("list.board.json")
                        .set_scale(2.0);
                    let hh = v.scroll_handle_for("hello.board.json");
                    hh.set_offset(point(px(-100.0), px(-100.0)));
                    let lh = v.scroll_handle_for("list.board.json");
                    lh.set_offset(point(px(-200.0), px(-200.0)));
                    v.canvas_focus.focus(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);

                let bounds = scroll_bounds(&view, cx, "hello.board.json");
                assert!(bounds.size.width.as_f32() > 0.0);
                let start = point(
                    px(bounds.origin.x.as_f32() + 100.0),
                    px(bounds.origin.y.as_f32() + 100.0),
                );

                // Record Hello's offset before drag.
                let hello_offset_before = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });

                // Start a middle-drag pan on Hello.
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(view.read(cx).pan_active, "pan should be active");
                assert_eq!(
                    view.read(cx).pan_board_path.as_deref(),
                    Some("hello.board.json"),
                    "pan_board_path should be hello"
                );

                // Move a bit — Hello's offset should change.
                dispatch_mouse_move(
                    window,
                    point(px(start.x.as_f32() + 30.0), px(start.y.as_f32() + 30.0)),
                    Some(gpui_kit::MouseButton::Middle),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                let hello_offset_after_move = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert!(
                    hello_offset_after_move.x.as_f32() != hello_offset_before.x.as_f32(),
                    "Hello offset should change after move"
                );

                // Switch to List tab BEFORE mouse-up, using the same
                // production select_board method as the TabBar handler.
                view.update(cx, |v, cx| {
                    v.select_board(1, cx);
                });
                window.render_frame(cx);

                // Gesture state must be cleared by tab switch.
                assert!(
                    !view.read(cx).pan_active,
                    "pan should be cleared on tab switch"
                );
                assert_eq!(
                    view.read(cx).pan_board_path,
                    None,
                    "pan_board_path should be cleared on tab switch"
                );

                // Record List's offset.
                let list_offset_before = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("list.board.json")
                        .expect("handle")
                        .offset()
                });

                // Now send mouse-up and more mouse moves — they must not
                // affect List's offset.
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Middle,
                    point(px(start.x.as_f32() + 30.0), px(start.y.as_f32() + 30.0)),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                dispatch_mouse_move(
                    window,
                    point(px(start.x.as_f32() + 100.0), px(start.y.as_f32() + 100.0)),
                    Some(gpui_kit::MouseButton::Middle),
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);

                // List's offset must be unchanged.
                let list_offset_after = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("list.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(
                    list_offset_after.x.as_f32(),
                    list_offset_before.x.as_f32(),
                    "List offset.x must not change after tab switch during drag"
                );
                assert_eq!(
                    list_offset_after.y.as_f32(),
                    list_offset_before.y.as_f32(),
                    "List offset.y must not change after tab switch during drag"
                );

                // Hello's offset should have changed from the earlier move
                // but NOT from any post-tab-switch events.
                let hello_offset_final = view.update(cx, |v, _cx| {
                    v.scroll_handle_read("hello.board.json")
                        .expect("handle")
                        .offset()
                });
                assert_eq!(
                    hello_offset_final.x.as_f32(),
                    hello_offset_after_move.x.as_f32(),
                    "Hello offset should not change after tab switch"
                );

                // --- Out-of-range selection negative case ---
                // Start a pan, then select an out-of-range index.
                // The pan must NOT be cleared (selection fails).
                let bounds2 = scroll_bounds(&view, cx, "list.board.json");
                assert!(bounds2.size.width.as_f32() > 0.0);
                let start2 = point(
                    px(bounds2.origin.x.as_f32() + 100.0),
                    px(bounds2.origin.y.as_f32() + 100.0),
                );
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start2,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    view.read(cx).pan_active,
                    "pan should be active before out-of-range select"
                );

                // Out-of-range index: must be ignored, gesture state preserved.
                view.update(cx, |v, cx| {
                    v.select_board(999, cx); // out of range
                });
                window.render_frame(cx);
                assert!(
                    view.read(cx).pan_active,
                    "pan must NOT be cleared by out-of-range selection"
                );
                assert!(
                    view.read(cx).pan_board_path.is_some(),
                    "pan_board_path must be preserved on out-of-range selection"
                );
                assert_eq!(
                    view.read(cx).test_tabs().active(),
                    1,
                    "active tab must not change on out-of-range selection"
                );

                // Clean up: mouse up.
                dispatch_mouse_up(
                    window,
                    gpui_kit::MouseButton::Middle,
                    start2,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
            })
            .unwrap();
        }

        /// Write a two-board temp project: both boards place the same
        /// frame under the SAME placement id (`shared`), and the frame
        /// holds one inner scroll container (`root/scroller`) whose
        /// content overflows it. Used to prove inner scroll state and
        /// element identity are namespaced per board and per project
        /// generation.
        fn write_shared_placement_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "shared-boards",
      "name": "Shared Boards",
      "author": "test",
      "created": "2026-12-19",
      "updated": "2026-12-19"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["a.board.json", "b.board.json"],
    "frames": ["shared.frame.json"],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{
  "Theme": {
    "name": "brand",
    "mode": "light",
    "groups": {
      "color": {
        "$type": "color",
        "tokens": {
          "surface": { "$value": "#ffffff" },
          "canvas": { "$value": "#f0f0f2" },
          "on-surface": { "$value": "#1a1a1a" }
        }
      }
    }
  }
}"##,
            );
            for board in ["a", "b"] {
                write(
                    dir,
                    &format!("{board}.board.json"),
                    &format!(
                        r##"{{
  "Board": {{
    "meta": {{ "id": "{board}", "title": "{board}" }},
    "parent": {{ "project": "shared-boards" }},
    "layout": "absolute",
    "frames": [
      {{
        "id": "shared",
        "frame": "shared.frame.json",
        "position": {{ "x": 0, "y": 0 }}
      }}
    ]
  }}
}}"##
                    ),
                );
            }
            write(
                dir,
                "shared.frame.json",
                r##"{
  "Frame": {
    "id": "shared",
    "title": "Shared",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 400, "height": 300 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "style": { "background": "$color.surface" },
      "children": [
        {
          "id": "scroller",
          "type": "container",
          "props": {
            "container": {
              "scroll": "vertical",
              "width": { "mode": "fill" },
              "height": { "mode": "fixed", "value": 100 }
            }
          },
          "children": [
            { "id": "row-1", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } },
            { "id": "row-2", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } },
            { "id": "row-3", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } }
          ]
        }
      ]
    }
  }
}"##,
            );
        }

        /// The registry key of one board's inner scroll handle: the
        /// namespaced element id (`placement_id_prefix` + node path)
        /// combined injectively with the `scroll` suffix.
        fn inner_scroll_key(generation: u64, board_path: &str, placement_id: &str) -> String {
            let prefix = frame_plan::placement_id_prefix(generation, board_path, placement_id);
            let element_id = frame_plan::namespaced_element_id(&prefix, "root/scroller");
            frame_plan::scroll_registry_key(&element_id)
        }

        /// Review regression test: two boards reuse the same placement id
        /// and the same frame. Their inner scroll handles must be
        /// independent (board paths in the keys) and each board's offset
        /// must be preserved across tab switches.
        #[gpui_kit::test]
        async fn inner_scroll_state_is_independent_per_board_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("shared-boards");
            write_shared_placement_project(&dir);
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
                assert!(view.read(cx).active_project.is_some(), "project loaded");

                let generation = view.read(cx).active_project_state().unwrap().generation;
                let key_a = inner_scroll_key(generation, "a.board.json", "shared");
                let key_b = inner_scroll_key(generation, "b.board.json", "shared");
                assert_ne!(key_a, key_b, "board paths must namespace the keys");
                // Board A is the active tab: its inner scroll handle is
                // retained by the render.
                let handle_a = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&key_a)
                    .map(|entry| entry.handle.clone())
                    .expect("board A inner scroll handle retained");

                // Scroll board A's inner container.
                handle_a.set_offset(point(px(0.0), px(-50.0)));
                assert_eq!(handle_a.offset(), point(px(0.0), px(-50.0)));

                // Switch to board B through the production tab path and
                // render: board B's inner handle is retained lazily, under
                // its own board-path key.
                view.update(cx, |v, cx| v.select_board(1, cx));
                window.render_frame(cx);
                window.render_frame(cx);
                let handle_b = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&key_b)
                    .map(|entry| entry.handle.clone())
                    .expect("board B inner scroll handle retained after switching");
                assert_eq!(
                    handle_b.offset(),
                    point(px(0.0), px(0.0)),
                    "board B must keep its own offset (with un-namespaced                      ids both boards would share one handle and B would read A's)"
                );

                // Switch back: board A's offset is preserved.
                view.update(cx, |v, cx| v.select_board(0, cx));
                window.render_frame(cx);
                assert_eq!(
                    handle_a.offset(),
                    point(px(0.0), px(-50.0)),
                    "board A offset preserved across tab switches"
                );
            })
            .unwrap();
        }

        /// Review regression test: a successful project reopen is the
        /// identity boundary. Reopening a different project with the same
        /// board/placement/node ids must not inherit inner scroll state:
        /// the generation bumps and the registry is cleared, so the newly
        /// rendered handles start at offset zero.
        #[gpui_kit::test]
        async fn successful_project_reopen_resets_inner_scroll_state_production(
            cx: &mut TestAppContext,
        ) {
            let dir_a = super::temp_dir("reopen-a");
            write_shared_placement_project(&dir_a);
            let dir_b = super::temp_dir("reopen-b");
            write_shared_placement_project(&dir_b);
            let (window_handle, view) = open_project_dir(cx, dir_a).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
                assert!(
                    view.read(cx).active_project.is_some(),
                    "first project loaded"
                );

                let generation = view.read(cx).active_project_state().unwrap().generation;
                let old_key = inner_scroll_key(generation, "a.board.json", "shared");
                let old_handle = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&old_key)
                    .map(|entry| entry.handle.clone())
                    .expect("inner scroll handle retained");
                old_handle.set_offset(point(px(0.0), px(-50.0)));

                // Successful reopen of a different project with the same
                // ids, through the production open-result path.
                let result = try_open_project(&dir_b);
                view.update(cx, |v, cx| {
                    assert!(
                        v.apply_open_result(&dir_b, window, cx, result),
                        "project stored"
                    );
                });

                let new_generation = view.read(cx).active_project_state().unwrap().generation;
                assert_eq!(
                    new_generation,
                    generation + 1,
                    "a successful open bumps the project generation"
                );
                assert!(
                    view.read(cx)
                        .test_frame_scroll_handles()
                        .borrow()
                        .is_empty(),
                    "the inner scroll registry is cleared on a successful open"
                );

                // Render the reopened project: fresh handles at offset zero.
                window.render_frame(cx);
                window.render_frame(cx);
                let new_key = inner_scroll_key(new_generation, "a.board.json", "shared");
                let new_handle = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&new_key)
                    .map(|entry| entry.handle.clone())
                    .expect("fresh inner scroll handle after reopen");
                assert_eq!(
                    new_handle.offset(),
                    point(px(0.0), px(0.0)),
                    "the reopened project must not inherit the previous inner scroll offset"
                );
                assert!(
                    !view
                        .read(cx)
                        .test_frame_scroll_handles()
                        .borrow()
                        .contains_key(&old_key),
                    "the old generation's keys are gone"
                );
            })
            .unwrap();
        }

        /// Write a single-board temp project for the Wave A2 scroll
        /// router tests. The frame viewport (600x2000) is taller than the
        /// board viewport so the board itself can scroll, and holds a
        /// nested pair of vertical scrollers plus non-scrolling content:
        ///
        /// ```text
        /// root (page, column, clips)
        /// ├── outer (container, scroll vertical, 600x200, content 250 -> max 50)
        /// │   ├── inner (container, scroll vertical, 600x100, content 160 -> max 60)
        /// │   │   ├── inner-row-1 (80)
        /// │   │   └── inner-row-2 (80)
        /// │   └── outer-row (150)
        /// └── plain (container, no scroll, 600x60 at y 200..260)
        /// ```
        fn write_router_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "router-project",
      "name": "Router",
      "author": "test",
      "created": "2026-12-19",
      "updated": "2026-12-19"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["router.board.json"],
    "frames": ["router.frame.json"],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{ "Theme": { "name": "brand", "mode": "light",
  "groups": { "color": { "$type": "color", "tokens": {
    "surface": { "$value": "#ffffff" },
    "canvas": { "$value": "#f0f0f2" },
    "on-surface": { "$value": "#1a1a1a" }
  } } } } }"##,
            );
            write(
                dir,
                "router.board.json",
                r##"{
  "Board": {
    "meta": { "id": "router", "title": "Router" },
    "parent": { "project": "router-project" },
    "layout": "absolute",
    "frames": [
      { "id": "main", "frame": "router.frame.json", "position": { "x": 0, "y": 0 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "router.frame.json",
                r##"{
  "Frame": {
    "id": "router",
    "title": "Router",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 600, "height": 2000 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "children": [
        {
          "id": "outer",
          "type": "container",
          "props": { "container": {
            "scroll": "vertical",
            "width": { "mode": "fill" },
            "height": { "mode": "fixed", "value": 200 }
          } },
          "children": [
            {
              "id": "inner",
              "type": "container",
              "props": { "container": {
                "scroll": "vertical",
                "width": { "mode": "fill" },
                "height": { "mode": "fixed", "value": 100 }
              } },
              "children": [
                { "id": "inner-row-1", "type": "container",
                  "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 80 } } } },
                { "id": "inner-row-2", "type": "container",
                  "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 80 } } } }
              ]
            },
            { "id": "outer-row", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 150 } } } }
          ]
        },
        { "id": "plain", "type": "container",
          "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } }
      ]
    }
  }
}"##,
            );
        }

        /// The zero-range router fixture: same file names and placement id
        /// as [`write_router_project`] (so the `router_*` helpers apply),
        /// but the frame mixes ZERO-RANGE scrollers (content fits the
        /// viewport — effective max offset 0 on the scroll axis) with
        /// ranged ones:
        ///
        /// - `root/outer` (scroll vertical, 200 tall): children `flat`
        ///   (scroll vertical, 100 tall, ONE 60px row — zero range) and
        ///   `filler` (150px) — outer content 250 > 200, so outer has a
        ///   50px range and `flat` is a zero-range scroller INSIDE a
        ///   scrollable ancestor;
        /// - `root/tall` (scroll vertical, 100 tall, two 80px rows — 60px
        ///   range), a plain ranged scroller;
        /// - `root/plain` (60px, no scroll), non-scrolling content;
        /// - `root/flat-standalone` (scroll vertical, 100 tall, one 60px
        ///   row — zero range) with NO scrollable ancestor.
        fn write_zero_range_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "router-project",
      "name": "Router",
      "author": "test",
      "created": "2026-12-19",
      "updated": "2026-12-19"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["router.board.json"],
    "frames": ["router.frame.json"],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{ "Theme": { "name": "brand", "mode": "light",
  "groups": { "color": { "$type": "color", "tokens": {
    "surface": { "$value": "#ffffff" },
    "canvas": { "$value": "#f0f0f2" },
    "on-surface": { "$value": "#1a1a1a" }
  } } } } }"##,
            );
            write(
                dir,
                "router.board.json",
                r##"{
  "Board": {
    "meta": { "id": "router", "title": "Router" },
    "parent": { "project": "router-project" },
    "layout": "absolute",
    "frames": [
      { "id": "main", "frame": "router.frame.json", "position": { "x": 0, "y": 0 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "router.frame.json",
                r##"{
  "Frame": {
    "id": "router",
    "title": "Router",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 600, "height": 2000 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "children": [
        {
          "id": "outer",
          "type": "container",
          "props": { "container": {
            "scroll": "vertical",
            "width": { "mode": "fill" },
            "height": { "mode": "fixed", "value": 200 }
          } },
          "children": [
            {
              "id": "flat",
              "type": "container",
              "props": { "container": {
                "scroll": "vertical",
                "width": { "mode": "fill" },
                "height": { "mode": "fixed", "value": 100 }
              } },
              "children": [
                { "id": "flat-row", "type": "container",
                  "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } }
              ]
            },
            { "id": "filler", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 150 } } } }
          ]
        },
        {
          "id": "tall",
          "type": "container",
          "props": { "container": {
            "scroll": "vertical",
            "width": { "mode": "fill" },
            "height": { "mode": "fixed", "value": 100 }
          } },
          "children": [
            { "id": "tall-row-1", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 80 } } } },
            { "id": "tall-row-2", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 80 } } } }
          ]
        },
        { "id": "plain", "type": "container",
          "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } },
        {
          "id": "flat-standalone",
          "type": "container",
          "props": { "container": {
            "scroll": "vertical",
            "width": { "mode": "fill" },
            "height": { "mode": "fixed", "value": 100 }
          } },
          "children": [
            { "id": "flat-standalone-row", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } }
          ]
        }
      ]
    }
  }
}"##,
            );
        }

        /// The issue #59 culling fixture: TWO boards. `home.board.json`
        /// is the initially active board (one placement); tests switch
        /// to `cull.board.json`, whose board holds TWO placements of the
        /// same 400x300 frame — `main` at (0, 0) and `far` at (0, 1000).
        /// The frame root holds one vertical scroller (`root/scroller`,
        /// a 100px viewport over 180px of rows, so an 80px range).
        ///
        /// Why two placements: the wave-B' dynamic margin expands the
        /// scrollable content by exactly one viewport per side, so a
        /// SINGLE placement spanning the whole bbox always touches the
        /// viewport edge at the scroll limits, and the issue #59
        /// 1-screen-px hairline allowance keeps it unculled at any zoom
        /// (verified algebraically in `board_canvas` tests). A second
        /// placement makes the bbox (1300 tall) taller than `main`
        /// (300), so scrolling the board to its bottom limit culls
        /// `main` through the production render path while `far` stays
        /// visible, touching the viewport's top edge.
        fn write_culling_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "culling-project",
      "name": "Culling",
      "author": "test",
      "created": "2026-12-19",
      "updated": "2026-12-19"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["home.board.json", "cull.board.json"],
    "frames": ["cull.frame.json"],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{ "Theme": { "name": "brand", "mode": "light",
  "groups": { "color": { "$type": "color", "tokens": {
    "surface": { "$value": "#ffffff" },
    "canvas": { "$value": "#f0f0f2" },
    "on-surface": { "$value": "#1a1a1a" }
  } } } } }"##,
            );
            write(
                dir,
                "home.board.json",
                r##"{
  "Board": {
    "meta": { "id": "home", "title": "Home" },
    "parent": { "project": "culling-project" },
    "layout": "absolute",
    "frames": [
      { "id": "home", "frame": "cull.frame.json", "position": { "x": 0, "y": 0 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "cull.board.json",
                r##"{
  "Board": {
    "meta": { "id": "cull", "title": "Cull" },
    "parent": { "project": "culling-project" },
    "layout": "absolute",
    "frames": [
      { "id": "main", "frame": "cull.frame.json", "position": { "x": 0, "y": 0 } },
      { "id": "far", "frame": "cull.frame.json", "position": { "x": 0, "y": 1000 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "cull.frame.json",
                r##"{
  "Frame": {
    "id": "cull",
    "title": "Cull",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 400, "height": 300 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "style": { "background": "$color.surface" },
      "children": [
        {
          "id": "scroller",
          "type": "container",
          "props": { "container": {
            "scroll": "vertical",
            "width": { "mode": "fill" },
            "height": { "mode": "fixed", "value": 100 }
          } },
          "children": [
            { "id": "row-1", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } },
            { "id": "row-2", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } },
            { "id": "row-3", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 60 } } } }
          ]
        }
      ]
    }
  }
}"##,
            );
        }

        /// Registry key of the culling fixture's `root/scroller` node in
        /// one placement of `cull.board.json`.
        fn cull_scroll_key(generation: u64, placement_id: &str) -> String {
            let prefix =
                frame_plan::placement_id_prefix(generation, "cull.board.json", placement_id);
            let element_id = frame_plan::namespaced_element_id(&prefix, "root/scroller");
            frame_plan::scroll_registry_key(&element_id)
        }

        /// Registry key of one router-fixture inner scroller node.
        fn router_scroll_key(generation: u64, node_path: &str) -> String {
            let prefix = frame_plan::placement_id_prefix(generation, "router.board.json", "main");
            let element_id = frame_plan::namespaced_element_id(&prefix, node_path);
            frame_plan::scroll_registry_key(&element_id)
        }

        /// Issue #42: activate play (preview mode) for EVERY placement
        /// of the active project, so inner scrollers capture scroll
        /// gestures. Play INACTIVE is the new default (issue #42: with
        /// play inactive, gestures over a frame fall through to the
        /// board pan); the pre-existing router tests pin the routing
        /// rules that apply when play is ACTIVE, so they activate play
        /// first. Read at event time by the router — no re-render needed.
        fn activate_play_all(view: &gpui_kit::Entity<CanvasView>, cx: &gpui_kit::App) {
            let view_ref = view.read(cx);
            let state = view_ref.active_project_state().expect("active project");
            let mut store = state.frame_view.borrow_mut();
            for (board_path, board) in &state.loaded.workspace.boards {
                for placement in &board.frames {
                    store.set_play_active(&player::placement_key(board_path, &placement.id), true);
                }
            }
        }

        /// Issue #42 play gate, INACTIVE state (the default): a wheel
        /// over an inner frame scroller falls through to the BOARD pan —
        /// the inner scroller does not capture the gesture.
        #[gpui_kit::test]
        async fn play_inactive_wheel_falls_through_to_board_pan_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("player-gate-inactive");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                // Sanity: play is inactive by default.
                assert!(
                    !view
                        .read(cx)
                        .test_frame_view()
                        .borrow()
                        .is_play_active(&player::placement_key("router.board.json", "main"))
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert!(!result.propagate, "the board-owned scroll is consumed");
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(0.0)),
                    "play inactive: the inner scroller does not capture"
                );
                assert_ne!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "play inactive: the board pans instead"
                );
            })
            .unwrap();
        }

        /// Issue #42 play gate: toggling play mid-session switches scroll
        /// capture — inactive pans the board, active gives the frame's
        /// inner scrollers the gesture, inactive again pans the board.
        #[gpui_kit::test]
        async fn play_toggle_switches_scroll_capture_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("player-gate-toggle");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                let board = |cx: &gpui_kit::App| {
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset()
                };
                let play_active = |cx: &gpui_kit::App| {
                    view.read(cx)
                        .test_frame_view()
                        .borrow()
                        .is_play_active(&player::placement_key("router.board.json", "main"))
                };
                let end_gesture = |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                    dispatch_scroll(
                        window,
                        at,
                        gpui_kit::Modifiers::none(),
                        gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                        cx,
                    );
                    window.render_frame(cx);
                };

                // Inactive: the board pans, the inner scroller stays.
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(inner.offset(), point(px(0.0), px(0.0)));
                assert_ne!(board(cx), board_start, "board panned while inactive");
                let board_after_inactive = board(cx);
                end_gesture(window, cx);

                // Toggle play ON through the view's button action path.
                view.update(cx, |v, cx| {
                    v.toggle_frame_play("router.board.json", "main", cx)
                });
                window.render_frame(cx);
                assert!(play_active(cx), "play toggled on");

                // Active: the inner scroller owns the gesture.
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "play active: the inner scroller owns the gesture"
                );
                assert_eq!(
                    board(cx),
                    board_after_inactive,
                    "the board does not move while the inner scroller owns"
                );
                end_gesture(window, cx);

                // Toggle play OFF again: the board pans once more.
                view.update(cx, |v, cx| {
                    v.toggle_frame_play("router.board.json", "main", cx)
                });
                window.render_frame(cx);
                assert!(!play_active(cx), "play toggled off");
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "play inactive again: the inner scroller does not move"
                );
                assert_ne!(board(cx), board_after_inactive, "the board pans again");
            })
            .unwrap();
        }

        /// Issue #42 reset: after scrolling a frame's inner scrollers
        /// with play active, the reset action restores their offsets to
        /// zero and deactivates play, leaving the board offset and the
        /// other placements untouched.
        #[gpui_kit::test]
        async fn reset_restores_inner_scroll_and_play_state_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("player-reset");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let outer = router_handle(&view, cx, generation, "root/outer");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "precondition: play active, the inner scroller scrolled"
                );

                // Reset through the view's button action path.
                view.update(cx, |v, cx| {
                    v.reset_frame_view("router.board.json", "main", cx)
                });
                window.render_frame(cx);

                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(0.0)),
                    "reset restores the inner scroll offset"
                );
                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(0.0)),
                    "reset restores the outer scroll offset"
                );
                assert!(
                    !view
                        .read(cx)
                        .test_frame_view()
                        .borrow()
                        .is_play_active(&player::placement_key("router.board.json", "main")),
                    "reset deactivates play"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "reset leaves the board offset untouched"
                );
            })
            .unwrap();
        }

        /// Issue #42/#46 always-visible chrome: every render publishes
        /// the resolved placement's three player-button hit rects at
        /// prepaint — no hover needed — and moving the pointer away to
        /// the board background does NOT hide the chrome (the sink is
        /// cleared at render and republished every frame).
        #[gpui_kit::test]
        async fn always_visible_player_chrome_publishes_button_hits_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("player-hover");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "router.board.json");
                let hits = |cx: &gpui_kit::App| {
                    view.read(cx)
                        .active_project_state()
                        .unwrap()
                        .player_button_hits
                        .borrow()
                        .clone()
                };

                // No pointer interaction at all: the chrome is always
                // visible, so the first render already publishes the
                // placement's three buttons.
                window.render_frame(cx);
                let published = hits(cx);
                assert_eq!(published.len(), 3, "play, reset, fullscreen");
                assert!(
                    published
                        .iter()
                        .all(|h| h.board_path == "router.board.json" && h.placement_id == "main"),
                    "hits belong to the placement"
                );
                for button in [
                    player::PlayerButton::Play,
                    player::PlayerButton::Reset,
                    player::PlayerButton::Fullscreen,
                ] {
                    assert!(
                        published.iter().any(|h| h.button == button),
                        "{button:?} published"
                    );
                }
                // Strip layout consistency at the production level: three
                // square constant-size buttons in a row sharing one y (the
                // exact geometry is pinned by player::tests and the
                // custom_canvas window tests).
                assert!(
                    published.iter().all(|h| h.rect.1 == published[0].rect.1),
                    "all buttons share the strip's y"
                );
                for h in &published {
                    assert_eq!(h.rect.2, player::PLAYER_BUTTON_SIZE);
                    assert_eq!(h.rect.3, player::PLAYER_BUTTON_SIZE);
                }
                let mut xs: Vec<f32> = published.iter().map(|h| h.rect.0).collect();
                xs.sort_by(f32::total_cmp);
                let gap = player::PLAYER_BUTTON_SIZE + player::PLAYER_BUTTON_GAP;
                assert!(
                    (xs[1] - xs[0] - gap).abs() < 0.01 && (xs[2] - xs[1] - gap).abs() < 0.01,
                    "buttons laid out in a row with the strip gap: {xs:?}"
                );

                // Move the pointer away to the board background: the
                // chrome stays (always visible), republished every frame.
                let away = board_background_point(&view, cx, "router.board.json");
                dispatch_mouse_move(window, away, None, gpui_kit::Modifiers::none(), cx);
                window.render_frame(cx);
                assert_eq!(hits(cx).len(), 3, "pointer left: the chrome stays visible");
            })
            .unwrap();
        }

        /// Issue #42/#46 click routing: clicking the published play button
        /// toggles the placement's play state through the capture-phase
        /// click router (the full path: prepaint publishes every frame →
        /// mouse-down hit-test → action).
        #[gpui_kit::test]
        async fn player_button_click_toggles_play_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("player-click");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "router.board.json");
                let play_active = |cx: &gpui_kit::App| {
                    view.read(cx)
                        .test_frame_view()
                        .borrow()
                        .is_play_active(&player::placement_key("router.board.json", "main"))
                };
                let play_button_center = |cx: &gpui_kit::App| {
                    let hits = view
                        .read(cx)
                        .active_project_state()
                        .unwrap()
                        .player_button_hits
                        .borrow()
                        .clone();
                    let rect = hits
                        .iter()
                        .find(|h| h.button == player::PlayerButton::Play)
                        .expect("play button published")
                        .rect;
                    point(px(rect.0 + rect.2 / 2.0), px(rect.1 + rect.3 / 2.0))
                };

                // The chrome is always visible (issue #46): the first
                // render already publishes the buttons.
                window.render_frame(cx);
                assert!(!play_active(cx), "play starts inactive");

                // Click the play button: play toggles on.
                let center = play_button_center(cx);
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    center,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(play_active(cx), "clicking play activates preview mode");

                // Click again (the chrome republished on the render):
                // play toggles off.
                let center = play_button_center(cx);
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    center,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
                assert!(!play_active(cx), "clicking stop deactivates preview mode");
            })
            .unwrap();
        }

        /// Issue #42 fullscreen button: clicking the published
        /// fullscreen button opens a SECOND window (the native
        /// fullscreen window). Headless the platform transition itself
        /// is not drivable (recorded in `fullscreen` module docs); this
        /// pins the click → action → `open_window` path end to end.
        ///
        /// Issue #46 step 2: entering fullscreen also ACTIVATES play for
        /// the placement on the board — pinned here through the shared
        /// store flag and through the board router's behavior (a wheel
        /// over the board frame's inner scroller now captures instead of
        /// panning the board).
        #[gpui_kit::test]
        async fn fullscreen_button_opens_a_second_window_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("player-fullscreen");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;
            let windows_before = cx.windows().len();

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "router.board.json");
                // The chrome is always visible (issue #46): the first
                // render already publishes the buttons.
                window.render_frame(cx);
                let center = {
                    let hits = view
                        .read(cx)
                        .active_project_state()
                        .unwrap()
                        .player_button_hits
                        .borrow()
                        .clone();
                    let rect = hits
                        .iter()
                        .find(|h| h.button == player::PlayerButton::Fullscreen)
                        .expect("fullscreen button published")
                        .rect;
                    point(px(rect.0 + rect.2 / 2.0), px(rect.1 + rect.3 / 2.0))
                };
                dispatch_mouse_down(
                    window,
                    gpui_kit::MouseButton::Left,
                    center,
                    gpui_kit::Modifiers::none(),
                    cx,
                );
                window.render_frame(cx);
            })
            .unwrap();

            // The open_window task is detached on the foreground
            // executor; drive it to completion.
            cx.run_until_parked();
            assert_eq!(
                cx.windows().len(),
                windows_before + 1,
                "clicking fullscreen opens the fullscreen window"
            );

            // Issue #46 step 2: entering fullscreen activated play for
            // the placement ON THE BOARD (the fullscreen window shares
            // the same store, so both routers read this flag).
            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "router.board.json");
                let play_key = player::placement_key("router.board.json", "main");
                assert!(
                    view.read(cx)
                        .test_frame_view()
                        .borrow()
                        .is_play_active(&play_key),
                    "entering fullscreen activated play on the board"
                );
                // The board router's play gate is open: a wheel over the
                // board frame's inner scroller is captured by that
                // scroller now (not by the board pan).
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                let board_start = view
                    .read(cx)
                    .scroll_handle_read("router.board.json")
                    .expect("board handle")
                    .offset();
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(!result.propagate, "the board router consumes the gesture");
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "the board frame's inner scroller owns scroll now"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "the board must not move"
                );
            })
            .unwrap();
        }

        /// Issue #46 step 2: the fullscreen open NO-OPS (unknown
        /// placement, unknown board) must not activate play — the
        /// activation runs only when the open actually proceeds.
        #[gpui_kit::test]
        async fn fullscreen_open_noop_leaves_play_inactive_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("player-fullscreen-noop");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;
            let windows_before = cx.windows().len();

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "router.board.json");
                // Unknown placement id: no-op.
                view.update(cx, |v, vcx| {
                    v.open_frame_fullscreen("router.board.json", "nope", window, vcx)
                });
                // Unknown board path: no-op.
                view.update(cx, |v, vcx| {
                    v.open_frame_fullscreen("other.board.json", "main", window, vcx)
                });
                window.render_frame(cx);
                assert!(
                    !view
                        .read(cx)
                        .test_frame_view()
                        .borrow()
                        .is_play_active(&player::placement_key("router.board.json", "main")),
                    "no-op opens leave play inactive"
                );
            })
            .unwrap();

            cx.run_until_parked();
            assert_eq!(
                cx.windows().len(),
                windows_before,
                "no-op opens open no window"
            );
        }

        /// Read a router-fixture inner handle by node path.
        fn router_handle(
            view: &gpui_kit::Entity<CanvasView>,
            cx: &gpui_kit::App,
            generation: u64,
            node_path: &str,
        ) -> ScrollHandle {
            view.read(cx)
                .test_frame_scroll_handles()
                .borrow()
                .get(&router_scroll_key(generation, node_path))
                .map(|entry| entry.handle.clone())
                .unwrap_or_else(|| panic!("inner scroll handle retained for {node_path}"))
        }

        /// Clone one inner-scroll registry entry by key.
        fn frame_scroll_entry(
            view: &gpui_kit::Entity<CanvasView>,
            cx: &gpui_kit::App,
            key: &str,
        ) -> frame_plan::FrameScrollEntry {
            view.read(cx)
                .test_frame_scroll_handles()
                .borrow()
                .get(key)
                .cloned()
                .unwrap_or_else(|| panic!("inner scroll entry retained for {key}"))
        }

        /// SCREEN viewport bounds of one inner scroller.
        ///
        /// Since phase 3 the custom paint engine is the ONLY renderer:
        /// its prepaint publishes the scroller's screen viewport bounds
        /// and max offset into the entry's [`CustomScrollMetrics`], so
        /// the retained handle's own `bounds()`/`max_offset()` stay
        /// empty/stale (no native div prepaint runs anymore). Read the
        /// custom metrics when present, else fall back to the handle.
        fn scroller_viewport_bounds(
            entry: &frame_plan::FrameScrollEntry,
        ) -> Bounds<gpui_kit::Pixels> {
            match &entry.custom_metrics {
                Some(metrics) => *metrics.viewport.borrow(),
                None => entry.handle.bounds(),
            }
        }

        /// [`scroller_viewport_bounds`] for a router-fixture node path.
        fn router_bounds(
            view: &gpui_kit::Entity<CanvasView>,
            cx: &gpui_kit::App,
            generation: u64,
            node_path: &str,
        ) -> Bounds<gpui_kit::Pixels> {
            scroller_viewport_bounds(&frame_scroll_entry(
                view,
                cx,
                &router_scroll_key(generation, node_path),
            ))
        }

        /// Wave A2: an unmodified wheel over an inner frame scroller moves
        /// ONLY that scroller — the topmost hovered owner wins over the
        /// outer scroller and the board, and the event is consumed (no
        /// native handler runs, so no inner+outer double scroll).
        #[gpui_kit::test]
        async fn inner_scroller_owns_wheel_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-inner");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let outer = router_handle(&view, cx, generation, "root/outer");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                assert!(
                    inner_bounds.size.height.as_f32() > 0.0,
                    "inner scroller bounds resolved"
                );
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert!(!result.propagate, "routed scroll is consumed");
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "the inner scroller owns the gesture"
                );
                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(0.0)),
                    "the outer scroller must not also scroll (no double scroll)"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "the board must not move"
                );
            })
            .unwrap();
        }

        /// Wave A2: over the outer scroller's region that the nested inner
        /// scroller does not cover, the outer scroller owns the gesture.
        #[gpui_kit::test]
        async fn outer_scroller_owns_wheel_over_outer_only_region_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("router-outer");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let outer = router_handle(&view, cx, generation, "root/outer");
                let outer_bounds = router_bounds(&view, cx, generation, "root/outer");
                // Inside the outer viewport (200 tall) but below the inner
                // viewport (100 tall): only the outer scroller contains it.
                let at = point(
                    px(outer_bounds.origin.x.as_f32() + 100.0),
                    px(outer_bounds.origin.y.as_f32() + 150.0),
                );
                assert!(
                    !router_bounds(&view, cx, generation, "root/outer/inner").contains(&at),
                    "precondition: point is outside the inner scroller"
                );

                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(-30.0)),
                    "the outer scroller owns the gesture"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(0.0)),
                    "the inner scroller must not move"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "the board must not move"
                );
            })
            .unwrap();
        }

        /// Zero-range rule: a wheel over a ZERO-RANGE inner scroller (its
        /// content fits its viewport, so its effective max offset is 0)
        /// must NOT be consumed by it — the gesture falls through to the
        /// next candidate, the outer scrollable ancestor, which scrolls.
        #[gpui_kit::test]
        async fn zero_range_inner_falls_through_to_outer_scroller_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("router-zero-range-outer");
            write_zero_range_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let flat = router_handle(&view, cx, generation, "root/outer/flat");
                let outer = router_handle(&view, cx, generation, "root/outer");
                // Precondition: `flat` really has zero range on y, and
                // `outer` has a real one.
                let flat_entry = frame_scroll_entry(
                    &view,
                    cx,
                    &router_scroll_key(generation, "root/outer/flat"),
                );
                assert_eq!(
                    flat_entry.effective_max_offset().y,
                    px(0.0),
                    "precondition: flat is a zero-range scroller"
                );
                let outer_entry =
                    frame_scroll_entry(&view, cx, &router_scroll_key(generation, "root/outer"));
                assert!(
                    outer_entry.effective_max_offset().y > px(0.0),
                    "precondition: outer has a real range"
                );
                let flat_bounds = router_bounds(&view, cx, generation, "root/outer/flat");
                let at = point(
                    px(flat_bounds.origin.x.as_f32() + flat_bounds.size.width.as_f32() / 2.0),
                    px(flat_bounds.origin.y.as_f32() + flat_bounds.size.height.as_f32() / 2.0),
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert!(!result.propagate, "routed scroll is consumed");
                assert_eq!(
                    flat.offset(),
                    point(px(0.0), px(0.0)),
                    "the zero-range scroller must not move (it cannot)"
                );
                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(-30.0)),
                    "the gesture falls through to the outer scrollable ancestor"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "the board must not move"
                );
            })
            .unwrap();
        }

        /// Zero-range rule: a wheel over a zero-range scroller with NO
        /// scrollable ancestor pans the BOARD — the zero-range owner must
        /// not swallow the gesture.
        #[gpui_kit::test]
        async fn zero_range_scroller_without_ancestor_pans_board_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("router-zero-range-board");
            write_zero_range_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                // Issue #42: activate play so the ZERO-RANGE rule (not
                // the play gate) is what makes the board pan here.
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let flat = router_handle(&view, cx, generation, "root/flat-standalone");
                let flat_entry = frame_scroll_entry(
                    &view,
                    cx,
                    &router_scroll_key(generation, "root/flat-standalone"),
                );
                assert_eq!(
                    flat_entry.effective_max_offset().y,
                    px(0.0),
                    "precondition: flat-standalone is a zero-range scroller"
                );
                let flat_bounds = router_bounds(&view, cx, generation, "root/flat-standalone");
                let at = point(
                    px(flat_bounds.origin.x.as_f32() + flat_bounds.size.width.as_f32() / 2.0),
                    px(flat_bounds.origin.y.as_f32() + flat_bounds.size.height.as_f32() / 2.0),
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert!(!result.propagate, "the board-owned scroll is consumed");
                assert_eq!(
                    flat.offset(),
                    point(px(0.0), px(0.0)),
                    "the zero-range scroller must not move"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    point(board_start.x, board_start.y + px(-30.0)),
                    "the board pans where a zero-range scroller sits"
                );
            })
            .unwrap();
        }

        /// Zero-range rule, positive side: a wheel over a scroller with a
        /// REAL range still scrolls that scroller (topmost-wins and the
        /// latch are unchanged for ranged owners).
        #[gpui_kit::test]
        async fn ranged_scroller_still_owns_wheel_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-ranged-still-owns");
            write_zero_range_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let tall = router_handle(&view, cx, generation, "root/tall");
                let outer = router_handle(&view, cx, generation, "root/outer");
                let tall_entry =
                    frame_scroll_entry(&view, cx, &router_scroll_key(generation, "root/tall"));
                assert!(
                    tall_entry.effective_max_offset().y > px(0.0),
                    "precondition: tall has a real range"
                );
                let tall_bounds = router_bounds(&view, cx, generation, "root/tall");
                let at = point(
                    px(tall_bounds.origin.x.as_f32() + tall_bounds.size.width.as_f32() / 2.0),
                    px(tall_bounds.origin.y.as_f32() + tall_bounds.size.height.as_f32() / 2.0),
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert!(!result.propagate, "routed scroll is consumed");
                assert_eq!(
                    tall.offset(),
                    point(px(0.0), px(-30.0)),
                    "the ranged scroller owns the gesture"
                );
                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(0.0)),
                    "no double scroll on the outer scroller"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "the board must not move"
                );
            })
            .unwrap();
        }

        /// Catalog content scroll proof: the `.content` node (scroll
        /// vertical, fixed 1080 width) must have a CONSTRAINED viewport —
        /// the fixture gives `main` and `content` height fill (CSS
        /// `.content { flex: 1 }` inside the `.main` flex column), so the
        /// effective max offset on y is positive. Without the fixture fix
        /// the node declares no height, hugs its (tall) content, and the
        /// scroll range is zero — this test fails there and passes with
        /// the fix.
        #[gpui_kit::test]
        async fn catalog_content_scroller_has_positive_vertical_range_production(
            cx: &mut TestAppContext,
        ) {
            let dir =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/component_catalog_proto");
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "catalog.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let prefix = frame_plan::placement_id_prefix(
                    generation,
                    "catalog.board.json",
                    "catalog-desktop",
                );
                let element_id = frame_plan::namespaced_element_id(&prefix, "root/main/content");
                let key = frame_plan::scroll_registry_key(&element_id);
                let entry = frame_scroll_entry(&view, cx, &key);
                let max = entry.effective_max_offset();
                assert!(
                    max.y.as_f32() > 0.0,
                    "the catalog content scroller must have a positive vertical \
                     range (height fill constrains the viewport), got max offset {max:?}"
                );
            })
            .unwrap();
        }

        /// Catalog table horizontal scroll proof: each of the four table
        /// wraps (scroll horizontal) must have a POSITIVE effective max
        /// offset on x — the fixture gives the head and row cells explicit
        /// per-column widths and the wrap `align: start`, so the rows hug a
        /// content width wider than the viewport and the horizontal
        /// scrollbar engages. Before the fix the rows were cross-axis
        /// stretched to the viewport and the range was zero.
        #[gpui_kit::test]
        async fn catalog_table_scrollers_have_positive_horizontal_range_production(
            cx: &mut TestAppContext,
        ) {
            let dir =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/component_catalog_proto");
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "catalog.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let prefix = frame_plan::placement_id_prefix(
                    generation,
                    "catalog.board.json",
                    "catalog-desktop",
                );
                for node_path in [
                    "root/main/content/sec-tables/d-members/d-members-body/t",
                    "root/main/content/sec-tables/d-orders/d-orders-body/d-orders-t",
                    "root/main/content/sec-tables/d-invoices/d-invoices-body/d-invoices-t",
                    "root/main/content/sec-tables/d-products/d-products-body/d-products-t",
                ] {
                    let element_id = frame_plan::namespaced_element_id(&prefix, node_path);
                    let key = frame_plan::scroll_registry_key(&element_id);
                    let entry = frame_scroll_entry(&view, cx, &key);
                    let max = entry.effective_max_offset();
                    assert!(
                        max.x.as_f32() > 0.0,
                        "table scroller {node_path} must have a positive horizontal \
                         range (explicit column widths exceed the viewport), got {max:?}"
                    );
                }
            })
            .unwrap();
        }

        /// Catalog codeblock horizontal scroll proof: the `pre` wrap
        /// (scroll horizontal) must have a POSITIVE effective max offset
        /// on x — the fixture sets `wrap: "nowrap"` on the code text, so
        /// the text measures and reports its full unwrapped width (wider
        /// than the viewport) instead of wrapping, and the horizontal
        /// scrollbar engages. Before the `text.wrap` prop existed the
        /// code text always wrapped and the range was zero (the README
        /// open point this test closes).
        #[gpui_kit::test]
        async fn catalog_codeblock_scroller_has_positive_horizontal_range_production(
            cx: &mut TestAppContext,
        ) {
            let dir =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/component_catalog_proto");
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                settle_board(window, cx, &view, "catalog.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let prefix = frame_plan::placement_id_prefix(
                    generation,
                    "catalog.board.json",
                    "catalog-desktop",
                );
                let node_path = "root/main/content/sec-typography/d-code/d-code-body/pre";
                let element_id = frame_plan::namespaced_element_id(&prefix, node_path);
                let key = frame_plan::scroll_registry_key(&element_id);
                let entry = frame_scroll_entry(&view, cx, &key);
                let max = entry.effective_max_offset();
                assert!(
                    max.x.as_f32() > 0.0,
                    "codeblock scroller {node_path} must have a positive horizontal \
                     range (nowrap code text exceeds the viewport), got {max:?}"
                );
            })
            .unwrap();
        }

        /// Wave A2: over non-scrolling frame content (the `plain` container,
        /// inside the frame but outside every scroller) the BOARD owns the
        /// gesture.
        #[gpui_kit::test]
        async fn board_owns_wheel_over_non_scrolling_frame_content_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("router-plain");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let outer = router_handle(&view, cx, generation, "root/outer");
                let outer_bounds = router_bounds(&view, cx, generation, "root/outer");
                // The `plain` container sits at frame y 200..260, below the
                // outer scroller viewport (200 tall): inside the frame root
                // (non-scrolling content) but outside every scroller.
                let at = point(
                    px(outer_bounds.origin.x.as_f32() + 100.0),
                    px(outer_bounds.origin.y.as_f32() + 230.0),
                );

                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    point(board_start.x, board_start.y + px(-30.0)),
                    "the board owns the gesture over non-scrolling frame content"
                );
                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(0.0)),
                    "the outer scroller must not move"
                );
                assert_eq!(
                    router_handle(&view, cx, generation, "root/outer/inner").offset(),
                    point(px(0.0), px(0.0)),
                    "the inner scroller must not move"
                );
            })
            .unwrap();
        }

        /// Wave A2: over board background (inside the board viewport but
        /// outside the frame placement) the board owns the gesture.
        #[gpui_kit::test]
        async fn board_owns_wheel_over_board_background_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-background");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                let board_start = settle_board(window, cx, &view, "router.board.json");
                // A point over board background: inside the board viewport
                // but outside the frame placement, from the live geometry.
                let at = board_background_point(&view, cx, "router.board.json");

                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    point(board_start.x, board_start.y + px(-30.0)),
                    "the board owns the gesture over board background"
                );
            })
            .unwrap();
        }

        /// Transversal board pan: a diagonal trackpad scroll (both delta
        /// components non-zero) over a board-owned region moves the board
        /// on BOTH axes concurrently by the full delta components, clamped
        /// per axis — one axis may sit at its limit while the other keeps
        /// moving. Inner scrollers are unchanged: a diagonal event over an
        /// inner scroller still delivers only its native per-axis delta.
        #[gpui_kit::test]
        async fn board_trackpad_pan_is_transversal_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-transversal");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let board = view
                    .read(cx)
                    .scroll_handle_read("router.board.json")
                    .expect("board handle");

                // --- Inner scrollers keep the native per-axis distribution
                // (unchanged by the transversal board policy). This runs
                // FIRST, while the content is still at its initial position.
                // ---
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let outer = router_handle(&view, cx, generation, "root/outer");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let inner_at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                // Vertical-primary diagonal (|dy| > |dx|) so the ScrollY
                // inner scroller owns the gesture.
                let result_inner = dispatch_scroll(
                    window,
                    inner_at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(10.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(!result_inner.propagate, "inner-owned scroll is consumed");
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "inner scroller receives ONLY its native per-axis delta: the x component is dropped"
                );
                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(0.0)),
                    "the outer scroller must not move"
                );
                assert_eq!(
                    board.offset(),
                    board_start,
                    "the board must not move for an inner-owned gesture"
                );

                // End the inner gesture: a zero-delta ScrollEvent clears the
                // gesture-start latch, so the board dispatches below are
                // FRESH gestures with fresh hit-testing.
                dispatch_scroll(
                    window,
                    inner_at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                    cx,
                );
                window.render_frame(cx);

                // --- Transversal board pan over board background (inside
                // the board viewport, outside the frame placement). ---
                let mut at = board_background_point(&view, cx, "router.board.json");
                let max = board.max_offset();
                let (dx, dy) = (-40.0f32, -30.0f32);
                // Precondition: two full diagonal steps fit before either
                // axis clamps, so the exact full-delta assertions hold.
                assert!(
                    board_start.x.as_f32() + 2.0 * dx >= -max.x.as_f32()
                        && board_start.y.as_f32() + 2.0 * dy >= -max.y.as_f32(),
                    "precondition: room for two full diagonal steps before clamping"
                );

                // First diagonal event: BOTH axes move by the full components.
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(dx), px(dy))),
                    cx,
                );
                window.render_frame(cx);
                assert!(!result.propagate, "board-owned scroll is consumed");
                let off1 = board.offset();
                assert_eq!(
                    off1,
                    point(board_start.x + px(dx), board_start.y + px(dy)),
                    "transversal pan: both axes move by the full delta components"
                );

                // Second diagonal event of the same gesture: both axes
                // advance again by the full components.
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(dx), px(dy))),
                    cx,
                );
                window.render_frame(cx);
                let off2 = board.offset();
                assert_eq!(
                    off2,
                    point(off1.x + px(dx), off1.y + px(dy)),
                    "both axes advance again by the full delta components"
                );

                // Clamp sub-case: x at its limit while y still moves. Place
                // x 10px above its negative limit, then dispatch the same
                // diagonal: x clamps at -max.x (moving only 10px of the
                // 40px delta) while y moves the full dy.
                let max_now = board.max_offset();
                view.update(cx, |v, cx| {
                    let h = v.scroll_handle_for("router.board.json");
                    h.set_offset(point(px(-max_now.x.as_f32() + 10.0), off2.y));
                    cx.notify();
                });
                window.render_frame(cx);
                // The offset jump moved the placements on screen: recompute
                // a board-background point from the republished geometry.
                at = board_background_point(&view, cx, "router.board.json");
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(dx), px(dy))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(
                    board.offset(),
                    point(px(-max_now.x.as_f32()), off2.y + px(dy)),
                    "x clamps at its limit while y still moves by the full delta"
                );
            })
            .unwrap();
        }

        /// Wave A2: outside the board viewport (app chrome) there is no
        /// owner: the event propagates and nothing scrolls or zooms.
        #[gpui_kit::test]
        async fn outside_board_viewport_propagates_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-chrome");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let board_bounds = scroll_bounds(&view, cx, "router.board.json");
                // Title bar area: above the scroll viewport.
                let at = point(
                    px(board_bounds.origin.x.as_f32() + 50.0),
                    px(board_bounds.origin.y.as_f32() - 20.0),
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert!(result.propagate, "chrome scroll propagates untouched");
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "nothing scrolls over chrome"
                );
            })
            .unwrap();
        }

        /// Wave A2: at an inner scroller's limit the gesture stays with the
        /// inner scroller (clamped) and the board does NOT move — no
        /// inner-edge chaining to the board.
        #[gpui_kit::test]
        async fn inner_at_limit_leaves_board_unchanged_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-limit");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                // Drive the inner scroller to its limit (max_offset.y = 60).
                inner.set_offset(point(px(0.0), px(-60.0)));
                view.update(cx, |_v, cx| cx.notify());
                window.render_frame(cx);
                assert_eq!(inner.offset(), point(px(0.0), px(-60.0)));

                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                // Scroll further down (negative delta.y): the inner scroller
                // is already at its limit and clamps; the board must not move.
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                // The gesture must actually be routed to (and consumed by)
                // the inner scroller — otherwise the offset assertions below
                // would pass vacuously with the point missing every owner.
                assert!(
                    !result.propagate,
                    "the inner scroller owns the gesture even at its limit"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-60.0)),
                    "the inner scroller clamps at its limit"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "no inner-edge chaining: the board must not move at the inner limit"
                );
            })
            .unwrap();
        }

        /// Wave A2: Ctrl+wheel over an inner scroller keeps board zoom
        /// precedence — the board zooms and the inner scroller does not
        /// scroll.
        #[gpui_kit::test]
        async fn ctrl_wheel_over_inner_zooms_board_only_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-zoom");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                let scale_before = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("router.board.json")
                    .scale();

                let ctrl = gpui_kit::Modifiers {
                    control: true,
                    ..Default::default()
                };
                let result = dispatch_scroll(
                    window,
                    at,
                    ctrl,
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-36.0))),
                    cx,
                );
                window.render_frame(cx);

                assert!(!result.propagate, "Ctrl+wheel is consumed for zoom");
                let scale_after = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("router.board.json")
                    .scale();
                assert!(
                    scale_after > scale_before,
                    "Ctrl+wheel over an inner scroller still zooms the board"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(0.0)),
                    "the inner scroller must not scroll during zoom"
                );
            })
            .unwrap();
        }

        /// Wave A2: registry entries of INACTIVE boards keep stale hitbox
        /// state; owner hit-testing must consider only the active board's
        /// entries. Both boards of the shared-boards fixture render the
        /// same frame at the same position, so after switching to board B,
        /// board A's retained hitbox is from an older frame — its id is
        /// not part of the current frame's hit test at all — and the
        /// board-path filter keeps it out regardless. Without either
        /// guard, board A's entry could win hit-testing and board A's
        /// handle would scroll instead of board B's.
        #[gpui_kit::test]
        async fn inactive_board_stale_bounds_cannot_win_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-stale");
            write_shared_placement_project(&dir);
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                window.render_frame(cx);
                window.render_frame(cx);
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let key_a = inner_scroll_key(generation, "a.board.json", "shared");
                let handle_a = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&key_a)
                    .map(|entry| entry.handle.clone())
                    .expect("board A inner handle retained");

                // Switch to board B: board A's entry stays in the registry
                // with its stale bounds.
                view.update(cx, |v, cx| v.select_board(1, cx));
                window.render_frame(cx);
                window.render_frame(cx);
                let key_b = inner_scroll_key(generation, "b.board.json", "shared");
                let handle_b = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&key_b)
                    .map(|entry| entry.handle.clone())
                    .expect("board B inner handle retained");
                let bounds_a = scroller_viewport_bounds(&frame_scroll_entry(&view, cx, &key_a));
                let bounds_b = scroller_viewport_bounds(&frame_scroll_entry(&view, cx, &key_b));
                assert_eq!(
                    bounds_a, bounds_b,
                    "precondition: stale and live bounds are identical (same frame/placement)"
                );

                let bounds = bounds_b;
                let at = point(
                    px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0),
                    px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
                );
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);

                assert_eq!(
                    handle_b.offset(),
                    point(px(0.0), px(-30.0)),
                    "the ACTIVE board's inner scroller owns the gesture"
                );
                assert_eq!(
                    handle_a.offset(),
                    point(px(0.0), px(0.0)),
                    "the INACTIVE board's stale entry must not win hit-testing"
                );
            })
            .unwrap();
        }

        /// Wave A2: after a successful project open (generation bump +
        /// registry reset), the router operates on the fresh handles.
        #[gpui_kit::test]
        async fn router_works_after_project_reopen_reset_production(cx: &mut TestAppContext) {
            let dir_a = super::temp_dir("router-reopen-a");
            write_shared_placement_project(&dir_a);
            let dir_b = super::temp_dir("router-reopen-b");
            write_shared_placement_project(&dir_b);
            let (window_handle, view) = open_project_dir(cx, dir_a).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                window.render_frame(cx);
                window.render_frame(cx);
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let key = inner_scroll_key(generation, "a.board.json", "shared");
                let handle = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&key)
                    .map(|entry| entry.handle.clone())
                    .expect("inner handle retained");
                let bounds = scroller_viewport_bounds(&frame_scroll_entry(&view, cx, &key));
                let at = point(
                    px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0),
                    px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0),
                );
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(
                    handle.offset(),
                    point(px(0.0), px(-30.0)),
                    "router scrolls the inner scroller before reopen"
                );

                // Successful reopen of a different project with the same ids.
                let result = try_open_project(&dir_b);
                view.update(cx, |v, cx| {
                    assert!(
                        v.apply_open_result(&dir_b, window, cx, result),
                        "project stored"
                    );
                });
                window.render_frame(cx);
                window.render_frame(cx);
                // Issue #42: the reopen creates a fresh project state
                // (play inactive again) — reactivate play for the router
                // assertions below.
                activate_play_all(&view, cx);

                let new_generation = view.read(cx).active_project_state().unwrap().generation;
                let new_key = inner_scroll_key(new_generation, "a.board.json", "shared");
                let new_handle = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&new_key)
                    .map(|entry| entry.handle.clone())
                    .expect("fresh inner handle after reopen");
                assert_eq!(
                    new_handle.offset(),
                    point(px(0.0), px(0.0)),
                    "the reopened project starts at offset zero"
                );
                let new_bounds = scroller_viewport_bounds(&frame_scroll_entry(&view, cx, &new_key));
                let at = point(
                    px(new_bounds.origin.x.as_f32() + new_bounds.size.width.as_f32() / 2.0),
                    px(new_bounds.origin.y.as_f32() + new_bounds.size.height.as_f32() / 2.0),
                );
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(
                    new_handle.offset(),
                    point(px(0.0), px(-30.0)),
                    "the router scrolls the fresh handle after the reset"
                );
            })
            .unwrap();
        }

        /// Write a temp project for the Wave A2 ancestor-clipping
        /// regression test. The frame viewport is only 300 tall and the
        /// frame root clips (page layout, scroll none), so the scroller
        /// `late` (content y 250..450) is visible only in y 250..300; its
        /// bounds extend to y 450, deep into the clipped-away region. A
        /// second placement far below makes the board itself scrollable.
        fn write_clipped_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": { "id": "clip-project", "name": "Clip", "author": "test", "created": "2026-12-19", "updated": "2026-12-19" },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["clip.board.json"],
    "frames": ["clip.frame.json"],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{ "Theme": { "name": "brand", "mode": "light",
  "groups": { "color": { "$type": "color", "tokens": {
    "surface": { "$value": "#ffffff" },
    "canvas": { "$value": "#f0f0f2" },
    "on-surface": { "$value": "#1a1a1a" }
  } } } } }"##,
            );
            write(
                dir,
                "clip.board.json",
                r##"{
  "Board": {
    "meta": { "id": "clip", "title": "Clip" },
    "parent": { "project": "clip-project" },
    "layout": "absolute",
    "frames": [
      { "id": "top", "frame": "clip.frame.json", "position": { "x": 0, "y": 0 } },
      { "id": "bottom", "frame": "clip.frame.json", "position": { "x": 0, "y": 1200 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "clip.frame.json",
                r##"{
  "Frame": {
    "id": "clip",
    "title": "Clip",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 600, "height": 300 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "children": [
        { "id": "spacer", "type": "container",
          "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 250 } } } },
        {
          "id": "late",
          "type": "container",
          "props": { "container": {
            "scroll": "vertical",
            "width": { "mode": "fill" },
            "height": { "mode": "fixed", "value": 200 }
          } },
          "children": [
            { "id": "late-row-1", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 200 } } } },
            { "id": "late-row-2", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 200 } } } }
          ]
        }
      ]
    }
  }
}"##,
            );
        }

        /// Write a temp project for the Wave A2 z-order regression test.
        /// Two placements of the same scroller frame overlap; `z-top` is
        /// later in the board's frames array and therefore paints on top.
        /// The placement ids are chosen so that a lexicographic key
        /// tie-break would pick the BOTTOM placement (`a-bottom`), making
        /// the test fail under bounds/key-based owner selection.
        fn write_overlap_project(dir: &Path) {
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": { "id": "overlap-project", "name": "Overlap", "author": "test", "created": "2026-12-19", "updated": "2026-12-19" },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["overlap.board.json"],
    "frames": ["over.frame.json"],
    "themes": ["brand.theme.json"]
  }
}"##,
            );
            write(
                dir,
                "brand.theme.json",
                r##"{ "Theme": { "name": "brand", "mode": "light",
  "groups": { "color": { "$type": "color", "tokens": {
    "surface": { "$value": "#ffffff" },
    "canvas": { "$value": "#f0f0f2" },
    "on-surface": { "$value": "#1a1a1a" }
  } } } } }"##,
            );
            write(
                dir,
                "overlap.board.json",
                r##"{
  "Board": {
    "meta": { "id": "overlap", "title": "Overlap" },
    "parent": { "project": "overlap-project" },
    "layout": "absolute",
    "frames": [
      { "id": "a-bottom", "frame": "over.frame.json", "position": { "x": 0, "y": 0 } },
      { "id": "z-top", "frame": "over.frame.json", "position": { "x": 100, "y": 100 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "over.frame.json",
                r##"{
  "Frame": {
    "id": "over",
    "title": "Over",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 600, "height": 900 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "children": [
        {
          "id": "s",
          "type": "container",
          "props": { "container": {
            "scroll": "vertical",
            "width": { "mode": "fill" },
            "height": { "mode": "fixed", "value": 900 }
          } },
          "children": [
            { "id": "s-row-1", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 600 } } } },
            { "id": "s-row-2", "type": "container",
              "props": { "container": { "width": { "mode": "fill" }, "height": { "mode": "fixed", "value": 600 } } } }
          ]
        }
      ]
    }
  }
}"##,
            );
        }

        /// Wave A2 regression: a scroller whose bounds extend into an
        /// ancestor's clipped-away region must NOT capture a point there.
        /// The point is inside the scroller's raw bounds but outside its
        /// visible region (bounds ∩ ancestor clip masks), so the board
        /// owns the gesture. Under bounds-only selection the scroller
        /// would wrongly win.
        #[gpui_kit::test]
        async fn clipped_scroller_cannot_capture_board_point_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-clipped");
            write_clipped_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "clip.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let prefix = frame_plan::placement_id_prefix(generation, "clip.board.json", "top");
                let key = frame_plan::scroll_registry_key(&frame_plan::namespaced_element_id(
                    &prefix,
                    "root/late",
                ));
                let late = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&key)
                    .map(|entry| entry.handle.clone())
                    .expect("late scroller handle retained");
                let board_origin = scroll_bounds(&view, cx, "clip.board.json").origin;
                let frame_x = board_origin.x.as_f32();
                let frame_y = board_origin.y.as_f32();
                let late_bounds = scroller_viewport_bounds(&frame_scroll_entry(&view, cx, &key));
                // The scroller sits at frame y 250..450; the frame root
                // clips at y 300, so only 250..300 is visible.
                assert!(
                    late_bounds.origin.y.as_f32() > frame_y + 200.0,
                    "precondition: scroller starts below the spacer"
                );

                // Positive control: inside the visible part of the
                // scroller the scroller owns the gesture.
                let visible_point = point(px(frame_x + 300.0), px(frame_y + 270.0));
                let result_visible = dispatch_scroll(
                    window,
                    visible_point,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !result_visible.propagate,
                    "the router consumes the scroll over the visible region"
                );
                assert_eq!(
                    late.offset(),
                    point(px(0.0), px(-30.0)),
                    "the scroller owns the gesture over its visible region"
                );

                // End the positive-control gesture: a zero-delta
                // ScrollEvent takes handle_scroll_capture's zero-delta
                // path, which clears the gesture-start latch, so the
                // clipped-point dispatch below is a FRESH gesture with
                // fresh hit-testing — not the latched scroller owner from
                // the positive control.
                dispatch_scroll(
                    window,
                    visible_point,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                    cx,
                );
                window.render_frame(cx);

                // Regression: inside the scroller's raw bounds but in the
                // ancestor-clipped-away region (frame y 350 > clip 300).
                // The board must own the gesture; the scroller must not
                // move.
                let clipped_point = point(px(frame_x + 300.0), px(frame_y + 350.0));
                assert!(
                    late_bounds.contains(&clipped_point),
                    "precondition: point is inside the scroller's raw bounds"
                );
                let result_clipped = dispatch_scroll(
                    window,
                    clipped_point,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !result_clipped.propagate,
                    "the router consumes the scroll over the clipped region (board-owned)"
                );
                assert_eq!(
                    late.offset(),
                    point(px(0.0), px(-30.0)),
                    "the clipped-away scroller must not capture the point"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("clip.board.json")
                        .expect("board handle")
                        .offset(),
                    point(board_start.x, board_start.y + px(-30.0)),
                    "the board owns the gesture over the clipped region"
                );
            })
            .unwrap();
        }

        /// Wave A2 regression: with two overlapping scrollers, the
        /// topmost (latest painted) placement owns the gesture in the
        /// overlap, regardless of registry key order. Under bounds/area
        /// selection with a lexicographic tie-break, `a-bottom` would win
        /// and this test would fail.
        #[gpui_kit::test]
        async fn overlapping_scrollers_topmost_wins_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-overlap");
            write_overlap_project(&dir);
            let (window_handle, view) = open_project_dir(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "overlap.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let key_for = |placement: &str| {
                    let prefix = frame_plan::placement_id_prefix(
                        generation,
                        "overlap.board.json",
                        placement,
                    );
                    frame_plan::scroll_registry_key(&frame_plan::namespaced_element_id(
                        &prefix, "root/s",
                    ))
                };
                let handle_of = |key: &str| {
                    view.read(cx)
                        .test_frame_scroll_handles()
                        .borrow()
                        .get(key)
                        .map(|entry| entry.handle.clone())
                        .expect("scroller handle retained")
                };
                let key_bottom = key_for("a-bottom");
                let key_top = key_for("z-top");
                let bottom = handle_of(&key_bottom);
                let top = handle_of(&key_top);
                let bottom_bounds =
                    scroller_viewport_bounds(&frame_scroll_entry(&view, cx, &key_bottom));
                let top_bounds = scroller_viewport_bounds(&frame_scroll_entry(&view, cx, &key_top));
                // Center of the overlap of the two scroller viewports.
                let left = bottom_bounds
                    .origin
                    .x
                    .as_f32()
                    .max(top_bounds.origin.x.as_f32());
                let top_y = bottom_bounds
                    .origin
                    .y
                    .as_f32()
                    .max(top_bounds.origin.y.as_f32());
                let right = (bottom_bounds.origin.x.as_f32() + bottom_bounds.size.width.as_f32())
                    .min(top_bounds.origin.x.as_f32() + top_bounds.size.width.as_f32());
                let bottom_y = (bottom_bounds.origin.y.as_f32()
                    + bottom_bounds.size.height.as_f32())
                .min(top_bounds.origin.y.as_f32() + top_bounds.size.height.as_f32());
                assert!(
                    right > left && bottom_y > top_y,
                    "precondition: overlap exists"
                );
                let at = point(px((left + right) / 2.0), px((top_y + bottom_y) / 2.0));
                assert!(
                    bottom_bounds.contains(&at) && top_bounds.contains(&at),
                    "precondition: point is inside both scrollers' bounds"
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !result.propagate,
                    "the router consumes the scroll over the overlap"
                );

                assert_eq!(
                    top.offset(),
                    point(px(0.0), px(-30.0)),
                    "the topmost (later painted) scroller owns the overlap"
                );
                assert_eq!(
                    bottom.offset(),
                    point(px(0.0), px(0.0)),
                    "the lower scroller must not move"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("overlap.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "the board must not move"
                );
            })
            .unwrap();
        }

        /// Wave A2 lifecycle proof: the registry entry's shared hitbox
        /// state is refreshed on EVERY prepaint, so after several
        /// consecutive frames of the same board the entry holds the
        /// CURRENT frame's hitbox (never a stale first-frame one), and
        /// dispatching a scroll still routes to the intended owner.
        /// (Before the shared-state fix, this exact path left the entry
        /// holding the first frame's hitbox id, which is absent from the
        /// current frame's hit test, and the router selected nothing.)
        #[gpui_kit::test]
        async fn owner_hitbox_refreshed_every_frame_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("router-lifecycle");
            write_router_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                activate_play_all(&view, cx);
                let board_start = settle_board(window, cx, &view, "router.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let key = router_scroll_key(generation, "root/outer/inner");
                // Frame N: record the registered hitbox id and sequence.
                window.render_frame(cx);
                let (id_n, seq_n) = {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    let entry = registry.get(&key).expect("inner scroll entry retained");
                    let state = entry.owner.borrow();
                    (
                        state.hitbox.as_ref().map(|hitbox| hitbox.id),
                        state.sequence,
                    )
                };
                // Frame N+1: same board, same owner — prepaint must
                // refresh the shared state with the new frame's hitbox.
                window.render_frame(cx);
                let (id_n1, seq_n1) = {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    let entry = registry.get(&key).expect("inner scroll entry retained");
                    let state = entry.owner.borrow();
                    (
                        state.hitbox.as_ref().map(|hitbox| hitbox.id),
                        state.sequence,
                    )
                };
                let id_n = id_n.expect("hitbox registered after first frame");
                let id_n1 = id_n1.expect("hitbox registered after second frame");
                assert_ne!(
                    id_n, id_n1,
                    "each prepaint registers a fresh hitbox; the entry must not hold a stale first-frame hitbox"
                );
                assert!(
                    seq_n1 > seq_n,
                    "the paint-order sequence advances every prepaint"
                );

                // Dispatch after several consecutive frames: the CURRENT
                // frame's hitbox must route to the intended owner.
                let inner = router_handle(&view, cx, generation, "root/outer/inner");
                let inner_bounds = router_bounds(&view, cx, generation, "root/outer/inner");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !result.propagate,
                    "the router consumes the scroll after multiple frames"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "the current frame's hitbox routes to the inner scroller"
                );
                assert_eq!(
                    view.read(cx)
                        .scroll_handle_read("router.board.json")
                        .expect("board handle")
                        .offset(),
                    board_start,
                    "the board must not move"
                );
            })
            .unwrap();
        }

        /// Issue #59 driver-window proof of the placement-culling
        /// lifecycle through the PRODUCTION render path:
        ///
        /// 1. offset_initialized guard: the FIRST render of a board
        ///    builds every placement (no culling viewport before the
        ///    board offset initialization completes) — the offscreen
        ///    `far` placement's scroll entry exists with a live hitbox
        ///    after one render;
        /// 2. once initialized, the production render culls the
        ///    offscreen placement: its registry entry and retained
        ///    inner offset survive, but its owner hitbox is
        ///    invalidated;
        /// 3. fresh wheel hit-testing can no longer select or move the
        ///    culled inner scroller;
        /// 4. scrolling the placement back into view re-registers a
        ///    fresh live hitbox and preserves the retained offset.
        #[gpui_kit::test]
        async fn culled_placement_hitbox_lifecycle_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("cull-lifecycle");
            write_culling_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                // `home.board.json` is the initially active board, so
                // the culling board's first render happens only now,
                // under test control.
                view.update(cx, |v, cx| v.select_board(1, cx));
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let main_key = cull_scroll_key(generation, "main");
                let far_key = cull_scroll_key(generation, "far");

                // Frame 1 of the culling board: the board offset is not
                // initialized yet, so the production render must build
                // EVERY placement (the offset_initialized guard) —
                // including the offscreen `far` placement.
                window.render_frame(cx);
                {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    let far = registry
                        .get(&far_key)
                        .expect("far entry built on the first render");
                    assert!(
                        far.owner.borrow().is_live(),
                        "far hitbox registered before offset initialization"
                    );
                    assert!(
                        registry.contains_key(&main_key),
                        "main entry built on the first render"
                    );
                }

                // Frame 2: the offset initialized at frame 1's
                // prepaint, so the production render now culls the
                // offscreen `far` placement and invalidates its
                // hitbox, while the visible `main` placement keeps its
                // live hitbox.
                window.render_frame(cx);
                {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    let far = registry
                        .get(&far_key)
                        .expect("far entry retained after culling");
                    assert!(
                        !far.owner.borrow().is_live(),
                        "culled far hitbox invalidated"
                    );
                    let main = registry.get(&main_key).expect("main entry retained");
                    assert!(
                        main.owner.borrow().is_live(),
                        "visible main hitbox stays live"
                    );
                }

                let board_start = settle_board(window, cx, &view, "cull.board.json");
                activate_play_all(&view, cx);

                // A real visible inner scroller with a live hitbox:
                // scroll it through the production router so it holds
                // a retained offset.
                let entry = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&main_key)
                    .expect("main inner entry")
                    .clone();
                let inner = entry.handle.clone();
                let inner_bounds = scroller_viewport_bounds(&entry);
                assert!(
                    inner_bounds.size.height.as_f32() > 0.0,
                    "inner scroller bounds resolved"
                );
                assert!(entry.owner.borrow().is_live(), "inner hitbox live");
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert!(!result.propagate, "routed inner scroll is consumed");
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "the inner scroller owns the gesture"
                );

                // End the gesture: a zero-delta event clears the latch,
                // so the next wheel is a FRESH hit-testing event.
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                    cx,
                );

                // Cull `main` through the production render path: scroll
                // the board to its bottom limit (the offset is test
                // setup; the cull itself happens in the render).
                let board = view
                    .read(cx)
                    .scroll_handle_read("cull.board.json")
                    .expect("board handle");
                let max = board.max_offset();
                assert!(max.y.as_f32() > 0.0, "board has a vertical scroll range");
                view.update(cx, |v, cx| {
                    v.scroll_handle_for("cull.board.json")
                        .set_offset(point(px(board_start.x.as_f32()), px(-max.y.as_f32())));
                    cx.notify();
                });
                window.render_frame(cx);

                // The culled placement RETAINS its registry entry and
                // its retained inner offset but LOSES its routable
                // hitbox.
                {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    let entry = registry.get(&main_key).expect("culled entry retained");
                    assert!(
                        !entry.owner.borrow().is_live(),
                        "culled main hitbox invalidated"
                    );
                    assert_eq!(
                        entry.handle.offset(),
                        point(px(0.0), px(-30.0)),
                        "culling preserves the retained inner offset"
                    );
                }

                // Fresh wheel hit-testing at the inner scroller's old
                // screen position can no longer select it: the event
                // falls through to the board owner.
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert!(
                    !result.propagate,
                    "fresh hit-testing routes the event to the board"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "the culled inner scroller cannot be selected or moved"
                );
                assert!(
                    view.read(cx).scroll_gesture_owner
                        != Some(scroll_router::ScrollOwner::Inner(main_key.clone())),
                    "fresh selection did not re-latch the culled inner"
                );

                // Scroll `main` back into view: a fresh live hitbox is
                // registered and the retained offset is preserved.
                view.update(cx, |v, cx| {
                    v.scroll_handle_for("cull.board.json")
                        .set_offset(board_start);
                    cx.notify();
                });
                window.render_frame(cx);
                window.render_frame(cx);
                {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    let entry = registry
                        .get(&main_key)
                        .expect("main entry retained after re-show");
                    assert!(
                        entry.owner.borrow().is_live(),
                        "fresh hitbox re-registered when visible again"
                    );
                    assert_eq!(
                        entry.handle.offset(),
                        point(px(0.0), px(-30.0)),
                        "retained inner offset preserved through cull and re-show"
                    );
                }
            })
            .unwrap();
        }

        /// Issue #59 production geometry at non-unit scale: apply the real
        /// zoom transition, pan through the real scroll router, then check
        /// retained hitbox liveness against a viewport recomputed from the
        /// ACTUAL scale, offset, bounds and virtual origin. This guards the
        /// screen-pixel -> logical-pixel conversions that scale-1 tests
        /// cannot distinguish.
        #[gpui_kit::test]
        async fn zoom_then_pan_culling_uses_scaled_viewport_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("cull-zoom-then-pan");
            write_culling_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                view.update(cx, |v, cx| v.select_board(1, cx));
                settle_board(window, cx, &view, "cull.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let main_key = cull_scroll_key(generation, "main");
                let far_key = cull_scroll_key(generation, "far");
                let board = view
                    .read(cx)
                    .scroll_handle_read("cull.board.json")
                    .expect("board handle");

                view.update(cx, |v, cx| {
                    v.apply_zoom(|viewport| viewport.zoom_in(), cx);
                });
                let zoomed_scale = view
                    .read(cx)
                    .test_viewports()
                    .get_or_default("cull.board.json")
                    .scale();
                assert!(zoomed_scale > 1.0, "zoom must leave unit scale");
                window.render_frame(cx);
                for _ in 0..4 {
                    if window.simulate_next_frame(cx) == 0 {
                        break;
                    }
                    window.render_frame(cx);
                }
                assert_eq!(
                    window.simulate_next_frame(cx),
                    0,
                    "zoom frame demand must settle"
                );

                // Play is inactive by default, so this real wheel gesture
                // falls through any inner scroller and pans the board.
                let bounds = board.bounds();
                let at = point(
                    px(bounds.origin.x.as_f32() + bounds.size.width.as_f32() - 40.0),
                    px(bounds.origin.y.as_f32() + bounds.size.height.as_f32() - 40.0),
                );
                let before_pan = board.offset();
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-240.0))),
                    cx,
                );
                assert!(!result.propagate, "board pan is consumed");
                assert_ne!(board.offset(), before_pan, "the board actually panned");
                assert_eq!(
                    view.read(cx)
                        .test_viewports()
                        .get_or_default("cull.board.json")
                        .scale(),
                    zoomed_scale,
                    "plain pan preserves scale"
                );
                window.render_frame(cx);
                for _ in 0..4 {
                    if window.simulate_next_frame(cx) == 0 {
                        break;
                    }
                    window.render_frame(cx);
                }
                assert_eq!(
                    window.simulate_next_frame(cx),
                    0,
                    "pan frame demand must settle"
                );

                let (scale, offset, bounds, rects) = {
                    let view_ref = view.read(cx);
                    let state = view_ref.active_project_state().expect("active project");
                    let board_def = state
                        .loaded
                        .workspace
                        .boards
                        .iter()
                        .find(|(path, _)| path == "cull.board.json")
                        .map(|(_, board)| board)
                        .expect("culling board");
                    (
                        state
                            .viewports
                            .get_or_default("cull.board.json")
                            .scale(),
                        board.offset(),
                        board.bounds(),
                        board_canvas::placement_rects(&state.loaded.workspace, board_def),
                    )
                };
                assert_eq!(scale, zoomed_scale);
                let viewport_w = bounds.size.width.as_f32();
                let viewport_h = bounds.size.height.as_f32();
                let virtual_bounds = board_canvas::virtual_content_bounds(
                    &rects,
                    viewport_w,
                    viewport_h,
                    scale,
                );
                let culling_viewport = board_canvas::PlacementViewport::from_scroll_offset(
                    offset.x.as_f32(),
                    offset.y.as_f32(),
                    viewport_w,
                    viewport_h,
                    scale,
                );

                let registry = view.read(cx).test_frame_scroll_handles().borrow();
                let mut visibility = Vec::new();
                for (index, key) in [&main_key, &far_key].into_iter().enumerate() {
                    let shifted = board_canvas::PlacementRect {
                        x: rects[index].x - virtual_bounds.origin_x,
                        y: rects[index].y - virtual_bounds.origin_y,
                        ..rects[index].clone()
                    };
                    let expected =
                        culling_viewport.intersects_with_hairline(&shifted, scale);
                    let live = registry
                        .get(key)
                        .expect("scroll entry retained after zoom and pan")
                        .owner
                        .borrow()
                        .is_live();
                    assert_eq!(
                        live, expected,
                        "scaled culling mismatch for {key}: offset {offset:?}, bounds {bounds:?}, scale {scale}"
                    );
                    visibility.push(expected);
                }
                assert!(
                    visibility.contains(&true) && visibility.contains(&false),
                    "fixture must exercise both visible and culled placements: {visibility:?}"
                );
            })
            .unwrap();
        }

        /// Issue #59 latch regression: a registry entry that vanishes
        /// mid-gesture is different from a retained entry whose hitbox was
        /// invalidated by culling. The missing-entry case must preserve the
        /// Inner latch so phase 2 consumes the event without scrolling;
        /// only a present-but-not-routable entry clears the latch for fresh
        /// hit-testing.
        #[gpui_kit::test]
        async fn missing_inner_entry_preserves_latch_for_consume_production(
            cx: &mut TestAppContext,
        ) {
            let dir = super::temp_dir("cull-missing-entry-latch");
            write_culling_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                view.update(cx, |v, cx| v.select_board(1, cx));
                let board_start = settle_board(window, cx, &view, "cull.board.json");
                activate_play_all(&view, cx);
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let main_key = cull_scroll_key(generation, "main");
                let board = view
                    .read(cx)
                    .scroll_handle_read("cull.board.json")
                    .expect("board handle");
                let entry = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&main_key)
                    .expect("main inner entry")
                    .clone();
                let inner = entry.handle.clone();
                let inner_bounds = scroller_viewport_bounds(&entry);
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );

                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert!(!result.propagate, "initial inner scroll is consumed");
                assert_eq!(inner.offset(), point(px(0.0), px(-30.0)));
                assert_eq!(
                    view.read(cx).scroll_gesture_owner,
                    Some(scroll_router::ScrollOwner::Inner(main_key.clone())),
                    "precondition: gesture latched to the inner entry"
                );

                view.read(cx)
                    .test_frame_scroll_handles()
                    .borrow_mut()
                    .remove(&main_key);
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );

                assert!(
                    !result.propagate,
                    "phase 2 consumes the missing-entry event"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "the missing entry cannot scroll"
                );
                assert_eq!(
                    board.offset(),
                    board_start,
                    "a missing Inner entry must not fall through to a board pan"
                );
                assert_eq!(
                    view.read(cx).scroll_gesture_owner,
                    Some(scroll_router::ScrollOwner::Inner(main_key)),
                    "missing entry preserves the latch for the phase-2 consume arm"
                );
            })
            .unwrap();
        }

        /// Issue #59 regression: a window resize changes the scroll
        /// handle's resolved bounds during prepaint, after the render has
        /// already chosen its culling viewport. The board OwnerHitbox must
        /// compare the inputs used by render with the resolved post-prepaint
        /// inputs and request one healing frame when they differ. Without
        /// that callback, culling remains in the stale coordinate space
        /// until some unrelated interaction happens to redraw the window.
        #[gpui_kit::test]
        async fn resize_requests_healing_frame_for_culling_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("cull-resize-healing");
            write_culling_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                view.update(cx, |v, cx| v.select_board(1, cx));
                settle_board(window, cx, &view, "cull.board.json");
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let main_key = cull_scroll_key(generation, "main");
                let far_key = cull_scroll_key(generation, "far");
                let board = view
                    .read(cx)
                    .scroll_handle_read("cull.board.json")
                    .expect("board handle");
                let initial_bounds = board.bounds();
                let w0 = initial_bounds.size.width.as_f32();
                let h0 = initial_bounds.size.height.as_f32();
                assert!(h0 > 500.0, "fixture needs a tall initial viewport");

                // Initial offset initialization can legitimately request a
                // healing frame. Drain that one-time demand so the callback
                // asserted below can only come from the resize.
                for _ in 0..4 {
                    if window.simulate_next_frame(cx) == 0 {
                        break;
                    }
                    window.render_frame(cx);
                }
                assert_eq!(
                    window.simulate_next_frame(cx),
                    0,
                    "initial frame demand must settle"
                );

                // Controlled offset: the same screen position as the
                // original (-400, -800) under the old bbox-tracking
                // origin, expressed in the stable-origin space —
                // home + (w0 - 400, h0 - 800).
                let (home_x, home_y) = view
                    .read(cx)
                    .active_project_state()
                    .map(|state| {
                        let board = state
                            .loaded
                            .workspace
                            .boards
                            .iter()
                            .find(|(p, _)| p == "cull.board.json")
                            .map(|(_, b)| b)
                            .expect("cull board");
                        let rects = board_canvas::placement_rects(&state.loaded.workspace, board);
                        let vb = board_canvas::virtual_content_bounds(&rects, w0, h0, 1.0);
                        board_canvas::home_offset(&rects, &vb, 1.0)
                    })
                    .expect("active project");
                let (ox, oy) = (home_x + w0 - 400.0, home_y + h0 - 800.0);
                view.update(cx, |v, cx| {
                    v.scroll_handle_for("cull.board.json")
                        .set_offset(point(px(ox), px(oy)));
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(board.offset(), point(px(ox), px(oy)));
                {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    assert!(
                        registry
                            .get(&main_key)
                            .expect("main entry")
                            .owner
                            .borrow()
                            .is_live(),
                        "main is visible at the controlled offset"
                    );
                    assert!(
                        !registry
                            .get(&far_key)
                            .expect("far entry retained")
                            .owner
                            .borrow()
                            .is_live(),
                        "far starts culled"
                    );
                }
                for _ in 0..4 {
                    if window.simulate_next_frame(cx) == 0 {
                        break;
                    }
                    window.render_frame(cx);
                }
                assert_eq!(
                    window.simulate_next_frame(cx),
                    0,
                    "controlled offset must be stable before resize"
                );

                // Prove the stale-space hazard independently of GPUI: the
                // old shifted `far` rect intersects a viewport computed with
                // the NEW height, but not one computed with the OLD height.
                let rects = {
                    let view_ref = view.read(cx);
                    let state = view_ref.active_project_state().expect("active project");
                    let board_def = state
                        .loaded
                        .workspace
                        .boards
                        .iter()
                        .find(|(path, _)| path == "cull.board.json")
                        .map(|(_, board)| board)
                        .expect("culling board");
                    board_canvas::placement_rects(&state.loaded.workspace, board_def)
                };
                let old_virtual = board_canvas::virtual_content_bounds(&rects, w0, h0, 1.0);
                let old_far_shifted = board_canvas::PlacementRect {
                    x: rects[1].x - old_virtual.origin_x,
                    y: rects[1].y - old_virtual.origin_y,
                    ..rects[1].clone()
                };
                assert!(
                    !board_canvas::PlacementViewport::from_scroll_offset(ox, oy, w0, h0, 1.0)
                        .intersects_with_hairline(&old_far_shifted, 1.0),
                    "old viewport culls the old shifted far rect"
                );
                assert!(
                    board_canvas::PlacementViewport::from_scroll_offset(
                        ox,
                        oy,
                        w0,
                        h0 + 600.0,
                        1.0
                    )
                    .intersects_with_hairline(&old_far_shifted, 1.0),
                    "new height would intersect the stale shifted far rect"
                );

                // Grow HEIGHT ONLY. Render still reads the old handle bounds;
                // prepaint resolves the new ones. The production element must
                // notice that mismatch and schedule the next animation frame.
                let window_bounds = window.window_bounds().get_bounds();
                window.resize(size(
                    window_bounds.size.width,
                    window_bounds.size.height + px(600.0),
                ));
                window.bounds_changed(cx);
                window.render_frame(cx);
                let resized = board.bounds();
                assert!((resized.size.width.as_f32() - w0).abs() < 0.01);
                assert!((resized.size.height.as_f32() - (h0 + 600.0)).abs() < 0.01);
                assert_eq!(board.offset(), point(px(ox), px(oy)));
                {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    assert!(
                        !registry
                            .get(&far_key)
                            .expect("far entry retained across resize")
                            .owner
                            .borrow()
                            .is_live(),
                        "the resize render itself still used the old viewport"
                    );
                }

                let healing_callbacks = window.simulate_next_frame(cx);
                assert!(
                    healing_callbacks > 0,
                    "post-prepaint bounds mismatch must request a healing frame"
                );
                window.render_frame(cx);

                // Healing recomputes BOTH the virtual bounds and the culling
                // viewport from the same new height. Visibility and retained
                // hitbox liveness must agree in that healed coordinate space.
                let healed_virtual =
                    board_canvas::virtual_content_bounds(&rects, w0, h0 + 600.0, 1.0);
                let healed_viewport = board_canvas::PlacementViewport::from_scroll_offset(
                    ox,
                    oy,
                    w0,
                    h0 + 600.0,
                    1.0,
                );
                let registry = view.read(cx).test_frame_scroll_handles().borrow();
                for (index, key) in [&main_key, &far_key].into_iter().enumerate() {
                    let shifted = board_canvas::PlacementRect {
                        x: rects[index].x - healed_virtual.origin_x,
                        y: rects[index].y - healed_virtual.origin_y,
                        ..rects[index].clone()
                    };
                    let expected = healed_viewport.intersects_with_hairline(&shifted, 1.0);
                    assert_eq!(
                        registry
                            .get(key)
                            .expect("scroll entry retained after healing")
                            .owner
                            .borrow()
                            .is_live(),
                        expected,
                        "hitbox liveness must match healed-space visibility for {key}"
                    );
                }
                drop(registry);
                assert_eq!(
                    window.simulate_next_frame(cx),
                    0,
                    "healing must terminate once bounds and offset stabilize"
                );
            })
            .unwrap();
        }

        /// Issue #59 driver-window proof of the stale-latch
        /// revalidation in `handle_scroll_capture`: a scroll gesture
        /// latched on `ScrollOwner::Inner(key)` must NOT be honored once
        /// the owning placement has been culled by the production
        /// render path (the registry entry survives but its hitbox is
        /// invalidated). The same test pins the preserved gesture
        /// contracts: a still-live inner keeps the latch across
        /// positions, and a Board latch keeps the board as owner even
        /// over an inner scroller.
        ///
        /// Timing note: the gesture latch lives for
        /// SCROLL_GESTURE_TIMEOUT (100ms) of wall time. Every
        /// latch-dependent pair of dispatches below is back-to-back,
        /// except the cull render between the live-latch control and
        /// the decisive event, which intentionally contains a single
        /// `render_frame` and no assertions.
        #[gpui_kit::test]
        async fn stale_inner_latch_not_honored_after_culling_production(cx: &mut TestAppContext) {
            let dir = super::temp_dir("cull-stale-latch");
            write_culling_project(&dir);
            let (window_handle, view) = open_project_dir_legacy_scale(cx, dir).await;

            cx.update_window(window_handle, |_any_view, window, cx| {
                view.update(cx, |v, cx| v.select_board(1, cx));
                let board_start = settle_board(window, cx, &view, "cull.board.json");
                activate_play_all(&view, cx);
                let generation = view.read(cx).active_project_state().unwrap().generation;
                let main_key = cull_scroll_key(generation, "main");

                let board = view
                    .read(cx)
                    .scroll_handle_read("cull.board.json")
                    .expect("board handle");
                let max = board.max_offset();
                assert!(max.y.as_f32() > 0.0, "board has a vertical scroll range");

                let entry = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&main_key)
                    .expect("main inner entry")
                    .clone();
                let inner = entry.handle.clone();
                let inner_bounds = scroller_viewport_bounds(&entry);
                assert!(
                    inner_bounds.size.height.as_f32() > 0.0,
                    "inner scroller bounds resolved"
                );
                assert!(entry.owner.borrow().is_live(), "inner hitbox live");
                let inner_at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );
                let board_bounds = scroll_bounds(&view, cx, "cull.board.json");
                let bg = point(
                    px(board_bounds.origin.x.as_f32() + board_bounds.size.width.as_f32() - 60.0),
                    px(board_bounds.origin.y.as_f32() + board_bounds.size.height.as_f32() - 60.0),
                );
                assert!(
                    board_bounds.contains(&bg),
                    "precondition: background point inside the board viewport"
                );

                // --- Board latch contract (preserved): the first wheel
                // over board background latches Board; the second wheel
                // of the same gesture over the INNER scroller's
                // position must still pan the board, not scroll the
                // inner.
                let result = dispatch_scroll(
                    window,
                    bg,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert!(!result.propagate, "board-owned scroll is consumed");
                assert_eq!(
                    board.offset(),
                    point(board_start.x, board_start.y + px(-30.0)),
                    "the board pans transversally"
                );
                dispatch_scroll(
                    window,
                    inner_at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert_eq!(
                    board.offset(),
                    point(board_start.x, board_start.y + px(-60.0)),
                    "the Board latch keeps the board as owner mid-gesture"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(0.0)),
                    "the inner scroller must not move under a Board latch"
                );

                // End the gesture and restore the board offset.
                dispatch_scroll(
                    window,
                    inner_at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                    cx,
                );
                view.update(cx, |v, cx| {
                    v.scroll_handle_for("cull.board.json")
                        .set_offset(board_start);
                    cx.notify();
                });
                window.render_frame(cx);

                // Recompute the inner position after the restore.
                let entry = view
                    .read(cx)
                    .test_frame_scroll_handles()
                    .borrow()
                    .get(&main_key)
                    .expect("main inner entry")
                    .clone();
                let inner_bounds = scroller_viewport_bounds(&entry);
                let inner_at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );

                // --- Live-inner latch contract (preserved): a wheel
                // over the inner scroller latches Inner(main); the next
                // wheel of the same gesture over board BACKGROUND must
                // still scroll the inner, not pan the board.
                let result = dispatch_scroll(
                    window,
                    inner_at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert!(!result.propagate, "inner-owned scroll is consumed");
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-30.0)),
                    "the inner scroller owns the gesture"
                );
                assert_eq!(
                    board.offset(),
                    board_start,
                    "the board must not move for an inner-owned gesture"
                );
                dispatch_scroll(
                    window,
                    bg,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-60.0)),
                    "the live Inner latch is honored across positions"
                );
                assert_eq!(
                    board.offset(),
                    board_start,
                    "the board must not move under a live Inner latch"
                );

                // --- Cull `main` through the production render path
                // (scroll the board to its bottom limit; the offset is
                // test setup, the cull happens in the render). NO
                // assertions sit between the live-latch event above and
                // the decisive event below: the gesture latch must
                // still be alive (SCROLL_GESTURE_TIMEOUT) when the
                // decisive event arrives.
                view.update(cx, |v, cx| {
                    v.scroll_handle_for("cull.board.json")
                        .set_offset(point(px(board_start.x.as_f32()), px(-max.y.as_f32())));
                    cx.notify();
                });
                window.render_frame(cx);

                // Decisive event: another wheel of the SAME gesture at
                // the culled inner scroller's old screen position. The
                // stale Inner latch must not be honored: fresh
                // hit-testing runs instead and routes to the board.
                let result = dispatch_scroll(
                    window,
                    inner_at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    cx,
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-60.0)),
                    "the culled inner scroller must not move via the stale latch"
                );
                {
                    let registry = view.read(cx).test_frame_scroll_handles().borrow();
                    let entry = registry.get(&main_key).expect("culled entry retained");
                    assert!(
                        !entry.owner.borrow().is_live(),
                        "the culled placement's hitbox is invalidated"
                    );
                }
                assert!(
                    view.read(cx).scroll_gesture_owner
                        != Some(scroll_router::ScrollOwner::Inner(main_key.clone())),
                    "the stale Inner latch was cleared or refreshed through fresh selection"
                );
                assert!(
                    !result.propagate,
                    "fresh hit-testing consumed the event through the board"
                );
                assert_eq!(
                    board.offset(),
                    point(px(board_start.x.as_f32()), px(-max.y.as_f32())),
                    "the board stays at its scroll limit"
                );
            })
            .unwrap();
        }

        /// Issue #42 fullscreen: the [`fullscreen::FullscreenFrameView`]
        /// renders the frame (letterboxed — the geometry itself is
        /// unit-tested in `player::tests` and `fullscreen::tests`) and
        /// Esc closes the window through the key binding + action path.
        ///
        /// Issue #46 step 2: the view shares the board's play store (here
        /// a standalone `Rc` clone, as production passes the project's
        /// store). Esc is a ONE-WAY DOOR — exiting fullscreen keeps play
        /// active; nothing syncs back on exit.
        ///
        /// NOT drivable headless (recorded limitation): the platform
        /// fullscreen transition itself — the window opens WINDOWED here
        /// (`WindowBounds::Fullscreen` is the production open path, read
        /// by the platform, not by the test harness).
        #[gpui_kit::test]
        async fn fullscreen_view_renders_and_esc_exits_production(cx: &mut TestAppContext) {
            cx.update(gpui_kit::init);
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("examples/hello_tabs_proto")
                .to_path_buf();
            // The shared play store: entering fullscreen activated play
            // for this placement (production sets the flag in
            // `open_frame_fullscreen` before opening the window).
            let frame_view =
                std::rc::Rc::new(std::cell::RefCell::new(player::FrameViewStore::new()));
            let play_key = player::placement_key("hello.board.json", "hello-mobile");
            frame_view.borrow_mut().set_play_active(&play_key, true);
            let (handle, _view) = cx
                .update({
                    let frame_view = frame_view.clone();
                    move |cx| {
                        let workspace = load_project(&dir).expect("load hello_tabs_proto");
                        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
                        let project = LoadedProject {
                            workspace,
                            themes,
                            source_dir: Some(dir),
                        };
                        let placement = project
                            .workspace
                            .boards
                            .iter()
                            .find(|(path, _)| path == "hello.board.json")
                            .and_then(|(_, board)| {
                                board.frames.iter().find(|p| p.id == "hello-mobile")
                            })
                            .expect("placement exists")
                            .clone();
                        gpui_kit::open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                    Default::default(),
                                    size(px(1440.0), px(900.0)),
                                ))),
                                ..Default::default()
                            },
                            cx,
                            move |window, cx| {
                                cx.new(|cx| {
                                    fullscreen::FullscreenFrameView::new(
                                        project,
                                        "hello.board.json".to_string(),
                                        placement,
                                        frame_view,
                                        window,
                                        cx,
                                    )
                                })
                            },
                        )
                    }
                })
                .await
                .expect("open fullscreen view window");

            cx.update_window(handle, |_any_view, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
                // Esc exits: the window-global key binding dispatches
                // ExitFullscreen, whose root handler removes the window.
                let keystroke = Keystroke::parse_with_os("escape", cx.platform_info().os)
                    .expect("valid keystroke");
                window.dispatch_event(
                    KeyDownEvent {
                        keystroke,
                        is_held: false,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            })
            .unwrap();

            // The Esc handler removed the window.
            assert!(
                cx.update_window(handle, |_any_view, window, cx| {
                    window.render_frame(cx);
                })
                .is_err(),
                "Esc removed the fullscreen window"
            );
            // Issue #46 step 2, one-way door: Esc kept play active in
            // the shared store (no sync-back on exit).
            assert!(
                frame_view.borrow().is_play_active(&play_key),
                "Esc keeps play active on the board"
            );
        }

        /// Issue #46 step 2: the fullscreen window's OWN scroll router.
        /// With the shared play flag ACTIVE, a wheel over the frame's
        /// inner scroller is captured by that scroller (event consumed,
        /// offset applied to its retained handle, no double scroll); with
        /// play INACTIVE no owner exists in the window (there is no board
        /// pan there), so the gesture propagates UNTOUCHED and nothing
        /// scrolls — uniform with the board's play gate.
        #[gpui_kit::test]
        async fn fullscreen_scroll_router_routes_inner_gestures_production(
            cx: &mut TestAppContext,
        ) {
            cx.update(gpui_kit::init);
            let dir = super::temp_dir("fullscreen-router");
            write_router_project(&dir);
            // The shared play store (production clones the board
            // project's store into the fullscreen view by Rc).
            let frame_view =
                std::rc::Rc::new(std::cell::RefCell::new(player::FrameViewStore::new()));
            let play_key = player::placement_key("router.board.json", "main");
            frame_view.borrow_mut().set_play_active(&play_key, true);

            let (handle, fs_view) = cx
                .update({
                    let frame_view = frame_view.clone();
                    move |cx| {
                        let workspace = load_project(&dir).expect("load router project");
                        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
                        let project = LoadedProject {
                            workspace,
                            themes,
                            source_dir: Some(dir),
                        };
                        let placement = project
                            .workspace
                            .boards
                            .iter()
                            .find(|(path, _)| path == "router.board.json")
                            .and_then(|(_, board)| board.frames.iter().find(|p| p.id == "main"))
                            .expect("placement exists")
                            .clone();
                        gpui_kit::open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                    Default::default(),
                                    size(px(1440.0), px(900.0)),
                                ))),
                                ..Default::default()
                            },
                            cx,
                            move |window, cx| {
                                cx.new(|cx| {
                                    fullscreen::FullscreenFrameView::new(
                                        project,
                                        "router.board.json".to_string(),
                                        placement,
                                        frame_view,
                                        window,
                                        cx,
                                    )
                                })
                            },
                        )
                    }
                })
                .await
                .expect("open fullscreen view window");

            cx.update_window(handle, |_any_view, window, cx| {
                // The fullscreen content fixes generation 0 in its
                // element-id prefix (`prototype_frame_content`), so the
                // router-fixture keys apply with generation 0.
                let inner_key = router_scroll_key(0, "root/outer/inner");
                let outer_key = router_scroll_key(0, "root/outer");
                // Settle frames until the inner scroller's published
                // metrics resolve (the paint engine publishes viewport
                // bounds and max offset at prepaint).
                let mut inner_bounds = None;
                for _ in 0..8 {
                    window.render_frame(cx);
                    let entries = fs_view.read(cx).test_scroll_entries().borrow();
                    if let Some(entry) = entries.get(&inner_key) {
                        let bounds = scroller_viewport_bounds(entry);
                        if bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0 {
                            inner_bounds = Some(bounds);
                        }
                    }
                    if inner_bounds.is_some() {
                        break;
                    }
                }
                let inner_bounds =
                    inner_bounds.expect("inner scroller bounds resolved in fullscreen");
                let (inner, outer, inner_max_y) = {
                    let entries = fs_view.read(cx).test_scroll_entries().borrow();
                    let inner_entry = entries.get(&inner_key).expect("inner entry retained");
                    (
                        inner_entry.handle.clone(),
                        entries
                            .get(&outer_key)
                            .expect("outer entry retained")
                            .handle
                            .clone(),
                        inner_entry.effective_max_offset().y.as_f32(),
                    )
                };
                let at = point(
                    px(inner_bounds.origin.x.as_f32() + inner_bounds.size.width.as_f32() / 2.0),
                    px(inner_bounds.origin.y.as_f32() + inner_bounds.size.height.as_f32() / 2.0),
                );

                // Play ACTIVE: the inner scroller owns the gesture. The
                // delta stays inside the scroller's range (the letterbox
                // scale shrinks the screen-px range — see the clamp
                // assertion below).
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-10.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    !result.propagate,
                    "play active: the fullscreen router consumes the gesture"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-10.0)),
                    "the inner scroller owns the gesture in fullscreen"
                );
                assert_eq!(
                    outer.offset(),
                    point(px(0.0), px(0.0)),
                    "the outer scroller must not also scroll (no double scroll)"
                );

                // Same gesture (the latch keeps the owner): a larger
                // delta clamps at the scroller's effective max offset —
                // published in SCREEN px at the letterbox scale (the
                // 600x2000 logical frame in a 1440x900 window fits at
                // scale 0.45, so the inner scroller's 60 logical px
                // range is ~27 screen px, not 60).
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-1000.0))),
                    cx,
                );
                window.render_frame(cx);
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-inner_max_y)),
                    "the routed delta clamps at the effective max offset"
                );

                // End the gesture (a zero-delta event clears the latch),
                // then deactivate play in the SHARED store.
                dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                    cx,
                );
                frame_view.borrow_mut().set_play_active(&play_key, false);

                // Play INACTIVE: no owner exists in this window — the
                // gesture propagates untouched and nothing scrolls.
                let result = dispatch_scroll(
                    window,
                    at,
                    gpui_kit::Modifiers::none(),
                    gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-10.0))),
                    cx,
                );
                window.render_frame(cx);
                assert!(
                    result.propagate,
                    "play inactive: the gesture propagates untouched"
                );
                assert_eq!(
                    inner.offset(),
                    point(px(0.0), px(-inner_max_y)),
                    "play inactive: nothing scrolled"
                );
            })
            .unwrap();
        }
    }
}
