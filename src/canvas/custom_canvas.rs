//! Wave A2 prototype: a custom application-rendered board canvas.
//!
//! This module is a LIMITED, disabled-by-default prototype of virtual
//! (paint-only) zoom for the board canvas. It is compiled only with the
//! non-default `driver` cargo feature and activates only when the
//! `PROTO_CANVAS_CUSTOM_CANVAS_PROTOTYPE=1` environment variable is set
//! ([`prototype_enabled`]); normal GUI builds and driver runs without the
//! variable keep the existing Div-based renderer unchanged.
//!
//! Unlike the production renderer (`frame_render`), which emits GPUI Div
//! elements whose metrics are multiplied by the zoom scale at plan time,
//! this prototype keeps the LOGICAL layout at 100% and applies the zoom
//! scale only when emitting primitives:
//!
//! - Layout: a custom [`Element`] requests a standard GPUI/Taffy layout
//!   tree directly through `Window::request_layout` /
//!   `Window::request_keyed_measured_layout` with scale-free `Style`
//!   values (the content tree itself uses no Div/gpui-component
//!   components; inner scrollers additionally drive native gpui-base
//!   `Scrollbar` elements, see the scrolling section below), then reads
//!   the logical bounds back with `Window::layout_bounds` during
//!   prepaint. Text measurement uses `request_keyed_measured_layout`
//!   with a key that excludes the zoom scale: between a zoom-only change
//!   the keyed MEASURE CLOSURE is not re-run and the logical bounds stay
//!   identical. This does NOT mean zero layout work: `compute_layout`
//!   and `shape_text` still run every frame/prepaint, and glyphs are
//!   re-rasterized at the scaled font size at every zoom (see the
//!   production tests for exactly what is measured). Fill sizing follows
//!   the production parent contexts: a frame root Fill under the
//!   viewport maps to `w_full`/`h_full` (100% of the parent); main-axis
//!   Fill in a flex parent maps to production's `flex_1()` semantics
//!   (grow 1 + zero flex basis, shrink disabled); cross-axis Fill maps
//!   to `align_self: stretch`.
//! - Paint: during paint the element walks the logical tree in TREE
//!   ORDER (parents before children, siblings forward, boxes and text
//!   interleaved) and emits scaled primitives through standard GPUI
//!   paint APIs — `paint_quad` for box backgrounds/borders/radii and
//!   `paint_glyph` for text, with glyphs shaped once per line at the
//!   logical font size and re-emitted at the scaled origin and scaled
//!   font size
//!   so text stays crisp at every zoom. Later siblings paint on top and
//!   win reverse hit-testing, matching GPUI semantics. Overflow
//!   clipping is per box and BORDER-INSET (the padding box, gpui
//!   style.rs:648-660): `with_content_mask` (which intersects with the
//!   ancestor masks, gpui-0.3.0 `window.rs:4972-4989`) clips both paint
//!   and hit-testing — each `insert_hitbox` captures the mask active at
//!   insertion (window.rs:6287-6294) and hit-testing intersects bounds
//!   with it (window.rs:1188-1189) — so overflowing or negatively
//!   positioned children can neither paint over nor hold hit area over
//!   a border. Borders: IR box borders are written into the logical
//!   layout (`Style.border_widths`) so children are inset by them, and
//!   paint AFTER the children on top (gpui style.rs:742-755); the
//!   placement chrome outline is a screen-space 1px hairline (1 GPUI
//!   logical px — GPUI `Pixels` are logical px, the physical pixel count
//!   depends on the window scale factor) painted as an overlay after
//!   the subtree, with a constant 1-logical-px layout inset (a documented
//!   divergence: at zoom z that inset is z screen px, whereas production
//!   scales the rect and applies a 1-screen-px border). Corner radii are
//!   clamped to the quad size (`Corners::clamp_radii_for_quad_size`;
//!   `paint_quad` does not clamp). Border line styles follow the
//!   production mapping (solid/dashed; dotted renders as dashed). All
//!   logical styles disable `flex_shrink` (IR sizing modes are exact,
//!   like production).
//!
//! Prototype scope: ALL placements of the board, in board order, built
//! into one logical tree (paint/hit order = tree order, later siblings
//! on top). Resolved placements with a loaded frame render the frame
//! content with NO label, exactly like production's
//! `placement_frame_element`; rect-only/unresolved placements (or
//! dangling frame references) follow production's
//! `placement_rect_element`: rect + contrast-aware hairline outline +
//! IR surface fill + a screen-space label chip ([`ProtoNode::Chrome`]).
//! Boxes support row/column/grid/stack layout, fixed/fill/hug sizing,
//! padding, margin, gap, align/justify, wrap, gradients, drop shadows,
//! opacity, per-box border-inset overflow clipping and — since item 5 —
//! INNER SCROLLING with native gpui-base scrollbars routed through the
//! production Wave A2 scroll router; text leaves support multiline
//! content and font weight/family. No images, SVG, interactive
//! primitives or component-instance expansion (instances render as
//! identified placeholders). `NodePlan::Placeholder` converts to
//! identified content (never a silent skip); a resolved root outside
//! the envelope renders an identified fallback inside its placement
//! plus a `DiagnosticKind::PrototypeUnsupported` diagnostic, and the
//! board falls back to the production renderer only when NO placement
//! is renderable. The remaining envelope skip (a text leaf carrying box
//! paint) is intentional, documented and never a panic. Text leaves
//! shape through `shape_text` (gpui text_system.rs:828-835), so
//! content with explicit `\n` newlines renders as multiple lines and
//! `font_weight`/`font_family` are honored: font matching happens
//! INSIDE the text system (`resolve_font`, text_system.rs:354/679) —
//! the run carries the family/weight and the shaped runs carry the
//! resolved `font_id` that `paint_glyph` consumes, the same path
//! production's `TextStyle::to_run` takes (gpui style.rs:559-573).
//! Documented divergences from production's `Label` path: (a) NO
//! auto-wrap — `shape_text` is called with `wrap_width: None`, so only
//! explicit `\n` breaks create lines, whereas production wraps at the
//! available width (gpui elements/text.rs:674-681); (b) `\r` is not
//! rejected — it flows into the text system exactly like production
//! (`shape_text` splits only on `\n`, text_system.rs:920); (c) text
//! that fails to shape is measured as empty and paints nothing, like
//! production (elements/text.rs:755-763). Repeat expansion happens in
//! the shared production planner (`plan_frame`) BEFORE conversion, so
//! expanded boxes/text render when supported. Emoji glyphs are emitted
//! through the monochrome `paint_glyph` path; production branches emoji
//! glyphs to `paint_emoji` (text_system/line.rs:729-748) — color emoji
//! fidelity is NOT claimed and is outside the envelope. Text without a
//! resolved size/line-height uses the documented prototype fallback
//! constants (`PROTOTYPE_FALLBACK_FONT_SIZE`/`_RATIO`) instead of
//! production's gpui-component `Label` default; text sizing props are
//! applied and alignment follows the parent. The placement box paints
//! the IR surface fill as its background (production `.bg(fill)`).
//! WHEN ENABLED, the hook replaces the board content div with one
//! [`CustomCanvas`] holding EVERY placement in board order (resolved
//! content, rect-only rects with label chips, identified placeholders
//! and identified root fallbacks). The canvas element id is board-level
//! (generation + board path), independent of the placement set or
//! order; inner ids stay placement-namespaced. The whole board falls
//! back to the production renderer only when no placement is
//! renderable. The placement OUTLINE is drawn as a 1px screen-space
//! hairline (1 GPUI logical px) at any zoom; IR box borders scale with
//! the zoom. WHEN DISABLED the path is unchanged. This is NOT completed
//! virtual zoom and NOT a custom-canvas migration; it proves the
//! mechanism across the whole board (every placement).
//!
//! Item-4 divergences from production (documented and pinned by tests):
//! - Placeholder metrics (gap 4, padding 8, border width 1, label font)
//!   are LOGICAL and scale with the zoom; production emits constant
//!   SCREEN px (frame_render `emit_node` receives no scale and the plan
//!   carries no metrics for placeholders). Constant-screen in-flow
//!   metrics would make the logical layout zoom-dependent, breaking
//!   this prototype's zoom-invariant-layout claim.
//! - The placeholder border paints TRANSPARENT: production never sets
//!   `border_color` on the placeholder div and GPUI's
//!   `Style::is_border_visible` requires one (gpui-0.3.0 style.rs:
//!   763-768), so production's dashed border is never painted. The
//!   layout inset (`border_widths`) still matches production.
//! - The rect-only label chip is screen-space constant (rem ratios
//!   read from `Window::rem_size()` at prepaint: padding 0.25rem =
//!   production `p_1`, font 1rem = GPUI `TextStyle::default`, line
//!   height 1.25rem = gpui-component `Label` default), anchored at the
//!   placement's SCREEN origin + 1 screen px (production's `border_1`
//!   inset) — avoiding the outline's documented 1-logical-px inset
//!   divergence. Like production's `placement_rect_element`, the chip
//!   is NOT clipped by the placement rect (`clip_children = false`).
//!
//! Item 5 — inner scrolling, scrollbars and Wave A2 routing:
//! - A box whose IR `scroll` prop is not `none` converts with the same
//!   overflow style production's `emit_box` applies plus a [`ProtoScroll`]
//!   runtime plan. `prototype_content` registers every scroller in the
//!   view-owned scroll registry under the SAME key the native emitter
//!   uses (`scroll_registry_key`), reusing the retained `ScrollHandle`
//!   and owner hitbox state, and publishes a [`CustomScrollMetrics`]
//!   override into the entry; the native emission clears that override
//!   unconditionally every frame it emits (the eager production build
//!   runs even when the hook replaces the content), and the custom path
//!   re-publishes `Some` only when it actually builds the canvas — the
//!   whole-board fallback performs no registry writes. The router reads
//!   `FrameScrollEntry::effective_max_offset()` (custom override else
//!   native handle max) for inner owners, so wheel deltas (SCREEN px)
//!   clamp exactly like a native scroller.
//! - Mapping: descendants of a scroller receive the accumulated SCREEN
//!   offset of their ancestor scrollers (handle offsets are negative
//!   when scrolled), applied AFTER the zoom scale; the scroller itself
//!   never moves and nested scrollers sum offsets
//!   ([`map_point_with_offset`]/[`map_rect_with_offset`]).
//! - Prepaint of a scroller mirrors the native div prepaint: content
//!   size = union of the DIRECT children's logical bounds (empty =
//!   viewport), plus pixel-snapped logical padding; the max is published
//!   as logical max × scale rounded to 2 decimals (production's
//!   `round_to_two_decimals`) and clamped at 0; the retained handle is
//!   re-clamped into [-max, 0] BEFORE children are mapped (zoom, resize
//!   and content changes can shrink the max). Documented divergences:
//!   (a) production's union also includes the native scrollbar child's
//!   absolute layout bounds (≈ the viewport rect), so when content fits
//!   production can report a small positive max (≈ padding) where this
//!   path reports 0; (b) production snaps padding in SCREEN space, this
//!   path snaps the logical edges (sub-pixel differences at fractional
//!   zoom).
//! - Router hit-testing: each scroller registers its visible-region
//!   hitbox through `OwnerHitState::register` (the same helper as the
//!   native `OwnerHitbox`) and allocates its paint-order sequence from
//!   the SHARED view counter before its children — board < parent <
//!   child, exactly like the native path; ancestor/border-inset masks
//!   still apply to paint and hit-testing.
//! - Scrollbars are real gpui-base `Scrollbar` elements driven manually
//!   exactly once per frame (request_layout → prepaint → paint) from
//!   the canvas phase methods at the same element-id stack depth, so
//!   the Drawable phase machine and its global-id debug asserts stay
//!   symmetric. Each scroller's scrollbar gets a stable namespaced id
//!   (same construction as production's `make_scrollbar`) so its
//!   `ScrollbarState` (keyed by global element id) is independent.
//!   The handle is a custom `ScrollbarHandle` impl reading viewport/max
//!   live from the shared metrics `Rc`s and delegating offset/set_offset
//!   to the retained `ScrollHandle` — thumb drags and wheel routing move
//!   one shared offset. EXPLICIT IR width/radius are logical px
//!   multiplied by the zoom scale only at scrollbar creation; gpui-base
//!   defaults stay screen-space. Scrollbar visibility `none` renders no
//!   element; an absent composite defaults to `Hover`, like production.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::base::{Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode};
use gpui_kit::component::ColorTokens;
use gpui_kit::{
    AlignContent, AlignItems, AnyElement, App, AvailableSpace, Background, Bounds, BoxShadow,
    Corners, DefiniteLength, Display, Edges, Element, ElementId, FlexDirection, Font, FontWeight,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    Length, Overflow, Pixels, Point, Position, Rgba, ScrollHandle, SharedString, Size, Style,
    TextRun, Window, point, px, size, transparent_black,
};

use super::board_canvas::PlacementRect;
use super::eval::EvalContext;
use super::frame_render::ScrollRegistry;
use super::frame_render::{
    BoxRender, FrameScrollEntry, NodePlan, NodeRender, OverflowMode, PaintPlan, ParentCtx,
    SizeSpec, StackPlacement, TextRender, TrackSpec, board_scroll_element_id, grid_row_chunks,
    namespaced_element_id, overflow_mode, placement_id_prefix, plan_frame, scroll_registry_key,
    scrollbar_mode,
};
use super::presentation::FALLBACK_TEXT_COLOR;
use super::{CustomScrollMetrics, LoadedProject, OwnerHitState};
use crate::primitives::{Align, Justify, Layout, Scroll};
use crate::{Board, Placement, Workspace};

/// Environment variable that enables the prototype at runtime. The module
/// itself is compiled only with the `driver` feature, so the gate is
/// `driver` feature AND this variable.
pub const PROTOTYPE_ENV: &str = "PROTO_CANVAS_CUSTOM_CANVAS_PROTOTYPE";

/// Whether the prototype is active in this process: the `driver` feature
/// is compiled in (the module only exists then) and the environment
/// variable is exactly `1`. Reads the process-global environment on every
/// call; tests must not mutate it (see the module tests, which construct
/// [`CustomCanvas`] directly and never touch the environment).
pub fn prototype_enabled() -> bool {
    std::env::var(PROTOTYPE_ENV).as_deref() == Ok("1")
}

// Test-only observation counters for the gated full-path test:
//
// - `PROTOTYPE_CONTENT_CALLS`: times `prototype_content` was invoked
//   through the production hook on this thread.
// - `PROTOTYPE_CANVAS_BUILT`: times it successfully built a
//   [`CustomCanvas`] (the custom render path was selected).
//
// Thread-local keeps parallel tests isolated: each `#[gpui_kit::test]`
// renders on its own thread, so increments from other tests cannot
// leak into an assertion. Only compiled in cfg(test) builds.
#[cfg(test)]
thread_local! {
    static PROTOTYPE_CONTENT_CALLS: Cell<usize> = const { Cell::new(0) };
    static PROTOTYPE_CANVAS_BUILT: Cell<usize> = const { Cell::new(0) };
}

// ------------------------------------------------------------------
// Pure logical-to-screen mapping (unit-tested without a window)
// ------------------------------------------------------------------

/// Map one logical (unscaled, window-coordinate) point to screen
/// coordinates: `screen = element_origin + (logical - root_origin) * scale`.
///
/// `root_origin` is the window-coordinate origin of the logical layout
/// root (read via `Window::layout_bounds` during prepaint);
/// `element_origin` is the window-coordinate origin of this element's own
/// (scaled) bounds. Both include the current scroll offset, so the mapping
/// is scroll-consistent.
// Used by the zero-offset call sites and the tests; the lib paint path
// uses the `_with_offset` variants directly.
#[cfg_attr(not(test), allow(dead_code))]
pub fn map_point(
    logical: Point<Pixels>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
) -> Point<Pixels> {
    map_point_with_offset(
        logical,
        root_origin,
        element_origin,
        scale,
        Point::default(),
    )
}

/// [`map_point`] plus an accumulated INNER scroll offset in SCREEN px
/// (item 5): descendants of a custom scroller are shifted by the sum of
/// their ancestor scrollers' handle offsets (negative when scrolled
/// down/right), applied AFTER the zoom scale — handle offsets are screen
/// px, exactly like the production router's pixel deltas. The scroller
/// itself never moves: only its descendants receive its offset.
pub fn map_point_with_offset(
    logical: Point<Pixels>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
) -> Point<Pixels> {
    point(
        px(element_origin.x.as_f32()
            + (logical.x.as_f32() - root_origin.x.as_f32()) * scale
            + scroll_offset.x.as_f32()),
        px(element_origin.y.as_f32()
            + (logical.y.as_f32() - root_origin.y.as_f32()) * scale
            + scroll_offset.y.as_f32()),
    )
}

/// Map one logical bounds rect to screen coordinates: origin via
/// [`map_point`], size multiplied by `scale`.
// See the note on [`map_point`].
#[cfg_attr(not(test), allow(dead_code))]
pub fn map_rect(
    logical: Bounds<Pixels>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
) -> Bounds<Pixels> {
    map_rect_with_offset(
        logical,
        root_origin,
        element_origin,
        scale,
        Point::default(),
    )
}

/// [`map_rect`] plus an accumulated inner scroll offset in SCREEN px
/// (see [`map_point_with_offset`]).
pub fn map_rect_with_offset(
    logical: Bounds<Pixels>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
) -> Bounds<Pixels> {
    Bounds {
        origin: map_point_with_offset(
            logical.origin,
            root_origin,
            element_origin,
            scale,
            scroll_offset,
        ),
        size: size(
            px(logical.size.width.as_f32() * scale),
            px(logical.size.height.as_f32() * scale),
        ),
    }
}

// ------------------------------------------------------------------
// Prototype content model (pure data, scale-free)
// ------------------------------------------------------------------

/// One prototype node: a box (container), a text leaf, a pure
/// layout-scaffolding group, or a paint-only screen-space chrome node.
#[derive(Debug, Clone)]
pub enum ProtoNode {
    Box(ProtoBox),
    Text(ProtoText),
    Group(ProtoGroup),
    /// Paint-only editor chrome (the rect-only placement label chip):
    /// NO logical layout metrics — prepaint/paint derive everything
    /// from the parent's SCREEN rect plus constant screen-space values.
    /// The inverse of [`ProtoGroup`] (which is layout-only).
    Chrome(ProtoChrome),
}

/// Paint space of a box border, deciding whether the zoom scale
/// multiplies its width:
///
/// - `Logical`: IR box borders are content geometry and scale with the
///   zoom, exactly like IR geometry in the accepted waves. The border
///   width is also written into the logical layout (`Style.border_widths`)
///   so children are inset by it and can never paint over it.
/// - `Screen`: editor chrome borders are screen-space hairlines: 1 GPUI
///   logical px regardless of zoom (GPUI `Pixels` are logical px; the
///   physical pixel count depends on the window scale factor). The
///   outline is painted as an overlay after the subtree so children can
///   never cover it, and the logical layout insets children by a
///   constant 1 logical px (zoom-independent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderSpace {
    Screen,
    Logical,
}

/// Painted border width in GPUI logical px. Pure mapping helper:
/// `Logical` borders scale with the zoom, `Screen` chrome hairlines do
/// not.
fn painted_border_width(space: BorderSpace, logical_width: f32, scale: f32) -> f32 {
    match space {
        BorderSpace::Screen => logical_width,
        BorderSpace::Logical => logical_width * scale,
    }
}

/// Inset a screen rect by `amount` GPUI logical px on every side,
/// saturating at zero size. This is the border-inset overflow mask:
/// children are clipped to the padding box so they cannot paint over
/// (or hold hit area over) the border, matching gpui style.rs:648-660.
fn inset_bounds(bounds: Bounds<Pixels>, amount: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(
            px(bounds.origin.x.as_f32() + amount),
            px(bounds.origin.y.as_f32() + amount),
        ),
        size: size(
            px((bounds.size.width.as_f32() - 2.0 * amount).max(0.0)),
            px((bounds.size.height.as_f32() - 2.0 * amount).max(0.0)),
        ),
    }
}

/// Scaled corner radii clamped to the quad size, matching gpui
/// `Style::paint` (`clamp_radii_for_quad_size`, style.rs:705-709);
/// `Window::paint_quad` does NOT clamp (window.rs:5490-5492 docs).
fn scaled_corner_radii(radius: f32, scale: f32, bounds: Bounds<Pixels>) -> Corners<Pixels> {
    let r = px(radius * scale);
    Corners {
        top_left: r,
        top_right: r,
        bottom_right: r,
        bottom_left: r,
    }
    .clamp_radii_for_quad_size(bounds.size)
}

/// Paint emission phase, distinguishing no-op base quads from real
/// border/text/overlay entries so `Probe::paint_order` is reliable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintPhase {
    /// Background-only base quad of a box (border painted separately).
    BoxBackground,
    /// IR (`Logical`) border quad, painted after the children.
    BoxBorder,
    /// Text glyph emission.
    Text,
    /// Screen-space chrome outline overlay, painted after the subtree.
    ChromeOverlay,
    /// Screen-space chrome chip background quad (label chip).
    ChromeChip,
    /// Screen-space chrome chip text glyphs (constant size, no scale).
    ChromeText,
}

/// Base logical style for every prototype node. GPUI `Style::default()`
/// leaves `flex_shrink` at 1.0 (gpui style.rs:802), but IR sizing modes
/// are exact (fixed/fill/hug) and production disables shrinking on every
/// emitted node (frame_render `emit_render`); without this, fixed-size
/// children collapse instead of overflowing (and clipping).
fn base_style() -> Style {
    let mut style = Style::default();
    style.flex_shrink = 0.0;
    style
}

/// A box border: color, logical width, line style and paint space.
/// The line style uses the production mapping
/// (`frame_render::border_paint`): solid stays solid, dashed stays
/// dashed, dotted renders as dashed (GPUI has no dotted border style).
#[derive(Debug, Clone)]
pub struct ProtoBorder {
    pub color: Hsla,
    pub logical_width: f32,
    pub style: gpui_kit::BorderStyle,
    pub space: BorderSpace,
}

/// A rectangular container. `style` is a scale-free standard GPUI
/// [`Style`]; paint values are logical px and are scaled at paint time.
#[derive(Debug, Clone)]
pub struct ProtoBox {
    /// Stable node path (used for test observation and diagnostics).
    pub path: String,
    /// Logical layout style (never contains the zoom scale).
    pub style: Style,
    /// Background paint, if any: a solid color or a two-stop linear
    /// gradient (the same shapes `frame_render::gradient_background`
    /// emits; unsupported gradient shapes never reach the prototype
    /// because the production planner substitutes the flat fallback).
    pub background: Option<Background>,
    /// Border, if any. `Logical` borders are also written into
    /// `style.border_widths` so layout insets children by them.
    pub border: Option<ProtoBorder>,
    /// Corner radius in logical px.
    pub radius: f32,
    /// Drop shadows in logical px, painted before the background quad
    /// and scaled at paint time (production `apply_paint` maps the IR
    /// `shadow` composite to a single `BoxShadow`).
    pub shadows: Vec<BoxShadow>,
    /// Whether children are clipped to this box's border-inset (padding)
    /// box for both paint and hit-testing. `true` for every content box
    /// (production's `overflow_hidden` mapping); `false` for
    /// rect-only/unresolved placements, whose production div
    /// (`placement_rect_element`, board_canvas.rs:374-415) has NO
    /// overflow clip — the label chip may overflow the rect. When
    /// `false`, `style.overflow` stays `Visible` (layout side) and
    /// prepaint/paint recurse in the current ancestor mask without
    /// adding a mask of their own (paint side).
    pub clip_children: bool,
    /// Inner-scroll runtime plan (item 5): `Some` exactly when the IR
    /// `scroll` prop is not `none`. Scrollers always clip their
    /// children (`clip_children: true`) and map them with the retained
    /// handle's screen-px offset.
    pub scroll: Option<ProtoScroll>,
    pub children: Vec<ProtoNode>,
}

/// Inner-scroll runtime plan of a prototype box (item 5). Pure cloneable
/// data: the canvas stays `Clone` and stores no `AnyElement`. The
/// retained runtime state (handle, owner hitbox state) is wired in by
/// [`patch_scroll_handles`] against the view-owned scroll registry; the
/// metrics `Rc`s are created here and shared with the registry entry, so
/// the prepaint publish is visible to the router and to the native
/// scrollbar handle.
#[derive(Debug, Clone)]
pub struct ProtoScroll {
    /// Registry key (`scroll_registry_key` of the node's element id) —
    /// the same key the native emitter uses, intentionally shared.
    pub registry_key: String,
    /// The node's element id (namespaces the native scrollbar's id).
    pub element_id: String,
    /// Overflow mode (production `overflow_mode` mapping).
    pub mode: OverflowMode,
    /// The retained scroll handle. Created fresh at conversion and
    /// REPLACED by [`patch_scroll_handles`] with the registry entry's
    /// retained handle (scroll position survives frames); standalone
    /// test canvases keep the fresh handle.
    pub handle: ScrollHandle,
    /// The router-visible hitbox state. Created fresh at conversion and
    /// REPLACED by [`patch_scroll_handles`] with the registry entry's
    /// shared state.
    pub owner: Rc<RefCell<OwnerHitState>>,
    /// Live metrics published at this scroller's prepaint (SCREEN px);
    /// shared with the registry entry's custom override.
    pub metrics: CustomScrollMetrics,
    /// Logical padding edges [top, right, bottom, left] in px (the IR
    /// values; production snaps them to the device pixel grid when
    /// computing the scroll max).
    pub padding: [f32; 4],
    /// Native scrollbar plan; `None` when the resolved visibility is
    /// `none` (no scrollbar element, like production's `make_scrollbar`).
    pub scrollbar: Option<ProtoScrollbarPlan>,
}

/// The native scrollbar plan of a scroller (item 5), mirroring
/// production's `make_scrollbar` (frame_render.rs): axis from the IR
/// `scroll` prop, show mode from the resolved visibility (default /
/// absent composite = `Hover`), colors with the accumulated group
/// opacity applied, and EXPLICIT width/radius in LOGICAL px — multiplied
/// by the zoom scale only when the native scrollbar is created (gpui-base
/// defaults stay screen-space).
#[derive(Debug, Clone)]
pub struct ProtoScrollbarPlan {
    pub axis: ScrollbarAxis,
    pub mode: ScrollbarMode,
    pub thumb: Option<Hsla>,
    pub track: Option<Hsla>,
    /// Explicit width in logical px (thumb + track, like production).
    pub width: Option<f32>,
    /// Explicit thumb radius in logical px.
    pub radius: Option<f32>,
}

/// A text leaf, shaped once per line at the logical font size and
/// re-emitted glyph-by-glyph at the scaled origin/font size. Explicit
/// `\n` newlines produce multiple shaped lines (no auto-wrap: documented
/// divergence, see the module docs).
#[derive(Debug, Clone)]
pub struct ProtoText {
    pub path: String,
    /// Logical layout style (scale-free; the node hugs its measured size).
    pub style: Style,
    pub content: SharedString,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub color: Hsla,
    /// The run font (family/weight/style). Font matching happens inside
    /// the text system at shape time, exactly like production's
    /// `TextStyle::to_run` (gpui style.rs:559-573); the default is
    /// `Font::default()` (`.SystemUIFont`, weight 400), matching what
    /// production's `make_label` leaves when the plan carries no
    /// family/weight (frame_render.rs:1476-1495).
    pub font: Font,
}

/// Pure layout scaffolding: a wrapper with a scale-free logical style and
/// children, but NO paint data. Grid row/cell wrappers and stack placement
/// wrappers are Groups: production emits them as plain Divs
/// (frame_render `emit_box` grid arm, `wrap_stack_child`), which paint
/// nothing themselves, insert no hitbox (gpui div.rs
/// `should_insert_hitbox` requires listeners/cursor/scroll/focus) and do
/// not clip their children (overflow visible). The `Group` arms of
/// `build_logical_tree`/`prepaint_tree`/`paint_tree` reproduce exactly
/// that: layout only — no quad, no hitbox, no content mask.
#[derive(Debug, Clone)]
pub struct ProtoGroup {
    /// Stable wrapper path (probe observation and diagnostics only).
    pub path: String,
    /// Logical layout style (never contains the zoom scale).
    pub style: Style,
    pub children: Vec<ProtoNode>,
}

/// A paint-only screen-space chrome node (item 4): the rect-only
/// placement label chip. It carries NO logical layout metrics — a
/// zero-size absolute `LayoutId` is requested only to satisfy the tree
/// structure (see `build_logical_tree`), and prepaint/paint derive the
/// chip rect from the PARENT's screen rect plus constant screen-space
/// values, so the chip stays constant size at every zoom while its
/// anchor scales with the placement.
#[derive(Debug, Clone)]
pub struct ProtoChrome {
    /// Stable node path (probe observation and diagnostics).
    pub path: String,
    /// Constant screen-px offset from the parent box's screen origin.
    /// The label chip uses (1, 1): production's `border_1` inset on
    /// `placement_rect_element` (board_canvas.rs:374-415).
    pub offset_screen: (f32, f32),
    pub kind: ChromeKind,
}

/// The kind of screen-space chrome. Only the label chip exists today.
#[derive(Debug, Clone)]
pub enum ChromeKind {
    LabelChip(LabelChipPlan),
}

/// The rect-only placement label chip, mirroring production's
/// `placement_rect_element` chip (board_canvas.rs:374-415):
/// `div().bg(chrome.label_chip).p_1().child(Label...text_color(...))`.
/// Every metric is a REM RATIO resolved against `Window::rem_size()` at
/// prepaint, so text, padding and line height stay constant in screen
/// px at every zoom.
#[derive(Debug, Clone)]
pub struct LabelChipPlan {
    pub text: SharedString,
    /// Opaque chip background (contrast-aware semantic token).
    pub chip_bg: Hsla,
    pub text_color: Hsla,
    /// Padding ratio: production `p_1` = `rems(0.25)`
    /// (gpui-macros-0.2.2 styles.rs:985-986).
    pub padding_rem: f32,
    /// Font size ratio: GPUI `TextStyle::default` `font_size: rems(1.)`
    /// (gpui-0.3.0 style.rs:485-510); gpui-component `Label` sets no
    /// size of its own (gpui-component-1.0.0 label.rs:60-90).
    pub font_size_rem: f32,
    /// Line height ratio: gpui-component `Label` default
    /// `.line_height(rems(1.25))` (gpui-component-1.0.0 label.rs:244).
    pub line_height_rem: f32,
    /// The run font; `Font::default()` like production's unset Label
    /// style.
    pub font: Font,
}

/// Chip anchor inset: production's `border_1` on the rect-only
/// placement div insets the in-flow chip by 1 SCREEN px
/// (board_canvas.rs:374-415).
const CHIP_ANCHOR_INSET_SCREEN: (f32, f32) = (1.0, 1.0);
/// Chip padding ratio: production `p_1` = `rems(0.25)` = 4px at the
/// default rem (gpui-macros-0.2.2 styles.rs:985-986).
const CHIP_PADDING_REM: f32 = 0.25;
/// Chip font size ratio: GPUI `TextStyle::default` `font_size:
/// rems(1.)` (gpui-0.3.0 style.rs:497); `Label` sets no size.
const CHIP_FONT_SIZE_REM: f32 = 1.0;
/// Chip line height ratio: gpui-component `Label` default
/// `.line_height(rems(1.25))` (gpui-component-1.0.0 label.rs:244).
const CHIP_LINE_HEIGHT_REM: f32 = 1.25;

/// Convert one identified placeholder plan into prototype content,
/// mirroring production's `emit_node` placeholder arm
/// (frame_render.rs:1270-1287): flex column, centered, gap 4, padding 8
/// (`p_2`), 1px dashed border, one label child. Always converts —
/// never a silent skip, never a panic.
///
/// SCALE DIVERGENCE (documented in the module docs): every metric here
/// is LOGICAL and scales with the zoom, whereas production emits
/// constant SCREEN px (`emit_node` receives no scale and the plan
/// carries no metrics for placeholders). Constant-screen in-flow
/// metrics would make the logical layout zoom-dependent, breaking this
/// prototype's zoom-invariant-layout claim.
///
/// BORDER QUIRK (pinned by test): production never sets `border_color`
/// on the placeholder div, and GPUI's `Style::is_border_visible`
/// requires a non-transparent border color (gpui-0.3.0 style.rs:
/// 763-768) — so production's dashed border is NEVER painted. The
/// border color here is therefore transparent: the layout inset
/// (`border_widths`) matches production and the painted border matches
/// production's invisible render. No visible color is invented. The
/// label uses the documented prototype fallback font/color constants
/// (production's `Label` theme default cannot be replicated by the
/// custom glyph path).
fn placeholder_to_proto(element_id: &str, label: &str, inherited_opacity: f32) -> ProtoNode {
    let mut style = base_style();
    style.display = Display::Flex;
    style.flex_direction = FlexDirection::Column;
    style.align_items = Some(AlignItems::Center);
    style.justify_content = Some(AlignContent::Center);
    // Production `.gap(px(4.0))` sets both axes.
    style.gap.width = DefiniteLength::from(px(4.0));
    style.gap.height = DefiniteLength::from(px(4.0));
    // Production `.p_2()` = rems(0.5) = 8px at the default rem; the
    // logical value 8 scales with the zoom (documented divergence).
    style.padding = Edges::all(DefiniteLength::from(px(8.0)));
    // Production `.border(px(1.0))` writes the layout inset; the paint
    // color stays transparent (quirk, see the doc comment above).
    style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)));
    let text = ProtoText {
        path: namespaced_element_id(element_id, "label"),
        style: base_style(),
        content: SharedString::from(label),
        font_size: px(PROTOTYPE_FALLBACK_FONT_SIZE),
        line_height: px(PROTOTYPE_FALLBACK_FONT_SIZE * PROTOTYPE_FALLBACK_LINE_HEIGHT_RATIO),
        color: Hsla::from(FALLBACK_TEXT_COLOR).opacity(inherited_opacity),
        font: Font::default(),
    };
    ProtoNode::Box(ProtoBox {
        path: element_id.to_string(),
        style,
        background: None,
        border: Some(ProtoBorder {
            // Quirk: production's placeholder border is invisible (no
            // border_color set → GPUI `is_border_visible` is false).
            color: transparent_black(),
            logical_width: 1.0,
            style: gpui_kit::BorderStyle::Dashed,
            space: BorderSpace::Logical,
        }),
        radius: 0.0,
        shadows: Vec::new(),
        clip_children: true,
        scroll: None,
        children: vec![ProtoNode::Text(text)],
    })
}

/// Convert one production render plan node into prototype content.
///
/// Returns `None` for anything outside the prototype scope (hidden
/// nodes, text leaves carrying box paint) — the caller skips the
/// subtree. Scrolling boxes and scrollbar composites are INSIDE the
/// envelope since item 5 (they convert to a [`ProtoScroll`] plan).
/// `NodePlan::Placeholder` always converts to identified content
/// ([`placeholder_to_proto`]), never a silent skip. Never panics.
/// `parent` is the production parent context ([`ParentCtx`]): IR `fill`
/// sizing resolves against it exactly like the production emitter's
/// `apply_one_size` (frame_render.rs:1428-1474) — viewport root → full
/// size; flex main axis → grow 1 + zero basis; cross axis → stretch;
/// grid cell → the cell track governs the width and a fill height
/// stretches; stack child → full size on both axes.
/// `inherited_opacity` is the product of every ancestor's `opacity`:
/// GPUI multiplies `element_opacity` down the tree
/// (`with_element_opacity`, window.rs:5021-5036), and the prototype
/// replicates that by multiplying the alpha of each painted color at
/// conversion time — GPUI's `Background` fields are crate-private, so
/// opacity must be applied while constructing the colors. Documented
/// divergence: overlapping children do not composite as a group the way
/// a real opacity layer would.
fn plan_to_proto_in(
    plan: &NodePlan,
    parent: &ParentCtx,
    inherited_opacity: f32,
) -> Option<ProtoNode> {
    match plan {
        NodePlan::Hidden => None,
        NodePlan::Placeholder { element_id, label } => {
            Some(placeholder_to_proto(element_id, label, inherited_opacity))
        }
        NodePlan::Node(render) => node_to_proto(render, parent, inherited_opacity),
    }
}

fn node_to_proto(
    render: &NodeRender,
    parent: &ParentCtx,
    inherited_opacity: f32,
) -> Option<ProtoNode> {
    // Unsupported paint guard: reject the node (subtree skip or root
    // fallback) instead of silently dropping unsupported paint.
    // Supported: solid/gradient background, border (production
    // line-style mapping), radius, drop shadows, opacity; text
    // color/typography; inner scrolling with native scrollbars (item 5 —
    // the resolved scrollbar composite feeds the scroll plan instead of
    // rejecting the node). NOT supported: any box paint on a text leaf.
    // Accumulated group opacity: this node's own `opacity` composed
    // with every ancestor's, matching GPUI's multiplicative
    // `element_opacity`.
    let opacity = inherited_opacity * render.paint.opacity.unwrap_or(1.0);
    if let Some(text) = &render.text {
        // A text leaf carries no box paint in the prototype envelope.
        if render.paint.background.is_some()
            || render.paint.border.is_some()
            || render.paint.radius.is_some_and(|r| r != 0.0)
        {
            return None;
        }
        return text_to_proto(render, text, parent, opacity);
    }
    // A container without a `layout` prop renders its children in plain
    // flow in production; the prototype keeps them in a plain block box.
    // Grid and stack layouts are supported below; a stack placement
    // (`render.stack`) is consumed by the PARENT's stack arm, never
    // rejected here. Inner scrolling (item 5) maps to the same overflow
    // style production's `emit_box` applies, plus a [`ProtoScroll`]
    // runtime plan.
    let layout = render.layout.clone();
    let mut style = base_style();
    // Production `emit_box` maps the IR `scroll` prop to the div's
    // overflow (frame_render.rs:1623-1645): scroll:none →
    // `overflow_hidden`; vertical → `overflow_y_scroll` +
    // `overflow_x_hidden`; horizontal → the mirror; both →
    // `overflow_scroll`. taffy then gives the box an automatic minimum
    // size of 0 as a flex item (taffy-0.16.1 flexbox.rs:1220-1258), so
    // fill siblings split the free space evenly instead of respecting
    // min-content. The manual per-box masks below are kept; this Style
    // overflow reproduces the layout-side behavior. Layout-less boxes
    // and text keep `overflow: Visible`, matching production's other
    // emit arms (frame_render.rs:1308-1328) — their automatic minimum
    // is min-content.
    match layout.as_ref().map(|l| overflow_mode(l.scroll)) {
        Some(OverflowMode::ClipBoth) => {
            style.overflow = Point {
                x: Overflow::Hidden,
                y: Overflow::Hidden,
            };
        }
        Some(OverflowMode::ScrollY) => {
            style.overflow = Point {
                x: Overflow::Hidden,
                y: Overflow::Scroll,
            };
        }
        Some(OverflowMode::ScrollX) => {
            style.overflow = Point {
                x: Overflow::Scroll,
                y: Overflow::Hidden,
            };
        }
        Some(OverflowMode::ScrollBoth) => {
            style.overflow = Point {
                x: Overflow::Scroll,
                y: Overflow::Scroll,
            };
        }
        None => {}
    }
    match &layout {
        Some(l) => match l.layout {
            Layout::Row | Layout::Column | Layout::Grid => {
                style.display = Display::Flex;
                style.flex_direction = match l.layout {
                    Layout::Row => FlexDirection::Row,
                    _ => FlexDirection::Column,
                };
            }
            Layout::Stack => {
                // Production's stack arm applies only `.relative()`
                // (frame_render.rs:1580): the stack box stays a plain
                // block container and every child is positioned by its
                // own absolute wrapper. `Position::Relative` is the GPUI
                // default (style.rs:783) — set explicitly for parity.
                style.display = Display::Block;
                style.position = Position::Relative;
            }
        },
        None => {
            // Plain flow: block layout, like a GPUI Div without `.flex()`.
            style.display = Display::Block;
        }
    }
    apply_size(&mut style, &render.width, true, parent);
    apply_size(&mut style, &render.height, false, parent);
    if let Some(v) = render.min_width {
        style.min_size.width = Length::from(px(v));
    }
    if let Some(v) = render.max_width {
        style.max_size.width = Length::from(px(v));
    }
    if let Some(v) = render.min_height {
        style.min_size.height = Length::from(px(v));
    }
    if let Some(v) = render.max_height {
        style.max_size.height = Length::from(px(v));
    }
    if let Some(l) = &layout {
        let [pt, pr, pb, pl] = l.padding;
        style.padding = Edges {
            top: DefiniteLength::from(px(pt)),
            right: DefiniteLength::from(px(pr)),
            bottom: DefiniteLength::from(px(pb)),
            left: DefiniteLength::from(px(pl)),
        };
        let [mt, mr, mb, ml] = l.margin;
        style.margin = Edges {
            top: Length::from(px(mt)),
            right: Length::from(px(mr)),
            bottom: Length::from(px(mb)),
            left: Length::from(px(ml)),
        };
        match l.layout {
            Layout::Row | Layout::Column => {
                if let Some(gap) = l.gap {
                    // Production `.gap(px(gap))` (frame_render.rs:1549-1551)
                    // sets BOTH axes — main and cross — so the cross-axis
                    // gap is set here too. Wrapped rows/columns are covered
                    // by the same arm (`wrap` is handled below).
                    style.gap.width = DefiniteLength::from(px(gap));
                    style.gap.height = DefiniteLength::from(px(gap));
                }
                style.align_items = Some(match l.align {
                    Align::Start => AlignItems::Start,
                    Align::Center => AlignItems::Center,
                    Align::End => AlignItems::End,
                    Align::Stretch => AlignItems::Stretch,
                });
                style.justify_content = Some(match l.justify {
                    Justify::Start => AlignContent::Start,
                    Justify::Center => AlignContent::Center,
                    Justify::End => AlignContent::End,
                    Justify::Between => AlignContent::SpaceBetween,
                    Justify::Around => AlignContent::SpaceAround,
                });
                if l.wrap {
                    style.flex_wrap = gpui_kit::FlexWrap::Wrap;
                }
            }
            Layout::Grid => {
                // Production's grid arm applies only `gap_y(row_gap)`
                // (frame_render.rs:1547-1550). The `gap` shorthand was
                // already folded into row_gap/col_gap at plan time
                // (frame_render.rs:1001-1011) and is never applied here;
                // `align`/`justify` have no grid meaning (diagnosed
                // UnsupportedLayoutProp at plan time) and `wrap` is
                // invalid IR on a grid — production's grid arm ignores
                // all three, so this port does too.
                if let Some(row_gap) = l.row_gap {
                    style.gap.height = DefiniteLength::from(px(row_gap));
                }
            }
            Layout::Stack => {
                // Production's stack arm applies no gap/align/justify
                // (frame_render.rs:1579-1611); padding/margin above still
                // apply, like production's apply_sizing/apply_margins.
            }
        }
    }
    // Background colors carry the accumulated group opacity in their
    // alpha (see `plan_to_proto_in`): GPUI `Background` fields are
    // crate-private, so the opacity is applied while constructing.
    let background = match &render.paint.background {
        Some(super::presentation::Background::Color(color)) => {
            Some(Background::from(Hsla::from(*color).opacity(opacity)))
        }
        // The production planner keeps only paintable gradients in the
        // plan (two stops, positions inside 0..=1) and substitutes the
        // flat fallback color for anything else; stay total anyway.
        Some(super::presentation::Background::Gradient(gradient)) => {
            proto_gradient_background(gradient, opacity)
        }
        None => None,
    };
    // Drop shadows stay in logical px here and are scaled at paint time,
    // like every other IR geometry metric. The shadow color carries the
    // accumulated opacity like every other painted color.
    let shadows = render
        .paint
        .shadow
        .as_ref()
        .map(|shadow| {
            vec![BoxShadow {
                color: Hsla::from(shadow.color).opacity(opacity),
                offset: point(px(shadow.offset.0), px(shadow.offset.1)),
                blur_radius: px(shadow.blur),
                spread_radius: px(shadow.spread),
                inset: false,
            }]
        })
        .unwrap_or_default();
    // IR box borders are content geometry: they scale with the zoom at
    // paint time AND are written into the logical layout so children are
    // inset by the border and can never paint over it (production puts
    // the border in the gpui style layout the same way). The width is a
    // constant logical value, so the layout stays zoom-independent.
    let border = render.paint.border.as_ref().map(|b| {
        style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(b.width)));
        ProtoBorder {
            color: Hsla::from(b.color).opacity(opacity),
            logical_width: b.width,
            // Same mapping as production: dotted renders as dashed.
            style: super::frame_render::border_paint(b.style).0,
            space: BorderSpace::Logical,
        }
    });
    let radius = render.paint.radius.unwrap_or(0.0);
    // Children resolve their `fill` sizing against THIS box's layout,
    // mirroring production's child ParentCtx (frame_render.rs:1044-1053):
    // row/column → the flex main axis, grid → a grid cell, stack → a
    // stack child (placement already resolved in each child's plan),
    // layout-less → column-like flex (the prototype's documented
    // plain-flow choice; production passes the grandparent context
    // through, frame_render.rs:1320-1327 — known divergence).
    let child_parent = match &layout {
        Some(l) => match l.layout {
            Layout::Row => ParentCtx::Flex {
                main_horizontal: true,
            },
            Layout::Column => ParentCtx::Flex {
                main_horizontal: false,
            },
            Layout::Grid => ParentCtx::Grid,
            Layout::Stack => ParentCtx::Stack {
                stack_id: String::new(),
            },
        },
        None => ParentCtx::Flex {
            main_horizontal: false,
        },
    };
    let children = match &layout {
        Some(l) if l.layout == Layout::Grid => grid_children_to_proto(render, l, opacity),
        Some(l) if l.layout == Layout::Stack => stack_children_to_proto(render, opacity),
        _ => render
            .children
            .iter()
            .filter_map(|child| plan_to_proto_in(child, &child_parent, opacity))
            .collect(),
    };
    // Item 5: inner-scroll runtime plan, mirroring production's
    // `emit_box` scroll arm (frame_render.rs:1614-1645). The retained
    // handle/owner are wired to the view-owned registry afterwards by
    // [`patch_scroll_handles`] (in `prototype_content`); standalone test
    // canvases keep these fresh values. Scrollers always clip their
    // children (`clip_children: true` above), like production's
    // overflow mapping.
    let scroll = match &layout {
        Some(l) if l.scroll != Scroll::None => Some(ProtoScroll {
            registry_key: scroll_registry_key(&render.element_id),
            element_id: render.element_id.clone(),
            mode: overflow_mode(l.scroll),
            handle: ScrollHandle::new(),
            owner: Rc::new(RefCell::new(OwnerHitState::default())),
            metrics: CustomScrollMetrics::default(),
            padding: l.padding,
            scrollbar: make_scrollbar_plan(&render.paint, l.scroll, opacity),
        }),
        _ => None,
    };
    Some(ProtoNode::Box(ProtoBox {
        path: render.node_path.clone(),
        style,
        background,
        border,
        radius,
        shadows,
        clip_children: true,
        scroll,
        children,
    }))
}

/// Plan the native scrollbar of a scroller, mirroring production's
/// `make_scrollbar` (frame_render.rs:1726-1780). `None` when the
/// resolved visibility is `none` — production renders NO scrollbar
/// element then (the `?` in `make_scrollbar`). A scroller with no
/// resolved scrollbar composite gets the default `Hover` mode so it
/// stays draggable, exactly like production. Colors carry the
/// accumulated group opacity (GPUI multiplies `element_opacity` down
/// the tree; the custom path bakes it into each color). Width/radius
/// stay LOGICAL px here — the plan is built at scale 1.0 — and are
/// multiplied by the zoom scale only when the native scrollbar is
/// created ([`build_native_scrollbar`]).
fn make_scrollbar_plan(
    paint: &PaintPlan,
    scroll: Scroll,
    opacity: f32,
) -> Option<ProtoScrollbarPlan> {
    let axis = match scroll {
        Scroll::Vertical => ScrollbarAxis::Vertical,
        Scroll::Horizontal => ScrollbarAxis::Horizontal,
        _ => ScrollbarAxis::Both,
    };
    match &paint.scrollbar {
        Some(scrollbar) => {
            let mode = scrollbar_mode(scrollbar.visibility)?;
            Some(ProtoScrollbarPlan {
                axis,
                mode,
                thumb: scrollbar.thumb.map(|c| Hsla::from(c).opacity(opacity)),
                track: scrollbar.track.map(|c| Hsla::from(c).opacity(opacity)),
                width: scrollbar.width,
                radius: scrollbar.radius,
            })
        }
        None => Some(ProtoScrollbarPlan {
            axis,
            mode: ScrollbarMode::Hover,
            thumb: None,
            track: None,
            width: None,
            radius: None,
        }),
    }
}

/// The gpui-base [`ScrollbarHandle`] of a custom scroller (item 5):
/// viewport and max are read LIVE from the shared metrics `Rc`s
/// (published at the scroller's prepaint, before the scrollbar
/// prepaints), while offset/set_offset delegate to the retained
/// [`ScrollHandle`] — the same handle the scroll router writes, so
/// thumb drags and wheel routing move one shared offset. content_size
/// mirrors gpui-base's own `ScrollHandle` impl: viewport + max.
#[derive(Clone)]
struct ProtoScrollbarHandle {
    handle: ScrollHandle,
    metrics: CustomScrollMetrics,
}

impl ScrollbarHandle for ProtoScrollbarHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        *self.metrics.viewport.borrow()
    }

    fn offset(&self) -> Point<Pixels> {
        self.handle.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.handle.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let viewport = self.metrics.viewport.borrow();
        let max = self.metrics.max_offset.borrow();
        size(viewport.size.width + max.x, viewport.size.height + max.y)
    }
}

/// Build the fresh native gpui-base scrollbar of one scroller plan
/// (item 5), mirroring production's `make_scrollbar` styling. Created
/// every frame in `request_layout`; the stable namespaced id (same
/// construction as production's) keeps each scroller's `ScrollbarState`
/// independent — gpui-base keys that state by the global element id,
/// and the default id would be the shared call-site `CodeLocation`.
/// EXPLICIT IR width/radius are logical px and are multiplied by the
/// zoom scale HERE, the only place the scale enters the scrollbar;
/// gpui-base defaults (no explicit width/radius) stay screen-space.
fn build_native_scrollbar(
    scroll: &ProtoScroll,
    plan: &ProtoScrollbarPlan,
    scale: f32,
) -> Scrollbar {
    let handle = ProtoScrollbarHandle {
        handle: scroll.handle.clone(),
        metrics: scroll.metrics.clone(),
    };
    let mut bar = match plan.axis {
        ScrollbarAxis::Vertical => Scrollbar::vertical(&handle),
        ScrollbarAxis::Horizontal => Scrollbar::horizontal(&handle),
        ScrollbarAxis::Both => Scrollbar::new(&handle),
    };
    bar = bar.id(ElementId::Name(
        namespaced_element_id(&scroll.element_id, "scrollbar").into(),
    ));
    bar = bar.mode(plan.mode);
    bar = bar.styles(|styles| {
        let mut styles = styles;
        if let Some(thumb) = plan.thumb {
            styles = styles.thumb(|t| t.bg(thumb));
        }
        if let Some(track) = plan.track {
            styles = styles.track(|t| t.bg(track));
        }
        if let Some(width) = plan.width {
            let w = px(width * scale);
            styles = styles.thumb(|t| t.width(w)).track(|t| t.width(w));
        }
        if let Some(radius) = plan.radius {
            styles = styles.thumb(|t| t.radius(px(radius * scale)));
        }
        styles
    });
    bar
}

/// Convert the children of a `layout: "grid"` box into row/cell wrapper
/// Groups, mirroring production's grid emit arm
/// (frame_render.rs:1546-1577).
///
/// Chunking runs over the PLAN child list (`render.children`) — hidden
/// children were already filtered at plan time
/// (frame_render.rs:1055-1075), so they consume no cell — never over the
/// converted list: a child that fails conversion (a text leaf carrying
/// box paint — the remaining envelope skip) still keeps its cell as an
/// EMPTY Group, exactly like production creates a cell div per plan child
/// (frame_render.rs:1559-1575). Placeholders CONVERT
/// ([`placeholder_to_proto`]) and occupy their cell like production's
/// placeholder div. Re-chunking the converted list would shift every
/// following child into an earlier cell.
fn grid_children_to_proto(render: &NodeRender, layout: &BoxRender, opacity: f32) -> Vec<ProtoNode> {
    let columns = layout.columns.len().max(1);
    let mut rows = Vec::new();
    for (start, count) in grid_row_chunks(render.children.len(), columns) {
        let mut row_style = base_style();
        row_style.display = Display::Flex;
        row_style.flex_direction = FlexDirection::Row;
        // Production row div: `.flex().flex_row().flex_shrink(0.0)` plus
        // `gap_x(col_gap)` (frame_render.rs:1553-1556); base_style
        // already disables shrinking.
        if let Some(col_gap) = layout.col_gap {
            row_style.gap.width = DefiniteLength::from(px(col_gap));
        }
        let mut cells = Vec::with_capacity(count);
        for (offset, child) in render.children[start..start + count].iter().enumerate() {
            // Track lookup by position WITHIN the row — the track list
            // repeats per row (frame_render.rs:1561-1566); the
            // `unwrap_or` is the same totality guard production uses for
            // hand-built plans.
            let track = layout
                .columns
                .get(offset)
                .copied()
                .unwrap_or(TrackSpec::Fill);
            let mut cell_style = base_style();
            cell_style.display = Display::Flex;
            cell_style.flex_direction = FlexDirection::Column;
            // Production cell: `w(px(v))` / `flex_1()` /
            // `min_w(px(min)).flex_1()`, always `flex_shrink(0.0)`
            // (frame_render.rs:1567-1573). base_style already disables
            // shrinking; `flex_1` semantics are grow 1 + zero basis.
            match track {
                TrackSpec::Fixed(v) => cell_style.size.width = Length::from(px(v)),
                TrackSpec::Fill => {
                    cell_style.flex_grow = 1.0;
                    cell_style.flex_basis = Length::Definite(DefiniteLength::Fraction(0.0));
                }
                TrackSpec::AdaptiveMin(min) => {
                    cell_style.min_size.width = Length::from(px(min));
                    cell_style.flex_grow = 1.0;
                    cell_style.flex_basis = Length::Definite(DefiniteLength::Fraction(0.0));
                }
            }
            // A child that fails conversion keeps its cell as an empty
            // Group; placeholders convert and fill their cell (see the
            // doc comment above).
            let children = plan_to_proto_in(child, &ParentCtx::Grid, opacity)
                .into_iter()
                .collect();
            cells.push(ProtoNode::Group(ProtoGroup {
                path: format!("{}/cell:{}", render.node_path, start + offset),
                style: cell_style,
                children,
            }));
        }
        rows.push(ProtoNode::Group(ProtoGroup {
            path: format!("{}/row:{}", render.node_path, start),
            style: row_style,
            children: cells,
        }));
    }
    rows
}

/// Convert the children of a `layout: "stack"` box into placement wrapper
/// Groups, mirroring production's stack emit arm (frame_render.rs:1579-1611).
///
/// Each child's placement is ALREADY resolved in its plan
/// (`NodeRender.stack`, via `resolve_stack_placement` at plan time);
/// like production's emit (which passes an empty stack id,
/// frame_render.rs:1588-1590), conversion never re-resolves anchors.
/// Mirrors production's per-child dispatch exactly
/// (frame_render.rs:1592-1612): `Hidden` emits nothing (absent);
/// `Placeholder` converts and renders IN FLOW with no stack wrapper
/// (production passes `ParentCtx::Leaf` for non-Node plans and adds the
/// element directly, frame_render.rs:1598-1602); a `Node` that fails
/// conversion is skipped — the prototype's standing policy for
/// unsupported nodes; unlike a grid cell, a skipped stack child shifts
/// no sibling (every child is positioned independently).
fn stack_children_to_proto(render: &NodeRender, opacity: f32) -> Vec<ProtoNode> {
    // Emit-time precedent: the placement is already resolved, so the
    // stack id is empty (frame_render.rs:1588-1590).
    let stack_parent = ParentCtx::Stack {
        stack_id: String::new(),
    };
    let leaf_parent = ParentCtx::Leaf;
    let mut children = Vec::new();
    for child in &render.children {
        // Production passes the stack context only to Node plans; every
        // other plan (placeholder) gets the leaf context
        // (frame_render.rs:1592-1596).
        let child_parent = if matches!(child, NodePlan::Node(_)) {
            &stack_parent
        } else {
            &leaf_parent
        };
        let Some(converted) = plan_to_proto_in(child, child_parent, opacity) else {
            // Hidden (and any unconvertible node) is absent, like
            // production's `emit_node` returning None.
            continue;
        };
        let NodePlan::Node(child_render) = child else {
            // Placeholder: production adds it in flow with NO stack
            // wrapper (frame_render.rs:1598-1602).
            children.push(converted);
            continue;
        };
        let placement = child_render
            .stack
            .clone()
            .unwrap_or(StackPlacement::Center { offset: (0.0, 0.0) });
        children.push(wrap_stack_child_proto(
            &child_render.node_path,
            converted,
            &placement,
        ));
    }
    children
}

/// Port of production's `wrap_stack_child` (frame_render.rs:1653-1692):
/// wrap one converted stack child in its absolutely-positioned wrapper
/// Group. `Parent` anchors at the stack parent's top-left corner at the
/// (logical) offset; `Center` fills the stack box and centers the child,
/// with a non-zero offset applied through an inner RELATIVE wrapper
/// (margins would shift by half — production comment,
/// frame_render.rs:1648-1652). Wrappers are pure layout scaffolding: no
/// paint, no hitbox, no clip. Offsets arrive logical (the prototype plans
/// at scale 1.0) and scale at paint time like every other metric.
fn wrap_stack_child_proto(path: &str, child: ProtoNode, placement: &StackPlacement) -> ProtoNode {
    match placement {
        StackPlacement::Parent { offset } => {
            // Production: `div().absolute().left(px).top(px)` — a plain
            // block wrapper hugging the child.
            let mut style = base_style();
            style.display = Display::Block;
            style.position = Position::Absolute;
            style.inset = Edges {
                left: Length::from(px(offset.0)),
                top: Length::from(px(offset.1)),
                ..Edges::auto()
            };
            ProtoNode::Group(ProtoGroup {
                path: format!("{path}/stack-wrap"),
                style,
                children: vec![child],
            })
        }
        StackPlacement::Center { offset } => {
            // Production: `div().absolute().size_full().flex()
            // .items_center().justify_center()`.
            let mut style = base_style();
            style.position = Position::Absolute;
            style.size = size(
                Length::Definite(DefiniteLength::Fraction(1.0)),
                Length::Definite(DefiniteLength::Fraction(1.0)),
            );
            style.display = Display::Flex;
            style.align_items = Some(AlignItems::Center);
            style.justify_content = Some(AlignContent::Center);
            let inner = if *offset != (0.0, 0.0) {
                // Production's inner `.relative().flex_shrink(0.0)
                // .left(px).top(px)` div: a relative offset that does not
                // affect the layout of any other item (taffy relative
                // positioning); base_style already disables shrinking.
                let mut inner_style = base_style();
                inner_style.display = Display::Block;
                inner_style.inset = Edges {
                    left: Length::from(px(offset.0)),
                    top: Length::from(px(offset.1)),
                    ..Edges::auto()
                };
                ProtoNode::Group(ProtoGroup {
                    path: format!("{path}/stack-wrap/offset"),
                    style: inner_style,
                    children: vec![child],
                })
            } else {
                child
            };
            ProtoNode::Group(ProtoGroup {
                path: format!("{path}/stack-wrap"),
                style,
                children: vec![inner],
            })
        }
    }
}

/// Build the paint-time linear gradient background with `opacity`
/// multiplied into every stop's alpha. Mirrors
/// `frame_render::gradient_background` (same angle normalization and
/// two-stop shape) plus the prototype's color-level opacity; returns
/// `None` for any shape GPUI cannot represent (the production planner
/// substitutes the flat fallback for those before conversion).
fn proto_gradient_background(
    gradient: &super::presentation::ResolvedGradient,
    opacity: f32,
) -> Option<Background> {
    if !super::frame_render::gradient_is_paintable(gradient) {
        return None;
    }
    let angle = gradient.angle.rem_euclid(360.0);
    let [first, second] = &gradient.stops[..] else {
        return None;
    };
    Some(gpui_kit::linear_gradient(
        angle,
        gpui_kit::linear_color_stop(Hsla::from(first.color).opacity(opacity), first.position),
        gpui_kit::linear_color_stop(Hsla::from(second.color).opacity(opacity), second.position),
    ))
}

/// Apply one IR sizing spec to a logical style, mirroring production's
/// `apply_one_size` (frame_render.rs:1428-1474) per parent context:
/// `Fixed` sets the axis size and `Hug` stays auto under every parent;
/// `Fill` under the viewport (frame root) becomes `w_full`/`h_full`
/// (100% of the parent), on a flex parent's main axis becomes `flex_1()`
/// semantics (grow 1 + zero basis, shrink disabled by `base_style`), on
/// the cross axis becomes `align_self: stretch`, in a grid cell leaves
/// the width to the cell track (a fill height stretches across the row),
/// in a stack becomes `size_full()` (100% on both axes), and under a
/// leaf parent applies nothing.
fn apply_size(style: &mut Style, spec: &SizeSpec, horizontal: bool, parent: &ParentCtx) {
    match spec {
        SizeSpec::Fixed(v) => {
            if horizontal {
                style.size.width = Length::from(px(*v));
            } else {
                style.size.height = Length::from(px(*v));
            }
        }
        SizeSpec::Fill => match parent {
            ParentCtx::Viewport => {
                if horizontal {
                    style.size.width = Length::Definite(DefiniteLength::Fraction(1.0));
                } else {
                    style.size.height = Length::Definite(DefiniteLength::Fraction(1.0));
                }
            }
            ParentCtx::Flex { main_horizontal } => {
                let is_main = horizontal == *main_horizontal;
                if is_main {
                    style.flex_grow = 1.0;
                    style.flex_basis = Length::Definite(DefiniteLength::Fraction(0.0));
                } else {
                    style.align_self = Some(AlignItems::Stretch);
                }
            }
            ParentCtx::Grid => {
                // The grid cell wrapper applies the track sizing to the
                // cell width; a fill height stretches across the row
                // (frame_render.rs:1460-1466).
                if !horizontal {
                    style.align_self = Some(AlignItems::Stretch);
                }
            }
            ParentCtx::Stack { .. } => {
                // Production maps stack-child Fill to `size_full()`
                // (frame_render.rs:1467-1470): 100% on both axes.
                if horizontal {
                    style.size.width = Length::Definite(DefiniteLength::Fraction(1.0));
                } else {
                    style.size.height = Length::Definite(DefiniteLength::Fraction(1.0));
                }
            }
            ParentCtx::Leaf => {}
        },
        SizeSpec::Hug => {}
    }
}

/// Prototype fallback for text whose IR carries no resolved font size
/// or line height. Production falls through to the gpui-component
/// `Label` default (frame_render `make_label` applies nothing when the
/// plan has no size); the custom glyph path cannot replicate that
/// component default, so this explicit constant is used instead. This
/// is a documented divergence, not production fidelity.
const PROTOTYPE_FALLBACK_FONT_SIZE: f32 = 16.0;
const PROTOTYPE_FALLBACK_LINE_HEIGHT_RATIO: f32 = 1.5;

/// Convert one production text render plan into a prototype text leaf.
/// Multiline content (explicit `\n`) and `font_weight`/`font_family`
/// are supported: shaping goes through `shape_text` and font matching
/// happens inside the text system, so nothing here can panic on
/// newlines. `\r` is NOT rejected — it flows into the text system
/// exactly like production (`shape_text` splits only on `\n`, gpui
/// text_system.rs:920). Text sizing props (fixed/fill/hug, min/max)
/// are applied like production's `apply_sizing`; alignment follows the
/// parent like production's plain `div()` (no forced `align_self`).
fn text_to_proto(
    render: &NodeRender,
    text: &TextRender,
    parent: &ParentCtx,
    inherited_opacity: f32,
) -> Option<ProtoNode> {
    let font_size = text
        .font_size
        .or_else(|| render.paint.typography.as_ref().and_then(|t| t.font_size))
        .unwrap_or(PROTOTYPE_FALLBACK_FONT_SIZE);
    let line_height = text
        .line_height
        .or(render.paint.line_height)
        .or_else(|| render.paint.typography.as_ref().and_then(|t| t.line_height))
        .unwrap_or(font_size * PROTOTYPE_FALLBACK_LINE_HEIGHT_RATIO);
    let color = render
        .paint
        .color
        .map(Hsla::from)
        .unwrap_or_else(|| Hsla::from(FALLBACK_TEXT_COLOR))
        .opacity(inherited_opacity);
    // The run font, built exactly like production's `make_label`
    // (frame_render.rs:1476-1495) maps the plan onto the Label style:
    // family/weight are applied only when the plan carries them,
    // otherwise the defaults (`.SystemUIFont`, weight 400) apply — which
    // is `Font::default()`. `TextRender` already carries the values
    // merged from the typography composite by `plan_text`
    // (frame_render.rs:1204-1207). Font matching itself is deferred to
    // the text system (`resolve_font`) at shape time, as in production.
    let mut font = Font::default();
    if let Some(family) = &text.font_family {
        font.family = SharedString::from(family.as_str());
    }
    if let Some(weight) = text.font_weight {
        font.weight = FontWeight::from(weight);
    }
    let mut style = base_style();
    apply_size(&mut style, &render.width, true, parent);
    apply_size(&mut style, &render.height, false, parent);
    if let Some(v) = render.min_width {
        style.min_size.width = Length::from(px(v));
    }
    if let Some(v) = render.max_width {
        style.max_size.width = Length::from(px(v));
    }
    if let Some(v) = render.min_height {
        style.min_size.height = Length::from(px(v));
    }
    if let Some(v) = render.max_height {
        style.max_size.height = Length::from(px(v));
    }
    Some(ProtoNode::Text(ProtoText {
        path: render.node_path.clone(),
        style,
        content: SharedString::from(text.content.clone()),
        font_size: px(font_size),
        line_height: px(line_height),
        color,
        font,
    }))
}

// ------------------------------------------------------------------
// Test observation probe
// ------------------------------------------------------------------

/// Shared observation state for tests: measurement-count instrumentation
/// and the hitboxes/screen rects emitted during prepaint.
#[derive(Debug, Default)]
pub struct Probe {
    /// Number of times a text measure closure ran (layout instrumentation).
    pub measure_count: Cell<usize>,
    /// Hitboxes inserted during the last prepaint, in insertion order.
    pub hitboxes: RefCell<Vec<Hitbox>>,
    /// `(path, screen rect)` pairs from the last prepaint.
    pub screen_rects: RefCell<Vec<(String, Bounds<Pixels>)>>,
    /// `(path, logical rect)` pairs from the last prepaint.
    pub logical_rects: RefCell<Vec<(String, Bounds<Pixels>)>>,
    /// `(path, painted border width in GPUI logical px, border style)`
    /// pairs emitted during the last paint, for chrome-hairline vs
    /// IR-border and line-style observations.
    pub painted_borders: RefCell<Vec<(String, f32, gpui_kit::BorderStyle)>>,
    /// Node paths and paint phases in paint emission order from the
    /// last paint (vectors are cleared at the start of every paint).
    pub paint_order: RefCell<Vec<(String, PaintPhase)>>,
    /// `(path, effective content-mask bounds)` per painted quad, for
    /// overflow-clipping observations.
    pub paint_clips: RefCell<Vec<(String, Bounds<Pixels>)>>,
    /// `(path, effective content-mask bounds)` at drop-shadow paint
    /// time. Shadows paint in the ANCESTOR mask — before the node's own
    /// `with_content_mask` — so the exterior shadow is not clipped by
    /// the node's own bounds; unlike `paint_clips` (recorded at
    /// background-quad paint time, inside the own mask), this records
    /// the mask the shadow actually paints under.
    pub shadow_clips: RefCell<Vec<(String, Bounds<Pixels>)>>,
    /// Number of glyphs emitted through `paint_glyph` during the last
    /// paint (cleared at the start of every paint, like the vectors).
    pub glyph_count: Cell<usize>,
}

// ------------------------------------------------------------------
// The custom canvas element
// ------------------------------------------------------------------

/// A custom application-rendered canvas element. Lays out a [`ProtoNode`]
/// tree with standard GPUI layout at the LOGICAL (unscaled) size and
/// emits scaled quads/glyphs/hitboxes at paint time.
#[derive(Clone)]
pub struct CustomCanvas {
    element_id: ElementId,
    scale: f32,
    /// Unscaled logical content size.
    logical_size: Size<Pixels>,
    /// The logical content tree (root box at content origin).
    root: ProtoNode,
    /// Optional test observation probe.
    probe: Option<Rc<Probe>>,
    /// Shared prepaint sequence counter for owner hitboxes (item 5).
    /// The production hook passes the view's counter
    /// (`with_owner_counter`) so custom scrollers allocate sequences in
    /// the same order space as the board's native [`OwnerHitbox`];
    /// [`CustomCanvas::new`] creates a standalone counter for tests.
    owner_counter: Rc<Cell<u64>>,
}

impl CustomCanvas {
    /// Create a canvas element. `logical_size` is the unscaled content
    /// size; `scale` is the zoom factor applied at paint/hitbox time.
    pub fn new(
        element_id: impl Into<ElementId>,
        scale: f32,
        logical_size: Size<Pixels>,
        root: ProtoNode,
    ) -> Self {
        Self {
            element_id: element_id.into(),
            scale,
            logical_size,
            root,
            probe: None,
            owner_counter: Rc::new(Cell::new(0)),
        }
    }

    /// Share the view-owned owner-hitbox sequence counter (item 5,
    /// production hook only): custom scroller prepaints allocate
    /// router sequences in the same order space as the native board
    /// scroll area's [`OwnerHitbox`].
    pub(crate) fn with_owner_counter(mut self, counter: Rc<Cell<u64>>) -> Self {
        self.owner_counter = counter;
        self
    }

    /// Attach a test observation probe (tests only).
    #[cfg(test)]
    pub fn with_probe(mut self, probe: Rc<Probe>) -> Self {
        self.probe = Some(probe);
        self
    }

    /// Set the zoom scale (the logical tree is unchanged; tests only).
    #[cfg(test)]
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// Replace the logical content tree (tests only; used to verify
    /// measure-key invalidation when text inputs change).
    #[cfg(test)]
    pub fn set_root(&mut self, root: ProtoNode) {
        self.root = root;
    }
}

/// A logical layout node with its paint data and children in TREE
/// ORDER (parents before children, siblings forward) — the order GPUI
/// paints and hit-tests. Built post-order only to obtain child
/// `LayoutId`s; the stored structure is pre-order.
struct LogicalNode {
    path: String,
    layout_id: LayoutId,
    paint: NodePaint,
    /// The fresh native scrollbar element of this scroller (item 5),
    /// created in `request_layout` and driven exactly once per frame
    /// (prepaint here, paint in `paint_tree`). Moved into the
    /// [`PaintNode`] at prepaint.
    scrollbar: Option<AnyElement>,
    children: Vec<LogicalNode>,
}

#[derive(Clone)]
enum NodePaint {
    Box {
        background: Option<Background>,
        border: Option<ProtoBorder>,
        radius: f32,
        shadows: Vec<BoxShadow>,
        /// See [`ProtoBox::clip_children`].
        clip_children: bool,
        /// Inner-scroll runtime plan (item 5); `Some` for scrollers.
        scroll: Option<ProtoScroll>,
    },
    Text(TextSpec),
    /// Pure layout scaffolding (grid row/cell and stack placement
    /// wrappers): participates in layout only — no quad, no hitbox, no
    /// content mask — matching production's plain wrapper Divs.
    Group,
    /// Paint-only screen-space chrome (the rect-only label chip): the
    /// zero-size absolute LayoutId satisfies the tree structure only;
    /// prepaint/paint derive the rect from the parent's screen rect
    /// plus constant screen-space metrics resolved from rem ratios.
    Chrome(ProtoChrome),
}

#[derive(Clone)]
struct TextSpec {
    content: SharedString,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
    font: Font,
}

/// State carried from request_layout to prepaint.
pub struct RequestState {
    /// Root of the scale-free logical tree (layout computed in prepaint).
    logical_root: LayoutId,
    tree: LogicalNode,
}

/// A paint-ready node in tree order: screen rect, paint data and (for
/// text) the shaped lines at the logical font size plus screen origin.
/// One `WrappedLine` per explicit `\n`-separated line (no auto-wrap:
/// `shape_text` is called with `wrap_width: None`, so wrap boundaries
/// are always empty, gpui text_system/line_layout.rs:836-841).
struct PaintNode {
    path: String,
    screen: Bounds<Pixels>,
    paint: NodePaint,
    shaped: Option<(Vec<gpui_kit::WrappedLine>, Point<Pixels>)>,
    /// The native scrollbar element, moved from the [`LogicalNode`] at
    /// prepaint and painted after the children, before the logical
    /// border (item 5).
    scrollbar: Option<AnyElement>,
    children: Vec<PaintNode>,
}

/// State carried from prepaint to paint.
pub struct PrepaintState {
    tree: PaintNode,
}

/// Key for text measurement. Deliberately EXCLUDES the zoom scale: while
/// the key is unchanged, `request_keyed_measured_layout` reuses the
/// previously measured size without calling the measure closure again.
/// The whole `Font` (family/weight/style/features) is part of the key
/// because any of them can change the shaped result; like production's
/// `TextMeasure` (gpui elements/text.rs:616-645), a font change must
/// re-measure. Known limitation: gpui's `font_generation()` is
/// `pub(crate)` (text_system.rs:757), so loading new fonts mid-session
/// cannot invalidate this key — the internal line-layout cache
/// self-invalidates (line_layout.rs:808) but a keyed size could go
/// stale, the same edge production solves with its own generation
/// counter (elements/text.rs:622,853).
#[derive(Debug, Clone, PartialEq)]
struct TextKey {
    path: String,
    content: String,
    font_size: f32,
    line_height: f32,
    font: Font,
}

impl Element for CustomCanvas {
    type RequestLayoutState = RequestState;
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        // A stable element id keeps the GPUI layout scope (and therefore
        // the cross-frame layout cache) stable across zoom changes.
        Some(self.element_id.clone())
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
        // The element's own layout node carries the SCALED size so the
        // surrounding scroll container sizes and clamps correctly. Its
        // style changes with zoom; the logical tree below does not.
        let mut own_style = Style::default();
        own_style.size = size(
            Length::from(px(self.logical_size.width.as_f32() * self.scale)),
            Length::from(px(self.logical_size.height.as_f32() * self.scale)),
        );
        // Item 5: build the logical tree FIRST so the native
        // scrollbars' layout ids can be requested as absolute children
        // of the element's own layout node (computed by the standard
        // layout pass together with it).
        let mut scrollbar_layout_ids = Vec::new();
        let (logical_root, tree) = build_logical_tree(
            &self.root,
            window,
            cx,
            self.probe.clone(),
            self.scale,
            &mut scrollbar_layout_ids,
        );
        let own = window.request_layout(own_style, scrollbar_layout_ids, cx);
        (own, RequestState { logical_root, tree })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Compute the logical (unscaled) layout tree once per frame and
        // read back the logical bounds of every node.
        window.compute_layout(
            request_layout.logical_root,
            size(
                AvailableSpace::Definite(self.logical_size.width),
                AvailableSpace::Definite(self.logical_size.height),
            ),
            cx,
        );
        let root_origin = window.layout_bounds(request_layout.logical_root).origin;
        let element_origin = bounds.origin;
        let scale = self.scale;

        let mut hitboxes = Vec::new();
        let mut logical_rects = Vec::new();
        let mut screen_rects = Vec::new();
        // Clip everything to this element's (scaled) bounds. Per-box
        // masks nest inside (`with_content_mask` intersects with the
        // current mask, gpui window.rs:4972-4987), and every hitbox
        // captures the mask active at insertion (window.rs:6287-6294),
        // so hit-testing intersects hitbox bounds with ancestor clips
        // (window.rs:1188-1189). Hitboxes are inserted in tree order,
        // so reverse hit-test order gives later siblings priority.
        let mask = gpui_kit::ContentMask { bounds };
        let owner_counter = self.owner_counter.clone();
        let tree = window.with_content_mask(Some(mask), |window| {
            prepaint_tree(
                &mut request_layout.tree,
                window,
                cx,
                root_origin,
                element_origin,
                scale,
                Point::default(),
                &owner_counter,
                bounds,
                &mut hitboxes,
                &mut logical_rects,
                &mut screen_rects,
            )
        });

        if let Some(probe) = &self.probe {
            *probe.hitboxes.borrow_mut() = hitboxes;
            *probe.screen_rects.borrow_mut() = screen_rects;
            *probe.logical_rects.borrow_mut() = logical_rects;
        }

        PrepaintState { tree }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scale = self.scale;
        let probe = self.probe.clone();
        // Per-frame probe reset: paint vectors describe THIS frame only.
        if let Some(probe) = &probe {
            probe.paint_order.borrow_mut().clear();
            probe.paint_clips.borrow_mut().clear();
            probe.shadow_clips.borrow_mut().clear();
            probe.painted_borders.borrow_mut().clear();
            probe.glyph_count.set(0);
        }
        // Clip all emitted primitives to this element's (scaled) bounds;
        // per-box masks nest inside (with_content_mask intersects).
        let mask = gpui_kit::ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            paint_tree(window, cx, &mut prepaint.tree, scale, &probe);
        });
    }
}

/// Recursively request the logical (scale-free) layout tree, post-order:
/// children first so parents can reference their `LayoutId`s. Text nodes
/// use `request_keyed_measured_layout` with a scale-excluding key.
///
/// Item 5: a scroller box also creates its fresh native scrollbar here
/// (the canvas stays `Clone` and stores no `AnyElement`); the
/// scrollbar's `LayoutId` is collected into `scrollbar_layout_ids` so the
/// caller can request it as an absolute child of the element's OWN
/// (screen-space) layout node — computed by the standard layout pass.
/// The scrollbar's own layout bounds are irrelevant to its positioning
/// (it reads the viewport from the custom handle's published metrics).
fn build_logical_tree(
    node: &ProtoNode,
    window: &mut Window,
    cx: &mut App,
    probe: Option<Rc<Probe>>,
    scale: f32,
    scrollbar_layout_ids: &mut Vec<LayoutId>,
) -> (LayoutId, LogicalNode) {
    match node {
        ProtoNode::Box(b) => {
            let mut child_ids = Vec::with_capacity(b.children.len());
            let mut children = Vec::with_capacity(b.children.len());
            for child in &b.children {
                let (id, child_node) = build_logical_tree(
                    child,
                    window,
                    cx,
                    probe.clone(),
                    scale,
                    scrollbar_layout_ids,
                );
                child_ids.push(id);
                children.push(child_node);
            }
            let layout_id = window.request_layout(b.style.clone(), child_ids, cx);
            // Item 5: fresh native scrollbar for this scroller, driven
            // exactly once per frame (request_layout here, prepaint and
            // paint from the canvas phase methods at the same element-id
            // stack depth, so the Drawable phase machine and its
            // global-id debug asserts stay symmetric).
            let mut scrollbar = None;
            if let Some(scroll) = &b.scroll
                && let Some(plan) = &scroll.scrollbar
            {
                let bar = build_native_scrollbar(scroll, plan, scale);
                let mut any = bar.into_any_element();
                let bar_layout = any.request_layout(window, cx);
                scrollbar_layout_ids.push(bar_layout);
                scrollbar = Some(any);
            }
            (
                layout_id,
                LogicalNode {
                    path: b.path.clone(),
                    layout_id,
                    paint: NodePaint::Box {
                        background: b.background.clone(),
                        border: b.border.clone(),
                        radius: b.radius,
                        shadows: b.shadows.clone(),
                        clip_children: b.clip_children,
                        scroll: b.scroll.clone(),
                    },
                    scrollbar,
                    children,
                },
            )
        }
        ProtoNode::Text(t) => {
            let key = TextKey {
                path: t.path.clone(),
                content: t.content.to_string(),
                font_size: t.font_size.as_f32(),
                line_height: t.line_height.as_f32(),
                font: t.font.clone(),
            };
            let measure_probe = probe.clone();
            let content = t.content.clone();
            let font_size = t.font_size;
            let line_height = t.line_height;
            let color = t.color;
            let font = t.font.clone();
            let layout_id = window.request_keyed_measured_layout(
                t.style.clone(),
                key,
                move |_known, _available, window, _cx| {
                    if let Some(probe) = &measure_probe {
                        probe.measure_count.set(probe.measure_count.get() + 1);
                    }
                    let run = TextRun {
                        len: content.len(),
                        font: font.clone(),
                        color,
                        ..Default::default()
                    };
                    // Multiline shaping with NO auto-wrap (wrap_width
                    // None): one WrappedLine per explicit `\n`-separated
                    // line. Text that fails to shape is measured as
                    // empty, exactly like production's TextMeasure
                    // (gpui elements/text.rs:755-763) — total, never a
                    // panic. The aggregate mirrors production's
                    // per-line sum (elements/text.rs:768-773):
                    // height accumulates line.size(line_height) (which
                    // is line_height per unwrapped line,
                    // line_layout.rs:498-506) and width is the maximum
                    // line width, ceiled.
                    let lines = window
                        .text_system()
                        .shape_text(content.clone(), font_size, &[run], None, None)
                        .unwrap_or_default();
                    let mut measured: Size<Pixels> = Size::default();
                    for line in &lines {
                        let line_size = line.size(line_height);
                        measured.height += line_size.height;
                        measured.width = measured.width.max(line_size.width).ceil();
                    }
                    measured
                },
            );
            (
                layout_id,
                LogicalNode {
                    path: t.path.clone(),
                    layout_id,
                    paint: NodePaint::Text(TextSpec {
                        content: t.content.clone(),
                        font_size: t.font_size,
                        line_height: t.line_height,
                        color: t.color,
                        font: t.font.clone(),
                    }),
                    scrollbar: None,
                    children: Vec::new(),
                },
            )
        }
        ProtoNode::Group(g) => {
            let mut child_ids = Vec::with_capacity(g.children.len());
            let mut children = Vec::with_capacity(g.children.len());
            for child in &g.children {
                let (id, child_node) = build_logical_tree(
                    child,
                    window,
                    cx,
                    probe.clone(),
                    scale,
                    scrollbar_layout_ids,
                );
                child_ids.push(id);
                children.push(child_node);
            }
            let layout_id = window.request_layout(g.style.clone(), child_ids, cx);
            (
                layout_id,
                LogicalNode {
                    path: g.path.clone(),
                    layout_id,
                    paint: NodePaint::Group,
                    scrollbar: None,
                    children,
                },
            )
        }
        ProtoNode::Chrome(c) => {
            // Zero-size absolute LayoutId: satisfies the tree structure
            // ONLY. The chip's prepaint/paint ignore logical metrics and
            // derive everything from the parent's SCREEN rect plus
            // constant screen-space values (see `prepaint_chrome`), so
            // the chip stays constant size at every zoom while its
            // anchor scales with the placement. Absolute + zero size
            // keeps it out of flow: siblings' layout is undisturbed.
            let mut style = base_style();
            style.position = Position::Absolute;
            style.size = size(Length::from(px(0.0)), Length::from(px(0.0)));
            let layout_id = window.request_layout(style, [], cx);
            (
                layout_id,
                LogicalNode {
                    path: c.path.clone(),
                    layout_id,
                    paint: NodePaint::Chrome(c.clone()),
                    scrollbar: None,
                    children: Vec::new(),
                },
            )
        }
    }
}

/// Pure part of the custom scroll-max computation (item 5): the raw
/// LOGICAL max per axis = padded content − viewport (production's
/// formula, before rounding — gpui-0.3.0 div.rs
/// `clamp_scroll_position`).
fn scroll_max_logical(
    content: Size<Pixels>,
    padding: (Pixels, Pixels),
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    point(
        px(content.width.as_f32() + padding.0.as_f32() - viewport.width.as_f32()),
        px(content.height.as_f32() + padding.1.as_f32() - viewport.height.as_f32()),
    )
}

/// Publish transform (item 5): logical max → SCREEN max = max × scale,
/// rounded to 2 decimals like production's scroll max (div.rs
/// `round_to_two_decimals`), clamped at 0 per axis.
fn publish_max_screen(max_logical: Point<Pixels>, scale: f32) -> Point<Pixels> {
    fn round2(v: f32) -> f32 {
        (v * 100.0).round() / 100.0
    }
    point(
        px(round2(max_logical.x.as_f32() * scale).max(0.0)),
        px(round2(max_logical.y.as_f32() * scale).max(0.0)),
    )
}

/// Item 5: one custom scroller's prepaint duties, mirroring the native
/// div prepaint (gpui-0.3.0 div.rs `clamp_scroll_position`). Computes
/// the content size like production (the union of the DIRECT children's
/// bounds; empty = the viewport size), adds the pixel-snapped logical
/// padding, publishes the viewport (SCREEN border box) and the max
/// offset (logical max × scale, rounded to 2 decimals, clamped at 0)
/// into the shared metrics, re-clamps the retained handle into
/// [-max, 0] BEFORE the children are mapped, and returns the
/// accumulated SCREEN offset the children must be mapped with.
///
/// DIVERGENCES from production (documented): (a) production's union
/// also includes the native scrollbar child's absolute layout bounds
/// (≈ the viewport rect), so when the content fits inside the viewport
/// production can report a small positive max (≈ padding) where this
/// path reports 0; (b) production snaps the padding in SCREEN space,
/// this path snaps the logical edges (sub-pixel differences at
/// fractional zoom).
fn prepaint_scroller(
    scroll: &ProtoScroll,
    node: &LogicalNode,
    window: &mut Window,
    screen: Bounds<Pixels>,
    logical: Bounds<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
) -> Point<Pixels> {
    // Content size: union of the direct children's LOGICAL bounds,
    // mirroring production's child_min/child_max union (div.rs:
    // 2091-2113); empty = the viewport size (production's
    // `bounds.size` branch).
    let content = if node.children.is_empty() {
        logical.size
    } else {
        let mut child_min = point(Pixels::MAX, Pixels::MAX);
        let mut child_max = Point::default();
        for child in &node.children {
            let b = window.layout_bounds(child.layout_id);
            child_min = child_min.min(&b.origin);
            child_max = child_max.max(&b.bottom_right());
        }
        size(child_max.x - child_min.x, child_max.y - child_min.y)
    };
    // Padding: the IR edges are definite logical px; snap each edge to
    // the device pixel grid like production (which snaps in screen
    // space — see the divergence note above).
    let [pt, pr, pb, pl] = scroll.padding;
    let pad_x = window.pixel_snap(px(pl)) + window.pixel_snap(px(pr));
    let pad_y = window.pixel_snap(px(pt)) + window.pixel_snap(px(pb));
    let max_logical = scroll_max_logical(content, (pad_x, pad_y), logical.size);
    let max_screen = publish_max_screen(max_logical, scale);
    // Publish into the shared metrics (read by the router at event time
    // and by the native scrollbar handle during its prepaint/paint).
    *scroll.metrics.viewport.borrow_mut() = screen;
    *scroll.metrics.max_offset.borrow_mut() = max_screen;
    // Re-clamp the retained handle into [-max, 0] BEFORE mapping the
    // children: the native div prepaint never runs for a custom
    // scroller, so this path must clamp every frame (zoom, resize and
    // content changes can shrink the max below the current offset).
    let offset = scroll.handle.offset();
    let clamped = point(
        offset.x.clamp(-max_screen.x, px(0.)),
        offset.y.clamp(-max_screen.y, px(0.)),
    );
    if clamped != offset {
        scroll.handle.set_offset(clamped);
    }
    let applied = scroll.handle.offset();
    point(scroll_offset.x + applied.x, scroll_offset.y + applied.y)
}

/// Recurse into a node's children in TREE ORDER with the accumulated
/// inner scroll offset (item 5) — factored out of [`prepaint_tree`] so
/// the borrow structure stays simple.
#[allow(clippy::too_many_arguments)]
fn prepaint_children(
    children: &mut [LogicalNode],
    window: &mut Window,
    cx: &mut App,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
    owner_counter: &Rc<Cell<u64>>,
    parent_screen: Bounds<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> Vec<PaintNode> {
    children
        .iter_mut()
        .map(|child| {
            prepaint_tree(
                child,
                window,
                cx,
                root_origin,
                element_origin,
                scale,
                scroll_offset,
                owner_counter,
                parent_screen,
                hitboxes,
                logical_rects,
                screen_rects,
            )
        })
        .collect()
}

/// Prepaint one logical node in TREE ORDER: read its logical bounds,
/// map to screen (plus the accumulated inner scroll offset, item 5),
/// insert its hitbox inside the CURRENT ancestor mask (hit-testing
/// intersects the captured content mask, gpui window.rs:
/// 1188-1189/6287-6294, so ancestor overflow clips apply to pointer
/// hit-testing; tree-order insertion gives later siblings priority under
/// reverse hit-test), shape text at the logical font size, then recurse
/// into children inside this box's screen-bounds mask — the same mask
/// structure the paint pass replays, giving overflow clipping for both
/// hit-testing and paint.
///
/// Item 5 (scrollers): a scroller registers its router hitbox and
/// allocates its paint-order sequence BEFORE its children (the same
/// helper and counter as the native `OwnerHitbox`), publishes its
/// metrics and re-clamps its handle BEFORE mapping children, and passes
/// its handle offset down as an accumulated SCREEN-px shift — the
/// scroller itself never moves; nested scrollers sum offsets. Its fresh
/// native scrollbar prepaints after the content children, inside the
/// same border-inset mask (production appends the scrollbar as the
/// scroller div's last child).
#[allow(clippy::too_many_arguments)]
fn prepaint_tree(
    node: &mut LogicalNode,
    window: &mut Window,
    cx: &mut App,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
    owner_counter: &Rc<Cell<u64>>,
    parent_screen: Bounds<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> PaintNode {
    // Paint-only chrome derives its screen rect from the PARENT's screen
    // rect plus constant screen-space metrics — never from logical layout
    // bounds (its zero-size absolute LayoutId is structure only).
    if let NodePaint::Chrome(chrome) = node.paint.clone() {
        return prepaint_chrome(
            node,
            &chrome,
            window,
            parent_screen,
            hitboxes,
            logical_rects,
            screen_rects,
        );
    }
    let logical = window.layout_bounds(node.layout_id);
    let screen = map_rect_with_offset(logical, root_origin, element_origin, scale, scroll_offset);
    // Item 5: the scroller's runtime plan (cloned out to keep the borrow
    // structure simple; the Rc/handle fields stay shared with the
    // registry entry).
    let scroll = match &node.paint {
        NodePaint::Box { scroll, .. } => scroll.clone(),
        _ => None,
    };
    // Item 5: register the router hitbox and allocate the paint-order
    // sequence BEFORE the node's own pointer hitbox and before any child
    // prepaint — the same relative order as the native OwnerHitbox
    // wrapper (the wrapper's prepaint runs before the div's).
    if let Some(scroll) = &scroll {
        OwnerHitState::register(&scroll.owner, owner_counter, screen, window);
    }
    // Scaled hitbox for pointer hit-testing (prepaint phase), inserted
    // inside the ancestor masks only (this node's own clip applies to
    // its children, matching div overflow semantics). Scaffolding Groups
    // insert NO hitbox: production's grid/stack wrapper Divs are plain
    // divs, which insert none without listeners, cursor, scroll or focus
    // (gpui div.rs `should_insert_hitbox`, div.rs:2512-2537).
    if !matches!(node.paint, NodePaint::Group) {
        let hitbox = window.insert_hitbox(screen, HitboxBehavior::Normal);
        hitboxes.push(hitbox);
    }
    logical_rects.push((node.path.clone(), logical));
    screen_rects.push((node.path.clone(), screen));
    let shaped = match &node.paint {
        NodePaint::Text(spec) => {
            // Shape once per line at the LOGICAL font size; glyphs are
            // re-emitted at the scaled origin/font size in paint. Same
            // total fallback as the measure closure: unshapeable text
            // yields no lines and paints nothing, never a panic.
            let run = TextRun {
                len: spec.content.len(),
                font: spec.font.clone(),
                color: spec.color,
                ..Default::default()
            };
            let lines = window
                .text_system()
                .shape_text(spec.content.clone(), spec.font_size, &[run], None, None)
                .unwrap_or_default();
            let screen_origin = map_point_with_offset(
                logical.origin,
                root_origin,
                element_origin,
                scale,
                scroll_offset,
            );
            Some((lines.into_iter().collect(), screen_origin))
        }
        NodePaint::Box { .. } | NodePaint::Group | NodePaint::Chrome(_) => None,
    };
    // Item 5: publish the scroller's metrics and re-clamp its handle
    // BEFORE mapping the children; descendants receive the accumulated
    // SCREEN offset (this scroller's clamped handle offset added to the
    // inherited one).
    let mut child_scroll_offset = scroll_offset;
    if let Some(scroll) = &scroll {
        child_scroll_offset =
            prepaint_scroller(scroll, node, window, screen, logical, scale, scroll_offset);
    }
    // Child kind extracted up front so no borrow of `node.paint` is held
    // across the mutable recursion.
    enum ChildKind {
        Box {
            border: Option<ProtoBorder>,
            clip: bool,
        },
        Group,
        Leaf,
    }
    let kind = match &node.paint {
        NodePaint::Box {
            border,
            clip_children,
            ..
        } => ChildKind::Box {
            border: border.clone(),
            clip: *clip_children,
        },
        NodePaint::Group => ChildKind::Group,
        NodePaint::Text(_) | NodePaint::Chrome(_) => ChildKind::Leaf,
    };
    let mut scrollbar = node.scrollbar.take();
    let children = match kind {
        ChildKind::Box { border, clip } => {
            // Clipped boxes: children are clipped to the border-inset
            // (padding) box, matching gpui's border-inset overflow mask
            // (style.rs:648-660), so overflowing or negatively-positioned
            // children cannot paint over or hold hit area over the
            // border. Non-clipping boxes (rect-only placements —
            // production's `placement_rect_element` has no overflow
            // clip): recurse inside the CURRENT ancestor mask, adding no
            // mask of their own, so the label chip may overflow the rect.
            if clip {
                let inset = border
                    .as_ref()
                    .map(|b| painted_border_width(b.space, b.logical_width, scale))
                    .unwrap_or(0.0);
                let mask = gpui_kit::ContentMask {
                    bounds: inset_bounds(screen, inset),
                };
                window.with_content_mask(Some(mask), |window| {
                    let kids = prepaint_children(
                        &mut node.children,
                        window,
                        cx,
                        root_origin,
                        element_origin,
                        scale,
                        child_scroll_offset,
                        owner_counter,
                        screen,
                        hitboxes,
                        logical_rects,
                        screen_rects,
                    );
                    // Item 5: the native scrollbar is the scroller's LAST
                    // child in production, so it prepaints after the
                    // content children inside the same border-inset mask.
                    if let Some(bar) = scrollbar.as_mut() {
                        let _ = bar.prepaint(window, cx);
                    }
                    kids
                })
            } else {
                let kids = prepaint_children(
                    &mut node.children,
                    window,
                    cx,
                    root_origin,
                    element_origin,
                    scale,
                    child_scroll_offset,
                    owner_counter,
                    screen,
                    hitboxes,
                    logical_rects,
                    screen_rects,
                );
                if let Some(bar) = scrollbar.as_mut() {
                    let _ = bar.prepaint(window, cx);
                }
                kids
            }
        }
        // Groups do not clip their children (production's wrapper Divs
        // have overflow visible): recurse inside the CURRENT ancestor
        // mask, adding no mask of their own.
        ChildKind::Group => prepaint_children(
            &mut node.children,
            window,
            cx,
            root_origin,
            element_origin,
            scale,
            child_scroll_offset,
            owner_counter,
            screen,
            hitboxes,
            logical_rects,
            screen_rects,
        ),
        ChildKind::Leaf => Vec::new(),
    };
    PaintNode {
        path: node.path.clone(),
        screen,
        paint: node.paint.clone(),
        shaped,
        scrollbar,
        children,
    }
}

#[allow(clippy::too_many_arguments)]
fn prepaint_chrome(
    node: &LogicalNode,
    chrome: &ProtoChrome,
    window: &mut Window,
    parent_screen: Bounds<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> PaintNode {
    let ChromeKind::LabelChip(chip) = &chrome.kind;
    let rem = window.rem_size().as_f32();
    let padding = px(chip.padding_rem * rem);
    let font_size = px(chip.font_size_rem * rem);
    let line_height = px(chip.line_height_rem * rem);
    // Shape once at the SCREEN font size. Same total fallback as the
    // text measure closure: unshapeable text yields no lines and paints
    // nothing, never a panic. Aggregate like the measure closure (max
    // line width ceiled, summed line heights) so any content is total.
    let run = TextRun {
        len: chip.text.len(),
        font: chip.font.clone(),
        color: chip.text_color,
        ..Default::default()
    };
    let lines = window
        .text_system()
        .shape_text(chip.text.clone(), font_size, &[run], None, None)
        .unwrap_or_default();
    let mut text_size: Size<Pixels> = Size::default();
    for line in &lines {
        let line_size = line.size(line_height);
        text_size.height += line_size.height;
        text_size.width = text_size.width.max(line_size.width).ceil();
    }
    // Chip rect: parent screen origin + constant screen offset, sized by
    // the measured text plus constant padding on every side.
    let origin = point(
        px(parent_screen.origin.x.as_f32() + chrome.offset_screen.0),
        px(parent_screen.origin.y.as_f32() + chrome.offset_screen.1),
    );
    let screen = Bounds {
        origin,
        size: size(
            px(text_size.width.as_f32() + 2.0 * padding.as_f32()),
            px(text_size.height.as_f32() + 2.0 * padding.as_f32()),
        ),
    };
    // Hitbox in the CURRENT ancestor mask (a non-clipping rect-only
    // parent added no mask of its own), so hit-testing matches paint.
    let hitbox = window.insert_hitbox(screen, HitboxBehavior::Normal);
    hitboxes.push(hitbox);
    // Probe rects: the logical rect is the zero-size absolute placeholder
    // LayoutId (structure only); the screen rect is the derived chip rect.
    logical_rects.push((node.path.clone(), window.layout_bounds(node.layout_id)));
    screen_rects.push((node.path.clone(), screen));
    // Text origin: chip origin + constant padding.
    let text_origin = point(
        px(origin.x.as_f32() + padding.as_f32()),
        px(origin.y.as_f32() + padding.as_f32()),
    );
    PaintNode {
        path: node.path.clone(),
        screen,
        paint: node.paint.clone(),
        shaped: Some((lines.into_iter().collect(), text_origin)),
        scrollbar: None,
        children: Vec::new(),
    }
}

/// Paint one node in TREE ORDER, interleaving boxes and text: a box
/// paints its background quad, then its children inside the
/// border-inset (padding) mask, then its IR border quad ON TOP of the
/// children (gpui style.rs:742-755) — so overflowing or negatively
/// positioned children can neither paint over nor hold hit area over
/// the border. Screen-space chrome borders paint AFTER the subtree as
/// an overlay inside the ancestor masks. Text paints its glyphs at the
/// scaled origin/font size. Corner radii are clamped to the quad size.
fn paint_tree(
    window: &mut Window,
    cx: &mut App,
    node: &mut PaintNode,
    scale: f32,
    probe: &Option<Rc<Probe>>,
) {
    match &node.paint {
        NodePaint::Box {
            background,
            border,
            radius,
            shadows,
            clip_children,
            ..
        } => {
            let corner_radii = scaled_corner_radii(*radius, scale, node.screen);
            // Drop shadows paint BEFORE the background quad, at the
            // current z-index (gpui window.rs:5355-5358), with every
            // metric scaled by the zoom like other IR geometry. They
            // paint in the CURRENT ANCESTOR mask — BEFORE this node's
            // own `with_content_mask` below — so the exterior shadow is
            // not clipped by the node's own bounds (production's
            // `.shadow()` paints the div's shadow outside its own
            // clip). Background, border and children stay inside the
            // own mask exactly as before.
            if !shadows.is_empty() {
                let scaled_shadows: Vec<BoxShadow> = shadows
                    .iter()
                    .map(|s| BoxShadow {
                        color: s.color,
                        offset: point(
                            px(s.offset.x.as_f32() * scale),
                            px(s.offset.y.as_f32() * scale),
                        ),
                        blur_radius: px(s.blur_radius.as_f32() * scale),
                        spread_radius: px(s.spread_radius.as_f32() * scale),
                        inset: s.inset,
                    })
                    .collect();
                if let Some(probe) = probe {
                    probe
                        .shadow_clips
                        .borrow_mut()
                        .push((node.path.clone(), window.content_mask().bounds));
                }
                window.paint_drop_shadows(node.screen, corner_radii, &scaled_shadows);
            }
            let mask = gpui_kit::ContentMask {
                bounds: node.screen,
            };
            window.with_content_mask(Some(mask), |window| {
                let background: Background = match background {
                    Some(background) => background.clone(),
                    None => transparent_black().into(),
                };
                if let Some(probe) = probe {
                    probe
                        .paint_order
                        .borrow_mut()
                        .push((node.path.clone(), PaintPhase::BoxBackground));
                    probe
                        .paint_clips
                        .borrow_mut()
                        .push((node.path.clone(), window.content_mask().bounds));
                }
                // Background-only base quad: borders paint separately,
                // after the children.
                window.paint_quad(gpui_kit::quad(
                    node.screen,
                    corner_radii,
                    background,
                    Edges::all(px(0.0)),
                    transparent_black(),
                    gpui_kit::BorderStyle::Solid,
                ));
                // Clipped boxes: children inside the border-inset
                // (padding) box mask, nested in this box's own screen
                // mask. Non-clipping boxes paint their children AFTER
                // this closure, in the current ancestor mask (see
                // below), so the label chip may overflow the rect like
                // production's `placement_rect_element`.
                if *clip_children {
                    let inset = border
                        .as_ref()
                        .map(|b| painted_border_width(b.space, b.logical_width, scale))
                        .unwrap_or(0.0);
                    let child_mask = gpui_kit::ContentMask {
                        bounds: inset_bounds(node.screen, inset),
                    };
                    window.with_content_mask(Some(child_mask), |window| {
                        for child in &mut node.children {
                            paint_tree(window, cx, child, scale, probe);
                        }
                        // Item 5: the native scrollbar paints after the
                        // content children and before the logical border,
                        // inside the same border-inset mask (production
                        // appends it as the scroller div's last child).
                        if let Some(bar) = node.scrollbar.as_mut() {
                            bar.paint(window, cx);
                        }
                    });
                }
            });
            // Non-clipping boxes (rect-only placements): children paint
            // in the CURRENT ancestor mask — no mask of this box's own —
            // after the background and before the borders, preserving
            // production's paint order (background → children → border).
            if !clip_children {
                for child in &mut node.children {
                    paint_tree(window, cx, child, scale, probe);
                }
                if let Some(bar) = node.scrollbar.as_mut() {
                    bar.paint(window, cx);
                }
            }
            // IR (logical) border painted AFTER the children, on top
            // (gpui style.rs:742-755), inside this box's own screen mask
            // (the mask stack intersects identically across closures, so
            // clipped boxes keep their previous effective mask).
            if let Some(b) = border
                && b.space == BorderSpace::Logical
            {
                let painted = painted_border_width(b.space, b.logical_width, scale);
                let mask = gpui_kit::ContentMask {
                    bounds: node.screen,
                };
                window.with_content_mask(Some(mask), |window| {
                    if let Some(probe) = probe {
                        probe.painted_borders.borrow_mut().push((
                            node.path.clone(),
                            painted,
                            b.style,
                        ));
                        probe
                            .paint_order
                            .borrow_mut()
                            .push((node.path.clone(), PaintPhase::BoxBorder));
                    }
                    window.paint_quad(gpui_kit::quad(
                        node.screen,
                        corner_radii,
                        Background::from(transparent_black()),
                        Edges::all(px(painted)),
                        Hsla::from(b.color),
                        b.style,
                    ));
                });
            }
            // Screen-space chrome outline overlay: painted after the
            // subtree, inside the ancestor masks, so no child can cover
            // it at any zoom.
            if let Some(b) = border
                && b.space == BorderSpace::Screen
            {
                if let Some(probe) = probe {
                    probe.painted_borders.borrow_mut().push((
                        node.path.clone(),
                        painted_border_width(b.space, b.logical_width, scale),
                        b.style,
                    ));
                    probe
                        .paint_order
                        .borrow_mut()
                        .push((node.path.clone(), PaintPhase::ChromeOverlay));
                }
                window.paint_quad(gpui_kit::quad(
                    node.screen,
                    corner_radii,
                    Background::from(transparent_black()),
                    Edges::all(px(b.logical_width)),
                    Hsla::from(b.color),
                    b.style,
                ));
            }
        }

        NodePaint::Text(spec) => {
            if let Some(probe) = probe {
                probe
                    .paint_order
                    .borrow_mut()
                    .push((node.path.clone(), PaintPhase::Text));
            }
            if let Some((lines, screen_origin)) = &node.shaped {
                // Replicate GPUI's baseline math (text_system/line.rs
                // `paint_line`) at the scaled size, per shaped line:
                // padding_top centers the line box, the baseline sits at
                // padding_top + ascent, line i starts i*line_height below
                // the first line, and each glyph adds its logical position
                // scaled.
                for (i, line) in lines.iter().enumerate() {
                    let padding_top = (spec.line_height - line.ascent() - line.descent()) / 2.0;
                    let baseline =
                        padding_top + line.ascent() + px(spec.line_height.as_f32() * i as f32);
                    for run in line.runs() {
                        for glyph in &run.glyphs {
                            let gx = screen_origin.x.as_f32() + glyph.position.x.as_f32() * scale;
                            let gy = screen_origin.y.as_f32()
                                + (baseline.as_f32() + glyph.position.y.as_f32()) * scale;
                            if let Some(probe) = probe {
                                probe.glyph_count.set(probe.glyph_count.get() + 1);
                            }
                            let _ = window.paint_glyph(
                                point(px(gx), px(gy)),
                                run.font_id,
                                glyph.id,
                                px(spec.font_size.as_f32() * scale),
                                spec.color,
                            );
                        }
                    }
                }
            }
        }

        // Paint-only screen-space chrome (the rect-only label chip):
        // background quad + glyphs at CONSTANT screen size — no zoom
        // scale multiplication anywhere. The rect and the shaped lines
        // were derived at prepaint from the parent's screen rect.
        NodePaint::Chrome(chrome) => {
            let ChromeKind::LabelChip(chip) = &chrome.kind;
            let rem = window.rem_size().as_f32();
            let font_size = px(chip.font_size_rem * rem);
            let line_height = px(chip.line_height_rem * rem);
            if let Some(probe) = probe {
                probe
                    .paint_order
                    .borrow_mut()
                    .push((node.path.clone(), PaintPhase::ChromeChip));
                probe
                    .paint_clips
                    .borrow_mut()
                    .push((node.path.clone(), window.content_mask().bounds));
            }
            window.paint_quad(gpui_kit::quad(
                node.screen,
                Corners {
                    top_left: px(0.0),
                    top_right: px(0.0),
                    bottom_right: px(0.0),
                    bottom_left: px(0.0),
                },
                Background::from(chip.chip_bg),
                Edges::all(px(0.0)),
                transparent_black(),
                gpui_kit::BorderStyle::Solid,
            ));
            if let Some((lines, text_origin)) = &node.shaped {
                if let Some(probe) = probe {
                    probe
                        .paint_order
                        .borrow_mut()
                        .push((node.path.clone(), PaintPhase::ChromeText));
                }
                // Same baseline math as the scaled text arm, but every
                // metric is already screen px: glyph positions and font
                // size are NOT multiplied by the zoom scale.
                for (i, line) in lines.iter().enumerate() {
                    let padding_top = (line_height - line.ascent() - line.descent()) / 2.0;
                    let baseline =
                        padding_top + line.ascent() + px(line_height.as_f32() * i as f32);
                    for run in line.runs() {
                        for glyph in &run.glyphs {
                            let gx = text_origin.x.as_f32() + glyph.position.x.as_f32();
                            let gy = text_origin.y.as_f32()
                                + baseline.as_f32()
                                + glyph.position.y.as_f32();
                            if let Some(probe) = probe {
                                probe.glyph_count.set(probe.glyph_count.get() + 1);
                            }
                            let _ = window.paint_glyph(
                                point(px(gx), px(gy)),
                                run.font_id,
                                glyph.id,
                                font_size,
                                chip.text_color,
                            );
                        }
                    }
                }
            }
        }

        // Pure layout scaffolding: no quad, no mask, no probe paint
        // entry — production's wrapper Divs paint nothing themselves.
        NodePaint::Group => {
            for child in &mut node.children {
                paint_tree(window, cx, child, scale, probe);
            }
        }
    }
}

// ------------------------------------------------------------------
// Production hook: build the prototype content for one board
// ------------------------------------------------------------------

/// The stable frame-relative path of a plan root, for diagnostics.
fn plan_root_path(plan: &NodePlan) -> String {
    match plan {
        NodePlan::Hidden => "root".to_string(),
        NodePlan::Placeholder { element_id, .. } => element_id.clone(),
        NodePlan::Node(render) => render.node_path.clone(),
    }
}

/// One placement's prototype subtree plus its renderability and the
/// diagnostics collected while building it. Factored out of
/// [`prototype_content`] so tests can inspect nodes and diagnostics
/// without a window.
struct PlacementBuild {
    node: ProtoNode,
    /// Whether this placement can use the custom path: a resolved
    /// placement whose root converts (or is intentionally hidden) or a
    /// rect-only/unresolved placement. Drives the whole-board production
    /// fallback in [`prototype_content`].
    renderable: bool,
    diags: super::diagnostics::RenderDiagnostics,
}

/// Build one placement's subtree, mirroring production's per-placement
/// dispatch in `render_board_canvas` (mod.rs): `(rect.resolved, frame)`
/// = `(true, Some(frame))` renders the frame content with no label;
/// every other case follows `placement_rect_element` (rect + label
/// chip), with the `rect.resolved` flag flowing into `placement_chrome`
/// for the contrast-aware treatment. A resolved root outside the
/// prototype envelope renders an identified fallback inside its
/// placement and pushes a `PrototypeUnsupported` diagnostic BEFORE the
/// caller logs the diagnostics. A hidden root renders an empty
/// placement (production's `emit_node` returns `None` for it), which
/// counts as renderable.
fn build_placement(
    project: &LoadedProject,
    id_prefix: &str,
    placement: &Placement,
    rect: &PlacementRect,
    colors: &ColorTokens,
) -> PlacementBuild {
    let workspace: &Workspace = &project.workspace;
    let fill = super::board_canvas::surface_fill(project, placement)
        .unwrap_or(super::board_canvas::SURFACE_FILL_FALLBACK);
    let frame = workspace
        .frames
        .iter()
        .find(|(path, _)| path == &placement.frame)
        .map(|(_, frame)| frame);
    let mut diags = super::diagnostics::RenderDiagnostics::new();
    match (rect.resolved, frame) {
        (true, Some(frame)) => {
            let ctx = EvalContext::new(
                workspace,
                &project.themes,
                &placement.frame,
                frame,
                Some(placement),
            );
            let plan = plan_frame(&ctx, 1.0, id_prefix, &mut diags);
            match &plan {
                NodePlan::Hidden => {
                    // Production emits no content for a hidden root
                    // (`emit_node` → None): the placement renders as
                    // outline + fill only. An inert empty Group mirrors
                    // that (paints nothing, lays out nothing).
                    PlacementBuild {
                        node: ProtoNode::Box(placement_proto_box(
                            id_prefix,
                            rect,
                            fill,
                            colors,
                            ProtoNode::Group(ProtoGroup {
                                path: format!("{id_prefix}/content-empty"),
                                style: base_style(),
                                children: Vec::new(),
                            }),
                        )),
                        renderable: true,
                        diags,
                    }
                }
                _ => match plan_to_proto_in(&plan, &ParentCtx::Viewport, 1.0) {
                    Some(frame_root) => PlacementBuild {
                        node: ProtoNode::Box(placement_proto_box(
                            id_prefix, rect, fill, colors, frame_root,
                        )),
                        renderable: true,
                        diags,
                    },
                    None => {
                        // Identified fallback inside the placement plus a
                        // diagnostic pushed BEFORE the caller logs.
                        diags.push(super::diagnostics::RenderDiagnostic::new(
                            plan_root_path(&plan),
                            None,
                            super::diagnostics::DiagnosticKind::PrototypeUnsupported,
                            "placement root is outside the custom-canvas prototype envelope; identified fallback rendered",
                        ));
                        let fallback = placeholder_to_proto(
                            &namespaced_element_id(id_prefix, "unsupported-root"),
                            "prototype: unsupported placement root",
                            1.0,
                        );
                        PlacementBuild {
                            node: ProtoNode::Box(placement_proto_box(
                                id_prefix, rect, fill, colors, fallback,
                            )),
                            renderable: false,
                            diags,
                        }
                    }
                },
            }
        }
        // Rect-only/unresolved or dangling frame: production's
        // `placement_rect_element` path (rect + label chip).
        _ => PlacementBuild {
            node: ProtoNode::Box(unresolved_placement_proto_box(
                id_prefix, rect, fill, colors,
            )),
            renderable: true,
            diags,
        },
    }
}

/// Placement outline border from the production semantic chrome logic:
/// contrast-aware against the IR fill and the app appearance tokens, so
/// it follows light/dark like every other piece of editor chrome.
fn placement_border(rect: &PlacementRect, fill: Rgba, colors: &ColorTokens) -> Hsla {
    super::board_canvas::placement_chrome(rect, fill, colors).border
}

/// The placement chrome box: absolutely positioned at the placement
/// rect, painting the IR surface fill as its background (production
/// paints `.bg(fill)`, board_canvas.rs:436-444) and the semantic
/// outline as a screen-space 1px hairline (1 GPUI logical px) overlay.
/// NOTE (documented divergence): the layout inset is a constant
/// 1 LOGICAL px, which becomes `scale` screen px at zoom z, whereas
/// production scales the rect and then applies a 1-SCREEN-px border;
/// the outline itself always paints as 1 screen-space px. A redesign
/// to match production exactly is NOT authorized in this prototype.
fn placement_proto_box(
    id_prefix: &str,
    rect: &PlacementRect,
    fill: Rgba,
    colors: &ColorTokens,
    frame_root: ProtoNode,
) -> ProtoBox {
    let mut placement_style = base_style();
    placement_style.display = Display::Flex;
    placement_style.flex_direction = FlexDirection::Column;
    placement_style.position = Position::Absolute;
    placement_style.inset = Edges {
        top: Length::from(px(rect.y)),
        left: Length::from(px(rect.x)),
        ..Edges::auto()
    };
    placement_style.size = size(Length::from(px(rect.w)), Length::from(px(rect.h)));
    // Constant 1-logical-px layout inset (zoom-independent); see the
    // divergence note above.
    placement_style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)));
    // Production wraps placement content in a `size_full()
    // .overflow_hidden()` div (board_canvas.rs:446-450); match its
    // clipping and automatic-minimum-0 flex behavior.
    placement_style.overflow = gpui_kit::Point {
        x: gpui_kit::Overflow::Hidden,
        y: gpui_kit::Overflow::Hidden,
    };
    ProtoBox {
        path: format!("{id_prefix}/placement"),
        style: placement_style,
        background: Some(Background::from(Hsla::from(fill))),
        border: Some(ProtoBorder {
            color: placement_border(rect, fill, colors),
            logical_width: 1.0,
            style: gpui_kit::BorderStyle::Solid,
            space: BorderSpace::Screen,
        }),
        radius: 0.0,
        shadows: Vec::new(),
        // Resolved placements clip their content like production's
        // `size_full().overflow_hidden()` content wrapper
        // (board_canvas.rs:446-450).
        clip_children: true,
        scroll: None,
        children: vec![frame_root],
    }
}

/// Build the rect-only/unresolved placement box, mirroring production's
/// `placement_rect_element` (board_canvas.rs:374-415): absolutely
/// positioned rect at the placement offset, IR surface fill background,
/// contrast-aware 1px screen-space hairline outline, and the label chip
/// as a paint-only screen-space chrome child. Unlike the resolved
/// placement box, this box does NOT clip its children
/// (`clip_children: false`, `Style.overflow` stays `Visible`) because
/// production's rect-only div has no overflow clip — the chip may
/// overflow the rect. The `rect.resolved` flag flows into
/// `placement_chrome` for the contrast-aware (destructive) treatment.
fn unresolved_placement_proto_box(
    id_prefix: &str,
    rect: &PlacementRect,
    fill: Rgba,
    colors: &ColorTokens,
) -> ProtoBox {
    let chrome = super::board_canvas::placement_chrome(rect, fill, colors);
    let mut style = base_style();
    style.display = Display::Flex;
    style.flex_direction = FlexDirection::Column;
    style.position = Position::Absolute;
    style.inset = Edges {
        top: Length::from(px(rect.y)),
        left: Length::from(px(rect.x)),
        ..Edges::auto()
    };
    style.size = size(Length::from(px(rect.w)), Length::from(px(rect.h)));
    // Same constant 1-logical-px layout inset as the resolved placement
    // box (documented divergence, see `placement_proto_box`); the chip
    // itself anchors at +1 SCREEN px (see `label_chip_chrome`).
    style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)));
    // `Style.overflow` stays `Visible` (base_style default): production's
    // rect-only div has no overflow clip (layout side of
    // `clip_children: false`).
    ProtoBox {
        path: format!("{id_prefix}/placement"),
        style,
        background: Some(Background::from(Hsla::from(fill))),
        border: Some(ProtoBorder {
            color: chrome.border,
            logical_width: 1.0,
            style: gpui_kit::BorderStyle::Solid,
            space: BorderSpace::Screen,
        }),
        radius: 0.0,
        shadows: Vec::new(),
        clip_children: false,
        scroll: None,
        children: vec![label_chip_chrome(
            namespaced_element_id(id_prefix, "placement-label"),
            rect,
            &chrome,
        )],
    }
}

/// Build the paint-only screen-space label chip for a rect-only
/// placement. Anchored at the parent placement's SCREEN origin +
/// [`CHIP_ANCHOR_INSET_SCREEN`] (production's `border_1` inset); text,
/// padding and line height are rem ratios resolved at prepaint, so the
/// chip stays constant in screen px at every zoom. Colors come from the
/// same contrast-aware [`super::board_canvas::placement_chrome`] as the
/// outline (opaque semantic chip + legible text).
fn label_chip_chrome(
    path: String,
    rect: &PlacementRect,
    chrome: &super::board_canvas::PlacementChrome,
) -> ProtoNode {
    ProtoNode::Chrome(ProtoChrome {
        path,
        offset_screen: CHIP_ANCHOR_INSET_SCREEN,
        kind: ChromeKind::LabelChip(LabelChipPlan {
            text: SharedString::from(rect.label.clone()),
            chip_bg: chrome.label_chip,
            text_color: chrome.label_text,
            padding_rem: CHIP_PADDING_REM,
            font_size_rem: CHIP_FONT_SIZE_REM,
            line_height_rem: CHIP_LINE_HEIGHT_REM,
            font: Font::default(),
        }),
    })
}

/// Build the prototype [`CustomCanvas`] for ALL placements of the board,
/// in board order (item 4). Every placement becomes one child of the
/// logical content root, so paint/hit order equals tree order (later
/// siblings on top), matching production's `content.children(...)` in
/// board order (mod.rs). Resolved placements with a loaded frame render
/// the frame content with no label; rect-only/unresolved placements (or
/// dangling frames) render the rect + screen-space label chip; resolved
/// roots outside the envelope render an identified fallback inside their
/// placement with a `PrototypeUnsupported` diagnostic. Per-placement
/// plan diagnostics are logged through `super::log_render_diagnostics`.
/// Returns `None` — keeping the production renderer via the existing
/// hook — only when NO placement is renderable (no convertible resolved
/// root and no rect-only placement); a hidden root counts as renderable
/// (empty placement, like production). Frames are planned at scale 1.0
/// (logical metrics) through the production evaluation/planning pipeline
/// and converted with [`plan_to_proto_in`]. The canvas element id and
/// the root path are board-level (generation + board path), independent
/// of the placement set or order; inner ids stay placement-namespaced.
/// Item 5: `scrolls` is the view-owned scroll registry — every scroller
/// is registered there (shared keys with the native emitter) with its
/// custom metrics override, and the canvas shares the registry's owner
/// counter so router sequences order against the board's native
/// `OwnerHitbox`.
pub fn prototype_content(
    project: &LoadedProject,
    board: &Board,
    board_path: &str,
    rects: &[PlacementRect],
    scale: f32,
    content_w: f32,
    content_h: f32,
    generation: u64,
    colors: &ColorTokens,
    scrolls: &mut ScrollRegistry<'_>,
) -> Option<CustomCanvas> {
    #[cfg(test)]
    PROTOTYPE_CONTENT_CALLS.with(|c| c.set(c.get() + 1));
    // Every placement in board order; paint/hit order = tree order.
    let mut children = Vec::with_capacity(board.frames.len());
    let mut renderable = 0usize;
    for (placement, rect) in board.frames.iter().zip(rects.iter()) {
        let id_prefix = placement_id_prefix(generation, board_path, &placement.id);
        let build = build_placement(project, &id_prefix, placement, rect, colors);
        // Per-placement plan diagnostics log (preserved): runs after
        // build_placement pushed any fallback diagnostic, so the
        // PrototypeUnsupported entry is logged too.
        super::log_render_diagnostics(&build.diags, &id_prefix);
        renderable += usize::from(build.renderable);
        children.push(build.node);
    }
    if renderable == 0 {
        // Whole-board fallback: the existing hook (mod.rs) keeps the
        // production renderer when no placement can use the custom path.
        // NO registry writes happen on this path (the walk below runs
        // only when the canvas is actually built), so the entries stay
        // native-owned and the router keeps using native max offsets.
        return None;
    }

    // Item 5 phase 2: register every scroller in the shared registry and
    // wire the retained runtime state (handle, owner hitbox state,
    // metrics override) into the scroll plans. The native emitter ran
    // earlier this frame (eager production build) and cleared any custom
    // override; this re-publishes `Some` for the custom scrollers.
    for child in &mut children {
        patch_scroll_handles(child, scrolls);
    }

    // Logical content root at (0,0) with the unscaled content size;
    // each placement box is absolutely positioned inside it at the
    // placement's logical offset. Board-level path and element id.
    let board_id = board_scroll_element_id(generation, board_path);
    let mut content_style = base_style();
    content_style.display = Display::Flex;
    content_style.flex_direction = FlexDirection::Column;
    content_style.size = size(Length::from(px(content_w)), Length::from(px(content_h)));

    let root = ProtoNode::Box(ProtoBox {
        path: format!("{board_id}/content"),
        style: content_style,
        background: None,
        border: None,
        radius: 0.0,
        shadows: Vec::new(),
        clip_children: true,
        scroll: None,
        children,
    });

    #[cfg(test)]
    PROTOTYPE_CANVAS_BUILT.with(|c| c.set(c.get() + 1));
    Some(
        CustomCanvas::new(
            custom_canvas_element_id(generation, board_path),
            scale,
            size(px(content_w), px(content_h)),
            root,
        )
        // Item 5: custom scroller prepaints allocate router sequences in
        // the same order space as the board's native OwnerHitbox.
        .with_owner_counter(scrolls.owner_counter.clone()),
    )
}

/// Item 5 phase 2: register one built subtree's scrollers in the
/// view-owned scroll registry and wire the retained runtime state into
/// their [`ProtoScroll`] plans. The registry key is the same one the
/// native emitter uses (`scroll_registry_key` of the element id), so a
/// native entry created by the eager production build earlier this frame
/// is REUSED (same retained handle — scroll position survives frames and
/// path toggles); the entry's custom-metrics override is set to the
/// plan's shared metrics `Rc`s, which the scroller's prepaint publishes
/// into every frame. Runs ONLY when the canvas is actually built (never
/// on the whole-board fallback), so a fallback frame leaves the entries
/// native-owned.
fn patch_scroll_handles(node: &mut ProtoNode, scrolls: &mut ScrollRegistry<'_>) {
    match node {
        ProtoNode::Box(b) => {
            if let Some(scroll) = &mut b.scroll {
                let board_path = scrolls.board_path.to_string();
                let entry = scrolls
                    .entries
                    .entry(scroll.registry_key.clone())
                    .or_insert_with(|| FrameScrollEntry {
                        handle: ScrollHandle::new(),
                        mode: scroll.mode,
                        board_path,
                        owner: Rc::new(RefCell::new(OwnerHitState::default())),
                        custom_metrics: None,
                    });
                entry.custom_metrics = Some(scroll.metrics.clone());
                scroll.handle = entry.handle.clone();
                scroll.owner = entry.owner.clone();
            }
            for child in &mut b.children {
                patch_scroll_handles(child, scrolls);
            }
        }
        ProtoNode::Group(g) => {
            for child in &mut g.children {
                patch_scroll_handles(child, scrolls);
            }
        }
        ProtoNode::Text(_) | ProtoNode::Chrome(_) => {}
    }
}

/// Injective, collision-free, BOARD-LEVEL element id of the prototype
/// canvas element: generation + board path (length-prefixed via
/// [`board_scroll_element_id`] + [`namespaced_element_id`]), independent
/// of the placement set or order — adding, removing or reordering
/// placements never changes the id, so GPUI element state (layout cache
/// scope) survives placement changes. Shared by the production hook and
/// the injectivity regression test so the test exercises the same
/// construction path.
fn custom_canvas_element_id(generation: u64, board_path: &str) -> ElementId {
    ElementId::Name(
        namespaced_element_id(
            &board_scroll_element_id(generation, board_path),
            "custom-canvas",
        )
        .into(),
    )
}

// ------------------------------------------------------------------
// Tests
// ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::super::frame_render::BorderPaint;
    use super::super::presentation::BorderLineStyle;
    use super::*;
    use gpui_kit::{AppContext as _, IntoElement, point, px, size};

    fn logical_rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    /// Parent context for converter tests that do not exercise
    /// parent-relative sizing: a column flex parent (the previous
    /// `parent_main_horizontal: false, parent_is_viewport: false`
    /// encoding).
    fn col_parent() -> ParentCtx {
        ParentCtx::Flex {
            main_horizontal: false,
        }
    }

    #[test]
    fn map_point_scales_around_the_element_origin() {
        // Logical content point (100, 50) with root at (10, 20) and the
        // element at (300, 400): content coords (90, 30); at scale 2.0 the
        // screen point is (300 + 180, 400 + 60) = (480, 460).
        let mapped = map_point(
            point(px(100.0), px(50.0)),
            point(px(10.0), px(20.0)),
            point(px(300.0), px(400.0)),
            2.0,
        );
        assert_eq!((mapped.x.as_f32(), mapped.y.as_f32()), (480.0, 460.0));
    }

    #[test]
    fn map_point_at_scale_one_is_a_pure_translation() {
        let mapped = map_point(
            point(px(100.0), px(50.0)),
            point(px(10.0), px(20.0)),
            point(px(300.0), px(400.0)),
            1.0,
        );
        assert_eq!((mapped.x.as_f32(), mapped.y.as_f32()), (390.0, 430.0));
    }

    #[test]
    fn map_rect_scales_origin_and_size() {
        let mapped = map_rect(
            logical_rect(100.0, 50.0, 40.0, 20.0),
            point(px(10.0), px(20.0)),
            point(px(300.0), px(400.0)),
            0.25,
        );
        // Content origin (90, 30) * 0.25 = (22.5, 7.5); size (10, 5).
        assert_eq!(
            (
                mapped.origin.x.as_f32(),
                mapped.origin.y.as_f32(),
                mapped.size.width.as_f32(),
                mapped.size.height.as_f32()
            ),
            (322.5, 407.5, 10.0, 5.0)
        );
    }

    #[test]
    fn map_rect_is_invertible_across_scales() {
        // A content point that maps to the same screen point at two scales
        // proves the mapping is a consistent similarity transform.
        let root = point(px(0.0), px(0.0));
        let element = point(px(500.0), px(500.0));
        let logical = point(px(200.0), px(100.0));
        let at_1 = map_point(logical, root, element, 1.0);
        let at_2 = map_point(logical, root, element, 2.0);
        assert_eq!((at_1.x.as_f32(), at_1.y.as_f32()), (700.0, 600.0));
        assert_eq!((at_2.x.as_f32(), at_2.y.as_f32()), (900.0, 700.0));
        // The midpoint of the content stays fixed relative to the element.
        let half = map_point(point(px(100.0), px(50.0)), root, element, 2.0);
        assert_eq!((half.x.as_f32(), half.y.as_f32()), (700.0, 600.0));
    }

    #[test]
    fn prototype_env_name_is_stable() {
        assert_eq!(PROTOTYPE_ENV, "PROTO_CANVAS_CUSTOM_CANVAS_PROTOTYPE");
    }

    #[test]
    fn plan_to_proto_skips_hidden_but_converts_placeholder() {
        // Hidden stays absent (strict false visibility).
        assert!(plan_to_proto_in(&NodePlan::Hidden, &col_parent(), 1.0).is_none());
        // Item 4: placeholders CONVERT to identified content instead of
        // being silently skipped — mirroring production's emit_node
        // placeholder arm (flex column, centered, gap 4, padding 8,
        // 1px dashed border, one label child).
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(
            &NodePlan::Placeholder {
                element_id: "x".into(),
                label: "y".into(),
            },
            &col_parent(),
            1.0,
        ) else {
            panic!("placeholder must convert");
        };
        assert_eq!(b.path, "x");
        assert_eq!(b.style.gap.width, DefiniteLength::from(px(4.0)));
        assert_eq!(b.style.gap.height, DefiniteLength::from(px(4.0)));
        assert_eq!(b.style.padding, Edges::all(DefiniteLength::from(px(8.0))));
        assert_eq!(b.style.align_items, Some(AlignItems::Center));
        assert_eq!(b.style.justify_content, Some(AlignContent::Center));
        assert_eq!(b.style.flex_direction, FlexDirection::Column);
        // BORDER QUIRK (pinned): production never sets border_color on
        // the placeholder div, and GPUI's `Style::is_border_visible`
        // requires one — so production's dashed border is never painted.
        // The converted border is transparent (invisible render) with
        // the production layout inset; no visible color is invented.
        let border = b.border.expect("placeholder border");
        assert_eq!(border.color, transparent_black());
        assert_eq!(border.logical_width, 1.0);
        assert_eq!(border.style, gpui_kit::BorderStyle::Dashed);
        assert_eq!(border.space, BorderSpace::Logical);
        assert_eq!(
            b.style.border_widths,
            Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)))
        );
        // One label child with the documented fallback font/color.
        assert_eq!(b.children.len(), 1);
        let ProtoNode::Text(t) = &b.children[0] else {
            panic!("placeholder child must be the label text");
        };
        assert_eq!(t.content, SharedString::from("y"));
        assert_eq!(t.path, namespaced_element_id("x", "label"));
        assert_eq!(t.font_size, px(PROTOTYPE_FALLBACK_FONT_SIZE));
        assert_eq!(t.color, Hsla::from(FALLBACK_TEXT_COLOR));
    }

    #[test]
    fn plan_to_proto_converts_a_simple_box_tree() {
        use super::super::frame_render::{BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec};
        use crate::primitives::{Align, Justify, Scroll};

        let leaf = NodeRender {
            node_path: "root/card".into(),
            element_id: "card".into(),
            kind: RenderKind::Container,
            paint: PaintPlan {
                background: Some(super::super::presentation::Background::Color(
                    gpui_kit::rgb(0xffffff),
                )),
                border: Some(BorderPaint {
                    color: gpui_kit::rgb(0x000000),
                    width: 2.0,
                    style: BorderLineStyle::Solid,
                }),
                radius: Some(8.0),
                ..Default::default()
            },
            width: SizeSpec::Fixed(120.0),
            height: SizeSpec::Fixed(60.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: None,
            layout: Some(BoxRender {
                layout: Layout::Column,
                scroll: Scroll::None,
                gap: Some(4.0),
                padding: [8.0, 8.0, 8.0, 8.0],
                margin: [0.0; 4],
                align: Align::Start,
                justify: Justify::Start,
                wrap: false,
                columns: vec![],
                row_gap: None,
                col_gap: None,
            }),
            stack: None,
            children: vec![],
        };
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(leaf), &col_parent(), 1.0)
        else {
            panic!("expected a box");
        };
        assert_eq!(b.path, "root/card");
        assert_eq!(
            b.background,
            Some(Background::from(Hsla::from(gpui_kit::rgb(0xffffff))))
        );
        let border = b.border.expect("border");
        assert_eq!(border.color, Hsla::from(gpui_kit::rgb(0x000000)));
        assert_eq!(border.logical_width, 2.0);
        assert_eq!(border.style, gpui_kit::BorderStyle::Solid);
        assert_eq!(border.space, BorderSpace::Logical);
        // F1: the IR border is also written into the logical layout, so
        // children are inset by it and cannot paint over it.
        assert_eq!(
            b.style.border_widths,
            Edges::all(gpui_kit::AbsoluteLength::from(px(2.0)))
        );
        // F4: shrinking is disabled on converted nodes.
        assert_eq!(b.style.flex_shrink, 0.0);
        assert_eq!(b.radius, 8.0);
        assert_eq!(b.style.size.width, Length::from(px(120.0)));
        assert_eq!(b.style.size.height, Length::from(px(60.0)));
        assert_eq!(b.style.padding.top, DefiniteLength::from(px(8.0)));
        assert_eq!(b.style.gap.height, DefiniteLength::from(px(4.0)));
        assert_eq!(b.style.flex_direction, FlexDirection::Column);
    }

    #[test]
    fn plan_to_proto_converts_a_text_leaf() {
        use super::super::frame_render::{NodeRender, PaintPlan, RenderKind, SizeSpec, TextRender};

        let text = NodeRender {
            node_path: "root/label".into(),
            element_id: "label".into(),
            kind: RenderKind::Text,
            paint: PaintPlan {
                color: Some(gpui_kit::rgb(0x112233)),
                ..Default::default()
            },
            width: SizeSpec::Hug,
            height: SizeSpec::Hug,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: Some(TextRender {
                content: "Hello".into(),
                font_size: Some(20.0),
                font_weight: None,
                line_height: Some(30.0),
                font_family: None,
            }),
            layout: None,
            stack: None,
            children: vec![],
        };
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(text), &col_parent(), 1.0)
        else {
            panic!("expected a text node");
        };
        assert_eq!(t.content.as_str(), "Hello");
        assert_eq!(t.font_size.as_f32(), 20.0);
        assert_eq!(t.line_height.as_f32(), 30.0);
        assert_eq!(t.color, Hsla::from(gpui_kit::rgb(0x112233)));
    }

    #[test]
    fn plan_to_proto_converts_a_layoutless_container_as_a_plain_box() {
        use super::super::frame_render::{NodeRender, PaintPlan, RenderKind, SizeSpec};

        // A container with no `layout` prop: production renders it in
        // plain flow; the prototype must keep it (not skip it) as a box.
        let card = NodeRender {
            node_path: "root/card".into(),
            element_id: "card".into(),
            kind: RenderKind::Container,
            paint: PaintPlan {
                background: Some(super::super::presentation::Background::Color(
                    gpui_kit::rgb(0x4f46e5),
                )),
                ..Default::default()
            },
            width: SizeSpec::Fixed(140.0),
            height: SizeSpec::Fill,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: None,
            layout: None,
            stack: None,
            children: vec![],
        };
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(card), &col_parent(), 1.0)
        else {
            panic!("layout-less container must convert to a box, not be skipped");
        };
        assert_eq!(b.style.display, Display::Block);
        assert_eq!(b.style.size.width, Length::from(px(140.0)));
        assert_eq!(
            b.background,
            Some(Background::from(Hsla::from(gpui_kit::rgb(0x4f46e5))))
        );
    }

    #[test]
    fn plan_to_proto_converts_grid_stack_and_scrolling() {
        // Grid and stack layouts are INSIDE the envelope since the
        // grid/stack port; scrolling boxes joined it in item 5 (inner
        // scrolling + native scrollbars + Wave A2 routing).
        let mut grid = box_plan("root/grid", 100.0, 100.0, Layout::Grid, None, vec![]);
        grid.layout.as_mut().unwrap().columns = vec![TrackSpec::Fixed(40.0), TrackSpec::Fill];
        assert!(plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0).is_some());

        let stack = box_plan("root/stack", 100.0, 100.0, Layout::Stack, None, vec![]);
        assert!(plan_to_proto_in(&NodePlan::Node(stack), &col_parent(), 1.0).is_some());

        // Item 5: scrolling converts on every layout, grid and stack
        // included, with the production overflow mapping and a scroll
        // plan carrying the mode, the registry key and the padding.
        for (layout, scroll_prop, mode, overflow) in [
            (
                Layout::Row,
                Scroll::Vertical,
                OverflowMode::ScrollY,
                (Overflow::Hidden, Overflow::Scroll),
            ),
            (
                Layout::Column,
                Scroll::Horizontal,
                OverflowMode::ScrollX,
                (Overflow::Scroll, Overflow::Hidden),
            ),
            (
                Layout::Grid,
                Scroll::Both,
                OverflowMode::ScrollBoth,
                (Overflow::Scroll, Overflow::Scroll),
            ),
            (
                Layout::Stack,
                Scroll::Vertical,
                OverflowMode::ScrollY,
                (Overflow::Hidden, Overflow::Scroll),
            ),
        ] {
            let mut p = box_plan("root", 100.0, 50.0, layout, None, vec![]);
            {
                let l = p.layout.as_mut().unwrap();
                l.scroll = scroll_prop;
                l.padding = [1.0, 2.0, 3.0, 4.0];
            }
            let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0)
            else {
                panic!("scrolling {layout:?} must convert")
            };
            assert_eq!(b.style.overflow.x, overflow.0, "x overflow {layout:?}");
            assert_eq!(b.style.overflow.y, overflow.1, "y overflow {layout:?}");
            let scroll = b.scroll.as_ref().expect("scroll plan must exist");
            assert_eq!(scroll.mode, mode);
            assert_eq!(scroll.registry_key, scroll_registry_key("root"));
            assert_eq!(scroll.element_id, "root");
            assert_eq!(scroll.padding, [1.0, 2.0, 3.0, 4.0]);
            assert!(b.clip_children, "scrollers always clip children");
            // No resolved scrollbar composite -> default Hover plan.
            let plan = scroll.scrollbar.as_ref().expect("default scrollbar plan");
            assert_eq!(plan.mode, ScrollbarMode::Hover);
        }

        // scroll:none keeps the production overflow_hidden mapping and
        // carries NO scroll plan (production returns before retaining a
        // handle).
        let p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0)
        else {
            panic!("column must convert")
        };
        assert_eq!(b.style.overflow.x, Overflow::Hidden);
        assert_eq!(b.style.overflow.y, Overflow::Hidden);
        assert!(b.scroll.is_none());
    }

    #[test]
    fn custom_canvas_element_id_is_board_level_and_injective() {
        // Item 4: the canvas element id is BOARD-LEVEL (generation +
        // board path) and independent of the placement set or order, so
        // adding/removing/reordering placements never changes it. Calls
        // the SAME `custom_canvas_element_id` helper that
        // `prototype_content` uses, so the test cannot drift from
        // production. The board path is length-prefixed inside
        // `board_scroll_element_id` + `namespaced_element_id`, so
        // separator characters can never collide.
        assert_eq!(
            custom_canvas_element_id(1, "a:b"),
            custom_canvas_element_id(1, "a:b"),
            "same (generation, board path) is stable"
        );
        assert_ne!(
            custom_canvas_element_id(1, "a:b"),
            custom_canvas_element_id(2, "a:b"),
            "a different generation differs"
        );
        assert_ne!(
            custom_canvas_element_id(1, "a:b"),
            custom_canvas_element_id(1, "a::b"),
            "distinct separator-containing paths differ"
        );
        assert_ne!(
            custom_canvas_element_id(1, "boards/a.json"),
            custom_canvas_element_id(1, "boards/a.json "),
            "trailing-space paths differ (no trimming collisions)"
        );
        // The id is built on the board scroll element id, so it cannot
        // collide with the production board scroll area's own id.
        assert_ne!(
            custom_canvas_element_id(1, "b.json"),
            ElementId::Name(board_scroll_element_id(1, "b.json").into())
        );
    }

    #[test]
    fn painted_border_width_screen_hairline_constant_logical_scales() {
        // Editor chrome (screen space) stays a 1px hairline (1 GPUI
        // logical px) at any zoom; IR (logical) borders scale with the
        // zoom. With the previous implementation (every border
        // multiplied by the scale) the screen-space assertion fails.
        for scale in [0.25, 1.0, 4.0] {
            assert_eq!(
                painted_border_width(BorderSpace::Screen, 1.0, scale),
                1.0,
                "chrome hairline must stay 1px (1 GPUI logical px) at zoom {scale}"
            );
            assert_eq!(
                painted_border_width(BorderSpace::Logical, 2.0, scale),
                2.0 * scale,
                "IR border must scale with zoom {scale}"
            );
        }
    }

    /// A tree with one editor-chrome box (screen-space 1 px hairline
    /// outline) containing one IR box (logical border that scales with
    /// the zoom).
    fn chrome_and_ir_tree() -> ProtoNode {
        let mut chrome_style = base_style();
        chrome_style.display = Display::Flex;
        chrome_style.flex_direction = FlexDirection::Column;
        chrome_style.size = size(Length::from(px(200.0)), Length::from(px(100.0)));
        // Mirror the production placement chrome: constant 1-logical-px
        // layout inset (zoom-independent).
        chrome_style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)));
        let mut ir_style = base_style();
        ir_style.size = size(Length::from(px(100.0)), Length::from(px(50.0)));
        ProtoNode::Box(ProtoBox {
            path: "root/chrome".into(),
            style: chrome_style,
            background: None,
            border: Some(ProtoBorder {
                color: Hsla::from(gpui_kit::rgb(0x000000)),
                logical_width: 1.0,
                style: gpui_kit::BorderStyle::Solid,
                space: BorderSpace::Screen,
            }),
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![ProtoNode::Box(ProtoBox {
                path: "root/chrome/ir".into(),
                style: ir_style,
                background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xdddddd)))),
                border: Some(ProtoBorder {
                    color: Hsla::from(gpui_kit::rgb(0x000000)),
                    logical_width: 2.0,
                    style: gpui_kit::BorderStyle::Solid,
                    space: BorderSpace::Logical,
                }),
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![],
            })],
        })
    }

    #[gpui_kit::test]
    async fn chrome_outline_stays_hairline_while_ir_borders_scale(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let probe = Rc::new(Probe::default());
        let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), chrome_and_ir_tree()).await;

        cx.update_window(handle, |_view, window, cx| {
            for scale in [0.25, 1.0, 4.0] {
                view.update(cx, |v, cx| {
                    v.canvas.set_scale(scale);
                    cx.notify();
                });
                probe.painted_borders.borrow_mut().clear();
                window.render_frame(cx);
                let painted = probe.painted_borders.borrow().clone();
                let chrome = painted
                    .iter()
                    .find(|(p, _, _)| p == "root/chrome")
                    .unwrap_or_else(|| panic!("chrome box must be painted at zoom {scale}"));
                let ir = painted
                    .iter()
                    .find(|(p, _, _)| p == "root/chrome/ir")
                    .unwrap_or_else(|| panic!("IR box must be painted at zoom {scale}"));
                assert_eq!(
                    chrome.1, 1.0,
                    "chrome outline must stay a 1px hairline (1 GPUI logical px, screen-space) at zoom {scale}"
                );
                assert_eq!(chrome.2, gpui_kit::BorderStyle::Solid);
                assert!(
                    (ir.1 - 2.0 * scale).abs() < 0.001,
                    "IR border must scale with zoom {scale}: painted {}",
                    ir.1
                );
            }
        })
        .unwrap();
    }

    // ---- F1-F6 regression helpers and tests ----

    use super::super::frame_render::{
        BoxRender, NodePlan, NodeRender, PaintPlan, RenderKind, SizeSpec, TextRender,
    };
    use crate::primitives::{Align, Justify, Scroll};

    /// Minimal fixed-size box plan for converter-level tests.
    fn box_plan(
        path: &str,
        width: f32,
        height: f32,
        layout: Layout,
        border: Option<BorderPaint>,
        children: Vec<NodePlan>,
    ) -> NodeRender {
        NodeRender {
            node_path: path.into(),
            element_id: path.into(),
            kind: RenderKind::Container,
            paint: PaintPlan {
                border,
                ..Default::default()
            },
            width: SizeSpec::Fixed(width),
            height: SizeSpec::Fixed(height),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: None,
            layout: Some(BoxRender {
                layout,
                scroll: Scroll::None,
                gap: None,
                padding: [0.0; 4],
                margin: [0.0; 4],
                align: Align::Start,
                justify: Justify::Start,
                wrap: false,
                columns: vec![],
                row_gap: None,
                col_gap: None,
            }),
            stack: None,
            children,
        }
    }

    /// Minimal text plan for converter-level tests.
    fn text_plan(
        path: &str,
        content: &str,
        font_size: Option<f32>,
        font_weight: Option<f32>,
        font_family: Option<&str>,
        width: SizeSpec,
    ) -> NodeRender {
        NodeRender {
            node_path: path.into(),
            element_id: path.into(),
            kind: RenderKind::Text,
            paint: PaintPlan::default(),
            width,
            height: SizeSpec::Hug,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: Some(TextRender {
                content: content.into(),
                font_size,
                font_weight,
                line_height: None,
                font_family: font_family.map(str::to_string),
            }),
            layout: None,
            stack: None,
            children: vec![],
        }
    }

    #[test]
    fn border_line_style_follows_production_mapping() {
        // F5: the border line style is carried through the production
        // mapping (solid/dashed; dotted renders as dashed, like
        // frame_render::border_paint) instead of being silently painted
        // solid.
        let plan = |style: BorderLineStyle| {
            NodePlan::Node(box_plan(
                "root",
                100.0,
                50.0,
                Layout::Column,
                Some(BorderPaint {
                    color: gpui_kit::rgb(0x000000),
                    width: 2.0,
                    style,
                }),
                vec![],
            ))
        };
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&plan(BorderLineStyle::Solid), &col_parent(), 1.0)
        else {
            panic!("expected box")
        };
        assert_eq!(b.border.unwrap().style, gpui_kit::BorderStyle::Solid);
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&plan(BorderLineStyle::Dashed), &col_parent(), 1.0)
        else {
            panic!("expected box")
        };
        assert_eq!(b.border.unwrap().style, gpui_kit::BorderStyle::Dashed);
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&plan(BorderLineStyle::Dotted), &col_parent(), 1.0)
        else {
            panic!("expected box")
        };
        assert_eq!(b.border.unwrap().style, gpui_kit::BorderStyle::Dashed);
    }

    #[test]
    fn text_typography_weight_and_family_are_carried_into_the_font() {
        // F6: font weight/family now convert instead of being skipped:
        // the run font carries them and the text system resolves the
        // match at shape time (`resolve_font`), the same path
        // production's `make_label`/`TextStyle::to_run` take. A plan
        // without family/weight keeps `Font::default()` (production's
        // Label defaults: `.SystemUIFont`, weight 400).
        let plan = text_plan("root", "bold", Some(16.0), Some(700.0), None, SizeSpec::Hug);
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.font.weight, FontWeight::from(700.0));
        assert_eq!(t.font.family, Font::default().family);
        let plan = text_plan(
            "root",
            "family",
            Some(16.0),
            None,
            Some("serif"),
            SizeSpec::Hug,
        );
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.font.family, SharedString::from("serif"));
        assert_eq!(t.font.weight, FontWeight::default());
        let plan = text_plan("root", "plain", Some(16.0), None, None, SizeSpec::Hug);
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.font, Font::default());
    }

    #[test]
    fn text_sizing_alignment_and_fallback_are_explicit() {
        // F6: text sizing props are applied like production, no forced
        // align_self (alignment follows the parent), and unresolved size
        // uses the documented prototype fallback constants.
        let plan = text_plan(
            "root",
            "sized",
            Some(20.0),
            None,
            None,
            SizeSpec::Fixed(300.0),
        );
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.style.size.width, Length::from(px(300.0)));
        assert_eq!(t.style.align_self, None);
        assert_eq!(t.font_size, px(20.0));
        let plan = text_plan("root", "plain", None, None, None, SizeSpec::Hug);
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.font_size, px(PROTOTYPE_FALLBACK_FONT_SIZE));
        assert_eq!(
            t.line_height,
            px(PROTOTYPE_FALLBACK_FONT_SIZE * PROTOTYPE_FALLBACK_LINE_HEIGHT_RATIO)
        );
    }

    #[gpui_kit::test]
    async fn ir_border_insets_children_in_logical_layout(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // F1: a 4px IR border on the parent insets the fixed child in
        // the LOGICAL layout (zoom-independent), so children cannot
        // paint over the border. Fails when borders are paint-only.
        let child = NodePlan::Node(box_plan(
            "root/child",
            50.0,
            50.0,
            Layout::Column,
            None,
            vec![],
        ));
        let parent = NodePlan::Node(box_plan(
            "root",
            200.0,
            100.0,
            Layout::Column,
            Some(BorderPaint {
                color: gpui_kit::rgb(0x000000),
                width: 4.0,
                style: BorderLineStyle::Solid,
            }),
            vec![child],
        ));
        let Some(tree) = plan_to_proto_in(&parent, &col_parent(), 1.0) else {
            panic!("expected supported root")
        };
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let logical = probe.logical_rects.borrow().clone();
            let (_, parent_rect) = logical.iter().find(|(p, _)| p == "root").expect("parent");
            let (_, child_rect) = logical
                .iter()
                .find(|(p, _)| p == "root/child")
                .expect("child");
            assert!(
                (child_rect.origin.x.as_f32() - parent_rect.origin.x.as_f32() - 4.0).abs() < 0.01,
                "child x must be inset by the border: {child_rect:?} vs {parent_rect:?}"
            );
            assert!(
                (child_rect.origin.y.as_f32() - parent_rect.origin.y.as_f32() - 4.0).abs() < 0.01,
                "child y must be inset by the border: {child_rect:?} vs {parent_rect:?}"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn fixed_size_child_does_not_shrink_and_overflow_clips(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // F4+F2 through the converter: a fixed 200px child in a 100px
        // row parent keeps its width (flex_shrink disabled) and its
        // overflow is clipped for hit-testing by the parent mask.
        let child = NodePlan::Node(box_plan(
            "root/child",
            200.0,
            60.0,
            Layout::Column,
            None,
            vec![],
        ));
        let parent = NodePlan::Node(box_plan(
            "root",
            100.0,
            60.0,
            Layout::Row,
            None,
            vec![child],
        ));
        let Some(tree) = plan_to_proto_in(&parent, &col_parent(), 1.0) else {
            panic!("expected supported root")
        };
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let logical = probe.logical_rects.borrow().clone();
            let (_, child_rect) = logical
                .iter()
                .find(|(p, _)| p == "root/child")
                .expect("child");
            assert!(
                (child_rect.size.width.as_f32() - 200.0).abs() < 0.01,
                "fixed child must not shrink: width {}",
                child_rect.size.width.as_f32()
            );
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let hitboxes = probe.hitboxes.borrow().clone();
            let child_hitbox = hitboxes
                .iter()
                .zip(screen.iter())
                .find(|(_, (p, _))| p == "root/child")
                .map(|(h, _)| h)
                .expect("child hitbox");
            assert_eq!(
                child_hitbox.content_mask.bounds, *root_rect,
                "overflowing child hitbox must be clipped by the parent mask"
            );
        })
        .unwrap();
    }

    /// Root 100x60 with one fixed 200x60 child (overflows).
    fn overflow_tree() -> ProtoNode {
        let mut root_style = base_style();
        root_style.display = Display::Flex;
        root_style.flex_direction = FlexDirection::Column;
        root_style.size = size(Length::from(px(100.0)), Length::from(px(60.0)));
        let mut child_style = base_style();
        child_style.size = size(Length::from(px(200.0)), Length::from(px(60.0)));
        ProtoNode::Box(ProtoBox {
            path: "root".into(),
            style: root_style,
            background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xffffff)))),
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![ProtoNode::Box(ProtoBox {
                path: "root/child".into(),
                style: child_style,
                background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xff0000)))),
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![],
            })],
        })
    }

    #[gpui_kit::test]
    async fn overflow_child_is_clipped_for_paint_and_hitboxes(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // F2: an overflowing child is clipped BOTH for paint (quad
        // painted under the parent's content mask) and for hit-testing
        // (hitbox captures the ancestor mask at insertion). Fails when
        // there is no per-box clipping.
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), overflow_tree()).await;
        cx.update_window(handle, |_view, window, cx| {
            probe.paint_clips.borrow_mut().clear();
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let (_, child_rect) = screen
                .iter()
                .find(|(p, _)| p == "root/child")
                .expect("child");
            assert!(
                child_rect.size.width.as_f32() > root_rect.size.width.as_f32(),
                "sanity: the child must really overflow"
            );
            let hitboxes = probe.hitboxes.borrow().clone();
            let child_hitbox = hitboxes
                .iter()
                .zip(screen.iter())
                .find(|(_, (p, _))| p == "root/child")
                .map(|(h, _)| h)
                .expect("child hitbox");
            assert_eq!(
                child_hitbox.content_mask.bounds, *root_rect,
                "child hitbox must capture the ancestor (root) clip"
            );
            let clips = probe.paint_clips.borrow().clone();
            let (_, child_clip) = clips
                .iter()
                .find(|(p, _)| p == "root/child")
                .expect("child paint clip");
            assert_eq!(
                *child_clip, *root_rect,
                "child quad must be painted under the root clip"
            );
        })
        .unwrap();
    }

    /// root 100x60; mid 50x60 with margin-left 80 (extends past the
    /// root's right edge); child 200x60 inside mid.
    fn nested_overflow_tree() -> ProtoNode {
        let mut root_style = base_style();
        root_style.display = Display::Flex;
        root_style.flex_direction = FlexDirection::Column;
        root_style.size = size(Length::from(px(100.0)), Length::from(px(60.0)));
        let mut mid_style = base_style();
        mid_style.display = Display::Flex;
        mid_style.flex_direction = FlexDirection::Column;
        mid_style.size = size(Length::from(px(50.0)), Length::from(px(60.0)));
        mid_style.margin.left = Length::from(px(80.0));
        let mut child_style = base_style();
        child_style.size = size(Length::from(px(200.0)), Length::from(px(60.0)));
        ProtoNode::Box(ProtoBox {
            path: "root".into(),
            style: root_style,
            background: None,
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![ProtoNode::Box(ProtoBox {
                path: "root/mid".into(),
                style: mid_style,
                background: None,
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![ProtoNode::Box(ProtoBox {
                    path: "root/mid/child".into(),
                    style: child_style,
                    background: Some(Background::from(Hsla::from(gpui_kit::rgb(0x00ff00)))),
                    border: None,
                    radius: 0.0,
                    shadows: Vec::new(),
                    clip_children: true,
                    scroll: None,
                    children: vec![],
                })],
            })],
        })
    }

    #[gpui_kit::test]
    async fn ancestral_clipping_intersects_masks(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // F2 ancestral case: the child's clip is the INTERSECTION of
        // the root and mid masks (mid extends past the root).
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), nested_overflow_tree()).await;
        cx.update_window(handle, |_view, window, cx| {
            probe.paint_clips.borrow_mut().clear();
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let (_, mid_rect) = screen.iter().find(|(p, _)| p == "root/mid").expect("mid");
            let expected = root_rect.intersect(mid_rect);
            assert!(
                expected.size.width.as_f32() < mid_rect.size.width.as_f32(),
                "sanity: mid must extend past the root"
            );
            let hitboxes = probe.hitboxes.borrow().clone();
            let child_hitbox = hitboxes
                .iter()
                .zip(screen.iter())
                .find(|(_, (p, _))| p == "root/mid/child")
                .map(|(h, _)| h)
                .expect("child hitbox");
            assert_eq!(
                child_hitbox.content_mask.bounds, expected,
                "child hitbox must capture the intersection of ancestor clips"
            );
            let clips = probe.paint_clips.borrow().clone();
            let (_, child_clip) = clips
                .iter()
                .find(|(p, _)| p == "root/mid/child")
                .expect("child paint clip");
            assert_eq!(*child_clip, expected);
        })
        .unwrap();
    }

    /// Root 100x60 clipping a strictly-inside 40x30 child that carries
    /// a drop shadow.
    fn shadow_tree() -> ProtoNode {
        let mut root_style = base_style();
        root_style.display = Display::Flex;
        root_style.flex_direction = FlexDirection::Column;
        root_style.size = size(Length::from(px(100.0)), Length::from(px(60.0)));
        let mut child_style = base_style();
        child_style.size = size(Length::from(px(40.0)), Length::from(px(30.0)));
        ProtoNode::Box(ProtoBox {
            path: "root".into(),
            style: root_style,
            background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xffffff)))),
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![ProtoNode::Box(ProtoBox {
                path: "root/child".into(),
                style: child_style,
                background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xff0000)))),
                border: None,
                radius: 0.0,
                shadows: vec![BoxShadow {
                    color: Hsla::from(gpui_kit::rgb(0x000000)),
                    offset: point(px(4.0), px(4.0)),
                    blur_radius: px(8.0),
                    spread_radius: px(0.0),
                    inset: false,
                }],
                clip_children: true,
                scroll: None,
                children: vec![],
            })],
        })
    }

    #[gpui_kit::test]
    async fn drop_shadow_paints_outside_the_nodes_own_content_mask(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // F3: the exterior drop shadow must NOT be clipped by the
        // node's own content mask. The shadow paints in the ANCESTOR
        // mask (the root's clip), before the child's own
        // `with_content_mask`; the child's background quad still
        // paints INSIDE the child's own mask, exactly as before.
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), shadow_tree()).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let (_, child_rect) = screen
                .iter()
                .find(|(p, _)| p == "root/child")
                .expect("child");
            assert!(
                child_rect.size.width.as_f32() < root_rect.size.width.as_f32(),
                "sanity: the child must be strictly inside the root"
            );
            // The shadow paints under the ANCESTOR (root) mask, not the
            // child's own mask — fails when the shadow is painted inside
            // the child's own `with_content_mask`.
            let shadow_clips = probe.shadow_clips.borrow().clone();
            assert_eq!(shadow_clips.len(), 1, "exactly one shadow painted");
            let (shadow_path, shadow_clip) = &shadow_clips[0];
            assert_eq!(shadow_path, "root/child");
            assert_eq!(
                *shadow_clip, *root_rect,
                "shadow must paint under the ancestor (root) mask"
            );
            assert_ne!(
                *shadow_clip, *child_rect,
                "shadow must NOT be clipped by the child's own mask"
            );
            // The background quad still paints INSIDE the child's own
            // mask, unchanged.
            let clips = probe.paint_clips.borrow().clone();
            let (_, child_clip) = clips
                .iter()
                .find(|(p, _)| p == "root/child")
                .expect("child paint clip");
            assert_eq!(
                *child_clip, *child_rect,
                "child background must still paint under its own mask"
            );
        })
        .unwrap();
    }

    /// Root 200x100 with absolutely-positioned OVERLAPPING siblings:
    /// box a, box b (same rect, later sibling), and a text leaf.
    fn overlapping_siblings_tree() -> ProtoNode {
        fn abs_box(path: &str, color: u32) -> ProtoNode {
            let mut style = base_style();
            style.position = Position::Absolute;
            style.inset = Edges {
                top: Length::from(px(0.0)),
                left: Length::from(px(0.0)),
                ..Edges::auto()
            };
            style.size = size(Length::from(px(100.0)), Length::from(px(50.0)));
            ProtoNode::Box(ProtoBox {
                path: path.into(),
                style,
                background: Some(Background::from(Hsla::from(gpui_kit::rgb(color)))),
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![],
            })
        }
        let mut root_style = base_style();
        root_style.display = Display::Flex;
        root_style.flex_direction = FlexDirection::Column;
        root_style.size = size(Length::from(px(200.0)), Length::from(px(100.0)));
        let mut text_style = base_style();
        text_style.position = Position::Absolute;
        text_style.inset = Edges {
            top: Length::from(px(60.0)),
            left: Length::from(px(0.0)),
            ..Edges::auto()
        };
        ProtoNode::Box(ProtoBox {
            path: "root".into(),
            style: root_style,
            background: None,
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![
                abs_box("root/a", 0xff0000),
                abs_box("root/b", 0x0000ff),
                ProtoNode::Text(ProtoText {
                    path: "root/text".into(),
                    style: text_style,
                    content: SharedString::from("Hi"),
                    font_size: px(16.0),
                    line_height: px(24.0),
                    color: Hsla::from(gpui_kit::rgb(0x000000)),
                    font: Font::default(),
                }),
            ],
        })
    }

    #[gpui_kit::test]
    async fn siblings_paint_and_hitbox_insertion_follow_tree_order(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{InputEvent as _, Modifiers, MouseMoveEvent};
        // Paint order is tree pre-order with box/text INTERLEAVED
        // (later siblings on top), and hitboxes are inserted in the
        // same order. NOTE on hit-testing: with `HitboxBehavior::Normal`
        // GPUI's hit_test pushes ALL matching ids and only
        // BlockMouse/BlockMouseExceptScroll truncate the hover stack
        // (gpui window.rs:800-825, 1185-1207), so BOTH overlapping
        // Normal siblings are hovered at the shared point — exclusive
        // hit priority is NOT claimable with the prototype's Normal
        // hitboxes (visual occlusion follows paint order; a BlockMouse
        // case would test GPUI semantics, not this prototype). The
        // insertion order still determines hit-test id order.
        let probe = Rc::new(Probe::default());
        let (handle, _view) =
            open_host_tree(cx, 1.0, probe.clone(), overlapping_siblings_tree()).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let order = probe.paint_order.borrow().clone();
            assert_eq!(
                order,
                vec![
                    ("root".to_string(), PaintPhase::BoxBackground),
                    ("root/a".to_string(), PaintPhase::BoxBackground),
                    ("root/b".to_string(), PaintPhase::BoxBackground),
                    ("root/text".to_string(), PaintPhase::Text),
                ],
                "paint must follow tree order with interleaved text"
            );
            let paths: Vec<String> = probe
                .screen_rects
                .borrow()
                .iter()
                .map(|(p, _)| p.clone())
                .collect();
            assert_eq!(
                paths,
                vec!["root", "root/a", "root/b", "root/text"],
                "hitbox insertion must follow tree order"
            );
            // At the overlapping point BOTH Normal siblings are
            // hovered (Normal hitboxes do not truncate the hover
            // stack); insertion order (above) is what orders them.
            let screen = probe.screen_rects.borrow().clone();
            let (_, rect_a) = screen.iter().find(|(p, _)| p == "root/a").expect("a");
            let target = point(
                px(rect_a.origin.x.as_f32() + rect_a.size.width.as_f32() / 2.0),
                px(rect_a.origin.y.as_f32() + rect_a.size.height.as_f32() / 2.0),
            );
            window.dispatch_event(
                MouseMoveEvent {
                    position: target,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let hitboxes = probe.hitboxes.borrow().clone();
            let hitbox_of = |path: &str| {
                hitboxes
                    .iter()
                    .zip(screen.iter())
                    .find(|(_, (p, _))| p == path)
                    .map(|(h, _)| h.clone())
                    .expect("hitbox")
            };
            assert!(
                hitbox_of("root/a").is_hovered(window),
                "Normal hitbox a must be hovered at the overlap point"
            );
            assert!(
                hitbox_of("root/b").is_hovered(window),
                "Normal hitbox b must be hovered at the overlap point"
            );
        })
        .unwrap();
    }

    // ---- Final round regressions (items 1-6, 8) ----

    #[test]
    fn multiline_text_converts_and_root_selection_accepts_it() {
        // Item 1 (updated): shaping goes through `shape_text`, which
        // splits on `\n` (gpui text_system.rs:920-950) and cannot panic
        // on newlines, so multiline content converts — including at root
        // selection. `\r` is NOT rejected either: it flows into the text
        // system exactly like production (documented divergence from the
        // old single-line envelope, which rejected both).
        let multi = text_plan(
            "root",
            "line1\nline2",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        );
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(multi), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.content, SharedString::from("line1\nline2"));
        let cr = text_plan(
            "root",
            "line1\rline2",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        );
        assert!(plan_to_proto_in(&NodePlan::Node(cr), &col_parent(), 1.0).is_some());
        let multi_root = NodePlan::Node(text_plan(
            "root",
            "a\nb",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        ));
        // Root conversion accepts multiline text directly (the old
        // root-selection helper is gone: item 4 builds every placement
        // and falls back per placement instead).
        assert!(
            plan_to_proto_in(&multi_root, &ParentCtx::Viewport, 1.0).is_some(),
            "multiline root is supported content"
        );
    }

    #[test]
    fn root_viewport_fill_is_full_size() {
        // Item 2: a frame root with Fill sizing under the viewport maps
        // to w_full/h_full (100% of the parent), not flex grow
        // (frame_render apply_sizing ParentCtx::Viewport).
        let mut root = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        root.width = SizeSpec::Fill;
        root.height = SizeSpec::Fill;
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&NodePlan::Node(root), &ParentCtx::Viewport, 1.0)
        else {
            panic!("expected box")
        };
        assert_eq!(
            b.style.size.width,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(
            b.style.size.height,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
    }

    #[gpui_kit::test]
    async fn fill_box_siblings_split_evenly_like_production(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // Fill comparison PRODUCTION vs PROTOTYPE: two Fill-width box
        // siblings in a 400px row with different min-content (a 300px
        // fixed child vs a 10px fixed child). Production boxes with
        // scroll:none emit `overflow_hidden` (frame_render.rs:1623-1625),
        // so taffy's automatic minimum size is 0 and both siblings split
        // the free space evenly (flex_1 semantics, shrink disabled). The
        // prototype's logical box styles carry the same `overflow:
        // Hidden` (manual masks unchanged), so it must match production.
        // NOTE: text leaves keep `overflow: Visible` like production's
        // text arm (frame_render.rs:1308-1328), so their automatic
        // minimum is min-content and text fill siblings size by content
        // — they are NOT asserted to split evenly.
        let mut child_a = box_plan("root/a", 100.0, 60.0, Layout::Column, None, vec![]);
        child_a.width = SizeSpec::Fill;
        child_a.children = vec![NodePlan::Node(box_plan(
            "root/a/inner",
            300.0,
            40.0,
            Layout::Column,
            None,
            vec![],
        ))];
        let mut child_b = box_plan("root/b", 100.0, 60.0, Layout::Column, None, vec![]);
        child_b.width = SizeSpec::Fill;
        child_b.children = vec![NodePlan::Node(box_plan(
            "root/b/inner",
            10.0,
            10.0,
            Layout::Column,
            None,
            vec![],
        ))];
        let parent = NodePlan::Node(box_plan(
            "root",
            400.0,
            60.0,
            Layout::Row,
            None,
            vec![NodePlan::Node(child_a), NodePlan::Node(child_b)],
        ));

        // Production side: the production-mirrored fill tree (see
        // build_prod_fill_tree), with observation on each sibling.
        cx.update(gpui_kit::init);
        let (prod_handle, _prod_view) = cx
            .update(move |cx| {
                gpui_kit::open_window(
                    gpui_kit::WindowOptions {
                        window_bounds: Some(gpui_kit::WindowBounds::Windowed(Bounds::new(
                            Default::default(),
                            size(px(800.0), px(600.0)),
                        ))),
                        ..Default::default()
                    },
                    cx,
                    move |_window, cx| cx.new(|_cx| ProdHost),
                )
            })
            .await
            .expect("open production test window");
        cx.update_window(prod_handle.into(), |_view, window, cx| {
            window.render_frame(cx);
            let id = |name: &str| ElementId::Name(SharedString::from(name));
            let bounds_a = window.find(id("root/a")).bounds();
            let bounds_b = window.find(id("root/b")).bounds();
            assert!(
                (bounds_a.size.width.as_f32() - 200.0).abs() < 0.01,
                "production fill sibling a must be 200px: {}",
                bounds_a.size.width.as_f32()
            );
            assert!(
                (bounds_b.size.width.as_f32() - 200.0).abs() < 0.01,
                "production fill sibling b must be 200px: {}",
                bounds_b.size.width.as_f32()
            );
        })
        .unwrap();

        // Prototype side: the same plan converted and mounted.
        let Some(tree) = plan_to_proto_in(&parent, &col_parent(), 1.0) else {
            panic!("expected supported root")
        };
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let logical = probe.logical_rects.borrow().clone();
            let (_, rect_a) = logical.iter().find(|(p, _)| p == "root/a").expect("a");
            let (_, rect_b) = logical.iter().find(|(p, _)| p == "root/b").expect("b");
            assert!(
                (rect_a.size.width.as_f32() - 200.0).abs() < 0.01,
                "prototype fill sibling a must be 200px like production: {}",
                rect_a.size.width.as_f32()
            );
            assert!(
                (rect_b.size.width.as_f32() - 200.0).abs() < 0.01,
                "prototype fill sibling b must be 200px like production: {}",
                rect_b.size.width.as_f32()
            );
            assert_eq!(
                rect_a.size.width, rect_b.size.width,
                "prototype must match production's even split"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn border_and_overflow_combine_clip_and_paint_order(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 3: with a 4px IR border and an overflowing fixed child,
        // the child is clipped to the border-inset box for paint AND
        // hit-testing, and the border paints AFTER the child.
        let child = NodePlan::Node(box_plan(
            "root/child",
            200.0,
            60.0,
            Layout::Column,
            None,
            vec![],
        ));
        let parent = NodePlan::Node(box_plan(
            "root",
            100.0,
            60.0,
            Layout::Column,
            Some(BorderPaint {
                color: gpui_kit::rgb(0x000000),
                width: 4.0,
                style: BorderLineStyle::Solid,
            }),
            vec![child],
        ));
        let Some(tree) = plan_to_proto_in(&parent, &col_parent(), 1.0) else {
            panic!("expected supported root")
        };
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let expected_clip = inset_bounds(*root_rect, 4.0);
            let clips = probe.paint_clips.borrow().clone();
            let (_, child_clip) = clips
                .iter()
                .find(|(p, _)| p == "root/child")
                .expect("child clip");
            assert_eq!(
                *child_clip, expected_clip,
                "child quad clipped to the border-inset box"
            );
            let hitboxes = probe.hitboxes.borrow().clone();
            let child_hitbox = hitboxes
                .iter()
                .zip(screen.iter())
                .find(|(_, (p, _))| p == "root/child")
                .map(|(h, _)| h)
                .expect("child hitbox");
            assert_eq!(
                child_hitbox.content_mask.bounds, expected_clip,
                "child hitbox clipped to the border-inset box"
            );
            let order = probe.paint_order.borrow().clone();
            let child_pos = order
                .iter()
                .position(|(p, _)| p == "root/child")
                .expect("child painted");
            let border_pos = order
                .iter()
                .position(|(p, ph)| p == "root" && *ph == PaintPhase::BoxBorder)
                .expect("border painted");
            assert!(
                border_pos > child_pos,
                "border must paint after the overflowing child"
            );
        })
        .unwrap();
    }

    #[test]
    fn placement_box_paints_surface_fill() {
        // Item 4: the placement chrome box paints the IR surface fill
        // as its background (production paints .bg(fill),
        // board_canvas.rs:436-444).
        let rect = super::super::board_canvas::PlacementRect {
            id: "p".into(),
            x: 40.0,
            y: 40.0,
            w: 320.0,
            h: 200.0,
            label: "p".into(),
            resolved: true,
        };
        let fill = gpui_kit::rgb(0x123456);
        let colors = gpui_kit::component::ColorTokens::light();
        let root = ProtoNode::Box(ProtoBox {
            path: "root".into(),
            style: base_style(),
            background: None,
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![],
        });
        let b = placement_proto_box("pre:", &rect, fill, &colors, root);
        assert_eq!(b.background, Some(Background::from(Hsla::from(fill))));
        let border = b.border.expect("outline");
        assert_eq!(border.space, BorderSpace::Screen);
        assert_eq!(
            b.style.border_widths,
            Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)))
        );
    }

    #[test]
    fn unsupported_paint_is_rejected_not_dropped() {
        // Item 5 (updated envelope): the prototype now CONVERTS
        // gradients, drop shadows, opacity AND inner scrolling with
        // scrollbar composites — the accumulated group opacity is
        // composed multiplicatively into every painted color's alpha
        // (GPUI `element_opacity` semantics). Still REJECTED (node
        // skipped / root fallback, never silently dropped): any box
        // paint (background, border or non-zero radius) on a text leaf.
        use super::super::frame_render::{ScrollbarPaint, ShadowPaint};
        use super::super::presentation::{
            Background as PaintBackground, GradientStop, ResolvedGradient, ScrollbarVisibility,
        };

        // Item 5: scrollbar paint no longer rejects the node. On a
        // NON-scrolling box it is ignored entirely (production only
        // builds a scrollbar in the scroll arm of `emit_box`); on a
        // scrolling box it feeds the scroll plan (covered by the
        // dedicated scrollbar-plan test below).
        let mut p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        p.paint.scrollbar = Some(ScrollbarPaint {
            thumb: Some(gpui_kit::rgb(0x888888)),
            track: None,
            width: Some(8.0),
            radius: Some(4.0),
            visibility: ScrollbarVisibility::Auto,
        });
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0)
        else {
            panic!("scrollbar paint alone must not reject the node")
        };
        assert!(b.scroll.is_none(), "scroll:none ignores scrollbar paint");

        // Still rejected: box paint on a text leaf — border, background
        // and non-zero radius each reject the leaf.
        let mut t = text_plan("root", "hi", Some(16.0), None, None, SizeSpec::Hug);
        t.paint.border = Some(BorderPaint {
            color: gpui_kit::rgb(0x000000),
            width: 1.0,
            style: BorderLineStyle::Solid,
        });
        assert!(plan_to_proto_in(&NodePlan::Node(t), &col_parent(), 1.0).is_none());
        let mut t = text_plan("root", "hi", Some(16.0), None, None, SizeSpec::Hug);
        t.paint.background = Some(PaintBackground::Color(gpui_kit::rgb(0xffffff)));
        assert!(plan_to_proto_in(&NodePlan::Node(t), &col_parent(), 1.0).is_none());
        let mut t = text_plan("root", "hi", Some(16.0), None, None, SizeSpec::Hug);
        t.paint.radius = Some(4.0);
        assert!(plan_to_proto_in(&NodePlan::Node(t), &col_parent(), 1.0).is_none());

        // Now converted: a paintable gradient (two in-range stops)
        // becomes a GPUI linear gradient; the angle is normalized into
        // 0..=360 and every stop's alpha carries the COMPOSED opacity
        // (inherited 0.5 × node 0.5 = 0.25).
        let mut p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        p.paint.background = Some(PaintBackground::Gradient(ResolvedGradient {
            angle: 450.0,
            stops: vec![
                GradientStop {
                    color: gpui_kit::rgb(0xff0000),
                    position: 0.0,
                },
                GradientStop {
                    color: gpui_kit::rgb(0x0000ff),
                    position: 1.0,
                },
            ],
        }));
        p.paint.opacity = Some(0.5);
        let composed: f32 = 0.5 * 0.5;
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 0.5)
        else {
            panic!("gradient box must convert")
        };
        assert_eq!(
            b.background,
            Some(gpui_kit::linear_gradient(
                90.0, // 450 normalized into 0..=360
                gpui_kit::linear_color_stop(
                    Hsla::from(gpui_kit::rgb(0xff0000)).opacity(composed),
                    0.0
                ),
                gpui_kit::linear_color_stop(
                    Hsla::from(gpui_kit::rgb(0x0000ff)).opacity(composed),
                    1.0
                ),
            ))
        );

        // Now converted: a solid color background and a border carry the
        // composed alpha; the border color exposes the alpha directly.
        let mut p = box_plan(
            "root",
            100.0,
            50.0,
            Layout::Column,
            Some(BorderPaint {
                color: gpui_kit::rgb(0x000000),
                width: 2.0,
                style: BorderLineStyle::Solid,
            }),
            vec![],
        );
        p.paint.background = Some(PaintBackground::Color(gpui_kit::rgb(0x123456)));
        p.paint.opacity = Some(0.5);
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 0.5)
        else {
            panic!("opacity box must convert")
        };
        assert_eq!(
            b.background,
            Some(Background::from(
                Hsla::from(gpui_kit::rgb(0x123456)).opacity(composed)
            ))
        );
        let border = b.border.expect("border");
        assert!(
            (border.color.a - composed).abs() < 1e-6,
            "border alpha must be the composed opacity"
        );

        // Now converted: a drop shadow is emitted with the composed
        // alpha in its color and logical-px metrics.
        let mut p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        p.paint.shadow = Some(ShadowPaint {
            offset: (2.0, 4.0),
            blur: 8.0,
            spread: 1.0,
            color: gpui_kit::rgb(0x000000),
        });
        p.paint.opacity = Some(0.5);
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 0.5)
        else {
            panic!("shadow box must convert")
        };
        assert_eq!(b.shadows.len(), 1);
        let shadow = &b.shadows[0];
        assert!(
            (shadow.color.a - composed).abs() < 1e-6,
            "shadow alpha must be the composed opacity"
        );
        assert_eq!(shadow.offset, point(px(2.0), px(4.0)));
        assert_eq!(shadow.blur_radius, px(8.0));
        assert_eq!(shadow.spread_radius, px(1.0));
        assert!(!shadow.inset);

        // Opacity 1.0 still converts unchanged.
        let mut p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        p.paint.opacity = Some(1.0);
        assert!(plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0).is_some());

        // An unsupported CHILD (a text leaf carrying box paint — the
        // remaining envelope skip since item 5) is still skipped while
        // the parent is kept.
        let mut bad_child = text_plan("root/bad", "bad", Some(16.0), None, None, SizeSpec::Hug);
        bad_child.paint.background = Some(PaintBackground::Color(gpui_kit::rgb(0xffffff)));
        let parent = NodePlan::Node(box_plan(
            "root",
            100.0,
            50.0,
            Layout::Column,
            None,
            vec![NodePlan::Node(bad_child)],
        ));
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&parent, &col_parent(), 1.0) else {
            panic!("expected box")
        };
        assert!(
            b.children.is_empty(),
            "unsupported child skipped, parent kept"
        );
    }

    #[test]
    fn excessive_corner_radii_are_clamped() {
        // Item 6: scaled radii clamp to the quad size (gpui
        // clamp_radii_for_quad_size, style.rs:705-709); paint_quad does
        // NOT clamp (window.rs:5490-5492).
        let bounds = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(100.0), px(50.0)),
        };
        let radii = scaled_corner_radii(1000.0, 1.0, bounds);
        assert_eq!(radii.top_left, px(25.0));
        assert_eq!(radii.bottom_right, px(25.0));
        let radii = scaled_corner_radii(6.0, 2.0, bounds);
        assert_eq!(radii.top_left, px(12.0));
    }

    #[gpui_kit::test]
    async fn excessive_radius_renders_without_panic(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        let mut style = base_style();
        style.size = size(Length::from(px(100.0)), Length::from(px(50.0)));
        let tree = ProtoNode::Box(ProtoBox {
            path: "root".into(),
            style,
            background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xff0000)))),
            border: None,
            radius: 1000.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![],
        });
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            assert!(
                probe.paint_order.borrow().iter().any(|(p, _)| p == "root"),
                "excessive-radius box must paint without panic"
            );
        })
        .unwrap();
    }

    #[test]
    fn wrapped_layouts_convert_with_flex_wrap() {
        // Item 8 (updated): wrapped layouts are INSIDE the
        // envelope — `wrap` maps to GPUI's `FlexWrap::Wrap` in the
        // logical style, like production; a non-wrapped layout keeps
        // the `NoWrap` default. Item 5: a wrapped layout that also
        // scrolls converts too (scrolling is inside the envelope since
        // item 5) and keeps both mappings. A wrapped GRID converts with
        // wrap IGNORED: `wrap` is invalid IR on a grid (enforced
        // row/column only) and production's grid emit arm ignores it
        // (frame_render.rs:1546-1577), so the port mirrors that instead
        // of rejecting the node.
        let mut p = box_plan("root", 100.0, 50.0, Layout::Row, None, vec![]);
        p.layout.as_mut().unwrap().wrap = true;
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0)
        else {
            panic!("wrapped row layout must convert to a box")
        };
        assert_eq!(b.style.flex_wrap, gpui_kit::FlexWrap::Wrap);

        let p = box_plan("root", 100.0, 50.0, Layout::Row, None, vec![]);
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0)
        else {
            panic!("row layout must convert to a box")
        };
        assert_eq!(b.style.flex_wrap, gpui_kit::FlexWrap::NoWrap);

        // Item 5: wrap + vertical scroll converts — the scroll maps to
        // the overflow style plus a ProtoScroll plan (mode ScrollY)
        // while the wrap mapping is preserved.
        let mut p = box_plan("root", 100.0, 50.0, Layout::Row, None, vec![]);
        p.layout.as_mut().unwrap().wrap = true;
        p.layout.as_mut().unwrap().scroll = Scroll::Vertical;
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0)
        else {
            panic!("wrapped scrolling row must convert")
        };
        assert_eq!(b.style.flex_wrap, gpui_kit::FlexWrap::Wrap);
        let scroll = b.scroll.as_ref().expect("scroll plan must exist");
        assert_eq!(scroll.mode, OverflowMode::ScrollY);

        // A wrapped grid converts with `wrap` ignored (see the doc
        // comment above): no `flex_wrap` is set on the grid box.
        let mut p = box_plan("root", 100.0, 50.0, Layout::Grid, None, vec![]);
        p.layout.as_mut().unwrap().wrap = true;
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(p), &col_parent(), 1.0)
        else {
            panic!("grid layout must convert")
        };
        assert_eq!(b.style.flex_wrap, gpui_kit::FlexWrap::NoWrap);
    }

    #[test]
    fn text_fallback_uses_shared_presentation_color() {
        use super::super::frame_render::{NodeRender, PaintPlan, RenderKind, SizeSpec, TextRender};

        // No resolved `color` on the node: the prototype must use the
        // shared presentation fallback, not a raw local color.
        let text = NodeRender {
            node_path: "root/label".into(),
            element_id: "label".into(),
            kind: RenderKind::Text,
            paint: PaintPlan::default(),
            width: SizeSpec::Hug,
            height: SizeSpec::Hug,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: Some(TextRender {
                content: "Hello".into(),
                font_size: Some(16.0),
                font_weight: None,
                line_height: None,
                font_family: None,
            }),
            layout: None,
            stack: None,
            children: vec![],
        };
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(text), &col_parent(), 1.0)
        else {
            panic!("expected a text node");
        };
        assert_eq!(t.color, Hsla::from(FALLBACK_TEXT_COLOR));
    }

    #[test]
    fn placement_border_uses_semantic_chrome() {
        let rect = PlacementRect {
            id: "p".into(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
            label: "p".into(),
            resolved: true,
        };
        let fill = gpui_kit::rgb(0xffffff);
        let light = ColorTokens::light();
        let dark = ColorTokens::dark();
        // The prototype border IS the production semantic chrome border,
        // for both appearances (the chrome picks the highest-contrast
        // semantic token against the IR fill, so the chosen token can
        // coincide across appearances for some fills).
        assert_eq!(
            placement_border(&rect, fill, &light),
            super::super::board_canvas::placement_chrome(&rect, fill, &light).border
        );
        assert_eq!(
            placement_border(&rect, fill, &dark),
            super::super::board_canvas::placement_chrome(&rect, fill, &dark).border
        );
        // ... and it is no longer the previous fixed raw color.
        assert_ne!(
            placement_border(&rect, fill, &light),
            Hsla::from(gpui_kit::rgb(0x9ca3af))
        );
    }

    fn grid_root_plan() -> NodePlan {
        use super::super::frame_render::{BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec};
        NodePlan::Node(NodeRender {
            node_path: "root".into(),
            element_id: "root".into(),
            kind: RenderKind::Container,
            paint: PaintPlan::default(),
            width: SizeSpec::Fixed(100.0),
            height: SizeSpec::Fixed(100.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: None,
            layout: Some(BoxRender {
                layout: Layout::Grid,
                scroll: Scroll::None,
                gap: None,
                padding: [0.0; 4],
                margin: [0.0; 4],
                align: Align::Start,
                justify: Justify::Start,
                wrap: false,
                columns: vec![],
                row_gap: None,
                col_gap: None,
            }),
            stack: None,
            children: vec![],
        })
    }

    fn column_root_plan() -> NodePlan {
        use super::super::frame_render::{BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec};
        NodePlan::Node(NodeRender {
            node_path: "root".into(),
            element_id: "root".into(),
            kind: RenderKind::Container,
            paint: PaintPlan::default(),
            width: SizeSpec::Fixed(100.0),
            height: SizeSpec::Fixed(100.0),
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: None,
            layout: Some(BoxRender {
                layout: Layout::Column,
                scroll: Scroll::None,
                gap: None,
                padding: [0.0; 4],
                margin: [0.0; 4],
                align: Align::Start,
                justify: Justify::Start,
                wrap: false,
                columns: vec![],
                row_gap: None,
                col_gap: None,
            }),
            stack: None,
            children: vec![],
        })
    }

    /// A scrolling root: INSIDE the envelope since item 5 (converts
    /// with a scroll plan).
    fn scroll_root_plan() -> NodePlan {
        let NodePlan::Node(mut render) = column_root_plan() else {
            panic!("column root must be a node plan")
        };
        render.layout.as_mut().unwrap().scroll = Scroll::Vertical;
        NodePlan::Node(render)
    }

    /// A stack root: supported since the grid/stack port.
    fn stack_root_plan() -> NodePlan {
        let NodePlan::Node(mut render) = column_root_plan() else {
            panic!("column root must be a node plan")
        };
        render.layout.as_mut().unwrap().layout = Layout::Stack;
        NodePlan::Node(render)
    }

    #[test]
    fn root_conversion_accepts_scrolling_column_grid_and_stack() {
        // Converter-level coverage for the removed root-selection helper:
        // item 5 brought scrolling roots inside the envelope (they
        // convert with a scroll plan), alongside column, grid and stack.
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&scroll_root_plan(), &ParentCtx::Viewport, 1.0)
        else {
            panic!("scrolling root must convert since item 5")
        };
        let scroll = b.scroll.as_ref().expect("scroll plan must exist");
        assert_eq!(scroll.mode, OverflowMode::ScrollY);
        assert!(plan_to_proto_in(&column_root_plan(), &ParentCtx::Viewport, 1.0).is_some());
        assert!(plan_to_proto_in(&grid_root_plan(), &ParentCtx::Viewport, 1.0).is_some());
        assert!(plan_to_proto_in(&stack_root_plan(), &ParentCtx::Viewport, 1.0).is_some());
    }

    // -- Grid/stack port: converter-level tests --

    #[test]
    fn grid_conversion_chunks_plan_children_into_row_and_cell_groups() {
        // Port of production's grid emit arm (frame_render.rs:1546-1577):
        // five plan children over three tracks chunk into rows (0,3) and
        // (3,2); the track list repeats per row (lookup by position
        // WITHIN the row, frame_render.rs:1561-1566).
        let children = (1..=5)
            .map(|i| {
                NodePlan::Node(box_plan(
                    &format!("root/grid/c{i}"),
                    10.0,
                    10.0,
                    Layout::Column,
                    None,
                    vec![],
                ))
            })
            .collect();
        let mut grid = box_plan("root/grid", 500.0, 200.0, Layout::Grid, None, children);
        {
            let l = grid.layout.as_mut().unwrap();
            l.columns = vec![
                TrackSpec::Fixed(160.0),
                TrackSpec::Fill,
                TrackSpec::AdaptiveMin(120.0),
            ];
            l.row_gap = Some(8.0);
            l.col_gap = Some(4.0);
        }
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        // The grid box is a flex column whose row gap is row_gap.
        assert_eq!(b.style.display, Display::Flex);
        assert_eq!(b.style.flex_direction, FlexDirection::Column);
        assert_eq!(b.style.gap.height, DefiniteLength::from(px(8.0)));
        // Two rows: (0,3) and (3,2).
        assert_eq!(b.children.len(), 2);
        let ProtoNode::Group(row0) = &b.children[0] else {
            panic!("row wrapper must be a Group")
        };
        assert_eq!(row0.path, "root/grid/row:0");
        assert_eq!(row0.style.flex_direction, FlexDirection::Row);
        assert_eq!(row0.style.gap.width, DefiniteLength::from(px(4.0)));
        assert_eq!(row0.children.len(), 3);
        let ProtoNode::Group(row1) = &b.children[1] else {
            panic!("row wrapper must be a Group")
        };
        assert_eq!(row1.path, "root/grid/row:3");
        assert_eq!(row1.children.len(), 2);

        // Cell tracks: Fixed → width; Fill → grow 1 + zero basis;
        // AdaptiveMin → min width + grow 1 + zero basis.
        fn cell(row: &ProtoGroup, i: usize) -> &ProtoGroup {
            let ProtoNode::Group(g) = &row.children[i] else {
                panic!("cell wrapper must be a Group")
            };
            g
        }
        let c0 = cell(row0, 0);
        assert_eq!(c0.path, "root/grid/cell:0");
        assert_eq!(c0.style.size.width, Length::from(px(160.0)));
        let c1 = cell(row0, 1);
        assert_eq!(c1.path, "root/grid/cell:1");
        assert_eq!(c1.style.flex_grow, 1.0);
        assert_eq!(
            c1.style.flex_basis,
            Length::Definite(DefiniteLength::Fraction(0.0))
        );
        let c2 = cell(row0, 2);
        assert_eq!(c2.path, "root/grid/cell:2");
        assert_eq!(c2.style.min_size.width, Length::from(px(120.0)));
        assert_eq!(c2.style.flex_grow, 1.0);
        // Tracks repeat per row: the first cell of row 2 gets columns[0].
        let c3 = cell(row1, 0);
        assert_eq!(c3.path, "root/grid/cell:3");
        assert_eq!(c3.style.size.width, Length::from(px(160.0)));
        let c4 = cell(row1, 1);
        assert_eq!(c4.path, "root/grid/cell:4");
        assert_eq!(c4.style.flex_grow, 1.0);
        // Each cell holds its converted child.
        let ProtoNode::Box(child) = &c0.children[0] else {
            panic!("cell child must be a box")
        };
        assert_eq!(child.path, "root/grid/c1");
    }

    #[test]
    fn grid_conversion_keeps_empty_cells_for_unconvertible_children() {
        // Chunking runs over the PLAN child list: a child that fails
        // conversion keeps its cell as an empty Group, so following
        // children keep their production positions (production creates a
        // cell div per plan child, frame_render.rs:1559-1575). The
        // unconvertible child here is a text leaf carrying box paint
        // (the remaining envelope skip since item 5 brought scrolling
        // inside) — placeholders CONVERT and fill their cell (see the
        // next test).
        let mut gone = text_plan(
            "root/grid/gone",
            "gone",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        );
        gone.paint.background = Some(super::super::presentation::Background::Color(
            gpui_kit::rgb(0xffffff),
        ));
        let children = vec![
            NodePlan::Node(box_plan(
                "root/grid/a",
                10.0,
                10.0,
                Layout::Column,
                None,
                vec![],
            )),
            NodePlan::Node(gone),
            NodePlan::Node(box_plan(
                "root/grid/b",
                10.0,
                10.0,
                Layout::Column,
                None,
                vec![],
            )),
        ];
        let mut grid = box_plan("root/grid", 200.0, 100.0, Layout::Grid, None, children);
        grid.layout.as_mut().unwrap().columns = vec![TrackSpec::Fill, TrackSpec::Fill];
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        // Three plan children over two tracks: rows (0,2) and (2,1).
        assert_eq!(b.children.len(), 2);
        let ProtoNode::Group(row0) = &b.children[0] else {
            panic!("row wrapper must be a Group")
        };
        assert_eq!(row0.children.len(), 2);
        // The unconvertible child's cell exists but is EMPTY.
        let ProtoNode::Group(cell1) = &row0.children[1] else {
            panic!("cell wrapper must be a Group")
        };
        assert_eq!(cell1.path, "root/grid/cell:1");
        assert!(
            cell1.children.is_empty(),
            "skipped child keeps an empty cell"
        );
        // The following child was NOT shifted into the skipped cell.
        let ProtoNode::Group(row1) = &b.children[1] else {
            panic!("row wrapper must be a Group")
        };
        let ProtoNode::Group(cell2) = &row1.children[0] else {
            panic!("cell wrapper must be a Group")
        };
        assert_eq!(cell2.path, "root/grid/cell:2");
        let ProtoNode::Box(child) = &cell2.children[0] else {
            panic!("cell child must be a box")
        };
        assert_eq!(child.path, "root/grid/b");
    }

    #[test]
    fn grid_conversion_placeholder_occupies_its_cell() {
        // Item 4: a placeholder CONVERTS and fills its grid cell like
        // production's placeholder div (frame_render.rs:1559-1575) — it
        // is not an empty cell and does not shift the following child.
        let children = vec![
            NodePlan::Node(box_plan(
                "root/grid/a",
                10.0,
                10.0,
                Layout::Column,
                None,
                vec![],
            )),
            NodePlan::Placeholder {
                element_id: "root/grid/ph".into(),
                label: "unsupported".into(),
            },
            NodePlan::Node(box_plan(
                "root/grid/b",
                10.0,
                10.0,
                Layout::Column,
                None,
                vec![],
            )),
        ];
        let mut grid = box_plan("root/grid", 200.0, 100.0, Layout::Grid, None, children);
        grid.layout.as_mut().unwrap().columns = vec![TrackSpec::Fill, TrackSpec::Fill];
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        assert_eq!(b.children.len(), 2);
        let ProtoNode::Group(row0) = &b.children[0] else {
            panic!("row wrapper must be a Group")
        };
        let ProtoNode::Group(cell1) = &row0.children[1] else {
            panic!("cell wrapper must be a Group")
        };
        assert_eq!(cell1.path, "root/grid/cell:1");
        assert_eq!(cell1.children.len(), 1, "placeholder occupies its cell");
        let ProtoNode::Box(ph) = &cell1.children[0] else {
            panic!("cell child must be the placeholder box")
        };
        assert_eq!(ph.path, "root/grid/ph");
        // The following child still lands in the next cell, unshifted.
        let ProtoNode::Group(row1) = &b.children[1] else {
            panic!("row wrapper must be a Group")
        };
        let ProtoNode::Group(cell2) = &row1.children[0] else {
            panic!("cell wrapper must be a Group")
        };
        let ProtoNode::Box(child) = &cell2.children[0] else {
            panic!("cell child must be a box")
        };
        assert_eq!(child.path, "root/grid/b");
    }

    #[test]
    fn grid_conversion_ignores_gap_shorthand_align_justify_and_wrap() {
        // Production's grid arm applies only row_gap/col_gap: the `gap`
        // shorthand was folded into them at plan time, and
        // align/justify/wrap have no grid meaning
        // (frame_render.rs:1546-1577) — the port mirrors that.
        let child = NodePlan::Node(box_plan(
            "root/grid/a",
            10.0,
            10.0,
            Layout::Column,
            None,
            vec![],
        ));
        let mut grid = box_plan("root/grid", 200.0, 100.0, Layout::Grid, None, vec![child]);
        {
            let l = grid.layout.as_mut().unwrap();
            l.gap = Some(99.0);
            l.align = Align::Center;
            l.justify = Justify::Center;
            l.wrap = true;
            l.columns = vec![TrackSpec::Fill];
            l.row_gap = Some(8.0);
            l.col_gap = Some(4.0);
        }
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        // Only row_gap lands on the grid box; the shorthand, align,
        // justify and wrap are not applied.
        assert_eq!(b.style.gap.height, DefiniteLength::from(px(8.0)));
        assert_eq!(b.style.gap.width, base_style().gap.width);
        assert!(b.style.align_items.is_none());
        assert!(b.style.justify_content.is_none());
        assert_eq!(b.style.flex_wrap, gpui_kit::FlexWrap::NoWrap);
        // col_gap lands on the row wrapper, which carries no alignment.
        let ProtoNode::Group(row) = &b.children[0] else {
            panic!("row wrapper must be a Group")
        };
        assert_eq!(row.style.gap.width, DefiniteLength::from(px(4.0)));
        assert!(row.style.align_items.is_none());
        assert!(row.style.justify_content.is_none());
    }

    #[test]
    fn row_and_column_gap_set_both_axes_like_production_gap_shorthand() {
        // Production `.gap(px(gap))` (frame_render.rs:1549-1551) sets
        // BOTH axes; the converter must mirror that for Row AND Column,
        // wrapped or not, without touching any other layout property.
        for (layout, direction) in [
            (Layout::Row, FlexDirection::Row),
            (Layout::Column, FlexDirection::Column),
        ] {
            for wrap in [false, true] {
                let mut plan = box_plan("root/flex", 100.0, 60.0, layout, None, vec![]);
                {
                    let l = plan.layout.as_mut().unwrap();
                    l.gap = Some(4.0);
                    l.wrap = wrap;
                }
                let Some(ProtoNode::Box(b)) =
                    plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
                else {
                    panic!("flex box must convert")
                };
                assert_eq!(
                    b.style.gap.width,
                    DefiniteLength::from(px(4.0)),
                    "{layout:?} gap.width (wrap={wrap})"
                );
                assert_eq!(
                    b.style.gap.height,
                    DefiniteLength::from(px(4.0)),
                    "{layout:?} gap.height (wrap={wrap})"
                );
                // No other layout property changes.
                assert_eq!(b.style.flex_direction, direction);
                assert_eq!(
                    b.style.flex_wrap,
                    if wrap {
                        gpui_kit::FlexWrap::Wrap
                    } else {
                        gpui_kit::FlexWrap::NoWrap
                    }
                );
                assert_eq!(b.style.align_items, Some(AlignItems::Start));
                assert_eq!(b.style.justify_content, Some(AlignContent::Start));
                assert_eq!(b.style.size.width, Length::from(px(100.0)));
                assert_eq!(b.style.size.height, Length::from(px(60.0)));
            }
        }
        // `gap: None` leaves both axes at the base style.
        let plan = box_plan("root/flex", 100.0, 60.0, Layout::Row, None, vec![]);
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("flex box must convert")
        };
        assert_eq!(b.style.gap.width, base_style().gap.width);
        assert_eq!(b.style.gap.height, base_style().gap.height);
    }

    #[test]
    fn apply_size_maps_fill_per_parent_context() {
        // Mirror of production's apply_one_size
        // (frame_render.rs:1428-1474) across every parent context.
        let fraction = || Length::Definite(DefiniteLength::Fraction(1.0));
        let zero_basis = || Length::Definite(DefiniteLength::Fraction(0.0));

        // Viewport: Fill → 100% on that axis.
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, true, &ParentCtx::Viewport);
        assert_eq!(s.size.width, fraction());
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, false, &ParentCtx::Viewport);
        assert_eq!(s.size.height, fraction());

        // Flex row parent: main axis (horizontal) → grow 1 + zero basis;
        // cross axis (vertical) → align_self stretch.
        let row_parent = ParentCtx::Flex {
            main_horizontal: true,
        };
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, true, &row_parent);
        assert_eq!(s.flex_grow, 1.0);
        assert_eq!(s.flex_basis, zero_basis());
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, false, &row_parent);
        assert_eq!(s.align_self, Some(AlignItems::Stretch));
        // Flex column parent: mirrored.
        let column_parent = ParentCtx::Flex {
            main_horizontal: false,
        };
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, false, &column_parent);
        assert_eq!(s.flex_grow, 1.0);
        assert_eq!(s.flex_basis, zero_basis());
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, true, &column_parent);
        assert_eq!(s.align_self, Some(AlignItems::Stretch));

        // Grid cell: fill width is left to the cell track (nothing
        // applied); fill height stretches across the row.
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, true, &ParentCtx::Grid);
        assert_eq!(s.size.width, base_style().size.width);
        assert_eq!(s.flex_grow, 0.0);
        assert!(s.align_self.is_none());
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, false, &ParentCtx::Grid);
        assert_eq!(s.align_self, Some(AlignItems::Stretch));

        // Stack child: Fill → size_full (100% on both axes).
        let stack_parent = ParentCtx::Stack {
            stack_id: String::new(),
        };
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, true, &stack_parent);
        assert_eq!(s.size.width, fraction());
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, false, &stack_parent);
        assert_eq!(s.size.height, fraction());

        // Leaf parent: nothing. Fixed and Hug behave under every parent.
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fill, true, &ParentCtx::Leaf);
        assert_eq!(s.size.width, base_style().size.width);
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Fixed(42.0), true, &ParentCtx::Grid);
        assert_eq!(s.size.width, Length::from(px(42.0)));
        let mut s = base_style();
        apply_size(&mut s, &SizeSpec::Hug, true, &ParentCtx::Viewport);
        assert_eq!(s.size.width, base_style().size.width);
    }

    #[test]
    fn stack_conversion_wraps_children_per_placement() {
        // Port of production's stack arm + wrap_stack_child
        // (frame_render.rs:1579-1611, 1653-1692).
        let mut a = box_plan("root/stack/a", 20.0, 10.0, Layout::Column, None, vec![]);
        a.stack = Some(StackPlacement::Center { offset: (0.0, 0.0) });
        a.width = SizeSpec::Fill;
        a.height = SizeSpec::Fill;
        let mut b = box_plan("root/stack/b", 20.0, 10.0, Layout::Column, None, vec![]);
        b.stack = Some(StackPlacement::Center { offset: (4.0, 8.0) });
        let mut c = box_plan("root/stack/c", 20.0, 10.0, Layout::Column, None, vec![]);
        c.stack = Some(StackPlacement::Parent { offset: (1.0, 2.0) });
        let stack = box_plan(
            "root/stack",
            200.0,
            100.0,
            Layout::Stack,
            None,
            vec![NodePlan::Node(a), NodePlan::Node(b), NodePlan::Node(c)],
        );
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(stack), &col_parent(), 1.0)
        else {
            panic!("stack must convert")
        };
        // The stack box stays a plain RELATIVE block container, like
        // production's `.relative()` arm.
        assert_eq!(b.style.display, Display::Block);
        assert_eq!(b.style.position, Position::Relative);

        assert_eq!(b.children.len(), 3);
        // Center with zero offset: absolute full-size flex-center wrapper
        // holding the child directly; the child's Fill sizing maps to
        // size_full under the stack parent context.
        let ProtoNode::Group(wa) = &b.children[0] else {
            panic!("stack child must be wrapped in a Group")
        };
        assert_eq!(wa.path, "root/stack/a/stack-wrap");
        assert_eq!(wa.style.position, Position::Absolute);
        assert_eq!(
            wa.style.size.width,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(
            wa.style.size.height,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(wa.style.align_items, Some(AlignItems::Center));
        assert_eq!(wa.style.justify_content, Some(AlignContent::Center));
        let ProtoNode::Box(child_a) = &wa.children[0] else {
            panic!("zero-offset center wrapper holds the child directly")
        };
        assert_eq!(child_a.path, "root/stack/a");
        assert_eq!(
            child_a.style.size.width,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(
            child_a.style.size.height,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );

        // Center with a non-zero offset: an inner RELATIVE wrapper carries
        // the offset (production's inner `.relative().left().top()` div).
        let ProtoNode::Group(wb) = &b.children[1] else {
            panic!("stack child must be wrapped in a Group")
        };
        assert_eq!(wb.path, "root/stack/b/stack-wrap");
        let ProtoNode::Group(offset) = &wb.children[0] else {
            panic!("offset center wrapper must hold an inner Group")
        };
        assert_eq!(offset.path, "root/stack/b/stack-wrap/offset");
        assert_eq!(offset.style.position, Position::Relative);
        assert_eq!(offset.style.inset.left, Length::from(px(4.0)));
        assert_eq!(offset.style.inset.top, Length::from(px(8.0)));
        let ProtoNode::Box(child_b) = &offset.children[0] else {
            panic!("offset wrapper holds the child")
        };
        assert_eq!(child_b.path, "root/stack/b");

        // Parent anchor: absolute block wrapper at the corner offset.
        let ProtoNode::Group(wc) = &b.children[2] else {
            panic!("stack child must be wrapped in a Group")
        };
        assert_eq!(wc.path, "root/stack/c/stack-wrap");
        assert_eq!(wc.style.position, Position::Absolute);
        assert_eq!(wc.style.display, Display::Block);
        assert_eq!(wc.style.inset.left, Length::from(px(1.0)));
        assert_eq!(wc.style.inset.top, Length::from(px(2.0)));
        let ProtoNode::Box(child_c) = &wc.children[0] else {
            panic!("parent wrapper holds the child directly")
        };
        assert_eq!(child_c.path, "root/stack/c");
    }

    #[test]
    fn stack_conversion_skips_unconvertible_children_without_shifting_siblings() {
        // A skipped stack child shifts no sibling: every child is
        // positioned independently (unlike a grid cell). The skipped
        // child here is a text leaf carrying box paint (the remaining
        // envelope skip since item 5 brought scrolling inside).
        let mut a = box_plan("root/stack/a", 20.0, 10.0, Layout::Column, None, vec![]);
        a.stack = Some(StackPlacement::Center { offset: (0.0, 0.0) });
        let mut b = box_plan("root/stack/b", 20.0, 10.0, Layout::Column, None, vec![]);
        b.stack = Some(StackPlacement::Parent { offset: (1.0, 2.0) });
        let mut gone = text_plan(
            "root/stack/gone",
            "gone",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        );
        gone.paint.background = Some(super::super::presentation::Background::Color(
            gpui_kit::rgb(0xffffff),
        ));
        let stack = box_plan(
            "root/stack",
            200.0,
            100.0,
            Layout::Stack,
            None,
            vec![NodePlan::Node(a), NodePlan::Node(gone), NodePlan::Node(b)],
        );
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(stack), &col_parent(), 1.0)
        else {
            panic!("stack must convert")
        };
        assert_eq!(b.children.len(), 2);
        let ProtoNode::Group(wa) = &b.children[0] else {
            panic!("wrapper must be a Group")
        };
        assert_eq!(wa.path, "root/stack/a/stack-wrap");
        let ProtoNode::Group(wb) = &b.children[1] else {
            panic!("wrapper must be a Group")
        };
        assert_eq!(wb.path, "root/stack/b/stack-wrap");
    }

    #[test]
    fn stack_conversion_placeholder_renders_in_flow_without_wrapper() {
        // Item 4: a placeholder in a stack renders IN FLOW with no stack
        // wrapper, exactly like production's stack emit arm
        // (frame_render.rs:1598-1602) — between the wrapped Node
        // children, shifting none of them.
        let mut a = box_plan("root/stack/a", 20.0, 10.0, Layout::Column, None, vec![]);
        a.stack = Some(StackPlacement::Center { offset: (0.0, 0.0) });
        let mut b = box_plan("root/stack/b", 20.0, 10.0, Layout::Column, None, vec![]);
        b.stack = Some(StackPlacement::Parent { offset: (1.0, 2.0) });
        let stack = box_plan(
            "root/stack",
            200.0,
            100.0,
            Layout::Stack,
            None,
            vec![
                NodePlan::Node(a),
                NodePlan::Placeholder {
                    element_id: "root/stack/ph".into(),
                    label: "unsupported".into(),
                },
                NodePlan::Node(b),
            ],
        );
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(stack), &col_parent(), 1.0)
        else {
            panic!("stack must convert")
        };
        assert_eq!(b.children.len(), 3);
        let ProtoNode::Group(wa) = &b.children[0] else {
            panic!("first child must be a wrapper Group")
        };
        assert_eq!(wa.path, "root/stack/a/stack-wrap");
        // The placeholder is a direct child (no stack-wrap Group).
        let ProtoNode::Box(ph) = &b.children[1] else {
            panic!("placeholder must render in flow as a box, not a wrapper")
        };
        assert_eq!(ph.path, "root/stack/ph");
        let ProtoNode::Group(wb) = &b.children[2] else {
            panic!("third child must be a wrapper Group")
        };
        assert_eq!(wb.path, "root/stack/b/stack-wrap");
    }

    // -- Item 4: board-level tests (pure, no window) --

    /// Load an example project directory into a [`LoadedProject`].
    fn example_project(name: &str) -> LoadedProject {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name);
        load_project_dir(&dir)
    }

    /// Load a project directory into a [`LoadedProject`].
    fn load_project_dir(dir: &std::path::Path) -> LoadedProject {
        let workspace = crate::load_project(dir).expect("load project");
        let themes = crate::ThemeSet::new(&workspace.themes).expect("build theme set");
        LoadedProject { workspace, themes }
    }

    fn board_of<'a>(project: &'a LoadedProject, path: &str) -> &'a Board {
        &project
            .workspace
            .boards
            .iter()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("board {path} not found"))
            .1
    }

    /// The root box of a built canvas (tests access private fields).
    /// Item 5: run `f` with a standalone scroll registry (local entries
    /// map + fresh owner counter), for direct `prototype_content` calls
    /// in tests. The production hook passes the view-owned registry
    /// instead (mod.rs).
    fn with_test_registry<R>(board_path: &str, f: impl FnOnce(&mut ScrollRegistry<'_>) -> R) -> R {
        let mut entries = std::collections::HashMap::new();
        let mut registry = ScrollRegistry {
            entries: &mut entries,
            board_path,
            owner_counter: Rc::new(Cell::new(0)),
        };
        f(&mut registry)
    }

    fn canvas_root(canvas: &CustomCanvas) -> &ProtoBox {
        let ProtoNode::Box(root) = &canvas.root else {
            panic!("canvas root must be a box")
        };
        root
    }

    #[test]
    fn prototype_content_renders_all_placements_in_board_order_without_chips() {
        // Item 4: every placement becomes one root child, in board
        // order; resolved placements render content with NO label chip
        // (production's `placement_frame_element` has no label). The
        // root path and element id are board-level.
        let project = example_project("hello_tabs_proto");
        let board = board_of(&project, "hello.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = gpui_kit::component::ColorTokens::light();
        let canvas = with_test_registry("hello.board.json", |scrolls| {
            prototype_content(
                &project,
                board,
                "hello.board.json",
                &rects,
                1.0,
                2000.0,
                2000.0,
                7,
                &colors,
                scrolls,
            )
        })
        .expect("hello placements are renderable");
        let root = canvas_root(&canvas);
        assert_eq!(
            root.path,
            format!("{}/content", board_scroll_element_id(7, "hello.board.json"))
        );
        assert_eq!(
            canvas.element_id,
            custom_canvas_element_id(7, "hello.board.json")
        );
        // Two placements in board order: hello-mobile, hello-watch.
        assert_eq!(root.children.len(), 2);
        let mut seen = Vec::new();
        for child in &root.children {
            let ProtoNode::Box(b) = child else {
                panic!("placement child must be a box")
            };
            seen.push(b.path.clone());
            // Resolved placements clip content and carry NO chip.
            assert!(b.clip_children, "resolved placements clip content");
            assert!(
                !b.children.iter().any(|c| matches!(c, ProtoNode::Chrome(_))),
                "resolved placements have no label chip"
            );
        }
        let mobile = placement_id_prefix(7, "hello.board.json", "hello-mobile");
        let watch = placement_id_prefix(7, "hello.board.json", "hello-watch");
        assert_eq!(
            seen,
            vec![format!("{mobile}/placement"), format!("{watch}/placement")]
        );
    }

    #[test]
    fn prototype_content_rect_only_placement_gets_screen_space_chip() {
        // Item 4: a dangling frame reference follows production's
        // `placement_rect_element` — rect + hairline outline + fill +
        // label chip — and counts as renderable.
        use crate::{BoardMeta, ParentRef, Position};
        let workspace = Workspace {
            boards: vec![(
                "main.board.json".into(),
                Board {
                    schema_version: None,
                    meta: BoardMeta {
                        id: "main".into(),
                        title: None,
                    },
                    parent: ParentRef {
                        project: "app".into(),
                    },
                    layout: None,
                    grid: None,
                    frames: vec![Placement {
                        id: "p1".into(),
                        frame: "frames/missing.frame.json".into(),
                        position: Position { x: 10, y: 20 },
                        viewport: None,
                        mode: None,
                        state: None,
                    }],
                },
            )],
            ..Workspace::default()
        };
        let project = LoadedProject {
            themes: crate::ThemeSet::new(&workspace.themes).expect("empty theme set"),
            workspace,
        };
        let board = board_of(&project, "main.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        assert!(!rects[0].resolved);
        let colors = gpui_kit::component::ColorTokens::light();
        let canvas = with_test_registry("main.board.json", |scrolls| {
            prototype_content(
                &project,
                board,
                "main.board.json",
                &rects,
                1.0,
                1000.0,
                1000.0,
                3,
                &colors,
                scrolls,
            )
        })
        .expect("rect-only placement is renderable");
        let root = canvas_root(&canvas);
        assert_eq!(root.children.len(), 1);
        let ProtoNode::Box(b) = &root.children[0] else {
            panic!("placement child must be a box")
        };
        // Rect-only placements do NOT clip (production's
        // `placement_rect_element` has no overflow clip) and keep
        // `Style.overflow` Visible on the layout side.
        assert!(!b.clip_children);
        assert_eq!(
            b.style.overflow,
            gpui_kit::Point {
                x: gpui_kit::Overflow::Visible,
                y: gpui_kit::Overflow::Visible,
            }
        );
        // Exactly one child: the screen-space label chip.
        assert_eq!(b.children.len(), 1);
        let ProtoNode::Chrome(chip) = &b.children[0] else {
            panic!("rect-only placement must carry a chrome chip")
        };
        assert_eq!(chip.offset_screen, CHIP_ANCHOR_INSET_SCREEN);
        let ChromeKind::LabelChip(plan) = &chip.kind;
        assert_eq!(plan.text, SharedString::from(rects[0].label.clone()));
        assert_eq!(plan.padding_rem, CHIP_PADDING_REM);
        assert_eq!(plan.font_size_rem, CHIP_FONT_SIZE_REM);
        assert_eq!(plan.line_height_rem, CHIP_LINE_HEIGHT_REM);
        // Chip colors come from the same contrast-aware chrome as the
        // outline (rect.resolved = false → destructive preference).
        let fill = super::super::board_canvas::SURFACE_FILL_FALLBACK;
        let chrome = super::super::board_canvas::placement_chrome(&rects[0], fill, &colors);
        assert_eq!(plan.chip_bg, chrome.label_chip);
        assert_eq!(plan.text_color, chrome.label_text);
        assert_eq!(b.border.as_ref().map(|b| b.color), Some(chrome.border));
    }

    // -- Production GPUI tests (module is compiled only with `driver`) --

    /// A minimal host view that renders one [`CustomCanvas`].
    struct HostView {
        canvas: CustomCanvas,
    }

    impl gpui_kit::Render for HostView {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            self.canvas.clone()
        }
    }

    /// Production-side fill tree for the production-vs-prototype
    /// comparison, mirroring emit_box's mappings for this structure
    /// (flex row parent with `overflow_hidden` for scroll:none —
    /// frame_render.rs:1506-1527/1623-1625; Fill children get flex_1 +
    /// flex_shrink(0) — frame_render.rs:1451-1457/1303-1328), with
    /// test-support observation on each sibling so bounds are readable.
    /// A full emit_node-based comparison is blocked: `AnyElement::id()`
    /// returns None and the observation API requires typed interactive
    /// elements (gpui element.rs:748-754).
    fn build_prod_fill_tree() -> impl IntoElement {
        use gpui_kit::{
            InteractiveElement as _, ParentElement as _, Styled as _, TestSupportExt as _,
        };
        let child = |id: &str, inner_w: f32| {
            gpui_kit::div()
                .id(ElementId::Name(SharedString::from(id)))
                .flex_1()
                .flex_shrink(0.0)
                .overflow_hidden()
                .child(gpui_kit::div().w(px(inner_w)).h(px(40.0)))
                .test_support()
        };
        gpui_kit::div()
            .id(ElementId::Name(SharedString::from("root")))
            .flex()
            .flex_row()
            .overflow_hidden()
            .flex_shrink(0.0)
            .w(px(400.0))
            .h(px(60.0))
            .child(child("root/a", 300.0))
            .child(child("root/b", 10.0))
    }

    /// Host view rendering the production-mirrored fill tree.
    struct ProdHost;

    impl gpui_kit::Render for ProdHost {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            build_prod_fill_tree()
        }
    }

    /// A simple logical tree: one fixed-size box with a text child.
    fn simple_tree() -> ProtoNode {
        let mut box_style = base_style();
        box_style.display = Display::Flex;
        box_style.flex_direction = FlexDirection::Column;
        box_style.size = size(Length::from(px(200.0)), Length::from(px(100.0)));
        // Mirror the F1 layout inset of a converted IR box with border.
        box_style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(2.0)));
        let mut text_style = base_style();
        text_style.align_self = Some(AlignItems::Start);
        ProtoNode::Box(ProtoBox {
            path: "root/box".into(),
            style: box_style,
            background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xdddddd)))),
            border: Some(ProtoBorder {
                color: Hsla::from(gpui_kit::rgb(0x000000)),
                logical_width: 2.0,
                style: gpui_kit::BorderStyle::Solid,
                space: BorderSpace::Logical,
            }),
            radius: 6.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![ProtoNode::Text(ProtoText {
                path: "root/box/text".into(),
                style: text_style,
                content: SharedString::from("Hello"),
                font_size: px(16.0),
                line_height: px(24.0),
                color: Hsla::from(gpui_kit::rgb(0x111111)),
                font: Font::default(),
            })],
        })
    }

    fn make_canvas_tree(scale: f32, probe: Rc<Probe>, tree: ProtoNode) -> CustomCanvas {
        CustomCanvas::new(
            ElementId::Name(SharedString::from("test-custom-canvas")),
            scale,
            size(px(400.0), px(300.0)),
            tree,
        )
        .with_probe(probe)
    }

    async fn open_host(
        cx: &mut gpui_kit::TestAppContext,
        scale: f32,
        probe: Rc<Probe>,
    ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<HostView>) {
        open_host_tree(cx, scale, probe, simple_tree()).await
    }

    async fn open_host_tree(
        cx: &mut gpui_kit::TestAppContext,
        scale: f32,
        probe: Rc<Probe>,
        tree: ProtoNode,
    ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<HostView>) {
        let canvas = make_canvas_tree(scale, probe, tree);
        open_host_canvas(cx, canvas).await
    }

    /// Open a test window hosting exactly one pre-built canvas.
    async fn open_host_canvas(
        cx: &mut gpui_kit::TestAppContext,
        canvas: CustomCanvas,
    ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<HostView>) {
        cx.update(gpui_kit::init);
        let (handle, view) = cx
            .update(move |cx| {
                gpui_kit::open_window(
                    gpui_kit::WindowOptions {
                        window_bounds: Some(gpui_kit::WindowBounds::Windowed(Bounds::new(
                            Default::default(),
                            size(px(800.0), px(600.0)),
                        ))),
                        ..Default::default()
                    },
                    cx,
                    move |_window, cx| {
                        cx.new(|_cx| HostView {
                            canvas: canvas.clone(),
                        })
                    },
                )
            })
            .await
            .expect("open test window");
        (handle.into(), view)
    }

    /// Host view that wraps the canvas in a native [`OwnerHitbox`] (the
    /// "board" scroll area) sharing the canvas's owner counter — item 5
    /// sequence-order tests (board < parent < child).
    struct BoardHostView {
        canvas: CustomCanvas,
        board_state: Rc<RefCell<OwnerHitState>>,
        counter: Rc<Cell<u64>>,
    }

    impl gpui_kit::Render for BoardHostView {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            super::super::OwnerHitbox::new(
                self.canvas.clone(),
                self.board_state.clone(),
                self.counter.clone(),
                None,
            )
        }
    }

    async fn open_board_host(
        cx: &mut gpui_kit::TestAppContext,
        canvas: CustomCanvas,
        board_state: Rc<RefCell<OwnerHitState>>,
        counter: Rc<Cell<u64>>,
    ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<BoardHostView>) {
        cx.update(gpui_kit::init);
        let (handle, view) = cx
            .update(move |cx| {
                gpui_kit::open_window(
                    gpui_kit::WindowOptions {
                        window_bounds: Some(gpui_kit::WindowBounds::Windowed(Bounds::new(
                            Default::default(),
                            size(px(800.0), px(600.0)),
                        ))),
                        ..Default::default()
                    },
                    cx,
                    move |_window, cx| {
                        cx.new(|_cx| BoardHostView {
                            canvas: canvas.clone(),
                            board_state: board_state.clone(),
                            counter: counter.clone(),
                        })
                    },
                )
            })
            .await
            .expect("open test window");
        (handle.into(), view)
    }

    /// Zoom-only change: logical bounds identical, keyed measure closure
    /// not re-run. Does NOT claim zero relayout/shaping — `compute_layout`
    /// and `shape_text` still run per frame/prepaint and glyphs are
    /// re-rasterized per zoom.
    #[gpui_kit::test]
    async fn logical_layout_is_zoom_independent_and_measurement_is_reused(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let probe = Rc::new(Probe::default());
        let (handle, view) = open_host(cx, 1.0, probe.clone()).await;

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let measures_at_1 = probe.measure_count.get();
            assert!(measures_at_1 > 0, "first layout must measure text");
            let logical_at_1 = probe.logical_rects.borrow().clone();
            let screen_at_1 = probe.screen_rects.borrow().clone();
            assert_eq!(logical_at_1.len(), 2, "box + text nodes");

            // Change ONLY the zoom scale; the logical tree and its keys are
            // unchanged.
            view.update(cx, |v, cx| {
                v.canvas.set_scale(2.0);
                cx.notify();
            });
            window.render_frame(cx);

            let measures_at_2 = probe.measure_count.get();
            let logical_at_2 = probe.logical_rects.borrow().clone();
            let screen_at_2 = probe.screen_rects.borrow().clone();

            // Logical layout is identical at both scales (LayoutIds are
            // per-frame; the compared values are the resolved logical
            // bounds, which must not depend on zoom).
            assert_eq!(
                logical_at_1, logical_at_2,
                "logical bounds must not change with zoom alone"
            );
            // Screen rects scale exactly by the zoom factor: each node's
            // screen size at scale 2.0 is twice its size at scale 1.0.
            for ((p1, r1), (p2, r2)) in screen_at_1.iter().zip(screen_at_2.iter()) {
                assert_eq!(p1, p2);
                assert!(
                    (r2.size.width.as_f32() - r1.size.width.as_f32() * 2.0).abs() < 0.01,
                    "width must scale: {r1:?} -> {r2:?}"
                );
                assert!(
                    (r2.size.height.as_f32() - r1.size.height.as_f32() * 2.0).abs() < 0.01,
                    "height must scale: {r1:?} -> {r2:?}"
                );
            }
            // Measured evidence, precisely scoped: between the zoom-only
            // change the keyed MEASURE CLOSURE was not re-run and the
            // logical bounds were identical. This does NOT prove zero
            // layout/shaping work: `compute_layout` and `shape_text` still
            // run every frame/prepaint, and glyphs are re-rasterized at
            // the scaled font size at each zoom.
            assert_eq!(
                measures_at_1, measures_at_2,
                "zoom-only change re-ran the keyed measure closure (count {measures_at_1} -> {measures_at_2})"
            );
        })
        .unwrap();
    }

    /// A minimal tree for the text shaping tests: one fixed column box
    /// containing one hugging text leaf with the given content, metrics
    /// and run font.
    fn text_tree(
        path: &str,
        content: &str,
        font_size: f32,
        line_height: f32,
        font: Font,
    ) -> ProtoNode {
        let mut box_style = base_style();
        box_style.display = Display::Flex;
        box_style.flex_direction = FlexDirection::Column;
        box_style.size = size(Length::from(px(400.0)), Length::from(px(300.0)));
        ProtoNode::Box(ProtoBox {
            path: "root".into(),
            style: box_style,
            background: None,
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![ProtoNode::Text(ProtoText {
                path: path.into(),
                style: base_style(),
                content: SharedString::from(content),
                font_size: px(font_size),
                line_height: px(line_height),
                color: Hsla::from(gpui_kit::rgb(0x111111)),
                font,
            })],
        })
    }

    #[gpui_kit::test]
    async fn multiline_text_measures_each_line_and_paints_each_line(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // Measurement mirrors production's per-line sum (gpui
        // elements/text.rs:768-773): height = N * line_height, width =
        // max line width. Two IDENTICAL lines must measure exactly twice
        // the height at the same width, and paint exactly twice the
        // glyphs — both facts are independent of font metrics.
        let probe = Rc::new(Probe::default());
        let (handle, view) = open_host_tree(
            cx,
            1.0,
            probe.clone(),
            text_tree("root/text", "Hello", 16.0, 24.0, Font::default()),
        )
        .await;

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let logical = probe.logical_rects.borrow().clone();
            let (_, single) = logical
                .iter()
                .find(|(p, _)| p == "root/text")
                .expect("text rect");
            assert!(
                (single.size.height.as_f32() - 24.0).abs() < 0.01,
                "one line must measure one line_height: {single:?}"
            );
            let single_width = single.size.width.as_f32();
            assert!(single_width > 0.0, "text must measure a positive width");
            let glyphs_single = probe.glyph_count.get();
            assert!(glyphs_single > 0, "one line must paint glyphs");

            view.update(cx, |v, cx| {
                v.canvas.set_root(text_tree(
                    "root/text",
                    "Hello\nHello",
                    16.0,
                    24.0,
                    Font::default(),
                ));
                cx.notify();
            });
            window.render_frame(cx);

            let logical2 = probe.logical_rects.borrow().clone();
            let (_, multi) = logical2
                .iter()
                .find(|(p, _)| p == "root/text")
                .expect("text rect");
            assert!(
                (multi.size.height.as_f32() - 48.0).abs() < 0.01,
                "two lines must measure 2 * line_height: {multi:?}"
            );
            assert!(
                (multi.size.width.as_f32() - single_width).abs() < 0.01,
                "identical lines must keep the same width: {single:?} -> {multi:?}"
            );
            assert_eq!(
                probe.glyph_count.get(),
                2 * glyphs_single,
                "each shaped line must paint its own glyphs"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn multiline_text_logical_layout_is_zoom_independent(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // The multiline envelope keeps the prototype's core guarantee:
        // the measure key excludes the zoom scale, so a zoom-only change
        // neither re-runs the keyed measure closure nor moves the logical
        // bounds, while screen rects scale exactly.
        let probe = Rc::new(Probe::default());
        let (handle, view) = open_host_tree(
            cx,
            1.0,
            probe.clone(),
            text_tree("root/text", "Hello\nWorld", 16.0, 24.0, Font::default()),
        )
        .await;

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let measures_at_1 = probe.measure_count.get();
            assert!(measures_at_1 > 0, "first layout must measure text");
            let logical_at_1 = probe.logical_rects.borrow().clone();
            let screen_at_1 = probe.screen_rects.borrow().clone();

            view.update(cx, |v, cx| {
                v.canvas.set_scale(2.0);
                cx.notify();
            });
            window.render_frame(cx);

            assert_eq!(
                probe.measure_count.get(),
                measures_at_1,
                "zoom-only change must not re-run the keyed measure closure"
            );
            assert_eq!(
                probe.logical_rects.borrow().clone(),
                logical_at_1,
                "logical bounds must not change with zoom alone"
            );
            for ((p1, r1), (p2, r2)) in screen_at_1.iter().zip(probe.screen_rects.borrow().iter()) {
                assert_eq!(p1, p2);
                assert!(
                    (r2.size.width.as_f32() - r1.size.width.as_f32() * 2.0).abs() < 0.01,
                    "width must scale: {r1:?} -> {r2:?}"
                );
                assert!(
                    (r2.size.height.as_f32() - r1.size.height.as_f32() * 2.0).abs() < 0.01,
                    "height must scale: {r1:?} -> {r2:?}"
                );
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn font_weight_change_invalidates_the_measure_key(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // The TextKey carries the whole Font: changing ONLY the weight
        // must re-run the keyed measure closure (like production's
        // TextMeasure, which compares runs/text_style — gpui
        // elements/text.rs:616-645), while a zoom-only change must not.
        let probe = Rc::new(Probe::default());
        let (handle, view) = open_host_tree(
            cx,
            1.0,
            probe.clone(),
            text_tree("root/text", "Hello", 16.0, 24.0, Font::default()),
        )
        .await;

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let measures_at_1 = probe.measure_count.get();
            assert!(measures_at_1 > 0, "first layout must measure text");

            view.update(cx, |v, cx| {
                v.canvas.set_scale(2.0);
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                probe.measure_count.get(),
                measures_at_1,
                "zoom-only change must not re-measure"
            );

            let bold = Font {
                weight: FontWeight::from(700.0),
                ..Font::default()
            };
            view.update(cx, |v, cx| {
                v.canvas
                    .set_root(text_tree("root/text", "Hello", 16.0, 24.0, bold));
                cx.notify();
            });
            window.render_frame(cx);
            assert!(
                probe.measure_count.get() > measures_at_1,
                "a font weight change must re-run the keyed measure closure"
            );
            let logical = probe.logical_rects.borrow().clone();
            let (_, rect) = logical
                .iter()
                .find(|(p, _)| p == "root/text")
                .expect("text rect");
            assert!(
                (rect.size.height.as_f32() - 24.0).abs() < 0.01,
                "weight change must not alter the line count: {rect:?}"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn multiline_text_hitbox_covers_every_line(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // The text node's scaled hitbox spans ALL shaped lines: at scale
        // 2.0 two 24px lines give a 96px screen rect, and a point inside
        // the second line's band must hit the text hitbox (ancestor masks
        // still apply — the hitbox captures them at insertion).
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(
            cx,
            2.0,
            probe.clone(),
            text_tree("root/text", "Hello\nHello", 16.0, 24.0, Font::default()),
        )
        .await;

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, text_rect) = screen
                .iter()
                .find(|(p, _)| p == "root/text")
                .expect("text rect");
            assert!(
                (text_rect.size.height.as_f32() - 96.0).abs() < 0.01,
                "two lines at scale 2.0 must give 96 screen px: {text_rect:?}"
            );
            let hitboxes = probe.hitboxes.borrow().clone();
            let text_hitbox = hitboxes
                .iter()
                .zip(screen.iter())
                .find(|(_, (p, _))| p == "root/text")
                .map(|(h, _)| h.clone())
                .expect("text hitbox");
            assert_eq!(
                text_hitbox.bounds, *text_rect,
                "hitbox must equal the scaled rect"
            );
            // First line occupies the top 48 screen px (24 logical * 2);
            // probe the second line's band.
            let second_line = point(
                px(text_rect.origin.x.as_f32() + 2.0),
                px(text_rect.origin.y.as_f32() + 48.0 + 2.0),
            );
            assert!(text_rect.contains(&second_line));
            assert!(
                text_hitbox.is_hovered_at(second_line, window),
                "a point in the second line must hit the text hitbox"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn grid_wrappers_do_not_paint_hit_or_clip(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // Grid row/cell wrappers are pure layout scaffolding: they paint
        // no quad, insert no hitbox and add no clip mask — production's
        // wrapper Divs behave the same (plain divs, overflow visible).
        // A child overflowing its fixed track still paints, clipped only
        // by the grid box itself (production's scroll:none
        // `overflow_hidden`, frame_render.rs:1623-1625).
        let children = vec![
            NodePlan::Node(box_plan(
                "root/grid/a",
                120.0,
                20.0,
                Layout::Column,
                None,
                vec![],
            )),
            NodePlan::Node(box_plan(
                "root/grid/b",
                10.0,
                10.0,
                Layout::Column,
                None,
                vec![],
            )),
            NodePlan::Node(box_plan(
                "root/grid/c",
                10.0,
                10.0,
                Layout::Column,
                None,
                vec![],
            )),
        ];
        let mut grid = box_plan("root/grid", 200.0, 100.0, Layout::Grid, None, children);
        grid.layout.as_mut().unwrap().columns = vec![TrackSpec::Fixed(50.0), TrackSpec::Fill];
        let Some(tree) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0) else {
            panic!("grid must convert")
        };
        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            // Wrappers paint nothing: no paint_order entry mentions a
            // row/cell wrapper path.
            let order = probe.paint_order.borrow().clone();
            assert!(
                order
                    .iter()
                    .all(|(p, _)| !p.contains("/row:") && !p.contains("/cell:")),
                "wrappers must not paint: {order:?}"
            );
            // Hitboxes only for content nodes: root + 3 children = 4.
            assert_eq!(
                probe.hitboxes.borrow().len(),
                4,
                "wrappers must not insert hitboxes"
            );
            // Layout: the fixed track cell is 50 wide; the 120-wide child
            // overflows it (wrappers do not clip layout either).
            let logical = probe.logical_rects.borrow().clone();
            let rect = |p: &str| {
                logical
                    .iter()
                    .find(|(path, _)| path == p)
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("missing logical rect for {p}"))
            };
            assert_eq!(rect("root/grid/cell:0").size.width.as_f32(), 50.0);
            assert_eq!(rect("root/grid/a").size.width.as_f32(), 120.0);
            // Paint clipping: the content mask active when child a's quad
            // is emitted keeps its FULL 120px width — if the 50px cell
            // wrapper added a clip mask, the intersected mask would be
            // clamped to the cell width. The grid box's own mask (200px)
            // is present and does not bind here.
            let clips = probe.paint_clips.borrow().clone();
            let (_, clip_root) = clips
                .iter()
                .find(|(p, _)| p == "root/grid")
                .expect("root paint clip");
            assert!(
                (clip_root.size.width.as_f32() - 200.0).abs() < 0.01,
                "the grid box itself must clip at its own bounds: {clip_root:?}"
            );
            let (_, clip_a) = clips
                .iter()
                .find(|(p, _)| p == "root/grid/a")
                .expect("child a paint clip");
            assert!(
                (clip_a.size.width.as_f32() - 120.0).abs() < 0.01,
                "overflowing child must not be clipped by its cell wrapper: {clip_a:?}"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn stack_wrappers_position_children_and_zoom_scales_only_at_paint(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // Stack wrappers position children like production's
        // wrap_stack_child: the center anchor centers in the stack box,
        // the parent anchor sits at the corner offset, and a center
        // offset shifts through the inner relative wrapper. Zoom changes
        // ONLY the paint mapping: logical bounds stay identical.
        let mut a = box_plan("root/stack/a", 20.0, 10.0, Layout::Column, None, vec![]);
        a.stack = Some(StackPlacement::Center { offset: (0.0, 0.0) });
        let mut b = box_plan("root/stack/b", 30.0, 10.0, Layout::Column, None, vec![]);
        b.stack = Some(StackPlacement::Parent {
            offset: (10.0, 20.0),
        });
        let mut c = box_plan("root/stack/c", 10.0, 10.0, Layout::Column, None, vec![]);
        c.stack = Some(StackPlacement::Center { offset: (5.0, 5.0) });
        let stack = box_plan(
            "root/stack",
            200.0,
            100.0,
            Layout::Stack,
            None,
            vec![NodePlan::Node(a), NodePlan::Node(b), NodePlan::Node(c)],
        );
        let Some(tree) = plan_to_proto_in(&NodePlan::Node(stack), &col_parent(), 1.0) else {
            panic!("stack must convert")
        };
        let probe = Rc::new(Probe::default());
        let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let logical_at_1 = probe.logical_rects.borrow().clone();
            let screen_at_1 = probe.screen_rects.borrow().clone();
            let rect = |p: &str| {
                logical_at_1
                    .iter()
                    .find(|(path, _)| path == p)
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("missing logical rect for {p}"))
            };
            // Center anchor: the wrapper fills the stack box (200x100)
            // and the 20x10 child is centered at (90, 45).
            let wrapper_a = rect("root/stack/a/stack-wrap");
            assert_eq!(wrapper_a.size.width.as_f32(), 200.0);
            assert_eq!(wrapper_a.size.height.as_f32(), 100.0);
            let child_a = rect("root/stack/a");
            assert!(
                (child_a.origin.x.as_f32() - 90.0).abs() < 0.01
                    && (child_a.origin.y.as_f32() - 45.0).abs() < 0.01,
                "center anchor must center the child: {:?}",
                child_a.origin
            );
            // Parent anchor: the 30x10 child sits at the corner offset
            // (10, 20).
            let child_b = rect("root/stack/b");
            assert!(
                (child_b.origin.x.as_f32() - 10.0).abs() < 0.01
                    && (child_b.origin.y.as_f32() - 20.0).abs() < 0.01,
                "parent anchor must sit at the corner offset: {:?}",
                child_b.origin
            );
            // Center + offset: pure center would be (95, 45); the inner
            // relative wrapper shifts the 10x10 child by exactly (5, 5).
            let child_c = rect("root/stack/c");
            assert!(
                (child_c.origin.x.as_f32() - 100.0).abs() < 0.01
                    && (child_c.origin.y.as_f32() - 50.0).abs() < 0.01,
                "center offset must shift through the relative wrapper: {:?}",
                child_c.origin
            );

            // Zoom-only change: logical bounds identical, screen rects
            // scale by the factor (the paint-only zoom invariant).
            view.update(cx, |v, cx| {
                v.canvas.set_scale(2.0);
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                probe.logical_rects.borrow().clone(),
                logical_at_1,
                "logical bounds must not change with zoom alone"
            );
            for ((p1, r1), (p2, r2)) in screen_at_1.iter().zip(probe.screen_rects.borrow().iter()) {
                assert_eq!(p1, p2);
                assert!(
                    (r2.size.width.as_f32() - r1.size.width.as_f32() * 2.0).abs() < 0.01,
                    "width must scale: {r1:?} -> {r2:?}"
                );
                assert!(
                    (r2.size.height.as_f32() - r1.size.height.as_f32() * 2.0).abs() < 0.01,
                    "height must scale: {r1:?} -> {r2:?}"
                );
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn scaled_hitboxes_align_with_scaled_geometry(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host(cx, 2.0, probe.clone()).await;

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let hitboxes = probe.hitboxes.borrow().clone();
            assert_eq!(hitboxes.len(), 2, "one hitbox per node");
            let screen = probe.screen_rects.borrow().clone();
            // Every hitbox matches its node's scaled screen rect exactly.
            for (hitbox, (_path, rect)) in hitboxes.iter().zip(screen.iter()) {
                assert_eq!(hitbox.bounds, *rect, "hitbox must equal the scaled rect");
            }
            // At scale 2.0 the box node's screen rect is twice its logical
            // size (element origin cancels in the size ratio).
            let logical = probe.logical_rects.borrow().clone();
            let (_, logical_box) = logical.iter().find(|(p, _)| p == "root/box").expect("box");
            let (_, screen_box) = screen.iter().find(|(p, _)| p == "root/box").expect("box");
            assert!(
                (screen_box.size.width.as_f32() - logical_box.size.width.as_f32() * 2.0).abs()
                    < 0.01,
                "box width must be scaled 2x: {logical_box:?} -> {screen_box:?}"
            );

            // Pointer hit-testing: a point inside the scaled box rect but
            // outside the text must hit the box's hitbox and not the text
            // hitbox (GPUI hit-testing against the scaled bounds).
            let text_rect = screen
                .iter()
                .find(|(p, _)| p == "root/box/text")
                .map(|(_, r)| *r)
                .expect("text rect");
            let box_rect = *screen_box;
            // A point in the box but outside the text (bottom-right area).
            let probe_point = point(
                px(box_rect.origin.x.as_f32() + box_rect.size.width.as_f32() - 2.0),
                px(box_rect.origin.y.as_f32() + box_rect.size.height.as_f32() - 2.0),
            );
            assert!(
                !text_rect.contains(&probe_point),
                "probe point must be outside text"
            );
            let hitbox_at = |path: &str| {
                hitboxes
                    .iter()
                    .zip(screen.iter())
                    .find(|(_, (p, _))| p == path)
                    .map(|(h, _)| h.clone())
                    .unwrap_or_else(|| panic!("hitbox for {path}"))
            };
            let box_hitbox = hitbox_at("root/box");
            let text_hitbox = hitbox_at("root/box/text");
            assert!(
                box_hitbox.is_hovered_at(probe_point, window),
                "scaled point must hit the scaled box hitbox"
            );
            assert!(
                !text_hitbox.is_hovered_at(probe_point, window),
                "scaled point outside the text must not hit the text hitbox"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn pointer_input_routes_to_the_scaled_hitbox(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{InputEvent as _, Modifiers, MouseMoveEvent};

        let probe = Rc::new(Probe::default());
        let (handle, _view) = open_host(cx, 4.0, probe.clone()).await;

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, box_rect) = screen.iter().find(|(p, _)| p == "root/box").expect("box");
            let box_rect = *box_rect;
            // Target the center of the SCALED box rect.
            let target = point(
                px(box_rect.origin.x.as_f32() + box_rect.size.width.as_f32() / 2.0),
                px(box_rect.origin.y.as_f32() + box_rect.size.height.as_f32() / 2.0),
            );
            window.dispatch_event(
                MouseMoveEvent {
                    position: target,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            // After the move, the hitbox under the pointer is the scaled
            // box hitbox (hit-testing used the scaled bounds).
            let hitboxes = probe.hitboxes.borrow().clone();
            let box_hitbox = hitboxes
                .iter()
                .zip(screen.iter())
                .find(|(_, (p, _))| p == "root/box")
                .map(|(h, _)| h.clone())
                .expect("box hitbox");
            assert!(
                box_hitbox.is_hovered(window),
                "the box hitbox under the scaled pointer must be hovered"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn chip_stays_screen_space_and_unclipped_across_zoom(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 4: the rect-only label chip keeps a constant SCREEN size
        // at every zoom (the anchor scales with the placement, the size
        // does not) and is NOT clipped by the placement rect —
        // production's `placement_rect_element` has no overflow clip.
        let probe = Rc::new(Probe::default());
        let colors = gpui_kit::component::ColorTokens::light();
        let rect = super::super::board_canvas::PlacementRect {
            id: "p".into(),
            x: 20.0,
            y: 20.0,
            w: 60.0,
            h: 30.0,
            label: "unresolved frame: missing.frame.json".into(),
            resolved: false,
        };
        let fill = super::super::board_canvas::SURFACE_FILL_FALLBACK;
        let mut root_style = base_style();
        root_style.display = Display::Flex;
        root_style.flex_direction = FlexDirection::Column;
        root_style.size = size(Length::from(px(400.0)), Length::from(px(300.0)));
        let tree = ProtoNode::Box(ProtoBox {
            path: "content".into(),
            style: root_style,
            background: None,
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![ProtoNode::Box(unresolved_placement_proto_box(
                "pre:", &rect, fill, &colors,
            ))],
        });
        let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        let placement_path = "pre:/placement".to_string();
        let chip_path = namespaced_element_id("pre:", "placement-label");

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            let screen_at_1 = probe.screen_rects.borrow().clone();
            let chip_at_1 = screen_at_1
                .iter()
                .find(|(p, _)| p == &chip_path)
                .map(|(_, r)| *r)
                .expect("chip screen rect at scale 1");
            let placement_at_1 = screen_at_1
                .iter()
                .find(|(p, _)| p == &placement_path)
                .map(|(_, r)| *r)
                .expect("placement screen rect at scale 1");
            let clips_at_1 = probe.paint_clips.borrow().clone();
            let chip_clip_at_1 = clips_at_1
                .iter()
                .find(|(p, _)| p == &chip_path)
                .map(|(_, r)| *r)
                .expect("chip paint clip at scale 1");

            // Zoom-only change.
            view.update(cx, |v, cx| {
                v.canvas.set_scale(2.0);
                cx.notify();
            });
            window.render_frame(cx);

            let screen_at_2 = probe.screen_rects.borrow().clone();
            let chip_at_2 = screen_at_2
                .iter()
                .find(|(p, _)| p == &chip_path)
                .map(|(_, r)| *r)
                .expect("chip screen rect at scale 2");
            let placement_at_2 = screen_at_2
                .iter()
                .find(|(p, _)| p == &placement_path)
                .map(|(_, r)| *r)
                .expect("placement screen rect at scale 2");

            // SIZE is invariant across zoom (screen-space constant)…
            assert_eq!(
                chip_at_1.size, chip_at_2.size,
                "chip size must not scale with zoom"
            );
            // …while the ANCHOR scales exactly like the placement's own
            // screen origin (chip = placement origin + constant inset).
            let chip_delta = (
                chip_at_2.origin.x.as_f32() - chip_at_1.origin.x.as_f32(),
                chip_at_2.origin.y.as_f32() - chip_at_1.origin.y.as_f32(),
            );
            let placement_delta = (
                placement_at_2.origin.x.as_f32() - placement_at_1.origin.x.as_f32(),
                placement_at_2.origin.y.as_f32() - placement_at_1.origin.y.as_f32(),
            );
            assert_eq!(
                chip_delta, placement_delta,
                "chip anchor must scale exactly like the placement origin"
            );
            assert!(
                chip_delta.0 > 0.0 && chip_delta.1 > 0.0,
                "zoom 1→2 must move the anchor outward"
            );
            // The chip is NOT clipped by the 60x30 placement rect: its
            // paint clip is the content root mask (400x300 logical,
            // scaled), which is far larger than the placement.
            assert_eq!(
                chip_clip_at_1.size,
                size(px(400.0), px(300.0)),
                "chip paints under the content root mask, not the placement rect"
            );
            let clips_at_2 = probe.paint_clips.borrow().clone();
            let chip_clip_at_2 = clips_at_2
                .iter()
                .find(|(p, _)| p == &chip_path)
                .map(|(_, r)| *r)
                .expect("chip paint clip at scale 2");
            assert_eq!(chip_clip_at_2.size, size(px(800.0), px(600.0)));
            // The chip is wider than the placement rect (long label) and
            // still paints — proof the overflow is not clipped away.
            assert!(
                chip_at_1.size.width.as_f32() > rect.w,
                "long label chip overflows the placement rect"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn placements_paint_and_hit_in_board_order(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 4: paint/hit order = tree order = board order. Overlapping
        // placements: the later one paints on top; a rect-only chip
        // paints inside its own placement's subtree (after its
        // background, before its outline overlay).
        let probe = Rc::new(Probe::default());
        let colors = gpui_kit::component::ColorTokens::light();
        let fill = super::super::board_canvas::SURFACE_FILL_FALLBACK;
        let rect_a = super::super::board_canvas::PlacementRect {
            id: "a".into(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
            label: "a".into(),
            resolved: true,
        };
        let rect_b = super::super::board_canvas::PlacementRect {
            id: "b".into(),
            x: 50.0,
            y: 50.0,
            w: 100.0,
            h: 100.0,
            label: "b".into(),
            resolved: true,
        };
        let rect_c = super::super::board_canvas::PlacementRect {
            id: "c".into(),
            x: 25.0,
            y: 25.0,
            w: 40.0,
            h: 20.0,
            label: "unresolved frame: c.frame.json".into(),
            resolved: false,
        };
        let leaf = || {
            ProtoNode::Group(ProtoGroup {
                path: "leaf".into(),
                style: base_style(),
                children: vec![],
            })
        };
        let mut root_style = base_style();
        root_style.display = Display::Flex;
        root_style.flex_direction = FlexDirection::Column;
        root_style.size = size(Length::from(px(400.0)), Length::from(px(300.0)));
        let tree = ProtoNode::Box(ProtoBox {
            path: "content".into(),
            style: root_style,
            background: None,
            border: None,
            radius: 0.0,
            shadows: Vec::new(),
            clip_children: true,
            scroll: None,
            children: vec![
                ProtoNode::Box(placement_proto_box("pa:", &rect_a, fill, &colors, leaf())),
                ProtoNode::Box(placement_proto_box("pb:", &rect_b, fill, &colors, leaf())),
                ProtoNode::Box(unresolved_placement_proto_box(
                    "pc:", &rect_c, fill, &colors,
                )),
            ],
        });
        let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        let chip_path = namespaced_element_id("pc:", "placement-label");

        cx.update_window(handle, |_view, window, cx| {
            window.render_frame(cx);
            // Paint order: background quads in tree order (root content
            // box first, then placements in board order — later siblings
            // on top).
            let order = probe.paint_order.borrow().clone();
            let backgrounds: Vec<&str> = order
                .iter()
                .filter(|(_, phase)| *phase == PaintPhase::BoxBackground)
                .map(|(p, _)| p.as_str())
                .collect();
            assert_eq!(
                backgrounds,
                vec!["content", "pa:/placement", "pb:/placement", "pc:/placement"],
                "backgrounds paint in tree/board order"
            );
            // The chip paints inside c's subtree: after c's background
            // and before c's screen-space outline overlay.
            let pos = |path: &str, phase: PaintPhase| {
                order
                    .iter()
                    .position(|(p, ph)| p == path && *ph == phase)
                    .unwrap_or_else(|| panic!("missing {phase:?} for {path}"))
            };
            let c_bg = pos("pc:/placement", PaintPhase::BoxBackground);
            let chip_bg = pos(&chip_path, PaintPhase::ChromeChip);
            let c_outline = pos("pc:/placement", PaintPhase::ChromeOverlay);
            assert!(
                c_bg < chip_bg && chip_bg < c_outline,
                "chip must paint after its placement background and before its outline"
            );
            // Hit/screen-rect insertion order = tree order (reverse
            // hit-test gives later siblings priority).
            let screen_rects = probe.screen_rects.borrow();
            let screen_paths: Vec<&str> = screen_rects.iter().map(|(p, _)| p.as_str()).collect();
            let index_of = |path: &str| {
                screen_paths
                    .iter()
                    .position(|p| *p == path)
                    .unwrap_or_else(|| panic!("missing screen rect for {path}"))
            };
            assert!(index_of("pa:/placement") < index_of("pb:/placement"));
            assert!(index_of("pb:/placement") < index_of("pc:/placement"));
            assert!(index_of("pc:/placement") < index_of(&chip_path));
        })
        .unwrap();
    }

    /// Write a minimal temp project with TWO placements: `p-good`
    /// (convertible column root) and `p-unsupported` (text root carrying
    /// box paint — outside the prototype envelope since item 5 brought
    /// scrolling inside), for the mixed-board fallback tests.
    fn write_mixed_project(dir: &std::path::Path) {
        fn write(dir: &std::path::Path, name: &str, content: &str) {
            std::fs::write(dir.join(name), content).unwrap();
        }
        std::fs::create_dir_all(dir).unwrap();
        write(
            dir,
            "project.json",
            r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "cc-mixed",
      "name": "CC Mixed",
      "author": "test",
      "created": "2026-01-01",
      "updated": "2026-01-01"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["board.json"],
    "frames": ["good.frame.json", "unsupported.frame.json"],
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
      },
      "text": {
        "$type": "dimension",
        "tokens": { "md": { "$value": "15px" } }
      }
    }
  }
}"##,
        );
        write(
            dir,
            "board.json",
            r##"{
  "Board": {
    "meta": { "id": "cc", "title": "CC Mixed" },
    "parent": { "project": "cc-mixed" },
    "layout": "absolute",
    "frames": [
      {
        "id": "p-good",
        "frame": "good.frame.json",
        "position": { "x": 0, "y": 0 }
      },
      {
        "id": "p-unsupported",
        "frame": "unsupported.frame.json",
        "position": { "x": 400, "y": 0 }
      }
    ]
  }
}"##,
        );
        write(
            dir,
            "good.frame.json",
            r##"{
  "Frame": {
    "id": "good",
    "title": "Good",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 320, "height": 200 },
    "root": {
      "id": "root",
      "type": "container",
      "props": {
        "container": {
          "layout": "column",
          "width": { "mode": "fixed", "value": 320 },
          "height": { "mode": "fixed", "value": 200 }
        }
      },
      "style": { "background": "$color.surface" },
      "children": [
        {
          "id": "label",
          "type": "text",
          "props": {
            "text": { "content": "good root", "size": "$text.md" }
          },
          "style": { "color": "$color.on-surface" }
        }
      ]
    }
  }
}"##,
        );
        write(
            dir,
            "unsupported.frame.json",
            r##"{
  "Frame": {
    "id": "unsupported",
    "title": "Unsupported",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 320, "height": 200 },
    "root": {
      "id": "root",
      "type": "text",
      "props": {
        "text": { "content": "unsupported root", "size": "$text.md" }
      },
      "style": { "background": "$color.surface", "color": "$color.on-surface" }
    }
  }
}"##,
        );
    }

    #[test]
    fn prototype_content_returns_none_when_no_placement_is_renderable() {
        // Item 4: whole-board fallback to production ONLY when zero
        // placements are renderable. The unsupported-root project has a
        // single resolved placement whose root is a text leaf carrying
        // box paint (outside the envelope) — not renderable.
        let tmp = std::env::temp_dir().join(format!("proto-cc-zero-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_unsupported_root_project(&tmp);
        let project = load_project_dir(&tmp);
        let board = board_of(&project, "board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = gpui_kit::component::ColorTokens::light();
        let built_before = PROTOTYPE_CANVAS_BUILT.with(|c| c.get());
        assert!(
            with_test_registry("board.json", |scrolls| {
                prototype_content(
                    &project,
                    board,
                    "board.json",
                    &rects,
                    1.0,
                    1000.0,
                    1000.0,
                    1,
                    &colors,
                    scrolls,
                )
            })
            .is_none(),
            "zero renderable placements must fall back to production"
        );
        assert_eq!(
            PROTOTYPE_CANVAS_BUILT.with(|c| c.get()),
            built_before,
            "no CustomCanvas may be built on the whole-board fallback"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn prototype_content_mixed_board_renders_identified_fallback_and_diagnostic() {
        // Item 4: with at least one renderable placement, ALL placements
        // are included in board order; the non-convertible resolved root
        // gets an identified fallback inside its placement plus a
        // PrototypeUnsupported diagnostic with a stable path, pushed
        // before the per-placement log.
        let tmp = std::env::temp_dir().join(format!("proto-cc-mixed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_mixed_project(&tmp);
        let project = load_project_dir(&tmp);
        let board = board_of(&project, "board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = gpui_kit::component::ColorTokens::light();

        // build_placement level: the unsupported root is not renderable
        // and carries the PrototypeUnsupported diagnostic with the
        // stable root path.
        let id_prefix = placement_id_prefix(5, "board.json", "p-unsupported");
        let build = build_placement(&project, &id_prefix, &board.frames[1], &rects[1], &colors);
        assert!(!build.renderable, "unsupported root is not renderable");
        let unsupported = build
            .diags
            .of_kind(super::super::diagnostics::DiagnosticKind::PrototypeUnsupported);
        assert_eq!(unsupported.len(), 1, "exactly one fallback diagnostic");
        assert_eq!(unsupported[0].node_path(), "root", "stable root path");
        // The fallback node is an identified placeholder inside the
        // placement box.
        let ProtoNode::Box(placement_box) = &build.node else {
            panic!("placement node must be a box")
        };
        let ProtoNode::Box(fallback) = &placement_box.children[0] else {
            panic!("fallback must be a placeholder box")
        };
        assert!(
            fallback.path.ends_with("unsupported-root"),
            "fallback carries the identified placeholder path: {}",
            fallback.path
        );

        // The good placement is renderable with no fallback diagnostic.
        let good_prefix = placement_id_prefix(5, "board.json", "p-good");
        let good = build_placement(&project, &good_prefix, &board.frames[0], &rects[0], &colors);
        assert!(good.renderable);
        assert!(
            good.diags
                .of_kind(super::super::diagnostics::DiagnosticKind::PrototypeUnsupported)
                .is_empty()
        );

        // prototype_content level: the mixed board still builds a canvas
        // with BOTH placements in board order.
        let canvas = with_test_registry("board.json", |scrolls| {
            prototype_content(
                &project,
                board,
                "board.json",
                &rects,
                1.0,
                2000.0,
                1000.0,
                5,
                &colors,
                scrolls,
            )
        })
        .expect("mixed board has one renderable placement");
        let root = canvas_root(&canvas);
        assert_eq!(root.children.len(), 2);
        let ProtoNode::Box(first) = &root.children[0] else {
            panic!("first placement must be a box")
        };
        assert!(first.path.contains("p-good"), "board order: {}", first.path);
        let ProtoNode::Box(second) = &root.children[1] else {
            panic!("second placement must be a box")
        };
        assert!(
            second.path.contains("p-unsupported"),
            "board order: {}",
            second.path
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Write a minimal temp project whose ONLY frame root is an
    /// unsupported prototype root (a text leaf carrying box paint —
    /// outside the envelope since item 5 brought scrolling inside), so
    /// `prototype_content` must return `None` and the production
    /// renderer must keep the board content.
    fn write_unsupported_root_project(dir: &std::path::Path) {
        fn write(dir: &std::path::Path, name: &str, content: &str) {
            std::fs::write(dir.join(name), content).unwrap();
        }
        std::fs::create_dir_all(dir).unwrap();
        write(
            dir,
            "project.json",
            r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "cc-unsupported",
      "name": "CC Unsupported Root",
      "author": "test",
      "created": "2026-01-01",
      "updated": "2026-01-01"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["board.json"],
    "frames": ["frame.json"],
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
      },
      "text": {
        "$type": "dimension",
        "tokens": { "md": { "$value": "15px" } }
      }
    }
  }
}"##,
        );
        write(
            dir,
            "board.json",
            r##"{
  "Board": {
    "meta": { "id": "cc", "title": "CC Unsupported" },
    "parent": { "project": "cc-unsupported" },
    "layout": "absolute",
    "frames": [
      {
        "id": "demo",
        "frame": "frame.json",
        "position": { "x": 0, "y": 0 }
      }
    ]
  }
}"##,
        );
        write(
            dir,
            "frame.json",
            r##"{
  "Frame": {
    "id": "demo",
    "title": "Demo",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 320, "height": 200 },
    "root": {
      "id": "root",
      "type": "text",
      "props": {
        "text": { "content": "unsupported root", "size": "$text.md" }
      },
      "style": { "background": "$color.surface", "color": "$color.on-surface" }
    }
  }
}"##,
        );
    }

    #[gpui_kit::test]
    async fn gated_full_path_selects_custom_canvas_only_for_supported_roots(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        // Race-free gate: only READS the process-global environment. When
        // the prototype is disabled this test is a no-op; the
        // prototype-enabled test run (env var set) exercises the full
        // gated path through the production CanvasView. Observation is
        // thread-local, so parallel tests cannot leak into it.
        if !prototype_enabled() {
            return;
        }
        cx.update(gpui_kit::init);
        let calls = || PROTOTYPE_CONTENT_CALLS.with(|c| c.get());
        let built = || PROTOTYPE_CANVAS_BUILT.with(|c| c.get());

        // ONE CanvasView window for both scenarios: scenario 2 re-opens
        // the same view with the unsupported project, so no second
        // window can re-render and contaminate the counters.
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let (handle, view) = cx
            .update(move |cx| {
                gpui_kit::open_window(
                    gpui_kit::WindowOptions {
                        window_bounds: Some(gpui_kit::WindowBounds::Windowed(Bounds::new(
                            Default::default(),
                            size(px(1400.0), px(900.0)),
                        ))),
                        ..Default::default()
                    },
                    cx,
                    move |window, cx| {
                        let view = cx.new(|cx| crate::canvas::CanvasView::new(window, cx));
                        let result = crate::canvas::try_open_project(&dir);
                        view.update(cx, |v, cx| {
                            v.apply_open_result(&dir, window, cx, result);
                        });
                        view
                    },
                )
            })
            .await
            .expect("open test window");
        let handle = handle.into();

        // Scenario 1: a project whose placement root IS supported must
        // select the custom path — the counters prove the production
        // hook actually invoked `prototype_content` and built a
        // CustomCanvas (not merely a render without panic).
        let (calls_before, built_before) = (calls(), built());
        cx.update_window(handle, |_any, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
        assert!(calls() > calls_before, "hook must invoke prototype_content");
        assert!(
            built() > built_before,
            "supported root must build a CustomCanvas through the hook"
        );

        // Scenario 2: re-open the SAME view with a project whose ONLY
        // placement root is unsupported (text leaf with box paint): the hook
        // still runs (calls increase) but must fall back to the
        // production renderer (no CustomCanvas built). The project must
        // actually open first, so the assertion is not vacuous.
        let tmp = std::env::temp_dir().join(format!("proto-cc-unsupported-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_unsupported_root_project(&tmp);
        cx.update_window(handle, |_any, window, cx| {
            let result = crate::canvas::try_open_project(&tmp);
            view.update(cx, |v, cx| {
                v.apply_open_result(&tmp, window, cx, result);
            });
        })
        .unwrap();
        let (calls_before, built_before) = (calls(), built());
        cx.update_window(handle, |_any, window, cx| {
            assert!(
                view.read(cx).active_project.is_some(),
                "unsupported-root project must actually open"
            );
            window.render_frame(cx);
        })
        .unwrap();
        assert!(calls() > calls_before, "hook must invoke prototype_content");
        assert_eq!(
            built(),
            built_before,
            "unsupported root must fall back to the production renderer"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // -- Item 5: inner scrolling + scrollbars + Wave A2 routing --

    use super::super::frame_render::ScrollbarPaint;
    use super::super::presentation::ScrollbarVisibility;

    /// Item 5: convert a scrolling column plan (fixed w×h viewport with
    /// fixed-height children) into a prototype tree, returning the tree
    /// plus the scroller's standalone runtime state for assertions.
    fn scroller_tree(
        path: &str,
        w: f32,
        h: f32,
        child_heights: &[f32],
        scroll: Scroll,
        scrollbar: Option<ScrollbarPaint>,
    ) -> (ProtoNode, ProtoScroll) {
        let children: Vec<NodePlan> = child_heights
            .iter()
            .enumerate()
            .map(|(i, ch)| {
                NodePlan::Node(box_plan(
                    &format!("{path}/c{i}"),
                    w,
                    *ch,
                    Layout::Column,
                    None,
                    vec![],
                ))
            })
            .collect();
        let mut plan = box_plan(path, w, h, Layout::Column, None, children);
        plan.layout.as_mut().unwrap().scroll = scroll;
        plan.paint.scrollbar = scrollbar;
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&NodePlan::Node(plan), &ParentCtx::Viewport, 1.0)
        else {
            panic!("scrolling plan must convert")
        };
        let scroll_plan = b.scroll.clone().expect("scroll plan must exist");
        (ProtoNode::Box(b), scroll_plan)
    }

    /// Find a scroller's runtime plan in a converted tree by node path.
    fn find_scroll_by_path(node: &ProtoNode, path: &str) -> Option<ProtoScroll> {
        match node {
            ProtoNode::Box(b) => {
                if b.path == path {
                    return b.scroll.clone();
                }
                b.children.iter().find_map(|c| find_scroll_by_path(c, path))
            }
            ProtoNode::Group(g) => g.children.iter().find_map(|c| find_scroll_by_path(c, path)),
            ProtoNode::Text(_) | ProtoNode::Chrome(_) => None,
        }
    }

    #[test]
    fn map_with_offset_shifts_screen_px_after_the_scale() {
        // Item 5: the accumulated inner scroll offset is applied AFTER
        // the zoom scale (handle offsets are SCREEN px), and the
        // zero-offset wrappers reduce to the original mapping.
        let logical = point(px(10.0), px(20.0));
        let root_origin = point(px(5.0), px(5.0));
        let element_origin = point(px(100.0), px(200.0));
        let offset = point(px(-30.0), px(-40.0));
        // scale 2: (10-5)*2 + 100 - 30 = 80; (20-5)*2 + 200 - 40 = 190.
        assert_eq!(
            map_point_with_offset(logical, root_origin, element_origin, 2.0, offset),
            point(px(80.0), px(190.0))
        );
        // The wrappers are the zero-offset variants.
        assert_eq!(
            map_point(logical, root_origin, element_origin, 2.0),
            map_point_with_offset(logical, root_origin, element_origin, 2.0, Point::default())
        );
        assert_eq!(
            map_rect(
                Bounds::new(logical, size(px(4.0), px(6.0))),
                root_origin,
                element_origin,
                2.0
            ),
            map_rect_with_offset(
                Bounds::new(logical, size(px(4.0), px(6.0))),
                root_origin,
                element_origin,
                2.0,
                Point::default()
            )
        );
        // Nested scrollers SUM their screen offsets.
        let summed = point(offset.x + px(-5.0), offset.y + px(-5.0));
        assert_eq!(
            map_point_with_offset(logical, root_origin, element_origin, 2.0, summed),
            point(px(75.0), px(185.0))
        );
        // Rect size scales but is NOT offset.
        let rect = map_rect_with_offset(
            Bounds::new(logical, size(px(4.0), px(6.0))),
            root_origin,
            element_origin,
            2.0,
            offset,
        );
        assert_eq!(rect.size, size(px(8.0), px(12.0)));
        assert_eq!(rect.origin, point(px(80.0), px(190.0)));
    }

    #[test]
    fn scroll_max_publish_scales_rounds_and_clamps_at_zero() {
        // Item 5: pure max computation — padded content − viewport in
        // LOGICAL px, published as max × scale rounded to 2 decimals and
        // clamped at 0 (production's round_to_two_decimals + max(0)).
        let max = scroll_max_logical(
            size(px(300.0), px(500.0)),
            (px(0.0), px(0.0)),
            size(px(100.0), px(100.0)),
        );
        assert_eq!(max, point(px(200.0), px(400.0)));
        // Scale 2 publishes double, in screen px.
        assert_eq!(publish_max_screen(max, 2.0), point(px(400.0), px(800.0)));
        // Padding adds to the content side.
        let padded = scroll_max_logical(
            size(px(300.0), px(500.0)),
            (px(10.0), px(20.0)),
            size(px(100.0), px(100.0)),
        );
        assert_eq!(padded, point(px(210.0), px(420.0)));
        // Rounding to 2 decimals at publish time.
        let fractional = scroll_max_logical(
            size(px(100.126), px(100.0)),
            (px(0.0), px(0.0)),
            size(px(100.0), px(100.0)),
        );
        assert_eq!(publish_max_screen(fractional, 1.0).x, px(0.13));
        // Negative raw max (content fits) publishes 0.
        let fits = scroll_max_logical(
            size(px(50.0), px(50.0)),
            (px(0.0), px(0.0)),
            size(px(100.0), px(100.0)),
        );
        assert_eq!(publish_max_screen(fits, 2.0), Point::default());
    }

    #[test]
    fn scrollbar_plan_visibility_none_default_and_explicit() {
        // Item 5: the resolved scrollbar composite maps like production's
        // make_scrollbar — visibility none renders NO element, an absent
        // composite defaults to Hover, auto → Hover, always → Always;
        // colors carry the accumulated opacity and width/radius stay
        // LOGICAL px (scaled only at native scrollbar creation).
        use super::super::frame_render::ScrollbarPaint;
        let bar = |visibility| {
            Some(ScrollbarPaint {
                thumb: Some(gpui_kit::rgb(0x888888)),
                track: Some(gpui_kit::rgb(0x333333)),
                width: Some(8.0),
                radius: Some(4.0),
                visibility,
            })
        };
        // visibility none -> no scrollbar element.
        let (_, scroll) = scroller_tree(
            "root",
            100.0,
            100.0,
            &[300.0],
            Scroll::Vertical,
            bar(ScrollbarVisibility::None),
        );
        assert!(scroll.scrollbar.is_none(), "visibility none -> no element");
        // Absent composite -> default Hover plan.
        let (_, scroll) = scroller_tree("root", 100.0, 100.0, &[300.0], Scroll::Vertical, None);
        let plan = scroll.scrollbar.as_ref().expect("default plan");
        assert_eq!(plan.mode, ScrollbarMode::Hover);
        assert_eq!(plan.axis, ScrollbarAxis::Vertical);
        assert!(plan.thumb.is_none() && plan.track.is_none());
        assert!(plan.width.is_none() && plan.radius.is_none());
        // Explicit composite: auto -> Hover, always -> Always, colors
        // with composed opacity (inherited 0.5 × node 0.5 = 0.25),
        // width/radius logical.
        for (visibility, mode) in [
            (ScrollbarVisibility::Auto, ScrollbarMode::Hover),
            (ScrollbarVisibility::Always, ScrollbarMode::Always),
        ] {
            let mut plan = box_plan("root", 100.0, 100.0, Layout::Column, None, vec![]);
            plan.layout.as_mut().unwrap().scroll = Scroll::Horizontal;
            plan.paint.scrollbar = bar(visibility);
            plan.paint.opacity = Some(0.5);
            let Some(ProtoNode::Box(b)) =
                plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 0.5)
            else {
                panic!("scrolling box must convert")
            };
            let scroll = b.scroll.as_ref().expect("scroll plan");
            let plan = scroll.scrollbar.as_ref().expect("scrollbar plan");
            assert_eq!(plan.mode, mode);
            assert_eq!(plan.axis, ScrollbarAxis::Horizontal);
            assert_eq!(plan.width, Some(8.0));
            assert_eq!(plan.radius, Some(4.0));
            let thumb = plan.thumb.expect("thumb color");
            assert!(
                (thumb.a - 0.25).abs() < 1e-6,
                "thumb alpha carries the composed opacity: {}",
                thumb.a
            );
            let track = plan.track.expect("track color");
            assert!((track.a - 0.25).abs() < 1e-6);
        }
        // scroll both -> Both axis.
        let (_, scroll) = scroller_tree("root", 100.0, 100.0, &[300.0], Scroll::Both, None);
        assert_eq!(
            scroll.scrollbar.as_ref().expect("plan").axis,
            ScrollbarAxis::Both
        );
    }

    #[test]
    fn scrollbar_element_ids_are_injective_per_scroller() {
        // Item 5: the native scrollbar id is namespaced by the scroller's
        // element id (same construction as production's make_scrollbar),
        // so two scrollers never share ScrollbarState (keyed by global
        // element id) and never collide with the registry key or the
        // board-level canvas id.
        let a = namespaced_element_id("prefix/root/a", "scrollbar");
        let b = namespaced_element_id("prefix/root/b", "scrollbar");
        assert_ne!(a, b);
        assert_ne!(a, scroll_registry_key("prefix/root/a"));
        assert_ne!(
            ElementId::Name(a.clone().into()),
            custom_canvas_element_id(1, "board.json")
        );
        assert_eq!(a, namespaced_element_id("prefix/root/a", "scrollbar"));
    }

    #[gpui_kit::test]
    async fn scroller_publishes_metrics_clamps_and_maps_children_with_offset(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 5: a custom scroller publishes viewport/max (SCREEN px),
        // re-clamps its retained handle into [-max, 0] BEFORE mapping
        // children, and shifts descendants by the handle offset while
        // the scroller itself stays put.
        let (tree, scroll) = scroller_tree(
            "root",
            100.0,
            100.0,
            &[100.0, 100.0, 100.0],
            Scroll::Vertical,
            None,
        );
        let handle = scroll.handle.clone();
        let metrics = scroll.metrics.clone();
        let probe = Rc::new(Probe::default());
        let (win, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(win, |_view, window, cx| {
            window.render_frame(cx);
            // Content union 300 logical px in a 100px viewport -> max 200.
            assert_eq!(metrics.max_offset.borrow().y, px(200.0));
            assert_eq!(metrics.max_offset.borrow().x, px(0.0));
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            assert_eq!(*metrics.viewport.borrow(), *root_rect);
            let (_, c2) = screen.iter().find(|(p, _)| p == "root/c2").expect("c2");
            assert_eq!(c2.origin.y, root_rect.origin.y + px(200.0));
            // Scroll down 50 SCREEN px: descendants shift, root stays.
            handle.set_offset(point(px(0.0), px(-50.0)));
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect2) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let (_, c0) = screen.iter().find(|(p, _)| p == "root/c0").expect("c0");
            let (_, c2b) = screen.iter().find(|(p, _)| p == "root/c2").expect("c2");
            assert_eq!(*root_rect2, *root_rect, "the scroller itself never moves");
            assert_eq!(c0.origin.y, root_rect.origin.y - px(50.0));
            assert_eq!(c2b.origin.y, root_rect.origin.y + px(150.0));
            // Re-clamp: an offset beyond the max is pulled back to -max
            // BEFORE the children are mapped.
            handle.set_offset(point(px(0.0), px(-500.0)));
            window.render_frame(cx);
            assert_eq!(handle.offset().y, px(-200.0));
            let screen = probe.screen_rects.borrow().clone();
            let (_, c0c) = screen.iter().find(|(p, _)| p == "root/c0").expect("c0");
            assert_eq!(c0c.origin.y, root_rect.origin.y - px(200.0));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn scroller_max_and_reclamp_follow_zoom_and_content_changes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 5: the published max scales with the zoom (logical max ×
        // scale) and the handle is re-clamped every prepaint when the max
        // shrinks — zoom-out and content changes included (the native
        // div prepaint never runs for a custom scroller).
        let (tree, scroll) = scroller_tree(
            "root",
            100.0,
            100.0,
            &[100.0, 100.0, 100.0],
            Scroll::Vertical,
            None,
        );
        let handle = scroll.handle.clone();
        let metrics = scroll.metrics.clone();
        let probe = Rc::new(Probe::default());
        let canvas = make_canvas_tree(2.0, probe.clone(), tree);
        let (win, view) = open_host_canvas(cx, canvas).await;
        cx.update_window(win, |_view, window, cx| {
            window.render_frame(cx);
            // Scale 2: logical max 200 -> SCREEN max 400.
            assert_eq!(metrics.max_offset.borrow().y, px(400.0));
            handle.set_offset(point(px(0.0), px(-300.0)));
            window.render_frame(cx);
            assert_eq!(handle.offset().y, px(-300.0), "within the scale-2 max");
            // Zoom out to 1: max halves to 200 -> re-clamp.
            view.update(cx, |v, cx| {
                v.canvas.set_scale(1.0);
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(metrics.max_offset.borrow().y, px(200.0));
            assert_eq!(handle.offset().y, px(-200.0), "re-clamped on zoom-out");
            // Content shrink (2 children instead of 3): max 100. The new
            // tree carries FRESH standalone state (this host has no
            // registry — production wires the retained state back in via
            // patch_scroll_handles), so drive the NEW scroller's shared
            // Rc state, exactly like the production registry would.
            let (tree2, scroll2) = scroller_tree(
                "root",
                100.0,
                100.0,
                &[100.0, 100.0],
                Scroll::Vertical,
                None,
            );
            let handle2 = scroll2.handle.clone();
            let metrics2 = scroll2.metrics.clone();
            view.update(cx, |v, cx| {
                v.canvas.set_root(tree2);
                cx.notify();
            });
            handle2.set_offset(point(px(0.0), px(-500.0)));
            window.render_frame(cx);
            assert_eq!(metrics2.max_offset.borrow().y, px(100.0));
            assert_eq!(
                handle2.offset().y,
                px(-100.0),
                "re-clamped on content shrink"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn nested_scrollers_sum_offsets_and_sequences_order_board_parent_child(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 5: nested scrollers sum their SCREEN offsets (the inner
        // scroller itself moves only with the OUTER offset; its children
        // with outer + inner), and owner-hitbox sequences allocate in
        // tree order against the shared counter: board < parent < child.
        let inner_children: Vec<NodePlan> = (0..3)
            .map(|i| {
                NodePlan::Node(box_plan(
                    &format!("root/inner/c{i}"),
                    100.0,
                    100.0,
                    Layout::Column,
                    None,
                    vec![],
                ))
            })
            .collect();
        let mut inner_plan = box_plan(
            "root/inner",
            100.0,
            100.0,
            Layout::Column,
            None,
            inner_children,
        );
        inner_plan.layout.as_mut().unwrap().scroll = Scroll::Vertical;
        let mut outer_plan = box_plan(
            "root",
            100.0,
            100.0,
            Layout::Column,
            None,
            vec![
                NodePlan::Node(inner_plan),
                NodePlan::Node(box_plan(
                    "root/s1",
                    100.0,
                    100.0,
                    Layout::Column,
                    None,
                    vec![],
                )),
                NodePlan::Node(box_plan(
                    "root/s2",
                    100.0,
                    100.0,
                    Layout::Column,
                    None,
                    vec![],
                )),
            ],
        );
        outer_plan.layout.as_mut().unwrap().scroll = Scroll::Vertical;
        let Some(tree) = plan_to_proto_in(&NodePlan::Node(outer_plan), &ParentCtx::Viewport, 1.0)
        else {
            panic!("outer scroller must convert")
        };
        let outer_scroll = find_scroll_by_path(&tree, "root").expect("outer scroll plan");
        let inner_scroll = find_scroll_by_path(&tree, "root/inner").expect("inner scroll plan");
        let counter = Rc::new(Cell::new(0));
        let board_state = Rc::new(RefCell::new(OwnerHitState::default()));
        let probe = Rc::new(Probe::default());
        let canvas = make_canvas_tree(1.0, probe.clone(), tree).with_owner_counter(counter.clone());
        let (win, _view) = open_board_host(cx, canvas, board_state.clone(), counter.clone()).await;
        cx.update_window(win, |_view, window, cx| {
            window.render_frame(cx);
            let board_seq = board_state.borrow().sequence();
            let outer_seq = outer_scroll.owner.borrow().sequence();
            let inner_seq = inner_scroll.owner.borrow().sequence();
            assert!(
                board_seq < outer_seq && outer_seq < inner_seq,
                "sequences must order board < parent < child: {board_seq} {outer_seq} {inner_seq}"
            );
            // Nested offsets sum in screen px.
            outer_scroll.handle.set_offset(point(px(0.0), px(-30.0)));
            inner_scroll.handle.set_offset(point(px(0.0), px(-20.0)));
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let (_, inner) = screen
                .iter()
                .find(|(p, _)| p == "root/inner")
                .expect("inner");
            let (_, c0) = screen
                .iter()
                .find(|(p, _)| p == "root/inner/c0")
                .expect("c0");
            assert_eq!(
                inner.origin.y,
                root.origin.y - px(30.0),
                "the inner scroller moves only with the outer offset"
            );
            assert_eq!(
                c0.origin.y,
                root.origin.y - px(30.0) - px(20.0),
                "inner children receive outer + inner offsets"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn owner_hitbox_visible_region_is_clipped_by_ancestor_masks(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 5: the router hitbox of a scroller captures the ancestor
        // content mask at insertion — a scroller placed outside its
        // ancestor's clip has an empty visible region and cannot capture
        // pointer points there (the production router invariant).
        let mut inner_plan = box_plan(
            "root/inner",
            100.0,
            100.0,
            Layout::Column,
            None,
            vec![NodePlan::Node(box_plan(
                "root/inner/c0",
                100.0,
                100.0,
                Layout::Column,
                None,
                vec![],
            ))],
        );
        inner_plan.layout.as_mut().unwrap().scroll = Scroll::Vertical;
        inner_plan.layout.as_mut().unwrap().margin = [150.0, 0.0, 0.0, 0.0];
        let mut outer_plan = box_plan(
            "root",
            100.0,
            100.0,
            Layout::Column,
            None,
            vec![NodePlan::Node(inner_plan)],
        );
        outer_plan.layout.as_mut().unwrap().scroll = Scroll::Vertical;
        let Some(tree) = plan_to_proto_in(&NodePlan::Node(outer_plan), &ParentCtx::Viewport, 1.0)
        else {
            panic!("outer scroller must convert")
        };
        let outer_scroll = find_scroll_by_path(&tree, "root").expect("outer scroll plan");
        let inner_scroll = find_scroll_by_path(&tree, "root/inner").expect("inner scroll plan");
        let probe = Rc::new(Probe::default());
        let (win, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(win, |_view, window, cx| {
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            let (_, inner_rect) = screen
                .iter()
                .find(|(p, _)| p == "root/inner")
                .expect("inner");
            assert!(
                inner_rect.origin.y >= root_rect.origin.y + root_rect.size.height,
                "sanity: the inner scroller sits outside the outer clip"
            );
            // The inner owner hitbox captured the OUTER clip as its mask.
            let inner_hitbox = inner_scroll.owner.borrow().hitbox().expect("inner hitbox");
            assert_eq!(inner_hitbox.bounds, *inner_rect);
            assert_eq!(
                inner_hitbox.content_mask.bounds, *root_rect,
                "inner owner hitbox must capture the ancestor clip"
            );
            // A point inside the inner bounds but outside the clip is not
            // hovered for the inner owner; an interior outer point is.
            let outside = point(
                inner_rect.origin.x + px(50.0),
                inner_rect.origin.y + px(50.0),
            );
            assert!(
                !inner_hitbox.is_hovered_at(outside, window),
                "clipped-away region must not be hovered"
            );
            let outer_hitbox = outer_scroll.owner.borrow().hitbox().expect("outer hitbox");
            let inside = point(root_rect.origin.x + px(50.0), root_rect.origin.y + px(50.0));
            assert!(outer_hitbox.is_hovered_at(inside, window));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn two_scrollers_keep_independent_offsets_and_native_scrollbars(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        // Item 5: two sibling scrollers with native scrollbars keep
        // independent offsets and independent ScrollbarState (stable
        // namespaced ids); the fresh AnyElement scrollbars are driven
        // once per frame across repeated frames without panics.
        let bar = || {
            Some(ScrollbarPaint {
                thumb: Some(gpui_kit::rgb(0x888888)),
                track: Some(gpui_kit::rgb(0x333333)),
                width: Some(8.0),
                radius: Some(4.0),
                visibility: ScrollbarVisibility::Always,
            })
        };
        let mk = |path: &str| {
            let children: Vec<NodePlan> = (0..3)
                .map(|i| {
                    NodePlan::Node(box_plan(
                        &format!("{path}/c{i}"),
                        100.0,
                        100.0,
                        Layout::Column,
                        None,
                        vec![],
                    ))
                })
                .collect();
            let mut p = box_plan(path, 100.0, 100.0, Layout::Column, None, children);
            p.layout.as_mut().unwrap().scroll = Scroll::Vertical;
            p.paint.scrollbar = bar();
            p
        };
        let root_plan = box_plan(
            "root",
            200.0,
            100.0,
            Layout::Row,
            None,
            vec![NodePlan::Node(mk("root/a")), NodePlan::Node(mk("root/b"))],
        );
        let Some(tree) = plan_to_proto_in(&NodePlan::Node(root_plan), &ParentCtx::Viewport, 1.0)
        else {
            panic!("root must convert")
        };
        let a = find_scroll_by_path(&tree, "root/a").expect("a scroll plan");
        let b = find_scroll_by_path(&tree, "root/b").expect("b scroll plan");
        assert_ne!(
            namespaced_element_id(&a.element_id, "scrollbar"),
            namespaced_element_id(&b.element_id, "scrollbar"),
            "scrollbar ids must be independent"
        );
        let probe = Rc::new(Probe::default());
        let (win, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(win, |_view, window, cx| {
            // Two frames: fresh scrollbar AnyElements per frame, state
            // retained per global id.
            window.render_frame(cx);
            window.render_frame(cx);
            a.handle.set_offset(point(px(0.0), px(-40.0)));
            b.handle.set_offset(point(px(0.0), px(-10.0)));
            window.render_frame(cx);
            assert_eq!(a.handle.offset().y, px(-40.0));
            assert_eq!(b.handle.offset().y, px(-10.0));
            assert_eq!(a.metrics.max_offset.borrow().y, px(200.0));
            assert_eq!(b.metrics.max_offset.borrow().y, px(200.0));
            let screen = probe.screen_rects.borrow().clone();
            let (_, ra) = screen.iter().find(|(p, _)| p == "root/a").expect("a");
            let (_, rb) = screen.iter().find(|(p, _)| p == "root/b").expect("b");
            let (_, ca) = screen.iter().find(|(p, _)| p == "root/a/c0").expect("a/c0");
            let (_, cb) = screen.iter().find(|(p, _)| p == "root/b/c0").expect("b/c0");
            assert_eq!(ca.origin.y, ra.origin.y - px(40.0));
            assert_eq!(cb.origin.y, rb.origin.y - px(10.0));
        })
        .unwrap();
    }

    /// Find a scroller's plan inside a built canvas root box.
    fn find_scroll_in_box(b: &ProtoBox, path: &str) -> Option<ProtoScroll> {
        if b.path == path {
            return b.scroll.clone();
        }
        b.children.iter().find_map(|c| find_scroll_by_path(c, path))
    }

    /// Write a minimal temp project whose single frame root is a
    /// scrolling column with tall content (item 5 registry tests).
    fn write_scroll_project(dir: &std::path::Path) {
        fn write(dir: &std::path::Path, name: &str, content: &str) {
            std::fs::write(dir.join(name), content).unwrap();
        }
        std::fs::create_dir_all(dir).unwrap();
        write(
            dir,
            "project.json",
            r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "cc-scroll",
      "name": "CC Scroll",
      "author": "test",
      "created": "2026-01-01",
      "updated": "2026-01-01"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["board.json"],
    "frames": ["frame.json"],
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
      },
      "text": {
        "$type": "dimension",
        "tokens": { "md": { "$value": "15px" } }
      }
    }
  }
}"##,
        );
        write(
            dir,
            "board.json",
            r##"{
  "Board": {
    "meta": { "id": "cc", "title": "CC Scroll" },
    "parent": { "project": "cc-scroll" },
    "layout": "absolute",
    "frames": [
      {
        "id": "p1",
        "frame": "frame.json",
        "position": { "x": 0, "y": 0 }
      }
    ]
  }
}"##,
        );
        write(
            dir,
            "frame.json",
            r##"{
  "Frame": {
    "id": "scroll",
    "title": "Scroll",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 320, "height": 200 },
    "root": {
      "id": "root",
      "type": "container",
      "props": {
        "container": {
          "layout": "column",
          "scroll": "vertical",
          "width": { "mode": "fixed", "value": 320 },
          "height": { "mode": "fixed", "value": 200 }
        }
      },
      "style": { "background": "$color.surface" },
      "children": [
        {
          "id": "c1",
          "type": "container",
          "props": {
            "container": {
              "layout": "column",
              "width": { "mode": "fixed", "value": 320 },
              "height": { "mode": "fixed", "value": 150 }
            }
          }
        },
        {
          "id": "c2",
          "type": "container",
          "props": {
            "container": {
              "layout": "column",
              "width": { "mode": "fixed", "value": 320 },
              "height": { "mode": "fixed", "value": 150 }
            }
          }
        },
        {
          "id": "c3",
          "type": "container",
          "props": {
            "container": {
              "layout": "column",
              "width": { "mode": "fixed", "value": 320 },
              "height": { "mode": "fixed", "value": 150 }
            }
          }
        }
      ]
    }
  }
}"##,
        );
    }

    #[test]
    fn prototype_content_registers_scrollers_with_shared_retained_state() {
        // Item 5 phase 2: building the canvas registers every scroller in
        // the shared registry with the custom metrics override and wires
        // the RETAINED handle/owner into the tree (Rc-shared with the
        // entry), while the whole-board fallback performs NO registry
        // writes (entries stay native-owned).
        let tmp = std::env::temp_dir().join(format!("proto-cc-scroll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_scroll_project(&tmp);
        let project = load_project_dir(&tmp);
        let board = board_of(&project, "board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = gpui_kit::component::ColorTokens::light();
        let mut entries = std::collections::HashMap::new();
        let canvas = {
            let mut registry = ScrollRegistry {
                entries: &mut entries,
                board_path: "board.json",
                owner_counter: Rc::new(Cell::new(0)),
            };
            prototype_content(
                &project,
                board,
                "board.json",
                &rects,
                1.0,
                1000.0,
                1000.0,
                1,
                &colors,
                &mut registry,
            )
            .expect("scrolling root is renderable since item 5")
        };
        let root = canvas_root(&canvas);
        let scroll = find_scroll_in_box(root, "root").expect("scroll plan in tree");
        let entry = entries.get(&scroll.registry_key).expect("registry entry");
        assert!(
            entry.custom_metrics.is_some(),
            "custom override must be published"
        );
        let entry_metrics = entry.custom_metrics.as_ref().unwrap();
        assert!(Rc::ptr_eq(
            &entry_metrics.max_offset,
            &scroll.metrics.max_offset
        ));
        assert!(Rc::ptr_eq(
            &entry_metrics.viewport,
            &scroll.metrics.viewport
        ));
        assert!(Rc::ptr_eq(&entry.owner, &scroll.owner));
        // The retained handle is shared: writing through the entry is
        // visible through the tree's plan (scroll position survives
        // frames and path toggles in production).
        entry.handle.set_offset(point(px(0.0), px(-7.0)));
        assert_eq!(scroll.handle.offset().y, px(-7.0));
        assert_eq!(entry.mode, OverflowMode::ScrollY);
        assert_eq!(entry.board_path, "board.json");

        // Whole-board fallback: NO registry writes.
        let tmp2 = std::env::temp_dir().join(format!("proto-cc-scroll-fb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp2);
        write_unsupported_root_project(&tmp2);
        let project2 = load_project_dir(&tmp2);
        let board2 = board_of(&project2, "board.json");
        let rects2 = super::super::board_canvas::placement_rects(&project2.workspace, board2);
        let mut entries2 = std::collections::HashMap::new();
        {
            let mut registry = ScrollRegistry {
                entries: &mut entries2,
                board_path: "board.json",
                owner_counter: Rc::new(Cell::new(0)),
            };
            assert!(
                prototype_content(
                    &project2,
                    board2,
                    "board.json",
                    &rects2,
                    1.0,
                    1000.0,
                    1000.0,
                    1,
                    &colors,
                    &mut registry,
                )
                .is_none()
            );
        }
        assert!(
            entries2.is_empty(),
            "the whole-board fallback must not write registry entries"
        );
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&tmp2);
    }

    #[gpui_kit::test]
    async fn scrollbar_thumb_drag_moves_the_shared_handle_and_clamps(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::InputEvent as _;
        use gpui_kit::test::TestWindowExt as _;
        // Item 5: the native scrollbar driven by the custom canvas moves
        // the SAME retained handle the router writes (thumb drag),
        // keeps dragging when the pointer leaves the bar, and clamps at
        // the published max. Board-pan non-interference is by
        // construction (the scrollbar listeners stop propagation; the
        // router's single-owner latch) and is covered at the production
        // level by the existing router tests — this host has no board.
        let bar = Some(ScrollbarPaint {
            thumb: Some(gpui_kit::rgb(0x888888)),
            track: Some(gpui_kit::rgb(0x333333)),
            width: Some(8.0),
            radius: Some(4.0),
            visibility: ScrollbarVisibility::Always,
        });
        // Content 130 in a 100px viewport: max 30 and a thumb that fills
        // most of the track, so the press deterministically lands on the
        // thumb (not the track-jump branch).
        let (tree, scroll) =
            scroller_tree("root", 100.0, 100.0, &[100.0, 30.0], Scroll::Vertical, bar);
        let handle = scroll.handle.clone();
        let probe = Rc::new(Probe::default());
        let (win, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
        cx.update_window(win, |_view, window, cx| {
            window.render_frame(cx);
            let screen = probe.screen_rects.borrow().clone();
            let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
            // Vertical track: right edge, width 8 (explicit IR width at
            // scale 1). gpui-base defaults: THUMB_INSET = 4, so the thumb
            // x-range is [right-12, right-4) and the bar hitbox is
            // [right-8, right) — click at right-6 (the intersection),
            // y = top+30 (inside the thumb at offset 0).
            let bar_x = root_rect.origin.x + root_rect.size.width - px(6.0);
            let thumb_point = point(bar_x, root_rect.origin.y + px(30.0));
            let dispatch_move =
                |window: &mut Window, pos: Point<Pixels>, pressed: bool, cx: &mut App| {
                    window.dispatch_event(
                        gpui_kit::MouseMoveEvent {
                            position: pos,
                            pressed_button: pressed.then_some(gpui_kit::MouseButton::Left),
                            modifiers: Default::default(),
                        }
                        .to_platform_input(),
                        cx,
                    );
                };
            // Hover, then press on the thumb.
            dispatch_move(window, thumb_point, false, cx);
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    button: gpui_kit::MouseButton::Left,
                    position: thumb_point,
                    modifiers: Default::default(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            // Drag down inside the bar (travel is ~23px for this
            // geometry, so top+50 lands mid-travel).
            dispatch_move(
                window,
                point(bar_x, root_rect.origin.y + px(50.0)),
                true,
                cx,
            );
            window.render_frame(cx);
            let after_drag = handle.offset().y.as_f32();
            assert!(
                after_drag < 0.0 && after_drag > -30.0,
                "thumb drag must move the shared handle mid-travel: {after_drag}"
            );
            // Drag far OUTSIDE the bar: the drag continues and clamps at
            // the published max (-200).
            dispatch_move(
                window,
                point(bar_x + px(400.0), root_rect.origin.y + px(600.0)),
                true,
                cx,
            );
            window.render_frame(cx);
            assert_eq!(
                handle.offset().y,
                px(-30.0),
                "drag outside the bar must clamp at the published max"
            );
            // Release.
            window.dispatch_event(
                gpui_kit::MouseUpEvent {
                    button: gpui_kit::MouseButton::Left,
                    position: point(bar_x + px(400.0), root_rect.origin.y + px(600.0)),
                    modifiers: Default::default(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(
                handle.offset().y,
                px(-30.0),
                "offset persists after release"
            );
        })
        .unwrap();
    }
}
