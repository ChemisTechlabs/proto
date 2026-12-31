//! The application-rendered (paint-only) board canvas — the ONLY canvas
//! content engine.
//!
//! Canvas-engine migration phase 3 (final): under the plain `gui`
//! feature this module is the default AND only board content
//! construction. The hook in `render_board_canvas` (mod.rs) builds all
//! board content through [`prototype_content`], which is total — it
//! always returns a canvas, including for empty boards — so the legacy
//! native Div emitter (`frame_render`) is deleted and no fallback path,
//! renderer-selection switch or environment variable exists. Window
//! tests remain gated on the `driver` feature (gpui-kit test support).
//!
//! The engine keeps the LOGICAL layout at 100% and applies the zoom
//! scale only when emitting primitives (the deleted native Div emitter
//! multiplied metrics by the zoom scale at plan time):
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
//!   still runs every frame/prepaint, and glyphs are re-rasterized at
//!   the scaled font size at every zoom — with the painted size snapped
//!   to whole device pixels (issue #62) so zoom steps that land on the
//!   same device pixel share one glyph-cache entry (see the production
//!   tests for exactly what is measured). `shape_text`, however, no
//!   longer runs every frame: since issue #61 every prepaint shaping
//!   site goes through a view-owned, size-bounded LRU cache keyed on the
//!   shaping inputs themselves (content/font/size/wrap width/display
//!   scale — see `ShapeKey` for the verified per-call-site shaping-size
//!   answer), so zoom-only and pan-only frames are all cache hits
//!   (measured on the component catalog sweeps: 1018 `shape_text` calls
//!   per frame before, 0 after). Fill sizing follows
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
//!   font size — the painted font size snapped to whole device pixels
//!   (issue #62, `snap_painted_font_size_to_device_px`), so text stays
//!   crisp at every zoom while zoom steps that land on the same device
//!   pixel share one glyph-cache entry. Later siblings paint on top and
//!   win reverse hit-testing, matching GPUI semantics. Overflow
//!   clipping is per box and BORDER-INSET (the padding box, gpui
//!   style.rs:648-660): `with_content_mask` (which intersects with the
//!   ancestor masks, gpui-0.3.0 `window.rs:4972-4989`) clips both paint
//!   and hit-testing — each `insert_hitbox` captures the mask active at
//!   insertion (window.rs:6287-6294) and hit-testing intersects bounds
//!   with it (window.rs:1188-1189) — so overflowing or negatively
//!   positioned children can neither paint over nor hold hit area over
//!   a border. Borders: IR box borders are written into the logical
//!   layout (`Style.border_widths`, per side — a bottom-only rule insets
//!   only the bottom) so children are inset by them, and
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
//! Engine scope (this module is the sole canvas content engine under
//! `gui`): ALL placements of the board, in board order, built
//! into one logical tree (paint/hit order = tree order, later siblings
//! on top). Resolved placements with a loaded frame render the frame
//! content with NO label chip, plus (issue #41) a frame title overlay;
//! rect-only/unresolved placements (or
//! dangling frame references) follow the rect-only treatment:
//! rect + contrast-aware hairline outline +
//! IR surface fill + a screen-space label chip ([`ProtoNode::Chrome`]).
//! Boxes support row/column/grid/stack layout, fixed/fill/hug sizing,
//! padding, margin, gap, align/justify, wrap, explicit grid child placement
//! (`span`), gradients, drop shadows,
//! opacity, per-box border-inset overflow clipping and — since item 5 —
//! INNER SCROLLING with native gpui-base scrollbars routed through the
//! Wave A2 scroll router; text leaves support multiline
//! content and font weight/family. Since issue #36, `image` leaves paint
//! too: the planner (`frame_plan::plan_image`) resolves `src` against the
//! project's assets root and decodes PNG/JPEG (cached per file state in
//! `image_asset`), and this engine lays the leaf out like gpui's `img()`
//! element (auto axes resolve to the intrinsic source size) and paints it
//! through `Window::paint_image` with the object-fit/crop/position
//! geometry resolved against the laid-out bounds (pure math in
//! `image_asset`). Unresolvable/missing/unsupported-format/undecodable
//! sources keep the identified placeholder + diagnostic; SVG and the
//! asset-registry lookup remain future work. `overlay`
//! paints as a placement-level layer — hoisted out of the plan tree by
//! `frame_plan::hoist_overlays` and appended here as the placement
//! box's last children inside absolute full-placement wrapper groups
//! (see `build_placement`), so it escapes the flow and paints last.
//! Component instances expand in the shared planner (Wave 11) BEFORE
//! conversion, and `button` plans as a box render plus its label text
//! child or free children while `text_input`/`select` plan as a chrome
//! box render plus a synthetic content text child (the bound initial
//! value or the placeholder) — all of them convert through the existing
//! box/text arms below, so no new [`ProtoNode`] shapes or walker arms
//! exist for them. `checkbox`/`radio`/`switch`/`slider` (the
//! composite-controls step) plan as a row box plus synthetic indicator
//! shape children (box + glyph, circle + dot, track + offset knob via
//! the existing stack wrapper, fill + thumb + remainder tiling via the
//! `SizeSpec::FillProportion` grow factor) — likewise converted through
//! the existing arms. `NodePlan::Placeholder` converts to
//! identified content (never a silent skip), and a hidden root renders
//! an empty placement. Conversion is TOTAL: the only `None` conversion
//! result is `NodePlan::Hidden`, which the planner filters out of child
//! lists and `build_placement` handles separately, so no real input
//! reaches the unsupported-root fallback arm in `build_placement` —
//! that arm and its `DiagnosticKind::PrototypeUnsupported` diagnostic
//! are kept only as an explicit DEFENSIVE totality guard, so a future
//! conversion change fails loudly instead of panicking. A text leaf
//! carrying box paint converts through the painted-text path (outer
//! box + inner label column). Text leaves
//! shape through `shape_text` (gpui text_system.rs:828-835), so
//! content with explicit `\n` newlines renders as multiple lines and
//! `font_weight`/`font_family` are honored: font matching happens
//! INSIDE the text system (`resolve_font`, text_system.rs:354/679) —
//! the run carries the family/weight and the shaped runs carry the
//! resolved `font_id` that `paint_glyph` consumes, the same path
//! production's `TextStyle::to_run` takes (gpui style.rs:559-573).
//! Text measurement wraps at a known or definite available width, and
//! prepaint reshapes at the final logical width; explicit `\n` and soft
//! wraps both contribute visual lines. The prepaint reshape does not
//! reuse the final measurement's stored lines like production: at
//! fractional widths, measurement ceiling/device snapping can reserve
//! one extra blank line, a documented residual rather than overlapping
//! glyphs. `\r` flows into the text system exactly like production
//! (`shape_text` splits only on `\n`, text_system.rs:920), and text that
//! fails to shape is measured as empty and paints nothing (elements/
//! text.rs:755-763). Repeat expansion happens in the shared production
//! planner (`plan_frame`) BEFORE conversion, so expanded boxes/text
//! render when supported. Emoji glyphs branch to `paint_emoji`, while
//! monochrome glyphs use `paint_glyph`, matching production's
//! text_system/line.rs:729-748 path. Text without a resolved
//! size/line-height uses the Label-default rem ratios (1.0 and 1.25)
//! resolved against `Window::rem_size()`, matching production's
//! gpui-component `Label` default; text sizing props are applied and
//! alignment follows the parent. The placement box paints the IR surface
//! fill as its background (production `.bg(fill)`).
//! Accessibility: when GPUI accessibility is active, the canvas exposes a
//! neutral GenericContainer with a flat synthetic subtree of Role::Label
//! leaves for visible, nonempty frame text, placeholders, rect chips and
//! (issue #41) frame title overlays.
//! Keys are the namespaced production Label element ids, values are the
//! text content, and bounds are the screen rects intersected with the
//! active content masks and converted to physical px with the display
//! scale. Empty or fully clipped labels are omitted; scrolling a label
//! back into view restores the same synthetic id. This visible-bounds
//! contract is intentionally stricter than the deleted native emitter's
//! real elements, whose GPUI core bounds are not overflow-mask clipped.
//! The hook in `render_board_canvas` (mod.rs) builds the board content
//! as one [`CustomCanvas`] holding EVERY placement in board order
//! (resolved content with its issue-#41 frame title overlay, rect-only
//! rects with label chips, identified
//! placeholders and identified root fallbacks); an empty board yields a
//! canvas whose content root has zero placement children. The canvas
//! element id is board-level (generation + board path), independent of
//! the placement set or order; inner ids stay placement-namespaced. The
//! placement OUTLINE is drawn as a 1px screen-space hairline (1 GPUI
//! logical px) at any zoom; IR box borders scale with the zoom.
//!
//! Item-4 divergences from production (documented and pinned by tests):
//! - Placeholder metrics (gap 4, padding 8, border width 1, label font)
//!   are LOGICAL and scale with the zoom; production emits constant
//!   SCREEN px (the legacy Div emitter received no scale and the
//!   plan carries no metrics for placeholders). Constant-screen in-flow
//!   metrics would make the logical layout zoom-dependent, breaking
//!   this prototype's zoom-invariant-layout claim.
//! - The placeholder border paints TRANSPARENT: production never sets
//!   `border_color` on the placeholder div and GPUI's
//!   `Style::is_border_visible` requires one (gpui-0.3.0 style.rs:
//!   763-768), so production's dashed border is never painted. The
//!   layout inset (`border_widths`) still matches production.
//! - The rect-only label chip reads padding 0.25rem, font 1rem and line
//!   height 1.25rem from `Window::rem_size()` at prepaint, anchored at
//!   the placement's SCREEN origin + 1 screen px (production's `border_1`
//!   inset). Its width stretches to the parent's screen content width and
//!   its label wraps at the inner width, matching production's block chip;
//!   zoom therefore changes chip width and wrapping while the logical
//!   placeholder stays scale-free. Height hugs the wrapped text. The
//!   chip is NOT clipped by the placement rect (`clip_children = false`),
//!   matching the rect-only placement treatment.
//!
//! Issue #41 — frame title overlay: every RESOLVED placement also gets a
//! paint-only screen-space title chrome node ([`ChromeKind::FrameTitle`])
//! appended as the placement's NEXT sibling under the content root
//! ([`prototype_content`]), so it paints in tree order right after its
//! placement and — living outside the placement box — is NOT clipped by
//! the placement's content clip. The title sits above the frame's top
//! edge inside the virtual-bounds margin wave B' guarantees (one
//! viewport per side), left-aligned with the frame's left edge, bottom
//! edge a constant screen gap ([`TITLE_GAP_SCREEN`]) above the frame's
//! top edge. The text is the frame document's display title
//! ([`super::board_canvas::frame_title`]: the meta title, falling back
//! to the frame id), derived fresh from the workspace at every build —
//! a rename arriving via the live-query repaint path (live_update
//! replaces the workspace frame, invalidates the geometry/plan caches
//! and repaints the board) therefore updates the overlay on the next
//! render. Metrics are rem ratios resolved at prepaint (constant screen
//! size at every zoom, like the label chip) and the color is the
//! semantic `muted_foreground` token, so the title is small, muted and
//! follows the active app appearance. NON-INTERCEPTING: the title
//! inserts NO hitbox and registers NO scroll owner, so pointer and
//! scroll gestures in the title area dispatch exactly as if the title
//! were not painted (the board's own hitboxes decide). Unresolved
//! placements get no title (no frame document exists; their label chip
//! already identifies them).
//!
//! Issue #42/#46 — frame player controls: EVERY resolved placement also
//! gets three paint-only screen-space player-button chrome nodes
//! ([`ChromeKind::PlayerButton`]) — play/stop, reset, fullscreen —
//! appended as next siblings after its title overlay
//! ([`prototype_content`], when `PlayerChromeInput` is present). Since
//! issue #46 the chrome is ALWAYS VISIBLE (issue #42 hover-revealed it
//! inside the frame's top-right corner): each button derives its rect at
//! prepaint from the placement's logical anchor mapped through the
//! standard logical→screen mapping plus the pure strip layout
//! ([`super::player::player_button_rects`]) — square constant-screen-size
//! buttons in a row on the frame-title line ABOVE the frame's top edge,
//! the strip's bottom edge aligned with the title's bottom edge and its
//! right edge flush with the frame's right edge. On a frame narrower
//! than the strip, the strip overhangs the frame's left edge and
//! overlaps the title text; the tree order (placement, title, then the
//! button siblings) paints the buttons above the title. Unlike the
//! title, buttons ARE intercepting: prepaint inserts one hitbox per
//! button (nothing else) and publishes the button's screen rect into
//! the plan's `hits` sink, which the view's capture-phase click router
//! ([`super::PlayerChromeCapture`]) hit-tests at event time. The play
//! glyph follows the placement's current play view state
//! ([`super::player::FrameViewStore`]) at build time. Unresolved
//! placements get no player chrome.
//!
//! Item 5 — inner scrolling, scrollbars and Wave A2 routing:
//! - A box whose IR `scroll` prop is not `none` converts with the same
//!   overflow style the deleted native emitter's `emit_box` applied,
//!   plus a [`ProtoScroll`] runtime plan. `prototype_content` registers
//!   every scroller in the view-owned scroll registry under
//!   `scroll_registry_key` (through [`patch_scroll_handles`] — the
//!   registry's ONLY writer since the native emitter was deleted),
//!   reusing the retained `ScrollHandle` and owner hitbox state across
//!   frames, and publishes a [`CustomScrollMetrics`] override into the
//!   entry every frame it builds the canvas (the function is total, so
//!   that is every frame). No override-clearing semantics are needed
//!   anymore: with a single engine there is no second writer and no
//!   fallback frame that skips registry writes. The router reads
//!   `FrameScrollEntry::effective_max_offset()` (the published custom
//!   override) for inner owners, so wheel deltas (SCREEN px) clamp
//!   exactly like a native scroller.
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
//!   board's `OwnerHitbox`) and allocates its paint-order sequence from
//!   the SHARED view counter before its children — board < parent <
//!   child; ancestor/border-inset masks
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
//!
//! Issue #59 (node-level viewport culling, phase 2 — phase 1 culled whole
//! placements at build time in `prototype_content_impl`): within a VISIBLE
//! placement, subtrees whose painted output is fully outside the visible
//! region are pruned. The cull window is the content mask at the canvas
//! ROOT (the element bounds intersected with the board scroll viewport and
//! the window viewport — captured in `CustomCanvas::prepaint`): everything
//! paints under masks nested inside that window, so a subtree whose cull
//! extent misses it is fully clipped today and culling only removes
//! invisible work. The decision lives in [`node_culls`] and is acted on in
//! [`prepaint_tree`] BEFORE recursing (the subtree walk is pruned) and in
//! [`paint_tree`] via the [`PaintNode::culled`] flag (the subtree's paint
//! commands are skipped; the decision is made once at prepaint and
//! replayed, since the mask structure is identical across both phases).
//! Margins are exact or conservative, never guessed: drop-shadow bleed is
//! computed per node with GPUI's own `paint_drop_shadows` primitive-bounds
//! formula ([`shadow_bleed_screen`]); text extents union the screen rect
//! with the shaped glyph band ([`text_glyph_band`]) plus a documented 1em
//! overhang allowance and a 2-screen-px safety margin
//! ([`CULL_SAFETY_MARGIN_SCREEN`]); image paint is crop-clipped inside the
//! screen rect. Cullable categories: CLIPPING boxes with scroller-free
//! subtrees, text leaves, image leaves. EXCLUDED (never cull roots):
//! groups and non-clipping boxes (overflow-visible children — no local
//! extent bounds their subtree; their children are still tested
//! individually), scrollers and scroller-containing subtrees (culling them
//! would skip retained-state duties — router hitbox registration, metrics
//! publish, handle re-clamp, native scrollbar phase symmetry — and leave
//! stale routable hitboxes; the bottom-up `subtree_has_scroller` flag
//! marks them), and chrome nodes (screen-space rects derived at prepaint;
//! phase 1 deliberately keeps chrome painting for culled placements).
//! A culled node keeps its OWN hitbox and probe records (both fully
//! clipped by the mask today, hence inert; keeping them preserves the
//! probe's observation contract and hitbox/rect index alignment) — only
//! its subtree recursion and paint are pruned. No stale hitbox can
//! result: GPUI hitboxes are per-frame, and retained router hitboxes
//! belong to never-culled scrollers. `build_logical_tree` deliberately
//! stays TOTAL: taffy flow layout makes in-flow siblings interdependent,
//! hug sizing propagates upward, `prepaint_scroller` reads direct
//! children's layout bounds, and the cull decision itself needs
//! post-layout screen rects (see its doc comment). Inner per-box clips
//! are deliberately NOT folded into the cull window (conservative: culls
//! less; inner-clip culling would change what the probe records for
//! clipped nodes, which existing driver tests pin). Measured on
//! `examples/component_catalog_proto` (driver sweep test
//! `node_culling_zoom_and_pan_sweeps_measurement`): steady-frame painted
//! glyphs 383 vs 14320 without culling, paint emissions 147 vs 2917,
//! fully-prepainted nodes 101 vs 2309; bleed measurement in
//! `node_culling_bleed_measurement_on_catalog` (catalog declares no
//! shadows; maximal glyph-origin spread past a screen rect 1.65px against
//! the 1em allowance; every painted glyph origin inside its cull extent).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::{Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode};
use gpui_kit::component::ColorTokens;
use gpui_kit::{
    AlignContent, AlignItems, AnyElement, App, AvailableSpace, Background, Bounds, BoxShadow,
    Corners, DefiniteLength, Display, Edges, Element, ElementId, FlexDirection, Font, FontWeight,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    Length, Overflow, Pixels, Point, Position, Rgba, ScrollHandle, SharedString, Size, Style,
    TextRun, Window, point, px, size, transparent_black,
};

use super::board_canvas::{PlacementRect, PlacementViewport};
use super::eval::EvalContext;
use super::frame_plan::ScrollRegistry;
use super::frame_plan::{
    BoxRender, FrameScrollEntry, NodePlan, NodeRender, OverflowMode, PaintPlan, ParentCtx,
    SizeSpec, StackPlacement, TextRender, TrackSpec, board_scroll_element_id, grid_row_chunks,
    hoist_overlays, is_single_adaptive_track, namespaced_element_id, overflow_mode,
    placement_id_prefix, plan_frame, scroll_registry_key, scrollbar_mode,
};
use super::player::{PlayerButton, PlayerButtonHit, TITLE_GAP_SCREEN};
use super::presentation::FALLBACK_TEXT_COLOR;
use super::viewport::snap_painted_font_size_to_device_px;
use super::{CustomScrollMetrics, LoadedProject, OwnerHitState};
use crate::primitives::{Align, GridCell, Justify, Layout, Scroll, TextWrap};
use crate::{Board, Placement, Workspace};

// Test-only observation counters for the full-path hook test:
//
// - `PROTOTYPE_CONTENT_CALLS`: times `prototype_content` was invoked
//   through the `render_board_canvas` hook (mod.rs) on this thread.
// - `PROTOTYPE_CANVAS_BUILT`: times it built a [`CustomCanvas`].
// - `FRAME_PLAN_CALLS`: times the resolved-placement path actually ran
//   `plan_frame`, used to prove plan-cache hits and invalidation.
// - `FRAME_CONVERT_CALLS`: times `convert_frame_plan` actually ran, used
//   to prove conversion-cache hits and fingerprint invalidation (issue #74).
//
// Thread-local keeps parallel tests isolated: each `#[gpui_kit::test]`
// renders on its own thread, so increments from other tests cannot
// leak into an assertion. Only compiled in cfg(test) builds.
#[cfg(test)]
thread_local! {
    static PROTOTYPE_CONTENT_CALLS: Cell<usize> = const { Cell::new(0) };
    static PROTOTYPE_CANVAS_BUILT: Cell<usize> = const { Cell::new(0) };
    static FRAME_PLAN_CALLS: Cell<usize> = const { Cell::new(0) };
    static FRAME_CONVERT_CALLS: Cell<usize> = const { Cell::new(0) };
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

/// One prototype node: a box (container), a text leaf, an image leaf
/// (issue #36), a pure layout-scaffolding group, or a paint-only
/// screen-space chrome node.
#[derive(Debug, Clone)]
pub enum ProtoNode {
    Box(ProtoBox),
    Text(ProtoText),
    Image(ProtoImage),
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

/// Border inset used by overflow masks, per side `[top, right, bottom,
/// left]`. GPUI applies the inset only for a non-transparent border
/// color; a transparent border still participates in layout but does not
/// reduce the overflow clip (style.rs:648-660). The color is uniform
/// across sides (one border color per composite), so the transparency
/// filter applies to every side equally; only the widths differ.
fn border_clip_inset(border: Option<&ProtoBorder>, scale: f32) -> [f32; 4] {
    border
        .filter(|border| !border.color.is_transparent())
        .map(|border| {
            border
                .logical_widths
                .map(|w| painted_border_width(border.space, w, scale))
        })
        .unwrap_or([0.0; 4])
}

/// Inset a screen rect by per-side amounts `[top, right, bottom, left]`
/// in GPUI logical px, saturating at zero size. This is the border-inset
/// overflow mask: children are clipped to the padding box so they cannot
/// paint over (or hold hit area over) the border, matching gpui
/// style.rs:648-660.
fn inset_bounds(bounds: Bounds<Pixels>, amounts: [f32; 4]) -> Bounds<Pixels> {
    let [top, right, bottom, left] = amounts;
    Bounds {
        origin: point(
            px(bounds.origin.x.as_f32() + left),
            px(bounds.origin.y.as_f32() + top),
        ),
        size: size(
            px((bounds.size.width.as_f32() - left - right).max(0.0)),
            px((bounds.size.height.as_f32() - top - bottom).max(0.0)),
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

// ------------------------------------------------------------------
// Issue #59 node-level viewport culling — pure cull math
// ------------------------------------------------------------------
//
// Node-level culling skips prepaint/paint work for subtrees whose
// visible output is EMPTY. The cull window is the content mask at the
// canvas ROOT (the element bounds intersected with the board scroll
// viewport and the window viewport — see `CustomCanvas::prepaint`):
// everything paints under masks nested inside that window today, so a
// node whose paint extent does not intersect the window produces zero
// visible pixels and zero hit area even without culling. Culling only
// removes that invisible work; the margins below exist solely to make
// the extent an OVER-estimate of the true painted/hit area (an
// under-estimate would pop visible content).
//
// Deliberately NOT part of the cull window: per-box inner clips. A node
// inside the board viewport but fully clipped by an inner scroller keeps
// prepainting/painting exactly as today (conservative — culls less).
// Inner-clip culling is a possible future increment; it would change
// what the probe records for clipped nodes (existing driver tests pin
// those records).

/// Screen-px safety margin dilating every cull extent (issue #59).
/// Absorbs device-pixel snapping and `cover_bounds` outward rounding
/// (≤ 1 device px per side, gpui window.rs:4046-4068) plus fractional
/// zoom residuals. Conservative direction: a larger margin culls less.
pub(crate) const CULL_SAFETY_MARGIN_SCREEN: f32 = 2.0;

/// Glyph ink overhang allowance as a multiple of the scaled font size
/// (issue #59). GPUI's shaped lines expose advances and line
/// ascent/descent but not per-glyph ink bounds, so the exact ink
/// overhang past the advance width / line box is not computable from
/// the shaped output; 1em covers the typical maximum (ascent+descent in
/// excess of the line height is ≲ 0.5em; italic/overhang ink is
/// ≲ 0.5em) with ~2x headroom. Measured against the catalog sweep (see
/// the issue-#59 measurement test): painted glyph origins stay well
/// inside the band this allowance dilates.
pub(crate) const TEXT_OVERHANG_EM: f32 = 1.0;

/// Per-side screen-px bleed of a box's drop shadows beyond its screen
/// rect, `[top, right, bottom, left]` (issue #59). Replicates GPUI's
/// `paint_drop_shadows` primitive bounds exactly (gpui-0.3.0
/// window.rs:5360-5391): `shape = (bounds + offset).dilate(spread)`
/// cover-rounded OUTWARD to whole device px (≤ 1 device px per side,
/// hence the `cover_px` term), then `primitive = shape.dilate(3 * blur
/// * display_scale)` ("leave room for the tail of the blur"). Converted
/// back to screen px the display scale cancels in the blur term; only
/// the cover rounding keeps it. Inset shadows never paint through
/// `paint_drop_shadows` (they are skipped there) and bleed nothing.
/// `scale` is the canvas zoom — the same multiplication `paint_tree`
/// applies to the shadow metrics before calling `paint_drop_shadows`.
/// Takes the max over all shadows per side.
fn shadow_bleed_screen(shadows: &[BoxShadow], scale: f32, display_scale: f32) -> [f32; 4] {
    let cover_px = if display_scale > 0.0 {
        1.0 / display_scale
    } else {
        1.0
    };
    let mut bleed = [0.0f32; 4];
    for shadow in shadows {
        if shadow.inset {
            continue;
        }
        let ox = shadow.offset.x.as_f32() * scale;
        let oy = shadow.offset.y.as_f32() * scale;
        let blur = shadow.blur_radius.as_f32() * scale;
        let spread = shadow.spread_radius.as_f32() * scale;
        // Symmetric blur-tail dilation plus spread and cover rounding;
        // the offset shifts the shape, so only the side it points at
        // gains the offset magnitude (the other side keeps the tail).
        let tail = spread + 3.0 * blur + cover_px;
        bleed[0] = bleed[0].max((-oy).max(0.0) + tail);
        bleed[1] = bleed[1].max(ox.max(0.0) + tail);
        bleed[2] = bleed[2].max(oy.max(0.0) + tail);
        bleed[3] = bleed[3].max((-ox).max(0.0) + tail);
    }
    bleed
}

/// Outset a screen rect by per-side amounts `[top, right, bottom,
/// left]` in GPUI logical px — the outset variant of [`inset_bounds`]
/// (which saturates at zero size; an outset only grows).
fn outset_bounds(bounds: Bounds<Pixels>, amounts: [f32; 4]) -> Bounds<Pixels> {
    let [top, right, bottom, left] = amounts;
    Bounds {
        origin: point(
            px(bounds.origin.x.as_f32() - left),
            px(bounds.origin.y.as_f32() - top),
        ),
        size: size(
            px(bounds.size.width.as_f32() + left + right),
            px(bounds.size.height.as_f32() + top + bottom),
        ),
    }
}

/// The cull extent of a box node (issue #59): its screen rect outset by
/// the drop-shadow bleed, then dilated by the safety margin. Valid as a
/// SUBTREE extent only for CLIPPING boxes: their children paint inside
/// the border-inset box (⊆ the screen rect), and the box's own
/// background/border paint inside the rect while its shadows paint
/// within the bleed — so nothing in the subtree paints outside this
/// extent.
fn box_cull_extent(
    screen: Bounds<Pixels>,
    shadows: &[BoxShadow],
    scale: f32,
    display_scale: f32,
) -> Bounds<Pixels> {
    outset_bounds(screen, shadow_bleed_screen(shadows, scale, display_scale))
        .dilate(px(CULL_SAFETY_MARGIN_SCREEN))
}

/// The shaped glyph band of a text leaf (issue #59): `(width, height)`
/// in SCREEN px — the max shaped line width and the visual line count
/// (explicit newlines + soft wraps) times the line height, both
/// scale-multiplied. Glyph origins paint at
/// `origin + glyph.position * scale` with `glyph.position.x` bounded by
/// the line width, so the band bounds the glyph origins horizontally;
/// vertically the baselines stay within `visual_lines * line_height`
/// plus the ascent/descent residual the overhang allowance covers.
fn text_glyph_band(lines: &[gpui_kit::WrappedLine], line_height: Pixels, scale: f32) -> (f32, f32) {
    let mut max_w = 0.0f32;
    let mut visual_lines = 0usize;
    for line in lines {
        max_w = max_w.max(line.width().as_f32());
        visual_lines += line.wrap_boundaries.len() + 1;
    }
    (
        max_w * scale,
        visual_lines as f32 * line_height.as_f32() * scale,
    )
}

/// The cull extent of a text leaf (issue #59): the union of the node
/// screen rect (the hitbox area — culling must not remove hit area that
/// exists today) and the shaped glyph band (`glyph_width` ×
/// `glyph_height`, already scale-multiplied by the caller from the
/// shaped lines: max line width × visual line count × line height),
/// dilated by the glyph overhang allowance plus the safety margin. The
/// glyph band matters because `nowrap` text and over-long words paint
/// past a narrower laid-out box; the screen rect matters because the
/// hitbox covers it even where no glyph paints.
fn text_cull_extent(
    screen: Bounds<Pixels>,
    glyph_width: f32,
    glyph_height: f32,
    font_size: Pixels,
    scale: f32,
) -> Bounds<Pixels> {
    // The glyph band starts at the node origin (glyphs paint at
    // origin + glyph.position * scale), so the union keeps the screen
    // origin and extends the right/bottom edges to cover the band.
    let right = screen
        .right()
        .as_f32()
        .max(screen.origin.x.as_f32() + glyph_width);
    let bottom = screen
        .bottom()
        .as_f32()
        .max(screen.origin.y.as_f32() + glyph_height);
    let union = Bounds {
        origin: screen.origin,
        size: size(
            px(right - screen.origin.x.as_f32()),
            px(bottom - screen.origin.y.as_f32()),
        ),
    };
    union.dilate(px(
        font_size.as_f32() * scale * TEXT_OVERHANG_EM + CULL_SAFETY_MARGIN_SCREEN
    ))
}

/// The cull extent of an image leaf (issue #59): the screen rect plus
/// the safety margin. The image paints clipped to the box intersected
/// with the object-fit destination rect (⊆ the screen rect), and its
/// hitbox is the screen rect.
fn image_cull_extent(screen: Bounds<Pixels>) -> Bounds<Pixels> {
    screen.dilate(px(CULL_SAFETY_MARGIN_SCREEN))
}

/// The node-level cull decision (issue #59): `true` when the node's
/// subtree can be skipped at prepaint and paint because its cull extent
/// does not intersect the visible `cull_window`.
///
/// Cullable categories (everything else is EXCLUDED, never a cull root):
/// - CLIPPING boxes (`clip_children`) whose subtree contains NO
///   scroller: the subtree paints inside the border-inset box; the
///   extent is exact (own shadow bleed included). Scroller-containing
///   subtrees are excluded because culling them would skip the
///   scrollers' retained-state duties (router hitbox registration,
///   metrics publish, handle re-clamp, native scrollbar phases) and
///   leave stale routable hitboxes — the #42/item-5 contracts.
/// - Text leaves: extent = screen rect ∪ shaped glyph band + overhang.
/// - Image leaves: extent = screen rect (paint is crop-clipped inside).
///
/// Groups and non-clipping boxes are never cull roots: their children
/// may overflow visibly (overflow-visible chains), so no local extent
/// bounds their subtree; their children are still tested individually.
/// Chrome nodes never reach this function (they early-return in
/// `prepaint_tree` before the decision) and scrollers never cull.
///
/// Edge-touching extents do NOT intersect (strict inequality, gpui
/// geometry.rs:966) — the margin dilation keeps edge-touching nodes
/// alive, so the effective cull boundary sits `CULL_SAFETY_MARGIN_SCREEN`
/// outside the window.
fn node_culls(
    paint: &NodePaint,
    subtree_has_scroller: bool,
    screen: Bounds<Pixels>,
    shaped: Option<&(Rc<Vec<gpui_kit::WrappedLine>>, Point<Pixels>)>,
    scale: f32,
    display_scale: f32,
    cull_window: Bounds<Pixels>,
) -> bool {
    let extent = match paint {
        NodePaint::Box {
            clip_children: true,
            shadows,
            ..
        } if !subtree_has_scroller => box_cull_extent(screen, shadows, scale, display_scale),
        NodePaint::Text(spec) => {
            // Defensive: text is always shaped before the decision, so
            // `shaped` is Some here; without lines there is no glyph
            // band to bound and the node stays unculled.
            let Some((lines, _)) = shaped else {
                return false;
            };
            let (band_w, band_h) = text_glyph_band(lines, spec.line_height, scale);
            text_cull_extent(screen, band_w, band_h, spec.font_size, scale)
        }
        NodePaint::Image(_) => image_cull_extent(screen),
        NodePaint::Box { .. } | NodePaint::Group | NodePaint::Chrome(_) => return false,
    };
    !extent.intersects(&cull_window)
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
    /// Image emission through `Window::paint_image` (issue #36).
    Image,
    /// Screen-space chrome outline overlay, painted after the subtree.
    ChromeOverlay,
    /// Screen-space chrome chip background quad (label chip).
    ChromeChip,
    /// Screen-space chrome chip text glyphs (constant size, no scale).
    ChromeText,
    /// Screen-space chrome frame-title glyphs (issue #41; constant size,
    /// no scale, no background quad).
    ChromeTitle,
}

/// Base logical style for every prototype node. GPUI `Style::default()`
/// leaves `flex_shrink` at 1.0 (gpui style.rs:802), but IR sizing modes
/// are exact (fixed/fill/hug) and production disabled shrinking on every
/// emitted node before the legacy Div emitter was removed; without this, fixed-size
/// children collapse instead of overflowing (and clipping).
fn base_style() -> Style {
    let mut style = Style::default();
    style.flex_shrink = 0.0;
    style
}

/// A box border: color, per-side logical widths `[top, right, bottom,
/// left]`, line style and paint space.
/// The line style uses the production mapping
/// (`frame_plan::border_paint`): solid stays solid, dashed stays
/// dashed, dotted renders as dashed (GPUI has no dotted border style).
/// The color and style are uniform across sides — GPUI paints one
/// border color and style per quad (`gpui::quad`); only the widths are
/// per-side (`Edges`).
#[derive(Debug, Clone)]
pub struct ProtoBorder {
    pub color: Hsla,
    pub logical_widths: [f32; 4],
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
    /// gradient (the same shapes the legacy Div emitter painted;
    /// unsupported gradient shapes never reach the prototype
    /// because the shared planner (frame_plan.rs) substitutes the flat fallback).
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
    /// rect-only/unresolved placements, whose rect-only box has NO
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
/// [`patch_scroll_handles`] against the view-owned scroll registry. All
/// three mutable fields are REPLACED there every frame — handle and owner
/// with the registry entry's retained state, metrics with FRESH `Rc`s
/// (issue #74 review: the derived `Clone` would otherwise share the
/// metrics `Rc`s between a cached subtree original and its per-frame
/// clone, letting prepaint publishes write through into the cached
/// copy) — so a cloned subtree never shares live mutable state with the
/// copy it was cloned from. The entry, the frame's tree and the native
/// scrollbar handle share the frame's fresh metrics `Rc`s, so the
/// prepaint publish is visible to the router and the scrollbar.
#[derive(Debug, Clone)]
pub struct ProtoScroll {
    /// Registry key (`scroll_registry_key` of the node's element id) —
    /// historically shared with the deleted native emitter, so retained
    /// scroll state keys stay stable.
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
    /// Live metrics published at this scroller's prepaint (SCREEN px).
    /// Created fresh at conversion and REPLACED by
    /// [`patch_scroll_handles`] with fresh `Rc`s every frame before being
    /// shared with the registry entry's custom override (issue #74
    /// review) — standalone test canvases keep the fresh conversion-time
    /// values.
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
/// production's scrollbar construction (the legacy Div emitter's, removed): axis from
/// the IR `scroll` prop, show mode from the resolved visibility (default /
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

/// A text leaf, shaped at resolved logical metrics and re-emitted
/// glyph-by-glyph at the scaled origin/font size. Explicit newlines and
/// automatic wraps at the final logical width produce multiple lines.
#[derive(Debug, Clone)]
pub struct ProtoText {
    pub path: String,
    /// Stable production Label element id used as the synthetic a11y key.
    /// This is namespaced per placement, unlike the raw frame-relative
    /// `path`, so repeated placements cannot collide in the a11y tree.
    pub a11y_key: String,
    /// Logical layout style (scale-free; the node hugs its measured size).
    pub style: Style,
    pub content: SharedString,
    /// Explicit logical-pixel font size. When `font_size_rem` is `Some`,
    /// this value is unused and the ratio is resolved against the window
    /// rem during layout instead.
    pub font_size: Pixels,
    /// Optional Label-default font ratio (`rems(1)`), resolved in the
    /// window-aware layout phase rather than during IR conversion.
    pub font_size_rem: Option<f32>,
    /// Explicit logical-pixel line height. When `line_height_rem` is
    /// `Some`, this value is unused and the ratio is resolved against the
    /// window rem during layout instead.
    pub line_height: Pixels,
    /// Optional Label-default line-height ratio (`rems(1.25)`).
    pub line_height_rem: Option<f32>,
    pub color: Hsla,
    /// The run font (family/weight/style). Font matching happens inside
    /// the text system at shape time, exactly like production's
    /// `TextStyle::to_run` (gpui style.rs:559-573); the default is
    /// `Font::default()` (`.SystemUIFont`, weight 400), matching what
    /// production's label builder left when the plan carries no
    /// family/weight (before the legacy Div emitter was removed).
    pub font: Font,
    /// Wrapping mode (`text.wrap`). `nowrap` measures and paints without
    /// a wrap width: the leaf reports its full unwrapped width (an
    /// enclosing horizontal scroller gets a positive scroll range) and
    /// paints one line per explicit newline.
    pub wrap: TextWrap,
}

/// An image leaf (issue #36): the decoded image plus the fit geometry
/// inputs. Layout mirrors gpui's own `img()` element: sizing props apply
/// through `style`, and auto (hug) axes resolve to the intrinsic size of
/// the applied source region at conversion ([`image_to_proto`]). Paint
/// resolves the object-fit destination rect against the laid-out bounds
/// and emits one `Window::paint_image` call clipped to the box
/// intersected with the destination rect (the crop clip).
///
/// KNOWN RESIDUAL (documented, like the emoji one): `paint_image` bakes
/// the crate-private `element_opacity()` scalar, which is always 1.0 on
/// the custom path (`with_element_opacity` is pub(crate) in gpui), so IR
/// `opacity` does not attenuate the image pixels themselves. Box paint on
/// a wrapped image node (background/border/shadow) DOES carry the
/// accumulated opacity, like every other box.
#[derive(Debug, Clone)]
pub struct ProtoImage {
    /// Stable node path (used for test observation and diagnostics).
    pub path: String,
    /// Logical layout style (scale-free).
    pub style: Style,
    /// The decoded image (shared through the decode cache).
    pub image: std::sync::Arc<gpui_kit::RenderImage>,
    /// Intrinsic `(width, height)` of the full image, in image px.
    pub image_size: (f32, f32),
    /// The applied source region `(x, y, width, height)` in image px
    /// (the declared crop clamped to the image bounds).
    pub source: (f32, f32, f32, f32),
    /// Object-fit (`image.fit`).
    pub fit: crate::primitives::ObjectFit,
    /// The declared focal point in image px (`image.position`).
    pub position: Option<(f32, f32)>,
    /// Corner radius in logical px, applied to the image paint.
    pub radius: f32,
}

/// Pure layout scaffolding: a wrapper with a scale-free logical style and
/// children, but NO paint data. Grid row/cell wrappers and stack placement
/// wrappers are Groups: production emitted them as plain Divs
/// (the legacy Div emitter's grid arm and stack wrapper, both removed),
/// which paint nothing themselves, insert no hitbox (gpui div.rs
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
/// placement label chip, and (issue #41) the frame title overlay. It
/// carries NO logical layout metrics — a zero-size absolute `LayoutId`
/// is requested only to satisfy the tree structure (see
/// `build_logical_tree`), and prepaint/paint derive the chrome rect
/// from screen-space inputs plus constant screen-space values and rem
/// metrics, while the logical tree stays scale-free.
#[derive(Debug, Clone)]
pub struct ProtoChrome {
    /// Stable node path (probe observation and diagnostics).
    pub path: String,
    /// Constant screen-px offset from the parent box's screen origin.
    /// The label chip uses (1, 1): the 1px outline inset of the
    /// rect-only placement box. Unused by the frame title overlay and
    /// the player buttons, which anchor at their plans'
    /// `anchor_logical` instead.
    pub offset_screen: (f32, f32),
    pub kind: ChromeKind,
}

/// The kind of screen-space chrome: the rect-only placement label chip,
/// the frame title overlay (issue #41) and the frame player buttons
/// (issue #42).
#[derive(Debug, Clone)]
pub enum ChromeKind {
    LabelChip(LabelChipPlan),
    FrameTitle(FrameTitlePlan),
    PlayerButton(PlayerButtonPlan),
}

/// The frame title overlay (issue #41): the frame document's display
/// title painted above the placement's top edge, left-aligned with the
/// frame's left edge. Screen-space chrome like the label chip: rem
/// ratios resolved against `Window::rem_size()` at prepaint keep the
/// title constant in screen px at every zoom. NON-INTERCEPTING:
/// prepaint inserts NO hitbox for this kind and no scroll owner is
/// registered, so pointer and scroll gestures in the title area
/// dispatch exactly as if the title were not painted.
#[derive(Debug, Clone)]
pub struct FrameTitlePlan {
    /// The display title ([`super::board_canvas::frame_title`]: the
    /// frame meta title, falling back to the frame id).
    pub text: SharedString,
    /// Muted semantic token color (`muted_foreground`), so the title
    /// follows the active app appearance like every other piece of
    /// editor chrome.
    pub color: Hsla,
    /// Font size ratio (small and subordinate: 0.75rem).
    pub font_size_rem: f32,
    /// Line height ratio (1.0rem).
    pub line_height_rem: f32,
    /// The run font; `Font::default()` like the label chip.
    pub font: Font,
    /// Logical (unscaled) coordinates of the placement's top-left
    /// corner, ROOT-RELATIVE: the shifted placement rect's offset
    /// inside the content root (what production passes as
    /// `shifted_rects`). Prepaint adds the logical root's window origin
    /// (`root_origin`) before mapping, so the anchor goes through the
    /// standard logical→screen mapping exactly like the placement box
    /// itself — the title tracks the frame at every zoom, pan and
    /// scroll offset (issue #45).
    pub anchor_logical: (f32, f32),
}

/// One frame player button (issue #42, always visible since issue #46):
/// a square constant-screen-size button on the frame-title line above
/// its frame's top edge, right-aligned flush with the frame's right
/// edge (the pure strip layout lives in
/// [`super::player::player_button_rects`]). Three sibling chrome nodes
/// per resolved frame — play/stop toggle, reset, fullscreen — each
/// painting a rounded quad plus its glyph, centered; every resolved
/// placement builds them (no hover gate). Unlike the frame title, this
/// kind IS intercepting: prepaint inserts one hitbox for the button
/// itself (nothing else — the strip background is not hit-tested) and
/// publishes the button's screen rect into [`PlayerButtonPlan::hits`],
/// which the view's capture-phase click router hit-tests at event time.
#[derive(Debug, Clone)]
pub struct PlayerButtonPlan {
    /// Stable board path of the placement the button belongs to
    /// (published with the hit rect for click routing).
    pub board_path: String,
    /// Placement id within the board (published with the hit rect).
    pub placement_id: String,
    /// Which button this node paints.
    pub button: PlayerButton,
    /// The glyph to paint (already resolved against the play state at
    /// build time: play shows ▶ while inactive, ■ while active).
    pub glyph: SharedString,
    /// Logical (unscaled) coordinates of the placement's top-left
    /// corner, ROOT-RELATIVE like [`FrameTitlePlan::anchor_logical`]
    /// (issue #45) — the anchor the button strip derives from.
    pub anchor_logical: (f32, f32),
    /// Logical (unscaled) size of the placement.
    pub frame_logical_size: (f32, f32),
    /// Opaque button background (semantic chip token, contrast-aware
    /// like the label chip).
    pub button_bg: Hsla,
    /// Glyph color (semantic foreground token).
    pub glyph_color: Hsla,
    /// Glyph font size ratio, resolved against `Window::rem_size()` at
    /// prepaint (constant screen px at every zoom).
    pub font_size_rem: f32,
    /// The run font; `Font::default()` like the other chrome.
    pub font: Font,
    /// Sink the prepaint publishes this frame's button hit rect into
    /// (shared with the view's click router; cleared by the view at
    /// render time, republished every prepaint).
    pub hits: Rc<RefCell<Vec<PlayerButtonHit>>>,
}

/// The player-chrome input of one `prototype_content` build (issue #42).
/// `None` (the [`prototype_content`] parameter) builds no player chrome
/// at all — every pre-issue-#42 test path. When present, chrome nodes
/// are built for EVERY resolved placement (issue #46: the chrome is
/// always visible, no hover gate); `view_states` supplies each
/// placement's play flag (the play/stop glyph, keyed by
/// [`super::player::placement_key`]) and `hits` is the sink the
/// prepaints publish every frame's button hit rects into.
pub struct PlayerChromeInput<'a> {
    /// The project's per-placement play view states.
    pub view_states: &'a super::player::FrameViewStore,
    /// The sink for this frame's published button hit rects.
    pub hits: Rc<RefCell<Vec<PlayerButtonHit>>>,
}

/// The rect-only placement label chip:
/// `div().bg(chrome.label_chip).p_1().child(Label...text_color(...))`.
/// Text, padding and line height are REM RATIOS resolved against
/// `Window::rem_size()` at prepaint, so they stay constant in screen px
/// at every zoom. The chip width comes from the parent's screen content
/// width and the label wraps at that width minus padding.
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

/// Chip anchor inset: 1 SCREEN px, matching the `border_1` inset of the
/// deleted native rect-only placement element (the deleted
/// `placement_rect_element`; surviving chrome:
/// [`super::board_canvas::placement_chrome`], rect-only box:
/// [`unresolved_placement_proto_box`]).
const CHIP_ANCHOR_INSET_SCREEN: (f32, f32) = (1.0, 1.0);
/// Chip padding ratio: production `p_1` = `rems(0.25)` = 4px at the
/// default rem (gpui-macros-0.2.2 styles.rs:985-986).
const CHIP_PADDING_REM: f32 = 0.25;
/// Chip font size ratio: GPUI `TextStyle::default` `font_size:
/// rems(1.)` (gpui-0.3.0 style.rs:497); `Label` sets no size.
const LABEL_FONT_SIZE_REM: f32 = 1.0;
/// Chip line height ratio: gpui-component `Label` default
/// `.line_height(rems(1.25))` (gpui-component-1.0.0 label.rs:244).
const LABEL_LINE_HEIGHT_REM: f32 = 1.25;
/// Frame-title font size ratio (issue #41): 0.75rem = 12px at the
/// default rem — smaller than the label chip's 1rem, visually
/// subordinate.
const TITLE_FONT_SIZE_REM: f32 = 0.75;
/// Frame-title line height ratio (issue #41): 1.0rem.
const TITLE_LINE_HEIGHT_REM: f32 = 1.0;
/// Player-button glyph font size ratio (issue #42): 0.75rem = 12px at
/// the default rem, matching the frame title's subordinate size.
const PLAYER_GLYPH_FONT_SIZE_REM: f32 = 0.75;
/// Player-button corner radius (issue #42): constant screen px.
const PLAYER_BUTTON_RADIUS_SCREEN: f32 = 4.0;

/// App-chrome colors captured for one conversion pass. Placeholder labels
/// are the only converted content that uses the live app foreground;
/// ordinary text keeps its IR-resolved color.
///
/// This struct is the conversion-cache fingerprint (issue #74): a
/// plan-cache hit compares the WHOLE struct against the fingerprint the
/// cached conversion was built with, so any future convert-time color
/// input added here invalidates the cached conversion automatically.
/// `Hsla`'s `PartialEq` (gpui 0.3.0 color.rs) compares every channel with
/// `total_cmp` — bit-exact, the right semantics for a fingerprint.
#[derive(Clone, Copy, PartialEq)]
struct ConvertColors {
    placeholder_text: Hsla,
}

/// Convert one identified placeholder plan into prototype content,
/// mirroring production's placeholder arm of the legacy Div emitter
/// (removed): flex column, centered, gap 4, padding 8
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
/// label uses the same app-theme foreground as production's bare Label;
/// it is app chrome, not an IR content color.
fn placeholder_to_proto(
    element_id: &str,
    label: &str,
    inherited_opacity: f32,
    colors: ConvertColors,
) -> ProtoNode {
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
        a11y_key: namespaced_element_id(element_id, "label"),
        style: base_style(),
        content: SharedString::from(label),
        font_size: px(0.0),
        font_size_rem: Some(LABEL_FONT_SIZE_REM),
        line_height: px(0.0),
        line_height_rem: Some(LABEL_LINE_HEIGHT_REM),
        color: colors.placeholder_text.opacity(inherited_opacity),
        font: Font::default(),
        wrap: TextWrap::Wrap,
    };
    ProtoNode::Box(ProtoBox {
        path: element_id.to_string(),
        style,
        background: None,
        border: Some(ProtoBorder {
            // Quirk: production's placeholder border is invisible (no
            // border_color set → GPUI `is_border_visible` is false).
            color: transparent_black(),
            logical_widths: [1.0; 4],
            style: gpui_kit::BorderStyle::Dashed,
            space: BorderSpace::Logical,
        }),
        radius: 0.0,
        shadows: Vec::new(),
        // Production's placeholder arm emits no overflow style, so its
        // label is not clipped by the placeholder bounds.
        clip_children: false,
        scroll: None,
        children: vec![ProtoNode::Text(text)],
    })
}

/// Convert one production render plan node into prototype content.
///
/// Returns `None` for hidden nodes. Scrolling boxes, scrollbar
/// composites and painted text leaves convert to their corresponding
/// paint-engine nodes. `NodePlan::Placeholder` always converts to
/// identified content ([`placeholder_to_proto`]), never a silent skip.
/// Never panics.
/// `parent` is the production parent context ([`ParentCtx`]): IR `fill`
/// sizing resolves against it exactly like the legacy Div emitter's
/// sizing application (removed with it) — viewport root → full
/// size; flex main axis → grow 1 + zero basis; cross axis → stretch;
/// grid cell → the cell track governs the width and a fill height
/// stretches; stack child → full size on both axes.
/// `inherited_opacity` is the product of every ancestor's `opacity`:
/// GPUI multiplies `element_opacity` down the tree
/// (`with_element_opacity`, window.rs:5021-5036), and the prototype
/// replicates that by multiplying the alpha of each painted color at
/// conversion time — GPUI's `Background` fields are crate-private, so
/// opacity must be applied while constructing the colors. GPUI 0.3.0
/// element opacity is PER-PRIMITIVE multiplicative alpha, not a
/// compositing layer: every paint primitive bakes the scalar into its
/// own color at paint time (window.rs:5496-5504 quads, :5370/:5384
/// shadows, :5682-5736 glyphs), and gpui's own test
/// (window.rs:11164-11174) pins nested 0.5 opacities over alpha 0.5 as
/// 0.125. The conversion-time baking therefore matches the production
/// emitter pixel-for-pixel, including overlapping translucent children
/// (stack layouts); any deviation from CSS group-opacity semantics is
/// shared with production, not a custom-engine divergence. Known
/// residual: emoji under an opacity<1 ancestor paint at full opacity —
/// `window.paint_emoji` takes no color and stamps the sprite with the
/// crate-private `element_opacity()` scalar (window.rs:5806-5815),
/// which is always 1.0 on the custom path; fixing it requires a gpui
/// API change, so it is documented rather than silently ignored.
/// Test-only compatibility entry with the historical neutral placeholder
/// color. Production conversion uses [`plan_to_proto_with_colors`] so the
/// app foreground cannot accidentally fall back to the IR neutral.
#[cfg(test)]
fn plan_to_proto_in(
    plan: &NodePlan,
    parent: &ParentCtx,
    inherited_opacity: f32,
) -> Option<ProtoNode> {
    plan_to_proto_with_colors(
        plan,
        parent,
        inherited_opacity,
        ConvertColors {
            placeholder_text: Hsla::from(FALLBACK_TEXT_COLOR),
        },
    )
}

fn plan_to_proto_with_colors(
    plan: &NodePlan,
    parent: &ParentCtx,
    inherited_opacity: f32,
    colors: ConvertColors,
) -> Option<ProtoNode> {
    match plan {
        NodePlan::Hidden => None,
        NodePlan::Placeholder { element_id, label } => Some(placeholder_to_proto(
            element_id,
            label,
            inherited_opacity,
            colors,
        )),
        NodePlan::Node(render) => node_to_proto(render, parent, inherited_opacity, colors),
    }
}

/// Convert a text node that also carries box paint. Production applied
/// the paint and sizing to the text node's outer div, then placed the
/// Label inside a plain flex-column div (legacy Div emitter, removed).
/// Reuse the container conversion for that outer box and retain an inner
/// column so paint order, border inset and text measurement keep the same
/// ownership instead of duplicating the box paint implementation.
fn painted_text_to_proto(
    render: &NodeRender,
    text: &TextRender,
    parent: &ParentCtx,
    inherited_opacity: f32,
    colors: ConvertColors,
) -> Option<ProtoNode> {
    let opacity = inherited_opacity * render.paint.opacity.unwrap_or(1.0);

    let mut outer_render = render.clone();
    outer_render.text = None;
    outer_render.children = Vec::new();
    let Some(ProtoNode::Box(mut outer)) =
        node_to_proto(&outer_render, parent, inherited_opacity, colors)
    else {
        return None;
    };

    // The outer box owns sizing and box paint. The inner label retains
    // only text paint/typography and hugs its content, as production's
    // Label does inside the plain column.
    let mut inner_render = render.clone();
    // Keep the raw `node_path` so probes and screen rects retain the
    // plan identity; only the element ID is namespaced, which makes the
    // a11y key exactly `namespaced_element_id(element_id, "text")` like
    // the plain text path in `node_to_proto`.
    inner_render.element_id = namespaced_element_id(&render.element_id, "text");
    inner_render.paint.background = None;
    inner_render.paint.border = None;
    inner_render.paint.border_color = None;
    inner_render.paint.radius = None;
    inner_render.paint.opacity = None;
    inner_render.paint.shadow = None;
    inner_render.paint.scrollbar = None;
    inner_render.width = SizeSpec::Hug;
    inner_render.height = SizeSpec::Hug;
    inner_render.min_width = None;
    inner_render.max_width = None;
    inner_render.min_height = None;
    inner_render.max_height = None;
    inner_render.layout = None;
    inner_render.stack = None;
    inner_render.children = Vec::new();

    let mut column_children = vec![text_to_proto(
        &inner_render,
        text,
        parent,
        opacity,
        inner_render.element_id.clone(),
    )?];
    // Invalid IR can still attach children to a text node. Production
    // keeps the renderer total and emits them below the Label with a leaf
    // parent context; preserve that behavior rather than dropping them.
    for child in &render.children {
        if let Some(child) = plan_to_proto_with_colors(child, &ParentCtx::Leaf, opacity, colors) {
            column_children.push(child);
        }
    }

    let mut column_style = base_style();
    column_style.display = Display::Flex;
    column_style.flex_direction = FlexDirection::Column;
    column_style.flex_shrink = 0.0;
    outer.children = vec![ProtoNode::Group(ProtoGroup {
        path: format!("{}/label-column", render.node_path),
        style: column_style,
        children: column_children,
    })];
    Some(ProtoNode::Box(outer))
}

fn node_to_proto(
    render: &NodeRender,
    parent: &ParentCtx,
    inherited_opacity: f32,
    colors: ConvertColors,
) -> Option<ProtoNode> {
    // Supported: solid/gradient background, border (production
    // line-style mapping), radius, drop shadows, opacity; text
    // color/typography, including box paint on a text node; inner
    // scrolling with native scrollbars (item 5 — the resolved scrollbar
    // composite feeds the scroll plan). Accumulated group opacity: this
    // node's own `opacity` composed with every ancestor's, matching
    // GPUI's multiplicative `element_opacity`.
    let opacity = inherited_opacity * render.paint.opacity.unwrap_or(1.0);
    if let Some(text) = &render.text {
        if render.paint.background.is_some()
            || render.paint.border.is_some()
            || render.paint.radius.is_some_and(|r| r != 0.0)
            || render.paint.shadow.is_some()
        {
            return painted_text_to_proto(render, text, parent, inherited_opacity, colors);
        }
        let Some(leaf) = text_to_proto(
            render,
            text,
            parent,
            opacity,
            namespaced_element_id(&render.element_id, "text"),
        ) else {
            return None;
        };
        if render.children.is_empty() {
            return Some(leaf);
        }
        // Invalid IR can attach children to a plain text node (rejected
        // at load). Production stayed total: the label rendered inside a
        // plain flex column and the children rendered below it
        // (legacy Div emitter, removed). Mirror that instead of silently
        // dropping them; the painted-text arm does the same inside its
        // outer box. The leaf keeps its exact path and a11y key.
        let mut column_children = vec![leaf];
        for child in &render.children {
            if let Some(child) = plan_to_proto_with_colors(child, &ParentCtx::Leaf, opacity, colors)
            {
                column_children.push(child);
            }
        }
        let mut column_style = base_style();
        column_style.display = Display::Flex;
        column_style.flex_direction = FlexDirection::Column;
        column_style.flex_shrink = 0.0;
        return Some(ProtoNode::Group(ProtoGroup {
            path: format!("{}/label-column", render.node_path),
            style: column_style,
            children: column_children,
        }));
    }
    if let Some(image) = &render.image {
        return image_to_proto(render, image, parent, inherited_opacity, colors);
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
    // Production's box emitter mapped the IR `scroll` prop to the div's overflow
    // (legacy Div emitter, removed); the shared planner encodes the same mapping
    // (`frame_plan::overflow_mode`): scroll:none → `overflow_hidden`; vertical →
    // `overflow_y_scroll` + `overflow_x_hidden`; horizontal → the mirror; both →
    // `overflow_scroll`. taffy then gives the box an automatic minimum
    // size of 0 as a flex item (taffy-0.16.1 flexbox.rs:1220-1258), so
    // fill siblings split the free space evenly instead of respecting
    // min-content. The manual per-box masks below are kept; this Style
    // overflow reproduces the layout-side behavior. Layout-less boxes
    // and text keep `overflow: Visible`, matching what production's other
    // emit arms did before the legacy Div emitter was removed — their automatic
    // minimum is min-content.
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
                // Production's stack arm applied only `.relative()`
                // (legacy Div emitter, removed): the stack box stays a plain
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
                    // Production's `.gap(px(gap))` call (legacy Div emitter, removed) sets
                    // BOTH axes — main and cross — so the cross-axis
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
                // Production's grid arm applied only `gap_y(row_gap)`
                // (legacy Div emitter, removed). The `gap` shorthand was
                // already folded into row_gap/col_gap at plan time
                // (now `frame_plan::plan_box`) and is never applied here;
                // `align`/`justify` have no grid meaning (diagnosed
                // UnsupportedLayoutProp at plan time) and `wrap` is
                // invalid IR on a grid — production's grid arm ignores
                // all three, so this port does too.
                // A SINGLE adaptive track converts to one flex-wrap row
                // ([`grid_children_to_proto`]), which carries `row_gap` as
                // its own cross-axis gap between the wrapped lines — so the
                // grid box's column gap is suppressed there to avoid
                // applying row_gap twice.
                if let Some(row_gap) = l.row_gap
                    && !is_single_adaptive_track(&l.columns)
                {
                    style.gap.height = DefiniteLength::from(px(row_gap));
                }
            }
            Layout::Stack => {
                // Production's stack arm applied no gap/align/justify
                // (legacy Div emitter, removed); padding/margin above still
                // apply, like production's sizing/margin application did.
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
    // the border in the gpui style layout the same way). The widths are
    // constant logical values, so the layout stays zoom-independent.
    // Per-side widths (the composite's optional `sides` overrides) write
    // into `Style.border_widths` per side — GPUI's `Edges` insets each
    // side independently, so a bottom-only rule insets only the bottom.
    // SEMANTICS DECISION (docs/ir-styles.md lists both the `border`
    // composite and the `border-color` key but is silent on their
    // interaction — recorded here, not in the normative doc): `border-color`
    // is the longhand of the `border` shorthand's color, so when BOTH
    // resolve, `border-color` overrides the composite color. When ONLY
    // `border-color` resolves there is no width, so nothing paints (CSS
    // semantics): `paint.border` stays None and this arm never runs — a
    // bare `border-color` does not paint. The override color carries the
    // accumulated group opacity in its alpha, like the composite color.
    let border = render.paint.border.as_ref().map(|b| {
        let [top, right, bottom, left] = b.widths;
        style.border_widths = Edges {
            top: gpui_kit::AbsoluteLength::from(px(top)),
            right: gpui_kit::AbsoluteLength::from(px(right)),
            bottom: gpui_kit::AbsoluteLength::from(px(bottom)),
            left: gpui_kit::AbsoluteLength::from(px(left)),
        };
        ProtoBorder {
            color: Hsla::from(render.paint.border_color.unwrap_or(b.color)).opacity(opacity),
            logical_widths: b.widths,
            // Same mapping as production: dotted renders as dashed.
            style: super::frame_plan::border_paint(b.style).0,
            space: BorderSpace::Logical,
        }
    });
    let radius = render.paint.radius.unwrap_or(0.0);
    // Children resolve their `fill` sizing against THIS box's layout,
    // mirroring the shared planner's child ParentCtx (`frame_plan::ParentCtx`):
    // row/column → the flex main axis, grid → a grid cell, stack → a
    // stack child (placement already resolved in each child's plan).
    // A layout-less container passes the incoming grandparent context
    // through unchanged, exactly like production's plain-flow arm did
    // before the legacy Div emitter was removed.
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
        None => parent.clone(),
    };
    let children = match &layout {
        Some(l) if l.layout == Layout::Grid => grid_children_to_proto(render, l, opacity, colors),
        Some(l) if l.layout == Layout::Stack => stack_children_to_proto(render, opacity, colors),
        _ => render
            .children
            .iter()
            .filter_map(|child| plan_to_proto_with_colors(child, &child_parent, opacity, colors))
            .collect(),
    };
    // Item 5: inner-scroll runtime plan, mirroring production's box
    // scroll arm of the legacy Div emitter (removed). The retained
    // handle/owner are wired to the view-owned registry afterwards by
    // [`patch_scroll_handles`] (in `prototype_content`); standalone test
    // canvases keep these fresh values. Laid-out boxes and scrollers clip
    // through the same overflow mapping as production; layout-less boxes
    // keep visible overflow because production never emits an overflow
    // style for its plain-flow arm.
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
        clip_children: layout.is_some(),
        scroll,
        children,
    }))
}

/// Plan the native scrollbar of a scroller, mirroring production's scrollbar
/// construction before the legacy Div emitter was removed. `None` when the
/// resolved visibility is `none` — production rendered NO scrollbar
/// element then. A scroller with no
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
/// Groups, mirroring production's grid emit arm of the legacy Div
/// emitter (removed).
///
/// Three arms, in order: a SINGLE adaptive track converts to one flex-wrap
/// row ([`adaptive_wrap_row_to_proto`]); a grid carrying an explicit cell
/// assignment ([`BoxRender::grid_cells`], planned when at least one child
/// declares `span`) converts through [`grid_placed_children_to_proto`]; any
/// other grid keeps the declaration-authoritative source-order chunking
/// below.
///
/// Chunking runs over the PLAN child list (`render.children`) — hidden
/// children were already filtered at plan time
/// (the shared planner, frame_plan.rs), so they consume no cell — never over the
/// converted list: a child that fails conversion still keeps its cell as
/// an EMPTY Group, exactly like production created a cell div per plan
/// child (legacy Div emitter, removed). In practice conversion is total
/// (only `NodePlan::Hidden` yields `None`, and hidden children are
/// filtered at plan time), so the empty-cell arm is defensive.
/// Placeholders CONVERT
/// ([`placeholder_to_proto`]) and occupy their cell like production's
/// placeholder div. Re-chunking the converted list would shift every
/// following child into an earlier cell.
fn grid_children_to_proto(
    render: &NodeRender,
    layout: &BoxRender,
    opacity: f32,
    colors: ConvertColors,
) -> Vec<ProtoNode> {
    // A SINGLE adaptive track is the auto-fit case (CSS
    // `repeat(auto-fit, minmax(min, 1fr))`): it resolves its column count
    // from the available width instead of the declared track count. It
    // converts to ONE `flex-wrap: wrap` row whose cells carry
    // `min-width: min; flex-grow: 1; flex-basis: 0`, so taffy's flex line
    // breaking (taffy-0.16.1 `collect_flex_lines`) fits as many `min`-wide
    // columns as the definite width allows and grows them to fill each line
    // — fully dynamic on resize, with no width known at conversion time.
    // This mirrors the catalog's own CSS reference for the wrap demo
    // (`.lay.wrap { flex-wrap: wrap } .box { flex: 1 1 120px }`).
    // Any other track list keeps the declaration-authoritative chunking
    // below. See `frame_plan::adaptive_fit_count` for the normative fit math
    // and `frame_plan::is_single_adaptive_track` for the case detection (the
    // same check `node_to_proto` uses to move `row_gap` onto the wrap row).
    if is_single_adaptive_track(&layout.columns) {
        let TrackSpec::AdaptiveMin(min) = layout.columns[0] else {
            unreachable!("is_single_adaptive_track guarantees one AdaptiveMin")
        };
        return vec![adaptive_wrap_row_to_proto(
            render, layout, min, opacity, colors,
        )];
    }
    // Explicit placement (docs/ir-primitives.md, "Grid child placement"):
    // the planner assigned every cell-consuming child a concrete cell;
    // emit the rows/cells from the assignment, auto-placed children flowing
    // around the explicit claims. The assignment is aligned with the
    // post-hoist child list (overlay children consume no cell); a
    // hand-built plan whose assignment does not align keeps the chunking
    // below (defensive totality).
    if let Some(cells) = &layout.grid_cells
        && cells.len() == render.children.len()
    {
        return grid_placed_children_to_proto(render, layout, cells, opacity, colors);
    }
    let columns = layout.columns.len().max(1);
    let mut rows = Vec::new();
    for (start, count) in grid_row_chunks(render.children.len(), columns) {
        let mut row_style = base_style();
        row_style.display = Display::Flex;
        row_style.flex_direction = FlexDirection::Row;
        // Production row div: `.flex().flex_row().flex_shrink(0.0)` plus
        // `gap_x(col_gap)` (legacy Div emitter, removed); base_style
        // already disables shrinking.
        if let Some(col_gap) = layout.col_gap {
            row_style.gap.width = DefiniteLength::from(px(col_gap));
        }
        let mut cells = Vec::with_capacity(count);
        for (offset, child) in render.children[start..start + count].iter().enumerate() {
            // Track lookup by position WITHIN the row — the track list
            // repeats per row (legacy Div emitter, removed); the
            // `unwrap_or` is the same totality guard production uses for
            // hand-built plans.
            let track = layout
                .columns
                .get(offset)
                .copied()
                .unwrap_or(TrackSpec::Fill);
            let cell_style = grid_cell_style(track);
            // A child that fails conversion keeps its cell as an empty
            // Group; placeholders convert and fill their cell (see the
            // doc comment above).
            let children = plan_to_proto_with_colors(child, &ParentCtx::Grid, opacity, colors)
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

/// The style of one grid cell wrapper from its track: a fixed track sets
/// the cell width, a fill track grows with zero basis, an adaptive track
/// clamps the min-width and grows (production cell: `w(px(v))` / `flex_1()`
/// / `min_w(px(min)).flex_1()`, always `flex_shrink(0.0)` — legacy Div
/// emitter, removed; `base_style` already disables shrinking and `flex_1`
/// semantics are grow 1 + zero basis). Shared by the chunked emit and the
/// explicit-placement emit.
fn grid_cell_style(track: TrackSpec) -> Style {
    let mut cell_style = base_style();
    cell_style.display = Display::Flex;
    cell_style.flex_direction = FlexDirection::Column;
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
    cell_style
}

/// Convert the children of a grid box that carries an explicit cell
/// assignment ([`BoxRender::grid_cells`], planned by
/// `frame_plan::plan_box_like`) into row/cell wrapper Groups.
///
/// The assignment holds one 0-based cell per child, aligned with
/// `render.children` (overlay children consume no cell and were excluded at
/// plan time — the same set `hoist_overlays` removes, so the alignment
/// holds here). Rows emit in order `0..=max row`; a row emits cells
/// `0..=max occupied column` of that row: interior gaps render as EMPTY
/// cell Groups carrying their track sizing (a child declared at column 3
/// needs columns 1-2 to hold their track widths), while trailing empty
/// cells are omitted (nothing places there — an all-auto last row stays
/// short, exactly like the chunked emit). Rows with no child at all (a
/// child declared several rows down) emit as empty row Groups so the
/// declared row position holds; like CSS implicit tracks they collapse to
/// zero height, separated by the box-level `row_gap`.
///
/// Cell path scheme: an occupied cell is `{path}/cell:{child index}` (the
/// same convention as the chunked emit — the cell wrapping child N is
/// `cell:N`); an empty interior cell is `{path}/cell:{row}:{col}`. Row
/// groups are `{path}/row:{row index}`. A child that fails conversion
/// keeps its cell as an empty Group (the same totality guard as the
/// chunked emit).
fn grid_placed_children_to_proto(
    render: &NodeRender,
    layout: &BoxRender,
    cells: &[GridCell],
    opacity: f32,
    colors: ConvertColors,
) -> Vec<ProtoNode> {
    let row_count = cells.iter().map(|c| c.row).max().map_or(0, |m| m + 1);
    let mut rows = Vec::new();
    for row in 0..row_count {
        let mut row_style = base_style();
        row_style.display = Display::Flex;
        row_style.flex_direction = FlexDirection::Row;
        // Production row div: `.flex().flex_row().flex_shrink(0.0)` plus
        // `gap_x(col_gap)` (legacy Div emitter, removed); base_style
        // already disables shrinking.
        if let Some(col_gap) = layout.col_gap {
            row_style.gap.width = DefiniteLength::from(px(col_gap));
        }
        // The children occupying this row and its last occupied column.
        let row_children: Vec<usize> = cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.row == row)
            .map(|(index, _)| index)
            .collect();
        let max_col = row_children.iter().map(|&i| cells[i].col).max();
        let mut cell_nodes = Vec::new();
        if let Some(max_col) = max_col {
            for col in 0..=max_col {
                // Track lookup by column — the track list repeats per row;
                // the `unwrap_or` is the same totality guard the chunked
                // emit uses for hand-built plans.
                let track = layout.columns.get(col).copied().unwrap_or(TrackSpec::Fill);
                let cell_style = grid_cell_style(track);
                match row_children.iter().find(|&&i| cells[i].col == col) {
                    Some(&index) => {
                        let children = plan_to_proto_with_colors(
                            &render.children[index],
                            &ParentCtx::Grid,
                            opacity,
                            colors,
                        )
                        .into_iter()
                        .collect();
                        cell_nodes.push(ProtoNode::Group(ProtoGroup {
                            path: format!("{}/cell:{}", render.node_path, index),
                            style: cell_style,
                            children,
                        }));
                    }
                    None => {
                        // Interior gap: an empty cell holding its track size.
                        cell_nodes.push(ProtoNode::Group(ProtoGroup {
                            path: format!("{}/cell:{}:{}", render.node_path, row, col),
                            style: cell_style,
                            children: Vec::new(),
                        }));
                    }
                }
            }
        }
        rows.push(ProtoNode::Group(ProtoGroup {
            path: format!("{}/row:{}", render.node_path, row),
            style: row_style,
            children: cell_nodes,
        }));
    }
    rows
}

/// Convert the children of a grid box that declares a SINGLE adaptive track
/// into ONE `flex-wrap: wrap` row of cell Groups — the auto-fit case (CSS
/// `repeat(auto-fit, minmax(min, 1fr))`).
///
/// Unlike the declaration-authoritative chunking in [`grid_children_to_proto`]
/// (which fixes the column count at conversion time from the track list
/// length), this emits a single wrapping row and lets taffy resolve the column
/// count from the ACTUAL laid-out width at layout time: each cell's
/// hypothetical main size is `clamp(flex-basis, min-width, max-width) = min`
/// (taffy-0.16.1 flexbox.rs:1255-1262), and `collect_flex_lines`
/// (flexbox.rs:1284-1360) wraps a cell onto a new line once the accumulated
/// hypothetical sizes plus `col_gap` exceed the row's definite width. Cells
/// then grow (`flex_grow: 1`) to fill their line — the `1fr` half of
/// `minmax`. The result is `floor((width + col_gap) / (min + col_gap))`
/// columns per line, clamped to the child count (auto-fit collapses empty
/// tracks; the children grow instead) — exactly [`adaptive_fit_count`].
///
/// Because the count is resolved by taffy at layout time, the grid re-wraps
/// on every `compute_layout`: a resize or zoom re-resolves the column count
/// with no rebuild, cache or second pass. This requires a DEFINITE row width
/// (a fill/fixed-width grid); an indefinite (hug) width cannot wrap and
/// degrades to a single line, matching CSS flex-wrap behavior.
///
/// `row_gap` moves from the grid box's column gap (which separated the
/// pre-chunked row groups) onto the wrap row's own cross-axis gap, so it now
/// separates the wrapped lines. `col_gap` stays the row's main-axis gap. The
/// cell path scheme (`{path}/cell:{index}`) and the empty-cell totality guard
/// match the chunked arm, so probes and diagnostics observe the same shape.
///
/// [`adaptive_fit_count`]: super::frame_plan::adaptive_fit_count
fn adaptive_wrap_row_to_proto(
    render: &NodeRender,
    layout: &BoxRender,
    min: f32,
    opacity: f32,
    colors: ConvertColors,
) -> ProtoNode {
    let mut row_style = base_style();
    row_style.display = Display::Flex;
    row_style.flex_direction = FlexDirection::Row;
    row_style.flex_wrap = gpui_kit::FlexWrap::Wrap;
    if let Some(col_gap) = layout.col_gap {
        row_style.gap.width = DefiniteLength::from(px(col_gap));
    }
    if let Some(row_gap) = layout.row_gap {
        row_style.gap.height = DefiniteLength::from(px(row_gap));
    }
    let mut cells = Vec::with_capacity(render.children.len());
    for (index, child) in render.children.iter().enumerate() {
        // The auto-fit cell: `min_w(px(min)).flex_1()` (legacy Div emitter,
        // removed) — min-width clamps the hypothetical main size used for
        // wrapping, flex_grow 1 + zero basis grows the cell within its line.
        // base_style already disables shrinking.
        let mut cell_style = base_style();
        cell_style.display = Display::Flex;
        cell_style.flex_direction = FlexDirection::Column;
        cell_style.min_size.width = Length::from(px(min));
        cell_style.flex_grow = 1.0;
        cell_style.flex_basis = Length::Definite(DefiniteLength::Fraction(0.0));
        // A child that fails conversion keeps its cell as an empty Group;
        // placeholders convert and fill their cell (same totality guard as
        // the chunked arm).
        let children = plan_to_proto_with_colors(child, &ParentCtx::Grid, opacity, colors)
            .into_iter()
            .collect();
        cells.push(ProtoNode::Group(ProtoGroup {
            path: format!("{}/cell:{}", render.node_path, index),
            style: cell_style,
            children,
        }));
    }
    ProtoNode::Group(ProtoGroup {
        path: format!("{}/row:0", render.node_path),
        style: row_style,
        children: cells,
    })
}

/// Convert the children of a `layout: "stack"` box into placement wrapper
/// Groups, mirroring production's stack emit arm of the legacy Div emitter (removed).
///
/// Each child's placement is ALREADY resolved in its plan
/// (`NodeRender.stack`, via `resolve_stack_placement` at plan time);
/// like production's emit did before the legacy Div emitter was removed
/// (it passed an empty stack id), conversion never re-resolves anchors.
/// Mirrors production's per-child dispatch exactly
/// (legacy Div emitter, removed): `Hidden` emits nothing (absent);
/// `Placeholder` converts and renders IN FLOW with no stack wrapper
/// (production passed `ParentCtx::Leaf` for non-Node plans and added
/// the element directly in flow before the emitter was removed); a `Node` that fails
/// conversion is skipped — the prototype's standing policy for
/// unsupported nodes; unlike a grid cell, a skipped stack child shifts
/// no sibling (every child is positioned independently).
fn stack_children_to_proto(
    render: &NodeRender,
    opacity: f32,
    colors: ConvertColors,
) -> Vec<ProtoNode> {
    // Production's emit-time precedent: the placement is already resolved, so the
    // stack id was empty (legacy Div emitter, removed).
    let stack_parent = ParentCtx::Stack {
        stack_id: String::new(),
    };
    let leaf_parent = ParentCtx::Leaf;
    let mut children = Vec::new();
    for child in &render.children {
        // Production passed the stack context only to Node plans; every
        // other plan (placeholder) got the leaf context
        // (legacy Div emitter, removed).
        let child_parent = if matches!(child, NodePlan::Node(_)) {
            &stack_parent
        } else {
            &leaf_parent
        };
        let Some(converted) = plan_to_proto_with_colors(child, child_parent, opacity, colors)
        else {
            // Hidden (and any unconvertible node) is absent, like
            // production's `emit_node` returning None.
            continue;
        };
        let NodePlan::Node(child_render) = child else {
            // Placeholder: production added it in flow with NO stack
            // wrapper (legacy Div emitter, removed).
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

/// Port of production's stack-child wrapper (the legacy Div emitter's, removed):
/// wrap one converted stack child in its absolutely-positioned wrapper
/// Group. `Parent` anchors at the stack parent's top-left corner at the
/// (logical) offset; `Center` fills the stack box and centers the child,
/// with a non-zero offset applied through an inner RELATIVE wrapper
/// (margins would shift by half — a comment in the legacy Div emitter's
/// source, removed with it). Wrappers are pure layout scaffolding: no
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
/// multiplied into every stop's alpha. Mirrors the legacy Div emitter's
/// gradient background (same angle normalization and
/// two-stop shape) plus the prototype's color-level opacity; returns
/// `None` for any shape GPUI cannot represent (the production planner
/// substitutes the flat fallback for those before conversion).
fn proto_gradient_background(
    gradient: &super::presentation::ResolvedGradient,
    opacity: f32,
) -> Option<Background> {
    if !super::frame_plan::gradient_is_paintable(gradient) {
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

/// Apply one IR sizing spec to a logical style, mirroring the legacy Div
/// emitter's sizing application per parent context (removed with it):
/// `Fixed` sets the axis size and `Hug` stays auto under every parent;
/// `Fill` under the viewport (frame root) becomes `w_full`/`h_full`
/// (100% of the parent), on a flex parent's main axis becomes `flex_1()`
/// semantics (grow 1 + zero basis, shrink disabled by `base_style`), on
/// the cross axis becomes `align_self: stretch`, in a grid cell leaves
/// the width to the cell track (a fill height stretches across the row),
/// in a stack becomes `size_full()` (100% on both axes), and under a
/// leaf parent applies nothing. `FillProportion(factor)` is the slider's
/// fill/remainder tiling (`frame_plan::plan_slider`): on a flex parent's
/// main axis a grow factor with zero basis, so the layout engine
/// resolves `factor × free space` at layout time — the planner never
/// needs the resolved width; anywhere else it has no meaning and the
/// child hugs, like `Hug`.
fn apply_size(style: &mut Style, spec: &SizeSpec, horizontal: bool, parent: &ParentCtx) {
    match spec {
        SizeSpec::Fixed(v) => {
            if horizontal {
                style.size.width = Length::from(px(*v));
            } else {
                style.size.height = Length::from(px(*v));
            }
        }
        SizeSpec::FillProportion(factor) => {
            if let ParentCtx::Flex { main_horizontal } = parent {
                let is_main = horizontal == *main_horizontal;
                if is_main {
                    style.flex_grow = *factor;
                    style.flex_basis = Length::Definite(DefiniteLength::Fraction(0.0));
                }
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
                // (legacy Div emitter, removed).
                if !horizontal {
                    style.align_self = Some(AlignItems::Stretch);
                }
            }
            ParentCtx::Stack { .. } => {
                // Production mapped stack-child Fill to `size_full()`
                // (legacy Div emitter, removed): 100% on both axes.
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

/// Resolve one explicit logical-pixel metric or a Label-default rem
/// ratio in the window-aware layout phase. Explicit IR metrics never
/// read the application rem; Label defaults do, matching production.
fn resolve_text_metric(logical: Pixels, rem: Option<f32>, window: &Window) -> Pixels {
    match rem {
        Some(ratio) => px(ratio * window.rem_size().as_f32()),
        None => logical,
    }
}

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
    a11y_key: String,
) -> Option<ProtoNode> {
    let font_size = text
        .font_size
        .or_else(|| render.paint.typography.as_ref().and_then(|t| t.font_size));
    let line_height = text
        .line_height
        .or(render.paint.line_height)
        .or_else(|| render.paint.typography.as_ref().and_then(|t| t.line_height));
    let font_size_rem = font_size.is_none().then_some(LABEL_FONT_SIZE_REM);
    let line_height_rem = line_height.is_none().then_some(LABEL_LINE_HEIGHT_REM);
    let color = render
        .paint
        .color
        .map(Hsla::from)
        .unwrap_or_else(|| Hsla::from(FALLBACK_TEXT_COLOR))
        .opacity(inherited_opacity);
    // The run font, built exactly like production's label builder did
    // before the legacy Div emitter was removed, mapping the plan onto the Label style:
    // family/weight are applied only when the plan carries them,
    // otherwise the defaults (`.SystemUIFont`, weight 400) apply — which
    // is `Font::default()`. `TextRender` already carries the values
    // merged from the typography composite by `plan_text`
    // (now `frame_plan::plan_text`). Font matching itself is deferred to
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
    // `nowrap` must keep its full unwrapped width as the LAID-OUT width,
    // not just the measured one: the scroll range of an enclosing
    // horizontal scroller is the union of its direct children's layout
    // bounds (`prepaint_scroller`). A flex parent's default cross-axis
    // stretch would clamp an auto-width leaf to the container width
    // (taffy treats a stretched item's cross size as known and never
    // consults the measure result), so opt out of stretch when the width
    // is auto and no explicit fill already set `align_self`. An explicit
    // width (fixed/fill) still wins — the text then overflows that width
    // visibly, like CSS `white-space: nowrap`.
    if text.wrap == TextWrap::Nowrap
        && matches!(style.size.width, Length::Auto)
        && style.align_self.is_none()
    {
        style.align_self = Some(AlignItems::FlexStart);
    }
    Some(ProtoNode::Text(ProtoText {
        path: render.node_path.clone(),
        a11y_key,
        style,
        content: SharedString::from(text.content.clone()),
        font_size: px(font_size.unwrap_or(0.0)),
        font_size_rem,
        line_height: px(line_height.unwrap_or(0.0)),
        line_height_rem,
        color,
        font,
        wrap: text.wrap,
    }))
}

/// Resolve the auto (hug) axes of an image leaf to definite logical px
/// from the intrinsic size of the applied source region, mirroring gpui's
/// own `img()` element (img.rs request_layout): an auto axis against a
/// definite FIXED other axis preserves the aspect ratio; against any
/// other other-axis spec (fill/hug) it takes the intrinsic size. Returns
/// `(width, height)` overrides — `None` for axes the sizing spec already
/// made definite.
fn image_auto_size(
    source: (f32, f32, f32, f32),
    width: &SizeSpec,
    height: &SizeSpec,
) -> (Option<f32>, Option<f32>) {
    let (sw, sh) = (source.2, source.3);
    let intrinsic_w = if sw.is_finite() && sw > 0.0 { sw } else { 0.0 };
    let intrinsic_h = if sh.is_finite() && sh > 0.0 { sh } else { 0.0 };
    let w = match width {
        SizeSpec::Hug => Some(match height {
            SizeSpec::Fixed(h) if intrinsic_h > 0.0 && h.is_finite() => {
                intrinsic_w * h / intrinsic_h
            }
            _ => intrinsic_w,
        }),
        _ => None,
    };
    let h = match height {
        SizeSpec::Hug => Some(match width {
            SizeSpec::Fixed(w) if intrinsic_w > 0.0 && w.is_finite() => {
                intrinsic_h * w / intrinsic_w
            }
            _ => intrinsic_h,
        }),
        _ => None,
    };
    (w, h)
}

/// Convert one image render plan into prototype content (issue #36).
///
/// A plain image leaf converts to a single [`ProtoNode::Image`] whose
/// style carries the sizing props; auto (hug) axes resolve to the
/// intrinsic source-region size via [`image_auto_size`], and the style
/// `radius` clips the image paint itself (CSS `border-radius` on a
/// replaced element). An image node that also carries box paint
/// (background/border/shadow) converts like production's painted text
/// ([`painted_text_to_proto`]): an outer box owns the sizing and the box
/// paint, and the inner image fills the outer box's content area on every
/// axis the outer made definite (hug axes stay intrinsic). The fit
/// geometry then resolves against the INNER image's laid-out bounds —
/// the sized content box, exactly what CSS object-fit fits into.
///
/// Invalid IR can attach children to an image leaf; they convert below
/// the image under a leaf parent context, like the text arms do, so
/// conversion stays total.
fn image_to_proto(
    render: &NodeRender,
    image: &super::frame_plan::ImageRender,
    parent: &ParentCtx,
    inherited_opacity: f32,
    colors: ConvertColors,
) -> Option<ProtoNode> {
    let opacity = inherited_opacity * render.paint.opacity.unwrap_or(1.0);
    let has_box_paint = render.paint.background.is_some()
        || render.paint.border.is_some()
        || render.paint.shadow.is_some();

    // The children of an invalid image leaf convert under a leaf parent,
    // appended after the image content (totality, like the text arms).
    let extra_children: Vec<ProtoNode> = render
        .children
        .iter()
        .filter_map(|child| plan_to_proto_with_colors(child, &ParentCtx::Leaf, opacity, colors))
        .collect();

    let build_image = |style: Style, path: String| {
        ProtoNode::Image(ProtoImage {
            path,
            style,
            image: image.image.clone(),
            image_size: image.image_size,
            source: image.source,
            fit: image.fit,
            position: image.position.map(|p| {
                (
                    super::frame_plan::number_f32(p.x),
                    super::frame_plan::number_f32(p.y),
                )
            }),
            radius: render.paint.radius.unwrap_or(0.0),
        })
    };

    if !has_box_paint {
        let mut style = base_style();
        apply_size(&mut style, &render.width, true, parent);
        apply_size(&mut style, &render.height, false, parent);
        let (auto_w, auto_h) = image_auto_size(image.source, &render.width, &render.height);
        if let Some(w) = auto_w {
            style.size.width = Length::from(px(w));
        }
        if let Some(h) = auto_h {
            style.size.height = Length::from(px(h));
        }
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
        let image_node = build_image(style, render.node_path.clone());
        if extra_children.is_empty() {
            return Some(image_node);
        }
        let mut column_style = base_style();
        column_style.display = Display::Flex;
        column_style.flex_direction = FlexDirection::Column;
        column_style.flex_shrink = 0.0;
        let mut children = vec![image_node];
        children.extend(extra_children);
        return Some(ProtoNode::Group(ProtoGroup {
            path: format!("{}/image-column", render.node_path),
            style: column_style,
            children,
        }));
    }

    // Painted image: the outer box owns sizing and box paint (converted
    // through the existing box arm with the image payload cleared); the
    // inner image fills every axis the outer made definite and stays
    // intrinsic on hug axes.
    let mut outer_render = render.clone();
    outer_render.image = None;
    outer_render.text = None;
    outer_render.children = Vec::new();
    let Some(ProtoNode::Box(mut outer)) =
        node_to_proto(&outer_render, parent, inherited_opacity, colors)
    else {
        return None;
    };
    let mut inner_style = base_style();
    let (auto_w, auto_h) = image_auto_size(image.source, &render.width, &render.height);
    // An axis the outer box made definite (fixed/fill resolved) fills;
    // any other axis takes the intrinsic (aspect-resolved) size.
    if matches!(outer.style.size.width, Length::Definite(_)) {
        inner_style.size.width = Length::Definite(DefiniteLength::Fraction(1.0));
    } else if let Some(w) = auto_w {
        inner_style.size.width = Length::from(px(w));
    }
    if matches!(outer.style.size.height, Length::Definite(_)) {
        inner_style.size.height = Length::Definite(DefiniteLength::Fraction(1.0));
    } else if let Some(h) = auto_h {
        inner_style.size.height = Length::from(px(h));
    }
    let mut children = vec![build_image(
        inner_style,
        format!("{}/image", render.node_path),
    )];
    children.extend(extra_children);
    outer.children = children;
    Some(ProtoNode::Box(outer))
}

// ------------------------------------------------------------------
// Test observation probe
// ------------------------------------------------------------------

/// One glyph emitted through `paint_glyph`/`paint_emoji` during the last
/// paint, recorded for the fractional-zoom residual characterization
/// tests: the node path, the screen origin passed to the paint call,
/// the painted (scaled, and for zoom-scaled text device-pixel-snapped
/// per issue #62) font size, the shaped glyph id and whether the
/// emoji paint path was used.
// Fields are read only by the driver-gated window tests; allow dead_code
// everywhere else (non-test builds and plain-`gui` test builds).
#[cfg_attr(not(all(test, feature = "driver")), allow(dead_code))]
#[derive(Debug, Clone)]
pub struct PaintedGlyph {
    pub path: String,
    pub origin: Point<Pixels>,
    pub font_size: Pixels,
    pub glyph_id: gpui_kit::GlyphId,
    pub is_emoji: bool,
}

/// One image emitted through `Window::paint_image` during the last paint
/// (issue #36), recorded for the window tests: the node path, the element
/// bounds passed as `bounds`, the full-image destination rect passed as
/// `image_bounds`, and the effective content-mask bounds (the crop clip).
// Fields are read only by the driver-gated window tests; allow dead_code
// everywhere else (non-test builds and plain-`gui` test builds).
#[cfg_attr(not(all(test, feature = "driver")), allow(dead_code))]
#[derive(Debug, Clone)]
pub struct PaintedImage {
    pub path: String,
    pub bounds: Bounds<Pixels>,
    pub image_bounds: Bounds<Pixels>,
    pub clip: Bounds<Pixels>,
}

/// Wall-clock phase times for one frame, recorded by the issue #78
/// frame-time measurement harness (the driver-gated
/// `frame_time_zoom_and_pan_sweeps` window test). One entry per frame:
/// opened by the harness host view's `render` with the BUILD phase (the
/// host render's content-construction region runs inside the view
/// render, before the canvas element's own phases, so it is timed
/// there — zero production footprint), then filled in by the
/// [`CustomCanvas`] Element methods at
/// their exit, with `total` written by the test around
/// `window.render_frame`.
///
/// The issue #80 live probe reuses this struct for the phase fields
/// only (composed into [`LiveFrameTimes`]); it never reads or writes
/// `total` — production has no `render_frame` wrapper, so the live
/// probe records the wall frame interval separately instead.
///
/// Fidelity: `total` covers the synchronous CPU-side frame
/// (`TestWindowExt::render_frame` = `refresh` + `draw` + arena clear:
/// view render, layout request, `compute_layout`, prepaint, paint
/// emission into the scene). The headless test window never submits the
/// scene to a renderer, so GPU rasterization, compositing and present
/// are NOT included; `total - (build + request_layout + prepaint +
/// paint)` is reported as a derived "other" bucket (GPUI-internal
/// outer-tree layout, hit-testing, scene finalization, arena clear).
///
/// Sub-split (issue #76 decision gate): [`FramePhaseTimes::compute_layout`]
/// records the `window.compute_layout` (taffy) share INSIDE the
/// prepaint phase — prepaint = compute_layout + the `prepaint_tree`
/// walk. It is a SUB-SPLIT of `prepaint`, not an additional phase, so
/// the derived "other" bucket math above is unchanged.
// The phase fields are also read in every gui build by the issue #80
// live probe (composed into LiveFrameTimes), but `total` remains
// harness-only — keep the dead_code allowance for non-driver builds.
#[cfg_attr(not(all(test, feature = "driver")), allow(dead_code))]
#[derive(Debug, Clone, Copy, Default)]
pub struct FramePhaseTimes {
    /// Host-view render timed region: the board lookup (`board_of`),
    /// `placement_rects`, `ScrollRegistry` construction and the content
    /// build call (`prototype_content_with_cache` / `prototype_content`)
    /// — everything the harness host's `render` does before returning
    /// the element tree, not just the build call itself.
    pub build: Duration,
    /// [`CustomCanvas::request_layout`]: `build_logical_tree` plus the
    /// element's own layout request.
    pub request_layout: Duration,
    /// [`CustomCanvas::prepaint`]: `compute_layout` plus the
    /// `prepaint_tree` walk. The `compute_layout` share of this phase
    /// is recorded separately in [`FramePhaseTimes::compute_layout`]
    /// (a sub-split, not an additional phase).
    pub prepaint: Duration,
    /// SUB-SPLIT of the [`FramePhaseTimes::prepaint`] phase (issue #76
    /// decision gate): the `window.compute_layout` (taffy) share only.
    /// `prepaint` = `compute_layout` + the `prepaint_tree` walk; this
    /// field is NOT an additional phase and is NOT added to the
    /// derived "other" bucket math (`total - (build + request_layout +
    /// prepaint + paint)`), which is unchanged.
    pub compute_layout: Duration,
    /// [`CustomCanvas::paint`]: the `paint_tree` walk (scene emission).
    pub paint: Duration,
    /// Whole frame around `window.render_frame`, measured by the test.
    /// Not used by the issue #80 live probe (see the struct doc).
    pub total: Duration,
}

/// Shared observation state for tests: measurement-count instrumentation
/// and the hitboxes/screen rects emitted during prepaint.
///
/// DELIBERATE DECISION: this instrumentation is compiled into ALL builds
/// (not cfg-gated) so the prepaint/paint code paths stay identical
/// between test and production builds — cfg-gating the fields would
/// diverge the very paths the tests observe. In production the canvas
/// holds `probe = None`, which makes every recording site inert (each
/// site is an `if let Some(probe) = ...` skip); only the constructors
/// that attach a probe ([`CustomCanvas::with_probe`]) are driver-test-
/// gated. Do NOT cfg-gate these fields.
#[derive(Debug, Default)]
pub struct Probe {
    /// Number of times a text measure closure ran (layout instrumentation).
    pub measure_count: Cell<usize>,
    /// Number of `shape_text` invocations in the canvas engine, cumulative
    /// across frames (issue #61 measurement): every call site increments
    /// this — the measure closure and, since issue #61, the cached prepaint
    /// sites on a cache MISS only. Read deltas around `render_frame` to
    /// obtain per-frame shaping work.
    pub shape_count: Cell<usize>,
    /// Number of shaping-cache hits, cumulative across frames (issue #61).
    /// Always zero before the shaping cache existed; read together with
    /// `shape_count` deltas for hit-rate observations.
    pub shape_cache_hits: Cell<usize>,
    /// Number of nodes FULLY prepainted through the logical-tree walk
    /// (hitbox/records/children walked), cumulative across frames (issue
    /// #59 node culling measurement). Chrome nodes early-return into
    /// `prepaint_chrome` before this counter and are not counted.
    /// Read deltas around `render_frame` for per-frame counts; compare
    /// against `culled_nodes` for the cull rate.
    pub prepainted_nodes: Cell<usize>,
    /// Number of nodes CULLED at prepaint (subtree skipped), cumulative
    /// across frames (issue #59 node culling measurement). Zero when
    /// node culling is disabled.
    pub culled_nodes: Cell<usize>,
    /// Hitboxes inserted during the last prepaint, in insertion order.
    pub hitboxes: RefCell<Vec<Hitbox>>,
    /// `(path, screen rect)` pairs from the last prepaint.
    pub screen_rects: RefCell<Vec<(String, Bounds<Pixels>)>>,
    /// `(path, logical rect)` pairs from the last prepaint.
    pub logical_rects: RefCell<Vec<(String, Bounds<Pixels>)>>,
    /// `(path, painted per-side border widths [top, right, bottom,
    /// left] in GPUI logical px, border style)` tuples emitted during
    /// the last paint, for chrome-hairline vs IR-border, per-side width
    /// and line-style observations.
    pub painted_borders: RefCell<Vec<(String, [f32; 4], gpui_kit::BorderStyle)>>,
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
    /// Number of monochrome glyphs emitted through `paint_glyph` during
    /// the last paint (cleared at the start of every paint).
    pub glyph_count: Cell<usize>,
    /// Number of emoji emitted through `paint_emoji` during the last
    /// paint (cleared at the start of every paint).
    pub emoji_count: Cell<usize>,
    /// Every glyph emitted through `paint_glyph`/`paint_emoji` during
    /// the last paint, in paint order (cleared at the start of every
    /// paint). Records the actual painted origins/font sizes so tests
    /// can MEASURE fractional-zoom glyph residuals against an
    /// independent production-mechanism expectation instead of
    /// assuming them away.
    pub painted_glyphs: RefCell<Vec<PaintedGlyph>>,
    /// `(path, logical font size, logical line height, visual line count)`
    /// recorded during prepaint for text parity assertions. Visual lines
    /// include soft wraps from `wrap_boundaries`.
    pub text_metrics: RefCell<Vec<(String, f32, f32, usize)>>,
    /// `(path, cull extent)` recorded during prepaint for every text
    /// leaf (issue #59): the screen rect ∪ shaped glyph band dilated by
    /// the overhang allowance and safety margin. Window tests pin the
    /// core safety property directly: every painted glyph origin must
    /// lie inside its node's recorded extent (the extent OVER-estimates
    /// the painted area, so culling never pops visible glyphs).
    pub text_cull_extents: RefCell<Vec<(String, Bounds<Pixels>)>>,
    /// Every image emitted through `Window::paint_image` during the last
    /// paint, in paint order (cleared at the start of every paint;
    /// issue #36).
    pub painted_images: RefCell<Vec<PaintedImage>>,
    /// Visible a11y labels from the last prepaint, including their
    /// mask-clipped logical screen bounds for geometry assertions.
    a11y_labels: RefCell<Vec<A11yLabel>>,
    /// Per-frame wall-clock phase times (issue #78 frame-time harness).
    /// One entry per frame while [`Probe::record_frame_times`] is set:
    /// opened by the harness host view's `render` (build phase) and
    /// filled in by the [`CustomCanvas`] Element methods at their exit;
    /// `total` is written by the test around `render_frame`. Read only
    /// by the driver-gated window tests. Never hold a borrow across
    /// frames (copy entries out and drop the borrow immediately).
    pub frame_times: RefCell<Vec<FramePhaseTimes>>,
    /// Enable wall-clock recording for the issue #78 harness. When
    /// false — the default, and always in production where the canvas
    /// holds `probe = None` — every recording site is inert and executes
    /// ZERO clock reads (each site guards the `Instant::now()` on this
    /// flag AND the probe's presence).
    pub record_frame_times: Cell<bool>,
    /// How many selection-highlight borders the paint pass drew
    /// (cumulative; issue #84/#33 end-to-end coverage: proves the view →
    /// panel → paint wiring actually reaches the pixel, not just the
    /// state). Inert in production (`probe = None`).
    pub highlight_draws: Cell<usize>,
    /// The screen rect of the most recently drawn highlight border
    /// (issue #84/#33 end-to-end coverage: distinguishes a placement
    /// highlight from a node highlight by geometry). Inert in
    /// production (`probe = None`).
    pub last_highlight_rect: Cell<Option<Bounds<Pixels>>>,
    /// Issue #33: how many selection geometry labels the paint pass
    /// drew (cumulative; end-to-end coverage for the canvas selection
    /// overlay). Inert in production (`probe = None`).
    pub geometry_label_draws: Cell<usize>,
    /// Issue #33: the text of the most recently drawn geometry label
    /// (end-to-end coverage of the label content). Inert in production
    /// (`probe = None`).
    pub last_geometry_label: RefCell<Option<String>>,
    /// Issue #33: how many child-bounds outline quads the paint pass
    /// drew around the selected node's direct children (cumulative).
    /// Inert in production (`probe = None`).
    pub child_outline_draws: Cell<usize>,
    /// Issue #33: how many dashed parent-guide tiles the paint pass
    /// drew for the selected node (cumulative; tiles, not lines — one
    /// guide line paints several dash tiles). Inert in production
    /// (`probe = None`).
    pub parent_guide_draws: Cell<usize>,
    /// Issue #86/#33: how many resize handle squares the paint pass
    /// drew (cumulative; 8 per placement-highlight frame — proves
    /// placement selections still paint the handles). Inert in
    /// production (`probe = None`).
    pub resize_handle_draws: Cell<usize>,
}

impl Probe {
    /// Open a new frame-time entry with the measured build-phase
    /// duration (issue #78). Called once per frame from the harness host
    /// view's `render` — the build runs first within a frame, so each
    /// entry is opened here and then filled in by the element methods.
    /// Inert unless [`Probe::record_frame_times`] is set.
    // Called only by the driver-gated harness host view; allow
    // dead_code everywhere else (same pattern as `PaintedImage`).
    #[cfg_attr(not(all(test, feature = "driver")), allow(dead_code))]
    fn begin_frame_time(&self, build: Duration) {
        if !self.record_frame_times.get() {
            return;
        }
        self.frame_times.borrow_mut().push(FramePhaseTimes {
            build,
            ..FramePhaseTimes::default()
        });
    }

    /// Fill the request_layout phase of the current (last) frame-time
    /// entry (issue #78). Inert unless recording is enabled. Failure
    /// mode if the pairing invariant breaks: when element phases run
    /// without the host render having opened an entry for the same
    /// frame, this writes into the PREVIOUS frame's last entry (a
    /// stale-entry write that corrupts that entry's phase time) — only
    /// a truly empty vector is a no-op. The harness prevents this by
    /// construction (the host render opens exactly one entry per frame,
    /// pinned by the test's opened==1 assertion around every
    /// `render_frame`). The borrow is dropped within this call — never
    /// held across frames.
    fn record_request_layout_time(&self, elapsed: Duration) {
        if !self.record_frame_times.get() {
            return;
        }
        if let Some(entry) = self.frame_times.borrow_mut().last_mut() {
            entry.request_layout = elapsed;
        }
    }

    /// Fill the prepaint phase of the current (last) frame-time entry
    /// (issue #78). See [`Probe::record_request_layout_time`].
    fn record_prepaint_time(&self, elapsed: Duration) {
        if !self.record_frame_times.get() {
            return;
        }
        if let Some(entry) = self.frame_times.borrow_mut().last_mut() {
            entry.prepaint = elapsed;
        }
    }

    /// Fill the compute_layout sub-split of the prepaint phase of the
    /// current (last) frame-time entry (issue #76). Same pattern and
    /// stale-entry failure mode as [`Probe::record_prepaint_time`]
    /// (see [`Probe::record_request_layout_time`]); the borrow is
    /// scoped inside this call, never held across frames.
    fn record_compute_layout_time(&self, elapsed: Duration) {
        if !self.record_frame_times.get() {
            return;
        }
        if let Some(entry) = self.frame_times.borrow_mut().last_mut() {
            entry.compute_layout = elapsed;
        }
    }

    /// Fill the paint phase of the current (last) frame-time entry
    /// (issue #78). See [`Probe::record_request_layout_time`].
    fn record_paint_time(&self, elapsed: Duration) {
        if !self.record_frame_times.get() {
            return;
        }
        if let Some(entry) = self.frame_times.borrow_mut().last_mut() {
            entry.paint = elapsed;
        }
    }
}

// ------------------------------------------------------------------
// The live frame-time probe (issue #80 production profiling HUD)
// ------------------------------------------------------------------

/// Maximum number of COMPLETED frame records the live probe retains.
///
/// Bounded so the profiling HUD can never grow memory without limit:
/// at 120 entries x ~56 bytes per [`LiveFrameTimes`] the ring stays
/// under 7 KB for the whole profiling session.
const LIVE_PROBE_CAPACITY: usize = 120;

/// Wall-clock gap threshold (issue #80 review P2b). A frame interval
/// above this is treated as a GAP — spans where the board render does
/// not run (home screen, no-board fallbacks, window occlusion, window
/// drags) — and excluded from the interval statistic. The phases of
/// the surrounding frames remain valid CPU measurements and stay in
/// the ring; only the misleading wall interval is dropped.
pub(crate) const LIVE_PROBE_GAP_THRESHOLD: Duration = Duration::from_millis(250);

/// One COMPLETED frame record in the live probe ring (issue #80): the
/// #78/#76 phase split plus the wall frame interval.
///
/// `phases.total` is NOT used by the live probe — production has no
/// `render_frame` wrapper to time around (that is the #78 harness's
/// mechanism). The wall quantity is [`LiveFrameTimes::frame_interval`]
/// instead, and the CPU quantity is the derived
/// [`LiveFrameTimes::cpu_work`]. The two are displayed under honest,
/// separate labels in the HUD (issue #80 review P2a): the interval is
/// the display frame period (~16.7 ms at 60 Hz plus pacing), NOT CPU
/// work.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LiveFrameTimes {
    /// Phase times of this frame. `compute_layout` is the #76
    /// sub-split of `prepaint` (not additive); `total` is unused here.
    pub phases: FramePhaseTimes,
    /// Wall delta between this frame's render start and the NEXT
    /// frame's render start — the display frame interval, not CPU
    /// work. `None` when the delta exceeded
    /// [`LIVE_PROBE_GAP_THRESHOLD`] (a gap; see there).
    pub frame_interval: Option<Duration>,
}

impl LiveFrameTimes {
    /// CPU work of the frame: the sum of the measured phases (build +
    /// request_layout + prepaint + paint). `compute_layout` is a
    /// sub-split of `prepaint` and is NOT added. Derived on read.
    pub(crate) fn cpu_work(&self) -> Duration {
        self.phases.build + self.phases.request_layout + self.phases.prepaint + self.phases.paint
    }
}

/// The in-flight (not yet completed) frame record. Kept SEPARATE from
/// the ring (issue #80 review P1): the board render opens it, the
/// element phases fill it only AFTER that render returns (GPUI runs
/// the canvas element's request_layout/prepaint/paint later in the
/// same frame), so reading it from the HUD mid-render would show
/// zeroed phases. Only completed entries ever enter the ring.
#[derive(Debug)]
struct InFlightFrame {
    times: LiveFrameTimes,
    /// Instant of this frame's `begin_frame_time` call; the frame
    /// interval is measured when the NEXT begin closes this entry.
    started: Instant,
}

/// Lightweight production frame-time probe for the issue #80 runtime
/// profiling HUD. Deliberately SEPARATE from the test [`Probe`]: the
/// full Probe's observation vectors (hitboxes, screen_rects,
/// paint_order, painted_glyphs, ...) fill on probe PRESENCE, not on the
/// record flag, so attaching it in production would bloat memory. This
/// probe holds only a bounded ring of completed [`LiveFrameTimes`]
/// records plus one in-flight entry.
///
/// Same deliberate no-cfg-gate decision as [`Probe`]: the struct is
/// compiled into all gui builds so the instrumented code paths stay
/// identical between test and production. Every clock read is guarded
/// on [`LiveFrameProbe::is_enabled`] AND the probe's presence on the
/// canvas element, so a disabled or unattached probe executes ZERO
/// clock reads. The view owns the `Rc` and lends it into the canvas
/// element each render through [`CustomCanvas::with_live_probe`] — the
/// same pattern as the shaping cache.
///
/// CPU-side only: the phases cover the synchronous CPU frame work
/// (build, request_layout, prepaint incl. compute_layout, paint
/// emission). GPU rasterization, compositing and present are NOT
/// visible here — Instruments remains needed for that half.
#[derive(Debug, Default)]
pub struct LiveFrameProbe {
    /// Bounded ring of COMPLETED frames only, oldest first. The
    /// in-flight frame is never in here (see [`InFlightFrame`]).
    frames: RefCell<std::collections::VecDeque<LiveFrameTimes>>,
    /// The frame currently being recorded: opened by
    /// [`LiveFrameProbe::begin_frame_time`] during the board render,
    /// filled by the element phases later in the same frame, closed
    /// (pushed into the ring) by the NEXT `begin_frame_time` call.
    in_flight: RefCell<Option<InFlightFrame>>,
    /// Recording switch. When false — the default, and always when the
    /// canvas holds no live probe — every recording site is inert and
    /// executes zero clock reads.
    enabled: Cell<bool>,
}

impl LiveFrameProbe {
    /// Create a disabled, empty live probe.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Whether recording is enabled. Every clock-read site guards on
    /// this flag plus the probe's presence on the element.
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled.get()
    }

    /// Enable or disable recording. On any transition the ring and the
    /// in-flight entry are cleared, so a re-enabled session starts
    /// fresh: no stale entries in the HUD statistics. Gap handling
    /// ([`LIVE_PROBE_GAP_THRESHOLD`]) additionally covers spans where
    /// the board render does not run while enabled (home screen,
    /// occlusion), so no outlier interval pollutes the statistics
    /// through any path.
    pub(crate) fn set_enabled(&self, enabled: bool) {
        if self.enabled.replace(enabled) != enabled {
            self.frames.borrow_mut().clear();
            *self.in_flight.borrow_mut() = None;
        }
    }

    /// Record one frame boundary with the measured build-phase
    /// duration (issue #80). Called once per frame from the production
    /// board render while profiling is enabled.
    ///
    /// Entry ownership (issue #80 review P1 — documented because it is
    /// easy to get wrong): this call CLOSES the previous frame's entry
    /// and OPENS this frame's. The closed entry owns the PREVIOUS
    /// frame's build (captured at that frame's begin) and phases
    /// (filled during that frame, after its render returned); the
    /// interval measured now (this begin minus the previous begin) is
    /// that previous frame's wall period. The newly opened in-flight
    /// entry owns THIS frame's build and will be filled by this
    /// frame's element phases and closed by the next begin. Each ring
    /// entry therefore describes exactly one complete frame.
    ///
    /// Inert unless enabled. The borrows are dropped within this call —
    /// never held across frames.
    pub(crate) fn begin_frame_time(&self, build: Duration) {
        if !self.enabled.get() {
            return;
        }
        let now = Instant::now();
        // Close the previous frame (if any): it is complete now — its
        // element phases were filled after its own render returned.
        if let Some(previous) = self.in_flight.borrow_mut().take() {
            let interval = now.saturating_duration_since(previous.started);
            let mut times = previous.times;
            // Gap rule (review P2b): intervals above the threshold are
            // excluded from the interval statistic.
            times.frame_interval = (interval <= LIVE_PROBE_GAP_THRESHOLD).then_some(interval);
            let mut frames = self.frames.borrow_mut();
            if frames.len() >= LIVE_PROBE_CAPACITY {
                frames.pop_front();
            }
            frames.push_back(times);
        }
        // Open this frame's in-flight entry with its build phase; the
        // element methods fill the remaining phases after this render
        // returns, later in the same frame.
        *self.in_flight.borrow_mut() = Some(InFlightFrame {
            times: LiveFrameTimes {
                phases: FramePhaseTimes {
                    build,
                    ..FramePhaseTimes::default()
                },
                frame_interval: None,
            },
            started: now,
        });
    }

    /// Fill the request_layout phase of the in-flight entry.
    /// Inert unless enabled. See [`LiveFrameProbe::begin_frame_time`]
    /// for the entry-ownership invariant; a phase recorded with no
    /// in-flight entry is dropped (cannot happen by construction: the
    /// board render that builds the canvas always opens the entry
    /// first in the same frame).
    fn record_request_layout_time(&self, elapsed: Duration) {
        if !self.enabled.get() {
            return;
        }
        if let Some(in_flight) = self.in_flight.borrow_mut().as_mut() {
            in_flight.times.phases.request_layout = elapsed;
        }
    }

    /// Fill the prepaint phase of the in-flight entry.
    /// Inert unless enabled. See [`LiveFrameProbe::record_request_layout_time`].
    fn record_prepaint_time(&self, elapsed: Duration) {
        if !self.enabled.get() {
            return;
        }
        if let Some(in_flight) = self.in_flight.borrow_mut().as_mut() {
            in_flight.times.phases.prepaint = elapsed;
        }
    }

    /// Fill the compute_layout sub-split of the prepaint phase of the
    /// in-flight entry (issue #76 split, surfaced by the #80 HUD).
    /// Inert unless enabled. See [`LiveFrameProbe::record_request_layout_time`].
    fn record_compute_layout_time(&self, elapsed: Duration) {
        if !self.enabled.get() {
            return;
        }
        if let Some(in_flight) = self.in_flight.borrow_mut().as_mut() {
            in_flight.times.phases.compute_layout = elapsed;
        }
    }

    /// Fill the paint phase of the in-flight entry.
    /// Inert unless enabled. See [`LiveFrameProbe::record_request_layout_time`].
    fn record_paint_time(&self, elapsed: Duration) {
        if !self.enabled.get() {
            return;
        }
        if let Some(in_flight) = self.in_flight.borrow_mut().as_mut() {
            in_flight.times.phases.paint = elapsed;
        }
    }

    /// Copy the COMPLETED entries out (oldest first). The in-flight
    /// entry is never included (review P1). The borrow is dropped
    /// within this call — never held across frames.
    pub(crate) fn snapshot(&self) -> Vec<LiveFrameTimes> {
        self.frames.borrow().iter().copied().collect()
    }

    /// Per-phase median over the most recent `window` COMPLETED
    /// entries (the HUD's "median of last 30"; review P1: the
    /// in-flight entry is excluded, so a zeroed partial entry never
    /// pollutes the median). The returned `frame_interval` is the
    /// median over the non-gap intervals in the window (`None` when
    /// all are gaps). Returns `None` when the ring is empty or
    /// `window` is zero (review P3 — never panics). Even counts take
    /// the upper of the two middle values (index `len / 2` after
    /// sorting) — documented so the HUD numbers are reproducible.
    pub(crate) fn median_times(&self, window: usize) -> Option<LiveFrameTimes> {
        let frames = self.frames.borrow();
        let skip = frames.len().saturating_sub(window);
        let recent: Vec<LiveFrameTimes> = frames.iter().skip(skip).copied().collect();
        if recent.is_empty() {
            return None;
        }
        let phase = |select: fn(&FramePhaseTimes) -> Duration| {
            median_duration(
                &recent
                    .iter()
                    .map(|frame| select(&frame.phases))
                    .collect::<Vec<_>>(),
            )
            .expect("recent is non-empty")
        };
        Some(LiveFrameTimes {
            phases: FramePhaseTimes {
                build: phase(|phases| phases.build),
                request_layout: phase(|phases| phases.request_layout),
                prepaint: phase(|phases| phases.prepaint),
                compute_layout: phase(|phases| phases.compute_layout),
                paint: phase(|phases| phases.paint),
                // Unused by the live probe (see LiveFrameTimes).
                total: Duration::ZERO,
            },
            frame_interval: median_duration(
                &recent
                    .iter()
                    .filter_map(|frame| frame.frame_interval)
                    .collect::<Vec<_>>(),
            ),
        })
    }
}

/// Median of a duration sample: the value at index `len / 2` after
/// sorting (upper median for even counts). `None` on an empty sample
/// (issue #80 review P3 — callers must not panic on empty input).
fn median_duration(sample: &[Duration]) -> Option<Duration> {
    if sample.is_empty() {
        return None;
    }
    let mut sorted = sample.to_vec();
    sorted.sort_unstable();
    Some(sorted[sorted.len() / 2])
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
    /// Optional issue #80 live frame-time probe (production profiling
    /// HUD). Deliberately separate from the test [`Probe`]: the full
    /// Probe's observation vectors fill on presence alone, so attaching
    /// it in production would bloat memory; this probe holds only a
    /// bounded ring of frame-time records. `None` in every build unless
    /// the profiling overlay is enabled.
    live_probe: Option<Rc<LiveFrameProbe>>,
    /// Shared prepaint sequence counter for owner hitboxes (item 5).
    /// The production hook passes the view's counter
    /// (`with_owner_counter`) so custom scrollers allocate sequences in
    /// the same order space as the board's native [`OwnerHitbox`];
    /// [`CustomCanvas::new`] creates a standalone counter for tests.
    owner_counter: Rc<Cell<u64>>,
    /// Shared shaping cache (issue #61). The production hook passes the
    /// view-owned cache (`with_shaping_cache`) so shaping survives across
    /// frames — the element itself is rebuilt every render;
    /// [`CustomCanvas::new`] creates a standalone cache for tests.
    shaping_cache: Rc<RefCell<ShapingCache>>,
    /// Issue #59 node-level viewport culling switch. `true` everywhere in
    /// production; window tests toggle it off to measure before/after
    /// (`set_node_culling`). When `false` the cull decision is skipped
    /// entirely and every node prepaints/paints as before issue #59.
    node_culling: bool,
    /// Issue #83: shared sink for placement screen rects published at
    /// prepaint. Each entry is `(placement_id, screen_bounds)` in window
    /// coordinates, in paint order (later = topmost). The view clears
    /// the sink at render time and hit-tests clicks against it — the
    /// same pattern as the player-button hit sink. `None` in tests that
    /// do not need click-to-select.
    selection_hits: Option<Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>>,
    /// Issue #83: the `(placement_id, placement_box_path)` pairs to
    /// look up in the prepaint screen rects. Computed at render time
    /// from the generation, board path and placement ids.
    selection_paths: Vec<(String, String)>,
    /// Issue #84: the node path of the selected placement box (e.g.
    /// `{id_prefix}/placement`). When set, the paint pass draws a
    /// highlight border around that node's screen rect — inside the
    /// canvas engine, where the coordinate system is exact, instead of
    /// the fragile window-coordinate conversion in the view layer.
    selected_path: Option<String>,
    /// Issue #33: the selected IR node inside a placement, as
    /// `(placement_box_path, raw_node_path)`. Raw node paths repeat
    /// across placements of the same frame, so the paint pass matches
    /// hierarchically: the node path only counts inside the subtree of
    /// the placement box node. When set, a 2px highlight border is
    /// drawn around the node's screen rect — no resize handles, those
    /// belong to placement selections.
    selected_node: Option<(String, String)>,
    /// Issue #84: the highlight border color (the theme's ring token).
    highlight_color: Option<Hsla>,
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
            live_probe: None,
            owner_counter: Rc::new(Cell::new(0)),
            shaping_cache: Rc::new(RefCell::new(ShapingCache::new())),
            node_culling: true,
            selection_hits: None,
            selection_paths: Vec::new(),
            selected_path: None,
            selected_node: None,
            highlight_color: None,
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

    /// Share the view-owned shaping cache (issue #61, production hook
    /// only): the cache must survive across frames, but the canvas element
    /// is rebuilt every render, so the view owns the `Rc` and lends it
    /// here — the same pattern as [`CustomCanvas::with_owner_counter`].
    pub(crate) fn with_shaping_cache(mut self, cache: Rc<RefCell<ShapingCache>>) -> Self {
        self.shaping_cache = cache;
        self
    }

    /// Attach the issue #80 live frame-time probe (production hook,
    /// NOT driver-gated — the profiling HUD attaches it in production
    /// builds, unlike [`CustomCanvas::with_probe`]). The view owns the
    /// `Rc` and lends it here each render while profiling is enabled —
    /// the same pattern as [`CustomCanvas::with_shaping_cache`].
    pub(crate) fn with_live_probe(mut self, probe: Rc<LiveFrameProbe>) -> Self {
        self.live_probe = Some(probe);
        self
    }

    /// Share the view-owned selection hit sink (issue #83, production
    /// hook): the view owns the `Rc` and lends it here each render so
    /// the click handler can hit-test screen coordinates against
    /// placement screen rects — the same pattern as
    /// [`CustomCanvas::with_shaping_cache`]. `paths` maps each placement
    /// id to its placement-box node path (the `{id_prefix}/placement`
    /// key the prepaint screen rects are collected under).
    pub(crate) fn with_selection_hits(
        mut self,
        sink: Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>,
        paths: Vec<(String, String)>,
    ) -> Self {
        self.selection_hits = Some(sink);
        self.selection_paths = paths;
        self
    }

    /// Issue #84: set the selected placement box path and highlight
    /// color. The paint pass draws a 2px screen-space highlight border
    /// around the matching node's screen rect — inside the canvas
    /// engine, where screen coordinates are exact.
    pub(crate) fn with_selected_path(mut self, path: Option<String>, color: Hsla) -> Self {
        self.selected_path = path;
        self.highlight_color = Some(color);
        self
    }

    /// Issue #33: set the selected IR node target — the placement box
    /// path plus the raw node path inside that placement's frame — and
    /// the highlight color. The paint pass draws a 2px screen-space
    /// border around the node's screen rect, matched hierarchically
    /// inside the placement subtree (raw node paths repeat across
    /// placements of the same frame).
    pub(crate) fn with_selected_node(
        mut self,
        placement_box_path: String,
        node_path: String,
        color: Hsla,
    ) -> Self {
        self.selected_node = Some((placement_box_path, node_path));
        self.highlight_color = Some(color);
        self
    }

    /// Attach a test observation probe (window tests only, hence the
    /// `driver` gate: only the driver-gated `window_tests` submodule
    /// constructs a [`Probe`]).
    #[cfg(all(test, feature = "driver"))]
    pub fn with_probe(mut self, probe: Rc<Probe>) -> Self {
        self.probe = Some(probe);
        self
    }

    /// Set the zoom scale (the logical tree is unchanged; window tests only).
    #[cfg(all(test, feature = "driver"))]
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// Enable/disable issue-#59 node-level viewport culling (window tests
    /// only): the before/after measurement sweeps toggle it to compare
    /// per-frame work with and without culling on the same content.
    #[cfg(all(test, feature = "driver"))]
    pub fn set_node_culling(&mut self, enabled: bool) {
        self.node_culling = enabled;
    }

    /// Set the unscaled logical content size (window tests only; used to
    /// simulate a viewport resize so width-derived layout — adaptive grid
    /// auto-fit — re-resolves against the new width).
    #[cfg(all(test, feature = "driver"))]
    pub fn set_logical_size(&mut self, logical_size: Size<Pixels>) {
        self.logical_size = logical_size;
    }

    /// Replace the logical content tree (window tests only; used to verify
    /// measure-key invalidation when text inputs change).
    #[cfg(all(test, feature = "driver"))]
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
    /// Issue #59 node culling: whether this node is a scroller or has a
    /// scroller descendant. Computed bottom-up in `build_logical_tree`.
    /// Subtrees with a scroller are EXCLUDED from culling: culling them
    /// would skip the scrollers' retained-state duties (router hitbox
    /// registration, metrics publish, handle re-clamp, native scrollbar
    /// phase symmetry) and leave stale routable hitboxes.
    subtree_has_scroller: bool,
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
    /// An image leaf (issue #36): paints through `Window::paint_image`
    /// with the object-fit geometry resolved against the laid-out bounds.
    Image(ImageSpec),
    /// Pure layout scaffolding (grid row/cell and stack placement
    /// wrappers): participates in layout only — no quad, no hitbox, no
    /// content mask — matching production's plain wrapper Divs.
    Group,
    /// Paint-only screen-space chrome (the rect-only label chip and the
    /// issue-#41 frame title overlay): the zero-size absolute LayoutId
    /// satisfies the tree structure only; prepaint/paint derive the rect
    /// from screen-space inputs (the parent's screen rect for the chip,
    /// the plan's logical anchor mapped through the standard mapping for
    /// the title) plus constant screen-space metrics resolved from rem
    /// ratios.
    Chrome(ProtoChrome),
}

#[derive(Clone)]
struct TextSpec {
    content: SharedString,
    a11y_key: String,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
    font: Font,
    /// Wrapping mode; `nowrap` reshapes at prepaint without a wrap width.
    wrap: TextWrap,
}

/// The paint-time image data of an image leaf (issue #36), carried from
/// [`ProtoImage`] through the logical tree into the paint node.
#[derive(Clone)]
struct ImageSpec {
    image: std::sync::Arc<gpui_kit::RenderImage>,
    image_size: (f32, f32),
    source: (f32, f32, f32, f32),
    fit: crate::primitives::ObjectFit,
    position: Option<(f32, f32)>,
    radius: f32,
}

/// State carried from request_layout to prepaint.
pub struct RequestState {
    /// Root of the scale-free logical tree (layout computed in prepaint).
    logical_root: LayoutId,
    tree: LogicalNode,
}

/// A paint-ready node in tree order: screen rect, paint data and (for
/// text) the shaped lines at the resolved logical font metrics plus
/// screen origin. Lines include explicit newlines and automatic wraps
/// at the final logical width. The lines are `Rc`-shared with the
/// shaping cache (issue #61) — `WrappedLine` is not `Clone`, so the
/// cache lends the same shaped lines to every frame's paint nodes
/// instead of copying them.
struct PaintNode {
    path: String,
    screen: Bounds<Pixels>,
    paint: NodePaint,
    shaped: Option<(Rc<Vec<gpui_kit::WrappedLine>>, Point<Pixels>)>,
    /// The native scrollbar element, moved from the [`LogicalNode`] at
    /// prepaint and painted after the children, before the logical
    /// border (item 5).
    scrollbar: Option<AnyElement>,
    children: Vec<PaintNode>,
    /// Issue #59 node culling: set at prepaint when the node's subtree
    /// was culled (no hitbox, no probe records, no children walked).
    /// `paint_tree` early-returns on it — the decision is made ONCE at
    /// prepaint (where layout bounds exist) and replayed at paint; the
    /// mask structure is identical across both phases, so recomputing
    /// at paint could only diverge.
    culled: bool,
}

/// One visible text-like node collected for the synthetic a11y subtree.
#[derive(Debug, Clone)]
struct A11yLabel {
    key: String,
    value: SharedString,
    /// Screen bounds intersected with the active content mask.
    visible: Bounds<Pixels>,
}

/// State carried from prepaint to paint.
pub struct PrepaintState {
    tree: PaintNode,
    a11y_labels: Vec<A11yLabel>,
    /// Display scale captured because the synthetic-children callback has
    /// no Window. This is distinct from the canvas zoom.
    a11y_scale_factor: f32,
}

/// Construct one AccessKit label with physical-pixel bounds, mirroring
/// GPUI core's real-element bounds conversion (element.rs:431-439).
fn synthetic_label_node(
    value: &str,
    visible: Bounds<Pixels>,
    scale_factor: f32,
) -> gpui_kit::accesskit::Node {
    let mut node = gpui_kit::accesskit::Node::new(gpui_kit::Role::Label);
    node.set_value(value);
    node.set_bounds(gpui_kit::accesskit::Rect {
        x0: (visible.origin.x.as_f32() * scale_factor) as f64,
        y0: (visible.origin.y.as_f32() * scale_factor) as f64,
        x1: ((visible.origin.x.as_f32() + visible.size.width.as_f32()) * scale_factor) as f64,
        y1: ((visible.origin.y.as_f32() + visible.size.height.as_f32()) * scale_factor) as f64,
    });
    node
}

/// Key for text measurement. Deliberately EXCLUDES the canvas zoom:
/// while the key is unchanged, `request_keyed_measured_layout` reuses
/// the previously measured size without calling the measure closure.
/// Known dimensions and available space are supplied by the layout
/// engine and therefore are not key fields; the measure closure derives
/// wrap width from them on every sizing pass. Resolved rem metrics and
/// display scale are included because they change shaping or snapping.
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
    /// Resolved logical font metrics. Label-default rem ratios are
    /// resolved before key construction, so rem changes invalidate the
    /// measurement while canvas-zoom-only changes do not.
    font_size: f32,
    line_height: f32,
    /// Display scale affects pixel snapping and glyph shaping. This is
    /// distinct from the canvas zoom, which remains excluded.
    scale_factor: f32,
    font: Font,
    /// The wrapping mode changes the measured size for the same content
    /// and width, so it is a key field.
    wrap: TextWrap,
}

/// Canonical f32 bits for cache keys: `-0.0` and `0.0` must hash equal
/// (wrap widths are clamped at 0 and can arrive as either), and NaN
/// never appears in these metrics.
fn canonical_f32_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0f32.to_bits()
    } else {
        value.to_bits()
    }
}

/// Key for the shaping cache (issue #61). VERIFIED SHAPING-SIZE ANSWER
/// (empirical, driver sweep test
/// `shaping_cache_zoom_and_pan_sweeps_eliminate_repeat_shaping`): NONE of
/// the five production `shape_text` call sites shapes at a canvas-zoom-
/// scaled size —
///
/// - the measure closure (request_layout) and the prepaint text arm shape
///   at the resolved LOGICAL font size (`resolve_text_metric` is
///   scale-free) against logical wrap widths;
/// - the label chip, frame title and player-button glyph shape at
///   constant rem-ratio screen metrics (`font_size_rem * window.rem_size()`,
///   no zoom multiplication anywhere in their plan construction).
///
/// The ONLY zoom-dependent shaping input in the engine is the label
/// chip's wrap width (derived from the parent's SCREEN rect), and wrap
/// width is a key field — so the canvas zoom scale itself is deliberately
/// NOT a key field and zoom-only frames hit the cache (measured: per-frame
/// `shape_text` calls drop from 1018 to 0 on the catalog zoom sweep).
/// The DISPLAY scale factor IS a key field, matching [`TextKey`]: display
/// scale affects pixel snapping and glyph shaping, so a window moved
/// between monitors must not be served stale shaping; it is constant
/// during zoom/pan sweeps.
///
/// Deliberately EXCLUDED fields, with reasons:
/// - `color`: paint applies color at paint time (`paint_text_lines`
///   takes it as a parameter) and no consumer reads the `WrappedLine`
///   decoration runs, so color cannot change the shaped glyphs. If a
///   future consumer needs per-run decorations, add color to this key.
/// - `line_height`: every call site passes `line_clamp: None` and applies
///   line height afterwards via `WrappedLine::size`, so it is not a
///   shaping input.
/// - canvas zoom scale: see the verification above.
///
/// Known limitation (same as [`TextKey`]): gpui's `font_generation()` is
/// `pub(crate)` (text_system.rs:757), so loading new fonts mid-session
/// cannot invalidate entries; the internal line-layout cache
/// self-invalidates but a cached `WrappedLine` vec could go stale, the
/// same edge production solves with its own generation counter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ShapeKey {
    /// The content itself is the invalidation: content changes (arriving
    /// via the live bridge's `content_revision`) produce a different key,
    /// so stale shaping is never served and no explicit invalidation pass
    /// exists.
    content: SharedString,
    /// The whole `Font` (family/weight/style/features/fallbacks): any of
    /// them can change the shaped result.
    font: Font,
    font_size_bits: u32,
    /// `None` for `nowrap`/single-line sites, `Some(bits)` otherwise.
    wrap_width_bits: Option<u32>,
    /// Display scale factor (NOT the canvas zoom — see the doc above).
    scale_factor_bits: u32,
}

/// One shaping-cache entry: the shaped lines plus the LRU timestamp.
struct ShapingEntry {
    lines: Rc<Vec<gpui_kit::WrappedLine>>,
    last_used: u64,
}

/// Size-bounded LRU cache of shaped text lines (issue #61). Before this
/// cache, `shape_text` ran for every text site at every prepaint —
/// measured 1018 invocations per frame on `examples/component_catalog_proto`
/// (steady, zoom and pan frames alike); with the cache, zoom-only and
/// pan-only frames perform ZERO invocations (all hits).
///
/// BOUND JUSTIFICATION (`SHAPING_CACHE_BOUND = 2048`): the catalog example
/// declares 490 nodes and expands to ~509 text-shaping sites per placement
/// (measured: 1018 sites per frame over the board's two placements, which
/// mount the same frame at identical sizes and therefore SHARE entries);
/// the distinct-key working set of that board is ~509 keys. 2048 is ~4x
/// that working set, so the whole board stays resident across pan/zoom
/// frames while growth from wrap-width churn (window resizes, zoom steps
/// on boards with unresolved label chips, content edits) is capped. Each
/// entry holds an `Rc<Vec<WrappedLine>>` whose glyph layouts are
/// `Arc`-shared with gpui's internal line-layout cache, so resident memory
/// is bounded by the bound times the average shaped-line size.
///
/// The cache is view-owned and shared into the canvas by `Rc` (the
/// [`CustomCanvas::with_shaping_cache`] pattern, same as
/// [`CustomCanvas::with_owner_counter`]) because the element is rebuilt
/// every render while the cache must survive across frames.
pub(crate) struct ShapingCache {
    entries: std::collections::HashMap<ShapeKey, ShapingEntry>,
    tick: u64,
}

/// The cache bound; see the [`ShapingCache`] doc for the justification.
const SHAPING_CACHE_BOUND: usize = 2048;

impl ShapingCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: std::collections::HashMap::new(),
            tick: 0,
        }
    }

    /// Look up `key`, refreshing its recency on a hit (true LRU via
    /// timestamps; the eviction scan runs only when a FULL cache accepts
    /// a new key, never on the steady-state hit path).
    fn get(&mut self, key: &ShapeKey) -> Option<Rc<Vec<gpui_kit::WrappedLine>>> {
        self.tick += 1;
        match self.entries.get_mut(key) {
            Some(entry) => {
                entry.last_used = self.tick;
                Some(entry.lines.clone())
            }
            None => None,
        }
    }

    fn insert(&mut self, key: ShapeKey, lines: Rc<Vec<gpui_kit::WrappedLine>>) {
        self.tick += 1;
        if !self.entries.contains_key(&key) && self.entries.len() >= SHAPING_CACHE_BOUND {
            // Evict the least-recently-used entry. O(n) scan, but only on
            // insert-into-full — steady-state frames never pay it.
            if let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            {
                self.entries.remove(&victim);
            }
        }
        self.entries.insert(
            key,
            ShapingEntry {
                lines,
                last_used: self.tick,
            },
        );
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Shape one text run through the shaping cache (issue #61). On a hit the
/// cached lines are returned without calling `shape_text`; on a miss the
/// text is shaped exactly like the pre-cache call sites did (same run
/// construction, same total fallback: unshapeable text yields no lines,
/// never a panic) and the result is cached. The returned `Rc` is shared
/// with the cache, so the paint nodes borrow the same shaped lines the
/// cache retains — `WrappedLine` is not `Clone`, which is why the cache
/// stores and lends `Rc<Vec<WrappedLine>>` instead of copying.
#[allow(clippy::too_many_arguments)]
fn shape_cached(
    cache: &Rc<RefCell<ShapingCache>>,
    probe: Option<&Rc<Probe>>,
    window: &Window,
    content: &SharedString,
    font_size: Pixels,
    font: &Font,
    color: Hsla,
    wrap_width: Option<Pixels>,
) -> Rc<Vec<gpui_kit::WrappedLine>> {
    let key = ShapeKey {
        content: content.clone(),
        font: font.clone(),
        font_size_bits: canonical_f32_bits(font_size.as_f32()),
        wrap_width_bits: wrap_width.map(|width| canonical_f32_bits(width.as_f32())),
        scale_factor_bits: canonical_f32_bits(window.scale_factor()),
    };
    if let Some(lines) = cache.borrow_mut().get(&key) {
        if let Some(probe) = probe {
            probe.shape_cache_hits.set(probe.shape_cache_hits.get() + 1);
        }
        return lines;
    }
    if let Some(probe) = probe {
        probe.shape_count.set(probe.shape_count.get() + 1);
    }
    let run = TextRun {
        len: content.len(),
        font: font.clone(),
        color,
        ..Default::default()
    };
    let shaped = window
        .text_system()
        .shape_text(content.clone(), font_size, &[run], wrap_width, None)
        .unwrap_or_default();
    let lines: Rc<Vec<gpui_kit::WrappedLine>> = Rc::new(shaped.into_iter().collect());
    cache.borrow_mut().insert(key, lines.clone());
    lines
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

    fn a11y_role(&self) -> Option<gpui_kit::Role> {
        // A neutral board-owned parent is required for GPUI to invoke the
        // synthetic-children callback. The visible labels are flat leaves.
        Some(gpui_kit::Role::GenericContainer)
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut gpui_kit::A11ySubtreeBuilder,
    ) {
        for label in &prepaint.a11y_labels {
            let id = builder.synthetic_node_id(&label.key);
            let node = synthetic_label_node(
                label.value.as_str(),
                label.visible,
                prepaint.a11y_scale_factor,
            );
            builder.push_child(id, node);
        }
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        // Issue #78 frame-time harness: the clock read is guarded by
        // probe presence AND the record flag, so production (probe =
        // None) executes zero clock reads — per the Probe doc's
        // deliberate decision, the instrumentation is not cfg-gated.
        let frame_time_start = self
            .probe
            .as_ref()
            .filter(|probe| probe.record_frame_times.get())
            .map(|_| Instant::now());
        // Issue #80 live probe: parallel guard for the production
        // profiling HUD — same zero-clock-read guarantee (probe
        // presence AND enabled flag). By CONVENTION the two probes are
        // not attached together (tests attach the full Probe,
        // production the live probe); nothing enforces it — if both
        // were attached, both guard chains would read the clock,
        // which is harmless but doubles the reads.
        let live_frame_time_start = self
            .live_probe
            .as_ref()
            .filter(|probe| probe.is_enabled())
            .map(|_| Instant::now());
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
        if let (Some(probe), Some(start)) = (&self.probe, frame_time_start) {
            probe.record_request_layout_time(start.elapsed());
        }
        if let (Some(probe), Some(start)) = (&self.live_probe, live_frame_time_start) {
            probe.record_request_layout_time(start.elapsed());
        }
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
        // Issue #78 frame-time harness (guarded clock read, see
        // `request_layout`).
        let frame_time_start = self
            .probe
            .as_ref()
            .filter(|probe| probe.record_frame_times.get())
            .map(|_| Instant::now());
        // Issue #80 live probe (parallel guard, see `request_layout`).
        let live_frame_time_start = self
            .live_probe
            .as_ref()
            .filter(|probe| probe.is_enabled())
            .map(|_| Instant::now());
        if let Some(probe) = &self.probe {
            probe.text_metrics.borrow_mut().clear();
            probe.text_cull_extents.borrow_mut().clear();
            probe.a11y_labels.borrow_mut().clear();
        }
        // Compute the logical (unscaled) layout tree once per frame and
        // read back the logical bounds of every node.
        // Issue #76: sub-split clock for the compute_layout (taffy)
        // share of the prepaint phase — same guarded ordering as the
        // phase clocks (probe presence -> record flag -> Instant::now),
        // so production executes zero clock reads.
        let compute_layout_start = self
            .probe
            .as_ref()
            .filter(|probe| probe.record_frame_times.get())
            .map(|_| Instant::now());
        // Issue #80 live probe (parallel guard, see `request_layout`).
        let live_compute_layout_start = self
            .live_probe
            .as_ref()
            .filter(|probe| probe.is_enabled())
            .map(|_| Instant::now());
        window.compute_layout(
            request_layout.logical_root,
            size(
                AvailableSpace::Definite(self.logical_size.width),
                AvailableSpace::Definite(self.logical_size.height),
            ),
            cx,
        );
        if let (Some(probe), Some(start)) = (&self.probe, compute_layout_start) {
            probe.record_compute_layout_time(start.elapsed());
        }
        if let (Some(probe), Some(start)) = (&self.live_probe, live_compute_layout_start) {
            probe.record_compute_layout_time(start.elapsed());
        }
        let root_origin = window.layout_bounds(request_layout.logical_root).origin;
        let element_origin = bounds.origin;
        let scale = self.scale;

        let mut hitboxes = Vec::new();
        let mut logical_rects = Vec::new();
        let mut screen_rects = Vec::new();
        let mut a11y_labels = Vec::new();
        let a11y_scale_factor = window.scale_factor();
        // Clip everything to this element's (scaled) bounds. Per-box
        // masks nest inside (`with_content_mask` intersects with the
        // current mask, gpui window.rs:4972-4987), and every hitbox
        // captures the mask active at insertion (window.rs:6287-6294),
        // so hit-testing intersects hitbox bounds with ancestor clips
        // (window.rs:1188-1189). Hitboxes are inserted in tree order,
        // so reverse hit-test order gives later siblings priority.
        let mask = gpui_kit::ContentMask { bounds };
        let owner_counter = self.owner_counter.clone();
        let shaping_cache = self.shaping_cache.clone();
        let probe = self.probe.clone();
        let node_culling = self.node_culling;
        let tree = window.with_content_mask(Some(mask), |window| {
            // Issue #59 node culling: the cull window is the content mask
            // at the canvas ROOT — the element bounds intersected with
            // the ancestor masks (the board scroll viewport in
            // production, the window viewport by default). Everything
            // paints under masks nested inside this window, so a subtree
            // whose extent misses it is fully clipped today; culling
            // only removes that invisible work. Inner per-box clips are
            // deliberately NOT folded in (conservative: culls less).
            let cull_window = window.content_mask().bounds;
            prepaint_tree(
                &mut request_layout.tree,
                window,
                cx,
                root_origin,
                element_origin,
                scale,
                Point::default(),
                &owner_counter,
                &shaping_cache,
                probe.as_ref(),
                &mut a11y_labels,
                bounds,
                &mut hitboxes,
                &mut logical_rects,
                &mut screen_rects,
                cull_window,
                node_culling,
            )
        });

        // Issue #83: publish placement screen rects for click-to-select.
        // Look up each placement box path in the collected screen rects
        // and push `(placement_id, screen_bounds)` to the view-owned
        // sink, in board order (later = topmost for hit-testing).
        if let Some(sink) = &self.selection_hits {
            let mut hits = sink.borrow_mut();
            for (placement_id, path) in &self.selection_paths {
                if let Some((_, screen)) = screen_rects.iter().find(|(p, _)| p == path) {
                    hits.push((placement_id.clone(), *screen));
                }
            }
        }

        if let Some(probe) = &self.probe {
            *probe.hitboxes.borrow_mut() = hitboxes;
            *probe.screen_rects.borrow_mut() = screen_rects;
            *probe.logical_rects.borrow_mut() = logical_rects;
            *probe.a11y_labels.borrow_mut() = a11y_labels.clone();
        }
        if let (Some(probe), Some(start)) = (&self.probe, frame_time_start) {
            probe.record_prepaint_time(start.elapsed());
        }
        if let (Some(probe), Some(start)) = (&self.live_probe, live_frame_time_start) {
            probe.record_prepaint_time(start.elapsed());
        }

        PrepaintState {
            tree,
            a11y_labels,
            a11y_scale_factor,
        }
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
        // Issue #78 frame-time harness (guarded clock read, see
        // `request_layout`).
        let frame_time_start = self
            .probe
            .as_ref()
            .filter(|probe| probe.record_frame_times.get())
            .map(|_| Instant::now());
        // Issue #80 live probe (parallel guard, see `request_layout`).
        let live_frame_time_start = self
            .live_probe
            .as_ref()
            .filter(|probe| probe.is_enabled())
            .map(|_| Instant::now());
        let scale = self.scale;
        let probe = self.probe.clone();
        // Per-frame probe reset: paint vectors describe THIS frame only.
        if let Some(probe) = &probe {
            probe.paint_order.borrow_mut().clear();
            probe.paint_clips.borrow_mut().clear();
            probe.shadow_clips.borrow_mut().clear();
            probe.painted_borders.borrow_mut().clear();
            probe.glyph_count.set(0);
            probe.emoji_count.set(0);
            probe.painted_glyphs.borrow_mut().clear();
            probe.painted_images.borrow_mut().clear();
        }
        // Clip all emitted primitives to this element's (scaled) bounds;
        // per-box masks nest inside (with_content_mask intersects).
        let mask = gpui_kit::ContentMask { bounds };
        let selected_path = self.selected_path.clone();
        let selected_node = self.selected_node.clone();
        let highlight_color = self.highlight_color;
        let shaping_cache = self.shaping_cache.clone();
        window.with_content_mask(Some(mask), |window| {
            paint_tree(window, cx, &mut prepaint.tree, scale, &probe);
            // Issue #84: draw the selection highlight inside the canvas
            // engine, where screen coordinates are exact. Walk the
            // paint tree for the selected node and stroke a 2px
            // screen-space border around its bounds.
            if let (Some(path), Some(color)) = (&selected_path, highlight_color)
                && let Some(rect) =
                    draw_selection_highlight(window, &prepaint.tree, path, color, &probe)
            {
                // Issue #33(a): placement selections get the geometry
                // label too — child outlines and parent guides would
                // duplicate the frame border, so they stay
                // node-selection-only.
                let min_y = window.content_mask().bounds.origin.y.as_f32();
                draw_geometry_label(window, &shaping_cache, &probe, rect, scale, color, min_y);
            }
            // Issue #33: node-level selection overlay for sidebar node
            // selections — the 2px border around the node's own screen
            // rect (matched hierarchically inside the placement
            // subtree) plus (a) the geometry label, (b) the child
            // bounds outlines and (c) the dashed alignment guides to
            // the parent container.
            if let (Some((box_path, node_path)), Some(color)) = (&selected_node, highlight_color)
                && let Some(geometry) =
                    find_node_selection_geometry(&prepaint.tree, box_path, node_path)
            {
                draw_highlight_border(window, geometry.rect, color);
                if let Some(probe) = &probe {
                    probe.highlight_draws.set(probe.highlight_draws.get() + 1);
                    probe.last_highlight_rect.set(Some(geometry.rect));
                }
                draw_child_outlines(window, &geometry.child_rects, color, &probe);
                for guide in parent_guide_lines(geometry.rect, geometry.parent_rect) {
                    draw_dashed_guide(window, guide, color, &probe);
                }
                let min_y = window.content_mask().bounds.origin.y.as_f32();
                draw_geometry_label(
                    window,
                    &shaping_cache,
                    &probe,
                    geometry.rect,
                    scale,
                    color,
                    min_y,
                );
            }
        });
        if let (Some(probe), Some(start)) = (&probe, frame_time_start) {
            probe.record_paint_time(start.elapsed());
        }
        if let (Some(probe), Some(start)) = (&self.live_probe, live_frame_time_start) {
            probe.record_paint_time(start.elapsed());
        }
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
///
/// Issue #59 (node culling): this walk deliberately stays TOTAL — no
/// subtree is skipped at build time. Verified against what
/// `compute_layout` requires before deciding: (a) taffy flow layout
/// makes in-flow siblings' positions depend on each other, so dropping a
/// subtree would shift visible siblings; (b) hug sizing propagates child
/// sizes upward; (c) `prepaint_scroller` reads the DIRECT children's
/// layout bounds for the content union; (d) the cull decision itself
/// needs post-layout screen rects, which do not exist before
/// `compute_layout` runs on the whole tree. Placement-level culling
/// (phase 1) gets away with build-time skipping only because placement
/// boxes are absolutely positioned (out of flow). The only build-time
/// addition here is the bottom-up `subtree_has_scroller` flag the
/// prepaint cull decision consults.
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
            // Issue #59: scroller-free flag for node culling, bottom-up.
            let subtree_has_scroller =
                b.scroll.is_some() || children.iter().any(|c| c.subtree_has_scroller);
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
                    subtree_has_scroller,
                },
            )
        }
        ProtoNode::Text(t) => {
            let font_size = resolve_text_metric(t.font_size, t.font_size_rem, window);
            let line_height = window.pixel_snap(resolve_text_metric(
                t.line_height,
                t.line_height_rem,
                window,
            ));
            let key = TextKey {
                path: t.path.clone(),
                content: t.content.to_string(),
                font_size: font_size.as_f32(),
                line_height: line_height.as_f32(),
                scale_factor: window.scale_factor(),
                font: t.font.clone(),
                wrap: t.wrap,
            };
            let measure_probe = probe.clone();
            let content = t.content.clone();
            let color = t.color;
            let font = t.font.clone();
            let wrap = t.wrap;
            let layout_id = window.request_keyed_measured_layout(
                t.style.clone(),
                key,
                move |known, available, window, _cx| {
                    if let Some(probe) = &measure_probe {
                        probe.measure_count.set(probe.measure_count.get() + 1);
                        probe.shape_count.set(probe.shape_count.get() + 1);
                    }
                    let run = TextRun {
                        len: content.len(),
                        font: font.clone(),
                        color,
                        ..Default::default()
                    };
                    // Match production TextMeasure: normal white-space
                    // wraps at a known width or a definite available
                    // width. Explicit newlines remain intact, and text
                    // that fails to shape is measured as empty rather
                    // than panicking (gpui elements/text.rs:648-681,
                    // 755-773). `nowrap` (text.wrap) never passes a wrap
                    // width: the leaf measures its full unwrapped width,
                    // which the layout then reports to ancestor
                    // scrollers.
                    let wrap_width = if wrap == TextWrap::Nowrap {
                        None
                    } else {
                        known.width.or(match available.width {
                            AvailableSpace::Definite(width) => Some(width),
                            _ => None,
                        })
                    };
                    let lines = window
                        .text_system()
                        .shape_text(content.clone(), font_size, &[run], wrap_width, None)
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
                        a11y_key: t.a11y_key.clone(),
                        font_size,
                        line_height,
                        color: t.color,
                        font: t.font.clone(),
                        wrap: t.wrap,
                    }),
                    scrollbar: None,
                    children: Vec::new(),
                    subtree_has_scroller: false,
                },
            )
        }
        ProtoNode::Image(img) => {
            // Image leaves participate in layout through their style
            // alone (auto axes were resolved to the intrinsic source size
            // at conversion, mirroring gpui's img element); no measure
            // closure is needed. Like text leaves, they insert a hitbox
            // at prepaint and paint one primitive.
            let layout_id = window.request_layout(img.style.clone(), [], cx);
            (
                layout_id,
                LogicalNode {
                    path: img.path.clone(),
                    layout_id,
                    paint: NodePaint::Image(ImageSpec {
                        image: img.image.clone(),
                        image_size: img.image_size,
                        source: img.source,
                        fit: img.fit,
                        position: img.position,
                        radius: img.radius,
                    }),
                    scrollbar: None,
                    children: Vec::new(),
                    subtree_has_scroller: false,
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
            // Issue #59: scroller-free flag for node culling, bottom-up.
            let subtree_has_scroller = children.iter().any(|c| c.subtree_has_scroller);
            (
                layout_id,
                LogicalNode {
                    path: g.path.clone(),
                    layout_id,
                    paint: NodePaint::Group,
                    scrollbar: None,
                    children,
                    subtree_has_scroller,
                },
            )
        }
        ProtoNode::Chrome(c) => {
            // Zero-size absolute LayoutId: satisfies the tree structure
            // ONLY. The chrome prepaint/paint ignore logical metrics and
            // derive the rect from screen-space inputs — the parent's
            // SCREEN rect plus constant screen insets and rem metrics
            // for the label chip, the plan's logical anchor mapped
            // through the standard logical→screen mapping for the frame
            // title overlay (see `prepaint_chrome`). Absolute + zero size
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
                    subtree_has_scroller: false,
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
/// the borrow structure stays simple. `cull_window`/`node_culling` are
/// the issue-#59 node-culling inputs, threaded unchanged from the canvas
/// root (see [`prepaint_tree`]).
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
    shaping_cache: &Rc<RefCell<ShapingCache>>,
    probe: Option<&Rc<Probe>>,
    a11y_labels: &mut Vec<A11yLabel>,
    parent_screen: Bounds<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
    cull_window: Bounds<Pixels>,
    node_culling: bool,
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
                shaping_cache,
                probe,
                a11y_labels,
                parent_screen,
                hitboxes,
                logical_rects,
                screen_rects,
                cull_window,
                node_culling,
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
/// reverse hit-test), shape text at the logical font size (through the
/// issue-#61 shaping cache), then recurse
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
///
/// Issue #59 (node-level viewport culling): after the node's own
/// prepaint duties (hitbox, probe records, shaping) and the scroller
/// duties, the cull decision prunes the SUBTREE recursion — a culled
/// node returns a PaintNode flagged `culled` with no children, and
/// `paint_tree` early-returns on the flag, skipping the subtree's paint
/// commands. The culled node's OWN hitbox and probe records are kept:
/// they were computed for the decision, they are fully clipped by the
/// content mask today (hence inert for hit-testing), and keeping them
/// preserves the probe's observation contract and hitbox/rect index
/// alignment for every walked node. No stale hitbox can result: GPUI
/// hitboxes are per-frame, and the retained router hitboxes belong to
/// scrollers, which are never cull roots. `cull_window` is the
/// canvas-root content mask (see `CustomCanvas::prepaint`);
/// `node_culling` `false` disables the decision entirely (measurement
/// before-runs).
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
    shaping_cache: &Rc<RefCell<ShapingCache>>,
    probe: Option<&Rc<Probe>>,
    a11y_labels: &mut Vec<A11yLabel>,
    parent_screen: Bounds<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
    cull_window: Bounds<Pixels>,
    node_culling: bool,
) -> PaintNode {
    // Paint-only chrome derives its screen rect from screen-space
    // inputs — never from logical layout bounds (its zero-size absolute
    // LayoutId is structure only): the label chip from the PARENT's
    // screen rect plus constant screen-space metrics, the frame title
    // overlay (issue #41) from its stored logical anchor mapped through
    // the standard logical→screen mapping.
    //
    // INVARIANT: the label-chip arm does not apply `scroll_offset`
    // itself. Current chrome is placement-owned, and the `parent_screen`
    // it receives already carries every ancestor scroll offset through
    // the normal `map_rect_with_offset` mapping of the parent chain. The
    // frame-title arm DOES apply the received `scroll_offset` through
    // `map_point_with_offset`, so a title placed directly under a
    // scroller would track the scrolled content correctly.
    if let NodePaint::Chrome(chrome) = node.paint.clone() {
        return prepaint_chrome(
            node,
            &chrome,
            window,
            shaping_cache,
            probe,
            root_origin,
            element_origin,
            scale,
            scroll_offset,
            a11y_labels,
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
    // Scaled hitbox for pointer hit-testing. A scroller's own hitbox is
    // inserted inside its own border-inset overflow mask, exactly like
    // production's tracked-scroll Div (gpui div.rs:2477-2484); the border
    // ring therefore does not hit. Other per-node hitboxes are geometry
    // instrumentation for probes/tests and stay in the ancestor mask.
    // Scaffolding Groups insert NO hitbox: production's grid/stack
    // wrapper Divs are plain divs, which insert none without listeners,
    // cursor, scroll or focus (div.rs:2512-2537).
    if !matches!(node.paint, NodePaint::Group) {
        let own_scroll_mask = if scroll.is_some() {
            let inset = match &node.paint {
                NodePaint::Box { border, .. } => border_clip_inset(border.as_ref(), scale),
                _ => [0.0; 4],
            };
            Some(gpui_kit::ContentMask {
                bounds: inset_bounds(screen, inset),
            })
        } else {
            None
        };
        let hitbox = if let Some(mask) = own_scroll_mask {
            window.with_content_mask(Some(mask), |window| {
                window.insert_hitbox(screen, HitboxBehavior::Normal)
            })
        } else {
            window.insert_hitbox(screen, HitboxBehavior::Normal)
        };
        hitboxes.push(hitbox);
    }
    logical_rects.push((node.path.clone(), logical));
    screen_rects.push((node.path.clone(), screen));
    let shaped = match &node.paint {
        NodePaint::Text(spec) => {
            if window.is_a11y_active() && !spec.content.is_empty() {
                let visible = screen.intersect(&window.content_mask().bounds);
                if !visible.is_empty() {
                    a11y_labels.push(A11yLabel {
                        key: spec.a11y_key.clone(),
                        value: spec.content.clone(),
                        visible,
                    });
                }
            }
            // Reshape at the resolved logical metrics against the final
            // logical width for paint. Measurement uses known/definite
            // available width and may ceil/device-snap it; at fractional
            // widths this can reserve one more line than painting needs.
            // The final width is not narrower than the measurement wrap
            // width, so the residual is blank space, not overlapping
            // glyphs. Canvas-zoom-only changes leave both unchanged.
            // Unshapeable text yields no lines, never a panic.
            // `nowrap` (text.wrap) reshapes WITHOUT a wrap width: the
            // text paints one line per explicit newline even when an
            // explicit width made the laid-out box narrower than the
            // content — the glyphs overflow visibly instead of wrapping.
            // Issue #61: the shaping goes through the view-owned cache
            // (keyed on content/font/size/wrap/display-scale — see
            // [`ShapeKey`]); zoom-only and pan-only frames are all hits,
            // so `shape_text` itself runs only when a shaping input
            // actually changed.
            let wrap_width = if spec.wrap == TextWrap::Nowrap {
                None
            } else {
                Some(logical.size.width)
            };
            let lines = shape_cached(
                shaping_cache,
                probe,
                window,
                &spec.content,
                spec.font_size,
                &spec.font,
                spec.color,
                wrap_width,
            );
            if let Some(probe) = probe {
                let visual_line_count = lines
                    .iter()
                    .map(|line| line.wrap_boundaries.len() + 1)
                    .sum();
                probe.text_metrics.borrow_mut().push((
                    node.path.clone(),
                    spec.font_size.as_f32(),
                    spec.line_height.as_f32(),
                    visual_line_count,
                ));
            }
            let screen_origin = map_point_with_offset(
                logical.origin,
                root_origin,
                element_origin,
                scale,
                scroll_offset,
            );
            Some((lines, screen_origin))
        }
        NodePaint::Box { .. } | NodePaint::Group | NodePaint::Chrome(_) | NodePaint::Image(_) => {
            None
        }
    };
    // Issue #59: record the text cull extent for the probe (when one is
    // attached), so window tests can pin that every painted glyph origin
    // lies inside its node's extent — the over-estimate property culling
    // safety rests on.
    if let Some(probe) = probe
        && let NodePaint::Text(spec) = &node.paint
        && let Some((lines, _)) = &shaped
    {
        let (band_w, band_h) = text_glyph_band(lines, spec.line_height, scale);
        probe.text_cull_extents.borrow_mut().push((
            node.path.clone(),
            text_cull_extent(screen, band_w, band_h, spec.font_size, scale),
        ));
    }
    // Issue #59: the node-level cull decision. It is computed AFTER the
    // node's own prepaint duties (hitbox, probe records, shaping) so
    // those observations stay exactly as before culling existed, and
    // acted on at the recursion point below: a culled node keeps its own
    // hitbox and records (both fully clipped by the mask today, hence
    // inert) but its SUBTREE recursion is pruned and `paint_tree` skips
    // the subtree via the `culled` flag. A text leaf's extent includes
    // the shaped glyph band (`nowrap` content and over-long words paint
    // past a narrower laid-out box), which is why the decision needs the
    // shaped lines computed above.
    let culled = node_culling
        && node_culls(
            &node.paint,
            node.subtree_has_scroller,
            screen,
            shaped.as_ref(),
            scale,
            window.scale_factor(),
            cull_window,
        );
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
        NodePaint::Text(_) | NodePaint::Chrome(_) | NodePaint::Image(_) => ChildKind::Leaf,
    };
    // Issue #59: the cull early-out, BEFORE recursing. The node's own
    // duties above (router registration for scrollers — never culled —,
    // hitbox, probe records, shaping, metrics publish) all ran; only the
    // SUBTREE walk is pruned. The node's own hitbox and records stay:
    // they are fully clipped by the content mask today (the extent missed
    // the cull window), so hit-testing never reaches them and keeping
    // them preserves the probe's observation contract and its
    // hitbox/rect index alignment. No STALE hitbox can result: GPUI
    // hitboxes are per-frame, and the retained router hitboxes belong to
    // scrollers, which are never cull roots (subtree_has_scroller).
    // `paint_tree` replays the decision via the `culled` flag and skips
    // the subtree's paint commands (all fully clipped today).
    if culled {
        if let Some(probe) = probe {
            probe.culled_nodes.set(probe.culled_nodes.get() + 1);
        }
        return PaintNode {
            path: node.path.clone(),
            screen,
            paint: node.paint.clone(),
            shaped,
            // Culled nodes are scroller-free (subtree_has_scroller
            // excludes them), so no native scrollbar exists here and no
            // scrollbar phase is skipped.
            scrollbar: None,
            children: Vec::new(),
            culled: true,
        };
    }
    if let Some(probe) = probe {
        probe.prepainted_nodes.set(probe.prepainted_nodes.get() + 1);
    }
    let mut scrollbar = node.scrollbar.take();
    let children = match kind {
        ChildKind::Box { border, clip } => {
            // Clipped boxes: children are clipped to the border-inset
            // (padding) box, matching gpui's border-inset overflow mask
            // (style.rs:648-660), so overflowing or negatively-positioned
            // children cannot paint over or hold hit area over the
            // border. Non-clipping boxes (rect-only placements have no
            // overflow clip): recurse inside the CURRENT ancestor mask,
            // adding no mask of their own, so the label chip may overflow
            // the rect.
            if clip {
                let inset = border_clip_inset(border.as_ref(), scale);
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
                        shaping_cache,
                        probe,
                        a11y_labels,
                        screen,
                        hitboxes,
                        logical_rects,
                        screen_rects,
                        cull_window,
                        node_culling,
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
                    shaping_cache,
                    probe,
                    a11y_labels,
                    screen,
                    hitboxes,
                    logical_rects,
                    screen_rects,
                    cull_window,
                    node_culling,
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
            shaping_cache,
            probe,
            a11y_labels,
            screen,
            hitboxes,
            logical_rects,
            screen_rects,
            cull_window,
            node_culling,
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
        culled: false,
    }
}

#[allow(clippy::too_many_arguments)]
fn prepaint_chrome(
    node: &LogicalNode,
    chrome: &ProtoChrome,
    window: &mut Window,
    shaping_cache: &Rc<RefCell<ShapingCache>>,
    probe: Option<&Rc<Probe>>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
    a11y_labels: &mut Vec<A11yLabel>,
    parent_screen: Bounds<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> PaintNode {
    match &chrome.kind {
        ChromeKind::LabelChip(chip) => prepaint_label_chip(
            node,
            chrome,
            chip,
            window,
            shaping_cache,
            probe,
            a11y_labels,
            parent_screen,
            hitboxes,
            logical_rects,
            screen_rects,
        ),
        ChromeKind::FrameTitle(title) => prepaint_frame_title(
            node,
            chrome,
            title,
            window,
            shaping_cache,
            probe,
            root_origin,
            element_origin,
            scale,
            scroll_offset,
            a11y_labels,
            logical_rects,
            screen_rects,
        ),
        ChromeKind::PlayerButton(button) => prepaint_player_button(
            node,
            chrome,
            button,
            window,
            shaping_cache,
            probe,
            root_origin,
            element_origin,
            scale,
            scroll_offset,
            hitboxes,
            logical_rects,
            screen_rects,
        ),
    }
}

/// Prepaint the rect-only placement label chip: derive the chip rect
/// from the PARENT's screen rect plus constant screen-space insets and
/// rem metrics (item 4).
#[allow(clippy::too_many_arguments)]
fn prepaint_label_chip(
    node: &LogicalNode,
    chrome: &ProtoChrome,
    chip: &LabelChipPlan,
    window: &mut Window,
    shaping_cache: &Rc<RefCell<ShapingCache>>,
    probe: Option<&Rc<Probe>>,
    a11y_labels: &mut Vec<A11yLabel>,
    parent_screen: Bounds<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> PaintNode {
    let rem = window.rem_size().as_f32();
    let padding = px(chip.padding_rem * rem);
    let font_size = px(chip.font_size_rem * rem);
    let line_height = px(chip.line_height_rem * rem);
    // Production's rect-only chip is an in-flow block child: it stretches
    // to the placement's content width, while its height hugs the wrapped
    // Label. The parent screen rect includes the placement border box;
    // the constant (1, 1) anchor is the production border_1 inset.
    let chip_width =
        px((parent_screen.size.width.as_f32() - 2.0 * chrome.offset_screen.0).max(0.0));
    let wrap_width = px((chip_width.as_f32() - 2.0 * padding.as_f32()).max(0.0));
    // Shape once at the SCREEN font size against the chip's inner width,
    // matching production TextMeasure's definite available width. Same
    // total fallback as the text measure closure: unshapeable text yields
    // no lines and paints nothing, never a panic. WrappedLine::size
    // includes soft-wrap boundaries in its height.
    // Issue #61: through the shaping cache (see [`ShapeKey`] for the
    // verified shaping-size answer). The chip's wrap width derives from
    // the parent's SCREEN rect, so it — unlike every other shaping input
    // in the engine — does change on zoom steps; the key captures that,
    // so a zoomed chip re-shapes exactly when its wrap width changed.
    let lines = shape_cached(
        shaping_cache,
        probe,
        window,
        &chip.text,
        font_size,
        &chip.font,
        chip.text_color,
        Some(wrap_width),
    );
    let mut text_height = px(0.0);
    for line in lines.iter() {
        text_height += line.size(line_height).height;
    }
    // Chip rect: parent screen origin + constant screen offset, stretched
    // to the placement content width and sized vertically by the wrapped
    // text plus constant padding on every side.
    let origin = point(
        px(parent_screen.origin.x.as_f32() + chrome.offset_screen.0),
        px(parent_screen.origin.y.as_f32() + chrome.offset_screen.1),
    );
    let screen = Bounds {
        origin,
        size: size(
            chip_width,
            px(text_height.as_f32() + 2.0 * padding.as_f32()),
        ),
    };
    if window.is_a11y_active() && !chip.text.is_empty() {
        let visible = screen.intersect(&window.content_mask().bounds);
        if !visible.is_empty() {
            a11y_labels.push(A11yLabel {
                key: chrome.path.clone(),
                value: chip.text.clone(),
                visible,
            });
        }
    }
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
        shaped: Some((lines, text_origin)),
        scrollbar: None,
        children: Vec::new(),
        culled: false,
    }
}

/// Prepaint the frame title overlay (issue #41): map the placement's
/// logical top-left anchor to screen with the standard logical→screen
/// mapping (the same mapping the placement box itself uses, so the
/// title tracks the frame at every zoom and scroll offset), shape the
/// title once at the SCREEN font metrics, and derive the title rect
/// above the frame's top edge, left-aligned with the frame's left edge.
///
/// NON-INTERCEPTING: unlike the label chip, this arm inserts NO hitbox
/// (and registers no scroll owner — titles are not scrollers), so
/// pointer and scroll gestures in the title area hit exactly what they
/// would hit if the title were not painted: the board's own hitboxes.
#[allow(clippy::too_many_arguments)]
fn prepaint_frame_title(
    node: &LogicalNode,
    chrome: &ProtoChrome,
    title: &FrameTitlePlan,
    window: &mut Window,
    shaping_cache: &Rc<RefCell<ShapingCache>>,
    probe: Option<&Rc<Probe>>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
    a11y_labels: &mut Vec<A11yLabel>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> PaintNode {
    let rem = window.rem_size().as_f32();
    let font_size = px(title.font_size_rem * rem);
    let line_height = px(title.line_height_rem * rem);
    // Shape once at the SCREEN font size with no wrap width: a frame
    // title is a single line. Same total fallback as every other text
    // path: unshapeable text yields no lines and paints nothing, never
    // a panic. WrappedLine::size includes soft-wrap boundaries in its
    // height.
    // Issue #61: through the shaping cache; the title's metrics are
    // constant rem ratios, so every frame after the first is a hit.
    let lines = shape_cached(
        shaping_cache,
        probe,
        window,
        &title.text,
        font_size,
        &title.font,
        title.color,
        None,
    );
    let mut text_size: Size<Pixels> = Size::default();
    for line in lines.iter() {
        let line_size = line.size(line_height);
        text_size.height += line_size.height;
        text_size.width = text_size.width.max(line_size.width).ceil();
    }
    // The anchor is the placement's logical top-left, mapped with the
    // same logical→screen mapping the placement box itself uses.
    // `anchor_logical` is ROOT-RELATIVE (the shifted placement rect's
    // offset inside the content root), while `map_point_with_offset`
    // expects WINDOW-ABSOLUTE logical coordinates (what
    // `window.layout_bounds` returns for real nodes): add `root_origin`
    // first, so the mapping's root_origin subtraction cancels exactly
    // like it does for the placement box (issue #45).
    let anchor = map_point_with_offset(
        point(
            px(root_origin.x.as_f32() + title.anchor_logical.0),
            px(root_origin.y.as_f32() + title.anchor_logical.1),
        ),
        root_origin,
        element_origin,
        scale,
        scroll_offset,
    );
    // Title rect: bottom edge the constant screen gap above the frame's
    // top edge, left-aligned with the frame's left edge, hugging the
    // shaped text.
    let origin = point(
        anchor.x,
        px(anchor.y.as_f32() - TITLE_GAP_SCREEN - text_size.height.as_f32()),
    );
    let screen = Bounds {
        origin,
        size: text_size,
    };
    if window.is_a11y_active() && !title.text.is_empty() {
        let visible = screen.intersect(&window.content_mask().bounds);
        if !visible.is_empty() {
            a11y_labels.push(A11yLabel {
                key: chrome.path.clone(),
                value: title.text.clone(),
                visible,
            });
        }
    }
    // Probe rects: the logical rect is the zero-size absolute placeholder
    // LayoutId (structure only); the screen rect is the derived title
    // rect. NO hitbox is inserted (non-intercepting, see the doc above).
    logical_rects.push((node.path.clone(), window.layout_bounds(node.layout_id)));
    screen_rects.push((node.path.clone(), screen));
    // Text origin: the title rect origin (no padding — the title paints
    // glyphs only, no chip quad).
    PaintNode {
        path: node.path.clone(),
        screen,
        paint: node.paint.clone(),
        shaped: Some((lines, origin)),
        scrollbar: None,
        children: Vec::new(),
        culled: false,
    }
}

/// Prepaint one frame player button (issue #42, always visible since
/// issue #46): map the placement's logical top-left anchor to screen
/// with the standard logical→screen mapping (the same mapping the
/// placement box itself uses, so the button tracks the frame at every
/// zoom and scroll offset), derive the button's rect from the frame's
/// screen rect via the pure strip layout
/// ([`super::player::player_button_rects`]) — on the frame-title line
/// ABOVE the frame's top edge, right-aligned flush with the frame's
/// right edge —, insert a hitbox for the BUTTON ITSELF (the strip
/// background is not hit-tested), publish the rect into the plan's
/// `hits` sink for the view's click router, and shape the glyph once at
/// the SCREEN font size, centered in the button.
#[allow(clippy::too_many_arguments)]
fn prepaint_player_button(
    node: &LogicalNode,
    _chrome: &ProtoChrome,
    plan: &PlayerButtonPlan,
    window: &mut Window,
    shaping_cache: &Rc<RefCell<ShapingCache>>,
    probe: Option<&Rc<Probe>>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    scroll_offset: Point<Pixels>,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> PaintNode {
    let rem = window.rem_size().as_f32();
    let font_size = px(plan.font_size_rem * rem);
    let line_height = font_size;
    // The frame's screen rect: logical anchor mapped like the placement
    // box, size scaled (the strip layout is constant SCREEN px).
    // `anchor_logical` is ROOT-RELATIVE (the shifted placement rect's
    // offset inside the content root), while `map_point_with_offset`
    // expects WINDOW-ABSOLUTE logical coordinates (what
    // `window.layout_bounds` returns for real nodes): add `root_origin`
    // first, so the mapping's root_origin subtraction cancels exactly
    // like it does for the placement box (issue #45).
    let anchor = map_point_with_offset(
        point(
            px(root_origin.x.as_f32() + plan.anchor_logical.0),
            px(root_origin.y.as_f32() + plan.anchor_logical.1),
        ),
        root_origin,
        element_origin,
        scale,
        scroll_offset,
    );
    let frame_screen = (
        anchor.x.as_f32(),
        anchor.y.as_f32(),
        plan.frame_logical_size.0 * scale,
        plan.frame_logical_size.1 * scale,
    );
    // This button's rect from the shared pure strip layout (the single
    // source of truth for the strip geometry).
    let (_, rect) = super::player::player_button_rects(frame_screen)
        .into_iter()
        .find(|(button, _)| *button == plan.button)
        .unwrap_or((plan.button, (0.0, 0.0, 0.0, 0.0)));
    let screen = Bounds {
        origin: point(px(rect.0), px(rect.1)),
        size: size(px(rect.2), px(rect.3)),
    };
    // Hitbox for the button itself, in the CURRENT ancestor mask, so
    // hit-testing matches paint; published for the view's capture-phase
    // click router (which hit-tests the published rects directly).
    let hitbox = window.insert_hitbox(screen, HitboxBehavior::Normal);
    hitboxes.push(hitbox);
    plan.hits.borrow_mut().push(PlayerButtonHit {
        board_path: plan.board_path.clone(),
        placement_id: plan.placement_id.clone(),
        button: plan.button,
        rect,
    });
    // Probe rects: the logical rect is the zero-size absolute placeholder
    // LayoutId (structure only); the screen rect is the derived button
    // rect.
    logical_rects.push((node.path.clone(), window.layout_bounds(node.layout_id)));
    screen_rects.push((node.path.clone(), screen));
    // Shape the glyph once at the SCREEN font size with no wrap width
    // (a single glyph), then center it in the button rect. Same total
    // fallback as every other text path: unshapeable text yields no
    // lines and paints nothing, never a panic.
    // Issue #61: through the shaping cache; the glyph metrics are
    // constant rem ratios, so every frame after the first is a hit.
    let lines = shape_cached(
        shaping_cache,
        probe,
        window,
        &plan.glyph,
        font_size,
        &plan.font,
        plan.glyph_color,
        None,
    );
    let mut text_size: Size<Pixels> = Size::default();
    for line in lines.iter() {
        let line_size = line.size(line_height);
        text_size.height += line_size.height;
        text_size.width = text_size.width.max(line_size.width).ceil();
    }
    let text_origin = point(
        px(rect.0 + (rect.2 - text_size.width.as_f32()) / 2.0),
        px(rect.1 + (rect.3 - text_size.height.as_f32()) / 2.0),
    );
    PaintNode {
        path: node.path.clone(),
        screen,
        paint: node.paint.clone(),
        shaped: Some((lines, text_origin)),
        scrollbar: None,
        children: Vec::new(),
        culled: false,
    }
}

/// Paint shaped text with GPUI's soft-wrap semantics. `shape_text`
/// returns one `WrappedLine` per explicit newline; each entry's
/// `wrap_boundaries` adds visual lines inside that physical line. At a
/// boundary, GPUI starts the next visual line at the boundary glyph,
/// subtracts that glyph's unwrapped x position from subsequent glyph
/// positions, and advances the baseline by one line height
/// (gpui-0.3.0 text_system/line.rs:535-748). The same relative geometry
/// is scaled here for normal canvas text; screen-space chrome passes
/// scale 1.0.
///
/// `path` is the painted node's path: it threads into the probe's
/// [`Probe::painted_glyphs`] records (test observation only). The paint
/// math itself is unchanged by the recording.
///
/// `snap_to_device_px` (issue #62) quantizes the painted font size to
/// whole device pixels — `round(size * window scale factor) / scale
/// factor`, 0.5 ties toward zero like `Window::pixel_snap` — so zoom
/// steps that land on the same device pixel share one GPUI glyph-cache
/// entry (`RenderGlyphParams` keys on the exact font size and scale
/// factor) instead of re-rasterizing every glyph at every continuous
/// zoom step. Set for zoom-scaled canvas text; screen-space chrome
/// passes `false` (its size never derives from the zoom scale).
#[allow(clippy::too_many_arguments)]
fn paint_text_lines(
    window: &mut Window,
    probe: Option<&Rc<Probe>>,
    path: &str,
    lines: &[gpui_kit::WrappedLine],
    origin: Point<Pixels>,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
    scale: f32,
    snap_to_device_px: bool,
) {
    let painted_font_size = px(if snap_to_device_px {
        snap_painted_font_size_to_device_px(font_size.as_f32() * scale, window.scale_factor())
    } else {
        font_size.as_f32() * scale
    });
    let mut visual_line = 0usize;
    for line in lines {
        let padding_top = (line_height - line.ascent() - line.descent()) / 2.0;
        let mut wrap_start_x = px(0.0);
        let mut wraps = line.wrap_boundaries.iter().peekable();
        for (run_ix, run) in line.runs().iter().enumerate() {
            for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                if wraps.peek().is_some_and(|boundary| {
                    boundary.run_ix == run_ix && boundary.glyph_ix == glyph_ix
                }) {
                    wraps.next();
                    visual_line += 1;
                    wrap_start_x = glyph.position.x;
                }
                let baseline =
                    padding_top + line.ascent() + px(line_height.as_f32() * visual_line as f32);
                let gx = origin.x.as_f32() + (glyph.position.x - wrap_start_x).as_f32() * scale;
                let gy =
                    origin.y.as_f32() + (baseline.as_f32() + glyph.position.y.as_f32()) * scale;
                if glyph.is_emoji {
                    if let Some(probe) = probe {
                        probe.emoji_count.set(probe.emoji_count.get() + 1);
                        probe.painted_glyphs.borrow_mut().push(PaintedGlyph {
                            path: path.to_string(),
                            origin: point(px(gx), px(gy)),
                            font_size: painted_font_size,
                            glyph_id: glyph.id,
                            is_emoji: true,
                        });
                    }
                    let _ = window.paint_emoji(
                        point(px(gx), px(gy)),
                        run.font_id,
                        glyph.id,
                        painted_font_size,
                    );
                } else {
                    if let Some(probe) = probe {
                        probe.glyph_count.set(probe.glyph_count.get() + 1);
                        probe.painted_glyphs.borrow_mut().push(PaintedGlyph {
                            path: path.to_string(),
                            origin: point(px(gx), px(gy)),
                            font_size: painted_font_size,
                            glyph_id: glyph.id,
                            is_emoji: false,
                        });
                    }
                    let _ = window.paint_glyph(
                        point(px(gx), px(gy)),
                        run.font_id,
                        glyph.id,
                        painted_font_size,
                        color,
                    );
                }
            }
        }
        // The next explicit newline starts after all visual lines of
        // this physical line, including its soft wraps.
        visual_line += 1;
    }
}

/// Issue #84/#33: stroke the 2px screen-space highlight border around
/// `bounds` in `color` (transparent fill, 4px corner radii).
fn draw_highlight_border(window: &mut Window, bounds: Bounds<Pixels>, color: Hsla) {
    window.paint_quad(gpui_kit::quad(
        bounds,
        Corners::all(px(4.0)),
        Background::from(transparent_black()),
        Edges::all(px(2.0)),
        color,
        gpui_kit::BorderStyle::Solid,
    ));
}

/// Issue #33: the screen rect of the IR node `node_path` inside the
/// placement subtree rooted at the placement box node
/// `placement_box_path`. Raw node paths repeat across placements of
/// the same frame, so the walk is hierarchical: the node path only
/// matches inside the selected placement's subtree. `None` when the
/// placement or the node is not in the paint tree (culled or
/// unresolved). Pure and unit-testable. Test-only since the paint pass
/// resolves the full [`NodeSelectionGeometry`] directly.
#[cfg(test)]
fn find_node_highlight_rect(
    node: &PaintNode,
    placement_box_path: &str,
    node_path: &str,
) -> Option<Bounds<Pixels>> {
    find_node_selection_geometry(node, placement_box_path, node_path).map(|geometry| geometry.rect)
}

/// Issue #33: the selection overlay geometry of the IR node
/// `node_path` inside the placement subtree rooted at
/// `placement_box_path` — the node's own screen rect, its paint-tree
/// parent's screen rect (the alignment-guide target) and its direct
/// children's screen rects (the child-bounds outlines). The walk is
/// hierarchical (the node path only matches inside the selected
/// placement's subtree, like the test-only `find_node_highlight_rect`);
/// culled subtrees yield no geometry and culled children yield no
/// outline rect. Pure and unit-testable.
struct NodeSelectionGeometry {
    rect: Bounds<Pixels>,
    parent_rect: Option<Bounds<Pixels>>,
    child_rects: Vec<Bounds<Pixels>>,
}

fn find_node_selection_geometry(
    node: &PaintNode,
    placement_box_path: &str,
    node_path: &str,
) -> Option<NodeSelectionGeometry> {
    find_node_selection_geometry_inner(node, placement_box_path, node_path, false, None)
}

fn find_node_selection_geometry_inner(
    node: &PaintNode,
    placement_box_path: &str,
    node_path: &str,
    inside: bool,
    parent_screen: Option<Bounds<Pixels>>,
) -> Option<NodeSelectionGeometry> {
    if node.culled {
        return None;
    }
    let inside = inside || node.path == placement_box_path;
    if inside && node.path == node_path {
        return Some(NodeSelectionGeometry {
            rect: node.screen,
            parent_rect: parent_screen,
            child_rects: node
                .children
                .iter()
                .filter(|child| !child.culled)
                .map(|child| child.screen)
                .collect(),
        });
    }
    for child in &node.children {
        if let Some(geometry) = find_node_selection_geometry_inner(
            child,
            placement_box_path,
            node_path,
            inside,
            Some(node.screen),
        ) {
            return Some(geometry);
        }
    }
    None
}

/// Issue #33(a): format one board-logical length for the geometry
/// label — rounded to a tenth of a unit, with a trailing ".0" stripped
/// so whole units read as integers. Pure and unit-testable.
fn format_logical_length(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.1}")
    }
}

/// Issue #33(a): the geometry label text for a selected rect —
/// "x, y · w × h" in BOARD-LOGICAL units (screen px divided by the
/// zoom scale). Pure and unit-testable.
fn geometry_label_text(rect: Bounds<Pixels>, scale: f32) -> String {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let x = rect.origin.x.as_f32() / scale;
    let y = rect.origin.y.as_f32() / scale;
    let w = rect.size.width.as_f32() / scale;
    let h = rect.size.height.as_f32() / scale;
    format!(
        "{}, {} · {} × {}",
        format_logical_length(x),
        format_logical_length(y),
        format_logical_length(w),
        format_logical_length(h)
    )
}

/// Issue #33(a): the screen origin of the geometry label chip — above
/// the selected rect, left-aligned with its left edge; when the space
/// above would cross `min_y` (the content mask's top edge), below the
/// rect instead. Pure and unit-testable.
fn geometry_label_origin(
    rect: Bounds<Pixels>,
    label_size: Size<Pixels>,
    gap: f32,
    min_y: f32,
) -> Point<Pixels> {
    let above_y = rect.origin.y.as_f32() - gap - label_size.height.as_f32();
    let y = if above_y >= min_y {
        above_y
    } else {
        rect.origin.y.as_f32() + rect.size.height.as_f32() + gap
    };
    point(px(rect.origin.x.as_f32()), px(y))
}

/// Issue #33(c): the dashed alignment guides from the selected node's
/// rect to its parent container's rect, as thin (1px) line bounds to
/// dash-tile: one vertical line at the node's left edge spanning from
/// the parent's top edge down to the node's top edge, and one
/// horizontal line at the node's top edge spanning from the parent's
/// left edge to the node's left edge. A guide is emitted only when the
/// parent rect is known and the span is positive (the parent edge lies
/// strictly above/left of the node edge) — an unknown, identical or
/// non-containing parent rect yields no guide for that axis. Pure and
/// unit-testable.
fn parent_guide_lines(
    node_rect: Bounds<Pixels>,
    parent_rect: Option<Bounds<Pixels>>,
) -> Vec<Bounds<Pixels>> {
    let Some(parent) = parent_rect else {
        return Vec::new();
    };
    let mut guides = Vec::new();
    let vertical_span = node_rect.origin.y.as_f32() - parent.origin.y.as_f32();
    if vertical_span > 0.0 {
        guides.push(Bounds::new(
            point(
                px(node_rect.origin.x.as_f32()),
                px(parent.origin.y.as_f32()),
            ),
            size(px(1.0), px(vertical_span)),
        ));
    }
    let horizontal_span = node_rect.origin.x.as_f32() - parent.origin.x.as_f32();
    if horizontal_span > 0.0 {
        guides.push(Bounds::new(
            point(
                px(parent.origin.x.as_f32()),
                px(node_rect.origin.y.as_f32()),
            ),
            size(px(horizontal_span), px(1.0)),
        ));
    }
    guides
}

/// Issue #33(c): tile a thin guide line into dash quads — `dash` px
/// painted, `gap` px skipped, along the line's long axis (a line counts
/// as horizontal when it is at least as wide as tall). The final dash
/// is clipped to the line's end. Pure and unit-testable.
fn dash_tiles(line: Bounds<Pixels>, dash: f32, gap: f32) -> Vec<Bounds<Pixels>> {
    let mut tiles = Vec::new();
    if dash <= 0.0 {
        return tiles;
    }
    let horizontal = line.size.width.as_f32() >= line.size.height.as_f32();
    let length = if horizontal {
        line.size.width.as_f32()
    } else {
        line.size.height.as_f32()
    };
    let mut start = 0.0f32;
    while start < length {
        let end = (start + dash).min(length);
        let tile = if horizontal {
            Bounds::new(
                point(
                    px(line.origin.x.as_f32() + start),
                    px(line.origin.y.as_f32()),
                ),
                size(px(end - start), line.size.height),
            )
        } else {
            Bounds::new(
                point(
                    px(line.origin.x.as_f32()),
                    px(line.origin.y.as_f32() + start),
                ),
                size(line.size.width, px(end - start)),
            )
        };
        tiles.push(tile);
        start += dash + gap;
    }
    tiles
}

/// Issue #84/#86: draw the selection highlight — a 2px screen-space
/// border plus 8 resize handle squares — around the node whose path
/// matches `selected_path`. Walks the paint tree recursively; draws
/// nothing when the path is not found (the selected placement may be
/// culled or unresolved). Called inside the canvas element's content
/// mask, after `paint_tree`, so the highlight paints above all content.
/// Returns the matched node's screen rect so the caller can paint the
/// issue #33(a) geometry label for it.
fn draw_selection_highlight(
    window: &mut Window,
    node: &PaintNode,
    selected_path: &str,
    color: Hsla,
    probe: &Option<Rc<Probe>>,
) -> Option<Bounds<Pixels>> {
    if node.culled {
        return None;
    }
    if node.path == selected_path {
        let bounds = node.screen;
        // Highlight border: 2px screen-space stroke, transparent fill.
        draw_highlight_border(window, bounds, color);
        if let Some(probe) = probe {
            probe.highlight_draws.set(probe.highlight_draws.get() + 1);
            probe.last_highlight_rect.set(Some(bounds));
        }
        // Issue #86: 8 resize handle squares at corners + edge
        // midpoints. Screen-space constant size (8px), filled with the
        // ring color and a contrasting 1px border.
        let hs = 8.0f32;
        let half = hs / 2.0;
        let left = bounds.origin.x.as_f32();
        let top = bounds.origin.y.as_f32();
        let right = left + bounds.size.width.as_f32();
        let bottom = top + bounds.size.height.as_f32();
        let mid_x = (left + right) / 2.0;
        let mid_y = (top + bottom) / 2.0;
        let handle_positions = [
            (left, top),
            (mid_x, top),
            (right, top),
            (right, mid_y),
            (right, bottom),
            (mid_x, bottom),
            (left, bottom),
            (left, mid_y),
        ];
        for (hx, hy) in handle_positions {
            let handle_bounds =
                Bounds::new(point(px(hx - half), px(hy - half)), size(px(hs), px(hs)));
            // Fill square.
            window.paint_quad(gpui_kit::quad(
                handle_bounds,
                Corners::all(px(2.0)),
                Background::from(color),
                Edges::all(px(0.0)),
                transparent_black(),
                gpui_kit::BorderStyle::Solid,
            ));
            // Contrasting 1px border so the handle reads on any
            // background.
            window.paint_quad(gpui_kit::quad(
                handle_bounds,
                Corners::all(px(2.0)),
                Background::from(transparent_black()),
                Edges::all(px(1.0)),
                Hsla::white(),
                gpui_kit::BorderStyle::Solid,
            ));
            if let Some(probe) = probe {
                probe
                    .resize_handle_draws
                    .set(probe.resize_handle_draws.get() + 1);
            }
        }
        return Some(bounds);
    }
    for child in &node.children {
        if let Some(found) = draw_selection_highlight(window, child, selected_path, color, probe) {
            return Some(found);
        }
    }
    None
}

/// Issue #33(c): dash and gap lengths (screen px) of the parent
/// alignment guides.
const GUIDE_DASH_SCREEN: f32 = 4.0;
const GUIDE_GAP_SCREEN: f32 = 3.0;
/// Issue #33(a): geometry label metrics as rem ratios, resolved
/// against `Window::rem_size()` at paint so the label stays constant
/// in screen px at every zoom — the same ratios as the frame title
/// overlay (0.75rem font, 1rem line height) and the label chip
/// (0.25rem padding).
const GEOMETRY_LABEL_FONT_REM: f32 = 0.75;
const GEOMETRY_LABEL_LINE_REM: f32 = 1.0;
const GEOMETRY_LABEL_PADDING_REM: f32 = 0.25;
/// Issue #33(a): screen-px gap between the selected rect and its
/// geometry label chip.
const GEOMETRY_LABEL_GAP_SCREEN: f32 = 4.0;

/// Issue #33(b): stroke a thin (1px) outline around each direct
/// child's screen rect of the selected node — solid stroke, ring color
/// at reduced alpha so the child bounds read as secondary to the
/// selection border itself. Called inside the canvas content mask
/// after `paint_tree`.
fn draw_child_outlines(
    window: &mut Window,
    child_rects: &[Bounds<Pixels>],
    color: Hsla,
    probe: &Option<Rc<Probe>>,
) {
    let outline_color = Hsla {
        a: color.a * 0.6,
        ..color
    };
    for rect in child_rects {
        window.paint_quad(gpui_kit::quad(
            *rect,
            Corners::all(px(2.0)),
            Background::from(transparent_black()),
            Edges::all(px(1.0)),
            outline_color,
            gpui_kit::BorderStyle::Solid,
        ));
        if let Some(probe) = probe {
            probe
                .child_outline_draws
                .set(probe.child_outline_draws.get() + 1);
        }
    }
}

/// Issue #33(c): paint one dashed alignment guide — the thin line
/// bounds tiled into short solid quads. GPUI borders support
/// solid/dashed strokes only, and a 1px dashed border still reads as a
/// solid hairline at this width, so the dashes are tiled manually.
/// Called inside the canvas content mask after `paint_tree`.
fn draw_dashed_guide(
    window: &mut Window,
    line: Bounds<Pixels>,
    color: Hsla,
    probe: &Option<Rc<Probe>>,
) {
    for tile in dash_tiles(line, GUIDE_DASH_SCREEN, GUIDE_GAP_SCREEN) {
        window.paint_quad(gpui_kit::quad(
            tile,
            Corners::all(px(0.0)),
            Background::from(color),
            Edges::all(px(0.0)),
            transparent_black(),
            gpui_kit::BorderStyle::Solid,
        ));
        if let Some(probe) = probe {
            probe
                .parent_guide_draws
                .set(probe.parent_guide_draws.get() + 1);
        }
    }
}

/// Issue #33(a): paint the geometry label chip for a selected rect —
/// "x, y · w × h" in board-logical units, shaped at a constant screen
/// font size (rem ratios, zoom-independent) through the shaping cache
/// and painted above the rect (below it when the rect is near the
/// content mask's top edge). The chip background is the ring color at
/// low alpha so the ring-color text reads on any content. Called
/// inside the canvas content mask after `paint_tree`, so the label
/// paints above all content like the highlight border.
fn draw_geometry_label(
    window: &mut Window,
    shaping_cache: &Rc<RefCell<ShapingCache>>,
    probe: &Option<Rc<Probe>>,
    rect: Bounds<Pixels>,
    scale: f32,
    color: Hsla,
    min_y: f32,
) {
    let rem = window.rem_size().as_f32();
    let font_size = px(GEOMETRY_LABEL_FONT_REM * rem);
    let line_height = px(GEOMETRY_LABEL_LINE_REM * rem);
    let padding = px(GEOMETRY_LABEL_PADDING_REM * rem);
    let text = SharedString::from(geometry_label_text(rect, scale));
    // Shape once at the SCREEN font size with no wrap width — the
    // label is a single compact line. Same total fallback as every
    // other shaping site: unshapeable text yields no lines and paints
    // nothing, never a panic.
    let lines = shape_cached(
        shaping_cache,
        probe.as_ref(),
        window,
        &text,
        font_size,
        &Font::default(),
        color,
        None,
    );
    if lines.is_empty() {
        return;
    }
    let mut text_width = 0.0f32;
    let mut text_height = 0.0f32;
    for line in lines.iter() {
        let line_size = line.size(line_height);
        text_width = text_width.max(line_size.width.as_f32());
        text_height += line_size.height.as_f32();
    }
    let label_size = size(
        px(text_width + 2.0 * padding.as_f32()),
        px(text_height + 2.0 * padding.as_f32()),
    );
    let origin = geometry_label_origin(rect, label_size, GEOMETRY_LABEL_GAP_SCREEN, min_y);
    let chip = Bounds::new(origin, label_size);
    // Chip background: ring color at low alpha, rounded like the
    // highlight border.
    window.paint_quad(gpui_kit::quad(
        chip,
        Corners::all(px(3.0)),
        Background::from(Hsla {
            a: color.a * 0.15,
            ..color
        }),
        Edges::all(px(0.0)),
        transparent_black(),
        gpui_kit::BorderStyle::Solid,
    ));
    // Label text at CONSTANT screen size: the shared wrapped-line
    // painter receives scale 1.0 and no device-pixel snap (issue #62) —
    // the same screen-space chrome convention as the frame title.
    let text_origin = point(
        px(origin.x.as_f32() + padding.as_f32()),
        px(origin.y.as_f32() + padding.as_f32()),
    );
    paint_text_lines(
        window,
        probe.as_ref(),
        "selection-overlay/geometry-label",
        &lines,
        text_origin,
        font_size,
        line_height,
        color,
        1.0,
        false,
    );
    if let Some(probe) = probe {
        probe
            .geometry_label_draws
            .set(probe.geometry_label_draws.get() + 1);
        *probe.last_geometry_label.borrow_mut() = Some(text.to_string());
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
    // Issue #59: a node culled at prepaint paints nothing — its extent
    // missed the cull window, so every primitive it would emit is fully
    // clipped today. The decision is replayed, not recomputed (the mask
    // structure is identical across prepaint and paint).
    if node.culled {
        return;
    }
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
                // the rect-only placement box.
                if *clip_children {
                    let inset = border_clip_inset(border.as_ref(), scale);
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
            // clipped boxes keep their previous effective mask). The quad
            // carries the per-side widths (`Edges`): GPUI paints each side
            // at its own width with the single quad border color/style.
            if let Some(b) = border
                && b.space == BorderSpace::Logical
            {
                let painted = b
                    .logical_widths
                    .map(|w| painted_border_width(b.space, w, scale));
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
                    let [top, right, bottom, left] = painted;
                    window.paint_quad(gpui_kit::quad(
                        node.screen,
                        corner_radii,
                        Background::from(transparent_black()),
                        Edges {
                            top: px(top),
                            right: px(right),
                            bottom: px(bottom),
                            left: px(left),
                        },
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
                let painted = b
                    .logical_widths
                    .map(|w| painted_border_width(b.space, w, scale));
                if let Some(probe) = probe {
                    probe
                        .painted_borders
                        .borrow_mut()
                        .push((node.path.clone(), painted, b.style));
                    probe
                        .paint_order
                        .borrow_mut()
                        .push((node.path.clone(), PaintPhase::ChromeOverlay));
                }
                let [top, right, bottom, left] = painted;
                window.paint_quad(gpui_kit::quad(
                    node.screen,
                    corner_radii,
                    Background::from(transparent_black()),
                    Edges {
                        top: px(top),
                        right: px(right),
                        bottom: px(bottom),
                        left: px(left),
                    },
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
                paint_text_lines(
                    window,
                    probe.as_ref(),
                    &node.path,
                    lines,
                    *screen_origin,
                    spec.font_size,
                    spec.line_height,
                    spec.color,
                    scale,
                    true,
                );
            }
        }

        // Image leaf (issue #36): resolve the object-fit geometry against
        // the laid-out SCREEN bounds (the pure math lives in
        // `super::image_asset` and is unit-tested there) and emit one
        // `paint_image` call. The full image maps to `image_bounds` so the
        // applied source region lands on the fit destination rect; the
        // content mask clips the paint to the box intersected with that
        // dest rect (the crop clip), on top of the ancestor masks.
        // `none`/`scale-down` convert image px to screen px through the
        // zoom scale, like every other IR metric.
        NodePaint::Image(spec) => {
            let box_size = (
                node.screen.size.width.as_f32(),
                node.screen.size.height.as_f32(),
            );
            let dest = super::image_asset::fit_dest_rect(
                spec.fit,
                spec.position,
                spec.source,
                box_size,
                scale,
            );
            let (image_bounds, clip) = super::image_asset::image_paint_geometry(
                spec.source,
                spec.image_size,
                dest,
                node.screen,
            );
            if let Some(probe) = probe {
                probe
                    .paint_order
                    .borrow_mut()
                    .push((node.path.clone(), PaintPhase::Image));
                probe
                    .paint_clips
                    .borrow_mut()
                    .push((node.path.clone(), clip));
                probe.painted_images.borrow_mut().push(PaintedImage {
                    path: node.path.clone(),
                    bounds: node.screen,
                    image_bounds,
                    clip,
                });
            }
            let corner_radii = scaled_corner_radii(spec.radius, scale, node.screen);
            let mask = gpui_kit::ContentMask { bounds: clip };
            window.with_content_mask(Some(mask), |window| {
                let _ = window.paint_image(
                    node.screen,
                    image_bounds,
                    corner_radii,
                    spec.image.clone(),
                    0,
                    false,
                );
            });
        }

        // Paint-only screen-space chrome: glyphs (and, for the label
        // chip, a background quad) at CONSTANT screen size — no zoom
        // scale multiplication anywhere. The rect and the shaped lines
        // were derived at prepaint.
        NodePaint::Chrome(chrome) => match &chrome.kind {
            ChromeKind::LabelChip(chip) => {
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
                    // Chrome metrics are already screen px, so the shared
                    // wrapped-line painter receives scale 1.0 and no
                    // device-pixel snap (issue #62): the chrome size never
                    // derives from the zoom scale.
                    paint_text_lines(
                        window,
                        probe.as_ref(),
                        &node.path,
                        lines,
                        *text_origin,
                        font_size,
                        line_height,
                        chip.text_color,
                        1.0,
                        false,
                    );
                }
            }
            ChromeKind::FrameTitle(title) => {
                // Frame title overlay (issue #41): glyphs only — no chip
                // quad — at CONSTANT screen size, painted in tree order
                // right after its placement. No hitbox was inserted at
                // prepaint (non-intercepting).
                let rem = window.rem_size().as_f32();
                let font_size = px(title.font_size_rem * rem);
                let line_height = px(title.line_height_rem * rem);
                if let Some(probe) = probe {
                    probe
                        .paint_order
                        .borrow_mut()
                        .push((node.path.clone(), PaintPhase::ChromeTitle));
                    probe
                        .paint_clips
                        .borrow_mut()
                        .push((node.path.clone(), window.content_mask().bounds));
                }
                if let Some((lines, text_origin)) = &node.shaped {
                    // Chrome metrics are already screen px, so the shared
                    // wrapped-line painter receives scale 1.0 and no
                    // device-pixel snap (issue #62): the chrome size never
                    // derives from the zoom scale.
                    paint_text_lines(
                        window,
                        probe.as_ref(),
                        &node.path,
                        lines,
                        *text_origin,
                        font_size,
                        line_height,
                        title.color,
                        1.0,
                        false,
                    );
                }
            }
            ChromeKind::PlayerButton(plan) => {
                // Frame player button (issue #42): a rounded background
                // quad plus the centered glyph, both at CONSTANT screen
                // size, painted in tree order right after its placement
                // (the nodes are the placement's next siblings). The
                // rect and the shaped glyph were derived at prepaint; a
                // hitbox was inserted for the button itself and its rect
                // published to the view's click router.
                let rem = window.rem_size().as_f32();
                let font_size = px(plan.font_size_rem * rem);
                let line_height = font_size;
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
                    Corners::all(px(PLAYER_BUTTON_RADIUS_SCREEN)),
                    Background::from(plan.button_bg),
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
                    // Chrome metrics are already screen px, so the shared
                    // wrapped-line painter receives scale 1.0 and no
                    // device-pixel snap (issue #62): the chrome size never
                    // derives from the zoom scale.
                    paint_text_lines(
                        window,
                        probe.as_ref(),
                        &node.path,
                        lines,
                        *text_origin,
                        font_size,
                        line_height,
                        plan.glyph_color,
                        1.0,
                        false,
                    );
                }
            }
        },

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
// App hook (`render_board_canvas` in mod.rs): build the canvas content
// for one board
// ------------------------------------------------------------------

/// The stable frame-relative path of a plan root, for diagnostics.
fn plan_root_path(plan: &NodePlan) -> String {
    match plan {
        NodePlan::Hidden => "root".to_string(),
        NodePlan::Placeholder { element_id, .. } => element_id.clone(),
        NodePlan::Node(render) => render.node_path.clone(),
    }
}

/// Cache key of one frame plan (issue #58). `board_path` is required in
/// addition to frame and placement because `id_prefix`, and therefore every
/// emitted element id, is board-scoped. `content_revision` is bumped by the
/// live bridge on every applied change and reload; `generation` changes on
/// every project open.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FramePlanKey {
    generation: u64,
    content_revision: u64,
    board_path: String,
    frame_path: String,
    placement_id: String,
}

impl FramePlanKey {
    fn new(
        generation: u64,
        content_revision: u64,
        board_path: &str,
        frame_path: &str,
        placement_id: &str,
    ) -> Self {
        Self {
            generation,
            content_revision,
            board_path: board_path.to_string(),
            frame_path: frame_path.to_string(),
            placement_id: placement_id.to_string(),
        }
    }
}

/// The scale-independent half of a resolved placement build (issue #58),
/// plus the cached conversion of that plan (issue #74). The plan carries
/// no viewport-derived metrics, so both halves are rect-independent; the
/// only convert-time input that can change under a stable key is the
/// app-color fingerprint [`ConvertColors`], compared on every hit.
struct CachedFramePlan {
    plan: NodePlan,
    overlays: Vec<NodePlan>,
    /// Planning-phase diagnostics only (recorded before conversion ran).
    /// Stored exactly once per entry; the conversion-phase diagnostics
    /// live in [`CachedConversion::diags`] (issue #74 review dedupe).
    diags: super::diagnostics::RenderDiagnostics,
    /// The PRE-patch converted subtree for one color fingerprint.
    /// `patch_scroll_handles` mutates `ProtoNode` in place, so every
    /// frame clones this content and patches the clone — exactly what
    /// the uncached path patches fresh conversion output. Which mutable
    /// state the clone shares with this cached original (issue #74
    /// review): scroll `handle` and `owner` are REPLACED on the clone by
    /// `patch_scroll_handles` (this copy keeps its conversion-time
    /// values, never written through); scroll `metrics` `Rc`s WOULD be
    /// shared by the derived `Clone`, so `patch_scroll_handles` assigns
    /// FRESH metrics to the tree node every frame before aliasing them
    /// into the registry entry — this copy's metrics stay pristine
    /// conversion-time defaults. No other field of the cached subtree
    /// carries shared mutable state.
    converted: Option<CachedConversion>,
}

/// The conversion half of a cached resolved-placement build (issue #74):
/// the `ProtoNode` subtree [`convert_frame_plan`] produced for one
/// [`ConvertColors`] fingerprint, plus the CONVERSION-PHASE diagnostics
/// only (the delta `convert_frame_plan` appended). The planning
/// diagnostics are stored once in [`CachedFramePlan::diags`]; a
/// fingerprint-fresh hit merges the two, reproducing the miss's
/// diagnostics 1:1 (issue #74 review dedupe).
struct CachedConversion {
    colors: ConvertColors,
    content: Vec<ProtoNode>,
    diags: super::diagnostics::RenderDiagnostics,
}

/// GPUI-side frame-plan cache (issues #58, #74). `live_update::RenderCache`
/// stays free of GPUI and canvas types; this owner holds the actual plans
/// and uses the project generation/content revision that the live bridge
/// maintains as the invalidation boundary. Changing either boundary
/// clears every entry, so old revisions cannot accumulate or serve stale
/// content. Each entry holds BOTH halves of a resolved-placement build:
/// the scale-independent plan (issue #58) and, since issue #74, the
/// converted `ProtoNode` subtree for one [`ConvertColors`] fingerprint,
/// invalidated on hit by fingerprint comparison (editor-color changes
/// bypass the live bridge with no revision bump).
///
/// GROWTH CONTRACT (issue #74 review): entries accumulate per
/// (board_path, frame, placement) within one (generation,
/// content_revision) boundary with NO eviction — a boundary change is
/// the only clear. Each entry now also holds a full converted subtree
/// plus the dead conversion-time `ScrollHandle`/`OwnerHitState`/
/// metrics `Rc`s of each scroller (replaced per frame on the clones,
/// never written through). An entry cap is a deferred open point, not
/// implemented now.
#[derive(Default)]
pub(crate) struct FramePlanCache {
    boundary: Option<(u64, u64)>,
    entries: std::collections::HashMap<FramePlanKey, CachedFramePlan>,
}

impl FramePlanCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn sync(&mut self, generation: u64, content_revision: u64) {
        let boundary = (generation, content_revision);
        if self.boundary != Some(boundary) {
            self.entries.clear();
            self.boundary = Some(boundary);
        }
    }

    fn get(&mut self, key: &FramePlanKey) -> Option<&CachedFramePlan> {
        self.sync(key.generation, key.content_revision);
        self.entries.get(key)
    }

    fn get_mut(&mut self, key: &FramePlanKey) -> Option<&mut CachedFramePlan> {
        self.sync(key.generation, key.content_revision);
        self.entries.get_mut(key)
    }

    fn insert(&mut self, key: FramePlanKey, entry: CachedFramePlan) {
        self.sync(key.generation, key.content_revision);
        self.entries.insert(key, entry);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// One placement's canvas subtree plus the diagnostics collected
/// while building it. Factored out of [`prototype_content`] so tests can
/// inspect nodes and diagnostics without a window.
struct PlacementBuild {
    node: ProtoNode,
    diags: super::diagnostics::RenderDiagnostics,
}

/// Build one placement's subtree, mirroring the per-placement dispatch
/// of `render_board_canvas` (mod.rs): `(rect.resolved, frame)`
/// = `(true, Some(frame))` renders the frame content with no label;
/// every other case follows the rect-only treatment (rect + label
/// chip), with the `rect.resolved` flag flowing into `placement_chrome`
/// for the contrast-aware treatment. Conversion is total — the only
/// `None` conversion result is `NodePlan::Hidden`, handled by the
/// hidden-root arm below — so the unsupported-root fallback arm is a
/// DEFENSIVE guard no real input reaches; it pushes a
/// `PrototypeUnsupported` diagnostic BEFORE the caller logs the
/// diagnostics, kept so a future conversion change fails loudly instead
/// of panicking. A hidden root renders an empty
/// placement (the deleted native emitter's `emit_node` returned `None`
/// for it).
fn build_placement(
    project: &LoadedProject,
    id_prefix: &str,
    placement: &Placement,
    rect: &PlacementRect,
    colors: &ColorTokens,
) -> PlacementBuild {
    build_placement_impl(project, id_prefix, placement, rect, colors, None)
}

/// Resolved placements may reuse the cached scale-independent plan and,
/// when the app-color fingerprint matches, the cached conversion too
/// (issues #58, #74). The caller supplies the key, which carries the
/// project generation, content revision, board, frame and placement
/// identity; editor-color (app-appearance) changes bypass that key with no
/// revision bump, so the [`ConvertColors`] fingerprint comparison on a hit
/// is the conversion cache's only invalidation for them.
fn build_placement_impl(
    project: &LoadedProject,
    id_prefix: &str,
    placement: &Placement,
    rect: &PlacementRect,
    colors: &ColorTokens,
    mut cache: Option<(&mut FramePlanCache, FramePlanKey)>,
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
            if let Some((cache, key)) = cache.as_mut() {
                if let Some(cached) = cache.get(key) {
                    let convert_colors = ConvertColors {
                        placeholder_text: colors.foreground,
                    };
                    // Fingerprint-fresh hit: serve the cached conversion.
                    // The clone is wrapped and patched per frame by the
                    // caller exactly like freshly converted content (issue
                    // #74). The served diagnostics merge the single stored
                    // planning list with the single stored conversion
                    // delta, reproducing the miss's list 1:1.
                    let fresh = match &cached.converted {
                        Some(converted) if converted.colors == convert_colors => {
                            let mut diags = cached.diags.clone();
                            for d in converted.diags.items() {
                                diags.push(d.clone());
                            }
                            Some((converted.content.clone(), diags))
                        }
                        _ => None,
                    };
                    if let Some((content, diags)) = fresh {
                        return PlacementBuild {
                            node: ProtoNode::Box(placement_proto_box(
                                id_prefix, rect, fill, colors, content,
                            )),
                            diags,
                        };
                    }
                    // Stale fingerprint (editor colors changed under a
                    // stable key): re-convert against the cached plan with
                    // the current colors — planning stays cached — and
                    // refresh the entry's conversion. Conversion runs
                    // against a fresh collector so the entry stores the
                    // planning list and the conversion delta exactly once
                    // each (issue #74 review dedupe).
                    let mut diags = cached.diags.clone();
                    let mut conversion_diags = super::diagnostics::RenderDiagnostics::new();
                    let content = convert_frame_plan(
                        id_prefix,
                        &cached.plan,
                        &cached.overlays,
                        colors,
                        &mut conversion_diags,
                    );
                    for d in conversion_diags.items() {
                        diags.push(d.clone());
                    }
                    let refreshed = CachedConversion {
                        colors: convert_colors,
                        content: content.clone(),
                        diags: conversion_diags,
                    };
                    // Every use of `cached` above is done, so its borrow
                    // has ended and the entry can be mutated here.
                    if let Some(entry) = cache.get_mut(key) {
                        entry.converted = Some(refreshed);
                    }
                    return PlacementBuild {
                        node: ProtoNode::Box(placement_proto_box(
                            id_prefix, rect, fill, colors, content,
                        )),
                        diags,
                    };
                }
            }
            let ctx = EvalContext::new(
                workspace,
                &project.themes,
                &placement.frame,
                frame,
                Some(placement),
            )
            // Issue #36: image srcs resolve against the project's
            // assets_root under its source directory.
            .with_assets_root(project.assets_root_dir());
            #[cfg(test)]
            FRAME_PLAN_CALLS.with(|c| c.set(c.get() + 1));
            let plan = plan_frame(&ctx, 1.0, id_prefix, &mut diags);
            // Overlay flow-escape (the overlay step): lift every overlay
            // out of the plan tree (`frame_plan::hoist_overlays`) and
            // convert each against the placement viewport, wrapped in an
            // absolute full-placement group ([`wrap_overlay_proto`]).
            // They are appended as the placement box's LAST children
            // below, so they cover the whole placement regardless of
            // their declared parent's geometry and paint above all
            // non-overlay content (paint order is tree order).
            let (plan, overlays) = hoist_overlays(plan);
            let planning_diags = diags.clone();
            // Convert against a fresh collector so the entry stores the
            // planning list and the conversion delta exactly once each
            // (issue #74 review dedupe); the returned build diagnostics
            // merge them in record order, as before.
            let mut conversion_diags = super::diagnostics::RenderDiagnostics::new();
            let content =
                convert_frame_plan(id_prefix, &plan, &overlays, colors, &mut conversion_diags);
            for d in conversion_diags.items() {
                diags.push(d.clone());
            }
            if let Some((cache, key)) = cache.as_mut() {
                cache.insert(
                    key.clone(),
                    CachedFramePlan {
                        plan,
                        overlays,
                        diags: planning_diags,
                        converted: Some(CachedConversion {
                            colors: ConvertColors {
                                placeholder_text: colors.foreground,
                            },
                            content: content.clone(),
                            diags: conversion_diags,
                        }),
                    },
                );
            }
            PlacementBuild {
                node: ProtoNode::Box(placement_proto_box(id_prefix, rect, fill, colors, content)),
                diags,
            }
        }
        // Rect-only/unresolved or dangling frame: the rect-only path
        // (rect + label chip).
        _ => PlacementBuild {
            node: ProtoNode::Box(unresolved_placement_proto_box(
                id_prefix, rect, fill, colors,
            )),
            diags,
        },
    }
}

/// Convert a resolved frame plan and its hoisted overlays into placement
/// content. Since issue #74 this runs only on cache misses and on hits
/// whose [`ConvertColors`] fingerprint no longer matches the cached
/// conversion; a fingerprint-fresh hit clones the cached subtree instead
/// (the caller patches the clone per frame — scroll handle/owner are
/// replaced on the clone and metrics are re-created fresh, so the cached
/// original keeps its pristine conversion-time state; see
/// [`CachedFramePlan::converted`]). Evaluation/planning stays cached
/// independently (issue #58). The defensive root-conversion diagnostic
/// remains local to this call and is therefore never hidden by a cached
/// plan; call sites pass a fresh collector and merge it after the
/// planning diagnostics (issue #74 review dedupe).
fn convert_frame_plan(
    id_prefix: &str,
    plan: &NodePlan,
    overlays: &[NodePlan],
    colors: &ColorTokens,
    diags: &mut super::diagnostics::RenderDiagnostics,
) -> Vec<ProtoNode> {
    #[cfg(test)]
    FRAME_CONVERT_CALLS.with(|c| c.set(c.get() + 1));
    let overlay_nodes: Vec<ProtoNode> = overlays
        .iter()
        .filter_map(|overlay| {
            plan_to_proto_with_colors(
                overlay,
                &ParentCtx::Viewport,
                1.0,
                ConvertColors {
                    placeholder_text: colors.foreground,
                },
            )
            .map(|node| wrap_overlay_proto(&plan_root_path(overlay), node))
        })
        .collect();
    match plan {
        NodePlan::Hidden => {
            // The deleted native emitter emitted no content for a hidden
            // root (`emit_node` → None): the placement renders as outline
            // + fill only. An inert empty Group mirrors that (paints
            // nothing, lays out nothing). A root overlay lands here too
            // (its slot is Hidden after hoisting) — the hoisted overlays
            // still paint.
            let mut content = vec![ProtoNode::Group(ProtoGroup {
                path: format!("{id_prefix}/content-empty"),
                style: base_style(),
                children: Vec::new(),
            })];
            content.extend(overlay_nodes);
            content
        }
        _ => match plan_to_proto_with_colors(
            plan,
            &ParentCtx::Viewport,
            1.0,
            ConvertColors {
                placeholder_text: colors.foreground,
            },
        ) {
            Some(frame_root) => {
                let mut content = vec![frame_root];
                content.extend(overlay_nodes);
                content
            }
            None => {
                // DEFENSIVE TOTALITY GUARD — unreachable by construction:
                // conversion is total (the only `None` result is
                // `NodePlan::Hidden`, handled by the hidden-root arm above),
                // so no real input reaches this arm. Kept so a future
                // conversion change fails loudly (identified fallback plus
                // a diagnostic pushed BEFORE the caller logs) instead of
                // panicking or silently dropping the placement.
                diags.push(super::diagnostics::RenderDiagnostic::new(
                    plan_root_path(plan),
                    None,
                    super::diagnostics::DiagnosticKind::PrototypeUnsupported,
                    "placement root conversion returned None unexpectedly; identified fallback rendered (defensive totality guard)",
                ));
                let fallback = placeholder_to_proto(
                    &namespaced_element_id(id_prefix, "unsupported-root"),
                    "unsupported placement root",
                    1.0,
                    ConvertColors {
                        placeholder_text: colors.foreground,
                    },
                );
                let mut content = vec![fallback];
                content.extend(overlay_nodes);
                content
            }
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
/// rect, painting the IR surface fill as its background (the fill from
/// [`super::board_canvas::surface_fill`]; the deleted native placement
/// element painted it as `.bg(fill)`) and the semantic outline from
/// [`super::board_canvas::placement_chrome`] as a screen-space 1px
/// hairline (1 GPUI logical px) overlay.
/// NOTE (documented divergence): the layout inset is a constant
/// 1 LOGICAL px, which becomes `scale` screen px at zoom z, whereas the
/// deleted native emitter scaled the rect and then applied a 1-SCREEN-px
/// border; the outline itself always paints as 1 screen-space px. A
/// redesign to match the deleted emitter exactly is NOT authorized in
/// this engine — the custom canvas is the sole engine and the divergence
/// is documented and pinned by tests.
fn placement_proto_box(
    id_prefix: &str,
    rect: &PlacementRect,
    fill: Rgba,
    colors: &ColorTokens,
    content: Vec<ProtoNode>,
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
    // The deleted native emitter wrapped placement content in a
    // `size_full().overflow_hidden()` div (the deleted
    // `placement_frame_element`); match its clipping and
    // automatic-minimum-0 flex behavior.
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
            logical_widths: [1.0; 4],
            style: gpui_kit::BorderStyle::Solid,
            space: BorderSpace::Screen,
        }),
        radius: 0.0,
        shadows: Vec::new(),
        // Resolved placements clip their content like the deleted native
        // emitter's `size_full().overflow_hidden()` content wrapper
        // (the deleted `placement_frame_element`).
        clip_children: true,
        scroll: None,
        children: content,
    }
}

/// Wrap one converted hoisted overlay in its placement-relative wrapper
/// Group (the overlay step): absolutely positioned with all insets zero
/// and sized to 100% on both axes, so it covers the whole placement
/// (the placement box is the positioned containing block) regardless of
/// the geometry of the parent container the overlay was declared in —
/// the CSS `.modal { position: fixed; inset: 0 }` pattern of the design
/// reference. The explicit zero insets pin the origin deterministically
/// (an auto inset would resolve against the flex static position), and
/// the fraction size mirrors the proven stack center wrapper
/// ([`wrap_stack_child_proto`]). The wrapper is pure layout scaffolding
/// — the existing [`ProtoNode::Group`] arms of every tree walker handle
/// it, so no new walker arms exist: no paint, no hitbox, no clip of its
/// own. The overlay box inside carries the scrim paint and lays out its
/// children per its own align/justify/padding. Appended as the LAST
/// child of the placement box, the wrapper paints above all non-overlay
/// content (paint order is tree order).
fn wrap_overlay_proto(path: &str, child: ProtoNode) -> ProtoNode {
    let mut style = base_style();
    style.display = Display::Block;
    style.position = Position::Absolute;
    style.inset = Edges::all(Length::from(px(0.0)));
    style.size = size(
        Length::Definite(DefiniteLength::Fraction(1.0)),
        Length::Definite(DefiniteLength::Fraction(1.0)),
    );
    ProtoNode::Group(ProtoGroup {
        path: format!("{path}/overlay-wrap"),
        style,
        children: vec![child],
    })
}

/// Build the rect-only/unresolved placement box: absolutely
/// positioned rect at the placement offset, IR surface fill background,
/// contrast-aware 1px screen-space hairline outline, and the label chip
/// as a paint-only screen-space chrome child. Unlike the resolved
/// placement box, this box does NOT clip its children
/// (`clip_children: false`, `Style.overflow` stays `Visible`) because
/// the deleted native emitter's rect-only div had no overflow clip —
/// the chip may overflow the rect. The `rect.resolved` flag flows into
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
    // `Style.overflow` stays `Visible` (base_style default): the deleted
    // native emitter's rect-only div had no overflow clip (layout side of
    // `clip_children: false`).
    ProtoBox {
        path: format!("{id_prefix}/placement"),
        style,
        background: Some(Background::from(Hsla::from(fill))),
        border: Some(ProtoBorder {
            color: chrome.border,
            logical_widths: [1.0; 4],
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
/// [`CHIP_ANCHOR_INSET_SCREEN`] (the deleted native emitter's `border_1`
/// inset); text,
/// padding and line height are rem ratios resolved at prepaint. Width
/// stretches to the parent's screen content width and the label wraps at
/// the inner width, while the logical placeholder remains scale-free.
/// Colors come from the same contrast-aware
/// [`super::board_canvas::placement_chrome`] as the outline (opaque
/// semantic chip + legible text).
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
            font_size_rem: LABEL_FONT_SIZE_REM,
            line_height_rem: LABEL_LINE_HEIGHT_REM,
            font: Font::default(),
        }),
    })
}

/// Build the paint-only frame title overlay chrome for one placement
/// (issue #41): the frame document's display title
/// ([`super::board_canvas::frame_title`] — the meta title, falling back
/// to the frame id) anchored at the placement's logical top-left.
/// Returns `None` for unresolved placements (no frame document exists
/// to title them; the rect-only label chip already identifies them).
///
/// The text derives from the CURRENT workspace frame at every build,
/// so a rename arriving via the live-query repaint path (live_update
/// replaces the workspace frame, invalidates the caches and repaints
/// the board) updates the overlay on the next render. The color is the
/// semantic `muted_foreground` token — small, muted, following the
/// active app appearance like every other piece of editor chrome. The
/// title node is appended as the placement's NEXT sibling under the
/// content root (not inside the placement box), so the placement's
/// content clip never clips it.
fn frame_title_chrome(
    workspace: &Workspace,
    id_prefix: &str,
    placement: &Placement,
    rect: &PlacementRect,
    colors: &ColorTokens,
) -> Option<ProtoNode> {
    if !rect.resolved {
        return None;
    }
    let frame = workspace
        .frames
        .iter()
        .find(|(path, _)| path == &placement.frame)
        .map(|(_, frame)| frame)?;
    Some(ProtoNode::Chrome(ProtoChrome {
        path: namespaced_element_id(id_prefix, "frame-title"),
        // Unused by the FrameTitle kind (it anchors at
        // `anchor_logical`); the label chip uses (1, 1).
        offset_screen: (0.0, 0.0),
        kind: ChromeKind::FrameTitle(FrameTitlePlan {
            text: SharedString::from(super::board_canvas::frame_title(frame)),
            color: colors.muted_foreground,
            font_size_rem: TITLE_FONT_SIZE_REM,
            line_height_rem: TITLE_LINE_HEIGHT_REM,
            font: Font::default(),
            anchor_logical: (rect.x, rect.y),
        }),
    }))
}

/// Build the paint-only frame player buttons for one placement (issue
/// #42, always visible since issue #46): three sibling chrome nodes —
/// play/stop toggle, reset, fullscreen — anchored at the placement's
/// logical top-left, laid out at prepaint into a constant-screen-size
/// strip on the frame-title line ABOVE the frame's top edge, right edge
/// flush with the frame's right edge
/// ([`super::player::player_button_rects`]).
///
/// The caller builds these nodes for EVERY resolved placement (no hover
/// gate since issue #46). Returns an empty vector for unresolved
/// placements (no frame document exists to play; the rect-only label
/// chip already identifies them).
///
/// The play flag derives from the CURRENT view state at every build, so
/// toggling play repaints the glyph (▶ inactive / ■ active) on the next
/// render. Colors are the same contrast-aware semantic pair as the
/// label chip (opaque `background` chip + `foreground` glyph), so the
/// buttons stay legible over any IR fill and follow the active app
/// appearance like every other piece of editor chrome. The nodes are
/// appended as the placement's NEXT siblings under the content root
/// (right after the title overlay), so the placement's content clip
/// never clips them and they paint above the frame content — and above
/// the title text on narrow frames where the strip overhangs left over
/// the title (tree order: placement, title, then the buttons).
fn player_controls_chrome(
    id_prefix: &str,
    board_path: &str,
    placement: &Placement,
    rect: &PlacementRect,
    play_active: bool,
    colors: &ColorTokens,
    hits: Rc<RefCell<Vec<PlayerButtonHit>>>,
) -> Vec<ProtoNode> {
    if !rect.resolved {
        return Vec::new();
    }
    PlayerButton::ALL
        .iter()
        .map(|button| {
            let path = namespaced_element_id(
                id_prefix,
                match button {
                    PlayerButton::Play => "player-play",
                    PlayerButton::Reset => "player-reset",
                    PlayerButton::Fullscreen => "player-fullscreen",
                },
            );
            ProtoNode::Chrome(ProtoChrome {
                path,
                // Unused by the PlayerButton kind (it derives its rect
                // from `anchor_logical` + `frame_logical_size`).
                offset_screen: (0.0, 0.0),
                kind: ChromeKind::PlayerButton(PlayerButtonPlan {
                    board_path: board_path.to_string(),
                    placement_id: placement.id.clone(),
                    button: *button,
                    glyph: SharedString::from(button.glyph(play_active)),
                    anchor_logical: (rect.x, rect.y),
                    frame_logical_size: (rect.w, rect.h),
                    button_bg: colors.background,
                    glyph_color: colors.foreground,
                    font_size_rem: PLAYER_GLYPH_FONT_SIZE_REM,
                    font: Font::default(),
                    hits: hits.clone(),
                }),
            })
        })
        .collect()
}

/// Build the [`CustomCanvas`] for ALL placements of the board, in board
/// order. Every placement becomes one child of the logical content root,
/// so paint/hit order equals tree order (later siblings on top), in
/// board order (mod.rs). Resolved placements with a loaded frame render
/// the frame content with no label chip, plus (issue #41) a paint-only
/// frame title overlay as the placement's NEXT sibling — it paints in
/// tree order right after its placement and, living outside the
/// placement box, is not clipped by the placement's content clip (the
/// title sits above the frame's top edge, inside the virtual-bounds
/// margin wave B' guarantees); rect-only/unresolved placements (or
/// dangling frames) render the rect + screen-space label chip and NO
/// title (no frame document exists to title them — the chip already
/// identifies them); a hidden root renders an empty placement (the
/// content-empty arm) with its title overlay. Conversion is total, so
/// the defensive unsupported-root fallback arm (with its
/// `PrototypeUnsupported` diagnostic) is unreachable by construction —
/// kept so a future conversion change fails loudly instead of panicking.
/// Per-placement
/// plan diagnostics are logged through `super::log_render_diagnostics`.
///
/// The function is TOTAL (canvas-engine migration phase 3): it always
/// returns a canvas — an empty board (zero placements) yields an empty
/// content root with zero placement children — so the `render_board_canvas`
/// hook has no fallback path and the legacy native Div emitter could be
/// deleted. Frames are planned at scale 1.0 (logical metrics) through
/// the shared evaluation/planning pipeline ([`plan_frame`]) and converted
/// with [`plan_to_proto_in`]. The canvas element id and the root path are
/// board-level (generation + board path), independent of the placement
/// set or order; inner ids stay placement-namespaced.
/// Item 5: `scrolls` is the view-owned scroll registry — every scroller
/// is registered there by [`patch_scroll_handles`] (the registry's only
/// writer since the native emitter was deleted) with its custom metrics
/// override, and the canvas shares the registry's owner counter so router
/// sequences order against the board's `OwnerHitbox`.
/// Issue #42/#46: `player` carries the player-chrome input — `None`
/// builds no player chrome (every pre-issue-#42 path); when present,
/// EVERY resolved placement gets its three player buttons as next
/// siblings after the title overlay (always visible since issue #46).
#[cfg(test)]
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
    player: Option<PlayerChromeInput<'_>>,
) -> CustomCanvas {
    // Direct/test callers stay unculled: no viewport is supplied here.
    // They also get a standalone shaping cache (issue #61): the canvas
    // owns it from construction, and hosting the built canvas across
    // frames (the element is `Clone`, sharing the `Rc`) still caches.
    prototype_content_impl(
        project, board, board_path, rects, None, scale, content_w, content_h, generation, colors,
        scrolls, player, None, None,
    )
}

/// Production board-content entry with the project-owned frame-plan cache
/// (issues #58, #74: each entry holds the scale-independent plan AND the
/// converted subtree for one app-color fingerprint, served on hit when
/// the fingerprint matches) and the view-owned shaping cache (issue #61).
/// `content_revision` is the live bridge's invalidation boundary for
/// planning; editor-color changes invalidate only the cached conversion,
/// via the fingerprint comparison on hit.
/// `culling_viewport` uses the same shifted, unscaled logical space as
/// `rects`; `None` keeps the path unculled. `shaping_cache` is lent into
/// the built canvas so shaped lines survive across frames (the element is
/// rebuilt every render).
pub(crate) fn prototype_content_with_cache(
    project: &LoadedProject,
    board: &Board,
    board_path: &str,
    rects: &[PlacementRect],
    culling_viewport: Option<PlacementViewport>,
    scale: f32,
    content_w: f32,
    content_h: f32,
    generation: u64,
    colors: &ColorTokens,
    scrolls: &mut ScrollRegistry<'_>,
    player: Option<PlayerChromeInput<'_>>,
    plan_cache: &mut FramePlanCache,
    content_revision: u64,
    shaping_cache: &Rc<RefCell<ShapingCache>>,
) -> CustomCanvas {
    prototype_content_impl(
        project,
        board,
        board_path,
        rects,
        culling_viewport,
        scale,
        content_w,
        content_h,
        generation,
        colors,
        scrolls,
        player,
        Some((plan_cache, content_revision)),
        Some(shaping_cache),
    )
}

fn prototype_content_impl(
    project: &LoadedProject,
    board: &Board,
    board_path: &str,
    rects: &[PlacementRect],
    culling_viewport: Option<PlacementViewport>,
    scale: f32,
    content_w: f32,
    content_h: f32,
    generation: u64,
    colors: &ColorTokens,
    scrolls: &mut ScrollRegistry<'_>,
    player: Option<PlayerChromeInput<'_>>,
    mut plan_cache: Option<(&mut FramePlanCache, u64)>,
    shaping_cache: Option<&Rc<RefCell<ShapingCache>>>,
) -> CustomCanvas {
    #[cfg(test)]
    PROTOTYPE_CONTENT_CALLS.with(|c| c.set(c.get() + 1));
    // Every placement in board order; paint/hit order = tree order.
    // Each resolved placement's frame title overlay (issue #41) follows
    // its placement node as the next sibling, and (issue #46) its
    // always-visible player buttons follow as the next siblings after
    // the title — on narrow frames the strip overhangs left over the
    // title and the buttons paint above it (tree order).
    let mut children = Vec::with_capacity(board.frames.len() * 5);
    for (placement, rect) in board.frames.iter().zip(rects.iter()) {
        let id_prefix = placement_id_prefix(generation, board_path, &placement.id);
        // Issue #59 placement culling: decide BEFORE the FramePlanKey/cache
        // lookup and build whether this placement's resolved frame content
        // lies outside the culling viewport. Eligibility exactly matches
        // build_placement_impl's `(rect.resolved, frame)` resolved arm —
        // including the actual workspace frame lookup — so a stale
        // `rect.resolved` whose frame is missing stays on the rect-only
        // fallback path and is never culled. Unresolved/fallback placements
        // are ALWAYS built so their label chips survive. The intersection
        // keeps a narrow 1-screen-px hairline allowance (not a broad margin)
        // so a rect just offscreen still paints its outline at the edge.
        let culled = match &culling_viewport {
            Some(viewport) => {
                let resolved = rect.resolved
                    && project
                        .workspace
                        .frames
                        .iter()
                        .any(|(path, _)| path == &placement.frame);
                resolved && !viewport.intersects_with_hairline(rect, scale)
            }
            // None (first frame, fullscreen/direct callers): build everything.
            None => false,
        };
        if culled {
            // Skip build/diagnostics/patch_scroll_handles/placement-node push
            // for the offscreen resolved content. The retained scroll entries
            // (handle, offset, custom metrics, owner counter) are left
            // untouched, but their hitboxes are invalidated so fresh wheel
            // hit-testing cannot route to stale offscreen positions.
            scrolls.invalidate_placement_hitboxes(&placement.id);
        } else {
            let cache_context = plan_cache.as_mut().map(|(cache, content_revision)| {
                (
                    &mut **cache,
                    FramePlanKey::new(
                        generation,
                        *content_revision,
                        board_path,
                        &placement.frame,
                        &placement.id,
                    ),
                )
            });
            let mut build =
                build_placement_impl(project, &id_prefix, placement, rect, colors, cache_context);
            // Per-placement plan diagnostics log (preserved): runs after
            // build_placement, so even the defensive-guard
            // PrototypeUnsupported entry would be logged too.
            super::log_render_diagnostics(&build.diags, &id_prefix);
            // Item 5: register every scroller in the shared registry and wire
            // the retained runtime state (handle, owner hitbox state, metrics
            // override) into the scroll plans. patch_scroll_handles is the
            // registry's only writer since the native emitter was deleted;
            // with a single total engine no override-clearing semantics are
            // needed. Patched per placement inside the build loop (issue
            // #42): the entry records its owning placement id for the
            // router's play gate and the reset action. Chrome siblings carry
            // no scrollers, so patching only the placement node is
            // equivalent to patching the whole child list.
            patch_scroll_handles(&mut build.node, scrolls, &placement.id);
            children.push(build.node);
        }
        // Chrome still runs inline in its current relative order for CULLED
        // placements too (no early-continue): the frame title overlay and
        // the always-visible player buttons are built for every resolved
        // placement and keep painting/publishing player hits even offscreen.
        if let Some(title) =
            frame_title_chrome(&project.workspace, &id_prefix, placement, rect, colors)
        {
            children.push(title);
        }
        // Issue #46: always-visible player chrome for every resolved
        // placement (player_controls_chrome builds no nodes for
        // unresolved ones).
        if let Some(player) = &player {
            let key = super::player::placement_key(board_path, &placement.id);
            let play_active = player.view_states.is_play_active(&key);
            children.extend(player_controls_chrome(
                &id_prefix,
                board_path,
                placement,
                rect,
                play_active,
                colors,
                player.hits.clone(),
            ));
        }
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
    let canvas = CustomCanvas::new(
        custom_canvas_element_id(generation, board_path),
        scale,
        size(px(content_w), px(content_h)),
        root,
    )
    // Item 5: custom scroller prepaints allocate router sequences in
    // the same order space as the board's OwnerHitbox.
    .with_owner_counter(scrolls.owner_counter.clone());
    // Issue #61: the production hook lends the view-owned shaping cache
    // so shaped lines survive across frames; direct/test callers keep
    // the standalone cache `CustomCanvas::new` created.
    match shaping_cache {
        Some(cache) => canvas.with_shaping_cache(cache.clone()),
        None => canvas,
    }
}

/// Build the [`CustomCanvas`] for ONE frame placement (issue #42): the
/// content the native fullscreen window shows ([`super::fullscreen`]).
/// The placement renders at logical origin (0, 0) with its effective
/// viewport size, planned and converted through the same pipeline as
/// [`prototype_content`] (`build_placement`), at the caller's `scale`
/// (the letterbox fit scale). No title overlay, no label chip, no player
/// chrome: the fullscreen window shows ONLY the frame content.
///
/// Returns `None` when the placement's frame reference does not resolve
/// (the caller renders an identified fallback label — never a panic).
/// `scrolls` is the FULLSCREEN WINDOW'S OWN scroll registry (its own
/// retained entries and owner counter): hitboxes are window-scoped, so
/// the board window's registry must never be shared into another window
/// (its router would read the other window's hitboxes). Inner scroll
/// offsets therefore start at (0, 0) in the fullscreen session. Since
/// issue #46 step 2 the fullscreen window routes scroll gestures over
/// this registry through the same single-owner policy as the board
/// ([`super::fullscreen::FullscreenFrameView`]): the scrollers' registered
/// hitboxes feed its router, gated by the SHARED play flag (entering
/// fullscreen activated play on the board).
pub(crate) fn prototype_frame_content(
    project: &LoadedProject,
    board_path: &str,
    placement: &Placement,
    scale: f32,
    colors: &ColorTokens,
    scrolls: &mut ScrollRegistry<'_>,
    shaping_cache: &Rc<RefCell<ShapingCache>>,
) -> Option<CustomCanvas> {
    let frame = project
        .workspace
        .frames
        .iter()
        .find(|(path, _)| path == &placement.frame)
        .map(|(_, frame)| frame)?;
    let (w, h) = super::board_canvas::effective_viewport(placement, frame).size();
    let rect = PlacementRect {
        id: placement.id.clone(),
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
        label: String::new(),
        resolved: true,
    };
    // The fullscreen window is its own element-id space; a fixed
    // generation keeps ids stable across the session's frames.
    let id_prefix = placement_id_prefix(0, board_path, &placement.id);
    let mut build = build_placement(project, &id_prefix, placement, &rect, colors);
    super::log_render_diagnostics(&build.diags, &id_prefix);
    patch_scroll_handles(&mut build.node, scrolls, &placement.id);

    let mut content_style = base_style();
    content_style.display = Display::Flex;
    content_style.flex_direction = FlexDirection::Column;
    content_style.size = size(Length::from(px(w as f32)), Length::from(px(h as f32)));
    let root = ProtoNode::Box(ProtoBox {
        path: format!("{id_prefix}/fullscreen-content"),
        style: content_style,
        background: None,
        border: None,
        radius: 0.0,
        shadows: Vec::new(),
        clip_children: true,
        scroll: None,
        children: vec![build.node],
    });
    Some(
        CustomCanvas::new(
            namespaced_element_id(&id_prefix, "fullscreen-canvas"),
            scale,
            size(px(w as f32), px(h as f32)),
            root,
        )
        .with_owner_counter(scrolls.owner_counter.clone())
        // Issue #61: the fullscreen view lends its own shaping cache so
        // shaped lines survive across its frames too.
        .with_shaping_cache(shaping_cache.clone()),
    )
}

/// Item 5: register one built subtree's scrollers in the view-owned
/// scroll registry and wire the retained runtime state into their
/// [`ProtoScroll`] plans. Since canvas-engine migration phase 3 this is
/// the registry's ONLY writer (the native Div emitter is deleted):
/// entries are created here on first use and REUSED across frames (same
/// retained handle — scroll position survives frames and tab switches; a
/// successful project open resets the registry at the generation
/// boundary). The entry's custom-metrics override is set to the plan's
/// shared metrics `Rc`s, which the scroller's prepaint publishes every
/// frame. No clearing semantics are needed anymore: with a single engine
/// there is no second writer and no fallback frame that skips registry
/// writes — [`prototype_content`] is total and re-publishes the override
/// for every scroller it builds, every frame.
fn patch_scroll_handles(
    node: &mut ProtoNode,
    scrolls: &mut ScrollRegistry<'_>,
    placement_id: &str,
) {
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
                        placement_id: placement_id.to_string(),
                        owner: Rc::new(RefCell::new(OwnerHitState::default())),
                        custom_metrics: None,
                    });
                // Refresh the mode and placement on REUSE as well as on
                // insert: identical to the old semantics and unreachable
                // in practice with static IR (a node's overflow axis and
                // owning placement never change between frames), but
                // harmless — and it keeps the entry correct if conversion
                // ever becomes dynamic.
                entry.mode = scroll.mode;
                entry.placement_id = placement_id.to_string();
                // Issue #74 review: `ProtoScroll`'s derived `Clone` SHARES
                // the metrics `Rc`s, so a conversion-cache hit's cloned
                // subtree would alias the cached original's metrics and
                // every prepaint publish would write through into the
                // cached copy. Pre-#74 every frame carried freshly
                // converted (default) metrics; restore that exactly by
                // assigning FRESH metrics to the tree node every frame
                // BEFORE aliasing them into the registry entry. The
                // cached original keeps its pristine conversion-time
                // `Rc`s; the entry, this frame's tree and the native
                // scrollbar handle share the fresh `Rc`s, so the prepaint
                // publish stays visible to every reader. Nothing reads
                // metric VALUES between build and prepaint (the scrollbar
                // handle reads them in its own prepaint, after this
                // scroller's publish), so the fresh defaults are never
                // observed stale.
                scroll.metrics = CustomScrollMetrics::default();
                entry.custom_metrics = Some(scroll.metrics.clone());
                scroll.handle = entry.handle.clone();
                scroll.owner = entry.owner.clone();
            }
            for child in &mut b.children {
                patch_scroll_handles(child, scrolls, placement_id);
            }
        }
        ProtoNode::Group(g) => {
            for child in &mut g.children {
                patch_scroll_handles(child, scrolls, placement_id);
            }
        }
        ProtoNode::Text(_) | ProtoNode::Chrome(_) | ProtoNode::Image(_) => {}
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
    use super::super::frame_plan::BorderPaint;
    use super::super::presentation::BorderLineStyle;
    use super::*;
    use gpui_kit::{point, px, size};

    fn logical_rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    // -- Issue #33 node-level highlight matching (pure helpers) --

    fn paint_node(path: &str, screen: Bounds<Pixels>, children: Vec<PaintNode>) -> PaintNode {
        PaintNode {
            path: path.to_string(),
            screen,
            paint: NodePaint::Group,
            shaped: None,
            scrollbar: None,
            children,
            culled: false,
        }
    }

    /// find_node_highlight_rect matches the raw node path only inside
    /// the selected placement's subtree: two placements of the same
    /// frame share raw node paths, and only the selected placement may
    /// match.
    #[test]
    fn node_highlight_rect_matches_hierarchically_inside_the_placement() {
        // Two placements of the same frame: identical raw node paths.
        let placement_a = paint_node(
            "g0::a/placement",
            logical_rect(0.0, 0.0, 600.0, 400.0),
            vec![paint_node(
                "root/content",
                logical_rect(10.0, 10.0, 200.0, 100.0),
                vec![],
            )],
        );
        let placement_b = paint_node(
            "g0::b/placement",
            logical_rect(700.0, 0.0, 600.0, 400.0),
            vec![paint_node(
                "root/content",
                logical_rect(710.0, 10.0, 200.0, 100.0),
                vec![],
            )],
        );
        let tree = paint_node(
            "canvas",
            logical_rect(0.0, 0.0, 1400.0, 900.0),
            vec![placement_a, placement_b],
        );

        // Selecting the node in placement B returns B's rect, not A's.
        let rect_b = find_node_highlight_rect(&tree, "g0::b/placement", "root/content")
            .expect("node rect inside placement B");
        assert_eq!(rect_b, logical_rect(710.0, 10.0, 200.0, 100.0));

        // Selecting the same raw path in placement A returns A's rect.
        let rect_a = find_node_highlight_rect(&tree, "g0::a/placement", "root/content")
            .expect("node rect inside placement A");
        assert_eq!(rect_a, logical_rect(10.0, 10.0, 200.0, 100.0));

        // Unknown placement box or unknown node path: no highlight.
        assert_eq!(
            find_node_highlight_rect(&tree, "g0::c/placement", "root/content"),
            None
        );
        assert_eq!(
            find_node_highlight_rect(&tree, "g0::a/placement", "root/missing"),
            None
        );
    }

    /// A culled subtree never yields a highlight rect.
    #[test]
    fn node_highlight_rect_skips_culled_subtrees() {
        let mut culled_placement = paint_node(
            "g0::a/placement",
            logical_rect(0.0, 0.0, 600.0, 400.0),
            vec![paint_node(
                "root/content",
                logical_rect(10.0, 10.0, 200.0, 100.0),
                vec![],
            )],
        );
        culled_placement.culled = true;
        let tree = paint_node(
            "canvas",
            logical_rect(0.0, 0.0, 1400.0, 900.0),
            vec![culled_placement],
        );
        assert_eq!(
            find_node_highlight_rect(&tree, "g0::a/placement", "root/content"),
            None
        );
    }

    // -- Issue #33 selection overlay (pure helpers) --

    /// The geometry label divides screen px by the zoom scale into
    /// board-logical units, rounds to a tenth and strips trailing ".0".
    #[test]
    fn geometry_label_text_divides_screen_px_by_the_zoom_scale() {
        // Scale 2: screen px halve into board-logical units.
        assert_eq!(
            geometry_label_text(logical_rect(100.0, 50.0, 200.0, 80.0), 2.0),
            "50, 25 · 100 × 40"
        );
        // Scale 1 passes values through; whole units read as integers.
        assert_eq!(
            geometry_label_text(logical_rect(10.0, 20.0, 30.0, 40.0), 1.0),
            "10, 20 · 30 × 40"
        );
        // Fractional units round to a tenth (exact binary fractions).
        assert_eq!(
            geometry_label_text(logical_rect(10.25, 0.5, 2.5, 1.0), 1.0),
            "10.3, 0.5 · 2.5 × 1"
        );
        // A zero scale never divides by zero.
        assert_eq!(
            geometry_label_text(logical_rect(10.0, 20.0, 30.0, 40.0), 0.0),
            "10, 20 · 30 × 40"
        );
    }

    /// The label chip sits above the rect unless that would cross the
    /// content mask's top edge, in which case it flips below.
    #[test]
    fn geometry_label_origin_flips_below_near_the_top_edge() {
        let rect = logical_rect(100.0, 100.0, 200.0, 50.0);
        let label = size(px(80.0), px(20.0));
        // Plenty of space above (min_y = 0): above the rect,
        // left-aligned with its left edge.
        assert_eq!(
            geometry_label_origin(rect, label, 4.0, 0.0),
            point(px(100.0), px(76.0))
        );
        // Near the top edge (min_y = 90): below the rect instead.
        assert_eq!(
            geometry_label_origin(rect, label, 4.0, 90.0),
            point(px(100.0), px(154.0))
        );
    }

    /// Parent guides span from the node's edges to the parent's edges
    /// and are skipped when the span is not positive.
    #[test]
    fn parent_guide_lines_span_from_the_node_edges_to_the_parent_edges() {
        let parent = logical_rect(10.0, 20.0, 300.0, 200.0);
        let node = logical_rect(50.0, 60.0, 100.0, 40.0);
        assert_eq!(
            parent_guide_lines(node, Some(parent)),
            vec![
                // Vertical: at the node's left edge, parent top → node top.
                logical_rect(50.0, 20.0, 1.0, 40.0),
                // Horizontal: at the node's top edge, parent left → node left.
                logical_rect(10.0, 60.0, 40.0, 1.0),
            ]
        );
        // Unknown parent: no guides.
        assert!(parent_guide_lines(node, None).is_empty());
        // Identical rects: no positive span, no guides.
        assert!(parent_guide_lines(node, Some(node)).is_empty());
        // Parent top edge below the node's top edge (non-containing):
        // only the positive horizontal span survives.
        let shifted = logical_rect(10.0, 100.0, 300.0, 200.0);
        assert_eq!(
            parent_guide_lines(node, Some(shifted)),
            vec![logical_rect(10.0, 60.0, 40.0, 1.0)]
        );
    }

    /// Dash tiles run along the line's long axis and clip the final
    /// dash to the line's end.
    #[test]
    fn dash_tiles_tile_the_long_axis_and_clip_the_last_dash() {
        // Horizontal line, 10px long, dash 4 gap 3: dashes at 0..4 and
        // 7..10 (the second dash is clipped from 11 to the line end).
        let line = logical_rect(10.0, 20.0, 10.0, 1.0);
        assert_eq!(
            dash_tiles(line, 4.0, 3.0),
            vec![
                logical_rect(10.0, 20.0, 4.0, 1.0),
                logical_rect(17.0, 20.0, 3.0, 1.0),
            ]
        );
        // Vertical line tiles along y.
        let vline = logical_rect(10.0, 20.0, 1.0, 9.0);
        assert_eq!(
            dash_tiles(vline, 4.0, 3.0),
            vec![
                logical_rect(10.0, 20.0, 1.0, 4.0),
                logical_rect(10.0, 27.0, 1.0, 2.0),
            ]
        );
        // Degenerate inputs tile nothing.
        assert!(dash_tiles(logical_rect(0.0, 0.0, 0.0, 0.0), 4.0, 3.0).is_empty());
        assert!(dash_tiles(line, 0.0, 3.0).is_empty());
    }

    /// The selection geometry walk collects the node rect, the
    /// paint-tree parent rect and the direct children's rects, skipping
    /// culled children.
    #[test]
    fn node_selection_geometry_collects_parent_and_child_rects() {
        let mut culled_child = paint_node(
            "root/content/culled",
            logical_rect(80.0, 20.0, 50.0, 20.0),
            vec![],
        );
        culled_child.culled = true;
        let placement = paint_node(
            "g0::a/placement",
            logical_rect(0.0, 0.0, 600.0, 400.0),
            vec![paint_node(
                "root/content",
                logical_rect(10.0, 10.0, 200.0, 100.0),
                vec![
                    paint_node(
                        "root/content/child",
                        logical_rect(20.0, 20.0, 50.0, 20.0),
                        vec![],
                    ),
                    culled_child,
                ],
            )],
        );
        let tree = paint_node(
            "canvas",
            logical_rect(0.0, 0.0, 1400.0, 900.0),
            vec![placement],
        );

        let geometry = find_node_selection_geometry(&tree, "g0::a/placement", "root/content")
            .expect("geometry inside the placement");
        assert_eq!(geometry.rect, logical_rect(10.0, 10.0, 200.0, 100.0));
        assert_eq!(
            geometry.parent_rect,
            Some(logical_rect(0.0, 0.0, 600.0, 400.0))
        );
        // The culled child yields no outline rect.
        assert_eq!(
            geometry.child_rects,
            vec![logical_rect(20.0, 20.0, 50.0, 20.0)]
        );

        // Unknown node path: no geometry.
        assert!(find_node_selection_geometry(&tree, "g0::a/placement", "root/missing").is_none());
        // A culled placement subtree yields no geometry either.
        let mut culled_placement = paint_node(
            "g0::a/placement",
            logical_rect(0.0, 0.0, 600.0, 400.0),
            vec![paint_node(
                "root/content",
                logical_rect(10.0, 10.0, 200.0, 100.0),
                vec![],
            )],
        );
        culled_placement.culled = true;
        let culled_tree = paint_node(
            "canvas",
            logical_rect(0.0, 0.0, 1400.0, 900.0),
            vec![culled_placement],
        );
        assert!(
            find_node_selection_geometry(&culled_tree, "g0::a/placement", "root/content").is_none()
        );
    }

    // -- Issue #78 frame-time harness statistics (pure helpers) --
    //
    // Placed in the OUTER test module (not the driver-gated
    // `window_tests`) so plain `cargo test` covers them; the driver-gated
    // harness test imports them via `use super::*`.

    /// Median of microsecond samples (issue #78 harness): the middle
    /// value of the sorted samples, or the integer mean of the two
    /// middle values for an even count. Panics on an empty slice.
    fn median_us(samples: &[u128]) -> u128 {
        assert!(!samples.is_empty(), "median of an empty sample set");
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let mid = sorted.len() / 2;
        if sorted.len() % 2 == 1 {
            sorted[mid]
        } else {
            (sorted[mid - 1] + sorted[mid]) / 2
        }
    }

    /// Closest-observation percentile of microsecond samples (issue #78
    /// harness) — NOT nearest-rank: the sorted sample at index
    /// `round(p * (len - 1))`, so `p = 0.0` is the min and `p = 1.0` is
    /// the max. Panics on an empty slice or `p` outside `0.0..=1.0`.
    fn percentile_us(samples: &[u128], p: f64) -> u128 {
        assert!(!samples.is_empty(), "percentile of an empty sample set");
        assert!((0.0..=1.0).contains(&p), "percentile p out of range: {p}");
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        sorted[(p * (sorted.len() - 1) as f64).round() as usize]
    }

    /// Format microseconds as milliseconds with two decimals for the
    /// harness eprintln lines (issue #78).
    fn ms(us: u128) -> String {
        format!("{:.2}", us as f64 / 1000.0)
    }

    #[test]
    fn frame_time_stats_median_percentile_and_ms() {
        // Median: odd count takes the middle; even count averages the
        // two middle values (integer mean).
        assert_eq!(median_us(&[5]), 5);
        assert_eq!(median_us(&[3, 1, 2]), 2);
        assert_eq!(median_us(&[1, 3]), 2);
        assert_eq!(median_us(&[10, 1, 5, 3]), 4);
        assert_eq!(median_us(&[7, 7, 7, 7]), 7);
        // Percentile: closest-observation rank on the sorted samples;
        // the extremes are the min and max.
        let samples: Vec<u128> = (1..=10).collect();
        assert_eq!(percentile_us(&samples, 0.0), 1);
        assert_eq!(percentile_us(&samples, 1.0), 10);
        assert_eq!(percentile_us(&samples, 0.5), 6); // round(0.5 * 9) = 5 -> sorted[5]
        assert_eq!(percentile_us(&samples, 0.9), 9); // round(0.9 * 9) = 8 -> sorted[8]
        assert_eq!(percentile_us(&[42], 0.37), 42);
        // Unsorted input is sorted internally.
        assert_eq!(percentile_us(&[10, 1, 5, 3], 1.0), 10);
        assert_eq!(median_us(&[10, 1, 5, 3]), 4);
        // Millisecond formatting for the report lines.
        assert_eq!(ms(0), "0.00");
        assert_eq!(ms(1234), "1.23");
        assert_eq!(ms(1_000_000), "1000.00");
    }

    // -- Issue #80 live frame-time probe (pure data structure) --
    //
    // Placed in the OUTER test module so plain `cargo test` covers the
    // probe without a window; the driver-gated production tests in
    // `super::super` (mod.rs) cover the window wiring.

    /// Drive one full frame with known phase durations: opens the
    /// in-flight entry (build) and fills its element phases. The entry
    /// is COMPLETED (pushed into the ring) only by the NEXT
    /// `begin_frame_time` call.
    fn record_frame(probe: &LiveFrameProbe, build_us: u64, phase_us: u64) {
        probe.begin_frame_time(Duration::from_micros(build_us));
        probe.record_request_layout_time(Duration::from_micros(phase_us));
        probe.record_prepaint_time(Duration::from_micros(phase_us));
        probe.record_compute_layout_time(Duration::from_micros(phase_us));
        probe.record_paint_time(Duration::from_micros(phase_us));
    }

    #[test]
    fn live_probe_is_inert_while_disabled() {
        let probe = LiveFrameProbe::new();
        assert!(!probe.is_enabled());
        // Every recording site is a no-op while disabled: no entries,
        // no median.
        record_frame(&probe, 100, 50);
        assert!(probe.snapshot().is_empty());
        assert!(probe.median_times(30).is_none());
    }

    #[test]
    fn live_probe_ring_holds_completed_frames_only() {
        let probe = LiveFrameProbe::new();
        probe.set_enabled(true);
        // One frame recorded: the entry is still IN FLIGHT (its phases
        // are filled after the render returns), so the ring is empty —
        // the HUD's "waiting for frames" branch is live on frame one.
        record_frame(&probe, 100, 50);
        assert!(probe.snapshot().is_empty());
        assert!(probe.median_times(30).is_none());
        // The second begin closes the first frame into the ring.
        record_frame(&probe, 200, 60);
        let frames = probe.snapshot();
        assert_eq!(frames.len(), 1);
        // Entry ownership: the closed entry owns the PREVIOUS frame's
        // build and phases.
        assert_eq!(frames[0].phases.build, Duration::from_micros(100));
        assert_eq!(frames[0].phases.request_layout, Duration::from_micros(50));
        // cpu_work = build + request_layout + prepaint + paint
        // (compute_layout is a sub-split of prepaint, not added).
        assert_eq!(frames[0].cpu_work(), Duration::from_micros(100 + 3 * 50));
        // The in-flight second frame (build 200) is NOT in the ring.
        record_frame(&probe, 300, 70);
        let frames = probe.snapshot();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1].phases.build, Duration::from_micros(200));
    }

    #[test]
    fn live_probe_buffer_is_bounded_at_capacity() {
        let probe = LiveFrameProbe::new();
        probe.set_enabled(true);
        for index in 0..(LIVE_PROBE_CAPACITY * 2) {
            record_frame(&probe, index as u64, 0);
        }
        let frames = probe.snapshot();
        // 2*CAPACITY begins close 2*CAPACITY-1 entries; the ring keeps
        // the most recent CAPACITY of them.
        assert_eq!(frames.len(), LIVE_PROBE_CAPACITY);
        assert_eq!(
            frames.first().unwrap().phases.build,
            Duration::from_micros((LIVE_PROBE_CAPACITY - 1) as u64)
        );
        assert_eq!(
            frames.last().unwrap().phases.build,
            Duration::from_micros((LIVE_PROBE_CAPACITY * 2 - 2) as u64)
        );
        // The newest begin (build 2*CAPACITY-1) is still in flight and
        // never appears in the ring.
        assert!(frames.iter().all(|frame| frame.phases.build
            < Duration::from_micros((LIVE_PROBE_CAPACITY * 2 - 1) as u64)));
    }

    #[test]
    fn live_probe_median_excludes_the_in_flight_entry() {
        let probe = LiveFrameProbe::new();
        probe.set_enabled(true);
        // Builds 10, 20, 30 complete into the ring; the fourth begin
        // (build 1000) stays in flight. If the in-flight entry leaked
        // into the median, the upper median of [10, 20, 30, 1000]
        // would be 30; the correct ring-only median of [10, 20, 30]
        // is 20.
        for build_us in [10, 20, 30, 1000] {
            record_frame(&probe, build_us, 5);
        }
        let median = probe.median_times(30).expect("median of 3 frames");
        assert_eq!(median.phases.build, Duration::from_micros(20));
        assert_eq!(median.phases.request_layout, Duration::from_micros(5));
        assert_eq!(median.phases.prepaint, Duration::from_micros(5));
        assert_eq!(median.phases.compute_layout, Duration::from_micros(5));
        assert_eq!(median.phases.paint, Duration::from_micros(5));
        // Even count takes the upper middle value: window 2 over the
        // ring [10, 20, 30] selects [20, 30] -> 30.
        let recent = probe.median_times(2).expect("median of last 2");
        assert_eq!(recent.phases.build, Duration::from_micros(30));
    }

    #[test]
    fn live_probe_median_times_handles_empty_and_zero_window() {
        let probe = LiveFrameProbe::new();
        probe.set_enabled(true);
        // Empty ring: None, no panic (review P3).
        assert!(probe.median_times(30).is_none());
        assert!(probe.median_times(0).is_none());
        record_frame(&probe, 100, 50);
        record_frame(&probe, 100, 50);
        // Zero window selects no entries: None, no panic (review P3).
        assert!(probe.median_times(0).is_none());
        assert!(probe.median_times(30).is_some());
    }

    #[test]
    fn live_probe_frame_interval_measured_on_close_and_gaps_excluded() {
        let probe = LiveFrameProbe::new();
        probe.set_enabled(true);
        record_frame(&probe, 100, 50);
        record_frame(&probe, 100, 50);
        let frames = probe.snapshot();
        assert_eq!(frames.len(), 1);
        // The closed entry's interval is the wall delta between the
        // two begins — small here, so it is recorded.
        let interval = frames[0]
            .frame_interval
            .expect("no gap between quick begins");
        assert!(interval < Duration::from_secs(5));
        // A span above the gap threshold (home screen, occlusion —
        // simulated with a sleep) is excluded from the interval
        // statistic (review P2b) while the phases stay valid.
        std::thread::sleep(Duration::from_millis(300));
        record_frame(&probe, 100, 50);
        let frames = probe.snapshot();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1].frame_interval, None, "gap interval excluded");
        assert_eq!(frames[1].phases.build, Duration::from_micros(100));
        // The median interval ignores the gap entry.
        let median = probe.median_times(30).expect("median");
        assert!(median.frame_interval.is_some());
    }

    #[test]
    fn live_probe_enable_transition_clears_ring_and_in_flight() {
        let probe = LiveFrameProbe::new();
        probe.set_enabled(true);
        record_frame(&probe, 100, 50);
        record_frame(&probe, 100, 50);
        assert_eq!(probe.snapshot().len(), 1);
        // Disabling clears ring AND in-flight; re-enabling starts a
        // fresh session whose first closed entry measures a real
        // interval (no gap pollution across the toggle).
        probe.set_enabled(false);
        assert!(probe.snapshot().is_empty());
        probe.set_enabled(true);
        assert!(probe.snapshot().is_empty());
        record_frame(&probe, 100, 50);
        assert!(probe.snapshot().is_empty(), "first frame still in flight");
        record_frame(&probe, 100, 50);
        let frames = probe.snapshot();
        assert_eq!(frames.len(), 1);
        assert!(frames[0].frame_interval.is_some());
        // Re-setting the same value is not a transition: the ring
        // survives.
        probe.set_enabled(true);
        assert_eq!(probe.snapshot().len(), 1);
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

    // -- issue #59 node-level cull math --------------------------------

    /// A box paint with no background/border, for cull tests.
    fn cull_box_paint(clip: bool, shadows: Vec<BoxShadow>) -> NodePaint {
        NodePaint::Box {
            background: None,
            border: None,
            radius: 0.0,
            shadows,
            clip_children: clip,
            scroll: None,
        }
    }

    fn cull_text_paint() -> NodePaint {
        NodePaint::Text(TextSpec {
            content: SharedString::from("x"),
            a11y_key: "x".into(),
            font_size: px(16.0),
            line_height: px(24.0),
            color: Hsla::from(gpui_kit::rgb(0x000000)),
            font: Font::default(),
            wrap: TextWrap::Wrap,
        })
    }

    fn cull_shadow(ox: f32, oy: f32, blur: f32, spread: f32, inset: bool) -> BoxShadow {
        BoxShadow {
            color: Hsla::from(gpui_kit::rgb(0x000000)),
            offset: point(px(ox), px(oy)),
            blur_radius: px(blur),
            spread_radius: px(spread),
            inset,
        }
    }

    #[test]
    fn shadow_bleed_none_or_inset_only_bleeds_nothing() {
        assert_eq!(shadow_bleed_screen(&[], 1.0, 2.0), [0.0; 4]);
        assert_eq!(
            shadow_bleed_screen(&[cull_shadow(4.0, 4.0, 8.0, 2.0, true)], 1.0, 2.0),
            [0.0; 4],
            "inset shadows never paint through paint_drop_shadows"
        );
    }

    #[test]
    fn shadow_bleed_replicates_gpui_primitive_bounds() {
        // GPUI paint_drop_shadows (window.rs:5360-5391): shape =
        // (bounds + offset).dilate(spread) cover-rounded outward (≤ 1
        // device px per side), primitive = shape.dilate(3 * blur *
        // display_scale). At zoom 1.0, dsf 2.0, offset (4, 4), blur 8,
        // spread 2: tail = 2 + 24 + 0.5 = 26.5; the sides the offset
        // points at gain the offset magnitude.
        let bleed = shadow_bleed_screen(&[cull_shadow(4.0, 4.0, 8.0, 2.0, false)], 1.0, 2.0);
        assert_eq!(bleed, [26.5, 30.5, 30.5, 26.5]);
        // A negative offset bleeds the opposite sides.
        let bleed = shadow_bleed_screen(&[cull_shadow(-4.0, -4.0, 8.0, 2.0, false)], 1.0, 2.0);
        assert_eq!(bleed, [30.5, 26.5, 26.5, 30.5]);
    }

    #[test]
    fn shadow_bleed_scales_metrics_with_zoom_not_cover_rounding() {
        // At zoom 2.0 the offset/blur/spread double; the cover term
        // stays one DEVICE px (0.5 screen px at dsf 2.0):
        // tail = 4 + 48 + 0.5 = 52.5.
        let bleed = shadow_bleed_screen(&[cull_shadow(4.0, 4.0, 8.0, 2.0, false)], 2.0, 2.0);
        assert_eq!(bleed, [52.5, 60.5, 60.5, 52.5]);
        // A larger display scale shrinks the cover term in screen px.
        let bleed = shadow_bleed_screen(&[cull_shadow(0.0, 0.0, 0.0, 0.0, false)], 1.0, 4.0);
        assert_eq!(bleed, [0.25; 4]);
    }

    #[test]
    fn shadow_bleed_takes_the_per_side_max_over_shadows() {
        let bleed = shadow_bleed_screen(
            &[
                cull_shadow(0.0, 10.0, 0.0, 0.0, false),
                cull_shadow(0.0, -3.0, 5.0, 0.0, false),
            ],
            1.0,
            1.0,
        );
        // dsf 1.0 → cover 1.0. First shadow: bottom 10+1 = 11, others 1.
        // Second: tail 15+1 = 16, top 3+16 = 19. Per-side max wins.
        assert_eq!(bleed, [19.0, 16.0, 16.0, 16.0]);
    }

    #[test]
    fn box_cull_extent_adds_bleed_then_safety_margin() {
        // The layout_gallery `$shadow.menu` metrics (offset 0/8, blur 24,
        // spread 0) — the maximal shadow in the example fixtures.
        let screen = logical_rect(100.0, 100.0, 50.0, 50.0);
        let extent = box_cull_extent(screen, &[cull_shadow(0.0, 8.0, 24.0, 0.0, false)], 1.0, 2.0);
        // bleed: tail = 72 + 0.5 = 72.5; bottom = 8 + 72.5 = 80.5;
        // top/right/left = 72.5. Then the 2.0 safety margin per side.
        assert_eq!(extent.origin.x.as_f32(), 100.0 - 72.5 - 2.0);
        assert_eq!(extent.origin.y.as_f32(), 100.0 - 72.5 - 2.0);
        assert_eq!(extent.size.width.as_f32(), 50.0 + 2.0 * (72.5 + 2.0));
        assert_eq!(
            extent.size.height.as_f32(),
            50.0 + (72.5 + 2.0) + (80.5 + 2.0)
        );
        // No shadows: just the safety margin.
        let extent = box_cull_extent(screen, &[], 1.0, 2.0);
        assert_eq!(extent.origin.x.as_f32(), 100.0 - CULL_SAFETY_MARGIN_SCREEN);
        assert_eq!(
            extent.size.width.as_f32(),
            50.0 + 2.0 * CULL_SAFETY_MARGIN_SCREEN
        );
    }

    #[test]
    fn text_cull_extent_covers_glyph_band_and_hitbox_rect() {
        let screen = logical_rect(100.0, 100.0, 50.0, 20.0);
        let margin = 16.0 * TEXT_OVERHANG_EM + CULL_SAFETY_MARGIN_SCREEN;
        // Empty glyph band: just the screen rect plus the allowance.
        let extent = text_cull_extent(screen, 0.0, 0.0, px(16.0), 1.0);
        assert_eq!(extent.origin.x.as_f32(), 100.0 - margin);
        assert_eq!(extent.size.width.as_f32(), 50.0 + 2.0 * margin);
        // nowrap overflow: the glyph band extends past the narrow box and
        // bounds the right edge.
        let extent = text_cull_extent(screen, 500.0, 20.0, px(16.0), 1.0);
        assert_eq!(extent.size.width.as_f32(), 500.0 + 2.0 * margin);
        // A wider hitbox rect than the band keeps its own right edge.
        let wide = logical_rect(100.0, 100.0, 800.0, 20.0);
        let extent = text_cull_extent(wide, 500.0, 20.0, px(16.0), 1.0);
        assert_eq!(extent.size.width.as_f32(), 800.0 + 2.0 * margin);
        // Zoom scales the overhang allowance; the band arrives
        // pre-scaled from the caller.
        let extent = text_cull_extent(screen, 500.0, 40.0, px(16.0), 2.0);
        let margin2 = 16.0 * 2.0 * TEXT_OVERHANG_EM + CULL_SAFETY_MARGIN_SCREEN;
        assert_eq!(extent.size.height.as_f32(), 40.0 + 2.0 * margin2);
    }

    #[test]
    fn image_cull_extent_is_screen_plus_safety_margin() {
        let screen = logical_rect(10.0, 20.0, 30.0, 40.0);
        let extent = image_cull_extent(screen);
        assert_eq!(extent.origin.x.as_f32(), 10.0 - CULL_SAFETY_MARGIN_SCREEN);
        assert_eq!(extent.origin.y.as_f32(), 20.0 - CULL_SAFETY_MARGIN_SCREEN);
        assert_eq!(
            extent.size.width.as_f32(),
            30.0 + 2.0 * CULL_SAFETY_MARGIN_SCREEN
        );
        assert_eq!(
            extent.size.height.as_f32(),
            40.0 + 2.0 * CULL_SAFETY_MARGIN_SCREEN
        );
    }

    #[test]
    fn node_culls_excludes_non_cullable_categories() {
        let window = logical_rect(0.0, 0.0, 800.0, 600.0);
        let far_outside = logical_rect(5000.0, 5000.0, 100.0, 100.0);
        // Groups never cull: overflow-visible children may paint outside.
        assert!(!node_culls(
            &NodePaint::Group,
            false,
            far_outside,
            None,
            1.0,
            2.0,
            window
        ));
        // Non-clipping boxes never cull (same reason).
        assert!(!node_culls(
            &cull_box_paint(false, vec![]),
            false,
            far_outside,
            None,
            1.0,
            2.0,
            window
        ));
        // Scroller-containing subtrees never cull: retained router
        // hitboxes/metrics/scrollbar phases must keep running.
        assert!(!node_culls(
            &cull_box_paint(true, vec![]),
            true,
            far_outside,
            None,
            1.0,
            2.0,
            window
        ));
        // Chrome never culls (defensive arm; chrome early-returns in
        // prepaint_tree before the decision is ever reached).
        let chrome = NodePaint::Chrome(ProtoChrome {
            path: "c".into(),
            offset_screen: (0.0, 0.0),
            kind: ChromeKind::LabelChip(LabelChipPlan {
                text: SharedString::from("x"),
                chip_bg: Hsla::from(gpui_kit::rgb(0xffffff)),
                text_color: Hsla::from(gpui_kit::rgb(0x000000)),
                padding_rem: 0.25,
                font_size_rem: 1.0,
                line_height_rem: 1.25,
                font: Font::default(),
            }),
        });
        assert!(!node_culls(
            &chrome,
            false,
            far_outside,
            None,
            1.0,
            2.0,
            window
        ));
        // Text without shaped lines stays unculled (defensive arm: text
        // is always shaped before the decision in the real flow).
        assert!(!node_culls(
            &cull_text_paint(),
            false,
            far_outside,
            None,
            1.0,
            2.0,
            window
        ));
    }

    #[test]
    fn node_culls_culls_clipping_boxes_only_when_fully_outside() {
        let window = logical_rect(0.0, 0.0, 800.0, 600.0);
        let inside = logical_rect(100.0, 100.0, 50.0, 50.0);
        let outside = logical_rect(5000.0, 5000.0, 100.0, 100.0);
        assert!(!node_culls(
            &cull_box_paint(true, vec![]),
            false,
            inside,
            None,
            1.0,
            2.0,
            window
        ));
        assert!(node_culls(
            &cull_box_paint(true, vec![]),
            false,
            outside,
            None,
            1.0,
            2.0,
            window
        ));
        // Partial overlap keeps the node alive.
        let partial = logical_rect(780.0, 100.0, 50.0, 50.0);
        assert!(!node_culls(
            &cull_box_paint(true, vec![]),
            false,
            partial,
            None,
            1.0,
            2.0,
            window
        ));
        // An empty cull window culls everything cullable (nothing is
        // visible; today everything would be fully clipped anyway).
        let empty = logical_rect(0.0, 0.0, 0.0, 0.0);
        assert!(node_culls(
            &cull_box_paint(true, vec![]),
            false,
            inside,
            None,
            1.0,
            2.0,
            empty
        ));
    }

    #[test]
    fn node_culls_keeps_edge_touching_nodes_alive() {
        let window = logical_rect(0.0, 0.0, 800.0, 600.0);
        // Right edge exactly at the window's left edge (x = 0): bare
        // rects do not intersect (strict inequality), but the safety
        // margin dilation keeps the node alive.
        let touching = logical_rect(-50.0, 100.0, 50.0, 50.0);
        assert!(!node_culls(
            &cull_box_paint(true, vec![]),
            false,
            touching,
            None,
            1.0,
            2.0,
            window
        ));
        // Half a px past the margin: truly invisible, culled.
        let beyond = logical_rect(-50.0 - CULL_SAFETY_MARGIN_SCREEN - 0.5, 100.0, 50.0, 50.0);
        assert!(node_culls(
            &cull_box_paint(true, vec![]),
            false,
            beyond,
            None,
            1.0,
            2.0,
            window
        ));
    }

    #[test]
    fn node_culls_keeps_boxes_whose_shadow_bleeds_into_the_window() {
        let window = logical_rect(0.0, 0.0, 800.0, 600.0);
        let bleed = shadow_bleed_screen(&[cull_shadow(0.0, 8.0, 24.0, 0.0, false)], 1.0, 2.0);
        let bottom_bleed = bleed[2] + CULL_SAFETY_MARGIN_SCREEN;
        // Box fully above the window; the shadow reaches 5px past the
        // window's top edge, so the box must NOT be culled.
        let box_y = -20.0 - bottom_bleed + 5.0;
        let screen = logical_rect(100.0, box_y, 50.0, 20.0);
        assert!(!node_culls(
            &cull_box_paint(true, vec![cull_shadow(0.0, 8.0, 24.0, 0.0, false)]),
            false,
            screen,
            None,
            1.0,
            2.0,
            window
        ));
        // The same box without the shadow is fully outside: culled.
        assert!(node_culls(
            &cull_box_paint(true, vec![]),
            false,
            screen,
            None,
            1.0,
            2.0,
            window
        ));
        // Pushed further up than the bleed reaches: culled even with the
        // shadow.
        let far = logical_rect(100.0, box_y - bottom_bleed - 10.0, 50.0, 20.0);
        assert!(node_culls(
            &cull_box_paint(true, vec![cull_shadow(0.0, 8.0, 24.0, 0.0, false)]),
            false,
            far,
            None,
            1.0,
            2.0,
            window
        ));
    }

    #[test]
    fn plan_to_proto_skips_hidden_but_converts_placeholder() {
        // Hidden stays absent (strict false visibility).
        assert!(plan_to_proto_in(&NodePlan::Hidden, &col_parent(), 1.0).is_none());
        // Item 4: placeholders CONVERT to identified content instead of
        // being silently skipped — mirroring production's emit_node
        // placeholder arm (flex column, centered, gap 4, padding 8,
        // 1px dashed border, one label child).
        let colors = ColorTokens::light();
        let Some(ProtoNode::Box(b)) = plan_to_proto_with_colors(
            &NodePlan::Placeholder {
                element_id: "x".into(),
                label: "y".into(),
            },
            &col_parent(),
            1.0,
            ConvertColors {
                placeholder_text: colors.foreground,
            },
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
        assert_eq!(border.logical_widths, [1.0; 4]);
        assert_eq!(border.style, gpui_kit::BorderStyle::Dashed);
        assert_eq!(border.space, BorderSpace::Logical);
        assert_eq!(
            b.style.border_widths,
            Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)))
        );
        assert!(
            !b.clip_children,
            "production placeholders do not clip their label"
        );
        // One label child with Label-default rem metrics.
        assert_eq!(b.children.len(), 1);
        let ProtoNode::Text(t) = &b.children[0] else {
            panic!("placeholder child must be the label text");
        };
        assert_eq!(t.content, SharedString::from("y"));
        assert_eq!(t.path, namespaced_element_id("x", "label"));
        assert_eq!(t.font_size_rem, Some(LABEL_FONT_SIZE_REM));
        assert_eq!(t.line_height_rem, Some(LABEL_LINE_HEIGHT_REM));
        assert_eq!(t.color, colors.foreground);
    }

    #[test]
    fn placeholder_color_follows_app_tokens_and_opacity() {
        let light = ColorTokens::light();
        let dark = ColorTokens::dark();
        assert_ne!(light.foreground, dark.foreground);
        for colors in [light, dark] {
            let mut render = box_plan(
                "root",
                100.0,
                100.0,
                Layout::Column,
                None,
                vec![NodePlan::Placeholder {
                    element_id: "root/placeholder".into(),
                    label: "placeholder".into(),
                }],
            );
            render.paint.opacity = Some(0.5);
            let Some(ProtoNode::Box(root)) = plan_to_proto_with_colors(
                &NodePlan::Node(render),
                &col_parent(),
                1.0,
                ConvertColors {
                    placeholder_text: colors.foreground,
                },
            ) else {
                panic!("placeholder parent must convert");
            };
            let ProtoNode::Box(placeholder) = &root.children[0] else {
                panic!("nested placeholder must remain a box");
            };
            let ProtoNode::Text(text) = &placeholder.children[0] else {
                panic!("nested placeholder must retain its label");
            };
            assert_eq!(text.color, colors.foreground.opacity(0.5));
        }
    }

    #[test]
    fn plan_to_proto_converts_a_simple_box_tree() {
        use super::super::frame_plan::{BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec};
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
                    widths: [2.0; 4],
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
            image: None,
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
                grid_cells: None,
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
        assert_eq!(border.logical_widths, [2.0; 4]);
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
    fn border_color_overrides_the_border_composite_color() {
        // Semantics (recorded in `node_to_proto`): `border-color` is the
        // longhand of the `border` shorthand's color — when both resolve,
        // `border-color` wins.
        let mut plan = box_plan(
            "root/bordered",
            100.0,
            50.0,
            Layout::Column,
            Some(BorderPaint {
                color: gpui_kit::rgb(0x000000),
                widths: [2.0; 4],
                style: BorderLineStyle::Solid,
            }),
            vec![],
        );
        plan.paint.border_color = Some(gpui_kit::rgb(0xff0000));
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected a box");
        };
        let border = b.border.expect("border");
        assert_eq!(border.color, Hsla::from(gpui_kit::rgb(0xff0000)));
        assert_eq!(border.logical_widths, [2.0; 4]);
    }

    #[test]
    fn border_composite_alone_paints_its_own_color() {
        let plan = box_plan(
            "root/bordered",
            100.0,
            50.0,
            Layout::Column,
            Some(BorderPaint {
                color: gpui_kit::rgb(0x000000),
                widths: [2.0; 4],
                style: BorderLineStyle::Solid,
            }),
            vec![],
        );
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected a box");
        };
        let border = b.border.expect("border");
        assert_eq!(border.color, Hsla::from(gpui_kit::rgb(0x000000)));
        assert_eq!(border.logical_widths, [2.0; 4]);
    }

    #[test]
    fn per_side_border_converts_to_per_side_layout_and_paint_widths() {
        // A bottom-only border (the composite's `sides` overrides
        // resolved by the planner) converts to per-side widths everywhere:
        // the ProtoBorder carries them, the logical layout insets ONLY the
        // bottom (children are not inset on the borderless sides), and the
        // overflow clip inset follows the same per-side widths.
        let plan = box_plan(
            "root/bordered",
            100.0,
            50.0,
            Layout::Column,
            Some(BorderPaint {
                color: gpui_kit::rgb(0x000000),
                widths: [0.0, 0.0, 2.0, 0.0],
                style: BorderLineStyle::Solid,
            }),
            vec![],
        );
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected a box");
        };
        let border = b.border.expect("border");
        assert_eq!(border.logical_widths, [0.0, 0.0, 2.0, 0.0]);
        // F1 per side: the layout inset is per-side — only the bottom.
        assert_eq!(
            b.style.border_widths,
            Edges {
                top: gpui_kit::AbsoluteLength::from(px(0.0)),
                right: gpui_kit::AbsoluteLength::from(px(0.0)),
                bottom: gpui_kit::AbsoluteLength::from(px(2.0)),
                left: gpui_kit::AbsoluteLength::from(px(0.0)),
            }
        );
        // The overflow clip inset follows the same per-side widths (a
        // non-transparent border color): children clip only at the bottom.
        assert_eq!(border_clip_inset(Some(&border), 1.0), [0.0, 0.0, 2.0, 0.0]);
        assert_eq!(
            inset_bounds(
                Bounds {
                    origin: point(px(10.0), px(20.0)),
                    size: size(px(100.0), px(50.0)),
                },
                [0.0, 0.0, 2.0, 0.0]
            ),
            Bounds {
                origin: point(px(10.0), px(20.0)),
                size: size(px(100.0), px(48.0)),
            }
        );
        // A transparent border keeps the layout inset but drops the clip.
        let mut transparent = border.clone();
        transparent.color = Hsla::from(transparent_black());
        assert_eq!(border_clip_inset(Some(&transparent), 1.0), [0.0; 4]);
        // Zoom scales each side independently at paint time.
        assert_eq!(border_clip_inset(Some(&border), 2.0), [0.0, 0.0, 4.0, 0.0]);
    }

    #[test]
    fn border_color_alone_paints_no_border() {
        // CSS semantics: no width means nothing paints — a bare
        // `border-color` does not invent a border.
        let mut plan = box_plan("root/plain", 100.0, 50.0, Layout::Column, None, vec![]);
        plan.paint.border_color = Some(gpui_kit::rgb(0xff0000));
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected a box");
        };
        assert!(b.border.is_none(), "border-color alone paints nothing");
    }

    #[test]
    fn border_color_override_carries_the_accumulated_opacity() {
        let mut plan = box_plan(
            "root/bordered",
            100.0,
            50.0,
            Layout::Column,
            Some(BorderPaint {
                color: gpui_kit::rgb(0x000000),
                widths: [2.0; 4],
                style: BorderLineStyle::Solid,
            }),
            vec![],
        );
        plan.paint.border_color = Some(gpui_kit::rgb(0xff0000));
        plan.paint.opacity = Some(0.5);
        // Inherited 0.5 × node 0.5 = 0.25 on the override color.
        let composed: f32 = 0.5 * 0.5;
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 0.5)
        else {
            panic!("expected a box");
        };
        let border = b.border.expect("border");
        assert_eq!(
            border.color,
            Hsla::from(gpui_kit::rgb(0xff0000)).opacity(composed),
            "the override color accumulates node and ancestor opacity"
        );
    }

    #[test]
    fn plan_to_proto_converts_a_text_leaf() {
        use super::super::frame_plan::{NodeRender, PaintPlan, RenderKind, SizeSpec, TextRender};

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
                wrap: TextWrap::Wrap,
            }),
            image: None,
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

    /// A decoded 4x2 test image (the shared tiny PNG) for the image
    /// conversion tests.
    fn test_loaded_image() -> super::super::image_asset::LoadedImage {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("proto-cc-img-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stripe.png");
        std::fs::write(&path, super::super::image_asset::TEST_PNG_BYTES).unwrap();
        let loaded = super::super::image_asset::load_image(&path, gpui_kit::ImageFormat::Png)
            .expect("decode test png");
        let _ = std::fs::remove_dir_all(&dir);
        loaded
    }

    /// An image NodeRender around the decoded test image with the given
    /// sizing and paint.
    fn image_render(width: SizeSpec, height: SizeSpec, paint: PaintPlan) -> NodeRender {
        let loaded = test_loaded_image();
        NodeRender {
            node_path: "root/pic".into(),
            element_id: "pic".into(),
            kind: super::super::frame_plan::RenderKind::Image,
            paint,
            width,
            height,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: None,
            image: Some(super::super::frame_plan::ImageRender {
                image: loaded.render,
                image_size: loaded.size,
                source: (0.0, 0.0, loaded.size.0, loaded.size.1),
                fit: crate::primitives::ObjectFit::Contain,
                position: None,
            }),
            layout: None,
            stack: None,
            children: vec![],
        }
    }

    #[test]
    fn plan_to_proto_converts_an_image_leaf() {
        let render = image_render(
            SizeSpec::Fixed(100.0),
            SizeSpec::Fixed(50.0),
            PaintPlan {
                radius: Some(8.0),
                ..Default::default()
            },
        );
        let Some(ProtoNode::Image(img)) =
            plan_to_proto_in(&NodePlan::Node(render), &col_parent(), 1.0)
        else {
            panic!("expected an image node");
        };
        assert_eq!(img.path, "root/pic");
        assert_eq!(img.image_size, (4.0, 2.0));
        assert_eq!(img.source, (0.0, 0.0, 4.0, 2.0));
        assert_eq!(img.fit, crate::primitives::ObjectFit::Contain);
        assert_eq!(img.radius, 8.0);
        // Fixed sizing lands in the style as definite logical px.
        assert_eq!(
            img.style.size.width,
            Length::from(px(100.0)),
            "fixed width must be definite"
        );
        assert_eq!(img.style.size.height, Length::from(px(50.0)));
    }

    #[test]
    fn plan_to_proto_image_hug_axes_resolve_to_the_intrinsic_size() {
        // Hug on both axes: the intrinsic source size (4x2).
        let render = image_render(SizeSpec::Hug, SizeSpec::Hug, PaintPlan::default());
        let Some(ProtoNode::Image(img)) =
            plan_to_proto_in(&NodePlan::Node(render), &col_parent(), 1.0)
        else {
            panic!("expected an image node");
        };
        assert_eq!(img.style.size.width, Length::from(px(4.0)));
        assert_eq!(img.style.size.height, Length::from(px(2.0)));

        // Fixed width 8 + hug height: the aspect ratio resolves the
        // height (2 * 8/4 = 4), like gpui's img element.
        let render = image_render(SizeSpec::Fixed(8.0), SizeSpec::Hug, PaintPlan::default());
        let Some(ProtoNode::Image(img)) =
            plan_to_proto_in(&NodePlan::Node(render), &col_parent(), 1.0)
        else {
            panic!("expected an image node");
        };
        assert_eq!(img.style.size.width, Length::from(px(8.0)));
        assert_eq!(img.style.size.height, Length::from(px(4.0)));
    }

    #[test]
    fn plan_to_proto_painted_image_wraps_the_image_in_a_box() {
        // Box paint (here: a background) moves to an outer box that owns
        // the sizing; the inner image fills the definite axes.
        let render = image_render(
            SizeSpec::Fixed(100.0),
            SizeSpec::Fixed(50.0),
            PaintPlan {
                background: Some(super::super::presentation::Background::Color(
                    gpui_kit::rgb(0x112233),
                )),
                ..Default::default()
            },
        );
        let Some(ProtoNode::Box(outer)) =
            plan_to_proto_in(&NodePlan::Node(render), &col_parent(), 1.0)
        else {
            panic!("expected an outer box");
        };
        assert_eq!(outer.path, "root/pic");
        assert!(
            outer.background.is_some(),
            "box paint moves to the outer box"
        );
        assert_eq!(outer.children.len(), 1);
        let ProtoNode::Image(inner) = &outer.children[0] else {
            panic!("expected an inner image, got {:?}", outer.children[0]);
        };
        assert_eq!(inner.path, "root/pic/image");
        // Both outer axes are definite → the inner image fills both.
        assert_eq!(
            inner.style.size.width,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(
            inner.style.size.height,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
    }

    #[test]
    fn plan_to_proto_converts_a_button_box_with_its_label_child() {
        // A button plans as a box render (kind Button) plus its synthetic
        // label text child; conversion maps it through the EXISTING
        // box/text arms — no new ProtoNode shapes or walker arms.
        use super::super::frame_plan::{
            BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec, TextRender,
        };
        use crate::primitives::{Align, Justify, Scroll};

        let label = NodeRender {
            node_path: "root/save/label".into(),
            element_id: "save-label".into(),
            kind: RenderKind::Text,
            paint: PaintPlan {
                color: Some(gpui_kit::rgb(0xffffff)),
                ..Default::default()
            },
            width: SizeSpec::Hug,
            height: SizeSpec::Hug,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: Some(TextRender {
                content: "Save".into(),
                font_size: Some(13.5),
                font_weight: Some(600.0),
                line_height: Some(18.9),
                font_family: None,
                wrap: TextWrap::Wrap,
            }),
            image: None,
            layout: None,
            stack: None,
            children: vec![],
        };
        let button = NodeRender {
            node_path: "root/save".into(),
            element_id: "save".into(),
            kind: RenderKind::Button,
            paint: PaintPlan {
                background: Some(super::super::presentation::Background::Color(
                    gpui_kit::rgb(0x2f6fed),
                )),
                border: Some(BorderPaint {
                    color: gpui_kit::rgb(0x2f6fed),
                    widths: [1.0; 4],
                    style: BorderLineStyle::Solid,
                }),
                radius: Some(5.0),
                opacity: Some(0.55),
                ..Default::default()
            },
            width: SizeSpec::Hug,
            height: SizeSpec::Hug,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            text: None,
            image: None,
            layout: Some(BoxRender {
                layout: Layout::Row,
                scroll: Scroll::None,
                gap: None,
                padding: [8.0, 16.0, 8.0, 16.0],
                margin: [0.0; 4],
                align: Align::Center,
                justify: Justify::Center,
                wrap: false,
                columns: vec![],
                row_gap: None,
                col_gap: None,
                grid_cells: None,
            }),
            stack: None,
            children: vec![NodePlan::Node(label)],
        };
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(button), &col_parent(), 1.0)
        else {
            panic!("expected a box");
        };
        assert_eq!(b.path, "root/save");
        assert_eq!(
            b.background,
            Some(Background::from(
                Hsla::from(gpui_kit::rgb(0x2f6fed)).opacity(0.55)
            )),
            "the disabled group opacity bakes into the painted colors"
        );
        let border = b.border.expect("border");
        assert_eq!(border.logical_widths, [1.0; 4]);
        assert_eq!(b.radius, 5.0);
        assert_eq!(b.style.flex_direction, FlexDirection::Row);
        assert_eq!(b.style.padding.top, DefiniteLength::from(px(8.0)));
        assert_eq!(b.style.padding.left, DefiniteLength::from(px(16.0)));
        assert_eq!(b.children.len(), 1);
        let ProtoNode::Text(t) = &b.children[0] else {
            panic!("expected the label text child, got {:?}", b.children[0]);
        };
        assert_eq!(t.path, "root/save/label");
        assert_eq!(t.content.as_str(), "Save");
        assert_eq!(t.font_size.as_f32(), 13.5);
        assert_eq!(
            t.color,
            Hsla::from(gpui_kit::rgb(0xffffff)).opacity(0.55),
            "the label inherits the accumulated group opacity"
        );
    }

    #[test]
    fn plan_to_proto_converts_a_layoutless_container_as_a_plain_box() {
        use super::super::frame_plan::{NodeRender, PaintPlan, RenderKind, SizeSpec};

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
            image: None,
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
    fn layoutless_container_preserves_fill_context_and_does_not_clip() {
        let mut fill = box_plan(
            "root/row/plain/fill",
            10.0,
            10.0,
            Layout::Column,
            None,
            vec![],
        );
        fill.width = SizeSpec::Fill;
        fill.height = SizeSpec::Hug;

        let mut plain = box_plan(
            "root/row/plain",
            20.0,
            20.0,
            Layout::Column,
            None,
            vec![NodePlan::Node(fill)],
        );
        plain.layout = None;
        plain.width = SizeSpec::Hug;
        plain.height = SizeSpec::Hug;

        let row = box_plan(
            "root/row",
            200.0,
            50.0,
            Layout::Row,
            None,
            vec![NodePlan::Node(plain)],
        );
        let Some(ProtoNode::Box(row)) = plan_to_proto_in(&NodePlan::Node(row), &col_parent(), 1.0)
        else {
            panic!("row must convert");
        };
        let ProtoNode::Box(plain) = &row.children[0] else {
            panic!("layout-less child must remain a box");
        };
        assert!(
            !plain.clip_children,
            "production does not clip a layout-less container"
        );
        let ProtoNode::Box(fill) = &plain.children[0] else {
            panic!("fill child must remain a box");
        };
        assert_eq!(
            fill.style.flex_grow, 1.0,
            "the row main-axis context must pass through the layout-less parent"
        );
        assert_eq!(fill.style.align_self, None);
    }

    #[test]
    fn fill_proportion_converts_to_a_flex_grow_factor_on_the_main_axis() {
        // The slider's fill/remainder tiling (frame_plan::plan_slider):
        // a grow factor with zero basis on a flex main axis, so the
        // layout engine resolves `factor × free space` at layout time;
        // anywhere else the proportion has no meaning and the child
        // hugs, like `Hug`.
        let mut fill = box_plan("root/row/fill", 0.0, 4.0, Layout::Row, None, vec![]);
        fill.width = SizeSpec::FillProportion(0.25);
        fill.height = SizeSpec::Hug;
        let row = box_plan(
            "root/row",
            200.0,
            14.0,
            Layout::Row,
            None,
            vec![NodePlan::Node(fill)],
        );
        let Some(ProtoNode::Box(row)) = plan_to_proto_in(&NodePlan::Node(row), &col_parent(), 1.0)
        else {
            panic!("row must convert");
        };
        let ProtoNode::Box(fill) = &row.children[0] else {
            panic!("fill must convert to a box");
        };
        assert_eq!(fill.style.flex_grow, 0.25);
        assert_eq!(
            fill.style.flex_basis,
            Length::Definite(DefiniteLength::Fraction(0.0))
        );
        // Cross axis: no meaning — the height stays auto (hug).
        assert_eq!(fill.style.size.height, Length::Auto);

        // Outside a flex parent the proportion hugs like `Hug`.
        let mut alone = box_plan("root/alone", 0.0, 4.0, Layout::Row, None, vec![]);
        alone.width = SizeSpec::FillProportion(0.5);
        let Some(ProtoNode::Box(alone)) =
            plan_to_proto_in(&NodePlan::Node(alone), &ParentCtx::Viewport, 1.0)
        else {
            panic!("alone must convert");
        };
        assert_eq!(alone.style.flex_grow, 0.0);
        assert_eq!(alone.style.size.width, Length::Auto);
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

    // ---- F1-F6 regression helpers and tests ----
    use super::super::frame_plan::{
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
            image: None,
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
                grid_cells: None,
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
                wrap: TextWrap::Wrap,
            }),
            image: None,
            layout: None,
            stack: None,
            children: vec![],
        }
    }

    #[test]
    fn synthetic_label_node_uses_physical_bounds_and_value() {
        let node = synthetic_label_node(
            "hello",
            Bounds::new(point(px(10.0), px(20.0)), size(px(30.0), px(40.0))),
            2.0,
        );
        assert_eq!(node.role(), gpui_kit::Role::Label);
        assert_eq!(node.value(), Some("hello"));
        assert_eq!(
            node.bounds(),
            Some(gpui_kit::accesskit::Rect {
                x0: 20.0,
                y0: 40.0,
                x1: 80.0,
                y1: 120.0,
            })
        );
    }

    #[test]
    fn text_a11y_keys_are_namespaced_per_placement() {
        let mut first = text_plan("root/text", "same", Some(16.0), None, None, SizeSpec::Hug);
        first.element_id = "placement-a::root".into();
        let mut second = first.clone();
        second.element_id = "placement-b::root".into();
        let key = |render: NodeRender| {
            let Some(ProtoNode::Text(text)) =
                plan_to_proto_in(&NodePlan::Node(render), &col_parent(), 1.0)
            else {
                panic!("text must convert");
            };
            text.a11y_key
        };
        assert_ne!(key(first), key(second));
    }

    #[test]
    fn nowrap_text_converts_with_wrap_mode_and_unstretched_auto_width() {
        // `text.wrap` flows into the ProtoText, and a nowrap leaf with an
        // auto (hug) width opts out of the flex cross-axis stretch
        // (`align_self` FlexStart) so its LAID-OUT width can be the full
        // unwrapped width — the union of children's layout bounds is what
        // an enclosing horizontal scroller measures for its scroll range
        // (`prepaint_scroller`). Wrap text and explicit widths keep their
        // previous conversion unchanged.
        let mut nowrap = text_plan("root/text", "code", Some(16.0), None, None, SizeSpec::Hug);
        nowrap.text.as_mut().unwrap().wrap = TextWrap::Nowrap;
        let Some(ProtoNode::Text(t)) =
            plan_to_proto_in(&NodePlan::Node(nowrap), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.wrap, TextWrap::Nowrap);
        assert_eq!(t.style.align_self, Some(AlignItems::FlexStart));

        // Default wrap: no align_self override (the parent's stretch applies,
        // as before this prop existed).
        let wrap = text_plan("root/text", "code", Some(16.0), None, None, SizeSpec::Hug);
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(wrap), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.wrap, TextWrap::Wrap);
        assert_eq!(t.style.align_self, None);

        // An explicit fill width keeps its own align_self (stretch) even
        // when nowrap — the declared sizing wins over the nowrap default.
        let mut fill = text_plan("root/text", "code", Some(16.0), None, None, SizeSpec::Fill);
        fill.text.as_mut().unwrap().wrap = TextWrap::Nowrap;
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(fill), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.wrap, TextWrap::Nowrap);
        assert_eq!(t.style.align_self, Some(AlignItems::Stretch));
    }

    #[test]
    fn border_line_style_follows_production_mapping() {
        // F5: the border line style is carried through the production
        // mapping (solid/dashed; dotted renders as dashed, like
        // frame_plan::border_paint) instead of being silently painted
        // solid.
        let plan = |style: BorderLineStyle| {
            NodePlan::Node(box_plan(
                "root",
                100.0,
                50.0,
                Layout::Column,
                Some(BorderPaint {
                    color: gpui_kit::rgb(0x000000),
                    widths: [2.0; 4],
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
    fn text_sizing_alignment_and_label_defaults_are_explicit() {
        // Text sizing props are applied like production, with no forced
        // align_self. Missing metrics retain independent Label-default
        // rem ratios instead of being derived from one another.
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
        assert_eq!(t.font_size_rem, None);
        assert_eq!(t.line_height_rem, Some(LABEL_LINE_HEIGHT_REM));
        let plan = text_plan("root", "plain", None, None, None, SizeSpec::Hug);
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("expected text")
        };
        assert_eq!(t.font_size_rem, Some(LABEL_FONT_SIZE_REM));
        assert_eq!(t.line_height_rem, Some(LABEL_LINE_HEIGHT_REM));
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
        // (production's viewport-root Fill mapping, legacy Div emitter removed).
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

    #[test]
    fn placement_box_paints_surface_fill() {
        // Item 4: the placement chrome box paints the IR surface fill
        // as its background (the fill from
        // `super::super::board_canvas::surface_fill`; the deleted native
        // placement element painted it as .bg(fill)).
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
        let b = placement_proto_box("pre:", &rect, fill, &colors, vec![root]);
        assert_eq!(b.background, Some(Background::from(Hsla::from(fill))));
        let border = b.border.expect("outline");
        assert_eq!(border.space, BorderSpace::Screen);
        assert_eq!(
            b.style.border_widths,
            Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)))
        );
    }

    #[test]
    fn painted_text_preserves_content_and_box_paint() {
        use super::super::frame_plan::ShadowPaint;
        use super::super::presentation::Background as PaintBackground;

        let mut text = text_plan(
            "root/text",
            "painted",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        );
        text.paint.background = Some(PaintBackground::Color(gpui_kit::rgb(0xffffff)));
        text.paint.border = Some(BorderPaint {
            color: gpui_kit::rgb(0x000000),
            widths: [2.0; 4],
            style: BorderLineStyle::Solid,
        });
        text.paint.radius = Some(4.0);
        text.paint.shadow = Some(ShadowPaint {
            offset: (1.0, 3.0),
            blur: 6.0,
            spread: 0.0,
            color: gpui_kit::rgb(0x000000),
        });
        text.paint.opacity = Some(0.5);

        let Some(ProtoNode::Box(outer)) =
            plan_to_proto_in(&NodePlan::Node(text), &col_parent(), 1.0)
        else {
            panic!("painted text must convert instead of disappearing");
        };
        assert_eq!(outer.path, "root/text");
        assert_eq!(
            outer.background,
            Some(Background::from(
                Hsla::from(gpui_kit::rgb(0xffffff)).opacity(0.5)
            ))
        );
        assert_eq!(
            outer.border.expect("painted text border").logical_widths,
            [2.0; 4]
        );
        assert_eq!(outer.radius, 4.0);
        assert_eq!(outer.shadows.len(), 1);
        assert_eq!(outer.shadows[0].offset, point(px(1.0), px(3.0)));
        assert!(
            !outer.clip_children,
            "the production text div has no layout-driven overflow clip"
        );

        let ProtoNode::Group(column) = &outer.children[0] else {
            panic!("painted text must retain an inner flex column");
        };
        assert_eq!(column.style.display, Display::Flex);
        assert_eq!(column.style.flex_direction, FlexDirection::Column);
        let ProtoNode::Text(inner) = &column.children[0] else {
            panic!("the inner column must retain the text leaf");
        };
        assert_eq!(inner.content, SharedString::from("painted"));
        assert_eq!(inner.font_size, px(16.0));
        assert_eq!(inner.color.a, 0.5, "opacity must not be applied twice");
        assert_eq!(
            inner.path, "root/text",
            "the inner label keeps the raw node_path for probes"
        );
        assert_eq!(
            inner.a11y_key,
            namespaced_element_id("root/text", "text"),
            "painted text uses the same namespaced a11y key as plain text"
        );
    }

    #[test]
    fn plain_text_with_children_stays_total_like_production() {
        // Invalid IR can attach children to a text node (rejected at
        // load). Production rendered the label inside a plain flex column
        // with the children below it (legacy Div emitter, removed); the
        // custom engine must not silently drop them.
        let mut text = text_plan("root/text", "plain", Some(16.0), None, None, SizeSpec::Hug);
        text.children = vec![NodePlan::Node(box_plan(
            "root/text/child",
            10.0,
            10.0,
            Layout::Column,
            None,
            vec![],
        ))];
        let Some(ProtoNode::Group(column)) =
            plan_to_proto_in(&NodePlan::Node(text), &col_parent(), 1.0)
        else {
            panic!("text with children must convert to a flex column group");
        };
        assert_eq!(column.style.display, Display::Flex);
        assert_eq!(column.style.flex_direction, FlexDirection::Column);
        assert_eq!(column.style.flex_shrink, 0.0);
        assert_eq!(column.children.len(), 2, "label plus the child");
        let ProtoNode::Text(leaf) = &column.children[0] else {
            panic!("first column child must be the text leaf");
        };
        assert_eq!(leaf.content, SharedString::from("plain"));
        assert_eq!(leaf.path, "root/text");
        assert_eq!(
            leaf.a11y_key,
            namespaced_element_id("root/text", "text"),
            "the leaf keeps its exact a11y key inside the wrapper"
        );
        let ProtoNode::Box(child) = &column.children[1] else {
            panic!("second column child must be the converted child box");
        };
        assert_eq!(child.path, "root/text/child");

        // Preservation case: childless text still converts to a bare
        // leaf, so every existing text path is structurally unchanged.
        let plain = text_plan("root/leaf", "leaf", Some(16.0), None, None, SizeSpec::Hug);
        let Some(ProtoNode::Text(_)) = plan_to_proto_in(&NodePlan::Node(plain), &col_parent(), 1.0)
        else {
            panic!("childless text must stay a bare leaf");
        };
    }

    #[test]
    fn supported_paint_is_converted_without_dropping_content() {
        // Gradients, drop shadows, opacity, inner scrolling and painted
        // text all convert. Accumulated group opacity is composed
        // multiplicatively into every painted color's alpha (GPUI
        // `element_opacity` semantics).
        use super::super::frame_plan::{ScrollbarPaint, ShadowPaint};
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
                widths: [2.0; 4],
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

        // A hidden child is skipped while the parent is kept.
        let parent = NodePlan::Node(box_plan(
            "root",
            100.0,
            50.0,
            Layout::Column,
            None,
            vec![NodePlan::Hidden],
        ));
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&parent, &col_parent(), 1.0) else {
            panic!("expected box")
        };
        assert!(b.children.is_empty(), "hidden child skipped, parent kept");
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

    #[test]
    fn wrapped_layouts_convert_with_flex_wrap() {
        // Item 8 (updated): wrapped layouts are INSIDE the
        // envelope — `wrap` maps to GPUI's `FlexWrap::Wrap` in the
        // logical style, like production; a non-wrapped layout keeps
        // the `NoWrap` default. Item 5: a wrapped layout that also
        // scrolls converts too (scrolling is inside the envelope since
        // item 5) and keeps both mappings. A wrapped GRID converts with
        // wrap IGNORED: `wrap` is invalid IR on a grid (enforced
        // row/column only) and production's grid emit arm ignored it
        // (legacy Div emitter, removed), so the port mirrors that instead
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
        use super::super::frame_plan::{NodeRender, PaintPlan, RenderKind, SizeSpec, TextRender};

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
                wrap: TextWrap::Wrap,
            }),
            image: None,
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
        use super::super::frame_plan::{BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec};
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
            image: None,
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
                grid_cells: None,
            }),
            stack: None,
            children: vec![],
        })
    }

    fn column_root_plan() -> NodePlan {
        use super::super::frame_plan::{BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec};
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
            image: None,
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
                grid_cells: None,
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
        // Port of production's grid emit arm of the legacy Div emitter (removed):
        // five plan children over three tracks chunk into rows (0,3) and
        // (3,2); the track list repeats per row (lookup by position
        // WITHIN the row, as the legacy Div emitter did).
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
    fn grid_placed_conversion_emits_rows_cells_and_interior_gaps() {
        // Five children over three tracks with an explicit assignment:
        // c2 declared at (row 0, col 2) leaves an interior gap at column 1;
        // c3 declared at (row 2, col 1) leaves row 1 empty and a gap at
        // row 2 column 0; row 3 omits its trailing empty cell.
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
            l.grid_cells = Some(vec![
                GridCell { row: 0, col: 0 }, // c1
                GridCell { row: 0, col: 2 }, // c2 declared at column 3
                GridCell { row: 2, col: 1 }, // c3 declared at row 3, column 2
                GridCell { row: 3, col: 0 }, // c4
                GridCell { row: 3, col: 1 }, // c5
            ]);
        }
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        // The grid box keeps the row_gap as its column gap.
        assert_eq!(b.style.gap.height, DefiniteLength::from(px(8.0)));
        // Four row groups: rows 0..=3 (row 1 empty but present).
        assert_eq!(b.children.len(), 4);
        fn row(b: &ProtoBox, i: usize) -> &ProtoGroup {
            let ProtoNode::Group(g) = &b.children[i] else {
                panic!("row wrapper must be a Group")
            };
            g
        }
        fn cell(row: &ProtoGroup, i: usize) -> &ProtoGroup {
            let ProtoNode::Group(g) = &row.children[i] else {
                panic!("cell wrapper must be a Group")
            };
            g
        }
        assert_eq!(row(&b, 0).path, "root/grid/row:0");
        assert_eq!(row(&b, 1).path, "root/grid/row:1");
        assert_eq!(row(&b, 2).path, "root/grid/row:2");
        assert_eq!(row(&b, 3).path, "root/grid/row:3");
        // Row 0: [c1, EMPTY gap, c2] — the gap keeps its track sizing.
        assert_eq!(row(&b, 0).children.len(), 3);
        assert_eq!(row(&b, 0).style.gap.width, DefiniteLength::from(px(4.0)));
        let c0 = cell(row(&b, 0), 0);
        assert_eq!(c0.path, "root/grid/cell:0");
        assert_eq!(c0.style.size.width, Length::from(px(160.0)));
        let gap = cell(row(&b, 0), 1);
        assert_eq!(gap.path, "root/grid/cell:0:1");
        assert!(gap.children.is_empty(), "gap cell must be empty");
        assert_eq!(gap.style.flex_grow, 1.0, "gap keeps the fill track");
        let c2 = cell(row(&b, 0), 2);
        assert_eq!(c2.path, "root/grid/cell:1");
        assert_eq!(c2.style.min_size.width, Length::from(px(120.0)));
        // Row 1: no child declared there — an empty row group.
        assert!(
            row(&b, 1).children.is_empty(),
            "empty row must emit no cells"
        );
        // Row 2: [EMPTY gap, c3] — gap at column 0 keeps the fixed track.
        assert_eq!(row(&b, 2).children.len(), 2);
        let gap0 = cell(row(&b, 2), 0);
        assert_eq!(gap0.path, "root/grid/cell:2:0");
        assert!(gap0.children.is_empty());
        assert_eq!(gap0.style.size.width, Length::from(px(160.0)));
        let c3 = cell(row(&b, 2), 1);
        assert_eq!(c3.path, "root/grid/cell:2");
        assert_eq!(c3.style.flex_grow, 1.0);
        // Row 3: [c4, c5] — the trailing empty column 3 cell is omitted.
        assert_eq!(row(&b, 3).children.len(), 2);
        assert_eq!(cell(row(&b, 3), 0).path, "root/grid/cell:3");
        assert_eq!(cell(row(&b, 3), 1).path, "root/grid/cell:4");
        // Occupied cells hold their converted children.
        let ProtoNode::Box(child) = &c0.children[0] else {
            panic!("cell child must be a box")
        };
        assert_eq!(child.path, "root/grid/c1");
    }

    #[test]
    fn grid_placed_conversion_falls_back_when_the_assignment_is_misaligned() {
        // Defensive totality: a hand-built plan whose assignment does not
        // align with the child list keeps the source-order chunking.
        let children = (1..=3)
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
            l.columns = vec![TrackSpec::Fill, TrackSpec::Fill];
            l.grid_cells = Some(vec![GridCell { row: 0, col: 0 }]); // wrong length
        }
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        // Legacy chunking: three children over two columns -> rows (0,2),
        // (2,1) with the child-index cell paths.
        assert_eq!(b.children.len(), 2);
        let ProtoNode::Group(row0) = &b.children[0] else {
            panic!()
        };
        assert_eq!(row0.path, "root/grid/row:0");
        assert_eq!(row0.children.len(), 2);
        let ProtoNode::Group(row1) = &b.children[1] else {
            panic!()
        };
        assert_eq!(row1.path, "root/grid/row:2");
        assert_eq!(row1.children.len(), 1);
    }

    #[test]
    fn grid_span_end_to_end_plan_and_convert() {
        use super::super::eval::support::{constructed_frame, example_project, parse_node};
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        let mut root = frame.root.clone();
        root.children = vec![parse_node(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fixed", "value": 100 },
                                  { "track": "fill" } ] } },
                 "children": [
                     { "id": "a", "type": "container" },
                     { "id": "b", "type": "container",
                       "props": { "container": { "span": [2, 1] } } },
                     { "id": "c", "type": "container" }
                 ] }"#,
        )];
        frame.root = root;
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let mut diags = super::super::diagnostics::RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let (plan, _overlays) = hoist_overlays(plan);
        // Find the planned grid and convert it.
        let NodePlan::Node(root_render) = &plan else {
            panic!("root must plan")
        };
        let NodePlan::Node(grid_render) = &root_render.children[0] else {
            panic!("grid must plan")
        };
        let Some(ProtoNode::Box(grid_box)) = plan_to_proto_in(
            &NodePlan::Node(grid_render.clone()),
            &ParentCtx::Viewport,
            1.0,
        ) else {
            panic!("grid must convert")
        };
        // Assignment: b claims (0,1) first; a flows to (0,0); c to (1,0).
        // Row 0: [a, b]; row 1: [c] with the trailing cell omitted.
        assert_eq!(grid_box.children.len(), 2);
        let ProtoNode::Group(row0) = &grid_box.children[0] else {
            panic!()
        };
        assert_eq!(row0.path, "root/grid/row:0");
        assert_eq!(row0.children.len(), 2);
        let ProtoNode::Group(row1) = &grid_box.children[1] else {
            panic!()
        };
        assert_eq!(row1.path, "root/grid/row:1");
        assert_eq!(row1.children.len(), 1);
        // Occupied cells keep the child-index path convention.
        let ProtoNode::Group(cell0) = &row0.children[0] else {
            panic!()
        };
        assert_eq!(cell0.path, "root/grid/cell:0");
        let ProtoNode::Group(cell1) = &row0.children[1] else {
            panic!()
        };
        assert_eq!(cell1.path, "root/grid/cell:1");
        let ProtoNode::Group(cell2) = &row1.children[0] else {
            panic!()
        };
        assert_eq!(cell2.path, "root/grid/cell:2");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn grid_conversion_keeps_empty_cells_for_hidden_children() {
        // Chunking runs over the PLAN child list: a hidden child keeps
        // its cell as an empty Group, so following children keep their
        // production positions (production created a cell div per plan
        // child, legacy Div emitter, removed). Placeholders and painted
        // text CONVERT and fill their cells.
        let children = vec![
            NodePlan::Node(box_plan(
                "root/grid/a",
                10.0,
                10.0,
                Layout::Column,
                None,
                vec![],
            )),
            NodePlan::Hidden,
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
        // The hidden child's cell exists but is EMPTY.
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
        // production's placeholder div (legacy Div emitter, removed) — it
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
        // Production's grid arm applied only row_gap/col_gap: the `gap`
        // shorthand was folded into them at plan time, and
        // align/justify/wrap have no grid meaning
        // (legacy Div emitter, removed) — the port mirrors that.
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
    fn single_adaptive_grid_converts_to_one_flex_wrap_row() {
        // A SINGLE adaptive track is the auto-fit case (CSS
        // `repeat(auto-fit, minmax(min, 1fr))`): instead of pre-chunking
        // children into fixed rows at conversion time (which can only use
        // the declared track count), it converts to ONE `flex-wrap: wrap`
        // row so taffy resolves the column count from the actual laid-out
        // width at layout time — dynamic on resize. Multi-track and
        // non-adaptive grids keep the declaration-authoritative chunking
        // (covered by the tests above).
        let children = (0..4)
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
            l.columns = vec![TrackSpec::AdaptiveMin(120.0)];
            l.col_gap = Some(10.0);
            l.row_gap = Some(8.0);
        }
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        // ONE wrap row holds every child (no pre-chunked rows).
        assert_eq!(
            b.children.len(),
            1,
            "a single wrap row, not pre-chunked rows"
        );
        let ProtoNode::Group(row) = &b.children[0] else {
            panic!("wrap row must be a Group")
        };
        assert_eq!(row.path, "root/grid/row:0");
        assert_eq!(row.style.flex_direction, FlexDirection::Row);
        assert_eq!(row.style.flex_wrap, gpui_kit::FlexWrap::Wrap);
        assert_eq!(
            row.style.gap.width,
            DefiniteLength::from(px(10.0)),
            "col_gap"
        );
        assert_eq!(
            row.style.gap.height,
            DefiniteLength::from(px(8.0)),
            "row_gap"
        );
        assert_eq!(
            row.children.len(),
            4,
            "every child is a cell in the wrap row"
        );
        // Cells carry the adaptive min as min-width plus main-axis grow.
        for (i, cell) in row.children.iter().enumerate() {
            let ProtoNode::Group(cell) = cell else {
                panic!("cell must be a Group")
            };
            assert_eq!(cell.path, format!("root/grid/cell:{i}"));
            assert_eq!(cell.style.min_size.width, Length::from(px(120.0)));
            assert_eq!(cell.style.flex_grow, 1.0);
            assert_eq!(
                cell.style.flex_basis,
                Length::Definite(DefiniteLength::Fraction(0.0))
            );
        }
        // row_gap moved onto the wrap row, so the grid box no longer carries
        // it (it would otherwise apply between the single row and nothing).
        assert_ne!(b.style.gap.height, DefiniteLength::from(px(8.0)));
    }

    #[test]
    fn multi_track_grid_with_an_adaptive_track_keeps_fixed_chunking() {
        // A track list with MORE THAN ONE track (even when some are
        // adaptive) is declaration-authoritative: it keeps the fixed
        // `columns.len()` chunking. Only a SINGLE adaptive track auto-fits.
        let children = (0..5)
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
        grid.layout.as_mut().unwrap().columns = vec![
            TrackSpec::AdaptiveMin(140.0),
            TrackSpec::AdaptiveMin(140.0),
            TrackSpec::AdaptiveMin(140.0),
        ];
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(grid), &col_parent(), 1.0)
        else {
            panic!("grid must convert")
        };
        // Three declared tracks -> rows of three (the d-columns case renders
        // 3 columns), NOT a single wrap row.
        assert_eq!(b.children.len(), 2, "5 children over 3 tracks -> 2 rows");
        let ProtoNode::Group(row0) = &b.children[0] else {
            panic!("row wrapper must be a Group")
        };
        assert_eq!(row0.style.flex_wrap, gpui_kit::FlexWrap::NoWrap);
        assert_eq!(row0.children.len(), 3);
        let ProtoNode::Group(row1) = &b.children[1] else {
            panic!("row wrapper must be a Group")
        };
        assert_eq!(row1.children.len(), 2);
    }

    #[test]
    fn row_and_column_gap_set_both_axes_like_production_gap_shorthand() {
        // Production's `.gap(px(gap))` call (legacy Div emitter, removed) sets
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
        // Mirror of the legacy Div emitter's per-parent-context sizing
        // application (removed with it), across every parent context.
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
        // Port of production's stack arm and stack-child wrapper in the
        // legacy Div emitter (removed).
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
    fn stack_conversion_skips_hidden_children_without_shifting_siblings() {
        // A hidden stack child shifts no sibling: every child is
        // positioned independently (unlike a grid cell).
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
            vec![NodePlan::Node(a), NodePlan::Hidden, NodePlan::Node(b)],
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
        // wrapper, exactly like production's stack emit arm did
        // before the legacy Div emitter was removed — between the wrapped Node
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
        LoadedProject {
            workspace,
            themes,
            source_dir: Some(dir.to_path_buf()),
        }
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
    fn prototype_content_placeholder_labels_use_the_app_foreground() {
        fn collect_placeholder_text<'a>(node: &'a ProtoNode, out: &mut Vec<&'a ProtoText>) {
            match node {
                ProtoNode::Box(b) => {
                    let placeholder = b.border.as_ref().is_some_and(|border| {
                        border.color.is_transparent()
                            && border.style == gpui_kit::BorderStyle::Dashed
                    });
                    if placeholder {
                        for child in &b.children {
                            if let ProtoNode::Text(text) = child {
                                out.push(text);
                            }
                        }
                    }
                    for child in &b.children {
                        collect_placeholder_text(child, out);
                    }
                }
                ProtoNode::Group(group) => {
                    for child in &group.children {
                        collect_placeholder_text(child, out);
                    }
                }
                ProtoNode::Text(_) | ProtoNode::Chrome(_) | ProtoNode::Image(_) => {}
            }
        }

        let project = example_project("component_catalog_proto");
        let board = board_of(&project, "catalog.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        for colors in [ColorTokens::light(), ColorTokens::dark()] {
            let canvas = with_test_registry("catalog.board.json", |scrolls| {
                prototype_content(
                    &project,
                    board,
                    "catalog.board.json",
                    &rects,
                    1.0,
                    4000.0,
                    4000.0,
                    1,
                    &colors,
                    scrolls,
                    None,
                )
            });
            let mut texts = Vec::new();
            collect_placeholder_text(&canvas.root, &mut texts);
            assert!(
                !texts.is_empty(),
                "fixture must contain unsupported-node placeholders"
            );
            for text in texts {
                assert_eq!(text.color, colors.foreground, "path: {}", text.path);
            }
        }
    }

    #[test]
    fn prototype_content_renders_placements_with_title_overlays_in_board_order() {
        // Item 4 + issue #41: every placement becomes one root child, in
        // board order; resolved placements render content with NO label
        // chip, plus a frame title overlay as the placement's NEXT
        // sibling. The root path and element id are board-level.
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
                None,
            )
        });
        let root = canvas_root(&canvas);
        assert_eq!(
            root.path,
            format!("{}/content", board_scroll_element_id(7, "hello.board.json"))
        );
        assert_eq!(
            canvas.element_id,
            custom_canvas_element_id(7, "hello.board.json")
        );
        // Two placements in board order (hello-mobile, hello-watch), each
        // followed by its frame title overlay.
        assert_eq!(root.children.len(), 4);
        let mobile = placement_id_prefix(7, "hello.board.json", "hello-mobile");
        let watch = placement_id_prefix(7, "hello.board.json", "hello-watch");
        let mut placements = Vec::new();
        let mut titles = Vec::new();
        for child in &root.children {
            match child {
                ProtoNode::Box(b) => {
                    placements.push(b.path.clone());
                    // Resolved placements clip content and carry NO chip.
                    assert!(b.clip_children, "resolved placements clip content");
                    assert!(
                        !b.children.iter().any(|c| matches!(c, ProtoNode::Chrome(_))),
                        "resolved placements have no label chip"
                    );
                }
                ProtoNode::Chrome(c) => titles.push(c),
                other => panic!("unexpected root child: {other:?}"),
            }
        }
        assert_eq!(
            placements,
            vec![format!("{mobile}/placement"), format!("{watch}/placement")]
        );
        // Issue #41: both placements reference the same frame, so both
        // titles read its meta title; each title anchors at its own
        // placement's logical top-left and uses the muted semantic token.
        assert_eq!(titles.len(), 2);
        for (title, (prefix, rect)) in titles
            .iter()
            .zip([(&mobile, &rects[0]), (&watch, &rects[1])])
        {
            assert_eq!(title.path, namespaced_element_id(prefix, "frame-title"));
            let ChromeKind::FrameTitle(plan) = &title.kind else {
                panic!("resolved placement chrome must be the frame title")
            };
            assert_eq!(plan.text, SharedString::from("Hello"));
            assert_eq!(plan.color, colors.muted_foreground);
            assert_eq!(plan.font_size_rem, TITLE_FONT_SIZE_REM);
            assert_eq!(plan.line_height_rem, TITLE_LINE_HEIGHT_REM);
            assert_eq!(plan.anchor_logical, (rect.x, rect.y));
        }
    }

    // --- issue #42/#46: always-visible player chrome (tree-build level) ---

    /// Collect the player-button chrome nodes of a built canvas, in tree
    /// order.
    fn player_buttons_of(canvas: &CustomCanvas) -> Vec<&ProtoChrome> {
        canvas_root(canvas)
            .children
            .iter()
            .filter_map(|child| match child {
                ProtoNode::Chrome(c) => match &c.kind {
                    ChromeKind::PlayerButton(_) => Some(c),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    /// Build the hello board content with the given player input.
    /// Production geometry (issue #45): the rects are shifted into the
    /// virtual content bounds — one 800x600 viewport of margin per
    /// side, like `render_board_canvas` (mod.rs) shifts them — so
    /// tree-level tests see the same `anchor_logical` values
    /// production builds instead of the unshifted board offsets.
    fn build_with_player(
        project: &LoadedProject,
        view_states: &super::super::player::FrameViewStore,
        hits: Rc<RefCell<Vec<super::super::player::PlayerButtonHit>>>,
    ) -> CustomCanvas {
        let board = board_of(project, "hello.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let vb = super::super::board_canvas::virtual_content_bounds(&rects, 800.0, 600.0, 1.0);
        let shifted: Vec<super::super::board_canvas::PlacementRect> = rects
            .iter()
            .map(|r| super::super::board_canvas::PlacementRect {
                x: r.x - vb.origin_x,
                y: r.y - vb.origin_y,
                ..r.clone()
            })
            .collect();
        let colors = gpui_kit::component::ColorTokens::light();
        with_test_registry("hello.board.json", |scrolls| {
            prototype_content(
                &project,
                board,
                "hello.board.json",
                &shifted,
                1.0,
                vb.width,
                vb.height,
                7,
                &colors,
                scrolls,
                Some(PlayerChromeInput { view_states, hits }),
            )
        })
    }

    #[test]
    fn player_chrome_builds_for_every_resolved_placement() {
        // Issue #46: always-visible chrome — EVERY resolved placement
        // gets the three player buttons (no hover gate), as next
        // siblings after its title overlay, in strip order.
        let project = example_project("hello_tabs_proto");
        let view_states = super::super::player::FrameViewStore::new();
        let canvas = build_with_player(&project, &view_states, Rc::new(RefCell::new(Vec::new())));
        let buttons = player_buttons_of(&canvas);
        assert_eq!(buttons.len(), 6, "three buttons per resolved placement");

        // Both hello placements are resolved and own their strip. The
        // expected anchors derive from the virtual bounds (stable
        // origin): shifted = board position − origin.
        let board = board_of(&project, "hello.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let vb = super::super::board_canvas::virtual_content_bounds(&rects, 800.0, 600.0, 1.0);
        for (placement_id, size) in [
            ("hello-mobile", (390.0, 844.0)),
            ("hello-watch", (396.0, 484.0)),
        ] {
            let rect = rects
                .iter()
                .find(|r| r.id == placement_id)
                .expect("placement rect");
            let anchor = (rect.x - vb.origin_x, rect.y - vb.origin_y);
            let prefix = placement_id_prefix(7, "hello.board.json", placement_id);
            let owned: Vec<&&ProtoChrome> = buttons
                .iter()
                .filter(|b| {
                    let ChromeKind::PlayerButton(plan) = &b.kind else {
                        panic!()
                    };
                    plan.placement_id == placement_id
                })
                .collect();
            assert_eq!(owned.len(), 3, "{placement_id} owns its strip");
            for (button, suffix) in
                owned
                    .iter()
                    .zip(["player-play", "player-reset", "player-fullscreen"])
            {
                assert_eq!(button.path, namespaced_element_id(&prefix, suffix));
                let ChromeKind::PlayerButton(plan) = &button.kind else {
                    panic!("expected a player button plan")
                };
                assert_eq!(plan.board_path, "hello.board.json");
                // The strip anchors at the placement's logical rect,
                // shifted into the virtual content bounds like production
                // (issue #45) — derived from the stable-origin bounds
                // above, not hardcoded.
                assert_eq!(plan.anchor_logical, anchor);
                assert_eq!(plan.frame_logical_size, size);
            }
            // Strip order: play, reset, fullscreen.
            let kinds: Vec<PlayerButton> = owned
                .iter()
                .map(|b| {
                    let ChromeKind::PlayerButton(plan) = &b.kind else {
                        panic!()
                    };
                    plan.button
                })
                .collect();
            assert_eq!(
                kinds,
                vec![
                    PlayerButton::Play,
                    PlayerButton::Reset,
                    PlayerButton::Fullscreen
                ]
            );
        }

        // Tree order per placement: the placement node, then its title
        // overlay, then the three button siblings — so on narrow frames
        // the overhanging strip paints ABOVE the title text. Each
        // placement's strip also precedes the next placement's title.
        let paths: Vec<String> = canvas_root(&canvas)
            .children
            .iter()
            .map(|child| match child {
                ProtoNode::Chrome(c) => c.path.clone(),
                _ => String::new(),
            })
            .collect();
        let index_of = |path: &str| {
            paths
                .iter()
                .position(|p| p == path)
                .unwrap_or_else(|| panic!("missing chrome node {path}"))
        };
        let mut previous_strip_end = 0;
        for placement_id in ["hello-mobile", "hello-watch"] {
            let prefix = placement_id_prefix(7, "hello.board.json", placement_id);
            let title = index_of(&namespaced_element_id(&prefix, "frame-title"));
            let play = index_of(&namespaced_element_id(&prefix, "player-play"));
            let reset = index_of(&namespaced_element_id(&prefix, "player-reset"));
            let fullscreen = index_of(&namespaced_element_id(&prefix, "player-fullscreen"));
            assert!(
                title < play && play < reset && reset < fullscreen,
                "title, then the button siblings in strip order for {placement_id}"
            );
            assert!(
                paths[title - 1].is_empty(),
                "the placement node (not chrome) precedes its title for {placement_id}"
            );
            assert!(
                previous_strip_end < title,
                "each placement's strip precedes the next placement's title"
            );
            previous_strip_end = fullscreen;
        }
    }

    #[test]
    fn player_chrome_play_glyph_follows_the_view_state() {
        // Issue #42: the play button paints ▶ while play is inactive and
        // ■ while active; reset and fullscreen glyphs are constant. The
        // play state is per placement (issue #46: every placement builds
        // its strip, each reading its own state).
        let project = example_project("hello_tabs_proto");
        let mobile = super::super::player::placement_key("hello.board.json", "hello-mobile");
        let mut view_states = super::super::player::FrameViewStore::new();
        let canvas = build_with_player(&project, &view_states, Rc::new(RefCell::new(Vec::new())));
        let glyph_of = |canvas: &CustomCanvas, placement_id: &str, button: PlayerButton| {
            player_buttons_of(canvas)
                .iter()
                .find_map(|b| {
                    let ChromeKind::PlayerButton(plan) = &b.kind else {
                        panic!()
                    };
                    (plan.button == button && plan.placement_id == placement_id)
                        .then(|| plan.glyph.to_string())
                })
                .expect("button present")
        };
        assert_eq!(
            glyph_of(&canvas, "hello-mobile", PlayerButton::Play),
            super::super::player::PLAY_GLYPH
        );
        assert_eq!(
            glyph_of(&canvas, "hello-mobile", PlayerButton::Reset),
            super::super::player::RESET_GLYPH
        );
        assert_eq!(
            glyph_of(&canvas, "hello-mobile", PlayerButton::Fullscreen),
            super::super::player::FULLSCREEN_GLYPH
        );

        view_states.set_play_active(&mobile, true);
        let canvas = build_with_player(&project, &view_states, Rc::new(RefCell::new(Vec::new())));
        assert_eq!(
            glyph_of(&canvas, "hello-mobile", PlayerButton::Play),
            super::super::player::STOP_GLYPH
        );
        assert_eq!(
            glyph_of(&canvas, "hello-watch", PlayerButton::Play),
            super::super::player::PLAY_GLYPH,
            "the other placement's glyph is untouched"
        );
    }

    #[test]
    fn player_chrome_skips_unresolved_placements() {
        // Issue #42/#46: a dangling frame reference renders the rect-only
        // label chip and NO player chrome (no frame document to play),
        // while every OTHER resolved placement still builds its strip
        // (always visible).
        let project = example_project("hello_tabs_proto");
        // Point the first placement at a missing frame.
        let mut board = board_of(&project, "hello.board.json").clone();
        board.frames[0].frame = "frames/missing.frame.json".to_string();
        let rects = super::super::board_canvas::placement_rects(&project.workspace, &board);
        assert!(!rects[0].resolved, "precondition: unresolved");
        let colors = gpui_kit::component::ColorTokens::light();
        let view_states = super::super::player::FrameViewStore::new();
        let canvas = with_test_registry("hello.board.json", |scrolls| {
            prototype_content(
                &project,
                &board,
                "hello.board.json",
                &rects,
                1.0,
                2000.0,
                2000.0,
                7,
                &colors,
                scrolls,
                Some(PlayerChromeInput {
                    view_states: &view_states,
                    hits: Rc::new(RefCell::new(Vec::new())),
                }),
            )
        });
        let buttons = player_buttons_of(&canvas);
        assert_eq!(
            buttons.len(),
            3,
            "only the resolved placement builds a strip"
        );
        assert!(
            buttons.iter().all(|b| {
                let ChromeKind::PlayerButton(plan) = &b.kind else {
                    panic!()
                };
                plan.placement_id == "hello-watch"
            }),
            "the unresolved placement gets no player chrome; the resolved one keeps its strip"
        );
    }

    /// Construct a frame document inline (the live_update tests' shape):
    /// a minimal envelope with a `page` root, used by the issue-#41
    /// title overlay tests.
    fn inline_frame(id: &str, title: Option<&str>) -> crate::Frame {
        let title_field = title
            .map(|title| format!(r#","title":"{title}""#))
            .unwrap_or_default();
        let doc = crate::document::Document::from_json(&format!(
            r#"{{"Frame":{{"id":"{id}"{title_field},"theme":{{"name":"brand","mode":"light"}},"viewport":{{"preset":"desktop"}},"root":{{"id":"root","type":"page"}}}}}}"#
        ))
        .expect("parse frame document");
        let crate::document::Document::Frame(frame) = doc else {
            panic!("expected a Frame document")
        };
        *frame
    }

    /// Collect the frame title overlay texts of a built canvas, in tree
    /// order.
    fn title_texts_of(canvas: &CustomCanvas) -> Vec<String> {
        canvas_root(canvas)
            .children
            .iter()
            .filter_map(|child| match child {
                ProtoNode::Chrome(c) => match &c.kind {
                    ChromeKind::FrameTitle(plan) => Some(plan.text.to_string()),
                    ChromeKind::LabelChip(_) | ChromeKind::PlayerButton(_) => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn prototype_content_title_overlay_falls_back_to_the_frame_id() {
        // Issue #41: the overlay text is the frame meta title; an absent
        // title falls back to the frame id (the
        // `board_canvas::frame_title` rule the placement label shares).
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
                    frames: vec![
                        Placement {
                            id: "p-titled".into(),
                            frame: "titled.frame.json".into(),
                            position: Position { x: 10, y: 20 },
                            viewport: None,
                            mode: None,
                            state: None,
                        },
                        Placement {
                            id: "p-untitled".into(),
                            frame: "untitled.frame.json".into(),
                            position: Position { x: 500, y: 20 },
                            viewport: None,
                            mode: None,
                            state: None,
                        },
                    ],
                },
            )],
            frames: vec![
                (
                    "titled.frame.json".into(),
                    inline_frame("titled", Some("Titled Frame")),
                ),
                ("untitled.frame.json".into(), inline_frame("untitled", None)),
            ],
            ..Workspace::default()
        };
        let project = LoadedProject {
            themes: crate::ThemeSet::new(&workspace.themes).expect("empty theme set"),
            workspace,
            source_dir: None,
        };
        let board = board_of(&project, "main.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        assert!(rects.iter().all(|rect| rect.resolved));
        let colors = gpui_kit::component::ColorTokens::light();
        let canvas = with_test_registry("main.board.json", |scrolls| {
            prototype_content(
                &project,
                board,
                "main.board.json",
                &rects,
                1.0,
                2000.0,
                2000.0,
                3,
                &colors,
                scrolls,
                None,
            )
        });
        assert_eq!(
            title_texts_of(&canvas),
            vec!["Titled Frame".to_string(), "untitled".to_string()],
            "meta title when present, frame id when absent"
        );
    }

    #[test]
    fn prototype_content_title_overlay_tracks_live_renames() {
        // Issue #41 live path, content level: the overlay text derives
        // from the CURRENT workspace frame at every build. The live-query
        // path replaces the workspace frame and invalidates the caches
        // (live_update's frame-event test proves the invalidation and
        // the repaint set); the repaint rebuilds the content and the
        // overlay carries the new title.
        let mut project = example_project("hello_tabs_proto");
        let board = board_of(&project, "hello.board.json").clone();
        let rects = super::super::board_canvas::placement_rects(&project.workspace, &board);
        let colors = gpui_kit::component::ColorTokens::light();
        let build_titles = |project: &LoadedProject| {
            let canvas = with_test_registry("hello.board.json", |scrolls| {
                prototype_content(
                    project,
                    &board,
                    "hello.board.json",
                    &rects,
                    1.0,
                    2000.0,
                    2000.0,
                    7,
                    &colors,
                    scrolls,
                    None,
                )
            });
            title_texts_of(&canvas)
        };
        assert_eq!(build_titles(&project), vec!["Hello", "Hello"]);
        // Simulate the live-rename application: apply_change replaces the
        // workspace frame (a rename leaves the geometry untouched).
        project
            .workspace
            .frames
            .iter_mut()
            .find(|(path, _)| path == "hello.frame.json")
            .map(|(_, frame)| frame)
            .unwrap()
            .title = Some("Hello v2".to_string());
        assert_eq!(build_titles(&project), vec!["Hello v2", "Hello v2"]);
    }

    #[test]
    fn prototype_content_rect_only_placement_gets_screen_space_chip() {
        // Item 4: a dangling frame reference follows the rect-only
        // treatment — rect + hairline outline + fill + label chip.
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
            source_dir: None,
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
                None,
            )
        });
        let root = canvas_root(&canvas);
        // Exactly one root child: the rect-only placement box. Issue #41:
        // an unresolved placement gets NO frame title overlay (no frame
        // document exists to title it; the label chip identifies it).
        assert_eq!(root.children.len(), 1);
        let ProtoNode::Box(b) = &root.children[0] else {
            panic!("placement child must be a box")
        };
        // Rect-only placements do NOT clip (no overflow clip) and keep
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
        let ChromeKind::LabelChip(plan) = &chip.kind else {
            panic!("rect-only placement chrome must be the label chip")
        };
        assert_eq!(plan.text, SharedString::from(rects[0].label.clone()));
        assert_eq!(plan.padding_rem, CHIP_PADDING_REM);
        assert_eq!(plan.font_size_rem, LABEL_FONT_SIZE_REM);
        assert_eq!(plan.line_height_rem, LABEL_LINE_HEIGHT_REM);
        // Chip colors come from the same contrast-aware chrome as the
        // outline (rect.resolved = false → destructive preference).
        let fill = super::super::board_canvas::SURFACE_FILL_FALLBACK;
        let chrome = super::super::board_canvas::placement_chrome(&rects[0], fill, &colors);
        assert_eq!(plan.chip_bg, chrome.label_chip);
        assert_eq!(plan.text_color, chrome.label_text);
        assert_eq!(b.border.as_ref().map(|b| b.color), Some(chrome.border));
    }

    /// Write a minimal temp project whose only frame root is HIDDEN
    /// (`visible` resolves to a declared `false` state default), covering
    /// the content-empty arm through project loading and placement
    /// conversion.
    fn write_hidden_root_project(dir: &std::path::Path) {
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
      "id": "cc-hidden",
      "name": "CC Hidden Root",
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
    "meta": { "id": "cc", "title": "CC Hidden" },
    "parent": { "project": "cc-hidden" },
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
    "state": {
      "ui.closed": { "type": "bool", "default": false }
    },
    "root": {
      "id": "root",
      "type": "container",
      "visible": "@ui.closed",
      "props": {
        "container": {
          "layout": "column",
          "width": { "mode": "fixed", "value": 320 },
          "height": { "mode": "fixed", "value": 200 }
        }
      }
    }
  }
}"##,
        );
    }

    #[test]
    fn prototype_content_empty_board_yields_a_canvas_with_zero_placement_children() {
        // Phase 3: prototype_content is TOTAL — an empty board (zero
        // placements) still builds a canvas whose content root has zero
        // placement children; no fallback path exists anymore.
        use crate::{BoardMeta, ParentRef};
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
                    frames: Vec::new(),
                },
            )],
            ..Workspace::default()
        };
        let project = LoadedProject {
            themes: crate::ThemeSet::new(&workspace.themes).expect("empty theme set"),
            workspace,
            source_dir: None,
        };
        let board = board_of(&project, "main.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        assert!(rects.is_empty());
        let colors = gpui_kit::component::ColorTokens::light();
        let built_before = PROTOTYPE_CANVAS_BUILT.with(|c| c.get());
        let canvas = with_test_registry("main.board.json", |scrolls| {
            prototype_content(
                &project,
                board,
                "main.board.json",
                &rects,
                1.0,
                1000.0,
                1000.0,
                7,
                &colors,
                scrolls,
                None,
            )
        });
        assert_eq!(
            PROTOTYPE_CANVAS_BUILT.with(|c| c.get()),
            built_before + 1,
            "an empty board still builds a canvas"
        );
        let root = canvas_root(&canvas);
        assert_eq!(
            root.children.len(),
            0,
            "empty board: zero placement children"
        );
    }

    #[test]
    fn prototype_content_hidden_root_placement_converts_without_panic() {
        // Phase 3: a hidden root converts through prototype_content via
        // the content-empty arm (the placement renders as outline + fill
        // only) — totality covers hidden roots, never a panic.
        let tmp = std::env::temp_dir().join(format!("proto-cc-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_hidden_root_project(&tmp);
        let project = load_project_dir(&tmp);
        let board = board_of(&project, "board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = gpui_kit::component::ColorTokens::light();
        let canvas = with_test_registry("board.json", |scrolls| {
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
                None,
            )
        });
        let root = canvas_root(&canvas);
        // The placement box plus its frame title overlay (issue #41:
        // a hidden root is still a resolved placement, so it keeps its
        // title).
        assert_eq!(root.children.len(), 2);
        let ProtoNode::Box(placement) = &root.children[0] else {
            panic!("placement must be a box")
        };
        // The content-empty arm: one inert empty Group child.
        assert_eq!(placement.children.len(), 1);
        let ProtoNode::Group(group) = &placement.children[0] else {
            panic!("hidden root must render the content-empty group")
        };
        assert!(group.path.ends_with("/content-empty"));
        assert!(group.children.is_empty());
        // Issue #41: the title overlay follows the placement node and
        // reads the frame's meta title ("Demo").
        let ProtoNode::Chrome(title) = &root.children[1] else {
            panic!("hidden-root placement must keep its frame title overlay")
        };
        let ChromeKind::FrameTitle(plan) = &title.kind else {
            panic!("expected the frame title chrome kind")
        };
        assert_eq!(plan.text, SharedString::from("Demo"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Write a minimal temp project with TWO placements: `p-good`
    /// (convertible column root) and `p-unsupported` (a painted text
    /// root — the fixture id is historical; painted text roots convert
    /// through the painted-text path since the envelope skip was
    /// removed), for the mixed-board conversion tests.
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
        "text": { "content": "painted root", "size": "$text.md" }
      },
      "style": { "background": "$color.surface", "color": "$color.on-surface" }
    }
  }
}"##,
        );
    }

    #[test]
    fn prototype_content_supports_a_painted_text_root() {
        let tmp = std::env::temp_dir().join(format!("proto-cc-painted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_painted_text_root_project(&tmp);
        let project = load_project_dir(&tmp);
        let board = board_of(&project, "board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = gpui_kit::component::ColorTokens::light();
        let built_before = PROTOTYPE_CANVAS_BUILT.with(|c| c.get());
        let canvas = with_test_registry("board.json", |scrolls| {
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
                None,
            )
        });
        assert_eq!(PROTOTYPE_CANVAS_BUILT.with(|c| c.get()), built_before + 1);

        let root = canvas_root(&canvas);
        let ProtoNode::Box(placement) = &root.children[0] else {
            panic!("placement must be a box");
        };
        let ProtoNode::Box(painted) = &placement.children[0] else {
            panic!("painted root must retain its outer box");
        };
        assert!(painted.background.is_some());
        let ProtoNode::Group(column) = &painted.children[0] else {
            panic!("painted root must retain its inner column");
        };
        let ProtoNode::Text(text) = &column.children[0] else {
            panic!("painted root must retain its text");
        };
        assert_eq!(text.content, SharedString::from("painted root"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn prototype_content_mixed_board_preserves_painted_text_root() {
        // Every placement remains in board order, and a painted text root
        // renders directly instead of producing a fallback diagnostic.
        let tmp = std::env::temp_dir().join(format!("proto-cc-mixed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_mixed_project(&tmp);
        let project = load_project_dir(&tmp);
        let board = board_of(&project, "board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = gpui_kit::component::ColorTokens::light();

        let id_prefix = placement_id_prefix(5, "board.json", "p-unsupported");
        let build = build_placement(&project, &id_prefix, &board.frames[1], &rects[1], &colors);
        assert!(
            build
                .diags
                .of_kind(super::super::diagnostics::DiagnosticKind::PrototypeUnsupported)
                .is_empty()
        );
        let ProtoNode::Box(placement_box) = &build.node else {
            panic!("placement node must be a box")
        };
        let ProtoNode::Box(painted) = &placement_box.children[0] else {
            panic!("painted root must retain its outer box")
        };
        assert!(painted.background.is_some());
        let ProtoNode::Group(column) = &painted.children[0] else {
            panic!("painted root must retain its inner column")
        };
        let ProtoNode::Text(text) = &column.children[0] else {
            panic!("painted root must retain its text")
        };
        assert_eq!(text.content, SharedString::from("painted root"));

        // The good placement converts with no fallback diagnostic.
        let good_prefix = placement_id_prefix(5, "board.json", "p-good");
        let good = build_placement(&project, &good_prefix, &board.frames[0], &rects[0], &colors);
        assert!(
            good.diags
                .of_kind(super::super::diagnostics::DiagnosticKind::PrototypeUnsupported)
                .is_empty()
        );

        // prototype_content level: the mixed board builds a canvas with
        // BOTH placements in board order, each followed by its frame
        // title overlay (issue #41).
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
                None,
            )
        });
        let root = canvas_root(&canvas);
        assert_eq!(root.children.len(), 4);
        let ProtoNode::Box(first) = &root.children[0] else {
            panic!("first placement must be a box")
        };
        assert!(first.path.contains("p-good"), "board order: {}", first.path);
        let ProtoNode::Box(second) = &root.children[2] else {
            panic!("second placement must be a box")
        };
        assert!(
            second.path.contains("p-unsupported"),
            "board order: {}",
            second.path
        );
        // Issue #41: each resolved placement's title overlay is its next
        // sibling and reads that frame's own meta title.
        for (index, expected) in [(1usize, "Good"), (3usize, "Unsupported")] {
            let ProtoNode::Chrome(title) = &root.children[index] else {
                panic!("title overlay must be a chrome node")
            };
            let ChromeKind::FrameTitle(plan) = &title.kind else {
                panic!("expected the frame title chrome kind")
            };
            assert_eq!(plan.text, SharedString::from(expected));
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // -- Overlay (the overlay step: placement-level flow escape) ---------

    /// Write a minimal temp project whose frame declares a VISIBLE
    /// overlay nested inside a small fixed-size parent: the scrim comes
    /// from `style.background` (`$color.overlay` = #141b248c), the
    /// overlay centers its children (`align`/`justify` center,
    /// `$space.4` = 16px padding) and its child box is 460px wide.
    fn write_overlay_project(dir: &std::path::Path) {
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
      "id": "cc-overlay",
      "name": "CC Overlay",
      "author": "test",
      "created": "2026-01-01",
      "updated": "2026-01-01"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["board.json"],
    "frames": ["overlay.frame.json"],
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
          "on-surface": { "$value": "#1a1a1a" },
          "overlay": { "$value": "#141b248c" }
        }
      },
      "space": {
        "$type": "dimension",
        "tokens": { "4": { "$value": "16px" } }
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
    "meta": { "id": "cc", "title": "CC Overlay" },
    "parent": { "project": "cc-overlay" },
    "layout": "absolute",
    "frames": [
      {
        "id": "p-overlay",
        "frame": "overlay.frame.json",
        "position": { "x": 0, "y": 0 }
      }
    ]
  }
}"##,
        );
        write(
            dir,
            "overlay.frame.json",
            r##"{
  "Frame": {
    "id": "overlay",
    "title": "Overlay",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 320, "height": 200 },
    "state": {
      "ui.open": { "type": "bool", "default": true }
    },
    "root": {
      "id": "root",
      "type": "container",
      "props": { "container": { "layout": "column" } },
      "style": { "background": "$color.surface" },
      "children": [
        {
          "id": "small",
          "type": "container",
          "props": { "container": {
            "width": { "mode": "fixed", "value": 100 },
            "height": { "mode": "fixed", "value": 80 }
          } },
          "children": [
            {
              "id": "ov",
              "type": "overlay",
              "props": { "overlay": {
                "align": "center",
                "justify": "center",
                "padding": "$space.4",
                "width": { "mode": "fill" },
                "height": { "mode": "fill" }
              } },
              "style": { "background": "$color.overlay" },
              "visible": "@ui.open",
              "children": [
                {
                  "id": "box",
                  "type": "container",
                  "props": { "container": {
                    "width": { "mode": "fixed", "value": 460 }
                  } },
                  "style": { "background": "$color.surface" }
                }
              ]
            }
          ]
        },
        {
          "id": "label",
          "type": "text",
          "props": { "text": { "content": "content" } }
        }
      ]
    }
  }
}"##,
        );
    }

    /// Collect the paths of every box/group/text node in a subtree.
    fn collect_paths(node: &ProtoNode, out: &mut Vec<String>) {
        match node {
            ProtoNode::Box(b) => {
                out.push(b.path.clone());
                for child in &b.children {
                    collect_paths(child, out);
                }
            }
            ProtoNode::Group(g) => {
                out.push(g.path.clone());
                for child in &g.children {
                    collect_paths(child, out);
                }
            }
            ProtoNode::Text(t) => out.push(t.path.clone()),
            ProtoNode::Image(i) => out.push(i.path.clone()),
            ProtoNode::Chrome(c) => out.push(c.path.clone()),
        }
    }

    #[test]
    fn build_placement_hoists_the_overlay_to_the_placement_level_and_paints_it_last() {
        let tmp = std::env::temp_dir().join(format!("proto-cc-overlay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        write_overlay_project(&tmp);
        let project = load_project_dir(&tmp);
        let board = board_of(&project, "board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = ColorTokens::light();

        let id_prefix = placement_id_prefix(5, "board.json", "p-overlay");
        let build = build_placement(&project, &id_prefix, &board.frames[0], &rects[0], &colors);
        assert!(build.diags.is_empty(), "diags: {:?}", build.diags.items());
        let ProtoNode::Box(placement_box) = &build.node else {
            panic!("placement node must be a box")
        };

        // Paint order is tree order (pinned by the window tests): the
        // overlay wrapper is the LAST child of the placement box, after
        // all non-overlay content — the overlay paints last.
        assert_eq!(placement_box.children.len(), 2);
        let ProtoNode::Box(frame_root) = &placement_box.children[0] else {
            panic!("first child must be the frame root box")
        };
        assert_eq!(frame_root.path, "root");
        let ProtoNode::Group(wrapper) = &placement_box.children[1] else {
            panic!("the overlay must be the last child, wrapped in a Group")
        };
        assert_eq!(wrapper.path, "root/small/ov/overlay-wrap");

        // The wrapper covers the whole placement regardless of the
        // declaring parent's geometry: absolutely positioned, zero
        // insets, full size on both axes (the placement box is the
        // positioned containing block).
        assert_eq!(wrapper.style.position, Position::Absolute);
        assert_eq!(wrapper.style.inset, Edges::all(Length::from(px(0.0))));
        assert_eq!(
            wrapper.style.size.width,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(
            wrapper.style.size.height,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );

        // The overlay box inside carries the scrim (the resolved
        // $color.overlay = #141b248c), fills the wrapper, and lays out
        // its children per its align/justify/padding props.
        let ProtoNode::Box(overlay) = &wrapper.children[0] else {
            panic!("the wrapper must hold the overlay box")
        };
        assert_eq!(overlay.path, "root/small/ov");
        assert_eq!(
            overlay.background,
            Some(Background::from(Hsla::from(gpui_kit::rgba(0x141b248c))))
        );
        assert_eq!(
            overlay.style.size.width,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(
            overlay.style.size.height,
            Length::Definite(DefiniteLength::Fraction(1.0))
        );
        assert_eq!(overlay.style.align_items, Some(AlignItems::Center));
        assert_eq!(overlay.style.justify_content, Some(AlignContent::Center));
        assert_eq!(
            overlay.style.padding,
            Edges::all(DefiniteLength::from(px(16.0)))
        );
        // Children paint above the scrim, inside the overlay box.
        let ProtoNode::Box(box_child) = &overlay.children[0] else {
            panic!("the overlay child must convert to a box")
        };
        assert_eq!(box_child.path, "root/small/ov/box");
        assert_eq!(box_child.style.size.width, Length::from(px(460.0)));

        // Flow escape: the overlay left its declared position — the
        // frame content subtree no longer contains it (its slot
        // consumed no layout space).
        let mut content_paths = Vec::new();
        collect_paths(&placement_box.children[0], &mut content_paths);
        assert!(
            content_paths.iter().all(|p| !p.contains("/ov")),
            "the overlay must not render inline: {content_paths:?}"
        );
        assert!(content_paths.iter().any(|p| p == "root/small"));
        assert!(content_paths.iter().any(|p| p == "root/label"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // -- Issue #61: shaping cache (pure, no window) --

    /// Build a cache key with the given dimension values; everything not
    /// mentioned stays at the baseline so each test varies ONE dimension.
    fn shape_key(
        content: &str,
        font: &Font,
        font_size: f32,
        wrap_width: Option<f32>,
        scale_factor: f32,
    ) -> ShapeKey {
        ShapeKey {
            content: SharedString::from(content),
            font: font.clone(),
            font_size_bits: canonical_f32_bits(font_size),
            wrap_width_bits: wrap_width.map(canonical_f32_bits),
            scale_factor_bits: canonical_f32_bits(scale_factor),
        }
    }

    fn baseline_key() -> ShapeKey {
        shape_key("Hello", &Font::default(), 16.0, Some(100.0), 2.0)
    }

    fn default_lines() -> Rc<Vec<gpui_kit::WrappedLine>> {
        Rc::new(vec![gpui_kit::WrappedLine::default()])
    }

    #[test]
    fn shaping_cache_hits_on_an_identical_key() {
        let mut cache = ShapingCache::new();
        let key = baseline_key();
        let lines = default_lines();
        cache.insert(key.clone(), lines.clone());
        let hit = cache.get(&key).expect("identical key must hit");
        assert!(
            Rc::ptr_eq(&hit, &lines),
            "a hit lends the SAME shaped lines, never a copy"
        );
        assert_eq!(cache.len(), 1, "a hit must not duplicate the entry");
    }

    #[test]
    fn shaping_cache_misses_on_each_key_dimension_change() {
        let mut cache = ShapingCache::new();
        cache.insert(baseline_key(), default_lines());
        let bold = Font {
            weight: FontWeight::from(700.0),
            ..Font::default()
        };
        let cases: Vec<(&str, ShapeKey)> = vec![
            (
                "content",
                shape_key("World", &Font::default(), 16.0, Some(100.0), 2.0),
            ),
            ("font", shape_key("Hello", &bold, 16.0, Some(100.0), 2.0)),
            (
                "font size",
                shape_key("Hello", &Font::default(), 17.0, Some(100.0), 2.0),
            ),
            (
                "wrap width value",
                shape_key("Hello", &Font::default(), 16.0, Some(120.0), 2.0),
            ),
            (
                "wrap width presence",
                shape_key("Hello", &Font::default(), 16.0, None, 2.0),
            ),
            (
                "display scale factor",
                shape_key("Hello", &Font::default(), 16.0, Some(100.0), 1.0),
            ),
        ];
        for (dimension, key) in cases {
            assert!(cache.get(&key).is_none(), "a changed {dimension} must miss");
        }
        assert!(
            cache.get(&baseline_key()).is_some(),
            "the baseline still hits after all the misses"
        );
    }

    #[test]
    fn shaping_cache_evicts_the_least_recently_used_entry_at_the_bound() {
        let mut cache = ShapingCache::new();
        let keys: Vec<ShapeKey> = (0..SHAPING_CACHE_BOUND)
            .map(|i| {
                shape_key(
                    &format!("text {i}"),
                    &Font::default(),
                    16.0,
                    Some(100.0),
                    2.0,
                )
            })
            .collect();
        for key in &keys {
            cache.insert(key.clone(), default_lines());
        }
        assert_eq!(cache.len(), SHAPING_CACHE_BOUND);
        // Refresh key 0 so it becomes the MOST recently used; the next
        // insert must evict key 1 (the new LRU), not key 0.
        assert!(cache.get(&keys[0]).is_some());
        let extra = shape_key("overflow", &Font::default(), 16.0, Some(100.0), 2.0);
        cache.insert(extra.clone(), default_lines());
        assert_eq!(cache.len(), SHAPING_CACHE_BOUND, "the bound must hold");
        assert!(
            cache.get(&keys[0]).is_some(),
            "the refreshed entry survives eviction"
        );
        assert!(
            cache.get(&keys[1]).is_none(),
            "the least-recently-used entry is evicted"
        );
        assert!(cache.get(&extra).is_some());
    }

    #[test]
    fn shaping_cache_never_serves_stale_shaping_after_a_content_change() {
        // Content is part of the key, so invalidation is automatic: the
        // live bridge bumps content_revision and the rebuilt tree carries
        // the new string, which can never collide with the old entry.
        let mut cache = ShapingCache::new();
        let old = shape_key("Hello", &Font::default(), 16.0, Some(100.0), 2.0);
        cache.insert(old.clone(), default_lines());
        let new = shape_key("Hello!", &Font::default(), 16.0, Some(100.0), 2.0);
        assert!(
            cache.get(&new).is_none(),
            "changed content must miss, never hit the old entry"
        );
        let new_lines = default_lines();
        cache.insert(new.clone(), new_lines.clone());
        // Both revisions coexist as DISTINCT entries; the old content still
        // resolves to its own lines, never to the new content's shaping.
        let old_hit = cache.get(&old).expect("old content keeps its entry");
        assert!(!Rc::ptr_eq(&old_hit, &new_lines));
        assert!(Rc::ptr_eq(
            &cache.get(&new).expect("new content hits its own entry"),
            &new_lines
        ));
    }

    #[test]
    fn build_placement_plan_cache_hits_and_invalidates_on_revision_and_generation() {
        let mut project = example_project("component_catalog_proto");
        let board = board_of(&project, "catalog.board.json");
        let placement = board.frames[0].clone();
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let rect = rects[0].clone();
        let colors = ColorTokens::light();
        let mut cache = FramePlanCache::new();
        let calls = || FRAME_PLAN_CALLS.with(|c| c.get());
        let convert_calls = || FRAME_CONVERT_CALLS.with(|c| c.get());
        let build = |project: &LoadedProject,
                     rect: &PlacementRect,
                     cache: &mut FramePlanCache,
                     generation: u64,
                     content_revision: u64| {
            let key = FramePlanKey::new(
                generation,
                content_revision,
                "catalog.board.json",
                &placement.frame,
                &placement.id,
            );
            let id_prefix = placement_id_prefix(generation, "catalog.board.json", &placement.id);
            build_placement_impl(
                project,
                &id_prefix,
                &placement,
                rect,
                &colors,
                Some((cache, key)),
            )
        };
        let paths = |build: &PlacementBuild| {
            let mut paths = Vec::new();
            let ProtoNode::Box(placement_box) = &build.node else {
                panic!("placement node must be a box")
            };
            for child in &placement_box.children {
                collect_paths(child, &mut paths);
            }
            paths
        };

        let before = calls();
        let convert_before = convert_calls();
        let first = build(&project, &rect, &mut cache, 7, 11);
        assert_eq!(calls(), before + 1, "first build must plan");
        assert_eq!(
            convert_calls(),
            convert_before + 1,
            "first build must convert"
        );

        // Under a stable key production only ever varies the rect's x/y
        // (pan, via the hook's shifted_rects): w/h derive from the
        // placement/frame viewport, which is content-revision-scoped, so
        // zoom never changes logical rect geometry. The w/h mutation
        // below is therefore a deliberate SYNTHETIC stress, not a
        // production scenario: it pins that the hit serves the cached
        // conversion regardless of rect geometry (converted content is
        // rect-independent by construction — convert_frame_plan takes no
        // rect), while the placement box wrap still uses the current
        // rect. The hit must not re-run convert_frame_plan (issue #74).
        let mut varied_rect = rect.clone();
        varied_rect.x += 37.0;
        varied_rect.y -= 19.0;
        varied_rect.w *= 1.25;
        varied_rect.h *= 1.25;
        let second = build(&project, &varied_rect, &mut cache, 7, 11);
        assert_eq!(
            calls(),
            before + 1,
            "varied rect geometry with the same key must hit the plan cache"
        );
        assert_eq!(
            convert_calls(),
            convert_before + 1,
            "varied rect geometry with the same key and colors must not re-convert"
        );
        assert_eq!(paths(&first), paths(&second), "hit must preserve content");
        let ProtoNode::Box(second_box) = &second.node else {
            panic!("placement node must be a box")
        };
        assert_eq!(second_box.style.inset.left, Length::from(px(varied_rect.x)));
        assert_eq!(second_box.style.size.width, Length::from(px(varied_rect.w)));
        assert_eq!(cache.len(), 1);

        // A content change without a revision bump is outside the contract;
        // the live bridge bumps the revision for every applied change.
        for (path, frame) in &mut project.workspace.frames {
            if path == "catalog.frame.json" {
                frame
                    .state
                    .get_mut("ui.modal_open")
                    .expect("ui.modal_open state var")
                    .default = crate::IrValue::Bool(true);
            }
        }
        let third = build(&project, &rect, &mut cache, 7, 12);
        assert_eq!(calls(), before + 2, "a new content revision must miss");
        assert_eq!(
            convert_calls(),
            convert_before + 2,
            "a new content revision must re-convert"
        );
        assert!(
            paths(&third)
                .iter()
                .any(|path| path.ends_with("/overlay-wrap")),
            "the revised plan must contain the newly opened modal overlay"
        );
        assert_eq!(cache.len(), 1, "old revision entries must be cleared");

        let _fourth = build(&project, &rect, &mut cache, 8, 12);
        assert_eq!(calls(), before + 3, "a new project generation must miss");
        assert_eq!(
            convert_calls(),
            convert_before + 3,
            "a new project generation must re-convert"
        );
        assert_eq!(cache.len(), 1, "old generation entries must be cleared");
    }

    #[test]
    fn build_placement_conversion_cache_invalidates_on_editor_color_change() {
        // Issue #74: app-appearance (editor-color) changes bypass the live
        // bridge, so no content_revision bump marks them; the ConvertColors
        // fingerprint comparison on a plan-cache hit is the conversion
        // cache's only invalidation for them. Building the same key under
        // light then dark tokens must re-convert (FRAME_CONVERT_CALLS
        // increments) WITHOUT re-planning (FRAME_PLAN_CALLS unchanged), and
        // the placeholder label color must follow the new foreground.
        fn placeholder_texts<'a>(node: &'a ProtoNode, out: &mut Vec<&'a ProtoText>) {
            // Mirrors prototype_content_placeholder_labels_use_the_app_foreground:
            // placeholder boxes carry a transparent dashed border and their
            // label is a direct text child.
            match node {
                ProtoNode::Box(b) => {
                    let placeholder = b.border.as_ref().is_some_and(|border| {
                        border.color.is_transparent()
                            && border.style == gpui_kit::BorderStyle::Dashed
                    });
                    if placeholder {
                        for child in &b.children {
                            if let ProtoNode::Text(text) = child {
                                out.push(text);
                            }
                        }
                    }
                    for child in &b.children {
                        placeholder_texts(child, out);
                    }
                }
                ProtoNode::Group(group) => {
                    for child in &group.children {
                        placeholder_texts(child, out);
                    }
                }
                ProtoNode::Text(_) | ProtoNode::Chrome(_) | ProtoNode::Image(_) => {}
            }
        }

        let project = example_project("component_catalog_proto");
        let board = board_of(&project, "catalog.board.json");
        let placement = board.frames[0].clone();
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let rect = rects[0].clone();
        let mut cache = FramePlanCache::new();
        let plan_calls = || FRAME_PLAN_CALLS.with(|c| c.get());
        let convert_calls = || FRAME_CONVERT_CALLS.with(|c| c.get());
        let build = |colors: &ColorTokens, cache: &mut FramePlanCache| {
            let key =
                FramePlanKey::new(7, 11, "catalog.board.json", &placement.frame, &placement.id);
            let id_prefix = placement_id_prefix(7, "catalog.board.json", &placement.id);
            build_placement_impl(
                &project,
                &id_prefix,
                &placement,
                &rect,
                colors,
                Some((cache, key)),
            )
        };

        let light = ColorTokens::light();
        let dark = ColorTokens::dark();
        assert_ne!(
            light.foreground, dark.foreground,
            "the test needs distinct light/dark foregrounds"
        );

        let plan_before = plan_calls();
        let convert_before = convert_calls();
        let first = build(&light, &mut cache);
        assert_eq!(plan_calls(), plan_before + 1, "first build must plan");
        assert_eq!(
            convert_calls(),
            convert_before + 1,
            "first build must convert"
        );
        let mut first_texts = Vec::new();
        placeholder_texts(&first.node, &mut first_texts);
        assert!(
            !first_texts.is_empty(),
            "fixture must contain unsupported-node placeholders"
        );
        for text in &first_texts {
            assert_eq!(text.color, light.foreground, "path: {}", text.path);
        }

        // Same key, new editor colors: the fingerprint mismatch invalidates
        // the CONVERSION only — planning stays cached.
        let second = build(&dark, &mut cache);
        assert_eq!(
            plan_calls(),
            plan_before + 1,
            "an editor-color change must not re-plan"
        );
        assert_eq!(
            convert_calls(),
            convert_before + 2,
            "an editor-color change must re-convert"
        );
        let mut second_texts = Vec::new();
        placeholder_texts(&second.node, &mut second_texts);
        assert_eq!(second_texts.len(), first_texts.len());
        for text in &second_texts {
            assert_eq!(text.color, dark.foreground, "path: {}", text.path);
        }

        // The entry holds ONE conversion per key: switching back to light
        // mismatches the (now dark) fingerprint and re-converts again.
        let third = build(&light, &mut cache);
        assert_eq!(plan_calls(), plan_before + 1);
        assert_eq!(
            convert_calls(),
            convert_before + 3,
            "a fingerprint mismatch must re-convert in both directions"
        );
        let mut third_texts = Vec::new();
        placeholder_texts(&third.node, &mut third_texts);
        for text in &third_texts {
            assert_eq!(text.color, light.foreground, "path: {}", text.path);
        }
    }

    #[test]
    fn conversion_cache_hit_patches_the_clone_and_never_the_cached_content() {
        // Issue #74: patch_scroll_handles mutates ProtoNode in place, so a
        // conversion-cache hit must clone the cached PRE-patch subtree and
        // patch the clone. Two builds under one key against ONE retained
        // ScrollRegistry (like the production view owns, mod.rs) must share
        // the registry entries' owner/handle (Rc::ptr_eq), and the cached
        // entry's stored content must remain unpatched by both passes —
        // including the metrics Rcs, which the derived Clone would
        // otherwise share (issue #74 review: patch_scroll_handles assigns
        // fresh metrics to the tree node every frame).
        fn scrolls_of<'a>(node: &'a ProtoNode, out: &mut Vec<&'a ProtoScroll>) {
            match node {
                ProtoNode::Box(b) => {
                    if let Some(scroll) = &b.scroll {
                        out.push(scroll);
                    }
                    for child in &b.children {
                        scrolls_of(child, out);
                    }
                }
                ProtoNode::Group(g) => {
                    for child in &g.children {
                        scrolls_of(child, out);
                    }
                }
                ProtoNode::Text(_) | ProtoNode::Chrome(_) | ProtoNode::Image(_) => {}
            }
        }

        let project = example_project("component_catalog_proto");
        let board = board_of(&project, "catalog.board.json");
        let placement = board.frames[0].clone();
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let rect = rects[0].clone();
        let colors = ColorTokens::light();
        let mut cache = FramePlanCache::new();
        let key = FramePlanKey::new(7, 11, "catalog.board.json", &placement.frame, &placement.id);
        let id_prefix = placement_id_prefix(7, "catalog.board.json", &placement.id);

        // One retained registry across both builds.
        let mut entries: std::collections::HashMap<String, FrameScrollEntry> =
            std::collections::HashMap::new();
        let owner_counter = Rc::new(Cell::new(0));
        let build =
            |cache: &mut FramePlanCache,
             entries: &mut std::collections::HashMap<String, FrameScrollEntry>| {
                let mut build = build_placement_impl(
                    &project,
                    &id_prefix,
                    &placement,
                    &rect,
                    &colors,
                    Some((cache, key.clone())),
                );
                let mut registry = ScrollRegistry {
                    entries,
                    board_path: "catalog.board.json",
                    owner_counter: owner_counter.clone(),
                };
                patch_scroll_handles(&mut build.node, &mut registry, &placement.id);
                build
            };

        let convert_before = FRAME_CONVERT_CALLS.with(|c| c.get());
        let first = build(&mut cache, &mut entries);
        let second = build(&mut cache, &mut entries);
        assert_eq!(
            FRAME_CONVERT_CALLS.with(|c| c.get()),
            convert_before + 1,
            "the second build must hit the conversion cache"
        );
        assert!(
            !entries.is_empty(),
            "catalog fixture must contain scrollers"
        );

        let mut first_scrolls = Vec::new();
        scrolls_of(&first.node, &mut first_scrolls);
        let mut second_scrolls = Vec::new();
        scrolls_of(&second.node, &mut second_scrolls);
        assert!(!first_scrolls.is_empty());
        assert_eq!(first_scrolls.len(), second_scrolls.len());

        // Both patched trees share the registry entries' retained state.
        for (first_scroll, second_scroll) in first_scrolls.iter().zip(second_scrolls.iter()) {
            let entry = entries
                .get(&first_scroll.registry_key)
                .expect("registry entry");
            assert!(Rc::ptr_eq(&first_scroll.owner, &entry.owner));
            assert!(Rc::ptr_eq(&second_scroll.owner, &entry.owner));
            assert!(Rc::ptr_eq(&first_scroll.owner, &second_scroll.owner));
            // Issue #74 review: patch_scroll_handles assigns FRESH metrics
            // Rcs to the tree node every frame, so the two builds' trees
            // do NOT share metrics Rcs, and the entry aliases the LAST
            // patch pass's fresh Rcs (last writer wins, as pre-#74).
            assert!(
                !Rc::ptr_eq(
                    &first_scroll.metrics.viewport,
                    &second_scroll.metrics.viewport
                ),
                "each frame's tree must carry fresh metrics Rcs"
            );
            let entry_metrics = entry.custom_metrics.as_ref().expect("entry metrics");
            assert!(Rc::ptr_eq(
                &entry_metrics.viewport,
                &second_scroll.metrics.viewport
            ));
            assert!(Rc::ptr_eq(
                &entry_metrics.max_offset,
                &second_scroll.metrics.max_offset
            ));
        }

        // The cached entry's stored content was NOT mutated by either patch
        // pass: its scrollers still carry the fresh conversion-time
        // owner/handle/metrics, not the registry's retained ones.
        let cached = cache.entries.get(&key).expect("cached entry");
        let converted = cached.converted.as_ref().expect("cached conversion");
        let mut cached_scrolls = Vec::new();
        for node in &converted.content {
            scrolls_of(node, &mut cached_scrolls);
        }
        assert_eq!(cached_scrolls.len(), first_scrolls.len());
        for (cached_scroll, patched_scroll) in cached_scrolls.iter().zip(first_scrolls.iter()) {
            let entry = entries
                .get(&cached_scroll.registry_key)
                .expect("registry entry");
            assert!(
                !Rc::ptr_eq(&cached_scroll.owner, &entry.owner),
                "cached content must keep its conversion-time owner"
            );
            assert!(!Rc::ptr_eq(&cached_scroll.owner, &patched_scroll.owner));
            // Issue #74 review: the derived Clone would SHARE the metrics
            // Rcs; patch_scroll_handles must have replaced them on the
            // clone, so the cached original's metrics are different Rcs.
            assert!(
                !Rc::ptr_eq(
                    &cached_scroll.metrics.viewport,
                    &patched_scroll.metrics.viewport
                ),
                "cached content must not share the clone's metrics viewport Rc"
            );
            assert!(
                !Rc::ptr_eq(
                    &cached_scroll.metrics.max_offset,
                    &patched_scroll.metrics.max_offset
                ),
                "cached content must not share the clone's metrics max_offset Rc"
            );
        }
        // Handle state proves it too: writing through the registry entries
        // is visible in both patched trees but not in the cached content.
        for entry in entries.values() {
            entry.handle.set_offset(point(px(0.0), px(-3.0)));
        }
        for patched_scroll in first_scrolls.iter().chain(second_scrolls.iter()) {
            assert_eq!(patched_scroll.handle.offset().y, px(-3.0));
        }
        for cached_scroll in &cached_scrolls {
            assert_eq!(
                cached_scroll.handle.offset().y,
                px(0.0),
                "cached content must not share the registry handle"
            );
        }
        // Metrics state proves it too (issue #74 review): writing through
        // the patched clone's metrics — exactly what the scroller prepaint
        // does every frame — must not be visible in the cached original,
        // which keeps its pristine conversion-time defaults.
        for patched_scroll in first_scrolls.iter().chain(second_scrolls.iter()) {
            *patched_scroll.metrics.viewport.borrow_mut() = logical_rect(1.0, 2.0, 30.0, 40.0);
            *patched_scroll.metrics.max_offset.borrow_mut() = point(px(5.0), px(6.0));
        }
        for cached_scroll in &cached_scrolls {
            let viewport = cached_scroll.metrics.viewport.borrow();
            assert_eq!(viewport.origin.x, px(0.0));
            assert_eq!(viewport.origin.y, px(0.0));
            assert_eq!(viewport.size.width, px(0.0));
            assert_eq!(viewport.size.height, px(0.0));
            let max_offset = cached_scroll.metrics.max_offset.borrow();
            assert_eq!(max_offset.x, px(0.0));
            assert_eq!(max_offset.y, px(0.0));
        }
    }

    #[test]
    fn conversion_cache_keeps_two_mounts_of_one_frame_scroll_independent() {
        // Issue #74 review coverage: the catalog board mounts
        // catalog.frame.json TWICE (catalog-desktop, catalog-dark). Each
        // mount has its own FramePlanKey (the placement id is part of the
        // key) and its own id prefix, so its scrollers get distinct
        // registry keys and distinct retained state. Building both mounts
        // through the conversion cache against ONE registry must keep
        // their scroll state fully independent — on the cold builds and
        // on cache hits alike.
        fn scrolls_of<'a>(node: &'a ProtoNode, out: &mut Vec<&'a ProtoScroll>) {
            match node {
                ProtoNode::Box(b) => {
                    if let Some(scroll) = &b.scroll {
                        out.push(scroll);
                    }
                    for child in &b.children {
                        scrolls_of(child, out);
                    }
                }
                ProtoNode::Group(g) => {
                    for child in &g.children {
                        scrolls_of(child, out);
                    }
                }
                ProtoNode::Text(_) | ProtoNode::Chrome(_) | ProtoNode::Image(_) => {}
            }
        }

        let project = example_project("component_catalog_proto");
        let board = board_of(&project, "catalog.board.json");
        assert_eq!(board.frames.len(), 2, "catalog mounts the frame twice");
        assert_eq!(
            board.frames[0].frame, board.frames[1].frame,
            "both mounts reference the same frame"
        );
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = ColorTokens::light();
        let mut cache = FramePlanCache::new();
        let mut entries: std::collections::HashMap<String, FrameScrollEntry> =
            std::collections::HashMap::new();
        let owner_counter = Rc::new(Cell::new(0));

        let build_mount =
            |index: usize,
             cache: &mut FramePlanCache,
             entries: &mut std::collections::HashMap<String, FrameScrollEntry>| {
                let placement = &board.frames[index];
                let key =
                    FramePlanKey::new(7, 11, "catalog.board.json", &placement.frame, &placement.id);
                let id_prefix = placement_id_prefix(7, "catalog.board.json", &placement.id);
                let mut build = build_placement_impl(
                    &project,
                    &id_prefix,
                    placement,
                    &rects[index],
                    &colors,
                    Some((cache, key)),
                );
                let mut registry = ScrollRegistry {
                    entries,
                    board_path: "catalog.board.json",
                    owner_counter: owner_counter.clone(),
                };
                patch_scroll_handles(&mut build.node, &mut registry, &placement.id);
                build
            };

        let convert_before = FRAME_CONVERT_CALLS.with(|c| c.get());
        let first_a = build_mount(0, &mut cache, &mut entries);
        let first_b = build_mount(1, &mut cache, &mut entries);
        assert_eq!(
            FRAME_CONVERT_CALLS.with(|c| c.get()),
            convert_before + 2,
            "each mount converts once on its cold build"
        );
        assert_eq!(cache.len(), 2, "each mount has its own cache entry");

        let mut scrolls_a = Vec::new();
        scrolls_of(&first_a.node, &mut scrolls_a);
        let mut scrolls_b = Vec::new();
        scrolls_of(&first_b.node, &mut scrolls_b);
        assert!(
            !scrolls_a.is_empty() && !scrolls_b.is_empty(),
            "catalog fixture must have scrollers in both mounts"
        );
        assert_eq!(
            entries.len(),
            scrolls_a.len() + scrolls_b.len(),
            "every scroller of both mounts gets a distinct registry entry"
        );
        let keys_a: std::collections::HashSet<&str> =
            scrolls_a.iter().map(|s| s.registry_key.as_str()).collect();
        let keys_b: std::collections::HashSet<&str> =
            scrolls_b.iter().map(|s| s.registry_key.as_str()).collect();
        assert!(
            keys_a.is_disjoint(&keys_b),
            "mounts are namespaced per placement id"
        );
        for scroll_a in &scrolls_a {
            for scroll_b in &scrolls_b {
                assert!(!Rc::ptr_eq(&scroll_a.owner, &scroll_b.owner));
                assert!(!Rc::ptr_eq(
                    &scroll_a.metrics.viewport,
                    &scroll_b.metrics.viewport
                ));
            }
        }
        // Writing through mount A's retained handles is invisible to mount B.
        for scroll_a in &scrolls_a {
            let entry = entries.get(&scroll_a.registry_key).expect("entry");
            entry.handle.set_offset(point(px(0.0), px(-9.0)));
        }
        for scroll_b in &scrolls_b {
            assert_eq!(scroll_b.handle.offset().y, px(0.0));
        }

        // Cache hits for both mounts: no re-conversion, and the scroll
        // state stays independent after re-patching the clones.
        let second_a = build_mount(0, &mut cache, &mut entries);
        let second_b = build_mount(1, &mut cache, &mut entries);
        assert_eq!(
            FRAME_CONVERT_CALLS.with(|c| c.get()),
            convert_before + 2,
            "both mounts hit the conversion cache"
        );
        let mut scrolls_a2 = Vec::new();
        scrolls_of(&second_a.node, &mut scrolls_a2);
        let mut scrolls_b2 = Vec::new();
        scrolls_of(&second_b.node, &mut scrolls_b2);
        for scroll_a in &scrolls_a2 {
            for scroll_b in &scrolls_b2 {
                assert!(!Rc::ptr_eq(&scroll_a.owner, &scroll_b.owner));
            }
        }
        // Mount A's retained offset survived its own cache hit...
        for scroll_a in &scrolls_a2 {
            assert_eq!(scroll_a.handle.offset().y, px(-9.0));
        }
        // ...and never leaked into mount B.
        for scroll_b in &scrolls_b2 {
            assert_eq!(scroll_b.handle.offset().y, px(0.0));
        }
    }

    // --- issue #59: placement-level viewport culling (tree-build level) ---

    /// The placement-box paths of a built canvas's root children, in order.
    fn placement_box_paths(canvas: &CustomCanvas) -> Vec<String> {
        canvas_root(canvas)
            .children
            .iter()
            .filter_map(|child| match child {
                ProtoNode::Box(b) => Some(b.path.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn culling_skips_offscreen_resolved_build_but_keeps_inline_chrome() {
        // Issue #59: an offscreen RESOLVED placement skips plan/build/node,
        // but its frame-title and player chrome still build inline (no
        // early-continue); a None viewport (first frame / direct callers)
        // builds everything.
        let project = example_project("hello_tabs_proto");
        let board = board_of(&project, "hello.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = ColorTokens::light();
        let view_states = super::super::player::FrameViewStore::new();
        let hits = Rc::new(RefCell::new(Vec::new()));
        let mut cache = FramePlanCache::new();
        let shaping_cache = Rc::new(RefCell::new(ShapingCache::new()));
        let calls = || FRAME_PLAN_CALLS.with(|c| c.get());
        let mobile = placement_id_prefix(7, "hello.board.json", "hello-mobile");
        let watch = placement_id_prefix(7, "hello.board.json", "hello-watch");
        // Scale-1 viewport [0,0,400,900] covers hello-mobile (0,0,390,844)
        // but not hello-watch (450,0,396,484), even with the 1px hairline.
        let viewport = PlacementViewport::from_scroll_offset(0.0, 0.0, 400.0, 900.0, 1.0);

        let before = calls();
        let culled_canvas = with_test_registry("hello.board.json", |scrolls| {
            prototype_content_with_cache(
                &project,
                board,
                "hello.board.json",
                &rects,
                Some(viewport),
                1.0,
                2000.0,
                2000.0,
                7,
                &colors,
                scrolls,
                Some(PlayerChromeInput {
                    view_states: &view_states,
                    hits: hits.clone(),
                }),
                &mut cache,
                1,
                &shaping_cache,
            )
        });
        assert_eq!(calls(), before + 1, "only the visible placement plans");
        assert_eq!(
            placement_box_paths(&culled_canvas),
            vec![format!("{mobile}/placement")],
            "the offscreen placement node is omitted"
        );
        // Chrome for BOTH placements still builds inline in tree order.
        let titles = canvas_root(&culled_canvas)
            .children
            .iter()
            .filter(|child| {
                matches!(child, ProtoNode::Chrome(c) if matches!(c.kind, ChromeKind::FrameTitle(_)))
            })
            .count();
        assert_eq!(titles, 2, "both frame titles remain");
        assert_eq!(
            player_buttons_of(&culled_canvas).len(),
            6,
            "both player strips remain"
        );

        // None viewport (first frame): everything builds; the already-built
        // placement hits the plan cache, the previously-culled one plans.
        let full_canvas = with_test_registry("hello.board.json", |scrolls| {
            prototype_content_with_cache(
                &project,
                board,
                "hello.board.json",
                &rects,
                None,
                1.0,
                2000.0,
                2000.0,
                7,
                &colors,
                scrolls,
                Some(PlayerChromeInput {
                    view_states: &view_states,
                    hits: hits.clone(),
                }),
                &mut cache,
                1,
                &shaping_cache,
            )
        });
        assert_eq!(calls(), before + 2, "None builds all; one new plan");
        assert_eq!(
            placement_box_paths(&full_canvas),
            vec![format!("{mobile}/placement"), format!("{watch}/placement")]
        );
    }

    #[test]
    fn culling_never_culls_a_fallback_placement_label() {
        // Issue #59: cull eligibility matches build_placement_impl's frame
        // lookup, so a STALE rect.resolved whose frame is missing takes the
        // rect-only fallback and is NEVER culled — its label chip survives
        // even offscreen.
        let mut project = example_project("hello_tabs_proto");
        for (_, board) in &mut project.workspace.boards {
            for placement in &mut board.frames {
                if placement.id == "hello-watch" {
                    placement.frame = "missing.frame.json".into();
                }
            }
        }
        let board = board_of(&project, "hello.board.json");
        let mut rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        assert!(!rects[1].resolved, "hello-watch frame now dangles");
        // Stale rect: the resolved flag captured before the frame dangled.
        rects[1].resolved = true;
        let colors = ColorTokens::light();
        let mut cache = FramePlanCache::new();
        let shaping_cache = Rc::new(RefCell::new(ShapingCache::new()));
        let viewport = PlacementViewport::from_scroll_offset(0.0, 0.0, 400.0, 900.0, 1.0);
        let watch = placement_id_prefix(7, "hello.board.json", "hello-watch");
        let canvas = with_test_registry("hello.board.json", |scrolls| {
            prototype_content_with_cache(
                &project,
                board,
                "hello.board.json",
                &rects,
                Some(viewport),
                1.0,
                2000.0,
                2000.0,
                7,
                &colors,
                scrolls,
                None,
                &mut cache,
                1,
                &shaping_cache,
            )
        });
        let watch_box = canvas_root(&canvas)
            .children
            .iter()
            .find_map(|child| match child {
                ProtoNode::Box(b) if b.path == format!("{watch}/placement") => Some(b),
                _ => None,
            })
            .expect("the frameless fallback placement is built, not culled");
        assert!(
            !watch_box.clip_children,
            "fallback box does not clip content"
        );
        assert!(
            watch_box
                .children
                .iter()
                .any(|c| matches!(c, ProtoNode::Chrome(_))),
            "the fallback label chip survives offscreen"
        );
    }

    #[test]
    fn culling_cull_visible_reuses_the_cached_plan() {
        // Issue #59: culling skips the build WITHOUT evicting the plan cache
        // (the key carries no rect/viewport), so a cull->visible transition
        // converts the SAME cached plan instead of re-planning. Issue #74:
        // the same holds for the cached conversion — a culled placement
        // converts nothing, and a cull->visible transition serves the
        // cached conversion without re-converting.
        let project = example_project("hello_tabs_proto");
        let board = board_of(&project, "hello.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let colors = ColorTokens::light();
        let mut cache = FramePlanCache::new();
        let shaping_cache = Rc::new(RefCell::new(ShapingCache::new()));
        let calls = || FRAME_PLAN_CALLS.with(|c| c.get());
        let convert_calls = || FRAME_CONVERT_CALLS.with(|c| c.get());
        let both = PlacementViewport::from_scroll_offset(0.0, 0.0, 2000.0, 2000.0, 1.0);
        let mobile_only = PlacementViewport::from_scroll_offset(0.0, 0.0, 400.0, 900.0, 1.0);
        let build = |viewport: Option<PlacementViewport>, cache: &mut FramePlanCache| {
            with_test_registry("hello.board.json", |scrolls| {
                prototype_content_with_cache(
                    &project,
                    board,
                    "hello.board.json",
                    &rects,
                    viewport,
                    1.0,
                    2000.0,
                    2000.0,
                    7,
                    &colors,
                    scrolls,
                    None,
                    cache,
                    1,
                    &shaping_cache,
                )
            })
        };

        let before = calls();
        let convert_before = convert_calls();
        let _ = build(Some(both), &mut cache);
        assert_eq!(calls(), before + 2, "both placements plan initially");
        assert_eq!(
            convert_calls(),
            convert_before + 2,
            "both placements convert initially"
        );
        assert_eq!(cache.len(), 2);
        let _ = build(Some(mobile_only), &mut cache);
        assert_eq!(
            calls(),
            before + 2,
            "culling the offscreen one plans nothing"
        );
        assert_eq!(
            convert_calls(),
            convert_before + 2,
            "a culled placement converts nothing and the visible one hits"
        );
        assert_eq!(cache.len(), 2, "culling does not evict the cached plan");
        let _ = build(Some(both), &mut cache);
        assert_eq!(calls(), before + 2, "cull->visible reuses the cached plan");
        assert_eq!(
            convert_calls(),
            convert_before + 2,
            "cull->visible serves the cached conversion without re-converting"
        );
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn build_placement_catalog_modal_paints_last_with_the_overlay_scrim() {
        // Proof over the real fixture, through the placement builder.
        let mut project = example_project("component_catalog_proto");
        let colors = ColorTokens::light();
        let id_prefix = placement_id_prefix(5, "catalog.board.json", "catalog-desktop");

        // Default state (`ui.modal_open` false): the modal renders
        // hidden — no overlay wrapper anywhere (CORRECT static
        // behavior, no special-casing).
        {
            let board = board_of(&project, "catalog.board.json");
            let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
            let build = build_placement(&project, &id_prefix, &board.frames[0], &rects[0], &colors);
            let ProtoNode::Box(placement_box) = &build.node else {
                panic!("placement node must be a box")
            };
            let mut paths = Vec::new();
            for child in &placement_box.children {
                collect_paths(child, &mut paths);
            }
            assert!(
                paths.iter().all(|p| !p.ends_with("/overlay-wrap")),
                "the hidden catalog modal must not paint: {paths:?}"
            );
        }

        // Force the state open: the modal overlay hoists to the
        // placement level and paints last with the $color.overlay scrim.
        for (path, frame) in &mut project.workspace.frames {
            if path == "catalog.frame.json" {
                frame
                    .state
                    .get_mut("ui.modal_open")
                    .expect("ui.modal_open state var")
                    .default = crate::IrValue::Bool(true);
            }
        }
        let board = board_of(&project, "catalog.board.json");
        let rects = super::super::board_canvas::placement_rects(&project.workspace, board);
        let build = build_placement(&project, &id_prefix, &board.frames[0], &rects[0], &colors);
        let ProtoNode::Box(placement_box) = &build.node else {
            panic!("placement node must be a box")
        };
        let Some(ProtoNode::Group(wrapper)) = placement_box.children.last() else {
            panic!("the overlay wrapper must be the LAST placement child (paints last)")
        };
        assert_eq!(
            wrapper.path,
            "root/main/content/sec-misc/d-modal/d-modal-body/modal/overlay-wrap"
        );
        assert_eq!(wrapper.style.position, Position::Absolute);
        let ProtoNode::Box(overlay) = &wrapper.children[0] else {
            panic!("the wrapper must hold the overlay box")
        };
        // The scrim: $color.overlay = #141b248c in the catalog theme.
        assert_eq!(
            overlay.background,
            Some(Background::from(Hsla::from(gpui_kit::rgba(0x141b248c))))
        );
        // The 460px modal-box child, inside the overlay box.
        let mut overlay_paths = Vec::new();
        collect_paths(&wrapper.children[0], &mut overlay_paths);
        assert!(
            overlay_paths
                .iter()
                .any(|p| p.ends_with("/modal/modal-box")),
            "the modal-box must paint inside the overlay: {overlay_paths:?}"
        );
        let ProtoNode::Box(modal_box) = &overlay.children[0] else {
            panic!("the modal-box must be the overlay's child")
        };
        assert_eq!(modal_box.style.size.width, Length::from(px(460.0)));
    }

    /// Write a minimal temp project whose only frame root is a text leaf
    /// carrying box paint, covering the production-compatible painted
    /// text path through project loading and placement conversion.
    fn write_painted_text_root_project(dir: &std::path::Path) {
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
        "text": { "content": "painted root", "size": "$text.md" }
      },
      "style": { "background": "$color.surface", "color": "$color.on-surface" }
    }
  }
}"##,
        );
    }

    // -- Item 5: inner scrolling + scrollbars + Wave A2 routing --
    use super::super::frame_plan::ScrollbarPaint;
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
            ProtoNode::Text(_) | ProtoNode::Chrome(_) | ProtoNode::Image(_) => None,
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
        use super::super::frame_plan::ScrollbarPaint;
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
        // Item 5: building the canvas registers every scroller in the
        // shared registry with the custom metrics override and wires
        // the RETAINED handle/owner into the tree (Rc-shared with the
        // entry). patch_scroll_handles is the registry's only writer
        // since the native emitter was deleted.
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
                None,
            )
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

        // A painted text root has no scrollers and must not create
        // unrelated registry entries.
        let tmp2 =
            std::env::temp_dir().join(format!("proto-cc-scroll-painted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp2);
        write_painted_text_root_project(&tmp2);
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
                None,
            );
        }
        assert!(
            entries2.is_empty(),
            "a root without scrollers must not write registry entries"
        );
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&tmp2);
    }

    #[test]
    fn patch_scroll_handles_reuse_refreshes_mode_and_retains_state() {
        // On registry-entry REUSE the entry mode is refreshed from the
        // plan (previously only or_insert_with set it). Unreachable with
        // static IR — a node's overflow axis never changes between
        // frames — but pinned so a future dynamic-mode conversion cannot
        // silently leave a stale mode; the retained handle/owner must
        // stay shared across the reuse.
        fn scroll_box(mode: OverflowMode) -> ProtoNode {
            ProtoNode::Box(ProtoBox {
                path: "root".into(),
                style: base_style(),
                background: None,
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: Some(ProtoScroll {
                    registry_key: "root-scroll".into(),
                    element_id: "root".into(),
                    mode,
                    handle: ScrollHandle::new(),
                    owner: Rc::new(RefCell::new(OwnerHitState::default())),
                    metrics: CustomScrollMetrics::default(),
                    padding: [0.0; 4],
                    scrollbar: None,
                }),
                children: Vec::new(),
            })
        }

        let mut entries = std::collections::HashMap::new();
        let (first, second) = {
            let mut registry = ScrollRegistry {
                entries: &mut entries,
                board_path: "board.json",
                owner_counter: Rc::new(Cell::new(0)),
            };
            let mut first = scroll_box(OverflowMode::ScrollY);
            patch_scroll_handles(&mut first, &mut registry, "main");
            // Second pass: same registry key, different mode -> REUSE.
            let mut second = scroll_box(OverflowMode::ScrollX);
            patch_scroll_handles(&mut second, &mut registry, "main");
            (first, second)
        };
        assert_eq!(entries.len(), 1, "reuse must not create a second entry");
        let entry = entries.get("root-scroll").expect("registry entry");
        assert_eq!(
            entry.mode,
            OverflowMode::ScrollX,
            "reuse must refresh the entry mode"
        );
        let ProtoNode::Box(first_box) = &first else {
            panic!("first must be a box")
        };
        let ProtoNode::Box(second_box) = &second else {
            panic!("second must be a box")
        };
        let first_scroll = first_box.scroll.as_ref().expect("first scroll plan");
        let second_scroll = second_box.scroll.as_ref().expect("second scroll plan");
        // The retained owner state is shared across the reuse.
        assert!(Rc::ptr_eq(&first_scroll.owner, &second_scroll.owner));
        assert!(Rc::ptr_eq(&entry.owner, &second_scroll.owner));
        // The retained handle is shared: writing through the entry is
        // visible through both trees' plans.
        entry.handle.set_offset(point(px(0.0), px(-3.0)));
        assert_eq!(first_scroll.handle.offset().y, px(-3.0));
        assert_eq!(second_scroll.handle.offset().y, px(-3.0));
    }

    // ---- Parity audit: missing conversion pinning tests ----
    // Plain #[test]s (no window), so they run under both the `gui` and
    // `driver` feature sets. These pin conversion paths a parity audit
    // found implemented but untested.
    use super::super::eval::support::{constructed_frame, frame_of, parse_node};

    #[test]
    fn box_min_max_sizing_conversion_carries_all_four_edges() {
        // The box converter writes each explicit min/max metric into the
        // matching min_size/max_size edge of the GPUI style.
        let mut plan = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        plan.min_width = Some(10.0);
        plan.max_width = Some(200.0);
        plan.min_height = Some(20.0);
        plan.max_height = Some(400.0);
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("box must convert")
        };
        assert_eq!(b.style.min_size.width, Length::from(px(10.0)));
        assert_eq!(b.style.max_size.width, Length::from(px(200.0)));
        assert_eq!(b.style.min_size.height, Length::from(px(20.0)));
        assert_eq!(b.style.max_size.height, Length::from(px(400.0)));
    }

    #[test]
    fn text_min_max_sizing_conversion_carries_all_four_edges() {
        // The text converter applies the same four min/max edges as the
        // box converter (production's `apply_sizing` parity).
        let mut plan = text_plan("root", "sized", Some(16.0), None, None, SizeSpec::Hug);
        plan.min_width = Some(10.0);
        plan.max_width = Some(200.0);
        plan.min_height = Some(20.0);
        plan.max_height = Some(400.0);
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("text must convert")
        };
        assert_eq!(t.style.min_size.width, Length::from(px(10.0)));
        assert_eq!(t.style.max_size.width, Length::from(px(200.0)));
        assert_eq!(t.style.min_size.height, Length::from(px(20.0)));
        assert_eq!(t.style.max_size.height, Length::from(px(400.0)));
    }

    #[test]
    fn box_margin_conversion_carries_each_edge() {
        // The box converter maps the layout margin [top, right, bottom,
        // left] onto the GPUI style margin edges in the same order.
        let mut plan = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        plan.layout.as_mut().unwrap().margin = [1.0, 2.0, 3.0, 4.0];
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
        else {
            panic!("box must convert")
        };
        assert_eq!(b.style.margin.top, Length::from(px(1.0)));
        assert_eq!(b.style.margin.right, Length::from(px(2.0)));
        assert_eq!(b.style.margin.bottom, Length::from(px(3.0)));
        assert_eq!(b.style.margin.left, Length::from(px(4.0)));
    }

    #[test]
    fn align_mapping_covers_every_align_variant() {
        // Every Align arm maps to its production AlignItems counterpart
        // on a row/column box; no two variants intentionally share a
        // style, so each mapping is asserted explicitly.
        for (align, expected) in [
            (Align::Start, AlignItems::Start),
            (Align::Center, AlignItems::Center),
            (Align::End, AlignItems::End),
            (Align::Stretch, AlignItems::Stretch),
        ] {
            let mut plan = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
            plan.layout.as_mut().unwrap().align = align;
            let Some(ProtoNode::Box(b)) =
                plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
            else {
                panic!("box must convert")
            };
            assert_eq!(
                b.style.align_items,
                Some(expected),
                "align {align:?} must map to {expected:?}"
            );
        }
    }

    #[test]
    fn justify_mapping_covers_every_justify_variant() {
        // Every Justify arm maps to its production AlignContent
        // counterpart on a row/column box (Between → SpaceBetween,
        // Around → SpaceAround); no two variants intentionally share a
        // style, so each mapping is asserted explicitly.
        for (justify, expected) in [
            (Justify::Start, AlignContent::Start),
            (Justify::Center, AlignContent::Center),
            (Justify::End, AlignContent::End),
            (Justify::Between, AlignContent::SpaceBetween),
            (Justify::Around, AlignContent::SpaceAround),
        ] {
            let mut plan = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
            plan.layout.as_mut().unwrap().justify = justify;
            let Some(ProtoNode::Box(b)) =
                plan_to_proto_in(&NodePlan::Node(plan), &col_parent(), 1.0)
            else {
                panic!("box must convert")
            };
            assert_eq!(
                b.style.justify_content,
                Some(expected),
                "justify {justify:?} must map to {expected:?}"
            );
        }
    }

    #[test]
    fn repeat_expansion_survives_the_custom_conversion_path() {
        // End-to-end: the shared planner expands the `repeat` prop of
        // list.frame.json's `item` child (8 inline data rows keyed by
        // int id) and the custom converter keeps every expanded child
        // with its typed repeat path, in order, alias bindings intact.
        let project = example_project("hello_tabs_proto");
        let frame = frame_of(&project.workspace, "list.frame.json");
        let ctx = EvalContext::new(
            &project.workspace,
            &project.themes,
            "list.frame.json",
            frame,
            None,
        );
        let mut diags = super::super::diagnostics::RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "test-prefix", &mut diags);
        let colors = ColorTokens::light();
        let Some(ProtoNode::Box(root)) = plan_to_proto_with_colors(
            &plan,
            &ParentCtx::Viewport,
            1.0,
            ConvertColors {
                placeholder_text: colors.foreground,
            },
        ) else {
            panic!("frame root must convert")
        };
        // root/list is the scroll container; its repeated `item` child
        // expands into 8 instances with typed domain-key paths.
        let ProtoNode::Box(list) = &root.children[0] else {
            panic!("root's first child must be the list box")
        };
        assert_eq!(list.path, "root/list");
        assert_eq!(list.children.len(), 8);
        for (i, child) in list.children.iter().enumerate() {
            let ProtoNode::Box(item) = child else {
                panic!("repeat item must convert to a box")
            };
            assert_eq!(
                item.path,
                format!("root/list/item[int:{}]", i + 1),
                "repeat paths must be typed and in order"
            );
        }
        // The repeat alias binding survives conversion: the first
        // item's label text carries the first row's label.
        let ProtoNode::Box(item) = &list.children[0] else {
            panic!("repeat item must convert to a box")
        };
        let ProtoNode::Box(body) = &item.children[0] else {
            panic!("item body must convert to a box")
        };
        let ProtoNode::Text(label) = &body.children[0] else {
            panic!("item label must convert to a text leaf")
        };
        assert_eq!(label.content, SharedString::from("First item"));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn failed_repeat_expansion_converts_to_an_identified_placeholder() {
        // Mirror of the planner-level failed-repeat expectation, driven
        // through the custom conversion path: an unreadable repeat
        // source (mock data source) yields an identified placeholder in
        // the plan, and the converter renders it as an identified box
        // with a "repeat failed" label — never a silent empty render.
        let project = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.data = Some(crate::FrameData {
            source: "mock".into(),
            fixtures: None,
            schema: None,
            value: None,
            endpoint: None,
        });
        let mut root = frame.root.clone();
        root.children = vec![parse_node(
            r#"{ "id": "items", "type": "container",
                 "repeat": { "over": "@data", "as": "row", "key": "id" } }"#,
        )];
        frame.root = root;
        let ctx = EvalContext::new(
            &project.workspace,
            &project.themes,
            "constructed.frame.json",
            &frame,
            None,
        );
        let mut diags = super::super::diagnostics::RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let colors = ColorTokens::light();
        let Some(ProtoNode::Box(root_box)) = plan_to_proto_with_colors(
            &plan,
            &ParentCtx::Viewport,
            1.0,
            ConvertColors {
                placeholder_text: colors.foreground,
            },
        ) else {
            panic!("frame root must convert")
        };
        // The failed repeat becomes one identified placeholder child.
        assert_eq!(root_box.children.len(), 1);
        let ProtoNode::Box(placeholder) = &root_box.children[0] else {
            panic!("failed repeat must convert to a placeholder box")
        };
        // The placeholder label names the failure reason.
        let ProtoNode::Text(label) = &placeholder.children[0] else {
            panic!("placeholder must carry its label text")
        };
        assert!(
            label.content.starts_with("repeat failed"),
            "label must start with 'repeat failed', got {:?}",
            label.content
        );
        assert!(
            !diags.is_empty(),
            "a failed repeat must record a diagnostic"
        );
    }

    // Window tests: these mount a real GPUI window through
    // `#[gpui_kit::test]` / `TestAppContext` / `TestWindowExt` /
    // `VisualTestContext`, which exist only with gpui-kit test-support
    // (enabled by the `driver` feature, NOT by plain `gui`). They live
    // in this driver-gated submodule; cfg-stripping runs before
    // attribute-macro expansion, so gating the module is sufficient.
    // Helpers shared with the plain `#[test]`s stay in the outer module
    // and are imported here via `use super::*`.
    #[cfg(feature = "driver")]
    mod window_tests {
        use super::*;
        // Trait imports used only by the window tests (`as _` imports are
        // not re-exported by the `use super::*` glob above).
        use gpui_kit::{AppContext as _, IntoElement};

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
                    logical_widths: [1.0; 4],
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
                        logical_widths: [2.0; 4],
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
                        chrome.1,
                        [1.0; 4],
                        "chrome outline must stay a 1px hairline (1 GPUI logical px, screen-space) at zoom {scale}"
                    );
                    assert_eq!(chrome.2, gpui_kit::BorderStyle::Solid);
                    for side in ir.1 {
                        assert!(
                            (side - 2.0 * scale).abs() < 0.001,
                            "IR border must scale with zoom {scale}: painted {side}"
                        );
                    }
                }
            })
            .unwrap();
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
                    widths: [4.0; 4],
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
                    (child_rect.origin.x.as_f32() - parent_rect.origin.x.as_f32() - 4.0).abs()
                        < 0.01,
                    "child x must be inset by the border: {child_rect:?} vs {parent_rect:?}"
                );
                assert!(
                    (child_rect.origin.y.as_f32() - parent_rect.origin.y.as_f32() - 4.0).abs()
                        < 0.01,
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
        async fn overflow_child_is_clipped_for_paint_and_hitboxes(
            cx: &mut gpui_kit::TestAppContext,
        ) {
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
            let (handle, _view) =
                open_host_tree(cx, 1.0, probe.clone(), nested_overflow_tree()).await;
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
                        a11y_key: "root/text".into(),
                        style: text_style,
                        content: SharedString::from("Hi"),
                        font_size: px(16.0),
                        font_size_rem: None,
                        line_height: px(24.0),
                        line_height_rem: None,
                        color: Hsla::from(gpui_kit::rgb(0x000000)),
                        font: Font::default(),
                        wrap: TextWrap::Wrap,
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

        #[gpui_kit::test]
        async fn fill_box_siblings_split_evenly_like_production(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            // Fill comparison PRODUCTION vs PROTOTYPE: two Fill-width box
            // siblings in a 400px row with different min-content (a 300px
            // fixed child vs a 10px fixed child). Production boxes with
            // scroll:none emitted `overflow_hidden` (legacy Div emitter, removed),
            // so taffy's automatic minimum size is 0 and both siblings split
            // the free space evenly (flex_1 semantics, shrink disabled). The
            // prototype's logical box styles carry the same `overflow:
            // Hidden` (manual masks unchanged), so it must match production.
            // NOTE: text leaves keep `overflow: Visible` like production's text
            // arm did before the legacy Div emitter was removed, so their automatic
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
        async fn border_and_overflow_combine_clip_and_paint_order(
            cx: &mut gpui_kit::TestAppContext,
        ) {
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
                    widths: [4.0; 4],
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
                let expected_clip = inset_bounds(*root_rect, [4.0; 4]);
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

        #[gpui_kit::test]
        async fn transparent_border_does_not_inset_overflow_clip(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            // GPUI's overflow_mask ignores border widths when the border
            // color is transparent (style.rs:648-660). Layout still retains
            // the border inset, but paint and hit-testing use the full box.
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
                    color: gpui_kit::rgba(0x00000000),
                    widths: [4.0; 4],
                    style: BorderLineStyle::Solid,
                }),
                vec![child],
            ));
            let Some(tree) = plan_to_proto_in(&parent, &col_parent(), 1.0) else {
                panic!("expected supported root")
            };
            let ProtoNode::Box(root_box) = &tree else {
                panic!("expected box root")
            };
            assert!(
                root_box
                    .border
                    .as_ref()
                    .is_some_and(|border| border.color.is_transparent()),
                "fixture must preserve a transparent converted border"
            );
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let screen = probe.screen_rects.borrow().clone();
                let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
                let (_, child_rect) = screen
                    .iter()
                    .find(|(p, _)| p == "root/child")
                    .expect("child rect");
                let clips = probe.paint_clips.borrow().clone();
                let (_, child_clip) = clips
                    .iter()
                    .find(|(p, _)| p == "root/child")
                    .expect("child clip");
                assert_eq!(
                    *child_clip,
                    root_rect.intersect(child_rect),
                    "transparent border must not inset the ancestor paint mask"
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
                    "transparent border must not inset the hitbox mask"
                );
            })
            .unwrap();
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

        #[gpui_kit::test]
        async fn a11y_exposes_flat_labels_with_stable_ids_across_zoom(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            use std::collections::BTreeSet;
            let probe = Rc::new(Probe::default());
            let colors = ColorTokens::light();
            let rect = super::super::super::board_canvas::PlacementRect {
                id: "chip".into(),
                x: 20.0,
                y: 180.0,
                w: 120.0,
                h: 40.0,
                label: "Unresolved chip".into(),
                resolved: false,
            };
            let fill = super::super::super::board_canvas::SURFACE_FILL_FALLBACK;
            let tree = column_tree(
                400.0,
                300.0,
                vec![
                    metric_text("root/text", "Frame text", 16.0, None, 20.0, None),
                    placeholder_to_proto(
                        "root/placeholder",
                        "Placeholder",
                        1.0,
                        ConvertColors {
                            placeholder_text: colors.foreground,
                        },
                    ),
                    ProtoNode::Box(unresolved_placement_proto_box(
                        "chip:", &rect, fill, &colors,
                    )),
                ],
            );
            let (handle, view) = open_host_tree(cx, 1.0, probe, tree).await;
            let mut viz = gpui_kit::VisualTestContext::from_window(handle, cx);
            viz.simulate_accessibility_activation();
            viz.update(|window, cx| window.render_frame(cx));
            let tree1 = read_a11y_tree(&mut viz);
            let labels1 = synthetic_labels(&tree1);
            assert_eq!(labels1.len(), 3, "text, placeholder and chip labels");
            let mut values1 = labels1
                .iter()
                .map(|(_, node)| {
                    node["aria"]["value"]
                        .as_str()
                        .expect("label value")
                        .to_string()
                })
                .collect::<Vec<_>>();
            values1.sort();
            assert_eq!(
                values1,
                vec!["Frame text", "Placeholder", "Unresolved chip"]
            );
            let ids1 = labels1
                .iter()
                .map(|(_, node)| {
                    node["accesskit_id"]
                        .as_str()
                        .expect("stable accesskit id")
                        .to_string()
                })
                .collect::<BTreeSet<_>>();
            assert_eq!(ids1.len(), 3, "synthetic ids must be unique");
            for (_, node) in &labels1 {
                assert!(
                    node["element_id"]
                        .as_str()
                        .is_some_and(|id| id.contains("test-custom-canvas"))
                );
            }
            let container = tree1["nodes"]
                .as_object()
                .expect("a11y nodes")
                .values()
                .find(|node| {
                    node["aria"]["role"].as_str() == Some("GenericContainer")
                        && node["element_id"]
                            .as_str()
                            .is_some_and(|id| id.contains("test-custom-canvas"))
                })
                .expect("board-owned canvas container");
            let children = container["children"].as_array().expect("flat children");
            assert_eq!(children.len(), labels1.len());
            for (key, _) in &labels1 {
                assert!(
                    children
                        .iter()
                        .any(|child| child.as_str() == Some(key.as_str())),
                    "label {key} must be a direct canvas child"
                );
            }

            viz.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.canvas.set_scale(2.0);
                    cx.notify();
                });
                window.render_frame(cx);
            });
            let tree2 = read_a11y_tree(&mut viz);
            let labels2 = synthetic_labels(&tree2);
            let ids2 = labels2
                .iter()
                .map(|(_, node)| {
                    node["accesskit_id"]
                        .as_str()
                        .expect("stable accesskit id")
                        .to_string()
                })
                .collect::<BTreeSet<_>>();
            assert_eq!(ids1, ids2, "zoom must not change synthetic identities");
        }

        #[gpui_kit::test]
        async fn a11y_omits_empty_and_fully_clipped_text(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            let text = |path: &str, content: &str, left: f32, width: f32| {
                let mut style = base_style();
                style.position = Position::Absolute;
                style.inset = Edges {
                    left: Length::from(px(left)),
                    top: Length::from(px(0.0)),
                    ..Edges::auto()
                };
                style.size = size(Length::from(px(width)), Length::from(px(20.0)));
                ProtoNode::Text(ProtoText {
                    path: path.into(),
                    a11y_key: path.into(),
                    style,
                    content: SharedString::from(content),
                    font_size: px(16.0),
                    font_size_rem: None,
                    line_height: px(20.0),
                    line_height_rem: None,
                    color: Hsla::from(gpui_kit::rgb(0x111111)),
                    font: Font::default(),
                    wrap: TextWrap::Wrap,
                })
            };
            let mut root_style = base_style();
            root_style.display = Display::Flex;
            root_style.flex_direction = FlexDirection::Column;
            root_style.size = size(Length::from(px(100.0)), Length::from(px(60.0)));
            let tree = ProtoNode::Box(ProtoBox {
                path: "root".into(),
                style: root_style,
                background: None,
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![
                    text("root/outside", "outside", 150.0, 50.0),
                    text("root/partial", "partial", 50.0, 100.0),
                    text("root/empty", "", 0.0, 50.0),
                ],
            });
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            let mut viz = gpui_kit::VisualTestContext::from_window(handle, cx);
            assert!(
                viz.update(|window, _| window.debug_a11y_tree_json())
                    .is_none(),
                "no a11y tree exists before activation"
            );
            viz.simulate_accessibility_activation();
            viz.update(|window, cx| window.render_frame(cx));
            let tree = read_a11y_tree(&mut viz);
            let labels = synthetic_labels(&tree);
            let values = labels
                .iter()
                .map(|(_, node)| node["aria"]["value"].as_str().expect("label value"))
                .collect::<Vec<_>>();
            assert_eq!(values, vec!["partial"]);

            // The probe records the exact visible bounds handed to AccessKit:
            // only the partial label exists, clipped to half its width by the
            // root mask; the outside and empty labels are absent entirely.
            let recorded = probe.a11y_labels.borrow().clone();
            assert_eq!(recorded.len(), 1, "outside/empty labels must be omitted");
            assert_eq!(recorded[0].key, "root/partial");
            assert_eq!(recorded[0].value, SharedString::from("partial"));
            let screen = probe.screen_rects.borrow().clone();
            let rect = |path: &str| {
                screen
                    .iter()
                    .find(|(p, _)| p == path)
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("missing screen rect for {path}"))
            };
            let root = rect("root");
            let partial = rect("root/partial");
            let expected = Bounds::new(
                point(
                    px(partial.left().as_f32().max(root.left().as_f32())),
                    px(partial.top().as_f32().max(root.top().as_f32())),
                ),
                size(
                    px(partial.right().as_f32().min(root.right().as_f32())
                        - partial.left().as_f32().max(root.left().as_f32())),
                    px(partial.bottom().as_f32().min(root.bottom().as_f32())
                        - partial.top().as_f32().max(root.top().as_f32())),
                ),
            );
            assert_eq!(
                recorded[0].visible, expected,
                "visible bounds must equal partial_screen intersected with the root mask"
            );
            assert!(
                (recorded[0].visible.size.width.as_f32() - partial.size.width.as_f32() / 2.0).abs()
                    < 0.01,
                "the partial label keeps exactly half its width"
            );
        }

        fn read_a11y_tree(viz: &mut gpui_kit::VisualTestContext) -> serde_json::Value {
            let json = viz
                .update(|window, _| window.debug_a11y_tree_json())
                .expect("a11y tree after an active frame");
            serde_json::from_str(&json).expect("valid a11y JSON")
        }

        fn synthetic_labels(tree: &serde_json::Value) -> Vec<(&String, &serde_json::Value)> {
            tree["nodes"]
                .as_object()
                .expect("a11y nodes object")
                .iter()
                .filter(|(_, node)| {
                    node["synthetic"].as_bool() == Some(true)
                        && node["aria"]["role"].as_str() == Some("Label")
                })
                .collect()
        }

        // -- Window tests (need gpui-kit test-support, hence `driver`) --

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
        /// comparison, mirroring the legacy Div emitter's mappings (removed)
        /// for this structure: flex row parent with `overflow_hidden` for
        /// scroll:none; Fill children get flex_1 +
        /// flex_shrink(0), with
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
                    logical_widths: [2.0; 4],
                    style: gpui_kit::BorderStyle::Solid,
                    space: BorderSpace::Logical,
                }),
                radius: 6.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![ProtoNode::Text(ProtoText {
                    path: "root/box/text".into(),
                    a11y_key: "root/box/text".into(),
                    style: text_style,
                    content: SharedString::from("Hello"),
                    font_size: px(16.0),
                    font_size_rem: None,
                    line_height: px(24.0),
                    line_height_rem: None,
                    color: Hsla::from(gpui_kit::rgb(0x111111)),
                    font: Font::default(),
                    wrap: TextWrap::Wrap,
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

        /// Host view placing the canvas inside production-like app
        /// chrome (issue #45): a non-zero window origin (top bar and
        /// left panel, like the tab bar and panels above/left of the
        /// production board) plus a native scroll area with a tracked
        /// scroll handle (the board viewport). Every older window test
        /// hosts the canvas at the window origin, where `root_origin`
        /// == (0,0) and the chrome root-origin double-subtraction is
        /// invisible; this host makes `root_origin` non-zero and
        /// variable with the board scroll offset.
        struct OffsetScrollHostView {
            canvas: CustomCanvas,
            scroll_handle: ScrollHandle,
        }

        impl gpui_kit::Render for OffsetScrollHostView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                use gpui_kit::{
                    InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
                    Styled as _,
                };
                gpui_kit::div()
                    .flex()
                    .flex_col()
                    .size_full()
                    // Top app chrome bar: the scroll viewport starts at
                    // y = 140, like the production tab bar + toolbar.
                    .child(gpui_kit::div().h(px(140.0)))
                    .child(
                        gpui_kit::div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            // Left app chrome panel: the scroll viewport
                            // starts at x = 24.
                            .child(gpui_kit::div().w(px(24.0)))
                            .child(
                                gpui_kit::div()
                                    .id("board-scroll")
                                    .flex_1()
                                    .overflow_scroll()
                                    .track_scroll(&self.scroll_handle)
                                    .child(self.canvas.clone()),
                            ),
                    )
            }
        }

        /// Open a test window hosting the canvas inside
        /// [`OffsetScrollHostView`]; returns the window, the view and
        /// the board scroll handle.
        async fn open_offset_scroll_host(
            cx: &mut gpui_kit::TestAppContext,
            canvas: CustomCanvas,
        ) -> (
            gpui_kit::AnyWindowHandle,
            gpui_kit::Entity<OffsetScrollHostView>,
            ScrollHandle,
        ) {
            cx.update(gpui_kit::init);
            let scroll_handle = ScrollHandle::new();
            let host_handle = scroll_handle.clone();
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
                            cx.new(|_cx| OffsetScrollHostView {
                                canvas: canvas.clone(),
                                scroll_handle: host_handle.clone(),
                            })
                        },
                    )
                })
                .await
                .expect("open test window");
            (handle.into(), view, scroll_handle)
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
                super::super::super::OwnerHitbox::new(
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
        /// not re-run. Does NOT claim zero relayout — `compute_layout` still
        /// runs per frame/prepaint and glyphs are re-rasterized per zoom (at
        /// the device-pixel-snapped painted size, issue #62); shaping itself
        /// is cached since issue #61 (zoom-only frames are all cache hits,
        /// pinned by `shaping_cache_zoom_and_pan_sweeps_eliminate_repeat_shaping`).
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
                // layout work: `compute_layout` still runs every frame and
                // glyphs are re-rasterized at the scaled font size at each
                // zoom (snapped to whole device pixels, issue #62). Shaping
                // is separately cached since issue #61 — this test pins the
                // measurement reuse, the sweep test pins the shaping hits.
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
                    a11y_key: path.into(),
                    style: base_style(),
                    content: SharedString::from(content),
                    font_size: px(font_size),
                    font_size_rem: None,
                    line_height: px(line_height),
                    line_height_rem: None,
                    color: Hsla::from(gpui_kit::rgb(0x111111)),
                    font,
                    wrap: TextWrap::Wrap,
                })],
            })
        }

        fn metric_text(
            path: &str,
            content: &str,
            font_size: f32,
            font_size_rem: Option<f32>,
            line_height: f32,
            line_height_rem: Option<f32>,
        ) -> ProtoNode {
            ProtoNode::Text(ProtoText {
                path: path.into(),
                a11y_key: path.into(),
                style: base_style(),
                content: SharedString::from(content),
                font_size: px(font_size),
                font_size_rem,
                line_height: px(line_height),
                line_height_rem,
                color: Hsla::from(gpui_kit::rgb(0x111111)),
                font: Font::default(),
                wrap: TextWrap::Wrap,
            })
        }

        fn column_tree(width: f32, height: f32, children: Vec<ProtoNode>) -> ProtoNode {
            let mut style = base_style();
            style.display = Display::Flex;
            style.flex_direction = FlexDirection::Column;
            style.size = size(Length::from(px(width)), Length::from(px(height)));
            ProtoNode::Box(ProtoBox {
                path: "root".into(),
                style,
                background: None,
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children,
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
        async fn emoji_uses_the_emoji_paint_path_without_losing_text_glyphs(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(
                cx,
                1.0,
                probe.clone(),
                text_tree("root/text", "A🙂", 16.0, 24.0, Font::default()),
            )
            .await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                assert_eq!(probe.glyph_count.get(), 1, "A uses paint_glyph");
                assert_eq!(probe.emoji_count.get(), 1, "🙂 uses paint_emoji");
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn label_default_metrics_follow_rem_and_invalidate_measurement(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let probe = Rc::new(Probe::default());
            let tree = column_tree(
                400.0,
                300.0,
                vec![
                    metric_text("root/default", "X", 0.0, Some(1.0), 0.0, Some(1.25)),
                    metric_text("root/explicit-font", "X", 16.0, None, 0.0, Some(1.25)),
                    metric_text("root/explicit-line", "X", 0.0, Some(1.0), 18.0, None),
                ],
            );
            let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                // The kit root prepares each frame from the active theme,
                // so change the theme font size rather than setting a rem
                // value the root immediately overwrites.
                gpui_kit::component::Theme::update(cx, |theme| {
                    theme.font_size = px(20.0);
                });
                view.update(cx, |_view, cx| cx.notify());
                window.render_frame(cx);
                let metrics = probe.text_metrics.borrow().clone();
                let metric = |path: &str| {
                    metrics
                        .iter()
                        .find(|(candidate, ..)| candidate == path)
                        .unwrap_or_else(|| panic!("missing metrics for {path}"))
                        .clone()
                };
                assert_eq!(metric("root/default").1, 20.0);
                assert_eq!(metric("root/default").2, 25.0);
                assert_eq!(metric("root/explicit-font").1, 16.0);
                assert_eq!(metric("root/explicit-font").2, 25.0);
                assert_eq!(metric("root/explicit-line").1, 20.0);
                assert_eq!(metric("root/explicit-line").2, 18.0);
                assert!(metrics.iter().all(|(_, _, _, lines)| *lines == 1));
                let measures_at_20 = probe.measure_count.get();

                gpui_kit::component::Theme::update(cx, |theme| {
                    theme.font_size = px(16.0);
                });
                view.update(cx, |_view, cx| cx.notify());
                window.render_frame(cx);
                let metrics = probe.text_metrics.borrow().clone();
                let metric = |path: &str| {
                    metrics
                        .iter()
                        .find(|(candidate, ..)| candidate == path)
                        .unwrap_or_else(|| panic!("missing metrics for {path}"))
                        .clone()
                };
                assert_eq!(metric("root/default").1, 16.0);
                assert_eq!(metric("root/default").2, 20.0);
                assert_eq!(metric("root/explicit-font").1, 16.0);
                assert_eq!(metric("root/explicit-font").2, 20.0);
                assert_eq!(metric("root/explicit-line").1, 16.0);
                assert_eq!(metric("root/explicit-line").2, 18.0);
                assert!(
                    probe.measure_count.get() > measures_at_20,
                    "a rem change must invalidate keyed text measurement"
                );
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn nowrap_text_lays_out_at_full_width_and_paints_one_line(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            // text.wrap through the whole plan→proto→layout path: in a
            // 120px column the nowrap leaf keeps its FULL unwrapped width
            // as its laid-out width (the conversion opts it out of the
            // cross-axis stretch) and paints a single visual line, where
            // the same content with the default `wrap` stretches to the
            // container and soft-wraps. This is the mechanism the
            // codeblock horizontal scroll relies on.
            const CONTENT: &str = "wrap wrap wrap wrap wrap wrap";
            let nowrap = {
                let mut render = text_plan(
                    "root/nowrap",
                    CONTENT,
                    Some(16.0),
                    None,
                    None,
                    SizeSpec::Hug,
                );
                render.text.as_mut().unwrap().wrap = TextWrap::Nowrap;
                NodePlan::Node(render)
            };
            let wrap = NodePlan::Node(text_plan(
                "root/wrap",
                CONTENT,
                Some(16.0),
                None,
                None,
                SizeSpec::Hug,
            ));
            let root = NodePlan::Node(box_plan(
                "root",
                120.0,
                300.0,
                Layout::Column,
                None,
                vec![nowrap, wrap],
            ));
            let Some(tree) = plan_to_proto_in(&root, &col_parent(), 1.0) else {
                panic!("expected supported root")
            };
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);

                // Independent production-mechanism expectation: shaping
                // without a wrap width yields one line at the full
                // content width.
                let run = TextRun {
                    len: CONTENT.len(),
                    font: Font::default(),
                    ..Default::default()
                };
                let unwrapped = window
                    .text_system()
                    .shape_text(SharedString::from(CONTENT), px(16.0), &[run], None, None)
                    .unwrap_or_default();
                let full_width = unwrapped
                    .iter()
                    .map(|line| line.size(px(20.0)).width.as_f32())
                    .fold(0.0f32, f32::max);
                assert!(
                    full_width > 120.0,
                    "fixture must exceed the container width"
                );

                let logical = probe.logical_rects.borrow().clone();
                let (_, nowrap_rect) = logical
                    .iter()
                    .find(|(p, _)| p == "root/nowrap")
                    .expect("nowrap rect");
                let (_, wrap_rect) = logical
                    .iter()
                    .find(|(p, _)| p == "root/wrap")
                    .expect("wrap rect");
                assert!(
                    nowrap_rect.size.width.as_f32() > 120.0,
                    "nowrap lays out at its full unwrapped width, overflowing the \
                     120px container: {}",
                    nowrap_rect.size.width.as_f32()
                );
                assert!(
                    (nowrap_rect.size.width.as_f32() - full_width.ceil()).abs() < 1.0,
                    "nowrap width matches the unwrapped shape width {full_width}: {}",
                    nowrap_rect.size.width.as_f32()
                );
                assert!(
                    wrap_rect.size.width.as_f32() <= 120.01,
                    "wrap stays at the container width: {}",
                    wrap_rect.size.width.as_f32()
                );

                let metrics = probe.text_metrics.borrow().clone();
                let (_, _, _, nowrap_lines) = metrics
                    .iter()
                    .find(|(p, ..)| p == "root/nowrap")
                    .expect("nowrap metrics")
                    .clone();
                let (_, _, _, wrap_lines) = metrics
                    .iter()
                    .find(|(p, ..)| p == "root/wrap")
                    .expect("wrap metrics")
                    .clone();
                assert_eq!(nowrap_lines, 1, "nowrap paints a single visual line");
                assert!(wrap_lines > 1, "wrap soft-wraps at the container width");
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn text_wraps_at_available_width_and_preserves_zoom_invariants(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            const CONTENT: &str = "wrap wrap wrap wrap wrap wrap";
            let probe = Rc::new(Probe::default());
            let mut sibling_style = base_style();
            sibling_style.size = size(Length::from(px(10.0)), Length::from(px(10.0)));
            let sibling = ProtoNode::Box(ProtoBox {
                path: "root/sibling".into(),
                style: sibling_style,
                background: None,
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: false,
                scroll: None,
                children: Vec::new(),
            });
            let tree = column_tree(
                120.0,
                300.0,
                vec![
                    metric_text("root/text", CONTENT, 16.0, None, 20.0, None),
                    sibling,
                ],
            );
            let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);

                // Independent production-mechanism expectation: GPUI shapes
                // this content at the same font size and definite width.
                let run = TextRun {
                    len: CONTENT.len(),
                    font: Font::default(),
                    ..Default::default()
                };
                let expected = window
                    .text_system()
                    .shape_text(
                        SharedString::from(CONTENT),
                        px(16.0),
                        &[run],
                        Some(px(120.0)),
                        None,
                    )
                    .unwrap_or_default();
                // `shape_text` returns physical lines (explicit newlines);
                // soft wraps are boundaries inside each physical line.
                let expected_line_count = expected
                    .iter()
                    .map(|line| line.wrap_boundaries.len() + 1)
                    .sum::<usize>();
                assert!(expected_line_count > 1, "fixture must exercise wrapping");
                let expected_height = expected
                    .iter()
                    .map(|line| line.size(px(20.0)).height.as_f32())
                    .sum::<f32>();

                let metrics = probe.text_metrics.borrow().clone();
                let (_, font_size, line_height, line_count) = metrics
                    .iter()
                    .find(|(path, ..)| path == "root/text")
                    .expect("wrapped text metrics")
                    .clone();
                assert_eq!(font_size, 16.0);
                assert_eq!(line_height, 20.0);
                assert_eq!(line_count, expected_line_count);
                let logical = probe.logical_rects.borrow().clone();
                let (_, text_rect) = logical
                    .iter()
                    .find(|(path, _)| path == "root/text")
                    .expect("wrapped text rect");
                let (_, sibling_rect) = logical
                    .iter()
                    .find(|(path, _)| path == "root/sibling")
                    .expect("sibling rect");
                assert!((text_rect.size.height.as_f32() - expected_height).abs() < 0.01);
                assert!((sibling_rect.origin.y.as_f32() - expected_height).abs() < 0.01);

                let logical_height = text_rect.size.height;
                let screen_height = probe
                    .screen_rects
                    .borrow()
                    .iter()
                    .find(|(path, _)| path == "root/text")
                    .expect("screen text rect")
                    .1
                    .size
                    .height;
                let measures_at_1 = probe.measure_count.get();
                view.update(cx, |view, cx| {
                    view.canvas.set_scale(2.0);
                    cx.notify();
                });
                window.render_frame(cx);

                let logical2 = probe.logical_rects.borrow().clone();
                let (_, text_rect2) = logical2
                    .iter()
                    .find(|(path, _)| path == "root/text")
                    .expect("zoomed text rect");
                assert_eq!(text_rect2.size.height, logical_height);
                let metrics2 = probe.text_metrics.borrow().clone();
                let (_, _, _, line_count2) = metrics2
                    .iter()
                    .find(|(path, ..)| path == "root/text")
                    .expect("zoomed text metrics")
                    .clone();
                assert_eq!(line_count2, expected_line_count);
                assert_eq!(probe.measure_count.get(), measures_at_1);
                let screen_height2 = probe
                    .screen_rects
                    .borrow()
                    .iter()
                    .find(|(path, _)| path == "root/text")
                    .expect("zoomed screen text rect")
                    .1
                    .size
                    .height;
                assert!((screen_height2.as_f32() - 2.0 * screen_height.as_f32()).abs() < 0.01);
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn explicit_newlines_and_soft_wraps_share_visual_line_accounting(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            const CONTENT: &str = "wrap wrap wrap\nwrap wrap wrap";
            let probe = Rc::new(Probe::default());
            let tree = column_tree(
                64.0,
                300.0,
                vec![metric_text("root/text", CONTENT, 16.0, None, 20.0, None)],
            );
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let run = TextRun {
                    len: CONTENT.len(),
                    font: Font::default(),
                    ..Default::default()
                };
                let lines = window
                    .text_system()
                    .shape_text(
                        SharedString::from(CONTENT),
                        px(16.0),
                        &[run],
                        Some(px(64.0)),
                        None,
                    )
                    .unwrap_or_default();
                assert_eq!(lines.len(), 2, "fixture has two explicit lines");
                assert!(
                    lines.iter().any(|line| !line.wrap_boundaries.is_empty()),
                    "fixture must combine explicit newlines with soft wraps"
                );
                let expected_count = lines
                    .iter()
                    .map(|line| line.wrap_boundaries.len() + 1)
                    .sum::<usize>();
                let expected_height = lines
                    .iter()
                    .map(|line| line.size(px(20.0)).height.as_f32())
                    .sum::<f32>();
                let metrics = probe.text_metrics.borrow().clone();
                let (_, font_size, line_height, line_count) = metrics
                    .iter()
                    .find(|(path, ..)| path == "root/text")
                    .expect("mixed text metrics")
                    .clone();
                assert_eq!(font_size, 16.0);
                assert_eq!(line_height, 20.0);
                assert_eq!(line_count, expected_count);
                let logical = probe.logical_rects.borrow().clone();
                let (_, rect) = logical
                    .iter()
                    .find(|(path, _)| path == "root/text")
                    .expect("mixed text rect");
                assert!((rect.size.height.as_f32() - expected_height).abs() < 0.01);
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn multiline_text_logical_layout_is_zoom_independent(
            cx: &mut gpui_kit::TestAppContext,
        ) {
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
                for ((p1, r1), (p2, r2)) in
                    screen_at_1.iter().zip(probe.screen_rects.borrow().iter())
                {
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

        /// Issue #61 end-to-end invalidation through the real prepaint
        /// path: a content change must MISS the shaping cache (the frame
        /// re-shapes), and the following unchanged frame must be all hits
        /// — no stale shaping is ever served, and the cache still
        /// eliminates the repeat work.
        #[gpui_kit::test]
        async fn shaping_cache_content_change_misses_then_steady_frames_hit(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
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
                window.render_frame(cx);
                // Steady frame: every shaping site is a cache hit.
                let before = probe.shape_count.get();
                window.render_frame(cx);
                assert_eq!(
                    probe.shape_count.get() - before,
                    0,
                    "a steady frame must not re-shape"
                );
                assert!(
                    probe.shape_cache_hits.get() > 0,
                    "the steady frame must be served by the cache"
                );

                // Content change: the new string is a different key, so
                // this frame re-shapes (measure closure + prepaint miss).
                view.update(cx, |v, cx| {
                    v.canvas
                        .set_root(text_tree("root/text", "World", 16.0, 24.0, Font::default()));
                    cx.notify();
                });
                let before = probe.shape_count.get();
                window.render_frame(cx);
                assert!(
                    probe.shape_count.get() - before > 0,
                    "changed content must re-shape, never serve the old entry"
                );

                // The next unchanged frame is all hits again.
                let before = probe.shape_count.get();
                window.render_frame(cx);
                assert_eq!(
                    probe.shape_count.get() - before,
                    0,
                    "the post-change steady frame must not re-shape"
                );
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

        /// Count the rendered columns of a grid by grouping its cell wrapper
        /// rects (paths containing `/cell:` under `prefix`) by x-origin:
        /// cells in the same column share an x-origin across rows, so the
        /// number of distinct x-origins is the resolved column count.
        fn count_grid_columns(logical: &[(String, Bounds<Pixels>)], prefix: &str) -> usize {
            let mut xs: Vec<f32> = Vec::new();
            for (path, rect) in logical {
                if path.starts_with(prefix) && path.contains("/cell:") {
                    let x = (rect.origin.x.as_f32() * 10.0).round() / 10.0;
                    if !xs.iter().any(|other| (other - x).abs() < 0.05) {
                        xs.push(x);
                    }
                }
            }
            xs.len()
        }

        /// Build a fill-width root grid declaring a SINGLE adaptive track
        /// (the auto-fit case) with `child_count` box children, converted
        /// through the production conversion path (`plan_to_proto_in`).
        fn adaptive_grid_tree(
            min: f32,
            col_gap: f32,
            row_gap: f32,
            child_count: usize,
        ) -> ProtoNode {
            let children = (0..child_count)
                .map(|i| {
                    NodePlan::Node(box_plan(
                        &format!("root/grid/b{i}"),
                        10.0,
                        10.0,
                        Layout::Column,
                        None,
                        vec![],
                    ))
                })
                .collect();
            let mut grid = box_plan("root/grid", 400.0, 300.0, Layout::Grid, None, children);
            grid.width = SizeSpec::Fill;
            grid.height = SizeSpec::Fill;
            {
                let l = grid.layout.as_mut().unwrap();
                l.columns = vec![TrackSpec::AdaptiveMin(min)];
                l.col_gap = Some(col_gap);
                l.row_gap = Some(row_gap);
            }
            match plan_to_proto_in(&NodePlan::Node(grid), &ParentCtx::Viewport, 1.0) {
                Some(tree) => tree,
                None => panic!("grid must convert"),
            }
        }

        #[gpui_kit::test]
        async fn adaptive_grid_auto_fit_resolves_columns_from_width(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use crate::canvas::frame_plan::adaptive_fit_count;
            use gpui_kit::test::TestWindowExt as _;
            // The catalog wrap demo (d-wrap-lay): 6 boxes over ONE adaptive
            // track min 120 with 10px gaps (CSS .lay.wrap flex-wrap +
            // .box flex 1 1 120px). A single adaptive track resolves its
            // column count from the available width (auto-fit), so a wide
            // viewport renders multiple columns and a narrow one fewer.
            let tree = adaptive_grid_tree(120.0, 10.0, 10.0, 6);
            let probe = Rc::new(Probe::default());
            let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                // Wide viewport -> multiple columns.
                view.update(cx, |v, cx| {
                    v.canvas.set_logical_size(size(px(640.0), px(300.0)));
                    cx.notify();
                });
                window.render_frame(cx);
                let logical = probe.logical_rects.borrow().clone();
                let wide = count_grid_columns(&logical, "root/grid");
                assert_eq!(
                    wide,
                    adaptive_fit_count(640.0, 120.0, 10.0, 6),
                    "wide viewport must match the auto-fit count"
                );
                assert!(
                    wide > 2,
                    "wide viewport renders multiple columns, got {wide}"
                );

                // Resize narrow -> fewer columns (re-resolved in one frame).
                view.update(cx, |v, cx| {
                    v.canvas.set_logical_size(size(px(250.0), px(300.0)));
                    cx.notify();
                });
                window.render_frame(cx);
                let logical = probe.logical_rects.borrow().clone();
                let narrow = count_grid_columns(&logical, "root/grid");
                assert_eq!(
                    narrow,
                    adaptive_fit_count(250.0, 120.0, 10.0, 6),
                    "narrow viewport must match the auto-fit count"
                );
                assert!(
                    narrow < wide,
                    "narrow viewport renders fewer columns: {narrow} vs {wide}"
                );

                // Resize back wide -> re-resolves again.
                view.update(cx, |v, cx| {
                    v.canvas.set_logical_size(size(px(640.0), px(300.0)));
                    cx.notify();
                });
                window.render_frame(cx);
                let logical = probe.logical_rects.borrow().clone();
                let back = count_grid_columns(&logical, "root/grid");
                assert_eq!(back, wide, "resizing back re-resolves the same count");
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn adaptive_grid_card_grid_catalog_derived(cx: &mut gpui_kit::TestAppContext) {
            use crate::canvas::frame_plan::adaptive_fit_count;
            use gpui_kit::test::TestWindowExt as _;
            // The catalog card grid (d-cards-body): ONE adaptive track min
            // 240 with 16px gaps (CSS .card-grid repeat(auto-fill,
            // minmax(240px, 1fr)), styles.css). The count tracks the width.
            let tree = adaptive_grid_tree(240.0, 16.0, 16.0, 4);
            let probe = Rc::new(Probe::default());
            let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                for width in [520.0, 760.0, 1000.0] {
                    view.update(cx, |v, cx| {
                        v.canvas.set_logical_size(size(px(width), px(300.0)));
                        cx.notify();
                    });
                    window.render_frame(cx);
                    let logical = probe.logical_rects.borrow().clone();
                    let cols = count_grid_columns(&logical, "root/grid");
                    assert_eq!(
                        cols,
                        adaptive_fit_count(width, 240.0, 16.0, 4),
                        "card grid column count at width {width}"
                    );
                }
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn adaptive_grid_cells_grow_on_the_main_axis_and_children_fill(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            // Grow mapping (docs/ir-primitives.md grid section): the auto-fit
            // CELL carries `flex_grow: 1` — the `1fr` half of
            // `minmax(min, 1fr)` — so cells grow on the main axis beyond
            // their min when a line has free space, and a child whose HTML
            // `flex: 1` grow maps to IR width `fill` fills its cell through
            // the cell's cross-axis stretch. This matches the fixed
            // (chunked) grid's grow mapping; the residual deviation is that
            // the grow lives on the cell/track, not the child itself.
            let children = (0..3)
                .map(|i| {
                    let mut child = box_plan(
                        &format!("root/grid/b{i}"),
                        10.0,
                        10.0,
                        Layout::Column,
                        None,
                        vec![],
                    );
                    child.width = SizeSpec::Fill; // HTML .box grow (flex:1) -> width fill
                    NodePlan::Node(child)
                })
                .collect();
            let mut grid = box_plan("root/grid", 400.0, 300.0, Layout::Grid, None, children);
            grid.width = SizeSpec::Fill;
            grid.height = SizeSpec::Fill;
            {
                let l = grid.layout.as_mut().unwrap();
                l.columns = vec![TrackSpec::AdaptiveMin(120.0)];
                l.col_gap = Some(10.0);
                l.row_gap = Some(10.0);
            }
            let Some(tree) = plan_to_proto_in(&NodePlan::Node(grid), &ParentCtx::Viewport, 1.0)
            else {
                panic!("grid must convert")
            };
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                // Default logical width 400, min 120, gap 10 -> 3 columns.
                window.render_frame(cx);
                let logical = probe.logical_rects.borrow().clone();
                let rect = |p: &str| {
                    logical
                        .iter()
                        .find(|(path, _)| path == p)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing rect for {p}"))
                };
                let cell0 = rect("root/grid/cell:0");
                let cell1 = rect("root/grid/cell:1");
                let cell2 = rect("root/grid/cell:2");
                // Main-axis grow: each cell exceeds its 120 min — the line's
                // free space is distributed by flex_grow (the 1fr track).
                assert!(
                    cell0.size.width.as_f32() > 120.0,
                    "cell grows beyond its min on the main axis: {:?}",
                    cell0.size
                );
                // The three cells plus two gaps fill the 400px line exactly.
                let total = cell0.size.width.as_f32()
                    + cell1.size.width.as_f32()
                    + cell2.size.width.as_f32()
                    + 2.0 * 10.0;
                assert!(
                    (total - 400.0).abs() < 0.5,
                    "grown cells fill the line: total {total}"
                );
                // A width-fill child fills its cell (grow -> fill -> stretch).
                let child0 = rect("root/grid/b0");
                assert!(
                    (child0.size.width.as_f32() - cell0.size.width.as_f32()).abs() < 0.5,
                    "fill child fills its cell: child {:?} vs cell {:?}",
                    child0.size,
                    cell0.size
                );
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn adaptive_grid_nested_in_a_fill_container_resolves_from_its_own_width(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use crate::canvas::frame_plan::adaptive_fit_count;
            use gpui_kit::test::TestWindowExt as _;
            // Correctness for NESTED fill containers: an inner single-adaptive
            // grid that fills a fixed-width outer column resolves its column
            // count from the width it actually receives (the outer width), not
            // from the canvas width or the declared track count. Because the
            // count is resolved by taffy from the laid-out width, nesting needs
            // no special-casing.
            let inner_children = (0..6)
                .map(|i| {
                    NodePlan::Node(box_plan(
                        &format!("root/outer/inner/b{i}"),
                        10.0,
                        10.0,
                        Layout::Column,
                        None,
                        vec![],
                    ))
                })
                .collect();
            let mut inner = box_plan(
                "root/outer/inner",
                100.0,
                100.0,
                Layout::Grid,
                None,
                inner_children,
            );
            inner.width = SizeSpec::Fill;
            {
                let l = inner.layout.as_mut().unwrap();
                l.columns = vec![TrackSpec::AdaptiveMin(120.0)];
                l.col_gap = Some(10.0);
                l.row_gap = Some(10.0);
            }
            // Outer column box, fixed 300px wide; the inner grid fills it.
            let outer = box_plan(
                "root/outer",
                300.0,
                300.0,
                Layout::Column,
                None,
                vec![NodePlan::Node(inner)],
            );
            let Some(tree) = plan_to_proto_in(&NodePlan::Node(outer), &ParentCtx::Viewport, 1.0)
            else {
                panic!("outer must convert")
            };
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let logical = probe.logical_rects.borrow().clone();
                // The inner grid receives the outer's 300px (not the 400px
                // canvas width): floor((300 + 10) / (120 + 10)) = 2 columns.
                let inner_cols = count_grid_columns(&logical, "root/outer/inner");
                assert_eq!(
                    inner_cols,
                    adaptive_fit_count(300.0, 120.0, 10.0, 6),
                    "nested grid resolves from its own laid-out width"
                );
                assert_eq!(inner_cols, 2, "300px fits two 120px columns");
                // Sanity: the inner grid really is 300px wide (filled the outer).
                let inner_rect = logical
                    .iter()
                    .find(|(p, _)| p == "root/outer/inner")
                    .map(|(_, r)| *r)
                    .expect("inner grid rect");
                assert!(
                    (inner_rect.size.width.as_f32() - 300.0).abs() < 0.5,
                    "inner grid fills the 300px outer: {:?}",
                    inner_rect.size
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
            // `overflow_hidden`, legacy Div emitter, removed).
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
                for ((p1, r1), (p2, r2)) in
                    screen_at_1.iter().zip(probe.screen_rects.borrow().iter())
                {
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
        async fn chip_stretches_wraps_and_stays_unclipped_across_zoom(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            // Production's rect-only chip is a block child: it stretches to
            // the placement content width and wraps its Label at the inner
            // width. The paint-only chrome reproduces that geometry from the
            // parent SCREEN rect while its logical placeholder stays zoom
            // invariant. It is NOT clipped by the placement rect.
            let probe = Rc::new(Probe::default());
            let colors = gpui_kit::component::ColorTokens::light();
            let rect = super::super::super::board_canvas::PlacementRect {
                id: "p".into(),
                x: 20.0,
                y: 20.0,
                w: 60.0,
                h: 30.0,
                label: "unresolved frame: missing.frame.json".into(),
                resolved: false,
            };
            let short_rect = super::super::super::board_canvas::PlacementRect {
                id: "short".into(),
                x: 100.0,
                y: 20.0,
                w: 60.0,
                h: 30.0,
                label: "OK".into(),
                resolved: false,
            };
            let fill = super::super::super::board_canvas::SURFACE_FILL_FALLBACK;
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
                    ProtoNode::Box(unresolved_placement_proto_box("pre:", &rect, fill, &colors)),
                    ProtoNode::Box(unresolved_placement_proto_box(
                        "short:",
                        &short_rect,
                        fill,
                        &colors,
                    )),
                ],
            });
            let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            let placement_path = "pre:/placement".to_string();
            let chip_path = namespaced_element_id("pre:", "placement-label");
            let short_chip_path = namespaced_element_id("short:", "placement-label");
            let label = rect.label.clone();
            let expected = |window: &Window, wrap_width: f32| {
                let run = TextRun {
                    len: label.len(),
                    font: Font::default(),
                    ..Default::default()
                };
                let lines = window
                    .text_system()
                    .shape_text(
                        SharedString::from(label.clone()),
                        px(16.0),
                        &[run],
                        Some(px(wrap_width)),
                        None,
                    )
                    .unwrap_or_default();
                let visual_lines = lines
                    .iter()
                    .map(|line| line.wrap_boundaries.len() + 1)
                    .sum::<usize>();
                let height = lines
                    .iter()
                    .map(|line| line.size(px(20.0)).height.as_f32())
                    .sum::<f32>()
                    + 8.0;
                (visual_lines, height)
            };

            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let logical_at_1 = probe.logical_rects.borrow().clone();
                let screen_at_1 = probe.screen_rects.borrow().clone();
                let chip_at_1 = screen_at_1
                    .iter()
                    .find(|(p, _)| p == &chip_path)
                    .map(|(_, r)| *r)
                    .expect("chip screen rect at scale 1");
                let short_chip_at_1 = screen_at_1
                    .iter()
                    .find(|(p, _)| p == &short_chip_path)
                    .map(|(_, r)| *r)
                    .expect("short chip screen rect at scale 1");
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

                // Scale-1 production geometry: 60 - 2*1 = 58 chip width;
                // 58 - 2*4 = 50 wrap width; height is 8 + wrapped lines*20.
                let (visual_lines_1, expected_height_1) = expected(window, 50.0);
                assert!(visual_lines_1 > 1, "fixture must exercise chip wrapping");
                assert_eq!(chip_at_1.size.width, px(58.0));
                assert_eq!(
                    short_chip_at_1.size,
                    size(px(58.0), px(28.0)),
                    "a short label still stretches to the full chip width"
                );
                assert!(
                    (chip_at_1.size.height.as_f32() - expected_height_1).abs() < 0.01,
                    "chip height must include soft wraps: {:?}",
                    chip_at_1.size
                );
                assert_eq!(
                    chip_at_1.origin,
                    point(
                        px(placement_at_1.origin.x.as_f32() + 1.0),
                        px(placement_at_1.origin.y.as_f32() + 1.0),
                    )
                );
                assert!(
                    chip_at_1.size.height.as_f32() > rect.h,
                    "the wrapped chip overflows vertically without clipping"
                );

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
                let short_chip_at_2 = screen_at_2
                    .iter()
                    .find(|(p, _)| p == &short_chip_path)
                    .map(|(_, r)| *r)
                    .expect("short chip screen rect at scale 2");
                let placement_at_2 = screen_at_2
                    .iter()
                    .find(|(p, _)| p == &placement_path)
                    .map(|(_, r)| *r)
                    .expect("placement screen rect at scale 2");

                // At scale 2 production scales the placement rect but keeps
                // font/padding constant: chip width 120-2 = 118 and wrap
                // width 118-8 = 110, so the label rewraps just like production.
                let (visual_lines_2, expected_height_2) = expected(window, 110.0);
                assert!(visual_lines_2 > 0);
                assert_eq!(chip_at_2.size.width, px(118.0));
                assert_eq!(
                    short_chip_at_2.size,
                    size(px(118.0), px(28.0)),
                    "short-label stretch also follows the scaled placement width"
                );
                assert!(
                    (chip_at_2.size.height.as_f32() - expected_height_2).abs() < 0.01,
                    "zoomed chip height must use its own wrap width: {:?}",
                    chip_at_2.size
                );
                assert_eq!(
                    probe.logical_rects.borrow().clone(),
                    logical_at_1,
                    "chrome geometry changes must not alter logical layout"
                );
                // The ANCHOR scales exactly like the placement's own screen
                // origin (chip = placement origin + constant inset).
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
            let fill = super::super::super::board_canvas::SURFACE_FILL_FALLBACK;
            let rect_a = super::super::super::board_canvas::PlacementRect {
                id: "a".into(),
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
                label: "a".into(),
                resolved: true,
            };
            let rect_b = super::super::super::board_canvas::PlacementRect {
                id: "b".into(),
                x: 50.0,
                y: 50.0,
                w: 100.0,
                h: 100.0,
                label: "b".into(),
                resolved: true,
            };
            let rect_c = super::super::super::board_canvas::PlacementRect {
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
                    ProtoNode::Box(placement_proto_box(
                        "pa:",
                        &rect_a,
                        fill,
                        &colors,
                        vec![leaf()],
                    )),
                    ProtoNode::Box(placement_proto_box(
                        "pb:",
                        &rect_b,
                        fill,
                        &colors,
                        vec![leaf()],
                    )),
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
                let screen_paths: Vec<&str> =
                    screen_rects.iter().map(|(p, _)| p.as_str()).collect();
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

        /// Write a minimal temp project whose board places the SAME frame
        /// twice, covering a11y identity for duplicate text values.
        fn write_duplicate_placement_project(dir: &std::path::Path) {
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
      "id": "cc-dup",
      "name": "CC Duplicate",
      "author": "test",
      "created": "2026-01-01",
      "updated": "2026-01-01"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["board.json"],
    "frames": ["dup.frame.json"],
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
    "meta": { "id": "cc", "title": "CC Duplicate" },
    "parent": { "project": "cc-dup" },
    "layout": "absolute",
    "frames": [
      {
        "id": "p-a",
        "frame": "dup.frame.json",
        "position": { "x": 0, "y": 0 }
      },
      {
        "id": "p-b",
        "frame": "dup.frame.json",
        "position": { "x": 400, "y": 0 }
      }
    ]
  }
}"##,
            );
            write(
                dir,
                "dup.frame.json",
                r##"{
  "Frame": {
    "id": "dup",
    "title": "Dup",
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
            "text": { "content": "same text", "size": "$text.md" }
          },
          "style": { "color": "$color.on-surface" }
        }
      ]
    }
  }
}"##,
            );
        }

        #[gpui_kit::test]
        async fn prototype_content_duplicate_placements_have_distinct_a11y_ids(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let tmp = std::env::temp_dir().join(format!("proto-cc-dup-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            write_duplicate_placement_project(&tmp);
            let project = load_project_dir(&tmp);
            let board = board_of(&project, "board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            let colors = gpui_kit::component::ColorTokens::light();
            let canvas = with_test_registry("board.json", |scrolls| {
                prototype_content(
                    &project,
                    board,
                    "board.json",
                    &rects,
                    1.0,
                    1000.0,
                    1000.0,
                    7,
                    &colors,
                    scrolls,
                    None,
                )
            });
            let (handle, _view) = open_host_canvas(cx, canvas).await;
            let mut viz = gpui_kit::VisualTestContext::from_window(handle, cx);
            viz.simulate_accessibility_activation();
            viz.update(|window, cx| window.render_frame(cx));
            let tree = read_a11y_tree(&mut viz);
            let duplicates = synthetic_labels(&tree)
                .iter()
                .filter(|(_, node)| node["aria"]["value"].as_str() == Some("same text"))
                .map(|(_, node)| {
                    node["accesskit_id"]
                        .as_str()
                        .expect("stable accesskit id")
                        .to_string()
                })
                .collect::<Vec<_>>();
            assert_eq!(
                duplicates.len(),
                2,
                "both placements must expose the same frame text"
            );
            assert_ne!(
                duplicates[0], duplicates[1],
                "duplicate text values must have distinct accesskit ids"
            );
            let _ = std::fs::remove_dir_all(&tmp);
        }

        /// Issue #41: a multi-frame board renders each frame's title
        /// overlay above the placement — left-aligned with the frame's
        /// left edge, bottom edge a constant screen gap above the frame's
        /// top edge — and the title inserts NO hitbox (non-intercepting:
        /// pointer/scroll gestures in the title area dispatch exactly as
        /// if the title were not painted). Also proves the titles join
        /// the synthetic a11y subtree.
        #[gpui_kit::test]
        async fn frame_titles_render_above_each_placement_without_intercepting_pointer(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let tmp = std::env::temp_dir().join(format!("proto-cc-titles-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            write_mixed_project(&tmp);
            let project = load_project_dir(&tmp);
            let board = board_of(&project, "board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            // Production geometry (mod.rs render_board_canvas): shift the
            // rects into the virtual content bounds — one viewport of
            // margin per side — so the titles above the top edge land
            // inside the content root exactly like in production.
            let vb = super::super::super::board_canvas::virtual_content_bounds(
                &rects, 300.0, 200.0, 1.0,
            );
            let shifted: Vec<super::super::super::board_canvas::PlacementRect> = rects
                .iter()
                .map(|r| super::super::super::board_canvas::PlacementRect {
                    x: r.x - vb.origin_x,
                    y: r.y - vb.origin_y,
                    ..r.clone()
                })
                .collect();
            let colors = gpui_kit::component::ColorTokens::light();
            let probe = Rc::new(Probe::default());
            let canvas = with_test_registry("board.json", |scrolls| {
                prototype_content(
                    &project,
                    board,
                    "board.json",
                    &shifted,
                    1.0,
                    vb.width,
                    vb.height,
                    5,
                    &colors,
                    scrolls,
                    None,
                )
            })
            .with_probe(probe.clone());
            // Host the canvas in the native scroll host and apply an
            // offset near home (bbox top-left at the viewport
            // top-left), panned up slightly so the title overlays
            // above the bbox top edge are on screen too — the same
            // offset class the production OwnerHitbox init applies.
            let (handle, _view, scroll_handle) = open_offset_scroll_host(cx, canvas).await;
            let (home_x, home_y) = super::super::super::board_canvas::home_offset(&rects, &vb, 1.0);
            scroll_handle.set_offset(gpui_kit::point(
                gpui_kit::px(home_x),
                gpui_kit::px(home_y + 40.0),
            ));
            let _ = std::fs::remove_dir_all(&tmp);
            let mut viz = gpui_kit::VisualTestContext::from_window(handle, cx);
            viz.simulate_accessibility_activation();
            viz.update(|window, cx| window.render_frame(cx));

            let screen = probe.screen_rects.borrow().clone();
            let rect = |path: &str| {
                screen
                    .iter()
                    .find(|(p, _)| p == path)
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("missing screen rect for {path}"))
            };
            let eps = 0.01;
            for placement_id in ["p-good", "p-unsupported"] {
                let id_prefix = placement_id_prefix(5, "board.json", placement_id);
                let placement = rect(&format!("{id_prefix}/placement"));
                let title_path = namespaced_element_id(&id_prefix, "frame-title");
                let title = rect(&title_path);
                // Left-aligned with the frame's left edge; bottom edge
                // the constant screen gap above the frame's top edge.
                assert!(
                    (title.origin.x.as_f32() - placement.origin.x.as_f32()).abs() < eps,
                    "title left-aligned with the frame: {title:?} vs {placement:?}"
                );
                let title_bottom = title.origin.y.as_f32() + title.size.height.as_f32();
                assert!(
                    (title_bottom - (placement.origin.y.as_f32() - TITLE_GAP_SCREEN)).abs() < eps,
                    "title bottom sits above the frame top: {title:?} vs {placement:?}"
                );
                assert!(
                    title.size.width.as_f32() > 0.0 && title.size.height.as_f32() > 0.0,
                    "title hugs nonzero text: {title:?}"
                );
                // The title actually paints glyphs.
                let glyphs = probe.painted_glyphs.borrow();
                assert!(
                    glyphs.iter().any(|g| g.path == title_path),
                    "title glyphs painted for {title_path}"
                );
                // NON-INTERCEPTING: the title inserted no hitbox of its
                // own, and its rect lies entirely outside the placement
                // box — pointer events in the title area fall through to
                // the board's own hitboxes exactly like empty canvas.
                let hitboxes = probe.hitboxes.borrow();
                assert!(
                    !hitboxes.iter().any(|h| h.bounds == title),
                    "the title must insert no hitbox: {title:?}"
                );
                assert!(
                    title.intersect(&placement).is_empty(),
                    "the title must not overlap the frame content: {title:?} vs {placement:?}"
                );
            }

            // The titles join the synthetic a11y subtree (visible,
            // nonempty labels), so assistive technology can identify the
            // frames too.
            let tree = read_a11y_tree(&mut viz);
            let values: Vec<&str> = synthetic_labels(&tree)
                .iter()
                .map(|(_, node)| node["aria"]["value"].as_str().expect("label value"))
                .collect();
            assert!(
                values.contains(&"Good") && values.contains(&"Unsupported"),
                "frame titles exposed to a11y: {values:?}"
            );
        }

        /// Issue #45: regression test for the root-origin
        /// double-subtraction in chrome prepaint. Hosts the canvas
        /// inside production-like app chrome ([`OffsetScrollHostView`]):
        /// a non-zero window origin (scroll viewport at (24, 140)) and
        /// a native board scroll area with a tracked handle, so
        /// `root_origin` != (0,0) and varies with the scroll offset —
        /// the geometry every older window test masked by hosting the
        /// canvas at the window origin. The frame titles and every
        /// resolved placement's player buttons (always visible since
        /// issue #46) must track their placement's screen rect (the
        /// ground truth, mapped from `window.layout_bounds`) at scales
        /// 1.0 and 2.0, unscrolled and scrolled; the buttons sit OUTSIDE
        /// the frame on the title line, right-aligned to the frame's
        /// right edge, and button hitboxes and the published
        /// click-router rects must agree with the painted rects.
        #[gpui_kit::test]
        async fn chrome_tracks_placements_at_nonzero_origin_and_scroll(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let tmp = std::env::temp_dir().join(format!("proto-cc-chrome-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            write_mixed_project(&tmp);
            let project = load_project_dir(&tmp);
            let board = board_of(&project, "board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            let colors = gpui_kit::component::ColorTokens::light();
            // This host's scroll viewport: the 800x600 window minus the
            // 24px left panel and the 140px top bar.
            let (viewport_w, viewport_h) = (776.0, 460.0);
            let eps = 0.01;
            let close = |a: f32, b: f32| (a - b).abs() < eps;

            for scale in [1.0f32, 2.0] {
                // Production geometry (mod.rs render_board_canvas):
                // shift the rects into the virtual content bounds.
                let vb = super::super::super::board_canvas::virtual_content_bounds(
                    &rects, viewport_w, viewport_h, scale,
                );
                let shifted: Vec<super::super::super::board_canvas::PlacementRect> = rects
                    .iter()
                    .map(|r| super::super::super::board_canvas::PlacementRect {
                        x: r.x - vb.origin_x,
                        y: r.y - vb.origin_y,
                        ..r.clone()
                    })
                    .collect();
                let probe = Rc::new(Probe::default());
                let view_states = super::super::super::player::FrameViewStore::new();
                let hits = Rc::new(RefCell::new(Vec::new()));
                let canvas = with_test_registry("board.json", |scrolls| {
                    prototype_content(
                        &project,
                        board,
                        "board.json",
                        &shifted,
                        scale,
                        vb.width,
                        vb.height,
                        5,
                        &colors,
                        scrolls,
                        Some(PlayerChromeInput {
                            view_states: &view_states,
                            hits: hits.clone(),
                        }),
                    )
                })
                .with_probe(probe.clone());
                let (win, _view, scroll_handle) = open_offset_scroll_host(cx, canvas).await;
                cx.update_window(win, |_view, window, cx| {
                    let assert_geometry = |window: &mut Window, cx: &mut gpui_kit::App| {
                        window.render_frame(cx);
                        let screen = probe.screen_rects.borrow().clone();
                        let rect = |path: &str| {
                            screen
                                .iter()
                                .find(|(p, _)| p == path)
                                .map(|(_, r)| *r)
                                .unwrap_or_else(|| panic!("missing screen rect for {path}"))
                        };
                        let offset = scroll_handle.offset();
                        let (ox, oy) = (offset.x.as_f32(), offset.y.as_f32());

                        for (index, placement_id) in
                            ["p-good", "p-unsupported"].iter().enumerate()
                        {
                            let id_prefix = placement_id_prefix(5, "board.json", placement_id);
                            let placement = rect(&format!("{id_prefix}/placement"));
                            // Absolute ground truth: the placement's
                            // screen origin is the scroll viewport
                            // origin (24, 140) plus the board scroll
                            // offset plus the shifted logical offset
                            // times the zoom — the standard
                            // logical→screen mapping.
                            let expected_x = 24.0 + ox + shifted[index].x * scale;
                            let expected_y = 140.0 + oy + shifted[index].y * scale;
                            assert!(
                                close(placement.origin.x.as_f32(), expected_x)
                                    && close(placement.origin.y.as_f32(), expected_y),
                                "scale {scale} scroll ({ox}, {oy}): placement {placement_id} at {:?}, expected ({expected_x}, {expected_y})",
                                placement.origin
                            );
                            // Title tracks the placement: left-aligned
                            // with the frame's left edge, bottom edge
                            // the constant screen gap above the top.
                            let title =
                                rect(&namespaced_element_id(&id_prefix, "frame-title"));
                            assert!(
                                close(
                                    title.origin.x.as_f32(),
                                    placement.origin.x.as_f32()
                                ),
                                "scale {scale} scroll ({ox}, {oy}): title of {placement_id} not left-aligned: {title:?} vs {placement:?}"
                            );
                            let title_bottom =
                                title.origin.y.as_f32() + title.size.height.as_f32();
                            assert!(
                                close(
                                    title_bottom,
                                    placement.origin.y.as_f32() - TITLE_GAP_SCREEN
                                ),
                                "scale {scale} scroll ({ox}, {oy}): title of {placement_id} not above the frame: {title:?} vs {placement:?}"
                            );
                        }

                        // Player buttons (issue #46): EVERY resolved
                        // placement builds its strip; the rects derive
                        // from the placement's own screen rect via the
                        // shared pure strip layout.
                        let published = hits.borrow().clone();
                        let hitboxes = probe.hitboxes.borrow().clone();
                        for placement_id in ["p-good", "p-unsupported"] {
                            let id_prefix = placement_id_prefix(5, "board.json", placement_id);
                            let placement = rect(&format!("{id_prefix}/placement"));
                            let frame_screen = (
                                placement.origin.x.as_f32(),
                                placement.origin.y.as_f32(),
                                placement.size.width.as_f32(),
                                placement.size.height.as_f32(),
                            );
                            let expected_buttons =
                                super::super::super::player::player_button_rects(frame_screen);
                            // Issue #46 geometry: the strip sits OUTSIDE
                            // the frame, on the title line — its bottom
                            // edge the constant screen gap above the
                            // frame's top edge (the title's bottom edge).
                            let (_, first) = expected_buttons
                                .iter()
                                .find(|(b, _)| *b == PlayerButton::Play)
                                .expect("strip layout entry");
                            assert!(
                                close(
                                    first.1 + first.3,
                                    placement.origin.y.as_f32() - TITLE_GAP_SCREEN
                                ),
                                "scale {scale} scroll ({ox}, {oy}): {placement_id} strip not on the title line above the frame: {first:?}"
                            );
                            // Right-aligned: the last button's right edge
                            // is flush with the frame's right edge.
                            let (_, last) = expected_buttons
                                .iter()
                                .find(|(b, _)| *b == PlayerButton::Fullscreen)
                                .expect("strip layout entry");
                            assert!(
                                close(
                                    last.0 + last.2,
                                    placement.origin.x.as_f32()
                                        + placement.size.width.as_f32()
                                ),
                                "scale {scale} scroll ({ox}, {oy}): {placement_id} strip not right-aligned to the frame: {last:?}"
                            );
                            for (button, suffix) in [
                                (PlayerButton::Play, "player-play"),
                                (PlayerButton::Reset, "player-reset"),
                                (PlayerButton::Fullscreen, "player-fullscreen"),
                            ] {
                                let (_, expected) = expected_buttons
                                    .iter()
                                    .find(|(b, _)| *b == button)
                                    .expect("strip layout entry");
                                let matches = |x: f32, y: f32, w: f32, h: f32| {
                                    close(x, expected.0)
                                        && close(y, expected.1)
                                        && close(w, expected.2)
                                        && close(h, expected.3)
                                };
                                let painted = rect(&namespaced_element_id(&id_prefix, suffix));
                                assert!(
                                    matches(
                                        painted.origin.x.as_f32(),
                                        painted.origin.y.as_f32(),
                                        painted.size.width.as_f32(),
                                        painted.size.height.as_f32()
                                    ),
                                    "scale {scale} scroll ({ox}, {oy}): {placement_id} {suffix} paint {:?} != strip layout {expected:?}",
                                    painted.origin
                                );
                                // Hitbox and click-router rect agree with
                                // the paint (issue #42 contract).
                                assert!(
                                    hitboxes.iter().any(|h| matches(
                                        h.bounds.origin.x.as_f32(),
                                        h.bounds.origin.y.as_f32(),
                                        h.bounds.size.width.as_f32(),
                                        h.bounds.size.height.as_f32()
                                    )),
                                    "scale {scale} scroll ({ox}, {oy}): {placement_id} {suffix} hitbox missing at {expected:?}"
                                );
                                assert!(
                                    published.iter().any(|h| h.placement_id == placement_id
                                        && h.button == button
                                        && matches(h.rect.0, h.rect.1, h.rect.2, h.rect.3)),
                                    "scale {scale} scroll ({ox}, {oy}): {placement_id} {suffix} click-router rect missing at {expected:?}"
                                );
                            }
                        }
                    };

                    // Unscrolled, then scrolled: the scroll offset must
                    // actually apply (not clamp to zero), otherwise the
                    // scrolled scenario proves nothing.
                    assert_geometry(window, cx);
                    scroll_handle.set_offset(point(px(-200.0), px(-150.0)));
                    assert_geometry(window, cx);
                    let offset = scroll_handle.offset();
                    assert!(
                        offset.x.as_f32() < 0.0 && offset.y.as_f32() < 0.0,
                        "scale {scale}: scroll offset must be non-zero, got {offset:?}"
                    );
                })
                .unwrap();
            }
            let _ = std::fs::remove_dir_all(&tmp);
        }

        /// Phase 2: the production hook in `render_board_canvas` (mod.rs)
        /// selects the custom engine BY DEFAULT — no environment variable and
        /// no renderer-selection config exist anymore. This test drives the
        /// real `CanvasView` and uses the thread-local counters to prove the
        /// hook invoked `prototype_content` and built a [`CustomCanvas`] for
        /// supported roots (a vacuous pass is impossible: the assertions on
        /// the counters fail when the hook does not select the custom path).
        #[gpui_kit::test]
        async fn full_path_hook_selects_custom_canvas_for_supported_roots_by_default(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;

            cx.update(gpui_kit::init);
            let calls = || PROTOTYPE_CONTENT_CALLS.with(|c| c.get());
            let built = || PROTOTYPE_CANVAS_BUILT.with(|c| c.get());

            // ONE CanvasView window for both scenarios: scenario 2 re-opens
            // the same view with a second project, so no second window can
            // re-render and contaminate the counters.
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

            // Scenario 2: re-open the SAME view with a painted text root.
            // The hook must build the custom canvas rather than dropping
            // the content (no fallback path exists anymore).
            let tmp = std::env::temp_dir().join(format!("proto-cc-painted-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            write_painted_text_root_project(&tmp);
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
                    "painted-root project must actually open"
                );
                window.render_frame(cx);
            })
            .unwrap();
            assert!(calls() > calls_before, "hook must invoke prototype_content");
            assert!(
                built() > built_before,
                "painted text root must build a CustomCanvas through the hook"
            );
            let _ = std::fs::remove_dir_all(&tmp);
        }

        /// Vertical scroller with fixed-height text rows for a11y visibility
        /// tests. Returns the converted tree and its standalone scroll state.
        fn text_scroller_tree(
            path: &str,
            w: f32,
            h: f32,
            row_heights: &[f32],
        ) -> (ProtoNode, ProtoScroll) {
            let children = row_heights
                .iter()
                .enumerate()
                .map(|(index, height)| {
                    let mut render = text_plan(
                        &format!("{path}/row{index}"),
                        &format!("row {index}"),
                        Some(16.0),
                        None,
                        None,
                        SizeSpec::Fixed(w),
                    );
                    render.height = SizeSpec::Fixed(*height);
                    NodePlan::Node(render)
                })
                .collect();
            let mut plan = box_plan(path, w, h, Layout::Column, None, children);
            plan.layout.as_mut().unwrap().scroll = Scroll::Vertical;
            let Some(ProtoNode::Box(b)) =
                plan_to_proto_in(&NodePlan::Node(plan), &ParentCtx::Viewport, 1.0)
            else {
                panic!("text scroller must convert");
            };
            let scroll = b.scroll.clone().expect("scroll plan");
            (ProtoNode::Box(b), scroll)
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
        async fn scroller_hitbox_excludes_its_visible_border_ring(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            use gpui_kit::{InputEvent as _, Modifiers, MouseMoveEvent};
            let (mut tree, _scroll) = scroller_tree(
                "root",
                100.0,
                100.0,
                &[100.0, 100.0, 100.0],
                Scroll::Vertical,
                None,
            );
            let ProtoNode::Box(root) = &mut tree else {
                panic!("scroller root must be a box");
            };
            root.style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(4.0)));
            root.border = Some(ProtoBorder {
                color: Hsla::from(gpui_kit::rgb(0x000000)),
                logical_widths: [4.0; 4],
                style: gpui_kit::BorderStyle::Solid,
                space: BorderSpace::Logical,
            });
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let screen = probe.screen_rects.borrow().clone();
                let (_, root_rect) = screen.iter().find(|(p, _)| p == "root").expect("root");
                let root_rect = *root_rect;
                let hitboxes = probe.hitboxes.borrow().clone();
                let root_hitbox = hitboxes
                    .iter()
                    .zip(screen.iter())
                    .find(|(_, (p, _))| p == "root")
                    .map(|(hitbox, _)| hitbox.clone())
                    .expect("root hitbox");
                assert_eq!(
                    root_hitbox.content_mask.bounds,
                    inset_bounds(root_rect, [4.0; 4]),
                    "scroller hitbox captures its own border-inset mask"
                );

                window.dispatch_event(
                    MouseMoveEvent {
                        position: point(
                            px(root_rect.origin.x.as_f32() + 2.0),
                            px(root_rect.origin.y.as_f32() + 2.0),
                        ),
                        pressed_button: None,
                        modifiers: Modifiers::default(),
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
                let screen = probe.screen_rects.borrow().clone();
                let hitboxes = probe.hitboxes.borrow().clone();
                let root_hitbox = hitboxes
                    .iter()
                    .zip(screen.iter())
                    .find(|(_, (p, _))| p == "root")
                    .map(|(hitbox, _)| hitbox.clone())
                    .expect("root hitbox after border move");
                assert!(
                    !root_hitbox.is_hovered(window),
                    "the visible border ring must not hit the scroller"
                );

                window.dispatch_event(
                    MouseMoveEvent {
                        position: root_rect.center(),
                        pressed_button: None,
                        modifiers: Modifiers::default(),
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
                let screen = probe.screen_rects.borrow().clone();
                let hitboxes = probe.hitboxes.borrow().clone();
                let root_hitbox = hitboxes
                    .iter()
                    .zip(screen.iter())
                    .find(|(_, (p, _))| p == "root")
                    .map(|(hitbox, _)| hitbox.clone())
                    .expect("root hitbox after center move");
                assert!(root_hitbox.is_hovered(window));
            })
            .unwrap();
        }

        #[gpui_kit::test]
        async fn a11y_scrolled_out_text_disappears_and_returns_with_same_id(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            use std::collections::BTreeMap;
            let (tree, scroll) = text_scroller_tree("root", 100.0, 100.0, &[100.0, 100.0, 100.0]);
            let handle = scroll.handle.clone();
            let (window_handle, _view) =
                open_host_tree(cx, 1.0, Rc::new(Probe::default()), tree).await;
            let mut viz = gpui_kit::VisualTestContext::from_window(window_handle, cx);
            viz.simulate_accessibility_activation();
            let labels_at = |viz: &mut gpui_kit::VisualTestContext| {
                viz.update(|window, cx| window.render_frame(cx));
                let tree = read_a11y_tree(viz);
                synthetic_labels(&tree)
                    .into_iter()
                    .map(|(_, node)| {
                        (
                            node["aria"]["value"]
                                .as_str()
                                .expect("row value")
                                .to_string(),
                            node["accesskit_id"].as_str().expect("row id").to_string(),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            let initial = labels_at(&mut viz);
            assert_eq!(initial.keys().collect::<Vec<_>>(), vec!["row 0"]);
            let initial_row0_id = initial["row 0"].clone();

            viz.update(|window, cx| {
                handle.set_offset(point(px(0.0), px(-100.0)));
                window.render_frame(cx);
            });
            let tree = read_a11y_tree(&mut viz);
            let values = synthetic_labels(&tree)
                .into_iter()
                .map(|(_, node)| node["aria"]["value"].as_str().expect("row value"))
                .collect::<Vec<_>>();
            assert_eq!(values, vec!["row 1"]);

            viz.update(|window, cx| {
                handle.set_offset(point(px(0.0), px(-200.0)));
                window.render_frame(cx);
            });
            let tree = read_a11y_tree(&mut viz);
            let values = synthetic_labels(&tree)
                .into_iter()
                .map(|(_, node)| node["aria"]["value"].as_str().expect("row value"))
                .collect::<Vec<_>>();
            assert_eq!(values, vec!["row 2"]);

            viz.update(|window, cx| {
                handle.set_offset(point(px(0.0), px(0.0)));
                window.render_frame(cx);
            });
            let returned = labels_at(&mut viz);
            assert_eq!(returned.keys().collect::<Vec<_>>(), vec!["row 0"]);
            assert_eq!(returned["row 0"], initial_row0_id);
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
            let Some(tree) =
                plan_to_proto_in(&NodePlan::Node(outer_plan), &ParentCtx::Viewport, 1.0)
            else {
                panic!("outer scroller must convert")
            };
            let outer_scroll = find_scroll_by_path(&tree, "root").expect("outer scroll plan");
            let inner_scroll = find_scroll_by_path(&tree, "root/inner").expect("inner scroll plan");
            let counter = Rc::new(Cell::new(0));
            let board_state = Rc::new(RefCell::new(OwnerHitState::default()));
            let probe = Rc::new(Probe::default());
            let canvas =
                make_canvas_tree(1.0, probe.clone(), tree).with_owner_counter(counter.clone());
            let (win, _view) =
                open_board_host(cx, canvas, board_state.clone(), counter.clone()).await;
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
            let Some(tree) =
                plan_to_proto_in(&NodePlan::Node(outer_plan), &ParentCtx::Viewport, 1.0)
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
            let Some(tree) =
                plan_to_proto_in(&NodePlan::Node(root_plan), &ParentCtx::Viewport, 1.0)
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

        // -----------------------------------------------------------------
        // Fractional-zoom residual characterization (zoom 1.25)
        // -----------------------------------------------------------------
        //
        // Contract under test: logical layout is zoom-invariant; the
        // fractional-zoom glyph/wrapping/snapping residuals between this
        // paint path and the production mechanism (GPUI shaping and painting
        // natively in screen space at the scaled metrics) are MEASURED and
        // reported here, never hidden or declared pixel-identical. Every
        // expectation is computed in-test from ACTUAL probe recordings
        // (screen origins, logical widths, logical font metrics) with
        // GPUI's own shaper; no absolute font-dependent pixel value is
        // asserted, and snapped values always come from `window.pixel_snap`
        // (the test platform window has scale factor 2.0, so snapping lands
        // on the half-logical-px grid).

        /// One glyph of a shaping, flattened in paint order with its visual
        /// line index (global across physical lines, advancing at every
        /// soft wrap and every explicit newline — the same accounting
        /// `paint_text_lines` uses) and the x anchor of its visual line
        /// (the first glyph's unwrapped x position; 0 on the first visual
        /// line of a physical line).
        #[derive(Debug, Clone)]
        struct FlatGlyph {
            id: gpui_kit::GlyphId,
            x: f32,
            y: f32,
            is_emoji: bool,
            visual_line: usize,
            line_ix: usize,
            wrap_start_x: f32,
        }

        /// A shaping flattened for residual comparison: glyphs in paint
        /// order, per-physical-line (ascent, descent) and the raw wrap
        /// boundaries as `(run_ix, glyph_ix)` pairs per physical line.
        #[derive(Debug, Default)]
        struct FlatShaping {
            glyphs: Vec<FlatGlyph>,
            line_metrics: Vec<(f32, f32)>,
            wrap_boundaries: Vec<Vec<(usize, usize)>>,
        }

        /// Flatten shaped lines exactly the way `paint_text_lines` walks
        /// them (runs in order, glyphs in paint order, wrap boundaries
        /// resetting the x anchor and advancing the visual line).
        fn flatten_shaping(lines: &[gpui_kit::WrappedLine]) -> FlatShaping {
            let mut flat = FlatShaping::default();
            let mut visual_line = 0usize;
            for (line_ix, line) in lines.iter().enumerate() {
                flat.line_metrics
                    .push((line.ascent().as_f32(), line.descent().as_f32()));
                flat.wrap_boundaries.push(
                    line.wrap_boundaries
                        .iter()
                        .map(|b| (b.run_ix, b.glyph_ix))
                        .collect(),
                );
                let mut wrap_start_x = 0.0f32;
                let mut wraps = line.wrap_boundaries.iter().peekable();
                for (run_ix, run) in line.runs().iter().enumerate() {
                    for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                        if wraps
                            .peek()
                            .is_some_and(|b| b.run_ix == run_ix && b.glyph_ix == glyph_ix)
                        {
                            wraps.next();
                            visual_line += 1;
                            wrap_start_x = glyph.position.x.as_f32();
                        }
                        flat.glyphs.push(FlatGlyph {
                            id: glyph.id,
                            x: glyph.position.x.as_f32(),
                            y: glyph.position.y.as_f32(),
                            is_emoji: glyph.is_emoji,
                            visual_line,
                            line_ix,
                            wrap_start_x,
                        });
                    }
                }
                // The next explicit newline starts after all visual lines
                // of this physical line, including its soft wraps.
                visual_line += 1;
            }
            flat
        }

        /// Shape `content` with GPUI's own shaper (the same entry point
        /// prepaint and production's Label use) at the given font size and
        /// wrap width, flattened for comparison.
        fn shape_flat(
            window: &Window,
            content: &str,
            font: &Font,
            font_size: f32,
            wrap_width: f32,
        ) -> FlatShaping {
            let run = TextRun {
                len: content.len(),
                font: font.clone(),
                ..Default::default()
            };
            let lines = window
                .text_system()
                .shape_text(
                    SharedString::from(content),
                    px(font_size),
                    &[run],
                    Some(px(wrap_width)),
                    None,
                )
                .unwrap_or_default();
            flatten_shaping(&lines)
        }

        /// Measured outcome of one fractional-zoom residual characterization.
        #[derive(Debug)]
        struct FractionalReport {
            glyphs: usize,
            boundaries_match: bool,
            logical_wraps: usize,
            scaled_wraps: usize,
        }

        /// Measure one text node's fractional-zoom glyph residuals against
        /// the independent production-mechanism expectation and report
        /// them. Production scales the text metrics at plan time and emits
        /// a Label with the scaled px; GPUI then shapes and paints natively
        /// in screen space, pixel-snapping the line height at the scaled
        /// size and placing each glyph at origin + glyph position +
        /// baseline offset (padding_top = (line_height - ascent -
        /// descent) / 2), with wrap boundaries resetting the x anchor and
        /// advancing y by one line height. The expectation below re-shapes
        /// with GPUI's own shaper at those scaled metrics and mirrors that
        /// placement; it does NOT re-derive `paint_text_lines`' formula.
        ///
        /// Asserts only: structural glyph identity (2), the painted
        /// font-size contract — scaled logical size snapped to whole
        /// device pixels, issue #62 — (3), and residual <= derived bound
        /// + eps (4-5, or the documented one-visual-line envelope when
        /// the wrap boundaries diverge — 7). Every absolute residual is
        /// reported via eprintln! (6). Chrome paths are excluded by the
        /// path filter (chrome paints at scale 1.0 with no snap, by
        /// design).
        fn measure_fractional_zoom_residuals(
            window: &Window,
            probe: &Probe,
            path: &str,
            content: &str,
            font: &Font,
            scale: f32,
            fixture: &str,
        ) -> FractionalReport {
            /// f32 anchor-math rounding slack for the residual bounds.
            const EPS: f64 = 1e-3;
            // ---- Actual probe recordings (never assumptions). ----
            let (logical_font_size, logical_line_height) = {
                let metrics = probe.text_metrics.borrow();
                let (_, font_size, line_height, _) = metrics
                    .iter()
                    .find(|(p, ..)| p.as_str() == path)
                    .unwrap_or_else(|| panic!("{fixture}: no text metrics recorded for {path}"))
                    .clone();
                (font_size, line_height)
            };
            let logical_width = {
                let rects = probe.logical_rects.borrow();
                rects
                    .iter()
                    .find(|(p, _)| p.as_str() == path)
                    .unwrap_or_else(|| panic!("{fixture}: no logical rect recorded for {path}"))
                    .1
                    .size
                    .width
                    .as_f32()
            };
            let screen_origin = {
                let rects = probe.screen_rects.borrow();
                rects
                    .iter()
                    .find(|(p, _)| p.as_str() == path)
                    .unwrap_or_else(|| panic!("{fixture}: no screen rect recorded for {path}"))
                    .1
                    .origin
            };
            let painted: Vec<PaintedGlyph> = probe
                .painted_glyphs
                .borrow()
                .iter()
                .filter(|g| g.path == path)
                .cloned()
                .collect();
            assert!(
                !painted.is_empty(),
                "{fixture}: fixture must paint glyphs for {path}"
            );
            // ---- Two shapings from GPUI's own shaper: the logical one
            // (what prepaint shapes at, final logical width) and the scaled
            // production-mechanism one. ----
            let logical = shape_flat(window, content, font, logical_font_size, logical_width);
            let scaled = shape_flat(
                window,
                content,
                font,
                logical_font_size * scale,
                logical_width * scale,
            );
            // Production pixel-snaps the line height at the scaled size.
            let lh_l = f64::from(logical_line_height);
            let lh_s = f64::from(window.pixel_snap(px(logical_line_height * scale)).as_f32());
            let scale_f64 = f64::from(scale);
            let origin_x = f64::from(screen_origin.x.as_f32());
            let origin_y = f64::from(screen_origin.y.as_f32());

            // ---- (2) Structural glyph identity: same count and GlyphId
            // sequence in paint order (soft wraps move glyphs between
            // visual lines, never drop/reorder them). ----
            assert_eq!(
                painted.len(),
                logical.glyphs.len(),
                "{fixture}: probe recordings must match the logical shaping glyph-for-glyph"
            );
            for (i, (p, l)) in painted.iter().zip(logical.glyphs.iter()).enumerate() {
                assert_eq!(
                    p.glyph_id, l.id,
                    "{fixture}: painted glyph id diverges from the logical shaping at index {i}"
                );
                assert_eq!(
                    p.is_emoji, l.is_emoji,
                    "{fixture}: painted emoji flag diverges from the logical shaping at index {i}"
                );
            }
            assert_eq!(
                painted.len(),
                scaled.glyphs.len(),
                "{fixture}: painted glyph count {} != scaled expectation glyph count {}",
                painted.len(),
                scaled.glyphs.len()
            );
            for (i, (p, s)) in painted.iter().zip(scaled.glyphs.iter()).enumerate() {
                assert_eq!(
                    p.glyph_id, s.id,
                    "{fixture}: glyph id sequence diverges from the scaled expectation at paint index {i}"
                );
            }
            // ---- (3) Painted font-size contract: the scaled logical
            // size snapped to whole device pixels (issue #62). The
            // expectation uses GPUI's own `Window::pixel_snap` — an
            // independent implementation of the same rounding
            // (nearest device pixel, 0.5 ties toward zero) — so the
            // paint path's pure snap function is cross-checked against
            // GPUI rather than against itself. ----
            let expected_font_size = window.pixel_snap(px(logical_font_size * scale));
            for p in &painted {
                assert_eq!(
                    p.font_size, expected_font_size,
                    "{fixture}: painted font size must be the scaled logical size snapped to whole device pixels (issue #62)"
                );
            }

            // ---- Wrap-boundary comparison between the logical shaping and
            // the scaled expectation shaping (7). ----
            let mut wrap_divergences = 0usize;
            for (lb, sb) in logical
                .wrap_boundaries
                .iter()
                .zip(scaled.wrap_boundaries.iter())
            {
                for (a, b) in lb.iter().zip(sb.iter()) {
                    if a != b {
                        wrap_divergences += 1;
                    }
                }
                wrap_divergences += lb.len().abs_diff(sb.len());
            }
            wrap_divergences += logical
                .wrap_boundaries
                .len()
                .abs_diff(scaled.wrap_boundaries.len());
            let visual_lines_match = logical
                .glyphs
                .iter()
                .zip(scaled.glyphs.iter())
                .all(|(l, s)| l.visual_line == s.visual_line && l.line_ix == s.line_ix);
            let boundaries_match = wrap_divergences == 0 && visual_lines_match;
            let logical_wraps = logical.wrap_boundaries.iter().map(Vec::len).sum();
            let scaled_wraps = scaled.wrap_boundaries.iter().map(Vec::len).sum();

            // ---- (4)-(6) Per-glyph residuals against data-derived bounds.
            let mut max_abs_dx = 0f64;
            let mut max_abs_dy = 0f64;
            let mut max_bound_x = 0f64;
            let mut max_bound_y = 0f64;
            if boundaries_match {
                // (4) x bound: |actual_x_i - expected_x_i| <=
                //   sum_{j < i, same visual segment} |scale*adv^L_j - adv^S_j| + EPS
                // (advances telescope within a visual segment because both
                // sides anchor at the segment's first glyph).
                let mut running_x_bound = 0f64;
                let mut segment = usize::MAX;
                for (i, ((p, l), s)) in painted
                    .iter()
                    .zip(logical.glyphs.iter())
                    .zip(scaled.glyphs.iter())
                    .enumerate()
                {
                    if l.visual_line != segment {
                        segment = l.visual_line;
                        running_x_bound = 0.0;
                    }
                    let bound_x = running_x_bound;
                    if let Some(next_l) = logical.glyphs.get(i + 1)
                        && next_l.visual_line == l.visual_line
                    {
                        let adv_l = f64::from(next_l.x - l.x);
                        let adv_s = f64::from(scaled.glyphs[i + 1].x - s.x);
                        running_x_bound += (scale_f64 * adv_l - adv_s).abs();
                    }
                    // Expected x mirrors GPUI paint_line at the scaled
                    // shaping: x = node screen origin + (pos.x - wrap_start_x).
                    let expected_x = origin_x + f64::from(s.x - s.wrap_start_x);
                    let dx = f64::from(p.origin.x.as_f32()) - expected_x;
                    // (5) Expected y: origin + k*lh_screen + padTop +
                    // ascent + pos.y, with padTop = (line_height - ascent
                    // - descent) / 2 from each shaping.
                    let k = l.visual_line as f64;
                    let (ascent_l, descent_l) = logical.line_metrics[l.line_ix];
                    let (ascent_s, descent_s) = scaled.line_metrics[s.line_ix];
                    let ascent_l = f64::from(ascent_l);
                    let descent_l = f64::from(descent_l);
                    let ascent_s = f64::from(ascent_s);
                    let descent_s = f64::from(descent_s);
                    let pad_top_l = (lh_l - ascent_l - descent_l) / 2.0;
                    let pad_top_s = (lh_s - ascent_s - descent_s) / 2.0;
                    let expected_y = origin_y + k * lh_s + pad_top_s + ascent_s + f64::from(s.y);
                    let dy = f64::from(p.origin.y.as_f32()) - expected_y;
                    let bound_y = (scale_f64 * (pad_top_l + ascent_l) - (pad_top_s + ascent_s))
                        .abs()
                        + k * (scale_f64 * lh_l - lh_s).abs()
                        + (scale_f64 * f64::from(l.y) - f64::from(s.y)).abs();
                    max_abs_dx = max_abs_dx.max(dx.abs());
                    max_abs_dy = max_abs_dy.max(dy.abs());
                    max_bound_x = max_bound_x.max(bound_x);
                    max_bound_y = max_bound_y.max(bound_y);
                    assert!(
                        dx.abs() <= bound_x + EPS,
                        "{fixture}: x residual {dx:.6} exceeds derived bound {bound_x:.6} + eps at glyph {i}"
                    );
                    assert!(
                        dy.abs() <= bound_y + EPS,
                        "{fixture}: y residual {dy:.6} exceeds derived bound {bound_y:.6} + eps at glyph {i} (visual line {})",
                        l.visual_line
                    );
                }
            } else {
                // (7) Divergence branch: a MEASURED report, not a pinned
                // expectation. Glyph sequence equality was asserted above;
                // the y envelope additionally allows a one-visual-line
                // shift (+ lh_screen). x is reported but not bounded:
                // diverging wrap anchors move x by whole segments.
                eprintln!(
                    "[fractional-zoom {fixture}] WRAP DIVERGENCE: logical boundaries {:?} vs scaled {:?}",
                    logical.wrap_boundaries, scaled.wrap_boundaries
                );
                for (i, ((p, l), s)) in painted
                    .iter()
                    .zip(logical.glyphs.iter())
                    .zip(scaled.glyphs.iter())
                    .enumerate()
                {
                    let k = l.visual_line.max(s.visual_line) as f64;
                    let (ascent_l, descent_l) = logical.line_metrics[l.line_ix];
                    let (ascent_s, descent_s) = scaled.line_metrics[s.line_ix];
                    let ascent_l = f64::from(ascent_l);
                    let descent_l = f64::from(descent_l);
                    let ascent_s = f64::from(ascent_s);
                    let descent_s = f64::from(descent_s);
                    let pad_top_l = (lh_l - ascent_l - descent_l) / 2.0;
                    let pad_top_s = (lh_s - ascent_s - descent_s) / 2.0;
                    let expected_y = origin_y
                        + s.visual_line as f64 * lh_s
                        + pad_top_s
                        + ascent_s
                        + f64::from(s.y);
                    let dy = f64::from(p.origin.y.as_f32()) - expected_y;
                    let bound_y = (scale_f64 * (pad_top_l + ascent_l) - (pad_top_s + ascent_s))
                        .abs()
                        + k * (scale_f64 * lh_l - lh_s).abs()
                        + (scale_f64 * f64::from(l.y) - f64::from(s.y)).abs()
                        + lh_s;
                    let expected_x = origin_x + f64::from(s.x - s.wrap_start_x);
                    let dx = f64::from(p.origin.x.as_f32()) - expected_x;
                    max_abs_dx = max_abs_dx.max(dx.abs());
                    max_abs_dy = max_abs_dy.max(dy.abs());
                    max_bound_y = max_bound_y.max(bound_y);
                    assert!(
                        dy.abs() <= bound_y + EPS,
                        "{fixture}: diverged y residual {dy:.6} exceeds envelope {bound_y:.6} + eps at glyph {i}"
                    );
                }
            }
            // ---- (6) Reporting: measured residuals, derived bounds and
            // the wrap-divergence count. ----
            eprintln!(
                "[fractional-zoom {fixture}] glyphs={} boundaries_match={} wrap_divergences={} max|dx|={:e}px (derived bound {:e}) max|dy|={:e}px (derived bound {:e}) lh_logical={:.3} lh_screen_snapped={:.3}",
                painted.len(),
                boundaries_match,
                wrap_divergences,
                max_abs_dx,
                max_bound_x,
                max_abs_dy,
                max_bound_y,
                lh_l,
                lh_s
            );
            FractionalReport {
                glyphs: painted.len(),
                boundaries_match,
                logical_wraps,
                scaled_wraps,
            }
        }

        /// Fixture A (part 2): single physical line, no soft wrap
        /// (generous 400px box), 16px font / 24px line height, at
        /// fractional zoom 1.25 — new coverage (all pre-existing tests use
        /// 1.0/2.0/4.0). Cross-checks zoom invariance (1), then measures
        /// the glyph residuals against the production-mechanism expectation
        /// (2-6).
        #[gpui_kit::test]
        async fn fractional_zoom_glyph_residuals_single_line(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            const CONTENT: &str = "Hello";
            const SCALE: f32 = 1.25;
            let probe = Rc::new(Probe::default());
            let (handle, view) = open_host_tree(
                cx,
                1.0,
                probe.clone(),
                text_tree("root/text", CONTENT, 16.0, 24.0, Font::default()),
            )
            .await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let logical_at_1 = probe.logical_rects.borrow().clone();
                let measures_at_1 = probe.measure_count.get();
                assert!(measures_at_1 > 0, "first layout must measure text");
                // Zoom-only change 1.0 -> 1.25.
                view.update(cx, |v, cx| {
                    v.canvas.set_scale(SCALE);
                    cx.notify();
                });
                window.render_frame(cx);
                // (1) Zoom invariance cross-check: logical layout and the
                // keyed measurement are unchanged by the zoom alone.
                assert_eq!(
                    probe.logical_rects.borrow().clone(),
                    logical_at_1,
                    "logical bounds must not change with zoom alone"
                );
                assert_eq!(
                    probe.measure_count.get(),
                    measures_at_1,
                    "zoom-only change must not re-run the keyed measure closure"
                );
                let report = measure_fractional_zoom_residuals(
                    window,
                    &probe,
                    "root/text",
                    CONTENT,
                    &Font::default(),
                    SCALE,
                    "fixture-A-single-line",
                );
                // Fixture precondition: generous width, no soft wrap in
                // either shaping.
                assert_eq!(report.logical_wraps, 0, "fixture A must not wrap logically");
                assert_eq!(
                    report.scaled_wraps, 0,
                    "fixture A must not wrap at the scaled size"
                );
                assert!(report.boundaries_match);
                assert!(report.glyphs > 0);
            })
            .unwrap();
        }

        /// Fixture B (part 2): wrapping text at fractional zoom 1.25,
        /// reusing the pattern of
        /// `text_wraps_at_available_width_and_preserves_zoom_invariants`
        /// (word-granular wrapping leaves wrap slack, so wrap boundaries
        /// match robustly across fonts). Adds the wrap-boundary comparison
        /// (7): matching boundaries apply the per-visual-line bounds (4-5);
        /// diverging ones are reported and asserted against the documented
        /// one-visual-line envelope instead — a measured report, not a
        /// pinned expectation.
        #[gpui_kit::test]
        async fn fractional_zoom_glyph_residuals_wrapping(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            const CONTENT: &str = "wrap wrap wrap wrap wrap wrap";
            const SCALE: f32 = 1.25;
            let probe = Rc::new(Probe::default());
            let tree = column_tree(
                120.0,
                300.0,
                vec![metric_text("root/text", CONTENT, 16.0, None, 20.0, None)],
            );
            let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let logical_at_1 = probe.logical_rects.borrow().clone();
                let measures_at_1 = probe.measure_count.get();
                assert!(measures_at_1 > 0, "first layout must measure text");
                // Zoom-only change 1.0 -> 1.25.
                view.update(cx, |v, cx| {
                    v.canvas.set_scale(SCALE);
                    cx.notify();
                });
                window.render_frame(cx);
                // (1) Zoom invariance cross-check.
                assert_eq!(
                    probe.logical_rects.borrow().clone(),
                    logical_at_1,
                    "logical bounds must not change with zoom alone"
                );
                assert_eq!(
                    probe.measure_count.get(),
                    measures_at_1,
                    "zoom-only change must not re-run the keyed measure closure"
                );
                let report = measure_fractional_zoom_residuals(
                    window,
                    &probe,
                    "root/text",
                    CONTENT,
                    &Font::default(),
                    SCALE,
                    "fixture-B-wrapping",
                );
                // Fixture precondition: the text must actually wrap. Either
                // wrap-comparison branch is a valid measured outcome (the
                // helper reports which one applied).
                assert!(report.logical_wraps > 0, "fixture B must exercise wrapping");
                assert!(report.glyphs > 0);
            })
            .unwrap();
        }

        /// Instrumentation coverage for the probe's painted-glyph recording
        /// (part 1): both paint paths (monochrome `paint_glyph` and emoji
        /// `paint_emoji`) record path, screen origin, painted font size,
        /// glyph id and the emoji flag, in paint order, at fractional zoom.
        #[gpui_kit::test]
        async fn painted_glyph_probe_records_both_paint_paths(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            const CONTENT: &str = "A🙂";
            const SCALE: f32 = 1.25;
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(
                cx,
                SCALE,
                probe.clone(),
                text_tree("root/text", CONTENT, 16.0, 24.0, Font::default()),
            )
            .await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let painted = probe.painted_glyphs.borrow().clone();
                assert_eq!(
                    painted.len(),
                    probe.glyph_count.get() + probe.emoji_count.get(),
                    "every painted glyph must be recorded exactly once"
                );
                // The same counts the existing emoji test pins at scale
                // 1.0; the logical shaping is zoom-invariant.
                assert_eq!(probe.glyph_count.get(), 1, "A uses paint_glyph");
                assert_eq!(probe.emoji_count.get(), 1, "🙂 uses paint_emoji");
                let logical_width = probe
                    .logical_rects
                    .borrow()
                    .iter()
                    .find(|(p, _)| p == "root/text")
                    .expect("text logical rect")
                    .1
                    .size
                    .width
                    .as_f32();
                let logical = shape_flat(window, CONTENT, &Font::default(), 16.0, logical_width);
                let painted_ids: Vec<gpui_kit::GlyphId> =
                    painted.iter().map(|g| g.glyph_id).collect();
                let shaped_ids: Vec<gpui_kit::GlyphId> =
                    logical.glyphs.iter().map(|g| g.id).collect();
                assert_eq!(
                    painted_ids, shaped_ids,
                    "recorded glyph ids must match the shaping in paint order"
                );
                let painted_emoji: Vec<bool> = painted.iter().map(|g| g.is_emoji).collect();
                let shaped_emoji: Vec<bool> = logical.glyphs.iter().map(|g| g.is_emoji).collect();
                assert_eq!(painted_emoji, shaped_emoji);
                assert!(
                    painted_emoji.contains(&true),
                    "the emoji branch must be recorded"
                );
                for g in &painted {
                    assert_eq!(g.path, "root/text");
                    assert_eq!(
                        g.font_size,
                        window.pixel_snap(px(16.0 * SCALE)),
                        "painted font size must be the scaled logical size snapped to whole device pixels (issue #62)"
                    );
                    assert!(
                        g.origin.x.as_f32().is_finite() && g.origin.y.as_f32().is_finite(),
                        "recorded origins must be finite"
                    );
                }
            })
            .unwrap();
        }

        /// Issue #62 proof through the real paint path: across a
        /// scripted zoom sweep (1.00 -> 2.00 in 0.01 steps) every
        /// painted font size stays on the whole-device-pixel grid, so
        /// the distinct rasterization sizes — the GPUI glyph-cache keys
        /// (`RenderGlyphParams` hashes the exact font size and scale
        /// factor) — are bounded by the device-pixel range instead of
        /// one per zoom step. Uses the probe's painted-glyph
        /// recordings; the test platform window's scale factor is 2.0,
        /// so the grid is the half-logical-px one. Screen-space chrome
        /// is not exercised here: it passes `snap_to_device_px = false`
        /// by construction (its size never derives from the zoom).
        #[gpui_kit::test]
        async fn painted_font_size_snaps_to_device_pixels_across_zoom_sweep(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            const CONTENT: &str = "Hello";
            let probe = Rc::new(Probe::default());
            let (handle, view) = open_host_tree(
                cx,
                1.0,
                probe.clone(),
                text_tree("root/text", CONTENT, 13.5, 20.0, Font::default()),
            )
            .await;
            cx.update_window(handle, |_view, window, cx| {
                let scale_factor = window.scale_factor();
                let mut distinct = std::collections::BTreeSet::new();
                for step in 0..=100 {
                    let zoom = 1.0 + step as f32 * 0.01;
                    view.update(cx, |v, cx| {
                        v.canvas.set_scale(zoom);
                        cx.notify();
                    });
                    window.render_frame(cx);
                    let painted = probe.painted_glyphs.borrow();
                    assert!(!painted.is_empty(), "zoom {zoom} must paint glyphs");
                    for g in painted.iter() {
                        // Every painted size is a whole number of device px.
                        let device = g.font_size.as_f32() * scale_factor;
                        assert_eq!(
                            device,
                            device.round(),
                            "zoom {zoom}: painted size {} is not on the device-pixel grid",
                            g.font_size.as_f32()
                        );
                        distinct.insert(device as i64);
                    }
                }
                // 13.5px at zoom 1.00..=2.00 on a 2x window spans device
                // px 27..=54: 28 distinct rasterization sizes instead of
                // the 101 continuous ones the pre-#62 paint path produced
                // (one per zoom step, every one a glyph-cache miss).
                assert_eq!(distinct.len(), 28, "distinct painted sizes: {distinct:?}");
            })
            .unwrap();
        }

        /// Issue #61 measurement (call-counter evidence; the wall-clock
        /// correlate is recorded by the issue #78 frame-time harness
        /// `frame_time_zoom_and_pan_sweeps`): count `shape_text`
        /// invocations per frame through the Probe counters on a scripted
        /// ZOOM sweep and a scripted PAN sweep over
        /// `examples/component_catalog_proto` (490 declared nodes,
        /// text-heavy; the board mounts the same frame twice at identical
        /// sizes). BEFORE the shaping cache every frame re-shapes every
        /// text site; AFTER, zoom-only and pan-only frames must perform
        /// ZERO `shape_text` calls — every shaping input is zoom/pan
        /// invariant (per-call-site verification in the [`ShapeKey`] doc) —
        /// which this test pins as the cache contract. The eprintln summary
        /// is the before/after record for the issue.
        #[gpui_kit::test]
        async fn shaping_cache_zoom_and_pan_sweeps_eliminate_repeat_shaping(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let project = example_project("component_catalog_proto");
            let board = board_of(&project, "catalog.board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            let colors = gpui_kit::component::ColorTokens::light();
            let probe = Rc::new(Probe::default());
            let canvas = with_test_registry("catalog.board.json", |scrolls| {
                prototype_content(
                    &project,
                    board,
                    "catalog.board.json",
                    &rects,
                    1.0,
                    4000.0,
                    4000.0,
                    1,
                    &colors,
                    scrolls,
                    None,
                )
            })
            .with_probe(probe.clone());
            let (handle, view, scroll_handle) = open_offset_scroll_host(cx, canvas).await;
            cx.update_window(handle, |_view, window, cx| {
                // Warmup frames, then one measured steady-state frame.
                window.render_frame(cx);
                window.render_frame(cx);
                let before = probe.shape_count.get();
                window.render_frame(cx);
                let steady = probe.shape_count.get() - before;

                // Scripted zoom sweep: 10 steps of +0.05 from 1.0.
                let mut zoom_deltas = Vec::new();
                for step in 1..=10 {
                    let zoom = 1.0 + step as f32 * 0.05;
                    view.update(cx, |v, cx| {
                        v.canvas.set_scale(zoom);
                        cx.notify();
                    });
                    let before = probe.shape_count.get();
                    window.render_frame(cx);
                    zoom_deltas.push(probe.shape_count.get() - before);
                }

                // Scripted pan sweep: 10 steps of (-40, -30) screen px.
                let mut pan_deltas = Vec::new();
                for step in 1..=10 {
                    scroll_handle
                        .set_offset(point(px(-40.0 * step as f32), px(-30.0 * step as f32)));
                    let before = probe.shape_count.get();
                    window.render_frame(cx);
                    pan_deltas.push(probe.shape_count.get() - before);
                }

                eprintln!(
                    "issue #61 shaping measurement (component_catalog_proto): \
                     steady-frame shape_text calls = {steady}, \
                     zoom sweep per-frame calls = {zoom_deltas:?}, \
                     pan sweep per-frame calls = {pan_deltas:?}, \
                     cumulative cache hits = {}",
                    probe.shape_cache_hits.get()
                );
                assert!(
                    probe.shape_cache_hits.get() > 0,
                    "the shaping cache must actually serve hits"
                );
                assert!(
                    zoom_deltas.iter().all(|d| *d == 0),
                    "zoom-only frames must not re-shape: {zoom_deltas:?}"
                );
                assert!(
                    pan_deltas.iter().all(|d| *d == 0),
                    "pan-only frames must not re-shape: {pan_deltas:?}"
                );
            })
            .unwrap();
        }

        /// Host view for the issue #74 measurement. It drives the REAL
        /// production entry function `prototype_content_with_cache` every
        /// frame with view-retained plan cache, scroll entries and shaping
        /// cache (so the counted per-frame build cost is the full-path
        /// cost, not a direct builder call), but NOT the production hook
        /// itself: `culling_viewport` is `None` (nothing is ever culled),
        /// `player` is `None` (no player chrome), the retained state is
        /// borrowed as direct fields instead of the hook's `RefCell`
        /// borrows, and pan is simulated by shifting the rects like the
        /// hook's `shifted_rects` rather than by a tracked scroll handle.
        struct ConvertCacheHostView {
            project: LoadedProject,
            board_path: String,
            generation: u64,
            content_revision: u64,
            scale: f32,
            pan_x: f32,
            pan_y: f32,
            colors: ColorTokens,
            plan_cache: FramePlanCache,
            scroll_entries: std::collections::HashMap<String, FrameScrollEntry>,
            owner_counter: Rc<Cell<u64>>,
            shaping_cache: Rc<RefCell<ShapingCache>>,
        }

        impl gpui_kit::Render for ConvertCacheHostView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                let board = board_of(&self.project, &self.board_path);
                let rects = super::super::super::board_canvas::placement_rects(
                    &self.project.workspace,
                    board,
                );
                // Pan simulation: shift the placement rects, like the
                // production hook's shifted_rects (mod.rs). Zoom is passed
                // as the scale argument; neither changes the plan key.
                let shifted: Vec<PlacementRect> = rects
                    .iter()
                    .map(|r| PlacementRect {
                        x: r.x + self.pan_x,
                        y: r.y + self.pan_y,
                        ..r.clone()
                    })
                    .collect();
                let mut registry = ScrollRegistry {
                    entries: &mut self.scroll_entries,
                    board_path: &self.board_path,
                    owner_counter: self.owner_counter.clone(),
                };
                prototype_content_with_cache(
                    &self.project,
                    board,
                    &self.board_path,
                    &shifted,
                    None,
                    self.scale,
                    4000.0,
                    4000.0,
                    self.generation,
                    &self.colors,
                    &mut registry,
                    None,
                    &mut self.plan_cache,
                    self.content_revision,
                    &self.shaping_cache,
                )
            }
        }

        /// Issue #74 measurement (call-counter evidence; the wall-clock
        /// correlate is recorded by the issue #78 frame-time harness
        /// `frame_time_zoom_and_pan_sweeps`): count
        /// `convert_frame_plan` invocations per frame through the
        /// FRAME_CONVERT_CALLS counter on a scripted ZOOM sweep and a
        /// scripted PAN sweep over `examples/component_catalog_proto`
        /// (>1000 expanded nodes per placement; the board mounts the same
        /// frame twice), driving the full per-frame build path via
        /// [`ConvertCacheHostView`] (the real production entry function,
        /// with the simplifications listed on that struct: no culling
        /// viewport, no player chrome, direct field borrows). BEFORE
        /// issue #74 every frame
        /// re-converted every visible resolved placement (the plan cache
        /// only saved planning); AFTER, zoom-only and pan-only frames must
        /// perform ZERO conversions, and a content-revision bump must
        /// re-convert exactly once per visible placement. The eprintln
        /// summary is the before/after record for the issue.
        #[gpui_kit::test]
        async fn conversion_cache_zoom_and_pan_sweeps_eliminate_repeat_conversion(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let project = example_project("component_catalog_proto");
            let board = board_of(&project, "catalog.board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            // The culling viewport is None, so every resolved placement
            // builds every frame; these are the "visible" placements.
            let visible = rects.iter().filter(|r| r.resolved).count();
            assert_eq!(visible, 2, "catalog board mounts the frame twice");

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
                            cx.new(|_cx| ConvertCacheHostView {
                                project,
                                board_path: "catalog.board.json".to_string(),
                                generation: 7,
                                content_revision: 11,
                                scale: 1.0,
                                pan_x: 0.0,
                                pan_y: 0.0,
                                colors: ColorTokens::light(),
                                plan_cache: FramePlanCache::new(),
                                scroll_entries: std::collections::HashMap::new(),
                                owner_counter: Rc::new(Cell::new(0)),
                                shaping_cache: Rc::new(RefCell::new(ShapingCache::new())),
                            })
                        },
                    )
                })
                .await
                .expect("open test window");
            let handle: gpui_kit::AnyWindowHandle = handle.into();

            cx.update_window(handle, |_view, window, cx| {
                let convert_calls = || FRAME_CONVERT_CALLS.with(|c| c.get());
                let plan_calls = || FRAME_PLAN_CALLS.with(|c| c.get());
                // Warmup frames, then measured steady-state frames.
                window.render_frame(cx);
                window.render_frame(cx);

                // Scripted zoom sweep: 10 steps of +0.05 from 1.0.
                let mut zoom_deltas = Vec::new();
                for step in 1..=10 {
                    let zoom = 1.0 + step as f32 * 0.05;
                    view.update(cx, |v, cx| {
                        v.scale = zoom;
                        cx.notify();
                    });
                    let before = convert_calls();
                    window.render_frame(cx);
                    zoom_deltas.push(convert_calls() - before);
                }

                // Scripted pan sweep: 10 steps of (-40, -30) logical px.
                let mut pan_deltas = Vec::new();
                for step in 1..=10 {
                    view.update(cx, |v, cx| {
                        v.pan_x = -40.0 * step as f32;
                        v.pan_y = -30.0 * step as f32;
                        cx.notify();
                    });
                    let before = convert_calls();
                    window.render_frame(cx);
                    pan_deltas.push(convert_calls() - before);
                }

                // Simulated content-revision bump (the live bridge's
                // invalidation boundary): the boundary sync clears the
                // cache, so every visible placement re-plans AND
                // re-converts exactly once. This cold frame also measures
                // the per-frame conversion cost every frame carried BEFORE
                // issue #74 (warm frames included).
                let plan_before = plan_calls();
                let convert_before = convert_calls();
                view.update(cx, |v, cx| {
                    v.content_revision += 1;
                    cx.notify();
                });
                window.render_frame(cx);
                let revision_plan_delta = plan_calls() - plan_before;
                let revision_convert_delta = convert_calls() - convert_before;

                eprintln!(
                    "issue #74 conversion measurement (component_catalog_proto, \
                     {visible} visible resolved placements per frame): \
                     BEFORE (pre-#74 contract) every frame re-ran convert_frame_plan \
                     once per visible placement = {revision_convert_delta} convert calls/frame \
                     (measured on the cold revision-bump frame); \
                     AFTER zoom sweep per-frame convert calls = {zoom_deltas:?}, \
                     pan sweep per-frame convert calls = {pan_deltas:?}, \
                     revision-bump frame: plan calls = {revision_plan_delta}, \
                     convert calls = {revision_convert_delta}"
                );
                assert!(
                    zoom_deltas.iter().all(|d| *d == 0),
                    "zoom-only frames must not re-convert: {zoom_deltas:?}"
                );
                assert!(
                    pan_deltas.iter().all(|d| *d == 0),
                    "pan-only frames must not re-convert: {pan_deltas:?}"
                );
                assert_eq!(
                    revision_convert_delta, visible,
                    "a revision bump must re-convert exactly once per visible placement"
                );
                assert_eq!(
                    revision_plan_delta, visible,
                    "a revision bump must re-plan exactly once per visible placement"
                );
            })
            .unwrap();
        }

        /// Issue #59 node-level culling behavior pin. A canvas larger
        /// than the window (2000x2000 logical in an 800x600 window, so
        /// the cull window is the window viewport) hosts visible and
        /// fully-offscreen subtrees of every node category. With culling
        /// ON: offscreen cullable subtrees are pruned at prepaint (their
        /// children are not walked) and skipped at paint; the culled
        /// root's OWN hitbox and geometry records stay (fully clipped by
        /// the mask, hence inert); groups, non-clipping boxes, scrollers
        /// and chrome are never cull roots. Toggling culling OFF
        /// restores the exact pre-culling behavior.
        #[gpui_kit::test]
        async fn node_culling_prunes_offscreen_subtrees_at_prepaint_and_paint(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            fn abs_box(
                path: &str,
                x: f32,
                y: f32,
                w: f32,
                h: f32,
                clip: bool,
                children: Vec<ProtoNode>,
            ) -> ProtoNode {
                let mut style = base_style();
                style.position = Position::Absolute;
                style.inset = Edges {
                    top: Length::from(px(y)),
                    left: Length::from(px(x)),
                    ..Edges::auto()
                };
                style.size = size(Length::from(px(w)), Length::from(px(h)));
                ProtoNode::Box(ProtoBox {
                    path: path.into(),
                    style,
                    background: Some(Background::from(Hsla::from(gpui_kit::rgb(0xcccccc)))),
                    border: None,
                    radius: 0.0,
                    shadows: Vec::new(),
                    clip_children: clip,
                    scroll: None,
                    children,
                })
            }
            fn abs_text(path: &str, x: f32, y: f32, content: &str) -> ProtoNode {
                let mut style = base_style();
                style.position = Position::Absolute;
                style.inset = Edges {
                    top: Length::from(px(y)),
                    left: Length::from(px(x)),
                    ..Edges::auto()
                };
                ProtoNode::Text(ProtoText {
                    path: path.into(),
                    a11y_key: path.into(),
                    style,
                    content: SharedString::from(content),
                    font_size: px(16.0),
                    font_size_rem: None,
                    line_height: px(24.0),
                    line_height_rem: None,
                    color: Hsla::from(gpui_kit::rgb(0x000000)),
                    font: Font::default(),
                    wrap: TextWrap::Wrap,
                })
            }
            // An offscreen scroller (excluded from culling) with three
            // offscreen children (individually cullable).
            let (scroller_node, scroll_plan) = scroller_tree(
                "root/scroller",
                100.0,
                100.0,
                &[100.0, 100.0, 100.0],
                Scroll::Vertical,
                None,
            );
            let ProtoNode::Box(mut scroller_box) = scroller_node else {
                panic!("scroller must convert to a box")
            };
            scroller_box.style.position = Position::Absolute;
            scroller_box.style.inset = Edges {
                top: Length::from(px(1200.0)),
                left: Length::from(px(1000.0)),
                ..Edges::auto()
            };
            // An offscreen overflow-visible Group (never a cull root)
            // with one offscreen clipping child (cullable itself).
            let mut group_style = base_style();
            group_style.position = Position::Absolute;
            group_style.inset = Edges {
                top: Length::from(px(1000.0)),
                left: Length::from(px(1000.0)),
                ..Edges::auto()
            };
            group_style.size = size(Length::from(px(100.0)), Length::from(px(100.0)));
            let group = ProtoNode::Group(ProtoGroup {
                path: "root/group".into(),
                style: group_style,
                children: vec![abs_box(
                    "root/group/child",
                    0.0,
                    0.0,
                    50.0,
                    50.0,
                    true,
                    vec![],
                )],
            });
            let root = abs_box(
                "root",
                0.0,
                0.0,
                2000.0,
                2000.0,
                true,
                vec![
                    abs_box(
                        "root/visible",
                        10.0,
                        10.0,
                        100.0,
                        100.0,
                        true,
                        vec![abs_text("root/visible/text", 0.0, 0.0, "Hello")],
                    ),
                    abs_box(
                        "root/offscreen",
                        1000.0,
                        1000.0,
                        100.0,
                        100.0,
                        true,
                        vec![
                            abs_box("root/offscreen/inner", 10.0, 10.0, 50.0, 50.0, true, vec![]),
                            abs_text("root/offscreen/text", 0.0, 60.0, "X"),
                        ],
                    ),
                    abs_text("root/offscreen_text", 1000.0, 500.0, "Offscreen"),
                    group,
                    ProtoNode::Box(scroller_box),
                ],
            );
            let probe = Rc::new(Probe::default());
            let canvas = CustomCanvas::new(
                ElementId::Name(SharedString::from("cull-fixture")),
                1.0,
                size(px(2000.0), px(2000.0)),
                root,
            )
            .with_probe(probe.clone());
            let (handle, view) = open_host_canvas(cx, canvas).await;
            cx.update_window(handle, |_view, window, cx| {
                // The counters are cumulative across frames (the host
                // rendered an initial frame on open): read deltas.
                let culled0 = probe.culled_nodes.get();
                let pre0 = probe.prepainted_nodes.get();
                window.render_frame(cx);
                // 13 nodes total; the culled root/offscreen subtree
                // prunes 2 children from the walk. Culled: offscreen,
                // offscreen_text, group/child, scroller/c0..c2 = 6.
                // Walked but not culled: root, visible, visible/text,
                // group, scroller = 5.
                assert_eq!(probe.culled_nodes.get() - culled0, 6, "culled set");
                assert_eq!(probe.prepainted_nodes.get() - pre0, 5, "prepainted set");
                let screen_paths: Vec<String> = probe
                    .screen_rects
                    .borrow()
                    .iter()
                    .map(|(p, _)| p.clone())
                    .collect();
                // Culled roots keep their own records...
                for p in [
                    "root",
                    "root/visible",
                    "root/visible/text",
                    "root/offscreen",
                    "root/offscreen_text",
                    "root/group",
                    "root/group/child",
                    "root/scroller",
                    "root/scroller/c0",
                    "root/scroller/c1",
                    "root/scroller/c2",
                ] {
                    assert!(
                        screen_paths.iter().any(|s| s == p),
                        "walked node {p} must keep its screen record: {screen_paths:?}"
                    );
                }
                // ...but pruned children leave none.
                for p in ["root/offscreen/inner", "root/offscreen/text"] {
                    assert!(
                        !screen_paths.iter().any(|s| s == p),
                        "pruned node {p} must leave no screen record"
                    );
                }
                // Paint: only the visible subtree and the (excluded)
                // scroller paint; culled subtrees emit nothing.
                let painted: Vec<String> = probe
                    .paint_order
                    .borrow()
                    .iter()
                    .map(|(p, _)| p.clone())
                    .collect();
                for p in ["root", "root/visible", "root/visible/text", "root/scroller"] {
                    assert!(
                        painted.iter().any(|s| s == p),
                        "visible node {p} must paint: {painted:?}"
                    );
                }
                for p in [
                    "root/offscreen",
                    "root/offscreen_text",
                    "root/group/child",
                    "root/scroller/c0",
                    "root/scroller/c1",
                    "root/scroller/c2",
                ] {
                    assert!(
                        !painted.iter().any(|s| s == p),
                        "culled node {p} must not paint: {painted:?}"
                    );
                }
                // Glyphs: only the visible text paints glyphs.
                let glyph_paths: Vec<String> = probe
                    .painted_glyphs
                    .borrow()
                    .iter()
                    .map(|g| g.path.clone())
                    .collect();
                assert!(
                    glyph_paths.iter().any(|p| p == "root/visible/text"),
                    "visible text glyphs paint"
                );
                assert!(
                    !glyph_paths.iter().any(|p| p == "root/offscreen_text"),
                    "culled text paints no glyphs"
                );
                // The culled root's own hitbox is KEPT (fully clipped by
                // the mask, hence inert) — 10 walked non-Group nodes
                // insert hitboxes (the Group inserts none). (Short-lived
                // borrows: a held Ref guard would panic the next frame's
                // prepaint borrow_mut.)
                assert_eq!(
                    probe.hitboxes.borrow().len(),
                    10,
                    "one hitbox per walked non-Group node"
                );
                assert!(
                    probe.hitboxes.borrow().iter().any(|h| h.bounds
                        == Bounds {
                            origin: point(px(1000.0), px(1000.0)),
                            size: size(px(100.0), px(100.0)),
                        }),
                    "the culled root/offscreen hitbox is kept but mask-clipped"
                );
                // The offscreen scroller keeps its retained-state
                // duties: router hitbox registered, metrics published.
                assert!(
                    scroll_plan.owner.borrow().is_live(),
                    "offscreen scroller still registers its router hitbox"
                );
                assert_eq!(
                    scroll_plan.metrics.max_offset.borrow().y,
                    px(200.0),
                    "offscreen scroller still publishes metrics"
                );

                // Toggle culling OFF: the exact pre-culling behavior
                // returns (nothing pruned, everything paints).
                view.update(cx, |v, cx| {
                    v.canvas.set_node_culling(false);
                    cx.notify();
                });
                let culled_before = probe.culled_nodes.get();
                window.render_frame(cx);
                assert_eq!(
                    probe.culled_nodes.get() - culled_before,
                    0,
                    "culling disabled culls nothing"
                );
                let painted_off: Vec<String> = probe
                    .paint_order
                    .borrow()
                    .iter()
                    .map(|(p, _)| p.clone())
                    .collect();
                assert!(
                    painted_off.iter().any(|s| s == "root/offscreen"),
                    "with culling off the offscreen subtree paints again"
                );
                let screen_off: Vec<String> = probe
                    .screen_rects
                    .borrow()
                    .iter()
                    .map(|(p, _)| p.clone())
                    .collect();
                assert!(
                    screen_off.iter().any(|s| s == "root/offscreen/inner"),
                    "with culling off the pruned children are walked again"
                );
            })
            .unwrap();
        }

        /// Issue #59 node-culling MEASUREMENT (call-counter evidence; the
        /// wall-clock correlate is recorded by the issue #78 frame-time
        /// harness `frame_time_zoom_and_pan_sweeps`):
        /// scripted zoom and pan sweeps over
        /// `examples/component_catalog_proto` (490 declared nodes,
        /// >1000 expanded per placement, two placements) with culling ON
        /// vs OFF, reporting per-frame counts of prepainted nodes,
        /// culled nodes, paint emissions, painted glyphs, hitboxes and
        /// screen records. Pins: culling engages; ON work <= OFF work at
        /// every camera state; every glyph painted ON is also painted OFF
        /// at the same origin (culling only removes fully-clipped work);
        /// every node painted OFF but not ON has its screen rect fully
        /// outside the scroll viewport.
        #[gpui_kit::test]
        async fn node_culling_zoom_and_pan_sweeps_measurement(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            let project = example_project("component_catalog_proto");
            let board = board_of(&project, "catalog.board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            let colors = gpui_kit::component::ColorTokens::light();
            let probe = Rc::new(Probe::default());
            let canvas = with_test_registry("catalog.board.json", |scrolls| {
                prototype_content(
                    &project,
                    board,
                    "catalog.board.json",
                    &rects,
                    1.0,
                    4000.0,
                    4000.0,
                    1,
                    &colors,
                    scrolls,
                    None,
                )
            })
            .with_probe(probe.clone());
            let (handle, view, scroll_handle) = open_offset_scroll_host(cx, canvas).await;
            cx.update_window(handle, |_view, window, cx| {
                // Per-frame work counts: (prepainted, culled,
                // paint_order emissions, painted glyphs, hitboxes,
                // screen records). The first two are cumulative-counter
                // deltas; the rest are per-frame vec lengths.
                let measure_frame = |window: &mut Window, cx: &mut gpui_kit::App| {
                    let pre0 = probe.prepainted_nodes.get();
                    let cull0 = probe.culled_nodes.get();
                    window.render_frame(cx);
                    (
                        probe.prepainted_nodes.get() - pre0,
                        probe.culled_nodes.get() - cull0,
                        probe.paint_order.borrow().len(),
                        probe.painted_glyphs.borrow().len(),
                        probe.hitboxes.borrow().len(),
                        probe.screen_rects.borrow().len(),
                    )
                };
                let glyph_keys = |probe: &Rc<Probe>| {
                    probe
                        .painted_glyphs
                        .borrow()
                        .iter()
                        .map(|g| {
                            (
                                g.path.clone(),
                                g.origin.x.as_f32().to_bits(),
                                g.origin.y.as_f32().to_bits(),
                                g.font_size.as_f32().to_bits(),
                            )
                        })
                        .collect::<std::collections::BTreeSet<_>>()
                };
                let paint_paths = |probe: &Rc<Probe>| {
                    probe
                        .paint_order
                        .borrow()
                        .iter()
                        .map(|(p, _)| p.clone())
                        .collect::<std::collections::BTreeSet<_>>()
                };

                // Phase ON (culling is the default): warmup, steady
                // frame at scale 1.0 / offset (0,0), then the sweeps.
                window.render_frame(cx);
                window.render_frame(cx);
                let steady_on = measure_frame(window, cx);
                let glyphs_on = glyph_keys(&probe);
                let paths_on = paint_paths(&probe);
                let mut zoom_on = Vec::new();
                for step in 1..=10u32 {
                    let zoom = 1.0 + step as f32 * 0.05;
                    view.update(cx, |v, cx| {
                        v.canvas.set_scale(zoom);
                        cx.notify();
                    });
                    zoom_on.push(measure_frame(window, cx));
                }
                view.update(cx, |v, cx| {
                    v.canvas.set_scale(1.0);
                    cx.notify();
                });
                window.render_frame(cx);
                let mut pan_on = Vec::new();
                for step in 1..=10u32 {
                    scroll_handle
                        .set_offset(point(px(-40.0 * step as f32), px(-30.0 * step as f32)));
                    pan_on.push(measure_frame(window, cx));
                }
                scroll_handle.set_offset(point(px(0.0), px(0.0)));
                window.render_frame(cx);

                // Phase OFF: same camera states with culling disabled.
                view.update(cx, |v, cx| {
                    v.canvas.set_node_culling(false);
                    cx.notify();
                });
                window.render_frame(cx);
                let steady_off = measure_frame(window, cx);
                let glyphs_off = glyph_keys(&probe);
                let paths_off = paint_paths(&probe);
                let screen_off = probe.screen_rects.borrow().clone();
                let mut zoom_off = Vec::new();
                for step in 1..=10u32 {
                    let zoom = 1.0 + step as f32 * 0.05;
                    view.update(cx, |v, cx| {
                        v.canvas.set_scale(zoom);
                        cx.notify();
                    });
                    zoom_off.push(measure_frame(window, cx));
                }
                view.update(cx, |v, cx| {
                    v.canvas.set_scale(1.0);
                    cx.notify();
                });
                window.render_frame(cx);
                let mut pan_off = Vec::new();
                for step in 1..=10u32 {
                    scroll_handle
                        .set_offset(point(px(-40.0 * step as f32), px(-30.0 * step as f32)));
                    pan_off.push(measure_frame(window, cx));
                }

                eprintln!(
                    "issue #59 node-culling measurement (component_catalog_proto):\n  \
                     steady ON  (prepainted, culled, paint, glyphs, hitboxes, records) = {steady_on:?}\n  \
                     steady OFF (prepainted, culled, paint, glyphs, hitboxes, records) = {steady_off:?}\n  \
                     zoom ON  per-frame = {zoom_on:?}\n  \
                     zoom OFF per-frame = {zoom_off:?}\n  \
                     pan ON  per-frame = {pan_on:?}\n  \
                     pan OFF per-frame = {pan_off:?}"
                );

                // Culling engages on the catalog (4000x4000 content in a
                // 776x460 scroll viewport: most nodes are offscreen).
                assert!(steady_on.1 > 0, "culling must engage: {steady_on:?}");
                assert!(
                    steady_on.0 < steady_off.0,
                    "fewer nodes fully prepainted with culling: {steady_on:?} vs {steady_off:?}"
                );
                assert!(
                    steady_on.2 < steady_off.2,
                    "fewer paint emissions with culling: {steady_on:?} vs {steady_off:?}"
                );
                assert!(
                    steady_on.3 <= steady_off.3,
                    "no more glyphs with culling: {steady_on:?} vs {steady_off:?}"
                );
                // Correctness pin 1: culling only REMOVES work — every
                // glyph and paint path painted ON is painted OFF at the
                // same camera state.
                assert!(
                    glyphs_on.is_subset(&glyphs_off),
                    "every glyph painted with culling must paint without it"
                );
                assert!(
                    paths_on.is_subset(&paths_off),
                    "every path painted with culling must paint without it"
                );
                // Correctness pin 2: everything painted OFF but culled ON
                // has its screen rect fully outside the scroll viewport
                // (24,140,776,460) — nothing visible is ever culled.
                let viewport = Bounds {
                    origin: point(px(24.0), px(140.0)),
                    size: size(px(776.0), px(460.0)),
                };
                let mut culled_visible = Vec::new();
                for path in paths_off.difference(&paths_on) {
                    if let Some((_, rect)) = screen_off.iter().find(|(p, _)| p == path)
                        && rect.intersects(&viewport)
                    {
                        culled_visible.push((path.clone(), *rect));
                    }
                }
                assert!(
                    culled_visible.is_empty(),
                    "nodes culled despite intersecting the viewport: {culled_visible:?}"
                );
                // Per-step monotonicity: ON never does more paint work
                // than OFF at the same camera state.
                for (on, off) in zoom_on.iter().zip(zoom_off.iter()) {
                    assert!(on.2 <= off.2 && on.3 <= off.3, "zoom step ON {on:?} vs OFF {off:?}");
                }
                for (on, off) in pan_on.iter().zip(pan_off.iter()) {
                    assert!(on.2 <= off.2 && on.3 <= off.3, "pan step ON {on:?} vs OFF {off:?}");
                }
            })
            .unwrap();
        }

        /// Issue #59 margin MEASUREMENT on `examples/component_catalog_proto`
        /// (the approved plan requires measuring shadow/overflow bleed
        /// before fixing margin values). The canvas holds ONE placement
        /// (built through `build_placement` directly): the board mounts
        /// the same frame twice and probe paths are frame-relative, so a
        /// two-placement canvas would collide paths across placements and
        /// corrupt every per-path measurement. Three measurements,
        /// reported via eprintln! as the issue record:
        ///
        /// 1. SHADOW bleed: every box's drop shadows evaluated with the
        ///    exact GPUI primitive-bounds formula ([`shadow_bleed_screen`],
        ///    zoom 1.0, display scale 2.0). The catalog declares NO
        ///    shadows, so the measured max is 0 — the per-node formula,
        ///    not a global margin, is what covers shadow content; the
        ///    maximal in-repo shadow (layout_gallery `$shadow.menu`:
        ///    offset 0/8, blur 24, spread 0) is evaluated for scale.
        /// 2. OVERFLOW bleed: from one culling-OFF frame's logical
        ///    records, the maximal amount a direct child's bounds extend
        ///    beyond its overflow-visible parent's bounds (non-clipping
        ///    boxes and Groups). This justifies the structural exclusion
        ///    of those categories from cull roots.
        /// 3. TEXT extent coverage (the core safety property): every
        ///    painted glyph origin must lie inside its node's recorded
        ///    cull extent ([`Probe::text_cull_extents`] — screen rect ∪
        ///    shaped glyph band + overhang allowance + safety margin).
        ///    Also reported: the maximal glyph-origin distance past the
        ///    screen rect alone (ink bounds are not exposed by GPUI's
        ///    shaped lines; origins are a lower bound on ink spread),
        ///    showing why the glyph band — not the screen rect — is the
        ///    text extent's load-bearing term.
        #[gpui_kit::test]
        async fn node_culling_bleed_measurement_on_catalog(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            let project = example_project("component_catalog_proto");
            let board = board_of(&project, "catalog.board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            let colors = gpui_kit::component::ColorTokens::light();
            let probe = Rc::new(Probe::default());
            // ONE placement at its board rect (catalog-desktop at 0,0),
            // wrapped in a content root like `prototype_content_impl`.
            let placement = &board.frames[0];
            let id_prefix = placement_id_prefix(1, "catalog.board.json", &placement.id);
            let build = build_placement(&project, &id_prefix, placement, &rects[0], &colors);
            let mut content_style = base_style();
            content_style.display = Display::Flex;
            content_style.flex_direction = FlexDirection::Column;
            content_style.size = size(Length::from(px(4000.0)), Length::from(px(4000.0)));
            let root = ProtoNode::Box(ProtoBox {
                path: "root".into(),
                style: content_style,
                background: None,
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![build.node],
            });
            let canvas = CustomCanvas::new(
                ElementId::Name(SharedString::from("bleed-measurement")),
                1.0,
                size(px(4000.0), px(4000.0)),
                root,
            )
            .with_probe(probe.clone());

            // Measurement 1: walk the built tree for category counts and
            // shadow bleed (computed from style values, zoom 1.0 / dsf 2.0).
            #[derive(Default)]
            struct Counts {
                nodes: usize,
                boxes: usize,
                texts: usize,
                images: usize,
                groups: usize,
                chromes: usize,
                scrollers: usize,
                non_clipping_boxes: usize,
                max_shadow_bleed: f32,
                max_shadow_path: String,
            }
            fn walk(node: &ProtoNode, acc: &mut Counts, non_clipping: &mut Vec<String>) {
                acc.nodes += 1;
                match node {
                    ProtoNode::Box(b) => {
                        acc.boxes += 1;
                        if b.scroll.is_some() {
                            acc.scrollers += 1;
                        }
                        if !b.clip_children {
                            acc.non_clipping_boxes += 1;
                            non_clipping.push(b.path.clone());
                        }
                        let bleed = shadow_bleed_screen(&b.shadows, 1.0, 2.0);
                        let max_side = bleed.into_iter().fold(0.0f32, f32::max);
                        if max_side > acc.max_shadow_bleed {
                            acc.max_shadow_bleed = max_side;
                            acc.max_shadow_path = b.path.clone();
                        }
                        for child in &b.children {
                            walk(child, acc, non_clipping);
                        }
                    }
                    ProtoNode::Text(_) => acc.texts += 1,
                    ProtoNode::Image(_) => acc.images += 1,
                    ProtoNode::Group(g) => {
                        acc.groups += 1;
                        non_clipping.push(g.path.clone());
                        for child in &g.children {
                            walk(child, acc, non_clipping);
                        }
                    }
                    ProtoNode::Chrome(_) => acc.chromes += 1,
                }
            }
            let mut counts = Counts::default();
            let mut non_clipping = Vec::new();
            walk(&canvas.root, &mut counts, &mut non_clipping);
            // The maximal in-repo shadow for scale (layout_gallery
            // `$shadow.menu`: offset 0/8, blur 24, spread 0).
            let gallery_bleed = shadow_bleed_screen(
                &[BoxShadow {
                    color: Hsla::from(gpui_kit::rgb(0x000000)),
                    offset: point(px(0.0), px(8.0)),
                    blur_radius: px(24.0),
                    spread_radius: px(0.0),
                    inset: false,
                }],
                1.0,
                2.0,
            );

            let (handle, view) = open_host_canvas(cx, canvas).await;
            cx.update_window(handle, |_view, window, cx| {
                // Measurements 2+3 want FULL records: culling OFF.
                view.update(cx, |v, cx| {
                    v.canvas.set_node_culling(false);
                    cx.notify();
                });
                window.render_frame(cx);

                // Measurement 2: maximal direct-child overflow past
                // overflow-visible parents (non-clipping boxes, Groups),
                // from the logical records.
                let logical = probe.logical_rects.borrow().clone();
                let rect_of = |path: &str| {
                    logical.iter().find(|(p, _)| p == path).map(|(_, r)| *r)
                };
                let mut max_overflow = 0.0f32;
                let mut max_overflow_path = String::new();
                for parent in &non_clipping {
                    let Some(pr) = rect_of(parent) else { continue };
                    for (path, cr) in &logical {
                        // Direct child: parent path + exactly one segment.
                        let Some(rest) = path
                            .strip_prefix(parent.as_str())
                            .and_then(|r| r.strip_prefix('/'))
                        else {
                            continue;
                        };
                        if rest.contains('/') {
                            continue;
                        }
                        let beyond = (pr.origin.x.as_f32() - cr.origin.x.as_f32())
                            .max(cr.right().as_f32() - pr.right().as_f32())
                            .max(pr.origin.y.as_f32() - cr.origin.y.as_f32())
                            .max(cr.bottom().as_f32() - pr.bottom().as_f32())
                            .max(0.0);
                        if beyond > max_overflow {
                            max_overflow = beyond;
                            max_overflow_path = format!("{parent} <- {path}");
                        }
                    }
                }

                // Measurement 3: glyph-origin coverage. Every painted
                // glyph origin must lie inside its node's recorded cull
                // extent (the over-estimate property); also report the
                // maximal origin distance past the screen rect alone.
                let screen = probe.screen_rects.borrow().clone();
                let extents = probe.text_cull_extents.borrow().clone();
                let glyphs = probe.painted_glyphs.borrow().clone();
                let mut uncovered = Vec::new();
                let mut max_past_rect = 0.0f32;
                let mut max_past_rect_path = String::new();
                for g in &glyphs {
                    let Some((_, extent)) = extents.iter().find(|(p, _)| p == &g.path) else {
                        continue;
                    };
                    let inside = g.origin.x.as_f32() >= extent.origin.x.as_f32()
                        && g.origin.y.as_f32() >= extent.origin.y.as_f32()
                        && g.origin.x.as_f32() <= extent.right().as_f32()
                        && g.origin.y.as_f32() <= extent.bottom().as_f32();
                    if !inside {
                        uncovered.push((g.path.clone(), g.origin));
                    }
                    if let Some((_, tr)) = screen.iter().find(|(p, _)| p == &g.path) {
                        let past = (tr.origin.x.as_f32() - g.origin.x.as_f32())
                            .max(g.origin.x.as_f32() - tr.right().as_f32())
                            .max(tr.origin.y.as_f32() - g.origin.y.as_f32())
                            .max(g.origin.y.as_f32() - tr.bottom().as_f32())
                            .max(0.0);
                        if past > max_past_rect {
                            max_past_rect = past;
                            max_past_rect_path = g.path.clone();
                        }
                    }
                }

                eprintln!(
                    "issue #59 bleed measurement (component_catalog_proto, single placement):\n  \
                     tree: {0} nodes = {1} boxes + {2} texts + {3} images + {4} groups + {5} chromes; \
                     scrollers = {6}, non-clipping boxes = {7}\n  \
                     shadow bleed: catalog max = {8:?} px at '{9}'; \
                     layout_gallery $shadow.menu (0/8/24/0) bleed [t,r,b,l] = {10:?} px\n  \
                     overflow past overflow-visible parents: max = {11:?} px at '{12}'\n  \
                     glyph origins past the screen rect alone: max = {13:?} px at '{14}'; \
                     glyph origins outside their cull extent = {15}",
                    counts.nodes,
                    counts.boxes,
                    counts.texts,
                    counts.images,
                    counts.groups,
                    counts.chromes,
                    counts.scrollers,
                    counts.non_clipping_boxes,
                    counts.max_shadow_bleed,
                    counts.max_shadow_path,
                    gallery_bleed,
                    max_overflow,
                    max_overflow_path,
                    max_past_rect,
                    max_past_rect_path,
                    uncovered.len(),
                );
                // The catalog declares no shadows: the measured max must
                // be zero (the per-node formula covers shadow content
                // generally; no global shadow margin exists to fix).
                assert_eq!(
                    counts.max_shadow_bleed, 0.0,
                    "the catalog fixture declares no shadows"
                );
                assert!(counts.nodes > 1000, "expanded catalog tree: {}", counts.nodes);
                assert!(counts.scrollers > 0, "the catalog has inner scrollers");
                // The core safety property: no painted glyph origin lies
                // outside its node's cull extent.
                assert!(
                    uncovered.is_empty(),
                    "painted glyphs outside their cull extent: {uncovered:?}"
                );
            })
            .unwrap();
        }

        /// Fixture C (part 3): scroll/padding snapping residual at
        /// fractional zoom." The custom path snaps the padding edges in
        /// LOGICAL space (`prepaint_scroller`) and publishes
        /// round2(max_logical * scale) clamped at 0 (`publish_max_screen`);
        /// production snaps padding in SCREEN space (documented divergence,
        /// module doc). The residual between the published max and the
        /// in-test production-mechanism expectation is MEASURED and
        /// reported, bounded per axis by
        /// |scale * pad_logical_snapped - pad_screen_snapped| + 0.005
        /// (round2) + eps — never asserted pixel-identical.
        #[gpui_kit::test]
        async fn fractional_zoom_scroll_padding_snapping_residual(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            const SCALE: f32 = 1.25;
            const PADDING: [f32; 4] = [10.3; 4];
            /// f32-op rounding slack (content union / viewport mapping).
            const EPS: f64 = 1e-3;
            let children: Vec<NodePlan> = (0..3)
                .map(|i| {
                    NodePlan::Node(box_plan(
                        &format!("root/c{i}"),
                        100.0,
                        100.0,
                        Layout::Column,
                        None,
                        vec![],
                    ))
                })
                .collect();
            let mut plan = box_plan("root", 100.0, 100.0, Layout::Column, None, children);
            {
                let layout = plan.layout.as_mut().expect("box layout plan");
                layout.scroll = Scroll::Vertical;
                layout.padding = PADDING;
            }
            let Some(ProtoNode::Box(b)) =
                plan_to_proto_in(&NodePlan::Node(plan), &ParentCtx::Viewport, 1.0)
            else {
                panic!("scrolling plan must convert");
            };
            let scroll = b.scroll.clone().expect("scroll plan must exist");
            assert_eq!(
                scroll.padding, PADDING,
                "fixture padding must reach ProtoScroll"
            );
            let metrics = scroll.metrics.clone();
            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, SCALE, probe.clone(), ProtoNode::Box(b)).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                // Actual probe recordings: the scroller's direct children's
                // logical rects (content union) and the scroller's screen
                // rect (viewport).
                let logical = probe.logical_rects.borrow().clone();
                let screen = probe.screen_rects.borrow().clone();
                let mut min_x = f64::INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_x = f64::NEG_INFINITY;
                let mut max_y = f64::NEG_INFINITY;
                for i in 0..3 {
                    let child_path = format!("root/c{i}");
                    let (_, rect) = logical
                        .iter()
                        .find(|(p, _)| p.as_str() == child_path)
                        .unwrap_or_else(|| panic!("missing logical rect for {child_path}"));
                    min_x = min_x.min(f64::from(rect.origin.x.as_f32()));
                    min_y = min_y.min(f64::from(rect.origin.y.as_f32()));
                    max_x = max_x.max(
                        f64::from(rect.origin.x.as_f32()) + f64::from(rect.size.width.as_f32()),
                    );
                    max_y = max_y.max(
                        f64::from(rect.origin.y.as_f32()) + f64::from(rect.size.height.as_f32()),
                    );
                }
                let content_w = max_x - min_x;
                let content_h = max_y - min_y;
                let (_, viewport) = screen
                    .iter()
                    .find(|(p, _)| p == "root")
                    .expect("scroller screen rect");
                let viewport_w = f64::from(viewport.size.width.as_f32());
                let viewport_h = f64::from(viewport.size.height.as_f32());
                // Padding from the box layout (ProtoScroll.padding), snapped
                // both ways in-test via window.pixel_snap: the custom path
                // snaps each edge in LOGICAL space, production in SCREEN
                // space.
                let [pt, pr, pb, pl] = scroll.padding;
                let pad_logical_x = f64::from(window.pixel_snap(px(pl)).as_f32())
                    + f64::from(window.pixel_snap(px(pr)).as_f32());
                let pad_logical_y = f64::from(window.pixel_snap(px(pt)).as_f32())
                    + f64::from(window.pixel_snap(px(pb)).as_f32());
                let pad_screen_x = f64::from(window.pixel_snap(px(pl * SCALE)).as_f32())
                    + f64::from(window.pixel_snap(px(pr * SCALE)).as_f32());
                let pad_screen_y = f64::from(window.pixel_snap(px(pt * SCALE)).as_f32())
                    + f64::from(window.pixel_snap(px(pb * SCALE)).as_f32());
                let scale = f64::from(SCALE);
                // Production-mechanism expectation per axis (clamped at 0
                // like both paths): content union * scale + screen-snapped
                // padding - screen viewport.
                let expectation_x = (content_w * scale + pad_screen_x - viewport_w).max(0.0);
                let expectation_y = (content_h * scale + pad_screen_y - viewport_h).max(0.0);
                let published = *metrics.max_offset.borrow();
                let residual_x = (f64::from(published.x.as_f32()) - expectation_x).abs();
                let residual_y = (f64::from(published.y.as_f32()) - expectation_y).abs();
                let bound_x = (scale * pad_logical_x - pad_screen_x).abs() + 0.005 + EPS;
                let bound_y = (scale * pad_logical_y - pad_screen_y).abs() + 0.005 + EPS;
                eprintln!(
                    "[fractional-zoom fixture-C-scroll-padding] published_max=({:.9}, {:.9}) expectation=({:.9}, {:.9}) residual=({:.9}, {:.9}) derived_bound=({:.9}, {:.9}) pad_logical_snapped=({:.3}, {:.3}) pad_screen_snapped=({:.3}, {:.3})",
                    published.x.as_f32(),
                    published.y.as_f32(),
                    expectation_x,
                    expectation_y,
                    residual_x,
                    residual_y,
                    bound_x,
                    bound_y,
                    pad_logical_x,
                    pad_logical_y,
                    pad_screen_x,
                    pad_screen_y
                );
                assert!(
                    residual_x <= bound_x,
                    "x residual {residual_x:.6} exceeds derived bound {bound_x:.6}"
                );
                assert!(
                    residual_y <= bound_y,
                    "y residual {residual_y:.6} exceeds derived bound {bound_y:.6}"
                );
                // The fixture must exercise a non-zero snapping-space
                // divergence, otherwise the measurement is vacuous.
                assert!(
                    bound_x > 0.005 + EPS || bound_y > 0.005 + EPS,
                    "fixture C must produce a non-zero snapping residual term"
                );
            })
            .unwrap();
        }

        /// The overlay step end-to-end through the real layout/paint
        /// engine: mount the actual [`build_placement`] output of the
        /// overlay fixture project and assert, through the probe, that
        /// (a) the overlay covers the full placement although it is
        /// declared inside a 100x80 parent (the flow escape), and (b)
        /// its scrim paints after all non-overlay content while its own
        /// children paint above the scrim (paint last).
        #[gpui_kit::test]
        async fn overlay_covers_the_full_placement_and_paints_last(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let tmp =
                std::env::temp_dir().join(format!("proto-cc-overlay-win-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            write_overlay_project(&tmp);
            let project = load_project_dir(&tmp);
            let board = board_of(&project, "board.json");
            let rects = crate::canvas::board_canvas::placement_rects(&project.workspace, board);
            let colors = ColorTokens::light();
            let id_prefix = placement_id_prefix(5, "board.json", "p-overlay");
            let build = build_placement(&project, &id_prefix, &board.frames[0], &rects[0], &colors);
            let _ = std::fs::remove_dir_all(&tmp);
            assert!(build.diags.is_empty(), "diags: {:?}", build.diags.items());

            let probe = Rc::new(Probe::default());
            let (handle, _view) = open_host_tree(cx, 1.0, probe.clone(), build.node).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let screen = probe.screen_rects.borrow().clone();
                let rect = |path: &str| {
                    screen
                        .iter()
                        .find(|(p, _)| p == path)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing screen rect for {path}"))
                };
                // Flow escape, verified by the real layout engine: the
                // overlay box covers the placement content area (the
                // 320x200 placement minus the 1px chrome border inset),
                // NOT its 100x80 declaring parent.
                let placement = rect(&format!("{id_prefix}/placement"));
                let small = rect("root/small");
                let overlay = rect("root/small/ov");
                assert_eq!(small.size.width.as_f32(), 100.0);
                assert_eq!(small.size.height.as_f32(), 80.0);
                let eps = 0.01;
                assert!(
                    (overlay.size.width.as_f32() - (placement.size.width.as_f32() - 2.0)).abs()
                        < eps,
                    "overlay must cover the full placement width: {overlay:?} vs {placement:?}"
                );
                assert!(
                    (overlay.size.height.as_f32() - (placement.size.height.as_f32() - 2.0)).abs()
                        < eps,
                    "overlay must cover the full placement height: {overlay:?} vs {placement:?}"
                );
                assert!(
                    (overlay.origin.x.as_f32() - (placement.origin.x.as_f32() + 1.0)).abs() < eps
                        && (overlay.origin.y.as_f32() - (placement.origin.y.as_f32() + 1.0)).abs()
                            < eps,
                    "overlay must origin at the placement content area: {overlay:?} vs {placement:?}"
                );

                // Paint last: the scrim's background quad paints after
                // every non-overlay content entry (the placement chrome
                // hairline is editor chrome, excluded), and the
                // overlay's own child paints above the scrim.
                let order = probe.paint_order.borrow().clone();
                let overlay_idx = order
                    .iter()
                    .position(|(p, ph)| p == "root/small/ov" && *ph == PaintPhase::BoxBackground)
                    .expect("the overlay scrim paints");
                let placement_path = format!("{id_prefix}/placement");
                for (i, (p, _)) in order.iter().enumerate() {
                    let is_overlay_subtree =
                        p == "root/small/ov" || p.starts_with("root/small/ov/");
                    if !is_overlay_subtree && p != &placement_path {
                        assert!(
                            i < overlay_idx,
                            "non-overlay content {p} must paint before the scrim: {order:?}"
                        );
                    }
                }
                let child_idx = order
                    .iter()
                    .position(|(p, ph)| {
                        p == "root/small/ov/box" && *ph == PaintPhase::BoxBackground
                    })
                    .expect("the overlay child paints");
                assert!(
                    child_idx > overlay_idx,
                    "children paint above the scrim: {order:?}"
                );
            })
            .unwrap();
        }

        /// Issue #36: an image leaf paints through `Window::paint_image`
        /// with the object-fit geometry resolved against the laid-out
        /// bounds. `contain` letterboxes and centers; `cover` overflows
        /// and the crop clip stays the box; the paint scales with the
        /// zoom while the logical layout stays put.
        #[gpui_kit::test]
        async fn image_paints_with_fit_geometry_at_every_zoom(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            let loaded = test_loaded_image();
            let probe = Rc::new(Probe::default());
            let mut box_style = base_style();
            box_style.display = Display::Flex;
            box_style.flex_direction = FlexDirection::Column;
            box_style.size = size(Length::from(px(8.0)), Length::from(px(8.0)));
            let image_child = |path: &str, fit: crate::primitives::ObjectFit| {
                let mut style = base_style();
                style.size = size(Length::from(px(8.0)), Length::from(px(8.0)));
                ProtoNode::Image(ProtoImage {
                    path: path.into(),
                    style,
                    image: loaded.render.clone(),
                    image_size: loaded.size,
                    source: (0.0, 0.0, 4.0, 2.0),
                    fit,
                    position: None,
                    radius: 0.0,
                })
            };
            let tree = ProtoNode::Box(ProtoBox {
                path: "root".into(),
                style: box_style,
                background: None,
                border: None,
                radius: 0.0,
                shadows: Vec::new(),
                clip_children: true,
                scroll: None,
                children: vec![
                    image_child("root/contain", crate::primitives::ObjectFit::Contain),
                    image_child("root/cover", crate::primitives::ObjectFit::Cover),
                ],
            });
            let (handle, view) = open_host_tree(cx, 1.0, probe.clone(), tree).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let painted = probe.painted_images.borrow().clone();
                assert_eq!(painted.len(), 2, "both images paint");
                let contain = painted
                    .iter()
                    .find(|p| p.path == "root/contain")
                    .expect("contain image paint");
                let cover = painted
                    .iter()
                    .find(|p| p.path == "root/cover")
                    .expect("cover image paint");
                // contain 4x2 into 8x8 at scale 1: dest (0,2,8,4); the
                // source is the full image, so image_bounds == dest and
                // the clip excludes the letterbox.
                assert_eq!(contain.bounds.size, size(px(8.0), px(8.0)));
                assert_eq!(
                    contain.image_bounds.origin - contain.bounds.origin,
                    point(px(0.0), px(2.0))
                );
                assert_eq!(contain.image_bounds.size, size(px(8.0), px(4.0)));
                assert_eq!(contain.clip, contain.image_bounds);
                // cover 4x2 into 8x8: dest (-4,0,16,8); the full image
                // overflows horizontally and the clip stays the box.
                assert_eq!(
                    cover.image_bounds.origin - cover.bounds.origin,
                    point(px(-4.0), px(0.0))
                );
                assert_eq!(cover.image_bounds.size, size(px(16.0), px(8.0)));
                assert_eq!(cover.clip, cover.bounds);

                // Zoom-only change: the logical layout is unchanged, the
                // paint geometry scales by the zoom.
                view.update(cx, |v, cx| {
                    v.canvas.set_scale(2.0);
                    cx.notify();
                });
                window.render_frame(cx);
                let painted = probe.painted_images.borrow().clone();
                assert_eq!(painted.len(), 2);
                let contain = painted
                    .iter()
                    .find(|p| p.path == "root/contain")
                    .expect("contain image paint");
                assert_eq!(contain.bounds.size, size(px(16.0), px(16.0)));
                assert_eq!(
                    contain.image_bounds.origin - contain.bounds.origin,
                    point(px(0.0), px(4.0))
                );
                assert_eq!(contain.image_bounds.size, size(px(16.0), px(8.0)));
                let logical = probe.logical_rects.borrow().clone();
                let pic_logical = logical
                    .iter()
                    .find(|(p, _)| p == "root/contain")
                    .expect("image logical rect")
                    .1;
                assert_eq!(
                    pic_logical.size,
                    size(px(8.0), px(8.0)),
                    "logical layout is zoom-invariant"
                );
            })
            .unwrap();
        }

        /// The image project of the full-path window test: one resolvable
        /// image (`stripe.png` in the assets root) and one missing src.
        fn write_image_project(dir: &std::path::Path) {
            fn write(dir: &std::path::Path, name: &str, content: &str) {
                std::fs::write(dir.join(name), content).unwrap();
            }
            std::fs::create_dir_all(dir.join("assets")).unwrap();
            std::fs::write(
                dir.join("assets/stripe.png"),
                super::super::super::image_asset::TEST_PNG_BYTES,
            )
            .unwrap();
            write(
                dir,
                "project.json",
                r##"{
  "Project": {
    "schema_version": "1.0.0",
    "meta": {
      "id": "cc-image",
      "name": "CC Image",
      "author": "test",
      "created": "2026-01-01",
      "updated": "2026-01-01"
    },
    "defaults": { "theme": "brand", "mode": "light" },
    "boards": ["board.json"],
    "frames": ["img.frame.json"],
    "themes": ["brand.theme.json"],
    "assets_root": "assets"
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
          "on-surface": { "$value": "#1a1a1a" }
        }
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
    "meta": { "id": "main", "title": "Main" },
    "parent": { "project": "cc-image" },
    "layout": "absolute",
    "frames": [
      { "id": "p1", "frame": "img.frame.json", "position": { "x": 0, "y": 0 } }
    ]
  }
}"##,
            );
            write(
                dir,
                "img.frame.json",
                r##"{
  "Frame": {
    "id": "img",
    "theme": { "name": "brand", "mode": "light" },
    "viewport": { "width": 100, "height": 100 },
    "root": {
      "id": "root",
      "type": "page",
      "props": { "page": { "layout": "column" } },
      "children": [
        {
          "id": "pic",
          "type": "image",
          "props": { "image": {
            "src": "stripe.png",
            "fit": "contain",
            "width": { "mode": "fixed", "value": 8 },
            "height": { "mode": "fixed", "value": 8 }
          } }
        },
        {
          "id": "missing",
          "type": "image",
          "props": { "image": {
            "src": "nope.png",
            "width": { "mode": "fixed", "value": 8 },
            "height": { "mode": "fixed", "value": 8 }
          } }
        }
      ]
    }
  }
}"##,
            );
        }

        /// Issue #36, full path: a project loaded from a directory paints
        /// its resolvable image nodes from the assets root (plan →
        /// convert → paint through `prototype_content`), and an
        /// unresolvable src keeps the identified placeholder instead.
        #[gpui_kit::test]
        async fn prototype_content_paints_images_from_the_assets_root(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt as _;
            let tmp = std::env::temp_dir().join(format!("proto-cc-image-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            write_image_project(&tmp);
            let project = load_project_dir(&tmp);
            let board = board_of(&project, "board.json");
            let rects =
                super::super::super::board_canvas::placement_rects(&project.workspace, board);
            let colors = gpui_kit::component::ColorTokens::light();
            let probe = Rc::new(Probe::default());
            let canvas = with_test_registry("board.json", |scrolls| {
                prototype_content(
                    &project,
                    board,
                    "board.json",
                    &rects,
                    1.0,
                    1000.0,
                    1000.0,
                    3,
                    &colors,
                    scrolls,
                    None,
                )
            })
            .with_probe(probe.clone());
            let (handle, _view) = open_host_canvas(cx, canvas).await;
            cx.update_window(handle, |_view, window, cx| {
                window.render_frame(cx);
                let painted = probe.painted_images.borrow().clone();
                assert_eq!(
                    painted.len(),
                    1,
                    "only the resolvable image paints: {painted:?}"
                );
                assert_eq!(painted[0].path, "root/pic");
                // contain 4x2 into the fixed 8x8 box: letterboxed dest.
                assert_eq!(painted[0].bounds.size, size(px(8.0), px(8.0)));
                assert_eq!(painted[0].image_bounds.size, size(px(8.0), px(4.0)));
                // The missing src converted to an identified placeholder
                // (a box paint), never an image paint. Placeholder paths
                // are the namespaced element ids, which end with the
                // length-prefixed node path.
                let order = probe.paint_order.borrow().clone();
                assert!(
                    order
                        .iter()
                        .any(|(p, ph)| p.ends_with("root/missing")
                            && *ph == PaintPhase::BoxBackground),
                    "the missing src paints its placeholder: {order:?}"
                );
                assert!(
                    !painted.iter().any(|p| p.path == "root/missing"),
                    "the missing src must not paint an image"
                );
            })
            .unwrap();
            let _ = std::fs::remove_dir_all(&tmp);
        }

        /// Host view for the issue #78 frame-time measurement harness
        /// (`frame_time_zoom_and_pan_sweeps`). It drives the REAL
        /// production entry function `prototype_content_with_cache`
        /// every frame in cached build mode, or the uncached test entry
        /// `prototype_content` in uncached build mode — the #74
        /// before/after with no production toggle — inside
        /// [`OffsetScrollHostView`]-style app chrome (top bar + left
        /// panel + a tracked scroll viewport at (24, 140), 776x460 in
        /// the 800x600 test window). Comparability: content, viewport
        /// and node-culling cull window match the #59/#61 sweep tests
        /// (same catalog, same chrome, same scroll-handle pan); they do
        /// NOT match the #74 sweep test — [`ConvertCacheHostView`]
        /// returns the bare canvas at (0, 0) in the full 800x600 window
        /// with no chrome and pans by shifting placement rects — so #74
        /// build-phase numbers are comparable in kind (same entry
        /// functions, same caches) but not in absolute magnitude.
        /// Simplifications vs the production hook (same as
        /// [`ConvertCacheHostView`]): `culling_viewport` is `None`
        /// (placement-level culling off; node-level culling is toggled
        /// per phase through `node_culling`), `player` is `None`, and
        /// the retained state is borrowed as direct fields. Pan is the
        /// tracked scroll handle's offset, applied by the test between
        /// frames: production scrolling is likewise the track_scroll
        /// container, but there mod.rs `render_offset` ALSO feeds the
        /// placement-level `culling_viewport` (and offset
        /// initialization); this host decouples pan from
        /// placement-level culling (`culling_viewport` is `None`), so
        /// pan sweeps rebuild ALL placements every frame where
        /// production would placement-cull offscreen ones, and pan
        /// affects only the node-level cull window here.
        ///
        /// `render` times its content-construction region (board
        /// lookup, `placement_rects`, `ScrollRegistry` construction,
        /// the build call) into the probe — it runs inside the view
        /// render, before the canvas element's own phases, so it is
        /// timed here (zero production footprint) and opens one
        /// frame-time entry per frame, which the [`CustomCanvas`]
        /// Element methods then fill in at their exit. NOTE on the
        /// uncached build mode: `prototype_content` also builds each
        /// canvas with a STANDALONE shaping cache, so uncached frames
        /// re-plan/re-convert (pre-#74) AND re-shape at every prepaint
        /// shaping site that runs (pre-#61) — but TWO mechanisms
        /// suppress the re-shaping, in BOTH build modes: (a) the keyed
        /// measured-layout cache is window-owned and keeps layout nodes
        /// alive across frames (gpui-0.3.0 taffy.rs `LayoutCache`;
        /// frame-end `clear()` evicts only UNREQUESTED nodes), so a
        /// matching `TextKey` reuses the previous measurement without
        /// running the measure closure — and the closure only executes
        /// inside `compute_layout`, i.e. within
        /// `CustomCanvas::prepaint`, never in `request_layout` (which
        /// merely registers/updates measure contexts); (b) node culling
        /// (ON in the culling-ON phases) prunes text sites before they
        /// prepaint and shape. Observed on this host: uncached with
        /// culling ON re-shapes only ~11-27 shape_text calls/frame
        /// (visible sites only), NOT every text site; the pre-#61
        /// regime is exposed only with culling OFF (the uncached +
        /// culling-OFF phase), where every prepainted site misses the
        /// fresh per-frame cache. The phase breakdown separates the two
        /// issues: #74 shows in `build`, #61 in `prepaint`.
        struct FrameTimeHostView {
            project: LoadedProject,
            board_path: String,
            generation: u64,
            content_revision: u64,
            scale: f32,
            colors: ColorTokens,
            plan_cache: FramePlanCache,
            scroll_entries: std::collections::HashMap<String, FrameScrollEntry>,
            owner_counter: Rc<Cell<u64>>,
            shaping_cache: Rc<RefCell<ShapingCache>>,
            scroll_handle: ScrollHandle,
            probe: Rc<Probe>,
            /// Issue #59 node-level culling switch, applied to the
            /// freshly built canvas on every render (the element is
            /// rebuilt each frame).
            node_culling: bool,
            /// Build mode: `true` drives the cached production entry
            /// (`prototype_content_with_cache`, issues #58/#74), `false`
            /// the uncached test entry (`prototype_content`).
            cached_build: bool,
        }

        impl gpui_kit::Render for FrameTimeHostView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                use gpui_kit::{
                    InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
                    Styled as _,
                };
                // Issue #78: time the build call into the probe. The
                // clock read is guarded by the record flag (this host is
                // test-only and always holds a probe).
                let build_start = self.probe.record_frame_times.get().then(Instant::now);
                let board = board_of(&self.project, &self.board_path);
                let rects = super::super::super::board_canvas::placement_rects(
                    &self.project.workspace,
                    board,
                );
                let mut registry = ScrollRegistry {
                    entries: &mut self.scroll_entries,
                    board_path: &self.board_path,
                    owner_counter: self.owner_counter.clone(),
                };
                let mut canvas = if self.cached_build {
                    prototype_content_with_cache(
                        &self.project,
                        board,
                        &self.board_path,
                        &rects,
                        None,
                        self.scale,
                        4000.0,
                        4000.0,
                        self.generation,
                        &self.colors,
                        &mut registry,
                        None,
                        &mut self.plan_cache,
                        self.content_revision,
                        &self.shaping_cache,
                    )
                } else {
                    prototype_content(
                        &self.project,
                        board,
                        &self.board_path,
                        &rects,
                        self.scale,
                        4000.0,
                        4000.0,
                        self.generation,
                        &self.colors,
                        &mut registry,
                        None,
                    )
                };
                if let Some(start) = build_start {
                    // Opens this frame's entry; the element methods fill
                    // in the remaining phases at their exit.
                    self.probe.begin_frame_time(start.elapsed());
                }
                canvas.set_node_culling(self.node_culling);
                let canvas = canvas.with_probe(self.probe.clone());
                gpui_kit::div()
                    .flex()
                    .flex_col()
                    .size_full()
                    // Top app chrome bar: the scroll viewport starts at
                    // y = 140, like the production tab bar + toolbar.
                    .child(gpui_kit::div().h(px(140.0)))
                    .child(
                        gpui_kit::div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            // Left app chrome panel: the scroll viewport
                            // starts at x = 24.
                            .child(gpui_kit::div().w(px(24.0)))
                            .child(
                                gpui_kit::div()
                                    .id("board-scroll")
                                    .flex_1()
                                    .overflow_scroll()
                                    .track_scroll(&self.scroll_handle)
                                    .child(canvas),
                            ),
                    )
            }
        }

        /// Open a test window hosting [`FrameTimeHostView`] over
        /// `examples/component_catalog_proto`; returns the window, the
        /// view and the board scroll handle (pan is applied through it).
        async fn open_frame_time_host(
            cx: &mut gpui_kit::TestAppContext,
            project: LoadedProject,
            probe: Rc<Probe>,
        ) -> (
            gpui_kit::AnyWindowHandle,
            gpui_kit::Entity<FrameTimeHostView>,
            ScrollHandle,
        ) {
            cx.update(gpui_kit::init);
            let scroll_handle = ScrollHandle::new();
            let host_handle = scroll_handle.clone();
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
                            cx.new(|_cx| FrameTimeHostView {
                                project,
                                board_path: "catalog.board.json".to_string(),
                                generation: 7,
                                content_revision: 11,
                                scale: 1.0,
                                colors: ColorTokens::light(),
                                plan_cache: FramePlanCache::new(),
                                scroll_entries: std::collections::HashMap::new(),
                                owner_counter: Rc::new(Cell::new(0)),
                                shaping_cache: Rc::new(RefCell::new(ShapingCache::new())),
                                scroll_handle: host_handle.clone(),
                                probe,
                                node_culling: true,
                                cached_build: true,
                            })
                        },
                    )
                })
                .await
                .expect("open test window");
            (handle.into(), view, scroll_handle)
        }

        /// Issue #78 frame-time measurement harness: per-frame
        /// WALL-CLOCK times on scripted zoom/pan sweeps over
        /// `examples/component_catalog_proto`, with a phase breakdown
        /// (build / request_layout / prepaint / paint / total, plus the
        /// compute_layout sub-split of prepaint since issue #76)
        /// recorded
        /// through the Probe's `frame_times`. All prior perf work
        /// (#58-#62, #74) is evidenced by call counters; this harness is
        /// the wall-clock correlate, feeding #76/#77.
        ///
        /// Methodology (before/after): per camera state, WARMUP_FRAMES
        /// warmup frames run with recording OFF and are excluded (cold
        /// caches, first-touch diagnostics logging, allocator warmup),
        /// then MEASURED_FRAMES frames are timed around
        /// `window.render_frame` (total) with the phase breakdown read
        /// from the probe. The MEDIAN over the N frames is the primary
        /// statistic (robust to outlier frames on a shared machine),
        /// reported with min/p90/max of the total. Absolute milliseconds
        /// are machine-dependent (the test platform window's scale factor
        /// is 2.0); only comparisons between phases of the same run are
        /// meaningful, and the assertions are contractual only — never
        /// absolute ms (CI flakiness).
        ///
        /// Fidelity limitation (verified against gpui-kit 1.0.0
        /// `TestWindowExt::render_frame`, which is `Window::refresh` +
        /// `Window::draw` + element-arena clear; gpui-0.3.0 window.rs
        /// `draw`/`draw_roots`): a render_frame is a SYNCHRONOUS FULL
        /// CPU-SIDE FRAME — view render (build), layout request,
        /// compute_layout, prepaint, and paint emission into the scene —
        /// but the headless test window never submits the scene to a
        /// renderer: GPU rasterization, compositing and present are NOT
        /// included, and glyph atlas rasterization happens at present
        /// time, not in the measured paint phase. `total - (build +
        /// request_layout + prepaint + paint)` is reported as a derived
        /// "other" bucket (GPUI-internal outer-tree layout of the host
        /// chrome, hit-testing, scene finalization, arena clear).
        ///
        /// Demonstrations (the before/after record for the issues):
        /// (a) #59 node culling — culling ON vs OFF medians per camera
        /// state (phase A vs B in cached mode, C vs D in uncached
        /// mode); (b) #74 conversion cache — cached vs uncached
        /// build-phase medians on warm frames (A vs C at culling ON,
        /// B vs D at culling OFF), plus the cold revision-bump frame
        /// (it must re-plan/re-convert every visible placement once,
        /// so its build phase should approximate the uncached median —
        /// the per-frame cost every frame carried before #74);
        /// (c) #61 shaping cache — per-frame shape_count deltas
        /// alongside the phase medians across build modes. READ WITH
        /// TWO SUPPRESSING MECHANISMS IN MIND (verified in source; see
        /// the [`FrameTimeHostView`] doc): the window-owned keyed
        /// measured-layout cache reuses text measurements across frames
        /// in BOTH build modes (measure closures do not re-run), and
        /// node culling prunes text sites before they shape. So the
        /// culling-ON comparison (A vs C) shows only the visible-site
        /// re-shaping (~11-27 shape_text calls/frame uncached); the
        /// full pre-#61 re-shaping regime is exposed only at culling
        /// OFF — the clean #61 comparison is B vs D (same culling OFF,
        /// differing only in build mode/shaping cache). Observed on the
        /// dev machine (debug build, scale factor 2.0): 476 vs 0
        /// shape_text calls/frame at steady, prepaint 7.04 vs 4.60 ms —
        /// a ~2.4 ms/frame wall-clock correlate at full exposure. This
        /// is a wall-clock CORRELATE of the counter evidence, not a
        /// reproduction of the 1018-call regime.
        ///
        /// Reading the numbers — limitations: phase medians are
        /// reported side by side and do NOT sum to the total median
        /// (medians are not additive); the phases run as ONE ORDERED
        /// sequence (A, cold frame, B, C, D) in a single window, so
        /// small cross-phase deltas carry ordered-run drift (identical-
        /// work build medians drift ~0.1 ms between phases) — only
        /// large contractual gaps are asserted; `frame_times` grows by
        /// one entry per recorded frame (cleared per camera state
        /// today, unbounded within a state); the cold revision-bump
        /// frame is n=1 — directionally robust, not a statistic.
        #[gpui_kit::test]
        async fn frame_time_zoom_and_pan_sweeps(cx: &mut gpui_kit::TestAppContext) {
            use gpui_kit::test::TestWindowExt as _;
            /// Warmup frames per camera state, excluded from the
            /// statistics (recording is OFF during them).
            const WARMUP_FRAMES: usize = 5;
            /// Timed frames per camera state; the median over these is
            /// the primary statistic.
            const MEASURED_FRAMES: usize = 30;

            /// Per-camera-state summary statistics, in microseconds
            /// (shape_text calls as a count).
            struct StateSummary {
                label: String,
                build_med: u128,
                request_layout_med: u128,
                prepaint_med: u128,
                compute_layout_med: u128,
                paint_med: u128,
                other_med: u128,
                total_med: u128,
                total_min: u128,
                total_p90: u128,
                total_max: u128,
                shape_med: u128,
            }

            let project = example_project("component_catalog_proto");
            let probe = Rc::new(Probe::default());
            let (handle, view, scroll_handle) =
                open_frame_time_host(cx, project, probe.clone()).await;
            cx.update_window(handle, |_view, window, cx| {
                // One measured frame: total timed around render_frame,
                // the phase breakdown copied out of the probe (borrows
                // dropped immediately — never held across frames), plus
                // the shape_text delta for the #61 correlate. Also
                // returns how many frame entries the frame opened
                // (pinned to exactly 1 by the callers).
                let measure_frame = |window: &mut Window, cx: &mut gpui_kit::App| {
                    let shape_before = probe.shape_count.get();
                    let entries_before = probe.frame_times.borrow().len();
                    let total_start = Instant::now();
                    window.render_frame(cx);
                    let total = total_start.elapsed();
                    let shape_delta = probe.shape_count.get() - shape_before;
                    let mut times = probe.frame_times.borrow_mut();
                    let opened = times.len() - entries_before;
                    let entry = times.last_mut().expect("one frame entry per frame");
                    entry.total = total;
                    ((*entry), shape_delta, opened)
                };
                // Run one camera state: WARMUP_FRAMES unrecorded warmup
                // frames, then MEASURED_FRAMES recorded frames.
                let run_state = |window: &mut Window, cx: &mut gpui_kit::App| {
                    probe.record_frame_times.set(false);
                    for _ in 0..WARMUP_FRAMES {
                        window.render_frame(cx);
                    }
                    probe.frame_times.borrow_mut().clear();
                    probe.record_frame_times.set(true);
                    let mut samples = Vec::with_capacity(MEASURED_FRAMES);
                    let mut shape_deltas = Vec::with_capacity(MEASURED_FRAMES);
                    for _ in 0..MEASURED_FRAMES {
                        let (sample, shape_delta, opened) = measure_frame(window, cx);
                        assert_eq!(opened, 1, "exactly one frame entry per render_frame");
                        samples.push(sample);
                        shape_deltas.push(shape_delta);
                    }
                    probe.record_frame_times.set(false);
                    (samples, shape_deltas)
                };
                // Aggregate one state's samples into report numbers.
                let summarize = |label: String,
                                 samples: &[FramePhaseTimes],
                                 shape_deltas: &[usize]|
                 -> StateSummary {
                    let phase_us = |f: fn(&FramePhaseTimes) -> Duration| -> Vec<u128> {
                        samples.iter().map(|s| f(s).as_micros()).collect()
                    };
                    let totals = phase_us(|s| s.total);
                    // Derived "other" bucket: total minus the sum of the
                    // instrumented phases (GPUI-internal work outside
                    // the canvas element and the build call). The
                    // compute_layout sub-split of prepaint is NOT added
                    // here — prepaint already contains it.
                    let others: Vec<u128> = samples
                        .iter()
                        .map(|s| {
                            let phases = s.build.as_micros()
                                + s.request_layout.as_micros()
                                + s.prepaint.as_micros()
                                + s.paint.as_micros();
                            s.total.as_micros().saturating_sub(phases)
                        })
                        .collect();
                    let shape_us: Vec<u128> = shape_deltas.iter().map(|d| *d as u128).collect();
                    StateSummary {
                        label,
                        build_med: median_us(&phase_us(|s| s.build)),
                        request_layout_med: median_us(&phase_us(|s| s.request_layout)),
                        prepaint_med: median_us(&phase_us(|s| s.prepaint)),
                        compute_layout_med: median_us(&phase_us(|s| s.compute_layout)),
                        paint_med: median_us(&phase_us(|s| s.paint)),
                        other_med: median_us(&others),
                        total_med: median_us(&totals),
                        total_min: percentile_us(&totals, 0.0),
                        total_p90: percentile_us(&totals, 0.9),
                        total_max: percentile_us(&totals, 1.0),
                        shape_med: median_us(&shape_us),
                    }
                };
                // One paste-able house-style line per camera state.
                let report = |s: &StateSummary| {
                    eprintln!(
                        "issue #78 frame-time measurement (component_catalog_proto): {}: \
                         median total = {} ms [min {} / p90 {} / max {}], median build = {} ms, \
                         request_layout = {} ms, prepaint = {} ms (of which compute_layout = {} ms), \
                         paint = {} ms, \
                         other (derived) = {} ms, median shape_text calls/frame = {}",
                        s.label,
                        ms(s.total_med),
                        ms(s.total_min),
                        ms(s.total_p90),
                        ms(s.total_max),
                        ms(s.build_med),
                        ms(s.request_layout_med),
                        ms(s.prepaint_med),
                        ms(s.compute_layout_med),
                        ms(s.paint_med),
                        ms(s.other_med),
                        s.shape_med,
                    );
                };
                // Run the full camera sweep (steady + zoom steps + pan
                // steps) for the CURRENT view configuration, reporting
                // one line per camera state.
                let run_sweep = |window: &mut Window,
                                 cx: &mut gpui_kit::App,
                                 config_label: &str|
                 -> Vec<StateSummary> {
                    let mut summaries = Vec::new();
                    let mut run_camera =
                        |label: String, window: &mut Window, cx: &mut gpui_kit::App| {
                            let (samples, shape_deltas) = run_state(window, cx);
                            let summary = summarize(label, &samples, &shape_deltas);
                            report(&summary);
                            summaries.push(summary);
                        };
                    // Steady state: scale 1.0, scroll offset (0, 0).
                    view.update(cx, |v, cx| {
                        v.scale = 1.0;
                        cx.notify();
                    });
                    scroll_handle.set_offset(point(px(0.0), px(0.0)));
                    run_camera(format!("{config_label} steady"), window, cx);
                    // Zoom sweep: 10 steps of +0.05 from 1.0.
                    for step in 1..=10u32 {
                        let zoom = 1.0 + step as f32 * 0.05;
                        view.update(cx, |v, cx| {
                            v.scale = zoom;
                            cx.notify();
                        });
                        run_camera(format!("{config_label} zoom {zoom:.2}"), window, cx);
                    }
                    // Pan sweep: 10 steps of (-40, -30) px through the
                    // tracked scroll handle (production's render_offset).
                    view.update(cx, |v, cx| {
                        v.scale = 1.0;
                        cx.notify();
                    });
                    for step in 1..=10u32 {
                        scroll_handle
                            .set_offset(point(px(-40.0 * step as f32), px(-30.0 * step as f32)));
                        run_camera(
                            format!("{config_label} pan (-{}, -{})", 40 * step, 30 * step),
                            window,
                            cx,
                        );
                    }
                    scroll_handle.set_offset(point(px(0.0), px(0.0)));
                    summaries
                };

                // Phase A: culling ON, cached build — the production
                // "after" state for #59/#74/#61.
                view.update(cx, |v, cx| {
                    v.node_culling = true;
                    v.cached_build = true;
                    cx.notify();
                });
                let phase_a = run_sweep(window, cx, "culling ON, cached build");

                // Pin that node culling actually ENGAGED in phase A —
                // a no-op set_node_culling must not pass the ON vs OFF
                // assertions trivially. run_sweep leaves the camera at
                // steady (scale 1.0, offset (0,0)); the culled_nodes
                // counter is not gated by the record flag.
                let culled_before = probe.culled_nodes.get();
                window.render_frame(cx);
                assert!(
                    probe.culled_nodes.get() - culled_before > 0,
                    "node culling must engage in phase A (culled_nodes delta > 0)"
                );

                // (b) cold revision-bump frame: with the plan/conversion
                // cache warm, bumping content_revision invalidates it,
                // so this frame re-plans and re-converts every visible
                // placement exactly once — its build phase should
                // approximate the uncached warm-frame build median
                // (phase C steady).
                view.update(cx, |v, cx| {
                    v.content_revision += 1;
                    cx.notify();
                });
                probe.frame_times.borrow_mut().clear();
                probe.record_frame_times.set(true);
                let (cold_sample, cold_shape_delta, cold_opened) = measure_frame(window, cx);
                probe.record_frame_times.set(false);
                assert_eq!(cold_opened, 1, "one frame entry for the cold frame");
                eprintln!(
                    "issue #78 frame-time measurement (component_catalog_proto): \
                     cold revision-bump frame (cached build, steady camera): total = {} ms, \
                     build = {} ms, request_layout = {} ms, prepaint = {} ms, paint = {} ms, \
                     shape_text calls = {cold_shape_delta}",
                    ms(cold_sample.total.as_micros()),
                    ms(cold_sample.build.as_micros()),
                    ms(cold_sample.request_layout.as_micros()),
                    ms(cold_sample.prepaint.as_micros()),
                    ms(cold_sample.paint.as_micros()),
                );

                // Phase B: culling OFF, cached build — the #59 "before".
                view.update(cx, |v, cx| {
                    v.node_culling = false;
                    cx.notify();
                });
                let phase_b = run_sweep(window, cx, "culling OFF, cached build");

                // Phase C: culling ON, uncached build — the #74
                // "before" (every frame re-plans/re-converts), with the
                // #61 re-shaping suppressed to visible sites only (see
                // the [`FrameTimeHostView`] doc's two suppressing
                // mechanisms).
                view.update(cx, |v, cx| {
                    v.node_culling = true;
                    v.cached_build = false;
                    cx.notify();
                });
                let phase_c = run_sweep(window, cx, "culling ON, uncached build");

                // Phase D: culling OFF, uncached build — exposes the
                // full pre-#61 re-shaping regime with no culling
                // suppression (every prepainted text site misses the
                // fresh per-frame shaping cache). The clean #61
                // comparison is B vs D: same culling OFF, differing
                // only in build mode/shaping cache.
                view.update(cx, |v, cx| {
                    v.node_culling = false;
                    cx.notify();
                });
                let phase_d = run_sweep(window, cx, "culling OFF, uncached build");

                // Contractual assertions only — never absolute ms (CI
                // flakiness); absolute numbers are machine-dependent.
                // Steady-state only: per-state medians on the heavy
                // culling-OFF frames carry outlier noise (max ~45 ms
                // observed on one pan state), which could flip close
                // per-state comparisons; the steady margins are large.
                let a_steady = &phase_a[0];
                let b_steady = &phase_b[0];
                let c_steady = &phase_c[0];
                let d_steady = &phase_d[0];
                // (a) #59: culling only REMOVES work — the ON medians
                // are strictly below the OFF medians at the same camera
                // state (strict because the culled_nodes>0 pin above
                // guarantees culling engaged and removed real work).
                assert!(
                    a_steady.total_med < b_steady.total_med,
                    "culling ON total median must be strictly below OFF: {} vs {} ms",
                    ms(a_steady.total_med),
                    ms(b_steady.total_med)
                );
                assert!(
                    a_steady.prepaint_med < b_steady.prepaint_med,
                    "culling ON prepaint median must be strictly below OFF: {} vs {} ms",
                    ms(a_steady.prepaint_med),
                    ms(b_steady.prepaint_med)
                );
                assert!(
                    a_steady.paint_med < b_steady.paint_med,
                    "culling ON paint median must be strictly below OFF: {} vs {} ms",
                    ms(a_steady.paint_med),
                    ms(b_steady.paint_med)
                );
                // (b) #74: warm cached frames skip the per-frame
                // re-plan/re-convert the uncached build pays every frame.
                assert!(
                    a_steady.build_med < c_steady.build_med,
                    "cached build median must be below uncached: {} vs {} ms",
                    ms(a_steady.build_med),
                    ms(c_steady.build_med)
                );
                // The cold revision-bump frame re-does the conversion
                // work the warm cached frames skip.
                assert!(
                    cold_sample.build.as_micros() > a_steady.build_med,
                    "cold revision-bump build must exceed the warm cached median: {} vs {} ms",
                    ms(cold_sample.build.as_micros()),
                    ms(a_steady.build_med)
                );
                // (c) #61 correlate: warm cached frames perform zero
                // shape_text calls in BOTH culling modes (pinned by the
                // #61 counter test); uncached frames re-shape every
                // frame, and culling OFF exposes strictly more text
                // sites to the fresh per-frame cache than culling ON.
                assert_eq!(
                    a_steady.shape_med, 0,
                    "warm cached frames must not re-shape (culling ON)"
                );
                assert_eq!(
                    b_steady.shape_med, 0,
                    "warm cached frames must not re-shape (culling OFF)"
                );
                assert!(
                    c_steady.shape_med > 0,
                    "uncached frames must re-shape every frame (standalone per-frame cache)"
                );
                assert!(
                    d_steady.shape_med > c_steady.shape_med,
                    "culling OFF must expose more re-shaping than culling ON in uncached mode: {} vs {} calls/frame",
                    d_steady.shape_med,
                    c_steady.shape_med
                );
                // Culling OFF does strictly more prepaint/paint work in
                // uncached mode too (same only-removes-work contract).
                assert!(
                    d_steady.prepaint_med > c_steady.prepaint_med,
                    "uncached culling-OFF prepaint median must exceed culling-ON: {} vs {} ms",
                    ms(d_steady.prepaint_med),
                    ms(c_steady.prepaint_med)
                );
                assert!(
                    d_steady.paint_med > c_steady.paint_med,
                    "uncached culling-OFF paint median must exceed culling-ON: {} vs {} ms",
                    ms(d_steady.paint_med),
                    ms(c_steady.paint_med)
                );
            })
            .unwrap();
        }
    }
}
