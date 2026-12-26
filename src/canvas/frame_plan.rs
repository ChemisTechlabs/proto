//! Wave 9: structural rendering of one frame placement — PLAN half.
//!
//! This module holds every decision the renderer makes before any GPUI
//! element is built: the pure geometry/style mapping helpers, the plan
//! types, the planner ([`plan_frame`]), the stable element-id helpers and
//! the view-owned inner scroll registry ([`FrameScrollEntry`],
//! [`ScrollRegistry`]). Since canvas-engine migration phase 3 (final) a
//! single engine consumes these items: the application-rendered paint
//! engine (`custom_canvas`, compiled under the plain `gui` feature); the
//! legacy native Div emitter (`frame_render`) is deleted.
//!
//! Consumes the Wave 8 foundation — static evaluation ([`super::eval`],
//! [`super::eval_nodes`]), token/style presentation
//! ([`super::presentation`]) and structured diagnostics
//! ([`super::diagnostics`]) — and plans the frame root inside each board
//! placement as real structural content: `page`/`container` boxes with
//! row/column/grid/stack layout, fixed/fill/hug sizing, min/max sizes,
//! gap/padding/margin, align/justify, stack anchor/offset, explicit grid
//! child placement (`span`, docs/ir-primitives.md "Grid child placement"),
//! and none/vertical/horizontal/both scrolling with clipping and resolved
//! `style.scrollbar` presentation; `text` leaves with real content and
//! resolved paint. Every IR geometry/metric (sizes, spacing, offsets,
//! border widths, radii, shadows, font sizes, scrollbar metrics) is scaled
//! by the canvas zoom; app chrome and the global theme font size are not
//! touched.
//!
//! # Architecture: plan, then render
//!
//! The renderer is split in two so every decision is unit-testable without
//! a window:
//!
//! - **Plan** (this module, [`plan_frame`]): a pure walk of the node tree
//!   producing a [`NodePlan`] tree. Repeats expand through
//!   [`EvalContext::expand_repeat`] with the documented caller contract
//!   (`node.repeat.is_none()` means render once; the typed, escaped repeat
//!   paths from Wave 8 key every instance). Visibility, the resolved style
//!   cascade, layout props (evaluated through `Prop` refs and `$` tokens)
//!   and every fallback decision land in the plan, scaled by the zoom.
//! - **Render** (`custom_canvas`): the application-rendered paint engine
//!   converts the plan into its own logical tree and paints it through
//!   GPUI paint APIs. It holds no planning decisions. (The wave-9 thin
//!   Div emitter that mapped plans onto `div()`/`Label` elements was
//!   deleted in migration phase 3.)
//!
//! # Fallback policy
//!
//! Unsupported or unresolved input never panics and never silently turns
//! supported structural content into a rect-only label:
//!
//! - `image` leaves (issue #36) resolve `src` against the project's
//!   assets root and paint the decoded PNG/JPEG with the declared
//!   fit/crop/position ([`plan_image`]); an unresolvable, missing,
//!   unsupported-format or undecodable source keeps an identified
//!   placeholder and records the matching image diagnostic;
//!   `overlay` plans as a
//!   placement-level layer that escapes the flow and paints last —
//!   static only, no events/focus/dismissal (see [`plan_overlay`],
//!   [`hoist_overlays`]); `button` plans as a real
//!   box plus its label text or free children (see [`plan_button`]);
//!   `text_input` and `select` plan as a chrome box plus a synthetic
//!   content text child — the bound initial value or the placeholder
//!   (see [`plan_text_input`], [`plan_select`]); `checkbox`, `radio`,
//!   `switch` and `slider` plan as a row box plus synthetic indicator
//!   shape children — box + glyph, circle + dot, track + offset knob,
//!   track tiling + thumb (see [`plan_checkbox`], [`plan_radio`],
//!   [`plan_switch`], [`plan_slider`]);
//! - component instances (Wave 11) expand into their component subtree
//!   ([`super::eval_components`]); an UNKNOWN component name keeps the
//!   identified placeholder with [`DiagnosticKind::UnsupportedNodeType`],
//!   and a component cycle renders an identified placeholder with
//!   [`DiagnosticKind::ComponentCycle`] (never a hang);
//! - `visible: "fn:..."` renders an identified placeholder (Wave 8);
//! - a failed repeat expansion renders an identified placeholder (the
//!   diagnostics recorded by `expand_repeat` explain why);
//! - a stack `position.anchor` naming the stack node itself positions
//!   from the parent's corner; any other anchor (a sibling, an unknown
//!   id, a non-sibling node) keeps an identified
//!   [`DiagnosticKind::UnsupportedStackAnchor`] and the default center
//!   anchor — sibling anchoring is not implemented;
//! - `dotted` borders render dashed ([`DiagnosticKind::UnsupportedBorderStyle`]);
//! - `linear` gradient backgrounds with exactly two stops and both stop
//!   positions inside 0..=1 paint a real GPUI linear gradient (angle and
//!   stop positions preserved); any other stop count or an out-of-range
//!   position keeps the identified
//!   [`DiagnosticKind::UnsupportedGradientPaint`] fallback to the first
//!   stop color — GPUI's gradient constructor has exactly two stops and
//!   declared positions are never clamped.
//!
//! Wave A2 (single-owner scroll routing) landed; Wave 11 frame
//! states/breakpoints remain out of scope; the fallbacks above identify
//! exactly that. `image` paints since issue #36 (PNG/JPEG from the
//! project assets root; the asset-registry storage envelope remains
//! future work). `button` paints
//! since the primitive-defaults step: its built-in base measures live in
//! [`super::primitive_defaults`] and wire in as the bottom cascade layer
//! ([`super::presentation`]) plus the planner layout defaulting
//! ([`plan_button`]). `text_input` and `select` paint since the
//! leaf-controls step — static only: the two-way bindings paint their
//! INITIAL values ([`super::eval_nodes::InitialControlState`]), no
//! events and no hover/focus states; their built-in chrome is the shared
//! `.input` rule of [`super::primitive_defaults`], planned through
//! [`plan_leaf_control`]. `checkbox`, `radio`, `switch` and `slider`
//! paint since the composite-controls step — static initial paint only,
//! same binding policy: each plans as a row box (built-in layout
//! defaults of [`super::primitive_defaults`]) whose indicator shapes are
//! synthetic child boxes planned here ([`plan_checkbox`], [`plan_radio`],
//! [`plan_switch`], [`plan_slider`]); the slider look is an engine
//! approximation (the IR carried no measures for it — documented at
//! [`plan_slider`]). `overlay` paints since the overlay step — static
//! only: it plans as a full-placement box ([`plan_overlay`]) and escapes
//! the flow through [`hoist_overlays`], which lifts every overlay out of
//! the plan tree so the conversion paints it last, above all non-overlay
//! content; no events, no focus trap, no Esc handling.

use super::OwnerHitState;
use super::diagnostics::{DiagnosticKind, RenderDiagnostic, RenderDiagnostics, join_node_path};
use super::eval::{EvalContext, EvalScope, child_path, repeat_item_path};
use super::eval_nodes::{InitialControlState, Visibility};
use super::image_asset;
use super::presentation::{
    Background, BorderLineStyle, ResolvedBorder, ResolvedGradient, ResolvedStyle,
    ScrollbarVisibility,
};
use super::primitive_defaults::{self, PrimitiveLayoutDefaults};
use crate::primitives::{
    Align, ButtonProps, CheckboxProps, ContainerProps, GridCell, GridRejectionReason, GridSpan,
    GridTrack, InputType, Justify, Layout, Measure, Number, ObjectFit, OverlayProps, Point,
    RadioProps, Scroll, SelectProps, Size, Sizing, SliderProps, Spacing, StackPosition,
    SwitchProps, TextInputProps, TextWrap, Token, assign_grid_cells,
};
use crate::primitives::{PrimitiveProps, Props};
use crate::{IrValue, Node, NodeType, Prop, SelectItem, SelectOptions, TokenError};
use gpui_kit::base::ScrollbarMode;
use gpui_kit::{BorderStyle, Rgba, ScrollHandle, rgb};

// ------------------------------------------------------------------
// Pure geometry helpers (unit-tested without a window)
// ------------------------------------------------------------------

/// Scale one IR px metric by the canvas zoom factor.
pub fn scaled(px: f32, scale: f32) -> f32 {
    px * scale
}

/// Resolve CSS-shorthand spacing values to `[top, right, bottom, left]`.
///
/// 1 value applies to every edge, 2 values are vertical/horizontal, 3 are
/// top/horizontal/bottom, 4 are top/right/bottom/left. Anything else (the
/// parser rejects it) yields zero edges.
pub fn spacing_edges(values: &[f32]) -> [f32; 4] {
    match values {
        [a] => [*a; 4],
        [a, b] => [*a, *b, *a, *b],
        [a, b, c] => [*a, *b, *c, *b],
        [a, b, c, d] => [*a, *b, *c, *d],
        _ => [0.0; 4],
    }
}

/// Own sizing of a node after resolution: a fixed scaled px measurement,
/// fill (expand to what the parent gives), or hug (intrinsic).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeSpec {
    Fixed(f32),
    Fill,
    /// A proportion of the flex parent's free main-axis space: a flex
    /// grow factor with zero basis, so the layout engine resolves
    /// `factor × free space` at layout time. Only meaningful on a flex
    /// main axis (elsewhere the child hugs, like [`SizeSpec::Hug`]).
    /// Introduced for the slider's fill/remainder tiling
    /// ([`plan_slider`]): the fill proportion is known at plan time but
    /// the pixel width is not, so the plan expresses the relationship
    /// and the layout resolves it.
    FillProportion(f32),
    Hug,
}

/// One resolved grid track, scaled: a fixed px measurement, a fill track,
/// or an adaptive track with a scaled minimum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackSpec {
    Fixed(f32),
    Fill,
    AdaptiveMin(f32),
}

/// Where a child sits inside a `layout: "stack"` parent (pure decision).
#[derive(Debug, Clone, PartialEq)]
pub enum StackPlacement {
    /// Default center anchor, optionally shifted by a scaled offset.
    Center { offset: (f32, f32) },
    /// Positioned relative to the stack parent's top-left corner (the
    /// `position.anchor` names the stack node itself).
    Parent { offset: (f32, f32) },
}

/// The last path segment of a node path is the node's own id (repeat
/// instances carry typed suffixes and therefore never match a plain id).
pub fn node_id(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Resolve a stack child's placement.
///
/// - no `position` prop, or `anchor: None` -> the default center anchor,
///   shifted by the optional `offset` (scaled);
/// - `anchor` naming the stack node itself -> positioned relative to the
///   parent's top-left corner at the scaled offset;
/// - any other anchor -> the default center anchor. `plan_box` records
///   the identified [`DiagnosticKind::UnsupportedStackAnchor`] for those:
///   sibling anchoring is not implemented (maintainer decision), so an
///   anchor naming a sibling, an unknown id or a non-sibling node is
///   diagnosed rather than resolved.
pub fn resolve_stack_placement(
    position: Option<&StackPosition>,
    stack_node_id: &str,
    scale: f32,
) -> StackPlacement {
    let offset = position
        .and_then(|p| p.offset)
        .map(|o| (scaled(o.x as f32, scale), scaled(o.y as f32, scale)))
        .unwrap_or((0.0, 0.0));
    match position.and_then(|p| p.anchor.as_deref()) {
        Some(anchor) if anchor == stack_node_id => StackPlacement::Parent { offset },
        _ => StackPlacement::Center { offset },
    }
}

/// Which overflow behavior a `scroll` mode maps to (pure, testable).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverflowMode {
    /// Clip on both axes, no scrolling.
    ClipBoth,
    /// Scroll vertically, clip horizontally.
    ScrollY,
    /// Scroll horizontally, clip vertically.
    ScrollX,
    /// Scroll on both axes.
    ScrollBoth,
}

/// Map an IR `scroll` prop to the canvas overflow behavior. `none` clips
/// both axes (a frame is a viewport; content never escapes it).
pub fn overflow_mode(scroll: Scroll) -> OverflowMode {
    match scroll {
        Scroll::None => OverflowMode::ClipBoth,
        Scroll::Vertical => OverflowMode::ScrollY,
        Scroll::Horizontal => OverflowMode::ScrollX,
        Scroll::Both => OverflowMode::ScrollBoth,
    }
}

/// Map a resolved scrollbar `visibility` to the gpui-base scrollbar show
/// mode; `None` means no scrollbar element is rendered at all. The IR
/// contract (docs/ir-styles.md): `auto` appears while scrolling / on hover
/// — gpui-base `Hover` shows on hover OR recent scrolling, which satisfies
/// both; `Scrolling` does not show on initial hover. The no-composite
/// default is `Hover` (gpui-base `ScrollbarMode::Hover`), consistent with
/// `auto`.
pub fn scrollbar_mode(visibility: ScrollbarVisibility) -> Option<ScrollbarMode> {
    match visibility {
        ScrollbarVisibility::Auto => Some(ScrollbarMode::Hover),
        ScrollbarVisibility::Always => Some(ScrollbarMode::Always),
        ScrollbarVisibility::None => None,
    }
}

/// Map a resolved border line style to the GPUI border style. GPUI paints
/// solid and dashed only; `dotted` falls back to dashed and reports `true`
/// so the caller records [`DiagnosticKind::UnsupportedBorderStyle`].
pub fn border_paint(style: BorderLineStyle) -> (BorderStyle, bool) {
    match style {
        BorderLineStyle::Solid => (BorderStyle::Solid, false),
        BorderLineStyle::Dashed => (BorderStyle::Dashed, false),
        BorderLineStyle::Dotted => (BorderStyle::Dashed, true),
    }
}

/// The paint color of a resolved gradient background, used as the
/// diagnosed fallback when the gradient shape GPUI cannot represent (any
/// stop count other than exactly two, or a stop position outside 0..=1).
pub fn gradient_fallback_color(gradient: &ResolvedGradient) -> Rgba {
    gradient
        .stops
        .first()
        .map(|stop| stop.color)
        .unwrap_or_else(|| rgb(0x000000))
}

/// Whether GPUI can paint a resolved gradient: exactly two stops, both
/// positions inside 0..=1. Out-of-range positions are NOT clamped
/// (maintainer decision): declared values are never altered silently —
/// [`plan_paint`] diagnoses them and substitutes the flat fallback color.
pub fn gradient_is_paintable(gradient: &ResolvedGradient) -> bool {
    matches!(&gradient.stops[..], [first, second]
        if (0.0..=1.0).contains(&first.position) && (0.0..=1.0).contains(&second.position))
}

/// Chunk `len` children into grid rows of `columns` cells: `(start, count)`
/// per row. The last row may be short.
pub fn grid_row_chunks(len: usize, columns: usize) -> Vec<(usize, usize)> {
    if columns == 0 {
        return Vec::new();
    }
    (0..len)
        .step_by(columns)
        .map(|start| (start, (len - start).min(columns)))
        .collect()
}

/// The column count a SINGLE adaptive track resolves to for a given available
/// content width — the auto-fit rule (CSS `repeat(auto-fit, minmax(min, 1fr))`).
///
/// A line fits `n` columns when `n*min + (n-1)*gap <= width`, so
/// `fit = floor((width + gap) / (min + gap))`. The result is clamped to at
/// least 1 (a grid always renders at least one column) and at most
/// `child_count` (auto-fit collapses empty tracks, so capacity beyond the
/// children is not rendered as empty columns; the children grow to fill the
/// row instead — the `1fr` half of `minmax`).
///
/// This is the normative fit math for a single adaptive track. The canvas
/// implements it with one `flex-wrap: wrap` row whose cells carry
/// `min-width: min; flex-grow: 1; flex-basis: 0`, so taffy's flex line
/// breaking (taffy-0.16.1 `collect_flex_lines`) resolves the same count from
/// the actual laid-out width at layout time — fully dynamic on resize. The
/// function exists so the rule is stated once, unit-tested at the fit
/// boundary, and used by the window tests to assert the observed column count.
///
/// Guards (never panic, never produce a nonsensical count): `child_count == 0`
/// yields 0; a NaN or negative width, a non-finite or non-positive `min`, a
/// negative or non-finite `gap`, or a non-positive `(min + gap)` denominator
/// all clamp to a single column; an infinite width fits every child on one
/// line.
pub fn adaptive_fit_count(available_width: f32, min: f32, gap: f32, child_count: usize) -> usize {
    if child_count == 0 {
        return 0;
    }
    if available_width.is_infinite() && available_width.is_sign_positive() {
        return child_count;
    }
    let denominator = min + gap;
    if available_width.is_nan()
        || available_width < 0.0
        || !min.is_finite()
        || min <= 0.0
        || !gap.is_finite()
        || gap < 0.0
        || denominator <= 0.0
    {
        return 1;
    }
    let fit = ((available_width + gap) / denominator).floor();
    if !fit.is_finite() || fit < 1.0 {
        return 1;
    }
    (fit as usize).clamp(1, child_count)
}

/// Whether a resolved track list is a SINGLE adaptive track — the auto-fit
/// case (CSS `repeat(auto-fit, minmax(min, 1fr))`) that resolves its column
/// count from the available width. Any other track list (multiple tracks, or
/// no adaptive track) is declaration-authoritative and keeps the fixed
/// `columns.len()` chunking.
pub fn is_single_adaptive_track(columns: &[TrackSpec]) -> bool {
    matches!(columns, [TrackSpec::AdaptiveMin(_)])
}

// ------------------------------------------------------------------
// Plan types
// ------------------------------------------------------------------

/// Resolved typography of one node, metrics scaled px.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypographyPaint {
    pub font_family: Option<String>,
    pub font_size: Option<f32>,
    pub font_weight: Option<f32>,
    pub line_height: Option<f32>,
}

/// Resolved paint of one node, geometry scaled by the zoom.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaintPlan {
    pub background: Option<Background>,
    pub border: Option<BorderPaint>,
    pub border_color: Option<Rgba>,
    pub color: Option<Rgba>,
    /// Corner radius, scaled px.
    pub radius: Option<f32>,
    pub opacity: Option<f32>,
    pub shadow: Option<ShadowPaint>,
    pub scrollbar: Option<ScrollbarPaint>,
    pub typography: Option<TypographyPaint>,
    /// `line-height` style key, scaled px.
    pub line_height: Option<f32>,
}

/// A resolved border, effective per-side widths `[top, right, bottom,
/// left]` in scaled px (the all-sides width with each `sides` override
/// applied; a composite without `sides` is uniform `[width; 4]`).
#[derive(Debug, Clone, PartialEq)]
pub struct BorderPaint {
    pub color: Rgba,
    pub widths: [f32; 4],
    pub style: BorderLineStyle,
}

/// A resolved shadow, offsets/blur/spread scaled px.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowPaint {
    pub offset: (f32, f32),
    pub blur: f32,
    pub spread: f32,
    pub color: Rgba,
}

/// A resolved scrollbar composite, width/radius scaled px.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollbarPaint {
    pub thumb: Option<Rgba>,
    pub track: Option<Rgba>,
    pub width: Option<f32>,
    pub radius: Option<f32>,
    pub visibility: ScrollbarVisibility,
}

/// Resolved image content of an `image` node (issue #36). The image is
/// decoded at plan time (cached per file state in
/// [`super::image_asset`]); the fit/crop/position geometry resolves at
/// paint time against the laid-out bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRender {
    /// The decoded image, shared through the decode cache.
    pub image: std::sync::Arc<gpui_kit::RenderImage>,
    /// Intrinsic `(width, height)` of the full image, in image px.
    pub image_size: (f32, f32),
    /// The applied source region `(x, y, width, height)` in image px —
    /// the declared `crop` clamped to the image bounds (the full image
    /// when no crop is declared or the crop was degenerate).
    pub source: (f32, f32, f32, f32),
    /// Object-fit (`image.fit`; default `fill`).
    pub fit: ObjectFit,
    /// The declared focal point in image px (`image.position`); `None`
    /// centers the painted region.
    pub position: Option<Point>,
}

/// Resolved text content of a `text` node, metrics scaled px.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRender {
    pub content: String,
    pub font_size: Option<f32>,
    pub font_weight: Option<f32>,
    /// Line height in scaled px.
    pub line_height: Option<f32>,
    pub font_family: Option<String>,
    /// Wrapping mode (`text.wrap`): `wrap` soft-wraps at the available
    /// width; `nowrap` measures and reports the full unwrapped width and
    /// paints one line per explicit newline.
    pub wrap: TextWrap,
}

/// Resolved box layout of a `page`/`container` node, metrics scaled px.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxRender {
    pub layout: Layout,
    pub scroll: Scroll,
    /// Spacing between children, scaled px.
    pub gap: Option<f32>,
    /// Inside spacing `[top, right, bottom, left]`, scaled px.
    pub padding: [f32; 4],
    /// Outer spacing `[top, right, bottom, left]`, scaled px.
    pub margin: [f32; 4],
    pub align: Align,
    pub justify: Justify,
    pub wrap: bool,
    pub columns: Vec<TrackSpec>,
    /// Grid row gap, scaled px.
    pub row_gap: Option<f32>,
    /// Grid column gap, scaled px.
    pub col_gap: Option<f32>,
    /// Explicit cell assignment of a grid's children (docs/ir-primitives.md,
    /// "Grid child placement"): one 0-based cell per child, aligned with
    /// `NodeRender.children` AFTER overlay hoisting — overlay children escape
    /// the flow, consume no cell and are excluded (the same set
    /// `hoist_overlays` removes, so the alignment holds at emit time).
    /// `Some` only for a declaration-authoritative grid (not a single
    /// adaptive track) with at least one spanned child; `None` keeps the
    /// source-order row chunking emit.
    pub grid_cells: Option<Vec<GridCell>>,
}

/// One renderable node of the plan.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRender {
    /// Stable node path (slash-joined ids, typed repeat keys in brackets).
    pub node_path: String,
    /// Stable domain-derived element id (the node path, namespaced by
    /// project generation, board path and placement id when a prefix is
    /// given).
    pub element_id: String,
    pub kind: RenderKind,
    pub paint: PaintPlan,
    pub width: SizeSpec,
    pub height: SizeSpec,
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_height: Option<f32>,
    pub text: Option<TextRender>,
    /// Resolved image content of an `image` node (issue #36).
    pub image: Option<ImageRender>,
    pub layout: Option<BoxRender>,
    /// Stack placement when the parent is a `layout: "stack"` box.
    pub stack: Option<StackPlacement>,
    pub children: Vec<NodePlan>,
}

/// The renderable node kinds. `Button` plans as a box (background /
/// border / radius / opacity) plus its convenience label text child or
/// its free children; `TextInput` and `Select` plan as a chrome box plus
/// a synthetic content text child (the bound initial value or the
/// placeholder); `Checkbox`, `Radio`, `Switch` and `Slider` plan as a row
/// box plus synthetic indicator shape children (box + glyph, circle +
/// dot, track + offset knob, fill + thumb + remainder) — the conversion
/// in `custom_canvas` maps all of them through the existing box/text/
/// stack arms, so no new paint-tree shapes exist. The synthetic shape
/// children themselves plan as [`RenderKind::Container`] boxes (or
/// [`RenderKind::Text`] leaves for glyphs/labels). `Image` plans as a
/// decoded image leaf (issue #36) whose fit/crop/position geometry the
/// paint engine resolves against the laid-out bounds. `Overlay` plans as
/// a full-placement box (the scrim plus its children) and is marked so
/// [`hoist_overlays`] can lift it out of the plan tree: the overlay
/// escapes the flow and paints last (see [`plan_overlay`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderKind {
    Page,
    Container,
    Text,
    Image,
    Overlay,
    Button,
    TextInput,
    Select,
    Checkbox,
    Radio,
    Switch,
    Slider,
}

/// The plan of one node position: either a renderable node, an identified
/// placeholder, or nothing (strict `false` visibility).
#[derive(Debug, Clone, PartialEq)]
pub enum NodePlan {
    /// Render nothing (strict `false` visibility).
    Hidden,
    /// An identified placeholder (fn visibility, unsupported type, failed
    /// repeat expansion). `element_id` is the namespaced stable id
    /// (id prefix + node path); `label` names the reason on screen.
    Placeholder {
        element_id: String,
        label: String,
    },
    Node(NodeRender),
}

/// The parent context of a node, needed to interpret `fill` sizing and
/// stack/grid placement at emit time.
#[derive(Debug, Clone, PartialEq)]
pub enum ParentCtx {
    /// The frame root inside the placement viewport.
    Viewport,
    /// A flex child: main axis horizontal (row) or vertical (column).
    Flex { main_horizontal: bool },
    /// A grid cell.
    Grid,
    /// A stack child; carries the stack node's id for anchor resolution
    /// (plan time only — emit time passes an empty id; the placement is
    /// already resolved into the child's plan).
    Stack { stack_id: String },
    /// A leaf parent (children of a `text` node — invalid IR that
    /// validation rejects; the renderer stays total).
    Leaf,
}

// ------------------------------------------------------------------
// Planner
// ------------------------------------------------------------------

/// Length-prefix one id component (`len:component`) so that joining
/// components with `::` is injective even when a component itself contains
/// the `::` separator — board paths and placement ids are free-form
/// strings and may contain any characters.
fn id_component(component: &str) -> String {
    format!("{}:{}", component.len(), component)
}

/// Combine an id prefix and a frame-relative node path into one injective
/// element id: both components are length-prefixed, so no two distinct
/// (prefix, path) pairs can produce the same id, regardless of separator
/// characters inside either component.
pub fn namespaced_element_id(id_prefix: &str, path: &str) -> String {
    if id_prefix.is_empty() {
        path.to_string()
    } else {
        format!("{}::{}", id_component(id_prefix), id_component(path))
    }
}

/// Stable, collision-free element id prefix for one frame placement:
/// project generation (the project-open boundary) + stable board path +
/// placement id, each component length-prefixed so separator characters
/// inside a component can never cause a collision. Placement ids are only
/// unique within a board and board paths can repeat across projects, so
/// every emitted frame element id, placeholder id, scrollbar id and
/// retained scroll handle is namespaced by this prefix; a successful
/// project open bumps the generation so no inner scroll state can be
/// inherited by a newly opened project.
pub fn placement_id_prefix(generation: u64, board_path: &str, placement_id: &str) -> String {
    format!(
        "g{generation}::{}::{}",
        id_component(board_path),
        id_component(placement_id)
    )
}

/// Injective element id of the outer per-board scroll area: project
/// generation + board path (length-prefixed), so boards with
/// separator-containing paths and project reopens cannot collide.
pub fn board_scroll_element_id(generation: u64, board_path: &str) -> String {
    format!(
        "board-canvas-scroll::g{generation}::{}",
        id_component(board_path)
    )
}

/// Registry key of one retained inner scroll handle: the namespaced
/// element id of the scrollable node plus a fixed suffix, combined
/// injectively like every other emitted id.
pub fn scroll_registry_key(element_id: &str) -> String {
    namespaced_element_id(element_id, "scroll")
}

/// Plan the whole frame: the root node tree of `ctx`, scaled by `scale`.
///
/// `id_prefix` namespaces every element id by project generation, board
/// path and placement id, so placements of the same frame never share
/// element ids across boards or project opens. Diagnostics are collected
/// into the caller's [`RenderDiagnostics`]. The root renders once (a root
/// `repeat` is not expanded).
///
/// Overlay nodes plan INLINE at their declared position (as
/// placement-viewport children, [`plan_overlay`]); the plan tree cannot
/// express placement-relative geometry, so the caller lifts them out
/// with [`hoist_overlays`] before conversion — the production caller is
/// `custom_canvas::build_placement`.
pub fn plan_frame(
    ctx: &EvalContext,
    scale: f32,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    let root = ctx.frame().root.clone();
    let path = join_node_path("", &root.id);
    plan_node_once(
        ctx,
        &root,
        &EvalScope::new(),
        &path,
        &ParentCtx::Viewport,
        scale,
        id_prefix,
        diags,
    )
}

/// Hoist every overlay node out of a finished plan tree (the overlay
/// step's flow-escape mechanism).
///
/// `overlay` escapes the flow (docs/ir-primitives.md): it is positioned
/// relative to the whole placement, not its parent container, and paints
/// above all sibling content. A plan node always lays out inside its
/// parent, so the plan tree cannot express that directly — the planner
/// plans overlays inline ([`plan_overlay`], marked
/// [`RenderKind::Overlay`]) and this pure pass lifts them out
/// afterwards: every overlay node is REMOVED from its parent's children
/// (the slot consumes no layout space — exactly what escaping the flow
/// means, and it keeps the overlay out of grid row chunking and flex
/// distribution at conversion) and collected into the returned list in
/// tree order (an overlay before the nested overlays of its own subtree,
/// so a nested overlay paints above its parent overlay).
///
/// The conversion (`custom_canvas::build_placement`) appends the hoisted
/// overlays as the LAST children of the placement box, each wrapped in an
/// absolutely-positioned full-placement group: paint order is tree order,
/// so they paint above all non-overlay content, and the wrapper covers
/// the whole placement regardless of the geometry of the parent the
/// overlay was declared in. No tree-walker arms were needed for any of
/// this — the wrappers are the existing `ProtoNode::Group` scaffolding.
///
/// A hidden overlay never reaches this pass (strict `false` visibility
/// returns [`NodePlan::Hidden`] before dispatch). A root overlay leaves
/// [`NodePlan::Hidden`] at the root and moves itself into the list.
pub fn hoist_overlays(plan: NodePlan) -> (NodePlan, Vec<NodePlan>) {
    let mut overlays = Vec::new();
    let root = match plan {
        NodePlan::Node(mut render) if render.kind == RenderKind::Overlay => {
            let mut nested = Vec::new();
            hoist_children(&mut render, &mut nested);
            overlays.push(NodePlan::Node(render));
            overlays.append(&mut nested);
            NodePlan::Hidden
        }
        NodePlan::Node(mut render) => {
            hoist_children(&mut render, &mut overlays);
            NodePlan::Node(render)
        }
        other => other,
    };
    (root, overlays)
}

/// Extract the overlay nodes from `render`'s children (recursively),
/// appending them to `overlays` in tree order; the overlay slots are
/// removed from the child list.
fn hoist_children(render: &mut NodeRender, overlays: &mut Vec<NodePlan>) {
    let mut kept = Vec::with_capacity(render.children.len());
    for child in std::mem::take(&mut render.children) {
        match child {
            NodePlan::Node(mut child_render) => {
                if child_render.kind == RenderKind::Overlay {
                    // Tree order: the overlay itself first, then any
                    // nested overlays hoisted out of its own subtree
                    // (they paint above it).
                    let mut nested = Vec::new();
                    hoist_children(&mut child_render, &mut nested);
                    overlays.push(NodePlan::Node(child_render));
                    overlays.append(&mut nested);
                } else {
                    hoist_children(&mut child_render, overlays);
                    kept.push(NodePlan::Node(child_render));
                }
            }
            other => kept.push(other),
        }
    }
    render.children = kept;
}

/// Plan one child position of a parent: a node with `repeat` expands into
/// one plan per stable item (typed, escaped repeat paths); without
/// `repeat` the node renders exactly once. A failed expansion yields an
/// identified placeholder; a repeat over an empty list yields no plans
/// (documented repeat semantics).
#[allow(clippy::too_many_arguments)]
fn plan_node_multi(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    parent: &ParentCtx,
    scale: f32,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> Vec<NodePlan> {
    if node.repeat.is_some() {
        match ctx.expand_repeat(node, scope, path, diags) {
            Some(items) => items
                .iter()
                .map(|item| {
                    let item_path = repeat_item_path(path, item);
                    plan_node_once(
                        ctx,
                        node,
                        item.scope(),
                        &item_path,
                        parent,
                        scale,
                        id_prefix,
                        diags,
                    )
                })
                .collect(),
            None => vec![NodePlan::Placeholder {
                element_id: namespaced_element_id(id_prefix, path),
                label: format!("repeat failed: {}", node.id),
            }],
        }
    } else {
        // Caller contract: no repeat means render the node once as-is.
        vec![plan_node_once(
            ctx, node, scope, path, parent, scale, id_prefix, diags,
        )]
    }
}

/// Plan one node instance (one repeat item, or the node itself).
#[allow(clippy::too_many_arguments)]
fn plan_node_once(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    parent: &ParentCtx,
    scale: f32,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    let element_id = namespaced_element_id(id_prefix, path);
    let node_type = match NodeType::try_from(node.kind.as_str()) {
        Ok(node_type) => node_type,
        Err(()) => {
            // Wave 11: a kind outside the primitive vocabulary is a
            // component instance — it plans as the component's subtree,
            // not as a per-node presentation of its own (the instance's
            // class/style/states/bindings merge onto the component root).
            return plan_component_instance(
                ctx,
                node,
                scope,
                path,
                &element_id,
                parent,
                scale,
                id_prefix,
                diags,
            );
        }
    };
    let presentation = ctx.present_node(node, scope, path, diags);
    match presentation.visibility() {
        Visibility::Hidden => return NodePlan::Hidden,
        Visibility::FnPlaceholder { function } => {
            return NodePlan::Placeholder {
                element_id: element_id.clone(),
                label: format!("fn visibility: {function}"),
            };
        }
        Visibility::Visible => {}
    }

    let style = presentation.style().clone();
    let mut paint = plan_paint(&style, scale, path, diags);
    if node.kind == "text" && paint.color.is_none() {
        // No implicit inheritance (docs/ir-styles.md §2): a text node
        // that declares no `color` renders in the IR theme's
        // `color.on-surface` token when it resolves, otherwise the fixed
        // neutral [`super::presentation::FALLBACK_TEXT_COLOR`] — IR
        // content colors never follow the system appearance and never
        // fall through to the GPUI/system Label default.
        paint.color = Some(ctx.default_text_color());
    }

    match node_type {
        NodeType::Page | NodeType::Container => plan_box(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            node_type,
            &style,
            paint,
            id_prefix,
            diags,
        ),
        NodeType::Text => plan_text(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            id_prefix,
            diags,
        ),
        NodeType::Image => plan_image(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            id_prefix,
            diags,
        ),
        NodeType::Button => plan_button(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            id_prefix,
            diags,
        ),
        NodeType::TextInput => plan_text_input(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            presentation.control(),
            id_prefix,
            diags,
        ),
        NodeType::Select => plan_select(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            presentation.control(),
            id_prefix,
            diags,
        ),
        NodeType::Checkbox => plan_checkbox(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            presentation.control(),
            id_prefix,
            diags,
        ),
        NodeType::Radio => plan_radio(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            presentation.control(),
            id_prefix,
            diags,
        ),
        NodeType::Switch => plan_switch(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            presentation.control(),
            id_prefix,
            diags,
        ),
        NodeType::Slider => plan_slider(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            presentation.control(),
            id_prefix,
            diags,
        ),
        NodeType::Overlay => plan_overlay(
            ctx,
            node,
            scope,
            path,
            &element_id,
            parent,
            scale,
            &style,
            paint,
            id_prefix,
            diags,
        ),
    }
}

/// Plan one component instance node (Wave 11): the component's subtree
/// root, with the instance merged onto it ([`super::eval_components`]).
///
/// The instance node's own `visible` is honored here, in the INSTANCE's
/// scope (it may reference enclosing repeat aliases); the component
/// root's own visibility is evaluated later, inside the expansion scope,
/// when the merged root plans through [`plan_node_once`]. The instance's
/// `repeat` was already expanded by the caller ([`plan_node_multi`]).
/// The expanded root plans at the instance's own path — the instance id
/// replaces the root's `self`, so element ids and diagnostics keep the
/// instance's stable identity.
#[allow(clippy::too_many_arguments)]
fn plan_component_instance(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    match ctx.eval_visibility(node, scope, path, diags) {
        Visibility::Hidden => return NodePlan::Hidden,
        Visibility::FnPlaceholder { function } => {
            return NodePlan::Placeholder {
                element_id: element_id.to_string(),
                label: format!("fn visibility: {function}"),
            };
        }
        Visibility::Visible => {}
    }

    let Some(component) = ctx.find_component(&node.kind) else {
        // Unknown component name (a load-time validation error; the
        // renderer stays total): the identified placeholder is kept.
        diags.push(RenderDiagnostic::new(
            path,
            Some(node.kind.clone()),
            DiagnosticKind::UnsupportedNodeType,
            format!(
                "`{}` is not a primitive and not a registered component",
                node.kind
            ),
        ));
        return NodePlan::Placeholder {
            element_id: element_id.to_string(),
            label: format!("unknown component: {}", node.kind),
        };
    };

    let Some(expansion) = ctx.expand_instance(node, component, scope, path, diags) else {
        // Refused expansion — a component cycle; the diagnostic is
        // already recorded. Identified placeholder, never a hang.
        return NodePlan::Placeholder {
            element_id: element_id.to_string(),
            label: format!("component cycle: {}", node.kind),
        };
    };

    plan_node_once(
        ctx,
        &expansion.root,
        &expansion.scope,
        path,
        parent,
        scale,
        id_prefix,
        diags,
    )
}

/// Convert the resolved style cascade into a scaled [`PaintPlan`],
/// recording the identified fallbacks (gradient paint, dotted border).
fn plan_paint(
    style: &ResolvedStyle,
    scale: f32,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> PaintPlan {
    let background = style.background.clone().map(|bg| match bg {
        Background::Color(_) => bg,
        Background::Gradient(gradient) => {
            if gradient_is_paintable(&gradient) {
                // GPUI's `linear_gradient` constructor has exactly two
                // stops with positions inside 0..=1: paint the real
                // gradient, preserving angle and stop positions.
                Background::Gradient(gradient)
            } else {
                // Maintainer decision: declared stop positions are never
                // clamped. Any unsupported shape (stop count other than
                // two, or a position outside 0..=1) is identified and
                // falls back to the first stop color.
                let reason = if gradient.stops.len() != 2 {
                    format!(
                        "GPUI linear gradients support exactly two stops; this gradient has {} \
                         stops",
                        gradient.stops.len()
                    )
                } else {
                    "GPUI gradient stop positions must lie inside 0..=1; declared positions are \
                     never clamped"
                        .to_string()
                };
                diags.push(RenderDiagnostic::new(
                    node_path,
                    None,
                    DiagnosticKind::UnsupportedGradientPaint,
                    format!("{reason}; painting the first stop color"),
                ));
                Background::Color(gradient_fallback_color(&gradient))
            }
        }
    });
    let border = style.border.as_ref().map(|border| {
        let (_, dotted_fallback) = border_paint(border.style);
        if dotted_fallback {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::UnsupportedBorderStyle,
                "GPUI paints solid and dashed borders only; rendering the dotted border dashed",
            ));
        }
        BorderPaint {
            color: border.color,
            widths: border.widths.map(|w| scaled(w, scale)),
            style: border.style,
        }
    });
    let shadow = style.shadow.as_ref().map(|shadow| ShadowPaint {
        offset: (
            scaled(shadow.offset_x, scale),
            scaled(shadow.offset_y, scale),
        ),
        blur: scaled(shadow.blur, scale),
        spread: scaled(shadow.spread, scale),
        color: shadow.color,
    });
    let scrollbar = style.scrollbar.as_ref().map(|scrollbar| ScrollbarPaint {
        thumb: scrollbar.thumb,
        track: scrollbar.track,
        width: scrollbar.width.map(|w| scaled(w, scale)),
        radius: scrollbar.radius.map(|r| scaled(r, scale)),
        visibility: scrollbar.visibility,
    });
    let typography = style.typography.as_ref().map(|typo| TypographyPaint {
        font_family: Some(typo.font_family.clone()),
        font_size: Some(scaled(typo.font_size, scale)),
        font_weight: Some(typo.font_weight),
        line_height: Some(scaled(typo.line_height, scale)),
    });
    PaintPlan {
        background,
        border,
        border_color: style.border_color,
        color: style.color,
        radius: style.radius.map(|r| scaled(r, scale)),
        opacity: style.opacity,
        shadow,
        scrollbar,
        typography,
        line_height: style.line_height.map(|lh| scaled(lh, scale)),
    }
}

/// Resolve one optional typed prop; `None` when absent, with unresolved
/// holes/refs recorded by `eval_prop`.
fn eval_opt_prop<T: serde::de::DeserializeOwned + Clone>(
    ctx: &EvalContext,
    prop: &Option<Prop<T>>,
    scope: &EvalScope,
    path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<T> {
    prop.as_ref()
        .and_then(|p| ctx.eval_prop(scope, p, path, diags))
}

/// Resolve a spacing prop (`padding`/`margin`) to scaled edges.
fn plan_spacing(
    ctx: &EvalContext,
    prop: &Option<Prop<Spacing>>,
    scope: &EvalScope,
    path: &str,
    scale: f32,
    diags: &mut RenderDiagnostics,
) -> [f32; 4] {
    let Some(spacing) = eval_opt_prop(ctx, prop, scope, path, diags) else {
        return [0.0; 4];
    };
    let mut resolve = |token: &Token| -> Option<f32> {
        ctx.resolve_token_dimension(token.as_str(), path, diags)
            .map(|v| scaled(v, scale))
    };
    match &spacing {
        Spacing::All(token) => resolve(token).map(|v| [v; 4]).unwrap_or([0.0; 4]),
        Spacing::Edges(tokens) => {
            // A token that fails to resolve keeps its diagnostic and a
            // zero edge; the remaining edges still apply.
            let values: Vec<f32> = tokens.iter().map(|t| resolve(t).unwrap_or(0.0)).collect();
            spacing_edges(&values)
        }
    }
}

/// Resolve a token prop (`gap`, `row_gap`, `col_gap`) to a scaled px value.
fn plan_token_dimension(
    ctx: &EvalContext,
    prop: &Option<Prop<Token>>,
    scope: &EvalScope,
    path: &str,
    scale: f32,
    diags: &mut RenderDiagnostics,
) -> Option<f32> {
    let token = eval_opt_prop(ctx, prop, scope, path, diags)?;
    ctx.resolve_token_dimension(token.as_str(), path, diags)
        .map(|v| scaled(v, scale))
}

/// Resolve an own-sizing prop (`width`/`height`) to a [`SizeSpec`].
/// `fill_by_default` selects the fallback when NO sizing prop is
/// declared: the frame root (a viewport child) defaults to fill — a page
/// fills its viewport — and so does the width of the leaf controls (the
/// `.input` rule's `width: 100%`, see [`plan_leaf_control`]); everything
/// else defaults to hug.
fn plan_size(
    ctx: &EvalContext,
    prop: &Option<Prop<Size>>,
    scope: &EvalScope,
    path: &str,
    scale: f32,
    fill_by_default: bool,
    diags: &mut RenderDiagnostics,
) -> SizeSpec {
    let Some(size) = eval_opt_prop(ctx, prop, scope, path, diags) else {
        return if fill_by_default {
            SizeSpec::Fill
        } else {
            SizeSpec::Hug
        };
    };
    match size {
        Size::Token(token) => ctx
            .resolve_token_dimension(token.as_str(), path, diags)
            .map(|v| SizeSpec::Fixed(scaled(v, scale)))
            .unwrap_or(SizeSpec::Hug),
        Size::Sizing(sizing) => match sizing {
            Sizing::Fixed { value } => SizeSpec::Fixed(scaled(number_f32(value), scale)),
            Sizing::Fill => SizeSpec::Fill,
            Sizing::Hug => SizeSpec::Hug,
        },
    }
}

/// Resolve a min/max measure prop to a scaled px value.
fn plan_measure(
    ctx: &EvalContext,
    prop: &Option<Prop<Measure>>,
    scope: &EvalScope,
    path: &str,
    scale: f32,
    diags: &mut RenderDiagnostics,
) -> Option<f32> {
    let measure = eval_opt_prop(ctx, prop, scope, path, diags)?;
    match measure {
        Measure::Number(number) => Some(scaled(number_f32(number), scale)),
        Measure::Token(token) => ctx
            .resolve_token_dimension(token.as_str(), path, diags)
            .map(|v| scaled(v, scale)),
    }
}

/// `Number` to f32 (ints and finite floats; non-finite floats cannot
/// arrive from JSON and are treated as zero here — validation rejects them).
pub(crate) fn number_f32(number: Number) -> f32 {
    match number {
        Number::Int(i) => i as f32,
        Number::Float(f) if f.is_finite() => f as f32,
        Number::Float(_) => 0.0,
    }
}

/// Resolve grid tracks to scaled [`TrackSpec`]s.
fn plan_tracks(
    ctx: &EvalContext,
    prop: &Option<Prop<Vec<GridTrack>>>,
    scope: &EvalScope,
    path: &str,
    scale: f32,
    diags: &mut RenderDiagnostics,
) -> Vec<TrackSpec> {
    let Some(tracks) = eval_opt_prop(ctx, prop, scope, path, diags) else {
        return Vec::new();
    };
    tracks
        .iter()
        .map(|track| match track {
            GridTrack::Fixed { value } => TrackSpec::Fixed(scaled(number_f32(*value), scale)),
            GridTrack::Fill => TrackSpec::Fill,
            GridTrack::Adaptive { min } => TrackSpec::AdaptiveMin(scaled(number_f32(*min), scale)),
        })
        .collect()
}

/// The explicit grid span of a child node, evaluated in the enclosing
/// scope. Every primitive carries the prop (a grid child can be a leaf);
/// component instances carry no typed props — an instance-map `span` is
/// rejected at validation (span is not instance placement geometry), so
/// instances auto-place. A hole/ref span resolves at render time like every
/// other prop; an unresolvable one reads as `None` (auto) with its own
/// diagnostic from `eval_prop`.
fn grid_child_span(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<GridSpan> {
    let Props::Primitive(pp) = &node.props else {
        return None;
    };
    eval_opt_prop(ctx, pp.span_prop(), scope, path, diags)
}

/// A container props struct with every field absent: a box node with no
/// `props` key parses as the empty-map sentinel and renders with all
/// documented defaults.
fn empty_container_props() -> ContainerProps {
    serde_json::from_str("{}").expect("all container props fields are optional")
}

/// The shared box prop block (layout/scroll/spacing/grid + sizing) as
/// field references, so `page`/`container` and the box interactive
/// primitives (`button` today) plan through ONE code path
/// ([`plan_box_like`]). Both prop structs generate these fields from the
/// same `props_struct!` blocks (`box` + `sizing`), so the references are
/// identical in name and type.
struct BoxPropRefs<'a> {
    layout: &'a Option<Prop<Layout>>,
    scroll: &'a Option<Prop<Scroll>>,
    gap: &'a Option<Prop<Token>>,
    padding: &'a Option<Prop<Spacing>>,
    margin: &'a Option<Prop<Spacing>>,
    align: &'a Option<Prop<Align>>,
    justify: &'a Option<Prop<Justify>>,
    position: &'a Option<Prop<StackPosition>>,
    columns: &'a Option<Prop<Vec<GridTrack>>>,
    row_gap: &'a Option<Prop<Token>>,
    col_gap: &'a Option<Prop<Token>>,
    wrap: &'a Option<Prop<bool>>,
    width: &'a Option<Prop<Size>>,
    height: &'a Option<Prop<Size>>,
    min_width: &'a Option<Prop<Measure>>,
    max_width: &'a Option<Prop<Measure>>,
    min_height: &'a Option<Prop<Measure>>,
    max_height: &'a Option<Prop<Measure>>,
}

impl<'a> BoxPropRefs<'a> {
    fn of_container(props: &'a ContainerProps) -> Self {
        Self {
            layout: &props.layout,
            scroll: &props.scroll,
            gap: &props.gap,
            padding: &props.padding,
            margin: &props.margin,
            align: &props.align,
            justify: &props.justify,
            position: &props.position,
            columns: &props.columns,
            row_gap: &props.row_gap,
            col_gap: &props.col_gap,
            wrap: &props.wrap,
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }

    fn of_button(props: &'a ButtonProps) -> Self {
        Self {
            layout: &props.layout,
            scroll: &props.scroll,
            gap: &props.gap,
            padding: &props.padding,
            margin: &props.margin,
            align: &props.align,
            justify: &props.justify,
            position: &props.position,
            columns: &props.columns,
            row_gap: &props.row_gap,
            col_gap: &props.col_gap,
            wrap: &props.wrap,
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }

    fn of_checkbox(props: &'a CheckboxProps) -> Self {
        Self {
            layout: &props.layout,
            scroll: &props.scroll,
            gap: &props.gap,
            padding: &props.padding,
            margin: &props.margin,
            align: &props.align,
            justify: &props.justify,
            position: &props.position,
            columns: &props.columns,
            row_gap: &props.row_gap,
            col_gap: &props.col_gap,
            wrap: &props.wrap,
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }

    fn of_radio(props: &'a RadioProps) -> Self {
        Self {
            layout: &props.layout,
            scroll: &props.scroll,
            gap: &props.gap,
            padding: &props.padding,
            margin: &props.margin,
            align: &props.align,
            justify: &props.justify,
            position: &props.position,
            columns: &props.columns,
            row_gap: &props.row_gap,
            col_gap: &props.col_gap,
            wrap: &props.wrap,
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }

    fn of_switch(props: &'a SwitchProps) -> Self {
        Self {
            layout: &props.layout,
            scroll: &props.scroll,
            gap: &props.gap,
            padding: &props.padding,
            margin: &props.margin,
            align: &props.align,
            justify: &props.justify,
            position: &props.position,
            columns: &props.columns,
            row_gap: &props.row_gap,
            col_gap: &props.col_gap,
            wrap: &props.wrap,
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }

    fn of_overlay(props: &'a OverlayProps) -> Self {
        Self {
            layout: &props.layout,
            scroll: &props.scroll,
            gap: &props.gap,
            padding: &props.padding,
            margin: &props.margin,
            align: &props.align,
            justify: &props.justify,
            position: &props.position,
            columns: &props.columns,
            row_gap: &props.row_gap,
            col_gap: &props.col_gap,
            wrap: &props.wrap,
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }
}

/// The documented `page`/`container` box defaults
/// (docs/ir-primitives.md): column layout, stretch align, start justify,
/// zero padding. Interactive primitives bring their own built-in
/// defaults from [`super::primitive_defaults`].
const CONTAINER_LAYOUT_DEFAULTS: PrimitiveLayoutDefaults = PrimitiveLayoutDefaults {
    layout: Layout::Column,
    align: Align::Stretch,
    justify: Justify::Start,
    padding: [0.0; 4],
    gap: None,
};

/// Plan a `page`/`container` box node.
#[allow(clippy::too_many_arguments)]
fn plan_box(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    node_type: NodeType,
    style: &ResolvedStyle,
    paint: PaintPlan,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); a box with no props is all-defaults.
    let default_container: ContainerProps;
    let container: &ContainerProps = match &node.props {
        Props::Primitive(PrimitiveProps::Page(p))
        | Props::Primitive(PrimitiveProps::Container(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_container = empty_container_props();
            &default_container
        }
        _ => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(node.kind.clone()),
                DiagnosticKind::UnsupportedNodeType,
                format!("`{}` carries mismatched props", node.kind),
            ));
            return NodePlan::Placeholder {
                element_id: element_id.to_string(),
                label: format!("unsupported: {}", node.kind),
            };
        }
    };
    let kind = match node_type {
        NodeType::Page => RenderKind::Page,
        _ => RenderKind::Container,
    };
    plan_box_like(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        kind,
        style,
        paint,
        BoxPropRefs::of_container(container),
        CONTAINER_LAYOUT_DEFAULTS,
        id_prefix,
        diags,
    )
}

/// The shared box planner: one node with the box prop block plans as a
/// [`RenderKind`] box — layout/scroll/spacing/grid/sizing resolved from
/// the props, the style cascade and the per-primitive layout defaults
/// (`defaults` sit below the node props; a declared prop always wins,
/// and `style.align`/`style.justify` still sit above the props). Children
/// plan through [`plan_node_multi`] under the layout-derived parent
/// context.
#[allow(clippy::too_many_arguments)]
fn plan_box_like(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    kind: RenderKind,
    style: &ResolvedStyle,
    paint: PaintPlan,
    props: BoxPropRefs,
    defaults: PrimitiveLayoutDefaults,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    let layout = eval_opt_prop(ctx, props.layout, scope, path, diags).unwrap_or(defaults.layout);
    let scroll = eval_opt_prop(ctx, props.scroll, scope, path, diags).unwrap_or(Scroll::None);
    let wrap = eval_opt_prop(ctx, props.wrap, scope, path, diags).unwrap_or(false);
    // `style.align`/`style.justify` override the box props (the style
    // cascade is the later paint layer, docs/ir-styles.md §2). On a grid
    // they are identified below instead of silently ignoring them.
    let align_prop = style
        .align
        .or(eval_opt_prop(ctx, props.align, scope, path, diags));
    let justify_prop = style
        .justify
        .or(eval_opt_prop(ctx, props.justify, scope, path, diags));
    let align = align_prop.unwrap_or(defaults.align);
    let justify = justify_prop.unwrap_or(defaults.justify);

    // `position` is only meaningful inside a stack parent (validation
    // enforces this); outside one it is identified and ignored.
    let position = eval_opt_prop(ctx, props.position, scope, path, diags);
    let stack = match parent {
        ParentCtx::Stack { stack_id } => {
            // Maintainer decision: only the stack node itself (Parent
            // anchor) and the default center anchor are supported. Any
            // other anchor — a sibling, an unknown id, a non-sibling
            // node — is identified and falls back to center; sibling
            // anchoring is not implemented.
            if let Some(anchor) = position.as_ref().and_then(|p| p.anchor.as_deref())
                && anchor != stack_id
            {
                diags.push(RenderDiagnostic::new(
                    path,
                    Some(anchor.to_string()),
                    DiagnosticKind::UnsupportedStackAnchor,
                    "stack `position.anchor` names anything other than the stack node itself; \
                     sibling anchoring is not implemented — falling back to the default center \
                     anchor",
                ));
            }
            Some(resolve_stack_placement(position.as_ref(), stack_id, scale))
        }
        _ => {
            if position.is_some() {
                diags.push(RenderDiagnostic::new(
                    path,
                    None,
                    DiagnosticKind::MisplacedPosition,
                    "`position` is only valid inside a `layout: \"stack\"` parent; ignoring it",
                ));
            }
            None
        }
    };

    // The built-in default gap applies only when the node declares NO
    // gap prop; a declared-but-unresolvable ref keeps its diagnostic and
    // no default, like every box default (the padding policy below).
    let gap = if props.gap.is_some() {
        plan_token_dimension(ctx, props.gap, scope, path, scale, diags)
    } else {
        defaults.gap.map(|v| scaled(v, scale))
    };
    // The built-in default padding applies only when the node declares
    // NO padding prop; a declared-but-unresolvable ref keeps its
    // diagnostic and zero edges, like every box.
    let padding = if props.padding.is_some() {
        plan_spacing(ctx, props.padding, scope, path, scale, diags)
    } else {
        defaults.padding.map(|v| scaled(v, scale))
    };
    let margin = plan_spacing(ctx, props.margin, scope, path, scale, diags);
    let columns = plan_tracks(ctx, props.columns, scope, path, scale, diags);
    let mut row_gap = plan_token_dimension(ctx, props.row_gap, scope, path, scale, diags);
    let mut col_gap = plan_token_dimension(ctx, props.col_gap, scope, path, scale, diags);

    let mut layout = layout;
    if layout == Layout::Grid {
        // The documented `gap` meaning is "between children"
        // (docs/ir-primitives.md): on a grid it maps to the row and column
        // spacing, with the specific `row_gap`/`col_gap` props taking
        // precedence when present.
        if row_gap.is_none() {
            row_gap = gap;
        }
        if col_gap.is_none() {
            col_gap = gap;
        }
        // `align`/`justify` are flex cross/main-axis props; on a grid the
        // canvas identifies them (UnsupportedLayoutProp) instead of
        // silently ignoring them.
        if align_prop.is_some() || justify_prop.is_some() {
            diags.push(RenderDiagnostic::new(
                path,
                None,
                DiagnosticKind::UnsupportedLayoutProp,
                "`align`/`justify` are flex cross/main-axis props; on a `layout: \"grid\"` \
                 box they are identified rather than silently ignored",
            ));
        }
    }
    if layout == Layout::Grid && columns.is_empty() {
        diags.push(RenderDiagnostic::new(
            path,
            None,
            DiagnosticKind::InvalidComposite,
            "`layout: \"grid\"` requires a non-empty `columns` track list; rendering as a column",
        ));
        layout = Layout::Column;
    }

    let fill_by_default = matches!(parent, ParentCtx::Viewport);
    let width = plan_size(ctx, props.width, scope, path, scale, fill_by_default, diags);
    let height = plan_size(
        ctx,
        props.height,
        scope,
        path,
        scale,
        fill_by_default,
        diags,
    );
    let min_width = plan_measure(ctx, props.min_width, scope, path, scale, diags);
    let max_width = plan_measure(ctx, props.max_width, scope, path, scale, diags);
    let min_height = plan_measure(ctx, props.min_height, scope, path, scale, diags);
    let max_height = plan_measure(ctx, props.max_height, scope, path, scale, diags);

    let child_parent = match layout {
        Layout::Row => ParentCtx::Flex {
            main_horizontal: true,
        },
        Layout::Column => ParentCtx::Flex {
            main_horizontal: false,
        },
        Layout::Grid => ParentCtx::Grid,
        Layout::Stack => ParentCtx::Stack {
            stack_id: node.id.clone(),
        },
    };
    // Hidden plans render nothing in any layout; filtering them here (not
    // at emit time) keeps them out of grid row chunking and cell creation,
    // so a `visible: false` child consumes no grid cell and following
    // children shift correctly. Placeholders stay: they are real fallback
    // content. Overlay plans also consume no grid cell: `hoist_overlays`
    // lifts them out of the tree before conversion, so they are excluded
    // from the cell assignment here (the same set, keeping the assignment
    // aligned with the post-hoist child list at emit time).
    let grid = layout == Layout::Grid;
    let mut children: Vec<NodePlan> = Vec::new();
    // Per cell-consuming child: its evaluated span and node path (grid
    // layouts only; aligned with each other, not with `children`).
    let mut cell_spans: Vec<Option<GridSpan>> = Vec::new();
    let mut cell_paths: Vec<String> = Vec::new();
    for child in &node.children {
        let child_path = child_path(path, child);
        let span = if grid {
            grid_child_span(ctx, child, scope, &child_path, diags)
        } else {
            None
        };
        for plan in plan_node_multi(
            ctx,
            child,
            scope,
            &child_path,
            &child_parent,
            scale,
            id_prefix,
            diags,
        ) {
            if matches!(plan, NodePlan::Hidden) {
                continue;
            }
            let consumes_cell =
                !matches!(&plan, NodePlan::Node(render) if render.kind == RenderKind::Overlay);
            children.push(plan);
            if grid && consumes_cell {
                cell_spans.push(span);
                cell_paths.push(child_path.clone());
            }
        }
    }

    // Explicit grid placement (docs/ir-primitives.md, "Grid child
    // placement"): a declaration-authoritative grid with at least one
    // spanned child assigns every cell-consuming child a concrete cell —
    // explicit claims first, auto-placement flowing around them. An
    // auto-fit grid (a single adaptive track) resolves its column count
    // from the available width at layout time, so it never assigns cells
    // here; a span reaching it (only possible through a hole/ref the load
    // validator cannot see) is diagnosed and ignored.
    let mut grid_cells: Option<Vec<GridCell>> = None;
    if grid && !columns.is_empty() && cell_spans.iter().any(Option::is_some) {
        if is_single_adaptive_track(&columns) {
            diags.push(RenderDiagnostic::new(
                path,
                None,
                DiagnosticKind::InvalidGridSpan,
                "`span` is not honored on an auto-fit grid (a single adaptive track): the column count resolves from the available width at layout time",
            ));
        } else {
            let assignment = assign_grid_cells(&cell_spans, columns.len());
            for rejection in &assignment.rejected {
                let span = cell_spans[rejection.child];
                let message = match rejection.reason {
                    GridRejectionReason::ColumnOutOfRange => format!(
                        "`span` column {} exceeds the grid's {} declared columns; auto-placing the child",
                        span.and_then(|s| s.col).unwrap_or(0),
                        columns.len()
                    ),
                    GridRejectionReason::CellAlreadyClaimed => format!(
                        "`span` cell ({}, {}) is already claimed by another child's explicit span; auto-placing the child",
                        span.and_then(|s| s.col).unwrap_or(0),
                        span.and_then(|s| s.row).unwrap_or(0)
                    ),
                    GridRejectionReason::RowFull => format!(
                        "`span` row {} is fully occupied; auto-placing the child",
                        span.and_then(|s| s.row).unwrap_or(0)
                    ),
                };
                diags.push(RenderDiagnostic::new(
                    &cell_paths[rejection.child],
                    None,
                    DiagnosticKind::InvalidGridSpan,
                    message,
                ));
            }
            grid_cells = Some(assignment.cells);
        }
    }

    NodePlan::Node(NodeRender {
        node_path: path.to_string(),
        element_id: element_id.to_string(),
        kind,
        paint,
        width,
        height,
        min_width,
        max_width,
        min_height,
        max_height,
        text: None,
        image: None,
        layout: Some(BoxRender {
            layout,
            scroll,
            gap,
            padding,
            margin,
            align,
            justify,
            wrap,
            columns,
            row_gap,
            col_gap,
            grid_cells,
        }),
        stack,
        children,
    })
}

/// An overlay props struct with every field absent (the empty-map
/// sentinel case): an overlay node with no `props` key is all-defaults.
fn empty_overlay_props() -> OverlayProps {
    serde_json::from_str("{}").expect("all overlay props fields are optional")
}

/// Plan an `overlay` node (static paint only — no events, no focus
/// trap, no Esc handling): a box that escapes the flow, positioned
/// relative to the whole placement and painting above all sibling
/// content (docs/ir-primitives.md, `overlay`).
///
/// **Flow escape (recorded mechanism):** the plan tree cannot express
/// placement-relative geometry — a plan node always lays out inside its
/// parent — so the overlay plans INLINE at its declared position, marked
/// [`RenderKind::Overlay`], and [`hoist_overlays`] lifts it out of the
/// tree after planning; the conversion appends it as the last child of
/// the placement box inside an absolute full-placement wrapper. Because
/// that is its FINAL context, the overlay plans here as if it were
/// already a direct child of the placement viewport: `parent` is passed
/// as [`ParentCtx::Viewport`] to [`plan_box_like`], so sizing defaults
/// to FILL on both axes (a declared sizing prop still wins) and no stack
/// placement applies. The overlay's own children plan under its own
/// layout-derived context, laid out per its align/justify/padding props
/// (center/center in the catalog modal).
///
/// **Scrim (recorded decision):** the scrim is the resolved
/// `style.background` of the cascade — the catalog declares
/// `"style": {"background": "$color.overlay"}` (#141b248c). NO built-in
/// default scrim is invented when the style declares none: the scrim is
/// an explicit style declaration (like a container background), the
/// normative spec assigns the overlay no paint defaults, and the engine
/// never approximates an undeclared paint. An overlay without a
/// background paints no scrim quad; its children still paint.
///
/// **Layout defaults:** the documented box defaults
/// ([`CONTAINER_LAYOUT_DEFAULTS`]) apply below the node props — the
/// spec lists no overlay-specific layout defaults and the catalog
/// declares its centering explicitly.
///
/// **`anchor`:** popover-style anchoring to a trigger node is future
/// work. Its presence records a [`DiagnosticKind::UnsupportedOverlayAnchor`]
/// diagnostic and falls back to placement-relative covering (the prop is
/// still evaluated, so a broken ref keeps its own reference diagnostic).
///
/// **`dismissible` / `on_dismiss`:** not executed, no paint effect, no
/// diagnostic for their presence — `dismissible` is not even evaluated,
/// so a broken ref inside it stays silent (the same ignore policy as the
/// button `label` when children win).
#[allow(clippy::too_many_arguments)]
fn plan_overlay(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    _parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); an overlay with no props is all-defaults.
    let default_overlay: OverlayProps;
    let overlay: &OverlayProps = match &node.props {
        Props::Primitive(PrimitiveProps::Overlay(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_overlay = empty_overlay_props();
            &default_overlay
        }
        _ => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(node.kind.clone()),
                DiagnosticKind::UnsupportedNodeType,
                format!("`{}` carries mismatched props", node.kind),
            ));
            return NodePlan::Placeholder {
                element_id: element_id.to_string(),
                label: format!("unsupported: {}", node.kind),
            };
        }
    };

    // Popover anchoring is future work: identify the declared anchor and
    // fall back to placement-relative covering.
    if overlay.anchor.is_some() {
        let anchor = eval_opt_prop(ctx, &overlay.anchor, scope, path, diags);
        diags.push(RenderDiagnostic::new(
            path,
            Some(anchor.unwrap_or_else(|| node.kind.clone())),
            DiagnosticKind::UnsupportedOverlayAnchor,
            "overlay `anchor` (popover anchoring) is not implemented yet; \
             falling back to placement-relative covering",
        ));
    }

    // The overlay escapes the flow: plan it as a placement-viewport
    // child (fill-by-default sizing, no stack placement) — see the doc
    // comment above. `hoist_overlays` moves it to the placement level
    // after planning.
    plan_box_like(
        ctx,
        node,
        scope,
        path,
        element_id,
        &ParentCtx::Viewport,
        scale,
        RenderKind::Overlay,
        style,
        paint,
        BoxPropRefs::of_overlay(overlay),
        CONTAINER_LAYOUT_DEFAULTS,
        id_prefix,
        diags,
    )
}

/// A button props struct with every field absent (the empty-map
/// sentinel case): a button node with no `props` key is all-defaults.
fn empty_button_props() -> ButtonProps {
    serde_json::from_str("{}").expect("all button props fields are optional")
}

/// Plan a `button` node: a box — background/border/radius/opacity from
/// the resolved cascade, whose base layer is the built-in button
/// defaults of [`super::primitive_defaults`] — plus its convenience
/// label text child or its free children. Layout defaulting (row,
/// align/justify center, 8px/16px padding) comes from
/// [`primitive_defaults::BUTTON_LAYOUT_DEFAULTS`] below the node props;
/// the node sizing props still apply (width hugs by default, `fill`
/// stretches).
///
/// **Label-vs-children semantics (recorded decision — the normative
/// spec, docs/ir-primitives.md `button`, leaves it open):** when the
/// node declares children they paint (free composition) and the `label`
/// prop is ignored — not even evaluated, so a broken ref in an ignored
/// label stays silent; when it declares no children, `label` paints as
/// a synthetic centered text child at `<button path>/label` carrying
/// the button's resolved color and typography over the built-in label
/// defaults; when neither is present the button paints an empty box
/// with a [`DiagnosticKind::MissingPrimitiveContent`] diagnostic. A
/// declared-but-unresolvable label ref keeps its own reference
/// diagnostic and paints no label child. Declared children that all
/// render hidden still count as declared children (no label fallback) —
/// the author declared custom composition.
#[allow(clippy::too_many_arguments)]
fn plan_button(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); a button with no props is all-defaults.
    let default_button: ButtonProps;
    let button: &ButtonProps = match &node.props {
        Props::Primitive(PrimitiveProps::Button(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_button = empty_button_props();
            &default_button
        }
        _ => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(node.kind.clone()),
                DiagnosticKind::UnsupportedNodeType,
                format!("`{}` carries mismatched props", node.kind),
            ));
            return NodePlan::Placeholder {
                element_id: element_id.to_string(),
                label: format!("unsupported: {}", node.kind),
            };
        }
    };

    // The convenience label is decided up front (label-vs-children
    // semantics above). The synthetic child reads the button's planned
    // paint (post-cascade, scaled), so it is built before the paint
    // moves into the box planner.
    let label_child = if node.children.is_empty() {
        match &button.label {
            Some(prop) => ctx
                .eval_prop(scope, prop, path, diags)
                .map(|content| plan_button_label(ctx, content, path, scale, &paint, id_prefix)),
            None => {
                diags.push(RenderDiagnostic::new(
                    path,
                    Some(node.kind.clone()),
                    DiagnosticKind::MissingPrimitiveContent,
                    "button declares neither children nor a `label` prop; painting an empty box",
                ));
                None
            }
        }
    } else {
        // Children win: the label prop is ignored (not evaluated).
        None
    };

    let mut plan = plan_box_like(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        RenderKind::Button,
        style,
        paint,
        BoxPropRefs::of_button(button),
        primitive_defaults::BUTTON_LAYOUT_DEFAULTS,
        id_prefix,
        diags,
    );
    if let NodePlan::Node(render) = &mut plan
        && let Some(child) = label_child
    {
        render.children.push(child);
    }
    plan
}

/// Build the synthetic convenience-label child of a button: a text leaf
/// at `<button path>/label` carrying the button's resolved (post-
/// cascade, scaled) color and typography, with the built-in label
/// typography ([`primitive_defaults::BUTTON_LABEL_TYPOGRAPHY`]) as the
/// per-key fallback — a class/local `typography` composite or
/// `line-height` key always wins. The label hugs its content and the
/// button's row/center/center layout centers it. No font family is
/// defaulted: the system font applies unless the cascade set one (the
/// `typography` composite requires a family, so the defaults do not
/// fabricate one).
fn plan_button_label(
    ctx: &EvalContext,
    content: String,
    button_path: &str,
    scale: f32,
    button_paint: &PaintPlan,
    id_prefix: &str,
) -> NodePlan {
    let label_path = join_node_path(button_path, "label");
    let typo = button_paint.typography.clone().unwrap_or_default();
    let defaults = primitive_defaults::BUTTON_LABEL_TYPOGRAPHY;
    let font_size = typo.font_size.or(Some(scaled(defaults.font_size, scale)));
    let font_weight = typo.font_weight.or(Some(defaults.font_weight));
    let line_height = button_paint
        .line_height
        .or(typo.line_height)
        .or(Some(scaled(defaults.line_height, scale)));
    // The button cascade always resolves a label color (the built-in
    // defaults set one per variant); the neutral text fallback is
    // defense in depth only.
    let color = button_paint
        .color
        .unwrap_or_else(|| ctx.default_text_color());
    NodePlan::Node(NodeRender {
        node_path: label_path.clone(),
        element_id: namespaced_element_id(id_prefix, &label_path),
        kind: RenderKind::Text,
        paint: PaintPlan {
            color: Some(color),
            ..Default::default()
        },
        width: SizeSpec::Hug,
        height: SizeSpec::Hug,
        min_width: None,
        max_width: None,
        min_height: None,
        max_height: None,
        text: Some(TextRender {
            content,
            font_size,
            font_weight,
            line_height,
            font_family: typo.font_family,
            wrap: TextWrap::Wrap,
        }),
        image: None,
        layout: None,
        stack: None,
        children: Vec::new(),
    })
}

/// Plan a `text` leaf node.
#[allow(clippy::too_many_arguments)]
fn plan_text(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    let Props::Primitive(PrimitiveProps::Text(props)) = &node.props else {
        diags.push(RenderDiagnostic::new(
            path,
            Some(node.kind.clone()),
            DiagnosticKind::UnsupportedNodeType,
            format!("`{}` carries no typed text props", node.kind),
        ));
        return NodePlan::Placeholder {
            element_id: element_id.to_string(),
            label: format!("unsupported: {}", node.kind),
        };
    };
    let content = ctx
        .eval_prop(scope, &props.content, path, diags)
        .unwrap_or_else(|| "[unresolved]".to_string());

    // Wrapping mode (`text.wrap`): absent (or an unresolved hole/ref)
    // resolves to the documented default `wrap`, so existing documents
    // plan unchanged.
    let wrap = eval_opt_prop(ctx, &props.wrap, scope, path, diags).unwrap_or(TextWrap::Wrap);

    // Typography: the `size` prop (`$text.*`) and the `typography`
    // composite both carry a font size; the style composite wins when both
    // are set. The `line-height` style key wins over the composite's
    // `lineHeight`.
    let size_px = eval_opt_prop(ctx, &props.size, scope, path, diags).and_then(|token| {
        ctx.resolve_token_dimension(token.as_str(), path, diags)
            .map(|v| scaled(v, scale))
    });
    let typo = paint.typography.clone().unwrap_or_default();
    let font_size = typo.font_size.or(size_px);
    let line_height = paint.line_height.or(typo.line_height);
    let _ = style;

    let fill_by_default = matches!(parent, ParentCtx::Viewport);
    let width = plan_size(
        ctx,
        &props.width,
        scope,
        path,
        scale,
        fill_by_default,
        diags,
    );
    let height = plan_size(
        ctx,
        &props.height,
        scope,
        path,
        scale,
        fill_by_default,
        diags,
    );
    let min_width = plan_measure(ctx, &props.min_width, scope, path, scale, diags);
    let max_width = plan_measure(ctx, &props.max_width, scope, path, scale, diags);
    let min_height = plan_measure(ctx, &props.min_height, scope, path, scale, diags);
    let max_height = plan_measure(ctx, &props.max_height, scope, path, scale, diags);

    // A text leaf cannot declare a `position` prop (box props are box-only,
    // enforced at parse), so inside a stack it takes the default center
    // anchor.
    let stack = match parent {
        ParentCtx::Stack { stack_id } => Some(resolve_stack_placement(None, stack_id, scale)),
        _ => None,
    };

    let children = node
        .children
        .iter()
        .flat_map(|child| {
            let child_path = child_path(path, child);
            plan_node_multi(
                ctx,
                child,
                scope,
                &child_path,
                &ParentCtx::Leaf,
                scale,
                id_prefix,
                diags,
            )
        })
        .collect();

    NodePlan::Node(NodeRender {
        node_path: path.to_string(),
        element_id: element_id.to_string(),
        kind: RenderKind::Text,
        paint,
        width,
        height,
        min_width,
        max_width,
        min_height,
        max_height,
        text: Some(TextRender {
            content,
            font_size,
            font_weight: typo.font_weight,
            line_height,
            font_family: typo.font_family,
            wrap,
        }),
        image: None,
        layout: None,
        stack,
        children,
    })
}

// ------------------------------------------------------------------
// Image leaf (issue #36)
// ------------------------------------------------------------------

/// Plan one `image` node (issue #36): resolve `src` against the project's
/// assets root, load and decode PNG/JPEG, and carry the decoded image plus
/// the fit/crop/position props into the plan. The fit geometry itself
/// resolves at paint time against the laid-out bounds
/// ([`super::image_asset::fit_dest_rect`]).
///
/// Fallback policy (locked decisions): a src that is not a plain relative
/// path inside the assets root (absolute, URL/scheme, escaping), a missing
/// file, an unsupported format (only PNG/JPEG paint) or undecodable bytes
/// record a diagnostic and keep the identified placeholder — never a
/// fetch, never a panic. A resolvable image ALWAYS paints; a declared
/// `crop` the renderer had to clamp or ignore records
/// [`DiagnosticKind::InvalidImageCrop`] but does not block the paint.
///
/// Sizing follows the leaf pattern ([`plan_text`]) with one difference:
/// an image defaults to HUG on both axes everywhere (a replaced element
/// defaults to its intrinsic size, CSS-style), including at the viewport
/// root. `image.position` is the focal point, NOT a stack placement —
/// inside a stack the image takes the default center anchor like every
/// leaf (docs/ir-primitives.md).
#[allow(clippy::too_many_arguments)]
fn plan_image(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    let Props::Primitive(PrimitiveProps::Image(props)) = &node.props else {
        diags.push(RenderDiagnostic::new(
            path,
            Some(node.kind.clone()),
            DiagnosticKind::UnsupportedNodeType,
            format!("`{}` carries no typed image props", node.kind),
        ));
        return NodePlan::Placeholder {
            element_id: element_id.to_string(),
            label: format!("unsupported: {}", node.kind),
        };
    };
    let _ = style;

    /// The identified placeholder for a source that did not resolve,
    /// with its diagnostic already recorded.
    fn unresolved(element_id: &str, label: String) -> NodePlan {
        NodePlan::Placeholder {
            element_id: element_id.to_string(),
            label,
        }
    }

    let Some(src) = ctx.eval_prop(scope, &props.src, path, diags) else {
        // eval_prop already recorded the resolution diagnostic.
        return unresolved(element_id, "image: unresolved src".to_string());
    };
    let fit = eval_opt_prop(ctx, &props.fit, scope, path, diags).unwrap_or(ObjectFit::Fill);
    let crop = eval_opt_prop(ctx, &props.crop, scope, path, diags).map(|r| {
        (
            number_f32(r.x),
            number_f32(r.y),
            number_f32(r.width),
            number_f32(r.height),
        )
    });
    let position = eval_opt_prop(ctx, &props.position, scope, path, diags);

    let loaded = match image_asset::resolve_asset_path(ctx.assets_root(), &src)
        .and_then(|(asset_path, format)| image_asset::load_image(&asset_path, format))
    {
        Ok(loaded) => loaded,
        Err(err) => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(src.clone()),
                err.kind,
                err.message.clone(),
            ));
            let reason = match err.kind {
                DiagnosticKind::MissingImageAsset => "missing",
                DiagnosticKind::UnsupportedImageFormat => "unsupported format",
                DiagnosticKind::ImageDecodeFailed => "cannot decode",
                _ => "invalid src",
            };
            return unresolved(element_id, format!("image: {reason} '{src}'"));
        }
    };

    // Crop clamping never blocks the paint; an altered crop is diagnosed.
    let (source, crop_altered) = image_asset::clamp_crop(crop, loaded.size);
    if crop_altered {
        diags.push(RenderDiagnostic::new(
            path,
            Some(src.clone()),
            DiagnosticKind::InvalidImageCrop,
            format!(
                "image crop {:?} was clamped to the image bounds or ignored; the applied source region is {:?}",
                crop, source
            ),
        ));
    }

    // Replaced-element sizing: hug (the default) resolves to the
    // intrinsic size of the applied source region at conversion.
    let width = plan_size(ctx, &props.width, scope, path, scale, false, diags);
    let height = plan_size(ctx, &props.height, scope, path, scale, false, diags);
    let min_width = plan_measure(ctx, &props.min_width, scope, path, scale, diags);
    let max_width = plan_measure(ctx, &props.max_width, scope, path, scale, diags);
    let min_height = plan_measure(ctx, &props.min_height, scope, path, scale, diags);
    let max_height = plan_measure(ctx, &props.max_height, scope, path, scale, diags);

    // `image.position` is the focal point, not a stack placement: inside
    // a stack the image takes the default center anchor like every leaf.
    let stack = match parent {
        ParentCtx::Stack { stack_id } => Some(resolve_stack_placement(None, stack_id, scale)),
        _ => None,
    };

    // Invalid IR can attach children to an image leaf; stay total and
    // plan them under a leaf parent, like plan_text does.
    let children = node
        .children
        .iter()
        .flat_map(|child| {
            let child_path = child_path(path, child);
            plan_node_multi(
                ctx,
                child,
                scope,
                &child_path,
                &ParentCtx::Leaf,
                scale,
                id_prefix,
                diags,
            )
        })
        .collect();

    NodePlan::Node(NodeRender {
        node_path: path.to_string(),
        element_id: element_id.to_string(),
        kind: RenderKind::Image,
        paint,
        width,
        height,
        min_width,
        max_width,
        min_height,
        max_height,
        text: None,
        image: Some(ImageRender {
            image: loaded.render,
            image_size: loaded.size,
            source,
            fit,
            position,
        }),
        layout: None,
        stack,
        children,
    })
}

// ------------------------------------------------------------------
// Leaf controls: text_input + select (static initial paint)
// ------------------------------------------------------------------

/// The sizing prop block of a leaf control as field references (the
/// `sizing` block every primitive carries). `text_input`/`select` are
/// LEAF primitives — their props carry ONLY this block (no box block),
/// which is why they plan through [`plan_leaf_control`] rather than
/// [`plan_box_like`].
struct SizingPropRefs<'a> {
    width: &'a Option<Prop<Size>>,
    height: &'a Option<Prop<Size>>,
    min_width: &'a Option<Prop<Measure>>,
    max_width: &'a Option<Prop<Measure>>,
    min_height: &'a Option<Prop<Measure>>,
    max_height: &'a Option<Prop<Measure>>,
}

impl<'a> SizingPropRefs<'a> {
    fn of_text_input(props: &'a TextInputProps) -> Self {
        Self {
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }

    fn of_select(props: &'a SelectProps) -> Self {
        Self {
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }

    fn of_slider(props: &'a SliderProps) -> Self {
        Self {
            width: &props.width,
            height: &props.height,
            min_width: &props.min_width,
            max_width: &props.max_width,
            min_height: &props.min_height,
            max_height: &props.max_height,
        }
    }
}

/// A text_input props struct with every field absent (the empty-map
/// sentinel case): a text_input node with no `props` key is all-defaults.
fn empty_text_input_props() -> TextInputProps {
    serde_json::from_str("{}").expect("all text_input props fields are optional")
}

/// A select props struct with every field absent (the empty-map
/// sentinel case): a select node with no `props` key is all-defaults.
fn empty_select_props() -> SelectProps {
    serde_json::from_str("{}").expect("all select props fields are optional")
}

/// A checkbox props struct with every field absent (the empty-map
/// sentinel case): a checkbox node with no `props` key is all-defaults.
fn empty_checkbox_props() -> CheckboxProps {
    serde_json::from_str("{}").expect("all checkbox props fields are optional")
}

/// A switch props struct with every field absent (the empty-map
/// sentinel case): a switch node with no `props` key is all-defaults.
fn empty_switch_props() -> SwitchProps {
    serde_json::from_str("{}").expect("all switch props fields are optional")
}

/// A slider props struct with every field absent (the empty-map
/// sentinel case): a slider node with no `props` key is all-defaults.
fn empty_slider_props() -> SliderProps {
    serde_json::from_str("{}").expect("all slider props fields are optional")
}

/// The painted string of a bound control value: a string paints raw;
/// the other scalars paint their JSON literal (`60`, `1.5`, `true`); a
/// composite (map/list) is not paintable content (`None`). Non-finite
/// floats cannot arrive from JSON and are treated as unpaintable here —
/// defense in depth, never a panic.
fn control_value_string(value: &IrValue) -> Option<String> {
    match value {
        IrValue::Str(text) => Some(text.clone()),
        IrValue::Float(f) if !f.is_finite() => None,
        IrValue::Map(_) | IrValue::List(_) => None,
        other => serde_json::to_string(other).ok(),
    }
}

/// Mask a password value for painting: one U+2022 BULLET per character
/// (recorded decision — chars, not bytes, so a multi-byte character
/// still masks to exactly one bullet; the static paint never reveals
/// more than the character count, matching native secure fields).
fn mask_password(value: &str) -> String {
    "\u{2022}".repeat(value.chars().count())
}

/// Build the synthetic content child of a leaf control (`text_input` /
/// `select`): a text leaf at `<control path>/content` carrying the given
/// content color, with the control's resolved (post-cascade, scaled)
/// typography over the built-in content font size
/// ([`primitive_defaults::INPUT_CONTENT_FONT_SIZE`]) as the per-key
/// fallback — a class/local `typography` composite or `line-height` key
/// always wins. No weight/line-height is defaulted (the design
/// reference's `.input` rule sets neither). The child hugs its content;
/// the control's box layout positions it.
fn plan_control_content(
    content: String,
    color: Rgba,
    control_path: &str,
    scale: f32,
    control_paint: &PaintPlan,
    id_prefix: &str,
) -> NodePlan {
    let content_path = join_node_path(control_path, "content");
    let typo = control_paint.typography.clone().unwrap_or_default();
    NodePlan::Node(NodeRender {
        node_path: content_path.clone(),
        element_id: namespaced_element_id(id_prefix, &content_path),
        kind: RenderKind::Text,
        paint: PaintPlan {
            color: Some(color),
            ..Default::default()
        },
        width: SizeSpec::Hug,
        height: SizeSpec::Hug,
        min_width: None,
        max_width: None,
        min_height: None,
        max_height: None,
        text: Some(TextRender {
            content,
            font_size: typo.font_size.or(Some(scaled(
                primitive_defaults::INPUT_CONTENT_FONT_SIZE,
                scale,
            ))),
            font_weight: typo.font_weight,
            line_height: control_paint.line_height.or(typo.line_height),
            font_family: typo.font_family,
            wrap: TextWrap::Wrap,
        }),
        image: None,
        layout: None,
        stack: None,
        children: Vec::new(),
    })
}

/// Build the placeholder content child of a leaf control: the
/// `placeholder` prop evaluated in scope, painted in the built-in
/// placeholder color ([`primitive_defaults::resolve_placeholder_color`]
/// — `$color.muted`, not a cascade key). An absent prop yields no
/// content child (an empty control paints its chrome only — not a
/// finding); an unresolvable prop ref keeps its own reference diagnostic
/// and paints no child; an empty placeholder string paints nothing.
#[allow(clippy::too_many_arguments)]
fn plan_placeholder_content(
    ctx: &EvalContext,
    placeholder: &Option<Prop<String>>,
    scope: &EvalScope,
    path: &str,
    scale: f32,
    control_paint: &PaintPlan,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> Option<NodePlan> {
    let text = ctx.eval_prop(scope, placeholder.as_ref()?, path, diags)?;
    if text.is_empty() {
        return None;
    }
    let color = primitive_defaults::resolve_placeholder_color(
        &|token| ctx.themes().resolve_token(ctx.theme_ref(), token),
        path,
        diags,
    );
    Some(plan_control_content(
        text,
        color,
        path,
        scale,
        control_paint,
        id_prefix,
    ))
}

/// The shared leaf-control planner: a chrome box (the post-cascade
/// paint, whose base layer is the built-in defaults of
/// [`super::primitive_defaults`]) plus its synthetic content children.
///
/// `text_input`/`select`/`slider` carry no box prop block, so the box
/// render is built here from the per-primitive layout defaults:
/// `style.align` / `style.justify` sit above the defaults (the same
/// cascade position [`plan_box_like`] gives them), the padding and gap
/// defaults apply (leaves declare no padding/gap props), and the sizing
/// props resolve through the shared helpers. **Width defaults to FILL
/// when unspecified** (recorded decision: the design reference's
/// `.input` rule is `display: block; width: 100%` — inputs are
/// block-level fill controls, not hug-content widgets, and the fixture
/// inputs carry no width prop inside column field parents where fill
/// stretches to the field width); height hugs. A declared sizing prop
/// always wins. `min_height_default` (the multiline 96px) applies only
/// when the node declares NO `min_height` prop — a declared-but-
/// unresolvable ref keeps its diagnostic and no default, like every box
/// default. `content_children` are the control's synthetic children
/// (the content text of `text_input`/`select`; the fill/thumb/remainder
/// tiling of `slider`), planned before any declared children.
#[allow(clippy::too_many_arguments)]
fn plan_leaf_control(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    kind: RenderKind,
    style: &ResolvedStyle,
    paint: PaintPlan,
    sizing: SizingPropRefs,
    defaults: PrimitiveLayoutDefaults,
    min_height_default: Option<f32>,
    content_children: Vec<NodePlan>,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    let align = style.align.unwrap_or(defaults.align);
    let justify = style.justify.unwrap_or(defaults.justify);

    let width = plan_size(ctx, sizing.width, scope, path, scale, true, diags);
    let height = plan_size(ctx, sizing.height, scope, path, scale, false, diags);
    let min_width = plan_measure(ctx, sizing.min_width, scope, path, scale, diags);
    let max_width = plan_measure(ctx, sizing.max_width, scope, path, scale, diags);
    let min_height = if sizing.min_height.is_some() {
        plan_measure(ctx, sizing.min_height, scope, path, scale, diags)
    } else {
        min_height_default.map(|v| scaled(v, scale))
    };
    let max_height = plan_measure(ctx, sizing.max_height, scope, path, scale, diags);

    // Leaf controls carry no `position` prop: inside a stack parent they
    // take the default center anchor, like a text leaf.
    let stack = match parent {
        ParentCtx::Stack { stack_id } => Some(resolve_stack_placement(None, stack_id, scale)),
        _ => None,
    };

    // Invalid IR can attach children to a leaf control (validation
    // rejects them); the renderer stays total and plans them under a
    // leaf parent context, below the control's own content. Hidden plans
    // are filtered like on every box.
    let mut children: Vec<NodePlan> = content_children;
    children.extend(
        node.children
            .iter()
            .flat_map(|child| {
                let child_path = child_path(path, child);
                plan_node_multi(
                    ctx,
                    child,
                    scope,
                    &child_path,
                    &ParentCtx::Leaf,
                    scale,
                    id_prefix,
                    diags,
                )
            })
            .filter(|plan| !matches!(plan, NodePlan::Hidden)),
    );

    NodePlan::Node(NodeRender {
        node_path: path.to_string(),
        element_id: element_id.to_string(),
        kind,
        paint,
        width,
        height,
        min_width,
        max_width,
        min_height,
        max_height,
        text: None,
        image: None,
        layout: Some(BoxRender {
            layout: defaults.layout,
            scroll: Scroll::None,
            gap: defaults.gap.map(|v| scaled(v, scale)),
            padding: defaults.padding.map(|v| scaled(v, scale)),
            margin: [0.0; 4],
            align,
            justify,
            wrap: false,
            columns: Vec::new(),
            row_gap: None,
            col_gap: None,
            grid_cells: None,
        }),
        stack,
        children,
    })
}

/// Plan a `text_input` node (static initial paint): a chrome box —
/// background/border/radius/opacity from the resolved cascade, whose
/// base layer is the built-in `.input` defaults of
/// [`super::primitive_defaults`] — plus a synthetic content text child.
///
/// **Content decision (recorded decisions):** the two-way `value`
/// binding's initial value ([`InitialControlState`]) paints as the
/// content — `password` input_types masked ([`mask_password`]), every
/// other type the raw scalar string. An EMPTY string value paints the
/// placeholder (empty means no content, matching every native input;
/// unlike a `select`, whose value is a key into the option list and can
/// legitimately be the empty string). Unbound or unresolvable values
/// paint the placeholder too — the binding-read diagnostics were already
/// recorded upstream in `initial_control_state`. A bound value resolving
/// to a composite (map/list) records a [`DiagnosticKind::TypeMismatch`]
/// and paints the placeholder. The `validator` prop is NOT executed
/// (Rhai is out of scope): the invalid state is not painted and the mere
/// presence of a validator records no diagnostic. `readonly`/`disabled`
/// paint through the cascade base (alt chrome; disabled + opacity), so
/// the content child simply carries the resolved paint color.
#[allow(clippy::too_many_arguments)]
fn plan_text_input(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    control: &InitialControlState,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); a text_input with no props is all-defaults.
    let default_input: TextInputProps;
    let input: &TextInputProps = match &node.props {
        Props::Primitive(PrimitiveProps::TextInput(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_input = empty_text_input_props();
            &default_input
        }
        _ => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(node.kind.clone()),
                DiagnosticKind::UnsupportedNodeType,
                format!("`{}` carries mismatched props", node.kind),
            ));
            return NodePlan::Placeholder {
                element_id: element_id.to_string(),
                label: format!("unsupported: {}", node.kind),
            };
        }
    };

    let multiline = eval_opt_prop(ctx, &input.multiline, scope, path, diags).unwrap_or(false);
    let input_type =
        eval_opt_prop(ctx, &input.input_type, scope, path, diags).unwrap_or(InputType::Text);

    let placeholder_child = |diags: &mut RenderDiagnostics| {
        plan_placeholder_content(
            ctx,
            &input.placeholder,
            scope,
            path,
            scale,
            &paint,
            id_prefix,
            diags,
        )
    };
    let content_child = match control.value() {
        Some(value) => match control_value_string(value) {
            Some(text) if !text.is_empty() => {
                let painted = if input_type == InputType::Password {
                    mask_password(&text)
                } else {
                    text
                };
                // The cascade always resolves a content color (the
                // built-in defaults set one; readonly/disabled paint
                // muted); the neutral fallback is defense in depth only.
                let color = paint.color.unwrap_or_else(|| ctx.default_text_color());
                Some(plan_control_content(
                    painted, color, path, scale, &paint, id_prefix,
                ))
            }
            Some(_) => placeholder_child(diags),
            None => {
                diags.push(RenderDiagnostic::new(
                    path,
                    node.bindings.get("value").cloned(),
                    DiagnosticKind::TypeMismatch,
                    "the bound `value` resolved to a composite (map/list); a text_input paints \
                     scalar content — painting the placeholder",
                ));
                placeholder_child(diags)
            }
        },
        None => placeholder_child(diags),
    };

    let (defaults, min_height_default) = if multiline {
        (
            primitive_defaults::TEXT_INPUT_MULTILINE_LAYOUT_DEFAULTS,
            Some(primitive_defaults::TEXT_INPUT_MULTILINE_MIN_HEIGHT),
        )
    } else {
        (primitive_defaults::TEXT_INPUT_LAYOUT_DEFAULTS, None)
    };
    plan_leaf_control(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        RenderKind::TextInput,
        style,
        paint,
        SizingPropRefs::of_text_input(input),
        defaults,
        min_height_default,
        content_child.into_iter().collect(),
        id_prefix,
        diags,
    )
}

/// Resolve the closed control's option list to `(value, label)` pairs
/// (docs/ir-primitives.md `select`; [`SelectOptions`]): inline items, a
/// plain data ref of `{value, label}` records, or the
/// over/as/value/label mapping (over a data ref or over inline items).
///
/// The option LIST itself is not painted (closed control; the open state
/// is dynamic future work) — the list resolves only to find the bound
/// value's label. Unresolvable refs keep the diagnostics
/// [`EvalContext::eval_reference`] records; shape failures record
/// [`DiagnosticKind::TypeMismatch`] and skip the offending item, and a
/// broken source yields an empty list (so the placeholder paints). The
/// mapped `template` is never evaluated (`@option.*` template refs remain
/// unsupported per the existing diagnostic) and the `disabled` mapping is
/// not read (open-list state).
fn resolve_select_options(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    diags: &mut RenderDiagnostics,
) -> Vec<(IrValue, String)> {
    let Some(options) = &node.options else {
        return Vec::new();
    };
    match options {
        SelectOptions::Inline { items } => items
            .iter()
            .map(|item| (item.value.clone(), item.label.clone()))
            .collect(),
        SelectOptions::Ref(reference) => {
            let Some(source) = ctx.eval_reference(scope, reference, path, diags) else {
                return Vec::new();
            };
            let IrValue::List(items) = source else {
                diags.push(RenderDiagnostic::new(
                    path,
                    Some(reference.clone()),
                    DiagnosticKind::TypeMismatch,
                    format!("select options `{reference}` resolved to a non-list value"),
                ));
                return Vec::new();
            };
            items
                .iter()
                .filter_map(|item| ref_form_option(item, reference, path, diags))
                .collect()
        }
        SelectOptions::Mapped {
            over,
            items,
            alias,
            value,
            label,
            ..
        } => {
            let source: Vec<IrValue> = if let Some(over) = over {
                match ctx.eval_reference(scope, over, path, diags) {
                    Some(IrValue::List(list)) => list,
                    Some(_) => {
                        diags.push(RenderDiagnostic::new(
                            path,
                            Some(over.clone()),
                            DiagnosticKind::TypeMismatch,
                            format!("select options `over` `{over}` resolved to a non-list value"),
                        ));
                        return Vec::new();
                    }
                    None => return Vec::new(),
                }
            } else if let Some(items) = items {
                items.iter().map(select_item_record).collect()
            } else {
                diags.push(RenderDiagnostic::new(
                    path,
                    None,
                    DiagnosticKind::InvalidComposite,
                    "mapped select options declare neither `over` nor `items`; no options resolve",
                ));
                return Vec::new();
            };
            source
                .iter()
                .filter_map(|item| {
                    let mut item_scope = scope.clone();
                    item_scope.push_alias(alias.clone(), item.clone());
                    let option_value = ctx.eval_reference(&item_scope, value, path, diags)?;
                    let option_label = ctx.eval_reference(&item_scope, label, path, diags)?;
                    match option_label {
                        IrValue::Str(text) => Some((option_value, text)),
                        other => {
                            diags.push(RenderDiagnostic::new(
                                path,
                                Some(label.clone()),
                                DiagnosticKind::TypeMismatch,
                                format!(
                                    "select option label `{label}` resolved to a non-string value ({})",
                                    super::eval::shape(&other)
                                ),
                            ));
                            None
                        }
                    }
                })
                .collect()
        }
    }
}

/// One `{value, label}` record of the plain-ref options form; a record
/// missing either field (or holding a non-string label) is skipped with
/// a [`DiagnosticKind::TypeMismatch`].
fn ref_form_option(
    item: &IrValue,
    reference: &str,
    path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<(IrValue, String)> {
    let IrValue::Map(record) = item else {
        diags.push(RenderDiagnostic::new(
            path,
            Some(reference.to_string()),
            DiagnosticKind::TypeMismatch,
            "a select options record is not a {value, label} map; skipping the item",
        ));
        return None;
    };
    let value = record.get("value").cloned();
    let label = record.get("label").cloned();
    match (value, label) {
        (Some(value), Some(IrValue::Str(label))) => Some((value, label)),
        _ => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(reference.to_string()),
                DiagnosticKind::TypeMismatch,
                "a select options record is missing its `value`/`label` fields (label must be \
                 a string); skipping the item",
            ));
            None
        }
    }
}

/// The record form of one inline [`SelectItem`], so the mapped form can
/// run its value/label expressions over inline items exactly like over a
/// data ref.
fn select_item_record(item: &SelectItem) -> IrValue {
    let mut record = std::collections::BTreeMap::from([
        ("value".to_string(), item.value.clone()),
        ("label".to_string(), IrValue::Str(item.label.clone())),
    ]);
    if let Some(disabled) = item.disabled {
        record.insert("disabled".to_string(), IrValue::Bool(disabled));
    }
    IrValue::Map(record)
}

/// Plan a `select` node (closed static control): the same chrome box as
/// a `text_input` plus a synthetic content text child.
///
/// **Content decision (recorded decisions):** the option whose value
/// EQUALS the bound initial value ([`InitialControlState`], typed
/// equality — `Int(1)` and `Str("1")` are distinct, like repeat keys)
/// paints its label in the resolved content color; no value or no match
/// paints the placeholder in the built-in muted color (a no-match is a
/// legitimate empty selection, not a finding). Unlike a `text_input`,
/// the empty string IS a matchable value here — a select's value is a
/// key into the option list, and the fixture's mapped options carry an
/// explicit `{value: "", label: "Select a role…"}` prompt option. The
/// option list itself is not painted (closed control).
#[allow(clippy::too_many_arguments)]
fn plan_select(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    control: &InitialControlState,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); a select with no props is all-defaults.
    let default_select: SelectProps;
    let select: &SelectProps = match &node.props {
        Props::Primitive(PrimitiveProps::Select(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_select = empty_select_props();
            &default_select
        }
        _ => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(node.kind.clone()),
                DiagnosticKind::UnsupportedNodeType,
                format!("`{}` carries mismatched props", node.kind),
            ));
            return NodePlan::Placeholder {
                element_id: element_id.to_string(),
                label: format!("unsupported: {}", node.kind),
            };
        }
    };

    let options = resolve_select_options(ctx, node, scope, path, diags);
    let placeholder_child = |diags: &mut RenderDiagnostics| {
        plan_placeholder_content(
            ctx,
            &select.placeholder,
            scope,
            path,
            scale,
            &paint,
            id_prefix,
            diags,
        )
    };
    let content_child = match control.value() {
        Some(bound) => match options.iter().find(|(value, _)| value == bound) {
            Some((_, label)) => {
                let color = paint.color.unwrap_or_else(|| ctx.default_text_color());
                Some(plan_control_content(
                    label.clone(),
                    color,
                    path,
                    scale,
                    &paint,
                    id_prefix,
                ))
            }
            None => placeholder_child(diags),
        },
        None => placeholder_child(diags),
    };

    plan_leaf_control(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        RenderKind::Select,
        style,
        paint,
        SizingPropRefs::of_select(select),
        primitive_defaults::SELECT_LAYOUT_DEFAULTS,
        None,
        content_child.into_iter().collect(),
        id_prefix,
        diags,
    )
}

// ------------------------------------------------------------------
// Composite controls: checkbox + radio + switch + slider (static paint)
// ------------------------------------------------------------------

/// The frame-theme token resolver of one planning pass, bound to the
/// effective theme ref — the same closure `presentation` wires for the
/// cascade base. The composite controls' built-in shape defaults resolve
/// through it with literal fallbacks (absent optional tokens silent,
/// genuinely broken refs diagnosed — the [`super::primitive_defaults`]
/// policy).
fn frame_resolver<'c>(
    ctx: &'c EvalContext<'_>,
) -> impl Fn(&str) -> Result<IrValue, TokenError> + 'c {
    move |token: &str| ctx.themes().resolve_token(ctx.theme_ref(), token)
}

/// Scale a resolved built-in border into a [`BorderPaint`].
fn shape_border(border: &ResolvedBorder, scale: f32) -> BorderPaint {
    BorderPaint {
        color: border.color,
        widths: border.widths.map(|w| scaled(w, scale)),
        style: border.style,
    }
}

/// A minimal box layout for a synthetic shape child: no scroll, gap,
/// columns or wrap; the given layout/align/justify with logical-px
/// padding and margin (scaled here, like every planned metric).
fn shape_layout(
    layout: Layout,
    align: Align,
    justify: Justify,
    padding: [f32; 4],
    margin: [f32; 4],
    scale: f32,
) -> BoxRender {
    BoxRender {
        layout,
        scroll: Scroll::None,
        gap: None,
        padding: padding.map(|v| scaled(v, scale)),
        margin: margin.map(|v| scaled(v, scale)),
        align,
        justify,
        wrap: false,
        columns: Vec::new(),
        row_gap: None,
        col_gap: None,
        grid_cells: None,
    }
}

/// Build one synthetic shape child of a composite control (the indicator
/// box, circle, dot, track, knob, fill, thumb, remainder): a painted box
/// leaf at `<control path>/<shape>` with no text of its own.
///
/// Synthetic children carry no cascade of their own — their paint is the
/// built-in defaults the planner resolved directly (the same policy as
/// the leaf-control placeholder color), so classes/local style never
/// repaint the indicator shapes; the control node's own cascade carries
/// the label color and the disabled group opacity, which the paint
/// engine accumulates down to every child at conversion. They convert
/// through the existing box/text/stack arms — no new `ProtoNode` shapes
/// or walker arms.
#[allow(clippy::too_many_arguments)]
fn plan_shape_child(
    shape_path: &str,
    id_prefix: &str,
    width: SizeSpec,
    height: SizeSpec,
    paint: PaintPlan,
    layout: Option<BoxRender>,
    stack: Option<StackPlacement>,
    children: Vec<NodePlan>,
) -> NodePlan {
    NodePlan::Node(NodeRender {
        node_path: shape_path.to_string(),
        element_id: namespaced_element_id(id_prefix, shape_path),
        kind: RenderKind::Container,
        paint,
        width,
        height,
        min_width: None,
        max_width: None,
        min_height: None,
        max_height: None,
        text: None,
        image: None,
        layout,
        stack,
        children,
    })
}

/// Build the synthetic convenience-label child of a toggle control
/// (`checkbox`/`switch`): a text leaf at `<control path>/label` carrying
/// the control's resolved (post-cascade, scaled) color — the cascade
/// base sets `$color.text`, so a class/local style repaints the label
/// per key, like on a button — with the built-in control label font size
/// ([`primitive_defaults::CONTROL_LABEL_FONT_SIZE`], the `.choice`
/// rule's 0.92rem) as the per-key fallback. No weight/line-height is
/// defaulted (the `.choice` rule sets neither). The label hugs its
/// content; the control's row/center layout positions it beside the
/// indicator with the built-in 8px gap.
fn plan_toggle_label(
    ctx: &EvalContext,
    content: String,
    control_path: &str,
    scale: f32,
    control_paint: &PaintPlan,
    id_prefix: &str,
) -> NodePlan {
    let label_path = join_node_path(control_path, "label");
    let typo = control_paint.typography.clone().unwrap_or_default();
    // The toggle cascade always resolves a label color (the built-in
    // base sets `$color.text`); the neutral text fallback is defense in
    // depth only.
    let color = control_paint
        .color
        .unwrap_or_else(|| ctx.default_text_color());
    NodePlan::Node(NodeRender {
        node_path: label_path.clone(),
        element_id: namespaced_element_id(id_prefix, &label_path),
        kind: RenderKind::Text,
        paint: PaintPlan {
            color: Some(color),
            ..Default::default()
        },
        width: SizeSpec::Hug,
        height: SizeSpec::Hug,
        min_width: None,
        max_width: None,
        min_height: None,
        max_height: None,
        text: Some(TextRender {
            content,
            font_size: typo.font_size.or(Some(scaled(
                primitive_defaults::CONTROL_LABEL_FONT_SIZE,
                scale,
            ))),
            font_weight: typo.font_weight,
            line_height: control_paint.line_height.or(typo.line_height),
            font_family: typo.font_family,
            wrap: TextWrap::Wrap,
        }),
        image: None,
        layout: None,
        stack: None,
        children: Vec::new(),
    })
}

/// Build the check glyph child of a checked checkbox: the text leaf
/// U+2713 CHECK MARK ([`primitive_defaults::CHECKBOX_GLYPH`]) at the
/// built-in glyph size with the line height equal to the font size (so
/// the leaf hugs inside the box's inner edge), in the resolved
/// `$color.on-accent` color. The indicator box's center/center column
/// layout centers it. Recorded decision: the design reference relies on
/// the native control's checkmark, which the IR carried no measure for —
/// the glyph choice and size are engine approximations, documented here
/// and in CHANGELOG.md.
fn plan_check_glyph(box_path: &str, id_prefix: &str, scale: f32, color: Rgba) -> NodePlan {
    let glyph_path = join_node_path(box_path, "glyph");
    NodePlan::Node(NodeRender {
        node_path: glyph_path.clone(),
        element_id: namespaced_element_id(id_prefix, &glyph_path),
        kind: RenderKind::Text,
        paint: PaintPlan {
            color: Some(color),
            ..Default::default()
        },
        width: SizeSpec::Hug,
        height: SizeSpec::Hug,
        min_width: None,
        max_width: None,
        min_height: None,
        max_height: None,
        text: Some(TextRender {
            content: primitive_defaults::CHECKBOX_GLYPH.to_string(),
            font_size: Some(scaled(primitive_defaults::CHECKBOX_GLYPH_FONT_SIZE, scale)),
            font_weight: None,
            line_height: Some(scaled(primitive_defaults::CHECKBOX_GLYPH_FONT_SIZE, scale)),
            font_family: None,
            wrap: TextWrap::Wrap,
        }),
        image: None,
        layout: None,
        stack: None,
        children: Vec::new(),
    })
}

/// The mismatched-props placeholder of a control node (defensive
/// totality: the type-directed props parser rejects a mismatched tag at
/// load, so real input never reaches this arm).
fn mismatched_props_placeholder(
    node: &Node,
    path: &str,
    element_id: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    diags.push(RenderDiagnostic::new(
        path,
        Some(node.kind.clone()),
        DiagnosticKind::UnsupportedNodeType,
        format!("`{}` carries mismatched props", node.kind),
    ));
    NodePlan::Placeholder {
        element_id: element_id.to_string(),
        label: format!("unsupported: {}", node.kind),
    }
}

/// Plan a `checkbox` node (static initial paint): a row box — layout
/// defaulting from [`primitive_defaults::TOGGLE_LAYOUT_DEFAULTS`] below
/// the node props — painting the indicator box as a synthetic first
/// child and the convenience label beside it.
///
/// **Indicator (recorded decisions):** a 15x15px box
/// ([`primitive_defaults::CHECKBOX_BOX_SIZE`]), 1px `$border.strong`
/// border, `$color.surface` background, literal 3px corner radius (no
/// `$radius.*` token is designated for it). When the resolved initial
/// `checked` state ([`InitialControlState`]) is true, the box paints
/// `$color.primary` background and border plus the check glyph — a text
/// child U+2713 CHECK MARK at a built-in 11px in `$color.on-accent`,
/// centered by the box's own center/center column layout. The shape
/// colors resolve through the frame theme with literal fallbacks.
///
/// **Label-vs-children semantics (consistent with [`plan_button`]):**
/// the indicator always paints — it is the control's chrome, like the
/// button's own box; when the node declares children they paint beside
/// it and the `label` prop is ignored — not even evaluated, so a broken
/// ref in an ignored label stays silent; with no children, `label`
/// paints as a synthetic text child at `<path>/label`; with neither, a
/// [`DiagnosticKind::MissingPrimitiveContent`] diagnostic records the
/// empty content. Disabled paints the whole control at
/// [`primitive_defaults::CONTROL_DISABLED_OPACITY`] through the cascade
/// base (the group opacity accumulates down to every child at
/// conversion).
#[allow(clippy::too_many_arguments)]
fn plan_checkbox(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    control: &InitialControlState,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); a checkbox with no props is all-defaults.
    let default_checkbox: CheckboxProps;
    let checkbox: &CheckboxProps = match &node.props {
        Props::Primitive(PrimitiveProps::Checkbox(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_checkbox = empty_checkbox_props();
            &default_checkbox
        }
        _ => return mismatched_props_placeholder(node, path, element_id, diags),
    };

    let checked = control.checked().unwrap_or(false);
    let resolver = frame_resolver(ctx);
    let shapes =
        primitive_defaults::resolve_checkbox_shape_defaults(checked, &resolver, path, diags);

    // The indicator box child: fixed 15x15 with a center/center column
    // layout so the check glyph centers inside it when checked.
    let box_path = join_node_path(path, "box");
    let glyph = shapes
        .glyph_color
        .map(|color| plan_check_glyph(&box_path, id_prefix, scale, color));
    let indicator = plan_shape_child(
        &box_path,
        id_prefix,
        SizeSpec::Fixed(scaled(primitive_defaults::CHECKBOX_BOX_SIZE, scale)),
        SizeSpec::Fixed(scaled(primitive_defaults::CHECKBOX_BOX_SIZE, scale)),
        PaintPlan {
            background: Some(Background::Color(shapes.box_background)),
            border: Some(shape_border(&shapes.box_border, scale)),
            radius: Some(scaled(primitive_defaults::CHECKBOX_BOX_RADIUS, scale)),
            ..Default::default()
        },
        Some(shape_layout(
            Layout::Column,
            Align::Center,
            Justify::Center,
            [0.0; 4],
            [0.0; 4],
            scale,
        )),
        None,
        glyph.into_iter().collect(),
    );

    // The convenience label is decided up front (label-vs-children
    // semantics above). The synthetic child reads the control's planned
    // paint (post-cascade, scaled), so it is built before the paint
    // moves into the box planner.
    let label_child = if node.children.is_empty() {
        match &checkbox.label {
            Some(prop) => ctx
                .eval_prop(scope, prop, path, diags)
                .map(|content| plan_toggle_label(ctx, content, path, scale, &paint, id_prefix)),
            None => {
                diags.push(RenderDiagnostic::new(
                    path,
                    Some(node.kind.clone()),
                    DiagnosticKind::MissingPrimitiveContent,
                    "checkbox declares neither children nor a `label` prop; painting the \
                     indicator box only",
                ));
                None
            }
        }
    } else {
        // Children win: the label prop is ignored (not evaluated).
        None
    };

    let mut plan = plan_box_like(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        RenderKind::Checkbox,
        style,
        paint,
        BoxPropRefs::of_checkbox(checkbox),
        primitive_defaults::TOGGLE_LAYOUT_DEFAULTS,
        id_prefix,
        diags,
    );
    if let NodePlan::Node(render) = &mut plan {
        // The indicator paints first; the label (or the declared
        // children) beside it in the row.
        let mut children = vec![indicator];
        children.extend(label_child);
        children.append(&mut render.children);
        render.children = children;
    }
    plan
}

/// Plan a `radio` node (static initial paint): a row box — layout
/// defaulting from [`primitive_defaults::TOGGLE_LAYOUT_DEFAULTS`] below
/// the node props — painting the indicator circle as a synthetic first
/// child and the label children beside it.
///
/// **Indicator (recorded decisions):** a 15x15px circle
/// ([`primitive_defaults::RADIO_CIRCLE_SIZE`], radius `$radius.full`),
/// 1px `$border.strong` border, `$color.surface` background. Checked
/// when the bound initial value ([`InitialControlState`]) EQUALS the
/// props `value` — typed equality (`Int(1)` and `Str("1")` are distinct,
/// like select options and repeat keys); an inner ~7px dot
/// ([`primitive_defaults::RADIO_DOT_SIZE`], radius full) in
/// `$color.primary` paints centered inside the circle (its center/
/// center column layout). An absent or unresolvable value binding (or
/// value prop) paints unchecked — the upstream binding read records any
/// diagnostic; the planner adds none.
///
/// **`group` is not evaluated:** it drives runtime exclusivity (out of
/// scope for the static paint); a broken ref in it stays silent, like an
/// ignored label. The required `group`/`value` props missing entirely
/// (the empty-map sentinel — a radio node with no `props` key) record a
/// [`DiagnosticKind::MissingPrimitiveContent`] diagnostic and paint an
/// unchecked circle (never a panic).
///
/// **Label children (recorded decision):** a radio has no `label` prop —
/// its declared children ARE the label channel, painting beside the
/// circle in the row with the built-in 8px gap. A declared text child
/// whose own cascade resolved no font size takes the built-in control
/// label size ([`primitive_defaults::CONTROL_LABEL_FONT_SIZE`], the
/// `.choice` rule's 0.92rem); a child with its own typography keeps it.
/// Disabled paints the whole control at
/// [`primitive_defaults::CONTROL_DISABLED_OPACITY`] through the cascade
/// base.
#[allow(clippy::too_many_arguments)]
fn plan_radio(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    control: &InitialControlState,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // The required `value` prop decides the checked state. The
    // empty-map sentinel misses the required props: diagnose and paint
    // an unchecked circle (value `None` never matches).
    let default_radio: RadioProps;
    let (radio, value): (&RadioProps, Option<String>) = match &node.props {
        Props::Primitive(PrimitiveProps::Radio(p)) => {
            (p, ctx.eval_prop(scope, &p.value, path, diags))
        }
        Props::Component(map) if map.is_empty() => {
            diags.push(RenderDiagnostic::new(
                path,
                Some(node.kind.clone()),
                DiagnosticKind::MissingPrimitiveContent,
                "radio declares no props: the required `group`/`value` props are absent; \
                 painting an unchecked circle",
            ));
            default_radio = serde_json::from_str(r#"{ "group": "", "value": "" }"#)
                .expect("group/value are the only required radio props");
            (&default_radio, None)
        }
        _ => return mismatched_props_placeholder(node, path, element_id, diags),
    };

    let checked = match (control.value(), &value) {
        (Some(bound), Some(own)) => *bound == IrValue::Str(own.clone()),
        _ => false,
    };
    let resolver = frame_resolver(ctx);
    let shapes = primitive_defaults::resolve_radio_shape_defaults(checked, &resolver, path, diags);
    let full_radius = primitive_defaults::resolve_full_radius(&resolver, path, diags);

    // The indicator circle: fixed 15x15, radius full, with a center/
    // center column layout so the inner dot centers inside it.
    let circle_path = join_node_path(path, "circle");
    let dot = shapes.dot_background.map(|color| {
        plan_shape_child(
            &join_node_path(&circle_path, "dot"),
            id_prefix,
            SizeSpec::Fixed(scaled(primitive_defaults::RADIO_DOT_SIZE, scale)),
            SizeSpec::Fixed(scaled(primitive_defaults::RADIO_DOT_SIZE, scale)),
            PaintPlan {
                background: Some(Background::Color(color)),
                radius: Some(scaled(full_radius, scale)),
                ..Default::default()
            },
            None,
            None,
            Vec::new(),
        )
    });
    let circle = plan_shape_child(
        &circle_path,
        id_prefix,
        SizeSpec::Fixed(scaled(primitive_defaults::RADIO_CIRCLE_SIZE, scale)),
        SizeSpec::Fixed(scaled(primitive_defaults::RADIO_CIRCLE_SIZE, scale)),
        PaintPlan {
            background: Some(Background::Color(shapes.circle_background)),
            border: Some(shape_border(&shapes.circle_border, scale)),
            radius: Some(scaled(full_radius, scale)),
            ..Default::default()
        },
        Some(shape_layout(
            Layout::Column,
            Align::Center,
            Justify::Center,
            [0.0; 4],
            [0.0; 4],
            scale,
        )),
        None,
        dot.into_iter().collect(),
    );

    let mut plan = plan_box_like(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        RenderKind::Radio,
        style,
        paint,
        BoxPropRefs::of_radio(radio),
        primitive_defaults::TOGGLE_LAYOUT_DEFAULTS,
        id_prefix,
        diags,
    );
    if let NodePlan::Node(render) = &mut plan {
        // The label-role font-size default for declared text children
        // (recorded decision, see the fn doc): only direct text children
        // whose own cascade resolved no font size.
        for child in &mut render.children {
            if let NodePlan::Node(child_render) = child
                && child_render.kind == RenderKind::Text
                && let Some(text) = &mut child_render.text
                && text.font_size.is_none()
            {
                text.font_size = Some(scaled(primitive_defaults::CONTROL_LABEL_FONT_SIZE, scale));
            }
        }
        // The indicator circle paints first; the label children beside it.
        render.children.insert(0, circle);
    }
    plan
}

/// Plan a `switch` node (static initial paint): a row box — layout
/// defaulting from [`primitive_defaults::TOGGLE_LAYOUT_DEFAULTS`] below
/// the node props — painting the track as a synthetic first child and
/// the convenience label beside it.
///
/// **Track + knob (recorded decisions):** a 40x22px pill track
/// ([`primitive_defaults::SWITCH_TRACK_WIDTH`]/[`primitive_defaults::SWITCH_TRACK_HEIGHT`],
/// radius `$radius.full`), background `$border.strong`'s color off and
/// `$color.primary` on (the resolved initial `checked` state,
/// [`InitialControlState`]); a 16x16px knob
/// ([`primitive_defaults::SWITCH_KNOB_SIZE`], radius full) in
/// `$color.on-accent` at the 3px inset
/// ([`primitive_defaults::SWITCH_KNOB_INSET`]), shifted +18px
/// horizontally when on ([`primitive_defaults::SWITCH_KNOB_ON_SHIFT`] —
/// 3 + 18 = 21 = 40 − 3 − 16, the mirrored right inset). The knob
/// positions through the existing stack machinery: the track is a stack
/// box and the knob's placement anchors at the track's top-left corner
/// ([`StackPlacement::Parent`]) — the offset is explicit in the plan and
/// converts through the existing stack-child wrapper.
///
/// **Label-vs-children semantics:** consistent with [`plan_button`] and
/// [`plan_checkbox`] — the track always paints; declared children paint
/// beside it and the `label` prop is ignored (not even evaluated); with
/// no children, `label` paints as a synthetic text child at
/// `<path>/label`; with neither, a
/// [`DiagnosticKind::MissingPrimitiveContent`] diagnostic. Disabled
/// paints the whole control at
/// [`primitive_defaults::CONTROL_DISABLED_OPACITY`] through the cascade
/// base.
#[allow(clippy::too_many_arguments)]
fn plan_switch(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    control: &InitialControlState,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); a switch with no props is all-defaults.
    let default_switch: SwitchProps;
    let switch: &SwitchProps = match &node.props {
        Props::Primitive(PrimitiveProps::Switch(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_switch = empty_switch_props();
            &default_switch
        }
        _ => return mismatched_props_placeholder(node, path, element_id, diags),
    };

    let on = control.checked().unwrap_or(false);
    let resolver = frame_resolver(ctx);
    let shapes = primitive_defaults::resolve_switch_shape_defaults(on, &resolver, path, diags);
    let full_radius = primitive_defaults::resolve_full_radius(&resolver, path, diags);

    // The knob: fixed 16x16 circle at the 3px inset, shifted +18px when
    // on — positioned through the stack anchor/offset machinery (the
    // track below is the stack box).
    let track_path = join_node_path(path, "track");
    let knob_offset_x = primitive_defaults::SWITCH_KNOB_INSET
        + if on {
            primitive_defaults::SWITCH_KNOB_ON_SHIFT
        } else {
            0.0
        };
    let knob = plan_shape_child(
        &join_node_path(&track_path, "knob"),
        id_prefix,
        SizeSpec::Fixed(scaled(primitive_defaults::SWITCH_KNOB_SIZE, scale)),
        SizeSpec::Fixed(scaled(primitive_defaults::SWITCH_KNOB_SIZE, scale)),
        PaintPlan {
            background: Some(Background::Color(shapes.knob_background)),
            radius: Some(scaled(full_radius, scale)),
            ..Default::default()
        },
        None,
        Some(StackPlacement::Parent {
            offset: (
                scaled(knob_offset_x, scale),
                scaled(primitive_defaults::SWITCH_KNOB_INSET, scale),
            ),
        }),
        Vec::new(),
    );
    // The track: fixed 40x22 pill, a stack box positioning the knob.
    let track = plan_shape_child(
        &track_path,
        id_prefix,
        SizeSpec::Fixed(scaled(primitive_defaults::SWITCH_TRACK_WIDTH, scale)),
        SizeSpec::Fixed(scaled(primitive_defaults::SWITCH_TRACK_HEIGHT, scale)),
        PaintPlan {
            background: Some(Background::Color(shapes.track_background)),
            radius: Some(scaled(full_radius, scale)),
            ..Default::default()
        },
        Some(shape_layout(
            Layout::Stack,
            Align::Start,
            Justify::Start,
            [0.0; 4],
            [0.0; 4],
            scale,
        )),
        None,
        vec![knob],
    );

    // The convenience label (children-win semantics, see the fn doc),
    // built before the paint moves into the box planner.
    let label_child = if node.children.is_empty() {
        match &switch.label {
            Some(prop) => ctx
                .eval_prop(scope, prop, path, diags)
                .map(|content| plan_toggle_label(ctx, content, path, scale, &paint, id_prefix)),
            None => {
                diags.push(RenderDiagnostic::new(
                    path,
                    Some(node.kind.clone()),
                    DiagnosticKind::MissingPrimitiveContent,
                    "switch declares neither children nor a `label` prop; painting the track \
                     only",
                ));
                None
            }
        }
    } else {
        // Children win: the label prop is ignored (not evaluated).
        None
    };

    let mut plan = plan_box_like(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        RenderKind::Switch,
        style,
        paint,
        BoxPropRefs::of_switch(switch),
        primitive_defaults::TOGGLE_LAYOUT_DEFAULTS,
        id_prefix,
        diags,
    );
    if let NodePlan::Node(render) = &mut plan {
        let mut children = vec![track];
        children.extend(label_child);
        children.append(&mut render.children);
        render.children = children;
    }
    plan
}

/// The slider fill proportion of one value: `(value - min) / (max - min)`
/// clamped to `[0,1]`. A degenerate range (`max <= min`) paints 0 — never
/// a panic, never a NaN.
fn slider_proportion(value: f32, min: f32, max: f32) -> f32 {
    if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// An [`IrValue`] as an f32 for the slider position: ints and finite
/// floats; anything else (strings, bools, composites, non-finite
/// floats) is not a number.
fn ir_number_f32(value: &IrValue) -> Option<f32> {
    match value {
        IrValue::Int(i) => Some(*i as f32),
        IrValue::Float(f) if f.is_finite() => Some(*f as f32),
        _ => None,
    }
}

/// Plan a `slider` node (static initial paint) — an **engine
/// approximation** of the native HTML range (recorded decision: the
/// design reference's only slider CSS is `accent-color: var(--primary)`
/// and `width: 100%`; the IR carried no measures for the track/fill/
/// thumb, so the built-in measures are engine-chosen literals of
/// [`super::primitive_defaults`] — documented here and in CHANGELOG.md):
///
/// - the node is a row box (layout defaulting from
///   [`primitive_defaults::SLIDER_LAYOUT_DEFAULTS`]; width defaulting to
///   FILL like every leaf control, height hugging to the 14px thumb)
///   whose three synthetic children TILE the full width: the filled
///   portion from the left in `$color.primary`, the thumb centered on
///   the fill edge, and the remaining track in `$border.subtle`'s color
///   — together they paint the ~4px pill track
///   ([`primitive_defaults::SLIDER_TRACK_HEIGHT`]) with its fill, with
///   no overlapping (stacking) machinery;
/// - the fill proportion is `(value - min) / (max - min)` clamped to
///   `[0,1]` ([`slider_proportion`]) from the bound initial value
///   ([`InitialControlState`]); absent or unresolvable → 0 (the upstream
///   binding read records any diagnostic; the planner adds none); a
///   non-number bound value records [`DiagnosticKind::TypeMismatch`]
///   and paints 0; `min`/`max` default to 0/100 (the documented prop
///   defaults); `step` is NOT read (drag quantization is dynamic future
///   work) — a broken ref in it stays silent;
/// - the proportion is expressed as flex grow factors with zero basis
///   ([`SizeSpec::FillProportion`]) on the fill and remainder children,
///   so the layout engine resolves `p × width` at layout time — the
///   planner never needs the resolved width (the one new conversion
///   arm, `custom_canvas::apply_size`; no new walker arms);
/// - the thumb (~14px circle, [`primitive_defaults::SLIDER_THUMB_SIZE`],
///   `$color.surface` background, 2px `$color.primary` border,
///   radius full) carries symmetric −7px horizontal margins (half its
///   size), so its center lands exactly on the fill edge while it
///   consumes no layout space; the margins ride on the thumb's own box
///   render — the only margin channel a plan node has. **Approximation
///   consequence:** at the extreme positions (p = 0 or 1) half of the
///   thumb extends past the control's edge and is clipped by the
///   control's box clip — a native range insets the thumb travel
///   instead;
/// - disabled paints the whole control at
///   [`primitive_defaults::CONTROL_DISABLED_OPACITY`] through the cascade
///   base (the group opacity accumulates down to every child).
#[allow(clippy::too_many_arguments)]
fn plan_slider(
    ctx: &EvalContext,
    node: &Node,
    scope: &EvalScope,
    path: &str,
    element_id: &str,
    parent: &ParentCtx,
    scale: f32,
    style: &ResolvedStyle,
    paint: PaintPlan,
    control: &InitialControlState,
    id_prefix: &str,
    diags: &mut RenderDiagnostics,
) -> NodePlan {
    // Absent props parse as the empty-map sentinel (`Props::Component({})`,
    // docs/ir.md §3); a slider with no props is all-defaults.
    let default_slider: SliderProps;
    let slider: &SliderProps = match &node.props {
        Props::Primitive(PrimitiveProps::Slider(p)) => p,
        Props::Component(map) if map.is_empty() => {
            default_slider = empty_slider_props();
            &default_slider
        }
        _ => return mismatched_props_placeholder(node, path, element_id, diags),
    };

    let min = eval_opt_prop(ctx, &slider.min, scope, path, diags)
        .map(number_f32)
        .unwrap_or(0.0);
    let max = eval_opt_prop(ctx, &slider.max, scope, path, diags)
        .map(number_f32)
        .unwrap_or(100.0);

    let proportion = match control.value() {
        Some(value) => match ir_number_f32(value) {
            Some(v) => slider_proportion(v, min, max),
            None => {
                diags.push(RenderDiagnostic::new(
                    path,
                    node.bindings.get("value").cloned(),
                    DiagnosticKind::TypeMismatch,
                    "the bound `value` resolved to a non-number; a slider paints a numeric \
                     position — painting 0",
                ));
                0.0
            }
        },
        // Absent or unresolvable: 0 position; the upstream binding read
        // already recorded any diagnostic.
        None => 0.0,
    };

    let resolver = frame_resolver(ctx);
    let shapes = primitive_defaults::resolve_slider_shape_defaults(&resolver, path, diags);
    let full_radius = primitive_defaults::resolve_full_radius(&resolver, path, diags);

    let track_height = SizeSpec::Fixed(scaled(primitive_defaults::SLIDER_TRACK_HEIGHT, scale));
    let thumb_size = scaled(primitive_defaults::SLIDER_THUMB_SIZE, scale);
    let half_thumb_logical = primitive_defaults::SLIDER_THUMB_SIZE / 2.0;

    // The filled portion from the left: grow factor `p`, zero basis.
    let fill = plan_shape_child(
        &join_node_path(path, "fill"),
        id_prefix,
        SizeSpec::FillProportion(proportion),
        track_height,
        PaintPlan {
            background: Some(Background::Color(shapes.fill_background)),
            radius: Some(scaled(full_radius, scale)),
            ..Default::default()
        },
        None,
        None,
        Vec::new(),
    );
    // The thumb: fixed circle centered on the fill edge via symmetric
    // negative margins (see the fn doc).
    let thumb = plan_shape_child(
        &join_node_path(path, "thumb"),
        id_prefix,
        SizeSpec::Fixed(thumb_size),
        SizeSpec::Fixed(thumb_size),
        PaintPlan {
            background: Some(Background::Color(shapes.thumb_background)),
            border: Some(shape_border(&shapes.thumb_border, scale)),
            radius: Some(scaled(full_radius, scale)),
            ..Default::default()
        },
        Some(shape_layout(
            Layout::Row,
            Align::Center,
            Justify::Start,
            [0.0; 4],
            [0.0, -half_thumb_logical, 0.0, -half_thumb_logical],
            scale,
        )),
        None,
        Vec::new(),
    );
    // The remaining track: grow factor `1 − p`, zero basis.
    let remainder = plan_shape_child(
        &join_node_path(path, "remainder"),
        id_prefix,
        SizeSpec::FillProportion(1.0 - proportion),
        track_height,
        PaintPlan {
            background: Some(Background::Color(shapes.track_background)),
            radius: Some(scaled(full_radius, scale)),
            ..Default::default()
        },
        None,
        None,
        Vec::new(),
    );

    plan_leaf_control(
        ctx,
        node,
        scope,
        path,
        element_id,
        parent,
        scale,
        RenderKind::Slider,
        style,
        paint,
        SizingPropRefs::of_slider(slider),
        primitive_defaults::SLIDER_LAYOUT_DEFAULTS,
        None,
        vec![fill, thumb, remainder],
        id_prefix,
        diags,
    )
}

// ------------------------------------------------------------------
// Scroll registry (owned by the canvas engine; Wave A2 owner routing)
// ------------------------------------------------------------------

/// One retained inner scroll handle plus the metadata the canvas scroll
/// router (Wave A2) needs for visible owner hit-testing: the node's
/// overflow axis, the owning board path, and the shared [`OwnerHitState`]
/// whose hitbox is registered at prepaint (visible region = bounds ∩
/// ancestor clip masks; paint order via its sequence).
#[derive(Clone)]
pub struct FrameScrollEntry {
    /// The retained `ScrollHandle` tracked by the scroller.
    pub handle: ScrollHandle,
    /// The node's overflow axis (`overflow_mode` of its `scroll` prop).
    pub mode: OverflowMode,
    /// Stable board path this entry belongs to.
    pub board_path: String,
    /// Placement id (within `board_path`) this entry belongs to (issue
    /// #42): the scroll router's play gate and the reset action look up
    /// the placement's view state through it. Set by the registry's only
    /// writer (`custom_canvas::patch_scroll_handles`), which knows the
    /// placement being built.
    pub placement_id: String,
    /// Shared hitbox state filled at prepaint by the scroller and read
    /// by the router at event time.
    pub(crate) owner: std::rc::Rc<std::cell::RefCell<OwnerHitState>>,
    /// Canvas-engine metrics override (item 5), published at the canvas
    /// prepaint in SCREEN px. Since migration phase 3 the paint engine
    /// is the ONLY registry writer (`custom_canvas::patch_scroll_handles`
    /// creates each entry and publishes `Some` for every scroller it
    /// builds, every frame — `prototype_content` is total, so there is
    /// no fallback frame that skips registry writes), which is why the
    /// old native-emission clearing semantics were removed together with
    /// the emitter. The handle's own max stays stale on this path (no
    /// native div prepaint runs), so the router must read the override.
    pub(crate) custom_metrics: Option<super::CustomScrollMetrics>,
}

impl FrameScrollEntry {
    /// The max offset the router must clamp against: the published
    /// canvas-engine override when present, else the retained handle's
    /// own max (defensive fallback; with a single engine every live
    /// entry carries the override).
    pub(crate) fn effective_max_offset(&self) -> gpui_kit::Point<gpui_kit::Pixels> {
        match &self.custom_metrics {
            Some(metrics) => *metrics.max_offset.borrow(),
            None => self.handle.max_offset(),
        }
    }

    /// Whether this entry belongs to `placement_id` on `board_path` (issue
    /// #59): the match used to pick which retained entries a culling pass
    /// invalidates.
    pub(crate) fn belongs_to(&self, board_path: &str, placement_id: &str) -> bool {
        self.board_path == board_path && self.placement_id == placement_id
    }

    /// Whether this entry may still route a latched scroll gesture for
    /// `board_path` (issue #59 latch revalidation): the entry must belong
    /// to the active board and its owner must still have a live hitbox.
    /// A culled placement keeps this entry but invalidates the hitbox, so
    /// a latched `ScrollOwner::Inner(key)` is no longer honored for it and
    /// the gesture falls through to fresh hit-testing.
    pub(crate) fn is_routable_for(&self, board_path: &str) -> bool {
        self.board_path == board_path && self.owner.borrow().is_live()
    }
}

/// The view-owned inner scroll registry, handed to the canvas engine
/// when it builds a board's content. Wraps the retained-handle map with
/// the board path of the frame currently being built and the shared
/// owner-hitbox sequence counter, so the engine can record the owning
/// board and each scroller prepaint can allocate paint-order sequences.
pub struct ScrollRegistry<'a> {
    /// Retained entries keyed by [`scroll_registry_key`].
    pub entries: &'a mut std::collections::HashMap<String, FrameScrollEntry>,
    /// Stable board path of the frame placement being built.
    pub board_path: &'a str,
    /// Shared prepaint sequence counter for owner hitboxes.
    pub owner_counter: std::rc::Rc<std::cell::Cell<u64>>,
}

impl ScrollRegistry<'_> {
    /// Invalidate the owner hitboxes of every retained entry that belongs
    /// to `placement_id` on this registry's board (issue #59 placement
    /// culling). The entries themselves — handle, offset, custom metrics,
    /// owner state and the shared owner counter — are RETAINED, so a
    /// cull->visible transition re-registers a fresh hitbox at prepaint
    /// and preserves the inner scroll offset; only the routable hitbox is
    /// cleared so fresh wheel hit-testing cannot use stale offscreen
    /// positions. Entries of other placements or boards are untouched.
    /// No-op when the placement has no retained scrollers, and never called
    /// when the culling viewport is `None` (first frame / direct callers).
    pub(crate) fn invalidate_placement_hitboxes(&mut self, placement_id: &str) {
        let board_path = self.board_path;
        for entry in self.entries.values() {
            if entry.belongs_to(board_path, placement_id) {
                entry.owner.borrow_mut().invalidate();
            }
        }
    }
}

// ------------------------------------------------------------------
// Tests
// ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::super::eval::support::*;
    use super::super::presentation::{FALLBACK_TEXT_COLOR, GradientStop};
    use super::*;
    use crate::IrValue;
    use crate::values::Position;
    use gpui_kit::{rgb, rgba};

    // -- pure geometry helpers -------------------------------------------

    #[test]
    fn spacing_edges_follow_css_shorthand() {
        assert_eq!(spacing_edges(&[4.0]), [4.0; 4]);
        assert_eq!(spacing_edges(&[4.0, 8.0]), [4.0, 8.0, 4.0, 8.0]);
        assert_eq!(spacing_edges(&[1.0, 2.0, 3.0]), [1.0, 2.0, 3.0, 2.0]);
        assert_eq!(spacing_edges(&[1.0, 2.0, 3.0, 4.0]), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(spacing_edges(&[]), [0.0; 4]);
        assert_eq!(spacing_edges(&[1.0, 2.0, 3.0, 4.0, 5.0]), [0.0; 4]);
    }

    #[test]
    fn scaled_multiplies_ir_px_by_the_zoom() {
        assert_eq!(scaled(16.0, 1.0), 16.0);
        assert_eq!(scaled(16.0, 2.0), 32.0);
        assert_eq!(scaled(16.0, 0.25), 4.0);
        assert_eq!(scaled(16.0, 4.0), 64.0);
    }

    #[test]
    fn overflow_mode_maps_every_scroll_variant() {
        assert_eq!(overflow_mode(Scroll::None), OverflowMode::ClipBoth);
        assert_eq!(overflow_mode(Scroll::Vertical), OverflowMode::ScrollY);
        assert_eq!(overflow_mode(Scroll::Horizontal), OverflowMode::ScrollX);
        assert_eq!(overflow_mode(Scroll::Both), OverflowMode::ScrollBoth);
    }

    #[test]
    fn scrollbar_visibility_maps_to_show_modes() {
        // docs/ir-styles.md: `auto` appears while scrolling / on hover;
        // gpui-base `Hover` shows on hover OR recent scrolling.
        assert_eq!(
            scrollbar_mode(ScrollbarVisibility::Auto),
            Some(ScrollbarMode::Hover)
        );
        assert_eq!(
            scrollbar_mode(ScrollbarVisibility::Always),
            Some(ScrollbarMode::Always)
        );
        assert_eq!(scrollbar_mode(ScrollbarVisibility::None), None);
    }

    #[test]
    fn border_paint_maps_solid_dashed_and_dotted_fallback() {
        assert_eq!(
            border_paint(BorderLineStyle::Solid),
            (BorderStyle::Solid, false)
        );
        assert_eq!(
            border_paint(BorderLineStyle::Dashed),
            (BorderStyle::Dashed, false)
        );
        // GPUI has no dotted border: dashed fallback, flagged.
        assert_eq!(
            border_paint(BorderLineStyle::Dotted),
            (BorderStyle::Dashed, true)
        );
    }

    #[test]
    fn gradient_fallback_uses_the_first_stop_color() {
        let gradient = ResolvedGradient {
            angle: 90.0,
            stops: vec![
                GradientStop {
                    color: rgb(0x112233),
                    position: 0.0,
                },
                GradientStop {
                    color: rgb(0xffffff),
                    position: 1.0,
                },
            ],
        };
        assert_eq!(gradient_fallback_color(&gradient), rgb(0x112233));
        let empty = ResolvedGradient {
            angle: 0.0,
            stops: vec![],
        };
        assert_eq!(gradient_fallback_color(&empty), rgb(0x000000));
    }

    #[test]
    fn grid_row_chunks_split_children_into_rows() {
        assert_eq!(grid_row_chunks(5, 2), vec![(0, 2), (2, 2), (4, 1)]);
        assert_eq!(grid_row_chunks(4, 4), vec![(0, 4)]);
        assert_eq!(grid_row_chunks(0, 3), vec![]);
        assert_eq!(grid_row_chunks(3, 0), vec![]);
        assert_eq!(grid_row_chunks(7, 3), vec![(0, 3), (3, 3), (6, 1)]);
    }

    #[test]
    fn adaptive_fit_count_resolves_columns_from_width() {
        // min 120, gap 10: n columns need n*120 + (n-1)*10 <= width.
        // 1 column needs 120; 2 need 250; 3 need 380; 4 need 510.
        // Six children (the catalog wrap demo), so the auto-fit cap is 6.
        let fit = |w: f32| adaptive_fit_count(w, 120.0, 10.0, 6);
        assert_eq!(
            fit(0.0),
            1,
            "narrower than one track still renders one column"
        );
        assert_eq!(fit(119.0), 1);
        assert_eq!(fit(120.0), 1, "exactly one track fits one column");
        assert_eq!(fit(249.0), 1, "just under the two-column boundary");
        assert_eq!(fit(250.0), 2, "exactly two tracks plus one gap fit two");
        assert_eq!(fit(379.0), 2);
        assert_eq!(fit(380.0), 3, "three tracks plus two gaps");
        assert_eq!(fit(510.0), 4);
        assert_eq!(
            fit(2000.0),
            6,
            "auto-fit caps at the child count (no empty tracks)"
        );
    }

    #[test]
    fn adaptive_fit_count_includes_the_gap_in_the_fit() {
        // With no gap, 2 columns need exactly 2*min; a gap pushes the boundary out.
        assert_eq!(
            adaptive_fit_count(240.0, 120.0, 0.0, 6),
            2,
            "no gap: 2*120 fits"
        );
        assert_eq!(
            adaptive_fit_count(240.0, 120.0, 10.0, 6),
            1,
            "a 10px gap means 240 only fits one column (2*120+10 > 240)"
        );
        assert_eq!(adaptive_fit_count(250.0, 120.0, 10.0, 6), 2);
        // A larger gap reduces the count at the same width.
        assert_eq!(adaptive_fit_count(380.0, 120.0, 0.0, 6), 3);
        assert_eq!(
            adaptive_fit_count(380.0, 120.0, 70.0, 6),
            2,
            "3*120+2*70 = 500 > 380"
        );
    }

    #[test]
    fn adaptive_fit_count_clamps_to_one_column_below_the_min() {
        // The min is a floor: a width under one track still renders one column
        // (the cell honors its min-width and the box clips/overflows).
        assert_eq!(adaptive_fit_count(50.0, 120.0, 10.0, 6), 1);
        assert_eq!(adaptive_fit_count(0.0, 120.0, 10.0, 6), 1);
        // A single child never renders more than one column.
        assert_eq!(adaptive_fit_count(2000.0, 120.0, 10.0, 1), 1);
    }

    #[test]
    fn adaptive_fit_count_guards_zero_and_non_finite_inputs() {
        assert_eq!(
            adaptive_fit_count(500.0, 120.0, 10.0, 0),
            0,
            "no children -> no columns"
        );
        assert_eq!(
            adaptive_fit_count(f32::NAN, 120.0, 10.0, 6),
            1,
            "NaN width -> one column"
        );
        assert_eq!(
            adaptive_fit_count(-50.0, 120.0, 10.0, 6),
            1,
            "negative width -> one column"
        );
        assert_eq!(
            adaptive_fit_count(f32::INFINITY, 120.0, 10.0, 6),
            6,
            "infinite width fits every child on one line"
        );
        assert_eq!(
            adaptive_fit_count(500.0, 0.0, 10.0, 6),
            1,
            "zero min -> guard to one column"
        );
        assert_eq!(
            adaptive_fit_count(500.0, -5.0, 10.0, 6),
            1,
            "negative min -> guard to one column"
        );
        assert_eq!(
            adaptive_fit_count(500.0, 120.0, -10.0, 6),
            1,
            "negative gap -> guard to one column"
        );
        assert_eq!(
            adaptive_fit_count(500.0, f32::NAN, 10.0, 6),
            1,
            "NaN min -> guard to one column"
        );
        assert_eq!(
            adaptive_fit_count(500.0, 120.0, f32::NAN, 6),
            1,
            "NaN gap -> guard to one column"
        );
        assert_eq!(
            adaptive_fit_count(500.0, 0.0, 0.0, 6),
            1,
            "zero min+gap denominator -> guard to one column"
        );
    }

    #[test]
    fn single_adaptive_track_detection() {
        assert!(is_single_adaptive_track(&[TrackSpec::AdaptiveMin(120.0)]));
        assert!(!is_single_adaptive_track(&[]), "no tracks is not adaptive");
        assert!(!is_single_adaptive_track(&[TrackSpec::Fill]));
        assert!(!is_single_adaptive_track(&[TrackSpec::Fixed(100.0)]));
        assert!(
            !is_single_adaptive_track(&[
                TrackSpec::AdaptiveMin(120.0),
                TrackSpec::AdaptiveMin(140.0)
            ]),
            "two adaptive tracks are declaration-authoritative, not auto-fit"
        );
        assert!(
            !is_single_adaptive_track(&[
                TrackSpec::Fixed(160.0),
                TrackSpec::Fill,
                TrackSpec::AdaptiveMin(120.0)
            ]),
            "a mixed list is declaration-authoritative"
        );
    }

    // -- stack placement ---------------------------------------------------

    fn stack_position(anchor: Option<&str>, offset: Option<(i64, i64)>) -> StackPosition {
        StackPosition {
            anchor: anchor.map(str::to_string),
            offset: offset.map(|(x, y)| Position { x, y }),
        }
    }

    #[test]
    fn stack_default_anchor_centers_with_scaled_offset() {
        let placement = resolve_stack_placement(None, "stack", 2.0);
        assert_eq!(placement, StackPlacement::Center { offset: (0.0, 0.0) });

        let position = stack_position(None, Some((4, 8)));
        let placement = resolve_stack_placement(Some(&position), "stack", 2.0);
        assert_eq!(
            placement,
            StackPlacement::Center {
                offset: (8.0, 16.0)
            }
        );
    }

    #[test]
    fn stack_anchor_naming_the_stack_itself_positions_from_its_corner() {
        let position = stack_position(Some("stack"), Some((10, 20)));
        let placement = resolve_stack_placement(Some(&position), "stack", 0.5);
        assert_eq!(
            placement,
            StackPlacement::Parent {
                offset: (5.0, 10.0)
            }
        );
    }

    #[test]
    fn stack_anchor_naming_anything_but_the_stack_falls_back_to_center() {
        // Maintainer decision: sibling anchoring is not implemented. The
        // pure resolver maps every anchor other than the stack node itself
        // (sibling, unknown id, non-sibling node) to the default center
        // anchor; `plan_box` records the UnsupportedStackAnchor diagnostic.
        let position = stack_position(Some("sibling"), Some((2, 2)));
        let placement = resolve_stack_placement(Some(&position), "stack", 1.0);
        assert_eq!(placement, StackPlacement::Center { offset: (2.0, 2.0) });
        let position = stack_position(Some("unknown"), None);
        assert_eq!(
            resolve_stack_placement(Some(&position), "stack", 1.0),
            StackPlacement::Center { offset: (0.0, 0.0) }
        );
    }

    // -- planning against the real fixtures --------------------------------

    fn hello_ctx<'a>(
        workspace: &'a crate::Workspace,
        themes: &'a crate::ThemeSet,
    ) -> EvalContext<'a> {
        let frame = frame_of(workspace, "hello.frame.json");
        EvalContext::new(workspace, themes, "hello.frame.json", frame, None)
    }

    #[test]
    fn hello_frame_plans_real_structural_content() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let ctx = hello_ctx(&workspace, &themes);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "hello-mobile", &mut diags);

        let NodePlan::Node(root) = &plan else {
            panic!("expected the root page to plan, got {plan:?}");
        };
        assert_eq!(root.kind, RenderKind::Page);
        assert_eq!(root.node_path, "root");
        // Length-prefixed injective encoding: "12:hello-mobile::4:root".
        assert_eq!(root.element_id, "12:hello-mobile::4:root");
        // The root page fills the placement viewport by default.
        assert_eq!(root.width, SizeSpec::Fill);
        assert_eq!(root.height, SizeSpec::Fill);
        let layout = root.layout.as_ref().expect("root is a box");
        assert_eq!(layout.layout, Layout::Column);
        // Resolved paint: the root's `$color.surface` background.
        assert_eq!(
            root.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        // Three children: content, divider, tabbar.
        assert_eq!(root.children.len(), 3);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn hello_text_node_plans_real_content_and_resolved_paint() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let ctx = hello_ctx(&workspace, &themes);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        // Find the hello-text node: root/content/hello-text.
        let NodePlan::Node(content) = &root.children[0] else {
            panic!();
        };
        let NodePlan::Node(text) = &content.children[0] else {
            panic!();
        };
        assert_eq!(text.kind, RenderKind::Text);
        assert_eq!(text.node_path, "root/content/hello-text");
        let text_render = text.text.as_ref().expect("text render");
        assert_eq!(text_render.content, "Hello, world!");
        // `$text.xl` = 28px in the brand theme.
        assert_eq!(text_render.font_size, Some(28.0));
        // style.color = $color.on-surface = #1a1a1a.
        assert_eq!(text.paint.color, Some(rgb(0x1a1a1a)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn zoom_scales_layout_metrics_but_not_colors() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let ctx = hello_ctx(&workspace, &themes);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 2.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        // The tabbar has `padding: $space.2` = 8px -> 16px at 200%.
        let NodePlan::Node(tabbar) = &root.children[2] else {
            panic!();
        };
        let layout = tabbar.layout.as_ref().expect("tabbar is a box");
        assert_eq!(layout.padding, [16.0, 16.0, 16.0, 16.0]);
        assert_eq!(layout.layout, Layout::Row);
        // The tabbar height is fixed 56 -> 112 at 200%.
        assert_eq!(tabbar.height, SizeSpec::Fixed(112.0));
        // Colors are not geometry: unchanged by zoom.
        assert_eq!(
            tabbar.paint.background,
            Some(Background::Color(rgb(0xfafafa)))
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn list_frame_repeat_expands_with_stable_typed_paths() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = frame_of(&workspace, "list.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "list.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "list-mobile", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        // root/list is the scroll container; its repeated `item` child
        // expands into 8 instances with typed domain-key paths.
        let NodePlan::Node(list) = &root.children[0] else {
            panic!();
        };
        let list_layout = list.layout.as_ref().expect("list is a box");
        assert_eq!(list_layout.scroll, Scroll::Vertical);
        assert_eq!(list.children.len(), 8);
        let paths: Vec<&str> = list
            .children
            .iter()
            .map(|c| match c {
                NodePlan::Node(n) => n.node_path.as_str(),
                other => panic!("expected item node, got {other:?}"),
            })
            .collect();
        assert_eq!(paths[0], "root/list/item[int:1]");
        assert_eq!(paths[7], "root/list/item[int:8]");
        // Each item renders its label text from the repeat alias.
        let NodePlan::Node(item) = &list.children[0] else {
            panic!();
        };
        let NodePlan::Node(body) = &item.children[0] else {
            panic!();
        };
        let NodePlan::Node(label) = &body.children[0] else {
            panic!();
        };
        let text = label.text.as_ref().expect("label text");
        assert_eq!(text.content, "First item");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn image_without_an_assets_root_plans_an_identified_placeholder() {
        // Every primitive paints since the image step (issue #36); an
        // image whose src cannot resolve keeps the identified placeholder
        // + diagnostic policy. Without an assets root on the context, any
        // src is unresolvable.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        let mut root = frame.root.clone();
        root.children = vec![parse_node(
            r#"{ "id": "pic", "type": "image",
                 "props": { "image": { "src": "logo.png" } } }"#,
        )];
        frame.root = root;
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Placeholder { label, .. } = &root.children[0] else {
            panic!("expected a placeholder, got {:?}", root.children[0]);
        };
        assert_eq!(label, "image: invalid src 'logo.png'");
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::InvalidImageSrc);
    }

    // -- issue #36: image nodes -------------------------------------------

    /// A temp assets root holding the shared tiny PNG (4x2) under
    /// `stripe.png`. Returns the root directory.
    fn image_assets_dir(tag: &str) -> std::path::PathBuf {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "proto-frame-plan-img-{}-{tag}-{n}",
            std::process::id()
        ));
        let root = dir.join("assets");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("stripe.png"), image_asset::TEST_PNG_BYTES).unwrap();
        dir
    }

    /// Plan a frame whose root has exactly one image child with the given
    /// props JSON, against the given assets root.
    fn plan_single_image(
        props_json: &str,
        assets_root: Option<std::path::PathBuf>,
    ) -> (NodePlan, RenderDiagnostics) {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        let mut root = frame.root.clone();
        root.children = vec![parse_node(&format!(
            r#"{{ "id": "pic", "type": "image", "props": {{ "image": {{ {props_json} }} }} }}"#
        ))];
        frame.root = root;
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None)
            .with_assets_root(assets_root);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        (plan, diags)
    }

    /// Extract the single image child render of a planned frame.
    fn image_child(plan: &NodePlan) -> &NodeRender {
        let NodePlan::Node(root) = plan else {
            panic!("expected a root node");
        };
        let NodePlan::Node(child) = &root.children[0] else {
            panic!("expected an image node, got {:?}", root.children[0]);
        };
        child
    }

    #[test]
    fn image_with_a_resolvable_src_plans_a_real_image_node() {
        let dir = image_assets_dir("resolvable");
        let (plan, diags) = plan_single_image(r#""src": "stripe.png""#, Some(dir.join("assets")));
        let child = image_child(&plan);
        assert_eq!(child.kind, RenderKind::Image);
        let image = child.image.as_ref().expect("image render payload");
        assert_eq!(image.image_size, (4.0, 2.0));
        // No crop declared: the whole image is the source region.
        assert_eq!(image.source, (0.0, 0.0, 4.0, 2.0));
        // Documented defaults: fit fill, no focal point.
        assert_eq!(image.fit, ObjectFit::Fill);
        assert_eq!(image.position, None);
        // Replaced-element sizing: hug on both axes by default.
        assert_eq!(child.width, SizeSpec::Hug);
        assert_eq!(child.height, SizeSpec::Hug);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_honors_fit_crop_position_and_sizing_props() {
        let dir = image_assets_dir("props");
        let (plan, diags) = plan_single_image(
            r#""src": "stripe.png", "fit": "cover",
               "crop": { "x": 1, "y": 0, "width": 2, "height": 2 },
               "position": { "x": 1, "y": 1 },
               "width": { "mode": "fixed", "value": 100 },
               "height": { "mode": "fixed", "value": 50 }"#,
            Some(dir.join("assets")),
        );
        let child = image_child(&plan);
        let image = child.image.as_ref().expect("image render payload");
        assert_eq!(image.fit, ObjectFit::Cover);
        assert_eq!(image.source, (1.0, 0.0, 2.0, 2.0));
        assert_eq!(
            image.position,
            Some(Point {
                x: Number::Int(1),
                y: Number::Int(1)
            })
        );
        assert_eq!(child.width, SizeSpec::Fixed(100.0));
        assert_eq!(child.height, SizeSpec::Fixed(50.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_with_a_missing_file_plans_a_placeholder_with_a_diagnostic() {
        let dir = image_assets_dir("missing");
        let (plan, diags) = plan_single_image(r#""src": "nope.png""#, Some(dir.join("assets")));
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Placeholder { label, .. } = &root.children[0] else {
            panic!("expected a placeholder, got {:?}", root.children[0]);
        };
        assert_eq!(label, "image: missing 'nope.png'");
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::MissingImageAsset);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_with_an_unsupported_format_plans_a_placeholder() {
        let dir = image_assets_dir("format");
        std::fs::write(dir.join("assets/tiny.gif"), b"GIF89a").unwrap();
        let (plan, diags) = plan_single_image(r#""src": "tiny.gif""#, Some(dir.join("assets")));
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        assert!(matches!(root.children[0], NodePlan::Placeholder { .. }));
        assert_eq!(
            diags.items()[0].kind(),
            DiagnosticKind::UnsupportedImageFormat
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_with_an_escaping_or_absolute_src_plans_a_placeholder() {
        let dir = image_assets_dir("escape");
        for src in ["../outside.png", "/abs/logo.png", "https://x.test/logo.png"] {
            let (plan, diags) =
                plan_single_image(&format!(r#""src": "{src}""#), Some(dir.join("assets")));
            let NodePlan::Node(root) = &plan else {
                panic!();
            };
            assert!(
                matches!(root.children[0], NodePlan::Placeholder { .. }),
                "src: {src}"
            );
            assert_eq!(
                diags.items()[0].kind(),
                DiagnosticKind::InvalidImageSrc,
                "src: {src}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_with_undecodable_bytes_plans_a_placeholder() {
        let dir = image_assets_dir("decode");
        std::fs::write(dir.join("assets/broken.png"), b"not a png").unwrap();
        let (plan, diags) = plan_single_image(r#""src": "broken.png""#, Some(dir.join("assets")));
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        assert!(matches!(root.children[0], NodePlan::Placeholder { .. }));
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::ImageDecodeFailed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_with_an_altered_crop_still_paints_and_diagnoses() {
        let dir = image_assets_dir("crop");
        // The crop sticks out of the 4x2 image on the right: clamped.
        let (plan, diags) = plan_single_image(
            r#""src": "stripe.png", "crop": { "x": 2, "y": 0, "width": 8, "height": 2 }"#,
            Some(dir.join("assets")),
        );
        let child = image_child(&plan);
        let image = child.image.as_ref().expect("image render payload");
        assert_eq!(image.source, (2.0, 0.0, 2.0, 2.0));
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::InvalidImageCrop);

        // A degenerate crop is ignored: the full image paints.
        let (plan, diags) = plan_single_image(
            r#""src": "stripe.png", "crop": { "x": 0, "y": 0, "width": 0, "height": 2 }"#,
            Some(dir.join("assets")),
        );
        let child = image_child(&plan);
        let image = child.image.as_ref().expect("image render payload");
        assert_eq!(image.source, (0.0, 0.0, 4.0, 2.0));
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::InvalidImageCrop);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_with_an_unresolved_src_ref_plans_a_placeholder() {
        let dir = image_assets_dir("ref");
        // `@data.missing` does not resolve in the constructed frame.
        let (plan, diags) =
            plan_single_image(r#""src": "@data.missing""#, Some(dir.join("assets")));
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Placeholder { label, .. } = &root.children[0] else {
            panic!("expected a placeholder, got {:?}", root.children[0]);
        };
        assert_eq!(label, "image: unresolved src");
        assert!(!diags.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // -- Wave 11: component instance expansion -----------------------------

    /// The `card` component of the planner tests: a container root `self`
    /// (class `card`) with one text child holding a `@props.title` hole.
    const CARD_COMPONENT: &str = r#"{
        "props_schema": { "title": "string" },
        "root": { "id": "self", "type": "container",
            "props": { "container": { "layout": "column" } },
            "class": ["card"],
            "children": [
                { "id": "title", "type": "text",
                  "props": { "text": { "content": "@props.title" } } }
            ] }
    }"#;

    /// A constructed frame carrying the given frame-local components and
    /// classes, with `children` as the root page's children. A `card` class
    /// declaration (empty style) is always present — the CARD_COMPONENT root
    /// references it — and the caller's classes override it.
    fn component_frame(
        components: &[(&str, &str)],
        classes: &[(&str, &str)],
        children: &[Node],
    ) -> crate::Frame {
        let mut frame = constructed_frame();
        for (name, json) in components {
            frame.components.insert(
                name.to_string(),
                serde_json::from_str::<crate::Component>(json).unwrap(),
            );
        }
        frame.classes.insert(
            "card".to_string(),
            serde_json::from_str::<crate::ClassDef>(r#"{"style": {}}"#).unwrap(),
        );
        for (name, json) in classes {
            frame.classes.insert(
                name.to_string(),
                serde_json::from_str::<crate::ClassDef>(json).unwrap(),
            );
        }
        let mut root = frame.root.clone();
        root.children = children.to_vec();
        frame.root = root;
        frame
    }

    /// Find the render node at an exact node path anywhere in a plan.
    fn find_render<'a>(plan: &'a NodePlan, path: &str) -> Option<&'a NodeRender> {
        match plan {
            NodePlan::Node(render) => {
                if render.node_path == path {
                    return Some(render);
                }
                render
                    .children
                    .iter()
                    .find_map(|child| find_render(child, path))
            }
            _ => None,
        }
    }

    /// The text content of a render node's first child (a text leaf).
    fn first_child_content(render: &NodeRender) -> String {
        let NodePlan::Node(child) = &render.children[0] else {
            panic!("expected a node child, got {:?}", render.children[0]);
        };
        child.text.as_ref().expect("text render").content.clone()
    }

    #[test]
    fn component_instance_plans_the_component_subtree() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("card", CARD_COMPONENT)],
            &[("card", r##"{"style": {"background": "#111111"}}"##)],
            &[parse_node(
                r#"{ "id": "my-card", "type": "card", "props": { "title": "Hello" } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Node(card) = &root.children[0] else {
            panic!(
                "expected the expanded component root, got {:?}",
                root.children[0]
            );
        };
        // The instance id replaces `self`: the root plans at the instance
        // path, keeping the instance's stable element identity.
        assert_eq!(card.node_path, "root/my-card");
        assert_eq!(card.kind, RenderKind::Container);
        assert_eq!(card.element_id, namespaced_element_id("p", "root/my-card"));
        // The component root's class resolves through the frame classes.
        assert_eq!(
            card.paint.background,
            Some(Background::Color(rgb(0x111111)))
        );
        // The component's own child plans under the instance path, with the
        // `@props.title` hole filled from the instance props.
        assert_eq!(card.children.len(), 1);
        let NodePlan::Node(title) = &card.children[0] else {
            panic!();
        };
        assert_eq!(title.node_path, "root/my-card/title");
        assert_eq!(title.text.as_ref().unwrap().content, "Hello");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn instance_prop_refs_resolve_in_the_instance_scope() {
        // State-ref and data-ref prop values resolve in the instance's
        // scope, before the expansion scope is entered.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("card", CARD_COMPONENT)],
            &[],
            &[
                parse_node(
                    r#"{ "id": "by-state", "type": "card", "props": { "title": "@form.email" } }"#,
                ),
                parse_node(
                    r#"{ "id": "by-data", "type": "card", "props": { "title": "@data.settings.theme" } }"#,
                ),
            ],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Node(by_state) = &root.children[0] else {
            panic!();
        };
        let NodePlan::Node(by_data) = &root.children[1] else {
            panic!();
        };
        assert_eq!(first_child_content(by_state), "ada@example.com");
        assert_eq!(first_child_content(by_data), "dark");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn instance_class_and_style_merge_onto_the_component_root() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("card", CARD_COMPONENT)],
            &[
                (
                    "card",
                    r##"{"style": {"background": "#111111", "radius": "2px"}}"##,
                ),
                ("card-alt", r##"{"style": {"background": "#222222"}}"##),
            ],
            &[parse_node(
                r##"{ "id": "my-card", "type": "card",
                     "props": { "title": "Hi" },
                     "class": ["card-alt"],
                     "style": { "radius": "8px" } }"##,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Node(card) = &root.children[0] else {
            panic!();
        };
        // Classes cascade in listed order: the instance's class (appended
        // after the component root's own) wins per key.
        assert_eq!(
            card.paint.background,
            Some(Background::Color(rgb(0x222222)))
        );
        // The instance's local style merges per key onto the root and beats
        // every class layer.
        assert_eq!(card.paint.radius, Some(8.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn instance_children_append_after_the_component_children() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("card", CARD_COMPONENT)],
            &[],
            &[parse_node(
                r#"{ "id": "my-card", "type": "card",
                     "props": { "title": "Hi" },
                     "children": [
                         { "id": "extra", "type": "container" }
                     ] }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Node(card) = &root.children[0] else {
            panic!();
        };
        let paths: Vec<&str> = card
            .children
            .iter()
            .map(|child| match child {
                NodePlan::Node(render) => render.node_path.as_str(),
                other => panic!("expected node plans, got {other:?}"),
            })
            .collect();
        assert_eq!(paths, ["root/my-card/title", "root/my-card/extra"]);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn repeat_over_an_instance_expands_one_subtree_per_item() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("card", CARD_COMPONENT)],
            &[],
            &[parse_node(
                r#"{ "id": "user-card", "type": "card",
                     "repeat": { "over": "@data.users", "as": "u", "key": "id" },
                     "props": { "title": "@u.name" } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        // One expanded subtree per repeat item, keyed by the domain key;
        // the prop ref resolves against the item's alias scope.
        assert_eq!(root.children.len(), 2);
        let first = find_render(&plan, "root/user-card[int:1]").expect("first item");
        let second = find_render(&plan, "root/user-card[int:2]").expect("second item");
        assert_eq!(first_child_content(first), "Ada");
        assert_eq!(first_child_content(second), "Grace");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn nested_component_instances_expand_recursively() {
        // `outer`'s body instantiates `card`, passing its own hole through.
        let outer = r#"{
            "props_schema": { "title": "string" },
            "root": { "id": "self", "type": "container",
                "children": [
                    { "id": "inner-slot", "type": "card",
                      "props": { "title": "@props.title" } }
                ] }
        }"#;
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("card", CARD_COMPONENT), ("outer", outer)],
            &[],
            &[parse_node(
                r#"{ "id": "my-outer", "type": "outer", "props": { "title": "Nested" } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        // The inner instance expands inside the outer expansion, at its own
        // path under the outer instance; the pass-through hole resolves
        // against the outer instance's props.
        let inner = find_render(&plan, "root/my-outer/inner-slot").expect("inner expansion");
        let NodePlan::Node(title) = &inner.children[0] else {
            panic!();
        };
        assert_eq!(title.node_path, "root/my-outer/inner-slot/title");
        assert_eq!(title.text.as_ref().unwrap().content, "Nested");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn unknown_component_keeps_the_identified_placeholder() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "custom", "type": "my_button", "props": { "label": "Hi" } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Placeholder { label, element_id } = &root.children[0] else {
            panic!("expected a placeholder, got {:?}", root.children[0]);
        };
        assert_eq!(label, "unknown component: my_button");
        assert_eq!(element_id, &namespaced_element_id("p", "root/custom"));
        let findings = diags.of_kind(DiagnosticKind::UnsupportedNodeType);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/custom");
        assert!(
            findings[0].message().contains("not a registered component"),
            "{}",
            findings[0].message()
        );
    }

    #[test]
    fn component_cycles_plan_identified_placeholders() {
        // A body-nested self cycle (constructed, unvalidated input: the
        // load-time validator rejects root-chain cycles only).
        let loopy = r#"{
            "props_schema": {},
            "root": { "id": "self", "type": "container",
                "children": [ { "id": "again", "type": "loopy" } ] }
        }"#;
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("loopy", loopy)],
            &[],
            &[parse_node(r#"{ "id": "start", "type": "loopy" }"#)],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        // The outer instance expands once; the nested instance is refused
        // with an identified placeholder — never a hang.
        let outer = find_render(&plan, "root/start").expect("outer expansion");
        assert_eq!(outer.children.len(), 1);
        let NodePlan::Placeholder { label, .. } = &outer.children[0] else {
            panic!(
                "expected the cycle placeholder, got {:?}",
                outer.children[0]
            );
        };
        assert_eq!(label, "component cycle: loopy");
        let findings = diags.of_kind(DiagnosticKind::ComponentCycle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/start/again");
    }

    #[test]
    fn mutual_component_cycles_are_refused() {
        // `a`'s body instantiates `b`; `b`'s body instantiates `a`.
        let a = r#"{
            "props_schema": {},
            "root": { "id": "self", "type": "container",
                "children": [ { "id": "to-b", "type": "b" } ] }
        }"#;
        let b = r#"{
            "props_schema": {},
            "root": { "id": "self", "type": "container",
                "children": [ { "id": "to-a", "type": "a" } ] }
        }"#;
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[("a", a), ("b", b)],
            &[],
            &[parse_node(r#"{ "id": "start", "type": "a" }"#)],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        // a expands, b expands inside it, and the nested a is refused.
        let inner_a = find_render(&plan, "root/start/to-b/to-a");
        assert!(inner_a.is_none(), "the cyclic instance must not expand");
        let findings = diags.of_kind(DiagnosticKind::ComponentCycle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/start/to-b/to-a");
        assert!(
            findings[0].message().contains("a -> b -> a"),
            "{}",
            findings[0].message()
        );
    }

    #[test]
    fn instance_visibility_is_honored_in_the_instance_scope() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[("card", CARD_COMPONENT)],
            &[],
            &[
                parse_node(
                    r#"{ "id": "shown", "type": "card", "props": { "title": "A" },
                         "visible": "@ui.open" }"#,
                ),
                parse_node(
                    r#"{ "id": "hidden", "type": "card", "props": { "title": "B" },
                         "visible": "@ui.closed" }"#,
                ),
                parse_node(
                    r#"{ "id": "dyn", "type": "card", "props": { "title": "C" },
                         "visible": "fn:has_error" }"#,
                ),
            ],
        );
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        // The strict-false instance is filtered out at plan time; the fn
        // visibility instance keeps its identified placeholder.
        assert_eq!(root.children.len(), 2);
        assert!(find_render(&plan, "root/shown").is_some());
        assert!(find_render(&plan, "root/hidden").is_none());
        let NodePlan::Placeholder { label, .. } = &root.children[1] else {
            panic!();
        };
        assert_eq!(label, "fn visibility: has_error");
        assert_eq!(
            diags.of_kind(DiagnosticKind::FnVisibilityPlaceholder).len(),
            1
        );
    }

    #[test]
    fn catalog_fixture_instances_expand_into_real_subtrees() {
        // Proof over the real fixture: frame-local components expand
        // everywhere they are instantiated, holes resolve, and nothing
        // cycles.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        assert!(
            diags.of_kind(DiagnosticKind::MissingHoleContext).is_empty(),
            "every @props.x hole must resolve inside its expansion: {:?}",
            diags.items()
        );
        assert!(
            diags.of_kind(DiagnosticKind::ComponentCycle).is_empty(),
            "no expansion may cycle: {:?}",
            diags.items()
        );

        // badge instance: the root expands at the instance path; the dot
        // child (`visible: "@props.dot"` = false) is hidden and filtered.
        let badge = find_render(&plan, "root/main/topbar/topbar-badge").expect("badge expansion");
        assert_eq!(badge.kind, RenderKind::Container);
        assert_eq!(badge.children.len(), 1);
        let NodePlan::Node(label) = &badge.children[0] else {
            panic!();
        };
        assert_eq!(label.node_path, "root/main/topbar/topbar-badge/label");
        assert_eq!(
            label.text.as_ref().unwrap().content,
            "No JavaScript · No animations · Follows system dark mode"
        );

        // table instance: the static head row (five literal columns with
        // explicit widths — per-column geometry is inexpressible inside a
        // repeat, so the head lives on the instance, not the component);
        // the instance's appended row repeat expands over `@data.members`
        // (five rows).
        let table_path = "root/main/content/sec-tables/d-members/d-members-body/t";
        let table = find_render(&plan, table_path).expect("table expansion");
        assert_eq!(table.children.len(), 6, "head + five repeated rows");
        let head = find_render(&plan, &format!("{table_path}/d-members-head")).expect("table head");
        assert_eq!(head.children.len(), 5);
        let col_contents: Vec<&str> = head
            .children
            .iter()
            .map(|child| {
                let NodePlan::Node(col) = child else {
                    panic!("expected a column text, got {child:?}");
                };
                col.text.as_ref().unwrap().content.as_str()
            })
            .collect();
        assert_eq!(
            col_contents,
            ["Name", "Role", "Email", "Status", "Projects"]
        );

        // The first row's nested badge instance (prop `label: "@m.status"`)
        // expands with the repeat alias resolved in the instance scope; the
        // badge cell sits in its fixed-width wrapper (the cell geometry
        // keeps the columns aligned across head and rows).
        let row_badge = find_render(
            &plan,
            &format!("{table_path}/d-members-row[str:ana.ribeiro@fictional.io]/c4-box/c4"),
        )
        .expect("row badge expansion");
        assert_eq!(row_badge.children.len(), 2, "dot visible + label");
        let NodePlan::Node(row_label) = &row_badge.children[1] else {
            panic!();
        };
        assert_eq!(row_label.text.as_ref().unwrap().content, "Active");

        // alert instance with its own repeat: one expansion per data item,
        // props resolved from the `@a.*` refs in the item scope. The repeat
        // items are the direct children of the appended body container.
        let alerts_body = find_render(&plan, "root/main/content/sec-alerts/d-alerts/d-alerts-body")
            .expect("alerts body");
        assert_eq!(alerts_body.children.len(), 4);
        for child in &alerts_body.children {
            let NodePlan::Node(alert) = child else {
                panic!("expected an alert expansion, got {child:?}");
            };
            assert!(
                alert
                    .node_path
                    .starts_with("root/main/content/sec-alerts/d-alerts/d-alerts-body/alert["),
                "unexpected alert path {}",
                alert.node_path
            );
        }
        let first_alert = find_render(
            &plan,
            "root/main/content/sec-alerts/d-alerts/d-alerts-body/alert[str:Heads up]",
        )
        .expect("first alert expansion");
        let NodePlan::Node(icon) = &first_alert.children[0] else {
            panic!();
        };
        assert_eq!(icon.text.as_ref().unwrap().content, "i");
        let alert_body = find_render(
            &plan,
            "root/main/content/sec-alerts/d-alerts/d-alerts-body/alert[str:Heads up]/body",
        )
        .expect("alert body");
        let NodePlan::Node(alert_title) = &alert_body.children[0] else {
            panic!();
        };
        assert_eq!(alert_title.text.as_ref().unwrap().content, "Heads up");

        // field instance: the component's label wrapper first (the CSS label
        // margin-bottom lives on a wrapper container — a text leaf cannot
        // carry margin), then the instance's appended children (the
        // text_input paints since the leaf-controls step: a chrome box plus
        // its placeholder content; the help text sits in its margin wrapper).
        let field = find_render(
            &plan,
            "root/main/content/sec-forms/d-form/d-form-body/f-name",
        )
        .expect("field expansion");
        assert_eq!(field.children.len(), 3);
        let NodePlan::Node(label_box) = &field.children[0] else {
            panic!();
        };
        let NodePlan::Node(field_label) = &label_box.children[0] else {
            panic!();
        };
        assert_eq!(field_label.text.as_ref().unwrap().content, "Full name *");
        let NodePlan::Node(input) = &field.children[1] else {
            panic!("expected the text_input node, got {:?}", field.children[1]);
        };
        assert_eq!(input.kind, RenderKind::TextInput);
        assert_eq!(
            input.node_path,
            "root/main/content/sec-forms/d-form/d-form-body/f-name/name"
        );
        let NodePlan::Node(help_box) = &field.children[2] else {
            panic!();
        };
        let NodePlan::Node(help) = &help_box.children[0] else {
            panic!();
        };
        assert_eq!(
            help.text.as_ref().unwrap().content,
            "As it should appear on official documents."
        );
    }

    #[test]
    fn catalog_fixture_style_bindings_reach_the_resolved_paint() {
        // Proof over the real fixture: every `style.<key>` binding resolves
        // per repeat record in the node scope and lands on top of the
        // class/local cascade (the recorded decision at
        // `EvalContext::resolve_style`), reaching the planned paint.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        // Every binding key in the fixture is in the closed vocabulary.
        assert!(
            diags.of_kind(DiagnosticKind::UnknownStyleKey).is_empty(),
            "unknown style binding keys: {:?}",
            diags.items()
        );

        // List-group row: `style.background: @g.bg`, the record carrying
        // the token-ref string `$color.primary-soft` (#e3ecfd) ...
        let row = find_render(
            &plan,
            "root/main/content/sec-lists/d-list-group/d-list-group-body/group/group-li[str:Overview]",
        )
        .expect("first list-group row");
        assert_eq!(row.paint.background, Some(Background::Color(rgb(0xe3ecfd))));
        // ... and `$color.surface` (#ffffff) on the second row.
        let row = find_render(
            &plan,
            "root/main/content/sec-lists/d-list-group/d-list-group-body/group/group-li[str:Team members]",
        )
        .expect("second list-group row");
        assert_eq!(row.paint.background, Some(Background::Color(rgb(0xffffff))));

        // List-group row label: the record `fg` drives the ROW label color
        // (`style.color: @g.fg`) — the active row paints primary-hover.
        let group = "root/main/content/sec-lists/d-list-group/d-list-group-body/group";
        let row_label = find_render(
            &plan,
            &format!("{group}/group-li[str:Overview]/group-label"),
        )
        .expect("active row label");
        assert_eq!(row_label.paint.color, Some(rgb(0x2559c9))); // $color.primary-hover

        // List-group badge: the per-record `badge_bg`/`badge_border`/
        // `badge_fg` fields drive the badge through the painting channels
        // (`style.background` + the `style.border` composite; a bare
        // `border-color` binding does not paint) — each row's badge takes
        // its own CSS variant tone instead of the row colors.
        let badge = find_render(&plan, &format!("{group}/group-li[str:Overview]/badge"))
            .expect("active row badge");
        assert_eq!(
            badge.paint.background,
            Some(Background::Color(rgb(0xe3ecfd))) // $color.primary-soft
        );
        assert_eq!(
            badge.paint.border.as_ref().expect("border").color,
            rgb(0x2f6fed) // $border.primary
        );
        let badge = find_render(&plan, &format!("{group}/group-li[str:Team members]/badge"))
            .expect("default row badge");
        assert_eq!(
            badge.paint.background,
            Some(Background::Color(rgb(0xeef1f5))) // $color.surface-alt
        );
        assert_eq!(
            badge.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd) // $border.strong
        );
        let badge_label = find_render(
            &plan,
            &format!("{group}/group-li[str:Team members]/badge/label"),
        )
        .expect("default row badge label");
        assert_eq!(badge_label.paint.color, Some(rgb(0x5d6a78))); // $color.muted via @props.fg
        let badge = find_render(&plan, &format!("{group}/group-li[str:Open orders]/badge"))
            .expect("warning row badge");
        assert_eq!(
            badge.paint.background,
            Some(Background::Color(rgb(0xfdf3dd))) // $color.warning-soft
        );
        assert_eq!(
            badge.paint.border.as_ref().expect("border").color,
            rgb(0xb97e0f) // $border.warning
        );

        // Pagination items: the per-record `border`/`type` token refs paint
        // through `style.border`/`style.typography` bindings — the current
        // item takes the primary border and the 650 label, the other items
        // the strong border and the 400 label.
        let pages = "root/main/content/sec-navigation/d-pagination/d-pagination-body";
        let current = find_render(&plan, &format!("{pages}/page[str:1]")).expect("current page");
        assert_eq!(
            current.paint.border.as_ref().expect("border").color,
            rgb(0x2f6fed) // $border.primary
        );
        let NodePlan::Node(current_label) = &current.children[0] else {
            panic!("expected the label child");
        };
        let current_text = current_label.text.as_ref().expect("label text");
        assert_eq!(current_text.font_size, Some(13.2));
        assert_eq!(current_text.font_weight, Some(650.0));
        let other = find_render(&plan, &format!("{pages}/page[str:2]")).expect("page 2");
        assert_eq!(
            other.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd) // $border.strong
        );
        assert_eq!(other.min_width, Some(34.0));
        let NodePlan::Node(other_label) = &other.children[0] else {
            panic!("expected the label child");
        };
        assert_eq!(
            other_label.text.as_ref().expect("label text").font_weight,
            Some(400.0)
        );
        // The disabled item stays visible at the engine's 0.55 disabled
        // opacity (CSS 0.5 — documented delta).
        let prev = find_render(&plan, &format!("{pages}/page[str:← Prev]")).expect("prev page");
        assert_eq!(prev.paint.opacity, Some(0.55));

        // Breadcrumb: the `crumbs` class sets color `$color.primary`; the
        // current crumb label's binding `@c.fg` = `$color.muted` wins the
        // text paint. The "/" separators ride the same repeat: the first
        // item's separator is hidden (`visible: @c.sep` = false) and
        // filtered at plan time, the rest paint muted.
        let crumbs = "root/main/content/sec-navigation/d-crumbs/d-crumbs-body";
        let crumb = find_render(&plan, &format!("{crumbs}/crumb[str:Tables]/crumb-label"))
            .expect("current crumb label");
        assert_eq!(crumb.paint.color, Some(rgb(0x5d6a78))); // $color.muted
        assert!(
            find_render(&plan, &format!("{crumbs}/crumb[str:Home]/crumb-sep")).is_none(),
            "the first crumb's separator stays hidden"
        );
        let sep = find_render(&plan, &format!("{crumbs}/crumb[str:Catalog]/crumb-sep"))
            .expect("second crumb separator");
        assert_eq!(sep.text.as_ref().expect("text").content, "/");
        assert_eq!(sep.paint.color, Some(rgb(0x5d6a78))); // $color.muted

        // Alert component instance: the instance's `style.background:
        // @a.bg` merges onto the component root (Wave 11) and beats the
        // root's `alert` class background (`$color.surface`) inside the
        // expansion scope, where the repeat alias stays bound.
        let alert = find_render(
            &plan,
            "root/main/content/sec-alerts/d-alerts/d-alerts-body/alert[str:Success]",
        )
        .expect("success alert expansion");
        assert_eq!(
            alert.paint.background,
            Some(Background::Color(rgb(0xe5f6ec))) // $color.success-soft
        );
    }

    #[test]
    fn catalog_dark_placement_plans_dark_paint_the_light_placement_keeps_light() {
        // End-to-end proof of the placement `mode` override over the real
        // fixtures: the board places catalog.frame.json twice — once with
        // the frame's own light mode, once with `mode: "dark"` — and the
        // planner resolves the effective theme per placement
        // (`board_canvas::effective_theme_ref` through `EvalContext::new`),
        // so the SAME frame plans dark paint on the dark placement and
        // keeps light paint on the light one. The frame is never copied.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let board = &workspace
            .boards
            .iter()
            .find(|(path, _)| path == "catalog.board.json")
            .expect("catalog board")
            .1;
        let plan_with = |id: &str| {
            let placement = board
                .frames
                .iter()
                .find(|p| p.id == id)
                .unwrap_or_else(|| panic!("placement {id}"));
            let ctx = EvalContext::new(
                &workspace,
                &themes,
                "catalog.frame.json",
                frame,
                Some(placement),
            );
            let mut diags = RenderDiagnostics::new();
            plan_frame(&ctx, 1.0, id, &mut diags)
        };
        let light = plan_with("catalog-desktop");
        let dark = plan_with("catalog-dark");

        // Page background: the root's `app` class paints $color.bg.
        let light_root = find_render(&light, "root").expect("light root");
        assert_eq!(
            light_root.paint.background,
            Some(Background::Color(rgb(0xf4f6f9)))
        );
        let dark_root = find_render(&dark, "root").expect("dark root");
        assert_eq!(
            dark_root.paint.background,
            Some(Background::Color(rgb(0x0f141b)))
        );

        // Surface: the topbar paints $color.surface.
        let light_topbar = find_render(&light, "root/main/topbar").expect("light topbar");
        assert_eq!(
            light_topbar.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        let dark_topbar = find_render(&dark, "root/main/topbar").expect("dark topbar");
        assert_eq!(
            dark_topbar.paint.background,
            Some(Background::Color(rgb(0x161d27)))
        );

        // Border composite: the topbar's $border.subtle-bottom keeps its
        // per-side shape and swaps only the color (--border #d8dee6 ->
        // #2a3542).
        let light_border = light_topbar.paint.border.as_ref().expect("light border");
        assert_eq!(light_border.color, rgb(0xd8dee6));
        assert_eq!(light_border.widths, [0.0, 0.0, 1.0, 0.0]);
        let dark_border = dark_topbar.paint.border.as_ref().expect("dark border");
        assert_eq!(dark_border.color, rgb(0x2a3542));
        assert_eq!(dark_border.widths, [0.0, 0.0, 1.0, 0.0]);

        // A token the dark document does not carry falls back through
        // `extends`: card3's avatar keeps the CSS-literal $color.accent
        // (#7a5af8, the `.avatar.c5` literal) in BOTH modes.
        let avatar_path =
            "root/main/content/sec-cards/d-cards/d-cards-body/card3/card3-body/avatar";
        let light_avatar = find_render(&light, avatar_path).expect("light avatar");
        assert_eq!(
            light_avatar.paint.background,
            Some(Background::Color(rgb(0x7a5af8)))
        );
        let dark_avatar = find_render(&dark, avatar_path).expect("dark avatar");
        assert_eq!(
            dark_avatar.paint.background,
            Some(Background::Color(rgb(0x7a5af8)))
        );
    }

    #[test]
    fn catalog_fixture_static_fidelity_paints() {
        // Proof over the real fixture: the static (non-binding) fidelity
        // wiring of the catalog overhaul — exact tone backgrounds, variant
        // measures and per-node typography/colors — lands on the planned
        // paint.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        // Progress bars: the four bars paint primary/success/warning/
        // danger (CSS .progress-bar + .success/.warning/.danger).
        let bars = "root/main/content/sec-misc/d-progress/d-progress-body";
        for (path, color) in [
            ("d-progress-p1/bar", 0x2f6fed),
            ("d-progress-p2/d-progress-bar", 0x2e9e5b),
            ("d-progress-p3/d-progress-bar-2", 0xb97e0f),
            ("d-progress-p4/d-progress-bar-3", 0xd64545),
        ] {
            let bar =
                find_render(&plan, &format!("{bars}/{path}")).unwrap_or_else(|| panic!("{path}"));
            assert_eq!(
                bar.paint.background,
                Some(Background::Color(rgb(color))),
                "{path}"
            );
        }

        // Avatar variants (static nodes — repeat items cannot carry
        // per-item geometry): lg 64px with 18px initials, sm 28px with
        // 10.5px initials, square radius 5px, per-variant tones above the
        // `avatar` class default.
        let avatars = "root/main/content/sec-misc/d-avatars/d-avatars-body";
        let ab = find_render(&plan, &format!("{avatars}/av-ab")).expect("lg avatar");
        assert_eq!(ab.width, SizeSpec::Fixed(64.0));
        assert_eq!(
            ab.paint.background,
            Some(Background::Color(rgb(0x2e9e5b))) // $color.success
        );
        let NodePlan::Node(ab_initials) = &ab.children[0] else {
            panic!("expected the initials child");
        };
        assert_eq!(
            ab_initials.text.as_ref().expect("text").font_size,
            Some(18.0)
        );
        let ef = find_render(&plan, &format!("{avatars}/av-ef")).expect("sm avatar");
        assert_eq!(ef.width, SizeSpec::Fixed(28.0));
        assert_eq!(
            ef.paint.background,
            Some(Background::Color(rgb(0xb97e0f))) // $color.warning over the class primary
        );
        let NodePlan::Node(ef_initials) = &ef.children[0] else {
            panic!("expected the initials child");
        };
        assert_eq!(
            ef_initials.text.as_ref().expect("text").font_size,
            Some(10.5)
        );
        let gh = find_render(&plan, &format!("{avatars}/av-gh")).expect("square avatar");
        assert_eq!(gh.paint.radius, Some(5.0)); // $radius.sm over the class full
        // card3's avatar-lg c5 paints the accent tone (#7a5af8).
        let card3_avatar = find_render(
            &plan,
            "root/main/content/sec-cards/d-cards/d-cards-body/card3/card3-body/avatar",
        )
        .expect("card3 avatar");
        assert_eq!(
            card3_avatar.paint.background,
            Some(Background::Color(rgb(0x7a5af8))) // $color.accent
        );

        // Quote: the blockquote's muted color is wired onto the text
        // leaves (no implicit inheritance).
        let quote = "root/main/content/sec-typography/d-quote/d-quote-body/q";
        for leaf in ["q1", "q2"] {
            let text = find_render(&plan, &format!("{quote}/{leaf}"))
                .unwrap_or_else(|| panic!("{leaf} plans"));
            assert_eq!(text.paint.color, Some(rgb(0x5d6a78)), "{leaf}"); // $color.muted
        }

        // Accordion summaries: 15px/600 in the inherited --text color (the
        // ghost variant default would paint 13.5px primary).
        let acc = "root/main/content/sec-navigation/d-accordion/d-accordion-body/acc";
        for (item, summary) in [
            ("item1", "item1-q1"),
            ("item2", "item2-q2"),
            ("item3", "q3"),
        ] {
            let button = find_render(&plan, &format!("{acc}/{item}/{summary}"))
                .unwrap_or_else(|| panic!("{summary} plans"));
            let NodePlan::Node(label) = &button.children[0] else {
                panic!("expected the label child");
            };
            let text = label.text.as_ref().expect("label text");
            assert_eq!(text.font_size, Some(15.0), "{summary}");
            assert_eq!(text.font_weight, Some(600.0), "{summary}");
            assert_eq!(label.paint.color, Some(rgb(0x1d2733)), "{summary}"); // $color.text
        }

        // File button label: 13.2px/600 (CSS .file-label .file-btn).
        let file_btn = find_render(
            &plan,
            "root/main/content/sec-forms/d-form/d-form-body/f-file/file-row/file-btn",
        )
        .expect("file button");
        let NodePlan::Node(file_label) = &file_btn.children[0] else {
            panic!("expected the label child");
        };
        let text = file_label.text.as_ref().expect("label text");
        assert_eq!(text.font_size, Some(13.2));
        assert_eq!(text.font_weight, Some(600.0));

        // Table row cells: 13.5px/400 on the plain cells (CSS .table).
        let row = "root/main/content/sec-tables/d-members/d-members-body/t/d-members-row[str:ana.ribeiro@fictional.io]";
        for cell in ["c1", "c2", "c5"] {
            let text_node = find_render(&plan, &format!("{row}/{cell}"))
                .unwrap_or_else(|| panic!("{cell} plans"));
            assert_eq!(
                text_node.text.as_ref().expect("text").font_size,
                Some(13.5),
                "{cell}"
            );
        }

        // Badge labels: 11.25px/650 (CSS .badge) on every instance.
        let badge_label =
            find_render(&plan, "root/main/topbar/topbar-badge/label").expect("badge label");
        let text = badge_label.text.as_ref().expect("text");
        assert_eq!(text.font_size, Some(11.25));
        assert_eq!(text.font_weight, Some(650.0));

        // dl-horizontal: one 180px+fill grid row per record under a 6px
        // row gap (CSS dl.dl-horizontal grid 180px 1fr, row-gap 6px).
        let dlh = "root/main/content/sec-lists/d-dl-h/d-dl-h-body/dl-h";
        let dlh_box = find_render(&plan, dlh).expect("dl-h container");
        let layout = dlh_box.layout.as_ref().expect("box layout");
        assert_eq!(layout.gap, Some(6.0));
        let first_row =
            find_render(&plan, &format!("{dlh}/dl-h-row[str:Version]")).expect("first dl-h row");
        let layout = first_row.layout.as_ref().expect("grid layout");
        assert_eq!(layout.layout, Layout::Grid);
        assert_eq!(
            layout.columns,
            vec![TrackSpec::Fixed(180.0), TrackSpec::Fill]
        );
        assert_eq!(first_row.children.len(), 2, "dt + dd cells");

        // Legend padding 0 6px rides a wrapper container (text leaves
        // accept no box props).
        let legend_box = find_render(
            &plan,
            "root/main/content/sec-forms/d-form/d-form-body/fs-prefs/fs-prefs-label-box",
        )
        .expect("legend wrapper");
        let layout = legend_box.layout.as_ref().expect("box layout");
        assert_eq!(layout.padding, [0.0, 6.0, 0.0, 6.0]);

        // Brand border: the sidebar-border composite on the brand wrapper,
        // bottom-only (CSS `.sidebar .brand` border-bottom 1px #333f4d).
        let brand_box = find_render(&plan, "root/sidebar/brand-box").expect("brand wrapper");
        let border = brand_box.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0x333f4d)); // $border.sidebar
        assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn catalog_fixture_per_side_borders_plan_single_side_widths() {
        // Proof over the real fixture: the CSS single-side rules are
        // encoded as per-side border widths (the composite's `sides`
        // overrides) and plan as bottom-only / left-only borders — never
        // full-perimeter outlines.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        // `.demo-label` border-bottom 1px var(--border): the demo
        // component's label-box carries `$border.subtle-bottom`.
        let label_box = find_render(&plan, "root/main/content/sec-typography/d-quote/label-box")
            .expect("demo label box");
        let border = label_box.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-bottom
        assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0], "demo-label");

        // `.section > .section-title` border-bottom 2px var(--border):
        // the section component's title-box carries `$border.subtle-2px`.
        let title_box = find_render(&plan, "root/main/content/sec-typography/title-box")
            .expect("section title box");
        let border = title_box.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-2px
        assert_eq!(border.widths, [0.0, 0.0, 2.0, 0.0], "section-title");

        // `blockquote` border-left 4px var(--primary): the quote carries
        // `$border.accent`, left-only.
        let quote = find_render(
            &plan,
            "root/main/content/sec-typography/d-quote/d-quote-body/q",
        )
        .expect("quote");
        let border = quote.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0x2f6fed)); // $border.accent
        assert_eq!(border.widths, [0.0, 0.0, 0.0, 4.0], "quote");

        // `.table thead th` border-bottom 2px var(--border-strong): the
        // table component's head carries `$border.strong-2px-bottom`.
        let head = find_render(
            &plan,
            "root/main/content/sec-tables/d-members/d-members-body/t/d-members-head",
        )
        .expect("table head");
        let border = head.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xb9c2cd)); // $border.strong-2px-bottom
        assert_eq!(border.widths, [0.0, 0.0, 2.0, 0.0], "table-head");

        // `.tabs .tab-inputs` border-bottom 2px var(--border): the tab
        // strip carries `$border.subtle-2px`.
        let tab_bar = find_render(
            &plan,
            "root/main/content/sec-navigation/d-tabs/d-tabs-body/tabs/tab-bar",
        )
        .expect("tab bar");
        let border = tab_bar.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-2px
        assert_eq!(border.widths, [0.0, 0.0, 2.0, 0.0], "tab-bar");

        // `.list-group li` border-bottom 1px var(--border): every repeated
        // row carries `$border.subtle-bottom` (the CSS `:last-child`
        // removal is inexpressible — documented in the fixture README).
        let rows = "root/main/content/sec-lists/d-list-group/d-list-group-body/group";
        for key in ["Overview", "Team members", "Open orders", "Archive"] {
            let row = find_render(&plan, &format!("{rows}/group-li[str:{key}]"))
                .unwrap_or_else(|| panic!("row {key} plans"));
            let border = row.paint.border.as_ref().expect("border");
            assert_eq!(border.color, rgb(0xd8dee6), "{key}"); // $border.subtle-bottom
            assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0], "{key}");
        }

        // `.topbar` border-bottom 1px var(--border): bottom-only
        // (`$border.subtle-bottom`).
        let topbar = find_render(&plan, "root/main/topbar").expect("topbar");
        let border = topbar.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-bottom
        assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0], "topbar");

        // `.footer` border-top 1px var(--border): top-only (the new
        // `$border.subtle-top`).
        let footer = find_render(&plan, "root/main/footer").expect("footer");
        let border = footer.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-top
        assert_eq!(border.widths, [1.0, 0.0, 0.0, 0.0], "footer");

        // `.card-header` border-bottom 1px / `.card-footer` border-top 1px
        // var(--border) — the modal head/foot reuse the same classes (CSS
        // `.modal .modal-head`/`.modal-foot` paint the same sides).
        let cards = "root/main/content/sec-cards/d-cards/d-cards-body";
        let card_head =
            find_render(&plan, &format!("{cards}/card2/card2-head")).expect("card header");
        let border = card_head.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-bottom
        assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0], "card-header");
        let card_foot =
            find_render(&plan, &format!("{cards}/card1/card1-foot")).expect("card footer");
        let border = card_foot.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-top
        assert_eq!(border.widths, [1.0, 0.0, 0.0, 0.0], "card-footer");

        // `.table th, .table td` border-bottom 1px var(--border): every
        // repeated row carries `$border.subtle-bottom` (the CSS
        // `:last-child` removal is inexpressible — documented).
        let table_row = find_render(
            &plan,
            "root/main/content/sec-tables/d-members/d-members-body/t/d-members-row[str:ana.ribeiro@fictional.io]",
        )
        .expect("table row");
        let border = table_row.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xd8dee6)); // $border.subtle-bottom
        assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0], "table-row");

        // `.tooltip` border-bottom 1px dotted var(--muted): bottom-only
        // dotted (the new `$border.dotted-bottom`), never a full-perimeter
        // dotted outline.
        let tooltip = find_render(
            &plan,
            "root/main/content/sec-misc/d-tooltip/d-tooltip-body/d-tooltip-p",
        )
        .expect("tooltip text");
        let border = tooltip.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0x5d6a78)); // $border.dotted-bottom
        assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0], "tooltip");
    }

    #[test]
    fn catalog_fixture_nav_and_spacing_fidelity() {
        // Proof over the real fixture: the sidebar nav links plan
        // left-aligned (CSS `.nav a` is a left-aligned block; the engine
        // button default is justify center, so the `nav-link` class
        // declares `style.justify: start`, which sits above the props and
        // the primitive defaults in the cascade), the nav group carries no
        // gap (CSS has none between links), and the CSS bottom-only margins
        // plan as explicit edge arrays — never `Spacing::All` expansion.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        // Nav link button: justify start from the class cascade.
        let nav_link = find_render(
            &plan,
            "root/sidebar/nav/nav-group[str:Layouts]/nav-link[str:layouts]",
        )
        .expect("nav link");
        let layout = nav_link.layout.as_ref().expect("box layout");
        assert_eq!(layout.justify, Justify::Start, "nav-link justify");

        // Nav group: zero gap between the section label and the links.
        let nav_group =
            find_render(&plan, "root/sidebar/nav/nav-group[str:Layouts]").expect("nav group");
        let layout = nav_group.layout.as_ref().expect("box layout");
        assert_eq!(layout.gap, Some(0.0), "nav-group gap");

        // Accordion summaries: fill-width ghost buttons whose CSS rule is
        // `justify-content: space-between` — the label paints at start.
        let acc = "root/main/content/sec-navigation/d-accordion/d-accordion-body/acc";
        for path in ["item1/item1-q1", "item2/item2-q2", "item3/q3"] {
            let button = find_render(&plan, &format!("{acc}/{path}"))
                .unwrap_or_else(|| panic!("{path} plans"));
            let layout = button.layout.as_ref().expect("box layout");
            assert_eq!(layout.justify, Justify::Start, "{path} justify");
        }

        // `.demo` margin-bottom 18px: the demo component root plans
        // bottom-only edges.
        let demo =
            find_render(&plan, "root/main/content/sec-typography/d-quote").expect("demo instance");
        let layout = demo.layout.as_ref().expect("box layout");
        assert_eq!(layout.margin, [0.0, 0.0, 18.0, 0.0], "demo margin");

        // `.section` margin-bottom 44px.
        let section =
            find_render(&plan, "root/main/content/sec-typography").expect("section instance");
        let layout = section.layout.as_ref().expect("box layout");
        assert_eq!(layout.margin, [0.0, 0.0, 44.0, 0.0], "section margin");

        // `.field` margin-bottom 16px.
        let field = find_render(
            &plan,
            "root/main/content/sec-forms/d-form/d-form-body/f-name",
        )
        .expect("field instance");
        let layout = field.layout.as_ref().expect("box layout");
        assert_eq!(layout.margin, [0.0, 0.0, 16.0, 0.0], "field margin");

        // The `.mt` full-width button: margin-top 16px only.
        let full_width = find_render(
            &plan,
            "root/main/content/sec-buttons/d-states/d-states-body/d-states-b3",
        )
        .expect("full-width button");
        let layout = full_width.layout.as_ref().expect("box layout");
        assert_eq!(layout.margin, [16.0, 0.0, 0.0, 0.0], "mt margin");

        // `.content` flex:1: main and content plan height fill, so the
        // content scroller's viewport is constrained (the driver test
        // `catalog_content_scroller_has_positive_vertical_range_production`
        // proves the positive range on the real window).
        let main = find_render(&plan, "root/main").expect("main");
        assert_eq!(main.height, SizeSpec::Fill, "main height");
        let content = find_render(&plan, "root/main/content").expect("content");
        assert_eq!(content.height, SizeSpec::Fill, "content height");
    }

    #[test]
    fn catalog_fixture_tables_plan_aligned_fixed_width_columns() {
        // Proof over the real fixture: every table's head row and data rows
        // carry the SAME explicit per-column widths (columns align across
        // head and rows), the badge cells sit in fixed-width wrappers, and
        // the wrap plans `align: start` + `scroll: horizontal` so the rows
        // hug their (wider-than-viewport) content width and the horizontal
        // scrollbar engages — the driver test
        // `catalog_table_scrollers_have_positive_horizontal_range_production`
        // proves the positive range on the real window.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        // (table path, head id, first row path, expected column widths)
        let cases: [(&str, &str, &str, &[f32]); 4] = [
            (
                "root/main/content/sec-tables/d-members/d-members-body/t",
                "d-members-head",
                "d-members-row[str:ana.ribeiro@fictional.io]",
                &[200.0, 220.0, 300.0, 160.0, 120.0],
            ),
            (
                "root/main/content/sec-tables/d-orders/d-orders-body/d-orders-t",
                "d-orders-head",
                "d-orders-row[str:#1042]",
                &[180.0, 260.0, 220.0, 220.0, 200.0],
            ),
            (
                "root/main/content/sec-tables/d-invoices/d-invoices-body/d-invoices-t",
                "d-invoices-head",
                "d-invoices-row[str:INV-2025-011]",
                &[180.0, 220.0, 160.0, 160.0, 160.0, 160.0],
            ),
            (
                "root/main/content/sec-tables/d-products/d-products-body/d-products-t",
                "d-products-head",
                "d-products-row[str:SKU-8801]",
                &[
                    140.0, 260.0, 160.0, 140.0, 100.0, 100.0, 160.0, 160.0, 160.0, 200.0,
                ],
            ),
        ];
        for (table_path, head_id, row_path, widths) in cases {
            // The wrap: horizontal scroll + align start (children hug their
            // content width instead of cross-axis stretching).
            let table = find_render(&plan, table_path).expect("table wrap");
            let layout = table.layout.as_ref().expect("box layout");
            assert_eq!(layout.scroll, Scroll::Horizontal, "{table_path} scroll");
            assert_eq!(layout.align, Align::Start, "{table_path} align");

            // Head columns carry the explicit widths.
            let head = find_render(&plan, &format!("{table_path}/{head_id}")).expect("table head");
            assert_eq!(head.children.len(), widths.len(), "{head_id} columns");
            for (child, expected) in head.children.iter().zip(widths.iter()) {
                let NodePlan::Node(col) = child else {
                    panic!("expected a column text, got {child:?}")
                };
                assert_eq!(col.width, SizeSpec::Fixed(*expected), "{head_id} col");
            }

            // Row cells carry the same widths (badge cells through their
            // fixed-width wrapper), so columns align across head and rows.
            let row = find_render(&plan, &format!("{table_path}/{row_path}")).expect("table row");
            assert_eq!(row.children.len(), widths.len(), "{row_path} cells");
            for (child, expected) in row.children.iter().zip(widths.iter()) {
                let NodePlan::Node(cell) = child else {
                    panic!("expected a cell, got {child:?}")
                };
                assert_eq!(cell.width, SizeSpec::Fixed(*expected), "{row_path} cell");
            }
        }
    }

    #[test]
    fn catalog_fixture_codeblock_plans_nowrap_text_in_a_horizontal_scroller() {
        // Proof over the real fixture: the codeblock `pre` wrap plans
        // `scroll: horizontal` and its code text plans `wrap: nowrap`, so
        // the text measures and reports its full unwrapped width instead
        // of wrapping and the horizontal scrollbar engages — the driver
        // test `catalog_codeblock_scroller_has_positive_horizontal_range_production`
        // proves the positive range on the real window.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        let pre_path = "root/main/content/sec-typography/d-code/d-code-body/pre";
        let pre = find_render(&plan, pre_path).expect("codeblock wrap");
        let layout = pre.layout.as_ref().expect("box layout");
        assert_eq!(layout.scroll, Scroll::Horizontal, "codeblock scroll");

        let code = find_render(&plan, &format!("{pre_path}/code")).expect("code text");
        assert_eq!(
            code.text.as_ref().expect("text render").wrap,
            TextWrap::Nowrap,
            "code text wrap"
        );
    }

    #[test]
    fn fn_visibility_plans_an_identified_placeholder() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        let mut root = frame.root.clone();
        root.children = vec![parse_node(
            r#"{ "id": "dyn", "type": "container", "visible": "fn:has_error" }"#,
        )];
        frame.root = root;
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Placeholder { label, .. } = &root.children[0] else {
            panic!();
        };
        assert_eq!(label, "fn visibility: has_error");
        assert_eq!(
            diags.of_kind(DiagnosticKind::FnVisibilityPlaceholder).len(),
            1
        );
    }

    #[test]
    fn strict_false_visibility_plans_hidden() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let mut root = frame.root.clone();
        root.children = vec![
            parse_node(r#"{ "id": "shown", "type": "container" }"#),
            parse_node(r#"{ "id": "hidden", "type": "container", "visible": "@ui.closed" }"#),
        ];
        frame.root = root;
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        // Hidden plans are filtered at plan time: the hidden child
        // consumes no position in any layout (grid row chunking included).
        assert_eq!(root.children.len(), 1);
        assert!(matches!(root.children[0], NodePlan::Node(_)));
    }

    #[test]
    fn failed_repeat_expansion_plans_a_placeholder_not_nothing() {
        let (workspace, themes) = example_project("hello_tabs_proto");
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
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        // The repeat source cannot be read (mock data): an identified
        // placeholder, never a silent empty render and never a panic.
        let NodePlan::Placeholder { label, .. } = &root.children[0] else {
            panic!("expected placeholder, got {:?}", root.children[0]);
        };
        assert!(label.starts_with("repeat failed"));
        assert!(diags.of_kind(DiagnosticKind::UnsupportedDataSource).len() >= 1);
    }

    #[test]
    fn node_without_repeat_renders_exactly_once() {
        // Caller contract: `node.repeat.is_none()` means render once; the
        // empty expansion of `expand_repeat` must not render nothing.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        assert_eq!(root.children.len(), 0);
        assert!(diags.is_empty());
    }

    #[test]
    fn gradient_background_plans_first_stop_fallback_with_diagnostic() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        // Two stops: GPUI's `linear_gradient` constructor has exactly two
        // stops, so the real gradient is kept and nothing is diagnosed.
        let node: Node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "background": { "type": "linear", "angle": 90,
                             "stops": [ { "color": "#112233", "position": 0 },
                                        { "color": "#ffffff", "position": 1 } ] } } }"##,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        let paint = plan_paint(&style, 1.0, "root/n", &mut diags);
        let Some(Background::Gradient(gradient)) = &paint.background else {
            panic!(
                "expected the two-stop gradient to be kept, got {:?}",
                paint.background
            );
        };
        assert_eq!(gradient.angle, 90.0);
        assert_eq!(gradient.stops.len(), 2);
        assert!(
            diags
                .of_kind(DiagnosticKind::UnsupportedGradientPaint)
                .is_empty()
        );

        // Three stops: GPUI cannot represent them; the first stop color
        // paints with an identified diagnostic stating the exact boundary.
        let node: Node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "background": { "type": "linear", "angle": 90,
                             "stops": [ { "color": "#112233", "position": 0 },
                                        { "color": "#445566", "position": 0.5 },
                                        { "color": "#ffffff", "position": 1 } ] } } }"##,
        );
        let mut diags = RenderDiagnostics::new();
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        let paint = plan_paint(&style, 1.0, "root/n", &mut diags);
        assert_eq!(paint.background, Some(Background::Color(rgb(0x112233))));
        assert_eq!(
            diags
                .of_kind(DiagnosticKind::UnsupportedGradientPaint)
                .len(),
            1
        );

        // Out-of-range stop positions (maintainer decision: never
        // silently clamped): a negative position and a position above 1
        // each produce the identified diagnostic and the first-stop
        // fallback, with the declared values untouched.
        for stops in [
            r##"[ { "color": "#112233", "position": -0.5 },
                { "color": "#ffffff", "position": 1 } ]"##,
            r##"[ { "color": "#112233", "position": 0 },
                { "color": "#ffffff", "position": 1.5 } ]"##,
        ] {
            let template = r##"{ "id": "n", "type": "container",
                 "style": { "background": { "type": "linear", "angle": 90,
                             "stops": STOPS } } }"##;
            let node: Node = parse_node(&template.replace("STOPS", stops));
            let mut diags = RenderDiagnostics::new();
            let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
            let paint = plan_paint(&style, 1.0, "root/n", &mut diags);
            assert_eq!(paint.background, Some(Background::Color(rgb(0x112233))));
            let findings = diags.of_kind(DiagnosticKind::UnsupportedGradientPaint);
            assert_eq!(findings.len(), 1);
            assert!(
                findings[0].message().contains("0..=1"),
                "the diagnostic must state the out-of-range boundary: {}",
                findings[0].message()
            );
        }
    }

    #[test]
    fn dotted_border_plans_dashed_fallback_with_diagnostic() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "width": "2px", "style": "dotted" } } }"##,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        let paint = plan_paint(&style, 2.0, "root/n", &mut diags);
        let border = paint.border.expect("border planned");
        assert_eq!(border.style, BorderLineStyle::Dotted);
        assert_eq!(border.widths, [4.0; 4]); // 2px at 200%
        assert_eq!(
            diags.of_kind(DiagnosticKind::UnsupportedBorderStyle).len(),
            1
        );
    }

    #[test]
    fn per_side_border_plans_scaled_per_side_widths() {
        // The planner scales each side independently: a bottom-only 1px
        // border at 200% plans [0, 0, 2, 0], and a kbd-style 1px border
        // with a 2px bottom plans [2, 2, 4, 2].
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        let node: Node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "width": "0px", "style": "solid",
                                        "sides": { "bottom": { "width": "1px" } } } } }"##,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        let paint = plan_paint(&style, 2.0, "root/n", &mut diags);
        let border = paint.border.expect("border planned");
        assert_eq!(border.widths, [0.0, 0.0, 2.0, 0.0]);
        assert_eq!(border.color, rgb(0xe4e4e7));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        let node: Node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "width": "1px", "style": "solid",
                                        "sides": { "bottom": { "width": "2px" } } } } }"##,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        let paint = plan_paint(&style, 2.0, "root/n", &mut diags);
        assert_eq!(
            paint.border.expect("border planned").widths,
            [2.0, 2.0, 4.0, 2.0]
        );
    }

    #[test]
    fn shadow_radius_opacity_and_scrollbar_composites_are_scaled() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": {
                     "radius": "8px",
                     "opacity": 0.5,
                     "shadow": { "offsetX": "0px", "offsetY": "8px", "blur": "24px",
                                 "spread": "0px", "color": "#00000033" },
                     "scrollbar": { "thumb": "#888888", "track": "#eeeeee",
                                    "width": 8, "radius": 4, "visibility": "always" }
                 } }"##,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        let paint = plan_paint(&style, 2.0, "root/n", &mut diags);
        assert_eq!(paint.radius, Some(16.0));
        assert_eq!(paint.opacity, Some(0.5));
        let shadow = paint.shadow.expect("shadow planned");
        assert_eq!(shadow.offset, (0.0, 16.0));
        assert_eq!(shadow.blur, 48.0);
        assert_eq!(shadow.color, rgba(0x00000033));
        let scrollbar = paint.scrollbar.expect("scrollbar planned");
        assert_eq!(scrollbar.thumb, Some(rgb(0x888888)));
        assert_eq!(scrollbar.track, Some(rgb(0xeeeeee)));
        assert_eq!(scrollbar.width, Some(16.0));
        assert_eq!(scrollbar.radius, Some(8.0));
        assert_eq!(scrollbar.visibility, ScrollbarVisibility::Always);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn box_layout_props_resolve_tokens_refs_and_defaults() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        // gap/padding/margin are `$space.*` token refs; the constructed
        // frame uses the hello brand theme (space.1 = 4px, space.2 = 8px,
        // space.4 = 16px).
        let node: Node = parse_node(
            r#"{ "id": "box", "type": "container",
                 "props": { "container": {
                     "layout": "row", "wrap": true, "scroll": "both",
                     "gap": "$space.2", "padding": ["$space.1", "$space.2"],
                     "margin": "$space.4", "align": "center", "justify": "between",
                     "width": { "mode": "fixed", "value": 250 },
                     "height": { "mode": "fill" },
                     "min_width": 100, "max_width": "$space.4"
                 } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/box",
            &ParentCtx::Viewport,
            2.0,
            "p",
            &mut diags,
        );
        assert_eq!(plan.len(), 1);
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        let layout = render.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert!(layout.wrap);
        assert_eq!(layout.scroll, Scroll::Both);
        assert_eq!(layout.gap, Some(16.0)); // 8px at 200%
        assert_eq!(layout.padding, [8.0, 16.0, 8.0, 16.0]); // 4px/8px at 200%
        assert_eq!(layout.margin, [32.0; 4]); // 16px at 200%
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.justify, Justify::Between);
        assert_eq!(render.width, SizeSpec::Fixed(500.0));
        assert_eq!(render.height, SizeSpec::Fill);
        assert_eq!(render.min_width, Some(200.0));
        assert_eq!(render.max_width, Some(32.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn style_align_and_justify_override_the_box_props() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "box", "type": "container",
                 "props": { "container": { "layout": "row", "align": "start", "justify": "start" } },
                 "style": { "align": "center", "justify": "between" } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/box",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        let layout = render.layout.as_ref().unwrap();
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.justify, Justify::Between);
        assert!(diags.is_empty());
    }

    #[test]
    fn grid_layout_plans_tracks_and_falls_back_without_columns() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": {
                     "layout": "grid",
                     "columns": [ { "track": "fixed", "value": 120 },
                                  { "track": "fill" },
                                  { "track": "adaptive", "min": 140 } ],
                     "row_gap": "$space.2", "col_gap": "$space.1"
                 } },
                 "children": [
                     { "id": "a", "type": "text", "props": { "text": { "content": "A" } } },
                     { "id": "b", "type": "text", "props": { "text": { "content": "B" } } },
                     { "id": "c", "type": "text", "props": { "text": { "content": "C" } } },
                     { "id": "d", "type": "text", "props": { "text": { "content": "D" } } },
                     { "id": "e", "type": "text", "props": { "text": { "content": "E" } } }
                 ] }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/grid",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        let layout = render.layout.as_ref().expect("grid layout");
        assert_eq!(layout.layout, Layout::Grid);
        assert_eq!(
            layout.columns,
            vec![
                TrackSpec::Fixed(120.0),
                TrackSpec::Fill,
                TrackSpec::AdaptiveMin(140.0)
            ]
        );
        assert_eq!(layout.row_gap, Some(8.0));
        assert_eq!(layout.col_gap, Some(4.0));
        assert_eq!(render.children.len(), 5);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // Grid without columns: identified diagnostic, column fallback.
        let no_columns: Node = parse_node(
            r#"{ "id": "g2", "type": "container", "props": { "container": { "layout": "grid" } } }"#,
        );
        let before = diags.len();
        let plan = plan_node_multi(
            &ctx,
            &no_columns,
            &scope,
            "root/g2",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        assert_eq!(render.layout.as_ref().unwrap().layout, Layout::Column);
        assert_eq!(diags.len(), before + 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidComposite
        );
    }

    #[test]
    fn stack_children_plan_center_and_parent_placements() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "stack", "type": "container",
                 "props": { "container": { "layout": "stack" } },
                 "children": [
                     { "id": "base", "type": "text", "props": { "text": { "content": "base" } } },
                     { "id": "badge", "type": "container",
                       "props": { "container": { "position": { "offset": { "x": 4, "y": 8 } } } } },
                     { "id": "corner", "type": "container",
                       "props": { "container": { "position": { "anchor": "stack", "offset": { "x": 1, "y": 2 } } } } },
                     { "id": "anchored", "type": "container",
                       "props": { "container": { "position": { "anchor": "base" } } } }
                 ] }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/stack",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        assert_eq!(render.layout.as_ref().unwrap().layout, Layout::Stack);
        let NodePlan::Node(base) = &render.children[0] else {
            panic!();
        };
        assert_eq!(
            base.stack,
            Some(StackPlacement::Center { offset: (0.0, 0.0) })
        );
        let NodePlan::Node(badge) = &render.children[1] else {
            panic!();
        };
        assert_eq!(
            badge.stack,
            Some(StackPlacement::Center { offset: (4.0, 8.0) })
        );
        let NodePlan::Node(corner) = &render.children[2] else {
            panic!();
        };
        assert_eq!(
            corner.stack,
            Some(StackPlacement::Parent { offset: (1.0, 2.0) })
        );
        let NodePlan::Node(anchored) = &render.children[3] else {
            panic!();
        };
        // `base` is a sibling stack child, but sibling anchoring is not
        // implemented (maintainer decision): the anchor is identified and
        // the child falls back to the default center anchor.
        assert_eq!(
            anchored.stack,
            Some(StackPlacement::Center { offset: (0.0, 0.0) })
        );
        let findings = diags.of_kind(DiagnosticKind::UnsupportedStackAnchor);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/stack/anchored");
        assert_eq!(findings[0].reference(), Some("base"));
    }

    #[test]
    fn stack_anchor_naming_a_non_sibling_node_falls_back_to_center_with_diagnostic() {
        // The anchor names a node that exists in the frame but is not the
        // stack node itself (here: the stack's own parent id): every
        // non-self anchor gets the same diagnosed center fallback.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "stack", "type": "container",
                 "props": { "container": { "layout": "stack" } },
                 "children": [
                     { "id": "lost", "type": "container",
                       "props": { "container": { "position": { "anchor": "root" } } } }
                 ] }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/stack",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        let NodePlan::Node(lost) = &render.children[0] else {
            panic!();
        };
        assert_eq!(
            lost.stack,
            Some(StackPlacement::Center { offset: (0.0, 0.0) })
        );
        let findings = diags.of_kind(DiagnosticKind::UnsupportedStackAnchor);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/stack/lost");
        assert_eq!(findings[0].reference(), Some("root"));
    }

    #[test]
    fn stack_anchor_naming_no_sibling_falls_back_to_center_with_diagnostic() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "stack", "type": "container",
                 "props": { "container": { "layout": "stack" } },
                 "children": [
                     { "id": "base", "type": "text", "props": { "text": { "content": "base" } } },
                     { "id": "lost", "type": "container",
                       "props": { "container": { "position": { "anchor": "missing" } } } }
                 ] }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/stack",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        let NodePlan::Node(lost) = &render.children[1] else {
            panic!();
        };
        assert_eq!(
            lost.stack,
            Some(StackPlacement::Center { offset: (0.0, 0.0) })
        );
        let findings = diags.of_kind(DiagnosticKind::UnsupportedStackAnchor);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/stack/lost");
        assert_eq!(findings[0].reference(), Some("missing"));
    }

    #[test]
    fn position_outside_a_stack_parent_is_identified_and_ignored() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "c", "type": "container",
                 "props": { "container": { "position": { "offset": { "x": 1, "y": 1 } } } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/c",
            &ParentCtx::Flex {
                main_horizontal: false,
            },
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        assert_eq!(render.stack, None);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::MisplacedPosition);
    }

    #[test]
    fn text_content_refs_resolve_and_unresolved_content_is_marked() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(IrValue::Map(
                [("title".to_string(), IrValue::Str("Hello ref".to_string()))]
                    .into_iter()
                    .collect(),
            )),
            endpoint: None,
        });
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let resolved: Node = parse_node(
            r#"{ "id": "t", "type": "text", "props": { "text": { "content": "@data.title" } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &resolved,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        assert_eq!(render.text.as_ref().unwrap().content, "Hello ref");
        assert!(diags.is_empty());

        let unresolved: Node = parse_node(
            r#"{ "id": "t2", "type": "text", "props": { "text": { "content": "@data.missing" } } }"#,
        );
        let plan = plan_node_multi(
            &ctx,
            &unresolved,
            &scope,
            "root/t2",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        assert_eq!(render.text.as_ref().unwrap().content, "[unresolved]");
        assert!(!diags.is_empty());
    }

    #[test]
    fn text_wrap_prop_plans_nowrap_and_defaults_to_wrap() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        // Absent prop -> the documented default `wrap` (existing documents
        // plan unchanged).
        let plain: Node = parse_node(
            r#"{ "id": "t", "type": "text", "props": { "text": { "content": "hi" } } }"#,
        );
        let plan = plan_node_multi(
            &ctx,
            &plain,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        assert_eq!(render.text.as_ref().unwrap().wrap, TextWrap::Wrap);

        // `wrap: "nowrap"` plans through to the text render.
        let nowrap: Node = parse_node(
            r#"{ "id": "t", "type": "text", "props": { "text": { "content": "hi", "wrap": "nowrap" } } }"#,
        );
        let plan = plan_node_multi(
            &ctx,
            &nowrap,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        assert_eq!(render.text.as_ref().unwrap().wrap, TextWrap::Nowrap);
        assert!(diags.is_empty());
    }

    #[test]
    fn typography_composite_drives_text_metrics_and_is_scaled() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        // A literal typography composite wins over the `size` prop.
        let node: Node = parse_node(
            r##"{ "id": "t", "type": "text",
                 "props": { "text": { "content": "Styled", "size": "$text.md" } },
                 "style": { "typography": { "fontFamily": "Inter", "fontSize": "20px",
                                            "fontWeight": 700, "lineHeight": "28px" } } }"##,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            2.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        let text = render.text.as_ref().expect("text render");
        assert_eq!(text.content, "Styled");
        // The composite wins over `$text.md` (15px): 20px at 200% = 40.
        assert_eq!(text.font_size, Some(40.0));
        assert_eq!(text.font_weight, Some(700.0));
        assert_eq!(text.line_height, Some(56.0));
        assert_eq!(text.font_family, Some("Inter".to_string()));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn text_size_prop_applies_when_no_typography_composite() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "t", "type": "text",
                 "props": { "text": { "content": "Sized", "size": "$text.xl" } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!();
        };
        let text = render.text.as_ref().expect("text render");
        assert_eq!(text.font_size, Some(28.0)); // $text.xl = 28px
        assert_eq!(text.font_weight, None);
        assert_eq!(text.line_height, None);
        assert!(diags.is_empty());
    }

    #[test]
    fn element_ids_are_namespaced_by_placement_and_stable() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let ctx = hello_ctx(&workspace, &themes);
        let mut diags = RenderDiagnostics::new();
        let plan_a = plan_frame(&ctx, 1.0, "hello-mobile", &mut diags);
        let plan_b = plan_frame(&ctx, 1.0, "hello-watch", &mut diags);
        let (NodePlan::Node(a), NodePlan::Node(b)) = (&plan_a, &plan_b) else {
            panic!();
        };
        assert_eq!(a.element_id, "12:hello-mobile::4:root");
        assert_eq!(b.element_id, "11:hello-watch::4:root");
        assert_ne!(a.element_id, b.element_id);
        // The node paths themselves are placement-independent and stable.
        assert_eq!(a.node_path, b.node_path);
    }

    // -- review round: namespacing, hidden grid cells, grid props, cascade --

    #[test]
    fn placement_id_prefix_namespaces_generation_board_and_placement() {
        // Length-prefixed components: "g{gen}::{len}:{board}::{len}:{placement}".
        assert_eq!(
            placement_id_prefix(0, "hello.board.json", "hello-mobile"),
            "g0::16:hello.board.json::12:hello-mobile"
        );
        // The generation separates project opens; the board path separates
        // boards that reuse a placement id.
        assert_ne!(
            placement_id_prefix(0, "a.board.json", "shared"),
            placement_id_prefix(0, "b.board.json", "shared")
        );
        assert_ne!(
            placement_id_prefix(0, "a.board.json", "shared"),
            placement_id_prefix(1, "a.board.json", "shared")
        );
    }

    #[test]
    fn id_encoding_is_injective_with_separators_in_components() {
        // Raw `::` joining would collide: ("a::b", "c") vs ("a", "b::c")
        // both produce "g0::a::b::c". Length-prefixing makes every
        // component self-delimiting, so no two distinct triples collide.
        assert_ne!(
            placement_id_prefix(0, "a::b", "c"),
            placement_id_prefix(0, "a", "b::c")
        );
        assert_ne!(
            placement_id_prefix(0, "a", "b::c"),
            placement_id_prefix(0, "a::b::c", "")
        );
        // The generation boundary holds for separator-containing paths.
        assert_ne!(
            placement_id_prefix(0, "a::b.json", "p::q"),
            placement_id_prefix(1, "a::b.json", "p::q")
        );
        // namespaced_element_id: (prefix, path) pairs are injective too.
        assert_ne!(
            namespaced_element_id("p::x", "root"),
            namespaced_element_id("p", "x::root")
        );
        // The outer board scroll id carries the project generation and an
        // escaped (length-prefixed) board path.
        assert_eq!(
            board_scroll_element_id(0, "a.board.json"),
            "board-canvas-scroll::g0::12:a.board.json"
        );
        assert_ne!(
            board_scroll_element_id(0, "a::b"),
            board_scroll_element_id(0, "a")
        );
        assert_ne!(
            board_scroll_element_id(0, "a.board.json"),
            board_scroll_element_id(1, "a.board.json")
        );
    }

    #[test]
    fn placeholder_element_ids_are_namespaced() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        // An image whose src cannot resolve (no assets root on this
        // context) plans an identified placeholder (issue #36).
        let node: Node = parse_node(
            r#"{ "id": "bad", "type": "image",
                 "props": { "image": { "src": "logo.png" } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let prefix = placement_id_prefix(0, "hello.board.json", "hello-mobile");
        let plans = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/bad",
            &ParentCtx::Viewport,
            1.0,
            &prefix,
            &mut diags,
        );
        let NodePlan::Placeholder { element_id, .. } = &plans[0] else {
            panic!("expected a placeholder for the unsupported node type");
        };
        assert_eq!(element_id, &namespaced_element_id(&prefix, "root/bad"));
        // Not the raw `::` join: the combiner is injective.
        assert_ne!(element_id, &format!("{prefix}::root/bad"));
    }

    #[test]
    fn hidden_grid_children_consume_no_cells() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let mut root = frame.root.clone();
        root.children = vec![parse_node(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fixed", "value": 100 },
                                  { "track": "fill" } ] } },
                 "children": [
                     { "id": "a", "type": "container" },
                     { "id": "gone", "type": "container", "visible": "@ui.closed" },
                     { "id": "b", "type": "container" },
                     { "id": "c", "type": "container" }
                 ] }"#,
        )];
        frame.root = root;
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!();
        };
        let NodePlan::Node(grid) = &root.children[0] else {
            panic!();
        };
        let layout = grid.layout.as_ref().expect("grid is a box");
        assert_eq!(layout.layout, Layout::Grid);
        // The hidden child is filtered at plan time: three visible cells
        // over two tracks chunk into rows of (2, 1) — the hidden child
        // would otherwise have occupied the second cell of row one.
        assert_eq!(grid.children.len(), 3);
        let ids: Vec<&str> = grid
            .children
            .iter()
            .map(|plan| match plan {
                NodePlan::Node(render) => node_id(&render.node_path),
                _ => panic!("expected node plans"),
            })
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(grid_row_chunks(grid.children.len(), 2), [(0, 2), (2, 1)]);
    }

    // -- explicit grid child placement (`span`) ---------------------------

    /// Plan one grid node and return its render plus the diagnostics.
    fn plan_grid(node_json: &str) -> (NodeRender, RenderDiagnostics) {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(node_json);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plan = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/grid",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plan[0] else {
            panic!("grid must plan as a node")
        };
        (render.clone(), diags)
    }

    #[test]
    fn grid_span_places_children_at_declared_cells() {
        let (render, diags) = plan_grid(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fixed", "value": 100 },
                                  { "track": "fill" },
                                  { "track": "adaptive", "min": 120 } ] } },
                 "children": [
                     { "id": "a", "type": "container" },
                     { "id": "b", "type": "container",
                       "props": { "container": { "span": [2, 1] } } },
                     { "id": "c", "type": "container" },
                     { "id": "d", "type": "text",
                       "props": { "text": { "content": "D", "span": [1, 2] } } }
                 ] }"#,
        );
        let layout = render.layout.as_ref().expect("grid layout");
        // Three passes: the fully explicit claims (b at column 2 row 1, d —
        // a LEAF child — at column 1 row 2) are reserved first; the auto
        // children flow around them in source order. Cells are 0-based
        // (row, col).
        assert_eq!(
            layout.grid_cells,
            Some(vec![
                GridCell { row: 0, col: 0 },
                GridCell { row: 0, col: 1 },
                GridCell { row: 0, col: 2 },
                GridCell { row: 1, col: 0 },
            ])
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn grid_span_explicit_claim_wins_over_an_earlier_auto_child() {
        let (render, diags) = plan_grid(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                 "children": [
                     { "id": "a", "type": "container" },
                     { "id": "b", "type": "container",
                       "props": { "container": { "span": [1, 1] } } }
                 ] }"#,
        );
        // b's declared cell is reserved before auto flow runs, so a flows
        // around it even though a is earlier in source order.
        assert_eq!(
            render.layout.as_ref().unwrap().grid_cells,
            Some(vec![
                GridCell { row: 0, col: 1 },
                GridCell { row: 0, col: 0 },
            ])
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn grid_partial_spans_place_on_their_fixed_axis() {
        let (render, diags) = plan_grid(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                 "children": [
                     { "id": "a", "type": "container",
                       "props": { "container": { "span": [2, null] } } },
                     { "id": "b", "type": "container",
                       "props": { "container": { "span": [null, 2] } } },
                     { "id": "c", "type": "container" }
                 ] }"#,
        );
        // a: column 2 fixed, earliest row with that column free -> (0, 1).
        // b: row 2 fixed, first free column in that row -> (1, 0).
        // c: auto, first free cell in row-major order -> (0, 0).
        assert_eq!(
            render.layout.as_ref().unwrap().grid_cells,
            Some(vec![
                GridCell { row: 0, col: 1 },
                GridCell { row: 1, col: 0 },
                GridCell { row: 0, col: 0 },
            ])
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn grid_without_spans_assigns_no_cells() {
        // All-auto grid: no assignment, the source-order chunking emit is
        // unchanged (existing documents render exactly as before).
        let (render, diags) = plan_grid(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                 "children": [
                     { "id": "a", "type": "container" },
                     { "id": "b", "type": "container" },
                     { "id": "c", "type": "container" }
                 ] }"#,
        );
        assert_eq!(render.layout.as_ref().unwrap().grid_cells, None);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn grid_span_on_an_auto_fit_grid_is_diagnosed_and_not_assigned() {
        // Invalid IR (load validation rejects it): the planner stays total —
        // no cell assignment, one identified diagnostic.
        let (render, diags) = plan_grid(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "adaptive", "min": 120 } ] } },
                 "children": [
                     { "id": "a", "type": "container",
                       "props": { "container": { "span": [1, 1] } } },
                     { "id": "b", "type": "container" }
                 ] }"#,
        );
        assert_eq!(render.layout.as_ref().unwrap().grid_cells, None);
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidGridSpan
        );
    }

    #[test]
    fn grid_span_conflict_is_diagnosed_and_auto_placed() {
        // Two children declaring the same cell — load validation rejects
        // this document; the planner stays total: the later claim is
        // diagnosed and auto-placed, and no two children share a cell.
        let (render, diags) = plan_grid(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                 "children": [
                     { "id": "a", "type": "container",
                       "props": { "container": { "span": [1, 1] } } },
                     { "id": "b", "type": "container",
                       "props": { "container": { "span": [1, 1] } } }
                 ] }"#,
        );
        assert_eq!(
            render.layout.as_ref().unwrap().grid_cells,
            Some(vec![
                GridCell { row: 0, col: 0 },
                GridCell { row: 0, col: 1 },
            ])
        );
        assert_eq!(diags.len(), 1);
        let diagnostic = diags.items().last().unwrap();
        assert_eq!(diagnostic.kind(), DiagnosticKind::InvalidGridSpan);
        assert!(
            diagnostic.message().contains("already claimed"),
            "got: {diagnostic:?}"
        );
    }

    #[test]
    fn grid_span_hidden_and_overlay_children_consume_no_cell() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let mut root = frame.root.clone();
        root.children = vec![parse_node(
            r#"{ "id": "grid", "type": "container",
                 "props": { "container": { "layout": "grid",
                     "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                 "children": [
                     { "id": "a", "type": "container",
                       "props": { "container": { "span": [2, 1] } } },
                     { "id": "gone", "type": "container", "visible": "@ui.closed" },
                     { "id": "ov", "type": "overlay" },
                     { "id": "b", "type": "container" }
                 ] }"#,
        )];
        frame.root = root;
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let NodePlan::Node(root) = &plan else {
            panic!()
        };
        let NodePlan::Node(grid) = &root.children[0] else {
            panic!()
        };
        // The hidden child is filtered at plan time; the overlay still
        // plans inline (hoisted later) but consumes no cell.
        assert_eq!(grid.children.len(), 3);
        // The assignment covers exactly the post-hoist child list [a, b]:
        // a claims its declared cell (0, 1); b auto-flows to (0, 0).
        assert_eq!(
            grid.layout.as_ref().unwrap().grid_cells,
            Some(vec![
                GridCell { row: 0, col: 1 },
                GridCell { row: 0, col: 0 },
            ])
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn grid_gap_is_the_shorthand_and_align_is_diagnosed() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        // `gap` alone on a grid fills both row_gap and col_gap.
        let node: Node = parse_node(
            r#"{ "id": "g", "type": "container",
                 "props": { "container": { "layout": "grid", "gap": "$space.2",
                     "columns": [ { "track": "fill" } ] } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plans = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/g",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plans[0] else {
            panic!();
        };
        let layout = render.layout.as_ref().unwrap();
        assert_eq!(layout.row_gap, Some(8.0));
        assert_eq!(layout.col_gap, Some(8.0));
        assert!(diags.is_empty());

        // `align` on a grid has no documented meaning: identified, citing
        // the docs restriction, instead of silently ignored.
        let node: Node = parse_node(
            r#"{ "id": "g", "type": "container",
                 "props": { "container": { "layout": "grid", "align": "center",
                     "columns": [ { "track": "fill" } ] } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let plans = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/g",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plans[0] else {
            panic!();
        };
        // The prop is still planned (the flex value is harmless) but the
        // diagnostic records that it has no grid meaning.
        assert!(render.layout.is_some());
        let findings = diags.of_kind(DiagnosticKind::UnsupportedLayoutProp);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/g");
    }

    #[test]
    fn uncolored_text_uses_the_ir_theme_default_text_color() {
        // docs/ir-styles.md §2: no implicit inheritance, and IR content
        // colors never follow the system appearance. A text node without
        // `style.color` renders in the theme's `color.on-surface` token
        // (the hello_tabs_proto brand theme defines #1a1a1a), not the
        // app/system foreground.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "t", "type": "text",
                 "props": { "text": { "content": "plain" } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plans = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plans[0] else {
            panic!();
        };
        assert_eq!(render.paint.color, Some(rgb(0x1a1a1a)));

        // A declared color wins over the default.
        let node: Node = parse_node(
            r##"{ "id": "t", "type": "text",
                 "props": { "text": { "content": "plain" } },
                 "style": { "color": "#ff0000" } }"##,
        );
        let mut diags = RenderDiagnostics::new();
        let plans = plan_node_multi(
            &ctx,
            &node,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plans[0] else {
            panic!();
        };
        assert_eq!(render.paint.color, Some(rgb(0xff0000)));
    }

    /// A `brand` theme set whose documents do NOT define
    /// `color.on-surface` (light base + dark mode extending it).
    fn themes_without_on_surface() -> crate::ThemeSet {
        let base: crate::Theme = serde_json::from_str(
            r##"{ "name": "brand", "mode": "light",
                  "groups": { "color": { "$type": "color",
                      "tokens": { "surface": { "$value": "#ffffff" } } } } }"##,
        )
        .unwrap();
        let dark: crate::Theme = serde_json::from_str(
            r##"{ "name": "brand", "mode": "dark", "extends": "brand",
                  "groups": { "color": { "$type": "color",
                      "tokens": { "surface": { "$value": "#000000" } } } } }"##,
        )
        .unwrap();
        crate::ThemeSet::new(&[base, dark]).unwrap()
    }

    fn plan_uncolored_text(ctx: &EvalContext) -> PaintPlan {
        let node: Node = parse_node(
            r#"{ "id": "t", "type": "text",
                 "props": { "text": { "content": "plain" } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();
        let plans = plan_node_multi(
            ctx,
            &node,
            &scope,
            "root/t",
            &ParentCtx::Viewport,
            1.0,
            "p",
            &mut diags,
        );
        let NodePlan::Node(render) = &plans[0] else {
            panic!();
        };
        render.paint.clone()
    }

    #[test]
    fn uncolored_text_falls_back_to_the_fixed_neutral_when_the_token_is_missing() {
        // Maintainer decision (docs/ir-styles.md §2): when the theme does
        // not resolve `color.on-surface`, uncolored text renders in the
        // named fixed neutral FALLBACK_TEXT_COLOR — never the GPUI /
        // system Label default.
        let (workspace, _themes) = example_project("hello_tabs_proto");
        let themes = themes_without_on_surface();
        let frame = constructed_frame();
        let ctx = EvalContext::new(&workspace, &themes, "constructed.frame.json", &frame, None);
        let paint = plan_uncolored_text(&ctx);
        assert_eq!(paint.color, Some(FALLBACK_TEXT_COLOR));
        // The constant is the fixed mid-gray #6b7280.
        assert_eq!(FALLBACK_TEXT_COLOR, rgb(0x6b7280));
    }

    #[test]
    fn text_fallback_is_independent_of_light_and_dark_modes() {
        // The same missing-token theme set in both modes: the fallback
        // color is identical in light and dark — no system-appearance
        // dependency (the dark mode extends the light base, which also
        // lacks the token, so the cascade misses it too).
        let (workspace, _themes) = example_project("hello_tabs_proto");
        let themes = themes_without_on_surface();
        let light_frame = constructed_frame();
        let doc: crate::Document = serde_json::from_str(
            r#"{ "Frame": { "id": "dark", "theme": { "name": "brand", "mode": "dark" },
                   "viewport": { "width": 800, "height": 600 },
                   "root": { "id": "root", "type": "page" } } }"#,
        )
        .unwrap();
        let crate::Document::Frame(dark_frame) = doc else {
            panic!("expected Frame");
        };
        let light_ctx = EvalContext::new(
            &workspace,
            &themes,
            "constructed.frame.json",
            &light_frame,
            None,
        );
        let dark_ctx = EvalContext::new(&workspace, &themes, "dark.frame.json", &dark_frame, None);
        let light = plan_uncolored_text(&light_ctx);
        let dark = plan_uncolored_text(&dark_ctx);
        assert_eq!(light.color, Some(FALLBACK_TEXT_COLOR));
        assert_eq!(dark.color, Some(FALLBACK_TEXT_COLOR));
        assert_eq!(light.color, dark.color);
    }

    // -- Buttons: built-in primitive defaults + label painting ---------------

    #[test]
    fn button_plans_a_box_with_its_convenience_label() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "save", "type": "button",
                     "props": { "button": { "label": "Save", "variant": "primary" } } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let button = find_render(&plan, "root/save").expect("button plans");
        // Layout defaults: row, center/center, 8px/16px padding; hug sizing.
        assert_eq!(button.kind, RenderKind::Button);
        let layout = button.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.justify, Justify::Center);
        assert_eq!(layout.padding, [8.0, 16.0, 8.0, 16.0]);
        assert_eq!(button.width, SizeSpec::Hug);
        assert_eq!(button.height, SizeSpec::Hug);
        // Variant colors resolve through the frame theme when the token
        // exists: the hello_tabs brand theme defines $color.primary as
        // #4f46e5 — NOT the #2f6fed literal fallback.
        assert_eq!(
            button.paint.background,
            Some(Background::Color(rgb(0x4f46e5)))
        );
        let border = button.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0x4f46e5));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Solid);
        // Absent optional default tokens take the literal fallbacks
        // silently: this theme defines neither $color.on-accent nor
        // $radius.sm.
        assert_eq!(button.paint.color, Some(rgb(0xffffff)));
        assert_eq!(button.paint.radius, Some(5.0));
        assert_eq!(button.paint.opacity, None);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        // The label paints as a synthetic centered text child carrying
        // the button's resolved color and the built-in typography.
        assert_eq!(button.children.len(), 1);
        let NodePlan::Node(label) = &button.children[0] else {
            panic!("expected the label child, got {:?}", button.children[0]);
        };
        assert_eq!(label.node_path, "root/save/label");
        assert_eq!(label.kind, RenderKind::Text);
        let text = label.text.as_ref().expect("label text");
        assert_eq!(text.content, "Save");
        assert_eq!(text.font_size, Some(13.5));
        assert_eq!(text.font_weight, Some(600.0));
        assert_eq!(text.line_height, Some(18.9));
        assert_eq!(label.paint.color, Some(rgb(0xffffff)));
    }

    #[test]
    fn button_without_matching_theme_tokens_uses_the_literal_fallbacks() {
        // No variant = the CSS .btn default look. The hello_tabs brand
        // theme defines none of $color.surface-alt / $border.strong /
        // $color.text, so every key takes its literal fallback — silently.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "b", "type": "button",
                     "props": { "button": { "label": "Default" } } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let button = find_render(&plan, "root/b").expect("button plans");
        assert_eq!(
            button.paint.background,
            Some(Background::Color(rgb(0xeef1f5)))
        );
        let border = button.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xb9c2cd));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(button.paint.color, Some(rgb(0x1d2733)));
        assert_eq!(button.paint.radius, Some(5.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn button_variant_colors_map_per_variant() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[
                parse_node(
                    r#"{ "id": "sec", "type": "button",
                         "props": { "button": { "label": "S", "variant": "secondary" } } }"#,
                ),
                parse_node(
                    r#"{ "id": "ghost", "type": "button",
                         "props": { "button": { "label": "G", "variant": "ghost" } } }"#,
                ),
            ],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        // Secondary: $color.surface EXISTS in this theme (#ffffff);
        // $border.strong and $color.text are absent → literal fallbacks.
        let secondary = find_render(&plan, "root/sec").expect("secondary plans");
        assert_eq!(
            secondary.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(
            secondary.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd)
        );
        assert_eq!(secondary.paint.color, Some(rgb(0x1d2733)));
        // Ghost: literal transparent background and border (no token
        // refs); the label color follows $color.primary (#4f46e5 here).
        let ghost = find_render(&plan, "root/ghost").expect("ghost plans");
        assert_eq!(
            ghost.paint.background,
            Some(Background::Color(rgba(0x00000000)))
        );
        let ghost_border = ghost.paint.border.as_ref().expect("border");
        assert_eq!(ghost_border.color, rgba(0x00000000));
        assert_eq!(ghost_border.widths, [1.0; 4]);
        assert_eq!(ghost.paint.color, Some(rgb(0x4f46e5)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn disabled_button_paints_group_opacity() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[
                // Prop path.
                parse_node(
                    r#"{ "id": "prop", "type": "button",
                         "props": { "button": { "label": "P", "disabled": true } } }"#,
                ),
                // Binding path, resolving true.
                parse_node(
                    r#"{ "id": "bound-true", "type": "button",
                         "props": { "button": { "label": "T" } },
                         "bindings": { "disabled": "@ui.open" } }"#,
                ),
                // Binding path, resolving false.
                parse_node(
                    r#"{ "id": "bound-false", "type": "button",
                         "props": { "button": { "label": "F" } },
                         "bindings": { "disabled": "@ui.closed" } }"#,
                ),
                // Bindings win over prop literals: prop true, binding false.
                parse_node(
                    r#"{ "id": "binding-wins", "type": "button",
                         "props": { "button": { "label": "W", "disabled": true } },
                         "bindings": { "disabled": "@ui.closed" } }"#,
                ),
            ],
        );
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        assert_eq!(
            find_render(&plan, "root/prop")
                .expect("prop plans")
                .paint
                .opacity,
            Some(0.55)
        );
        assert_eq!(
            find_render(&plan, "root/bound-true")
                .expect("bound-true plans")
                .paint
                .opacity,
            Some(0.55)
        );
        assert_eq!(
            find_render(&plan, "root/bound-false")
                .expect("bound-false plans")
                .paint
                .opacity,
            None
        );
        assert_eq!(
            find_render(&plan, "root/binding-wins")
                .expect("binding-wins plans")
                .paint
                .opacity,
            None,
            "the disabled binding wins over the prop literal"
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn button_children_win_over_the_label() {
        // Free composition: the declared child paints and the label prop
        // is ignored — NOT evaluated, so its broken ref stays silent.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "b", "type": "button",
                     "props": { "button": { "label": "@nope.label" } },
                     "children": [
                       { "id": "icon", "type": "text",
                         "props": { "text": { "content": "X" } } }
                     ] }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let button = find_render(&plan, "root/b").expect("button plans");
        assert_eq!(button.kind, RenderKind::Button);
        assert_eq!(button.children.len(), 1, "only the declared child paints");
        let NodePlan::Node(child) = &button.children[0] else {
            panic!();
        };
        assert_eq!(child.node_path, "root/b/icon");
        assert_eq!(child.text.as_ref().expect("text").content, "X");
        assert!(
            diags.is_empty(),
            "the ignored label ref is never evaluated: {:?}",
            diags.items()
        );
    }

    #[test]
    fn button_without_children_or_label_paints_an_empty_box_with_a_diagnostic() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[
                // No props key at all (the empty-map sentinel).
                parse_node(r#"{ "id": "empty", "type": "button" }"#),
                // A declared-but-unresolvable label ref: its own reference
                // diagnostic, no MissingPrimitiveContent.
                parse_node(
                    r#"{ "id": "broken", "type": "button",
                         "props": { "button": { "label": "@nope.label" } } }"#,
                ),
            ],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let empty = find_render(&plan, "root/empty").expect("empty button plans");
        assert_eq!(empty.kind, RenderKind::Button);
        assert!(empty.children.is_empty());
        let broken = find_render(&plan, "root/broken").expect("broken button plans");
        assert!(broken.children.is_empty());
        let missing = diags.of_kind(DiagnosticKind::MissingPrimitiveContent);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].node_path(), "root/empty");
        assert_eq!(
            diags.of_kind(DiagnosticKind::UnresolvedReference).len(),
            1,
            "only the broken label ref: {:?}",
            diags.items()
        );
    }

    #[test]
    fn button_class_overrides_the_built_in_defaults_per_key() {
        // A class merges ABOVE the built-in defaults per key: the
        // btn-danger class repaints background/border/color, while the
        // radius (the class sets none) keeps the built-in default.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[(
                "btn-danger",
                r##"{"style": {"background": "#d64545",
                              "border": {"color": "#d64545", "width": "1px", "style": "solid"},
                              "color": "#ffffff"}}"##,
            )],
            &[parse_node(
                r#"{ "id": "del", "type": "button", "class": ["btn-danger"],
                     "props": { "button": { "label": "Delete", "variant": "primary" } } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let button = find_render(&plan, "root/del").expect("button plans");
        assert_eq!(
            button.paint.background,
            Some(Background::Color(rgb(0xd64545))),
            "the class beats the primary default (#4f46e5 in this theme)"
        );
        assert_eq!(
            button.paint.border.as_ref().expect("border").color,
            rgb(0xd64545)
        );
        assert_eq!(button.paint.color, Some(rgb(0xffffff)));
        assert_eq!(
            button.paint.radius,
            Some(5.0),
            "keys the class does not set keep the built-in default"
        );
        let NodePlan::Node(label) = &button.children[0] else {
            panic!();
        };
        assert_eq!(label.paint.color, Some(rgb(0xffffff)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn button_padding_default_vs_explicit_node_padding() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[
                parse_node(
                    r#"{ "id": "default", "type": "button",
                         "props": { "button": { "label": "D" } } }"#,
                ),
                parse_node(
                    r#"{ "id": "all", "type": "button",
                         "props": { "button": { "label": "A", "padding": "$space.4" } } }"#,
                ),
                parse_node(
                    r#"{ "id": "edges", "type": "button",
                         "props": { "button": { "label": "E",
                                "padding": ["$space.2", "$space.4"] } } }"#,
                ),
            ],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let padding_of = |path: &str| {
            find_render(&plan, path)
                .and_then(|render| render.layout.as_ref())
                .map(|layout| layout.padding)
        };
        assert_eq!(padding_of("root/default"), Some([8.0, 16.0, 8.0, 16.0]));
        // $space.4 = 16px and $space.2 = 8px in the hello_tabs brand theme.
        assert_eq!(padding_of("root/all"), Some([16.0; 4]));
        assert_eq!(padding_of("root/edges"), Some([8.0, 16.0, 8.0, 16.0]));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn button_sizing_props_still_apply() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "block", "type": "button",
                     "props": { "button": { "label": "Full",
                                "width": { "mode": "fill" },
                                "height": { "mode": "fixed", "value": 40 } } } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let button = find_render(&plan, "root/block").expect("button plans");
        assert_eq!(button.width, SizeSpec::Fill);
        assert_eq!(button.height, SizeSpec::Fixed(40.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn catalog_fixture_buttons_plan_with_variant_colors_and_disabled_opacity() {
        // Proof over the real fixture: the sec-buttons demo buttons plan
        // as boxes with their variant colors (theme-resolved) and the
        // disabled buttons carry the 0.55 group opacity.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        // No button may stay an unsupported placeholder.
        let unsupported = diags.of_kind(DiagnosticKind::UnsupportedNodeType);
        assert!(
            unsupported
                .iter()
                .all(|d| !d.message().contains("`button`")),
            "buttons must plan: {:?}",
            unsupported.iter().map(|d| d.message()).collect::<Vec<_>>()
        );

        let variants = "root/main/content/sec-buttons/d-variants/d-variants-body";
        // Primary: background and border $color.primary (#2f6fed), label
        // $color.on-accent (#ffffff), radius $radius.sm (5px).
        let primary = find_render(&plan, &format!("{variants}/d-variants-b1")).expect("primary");
        assert_eq!(
            primary.paint.background,
            Some(Background::Color(rgb(0x2f6fed)))
        );
        let border = primary.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0x2f6fed));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(primary.paint.color, Some(rgb(0xffffff)));
        assert_eq!(primary.paint.radius, Some(5.0));
        assert_eq!(primary.paint.opacity, None);
        assert_eq!(primary.kind, RenderKind::Button);
        let NodePlan::Node(label) = &primary.children[0] else {
            panic!("expected the label child");
        };
        assert_eq!(label.text.as_ref().expect("text").content, "Primary");
        assert_eq!(label.text.as_ref().expect("text").font_size, Some(13.5));
        assert_eq!(label.paint.color, Some(rgb(0xffffff)));

        // Secondary: background $color.surface, border $border.strong,
        // label $color.text.
        let secondary =
            find_render(&plan, &format!("{variants}/d-variants-b2")).expect("secondary");
        assert_eq!(
            secondary.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(
            secondary.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd)
        );
        assert_eq!(secondary.paint.color, Some(rgb(0x1d2733)));

        // Ghost: transparent background and border, label $color.primary.
        let ghost = find_render(&plan, &format!("{variants}/d-variants-b3")).expect("ghost");
        assert_eq!(
            ghost.paint.background,
            Some(Background::Color(rgba(0x00000000)))
        );
        assert_eq!(
            ghost.paint.border.as_ref().expect("border").color,
            rgba(0x00000000)
        );
        assert_eq!(ghost.paint.color, Some(rgb(0x2f6fed)));

        // No variant (the CSS .btn default): background $color.surface-alt,
        // border $border.strong, label $color.text.
        let default = find_render(&plan, &format!("{variants}/d-variants-b6")).expect("default");
        assert_eq!(
            default.paint.background,
            Some(Background::Color(rgb(0xeef1f5)))
        );
        assert_eq!(
            default.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd)
        );
        assert_eq!(default.paint.color, Some(rgb(0x1d2733)));

        // The btn-danger CLASS merges above the no-variant defaults.
        let danger = find_render(&plan, &format!("{variants}/d-variants-b4")).expect("danger");
        assert_eq!(
            danger.paint.background,
            Some(Background::Color(rgb(0xd64545)))
        );
        assert_eq!(danger.paint.color, Some(rgb(0xffffff)));

        // The btn-sm CLASS typography ($type.caption: 12px/600/16px) beats
        // the built-in 13.5px/18.9px label defaults on the label child.
        let small = find_render(
            &plan,
            "root/main/content/sec-buttons/d-sizes/d-sizes-body/d-sizes-b1",
        )
        .expect("small button");
        let NodePlan::Node(small_label) = &small.children[0] else {
            panic!("expected the label child");
        };
        let small_text = small_label.text.as_ref().expect("text");
        assert_eq!(small_text.font_size, Some(12.0));
        assert_eq!(small_text.line_height, Some(16.0));

        // Disabled buttons (prop path) carry the 0.55 group opacity.
        let states = "root/main/content/sec-buttons/d-states/d-states-body";
        let disabled_primary =
            find_render(&plan, &format!("{states}/row/d-states-b1")).expect("disabled primary");
        assert_eq!(disabled_primary.paint.opacity, Some(0.55));
        let disabled_secondary =
            find_render(&plan, &format!("{states}/row/d-states-b2")).expect("disabled secondary");
        assert_eq!(disabled_secondary.paint.opacity, Some(0.55));
        let ghost_disabled = find_render(
            &plan,
            "root/main/content/sec-forms/d-form/d-form-body/form-actions/ghost-disabled",
        )
        .expect("ghost disabled");
        assert_eq!(ghost_disabled.paint.opacity, Some(0.55));
    }

    // -- Leaf controls: text_input + select (static initial paint) ----------

    #[test]
    fn control_value_strings_and_password_masks_are_pure() {
        // Scalars paint their raw/JSON-literal form; composites are not
        // paintable content.
        assert_eq!(
            control_value_string(&IrValue::Str("ada".into())),
            Some("ada".to_string())
        );
        assert_eq!(
            control_value_string(&IrValue::Int(60)),
            Some("60".to_string())
        );
        assert_eq!(
            control_value_string(&IrValue::Float(1.5)),
            Some("1.5".to_string())
        );
        assert_eq!(
            control_value_string(&IrValue::Bool(true)),
            Some("true".to_string())
        );
        assert_eq!(
            control_value_string(&IrValue::Map(std::collections::BTreeMap::new())),
            None
        );
        assert_eq!(control_value_string(&IrValue::List(Vec::new())), None);
        // One bullet per CHARACTER (not byte): a multi-byte character
        // still masks to exactly one bullet.
        assert_eq!(mask_password("hunter2"), "\u{2022}".repeat(7));
        assert_eq!(mask_password("é✓"), "\u{2022}".repeat(2));
        assert_eq!(mask_password(""), "");
    }

    #[test]
    fn text_input_plans_the_chrome_box_with_placeholder_when_unbound() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "email", "type": "text_input",
                     "props": { "text_input": { "placeholder": "Email" } } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let input = find_render(&plan, "root/email").expect("text_input plans");
        assert_eq!(input.kind, RenderKind::TextInput);
        // Layout defaults: row, align center, justify start, 8px/11px
        // padding; width defaults to FILL (the .input rule's width:100%),
        // height hugs.
        let layout = input.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.justify, Justify::Start);
        assert_eq!(layout.padding, [8.0, 11.0, 8.0, 11.0]);
        assert_eq!(input.width, SizeSpec::Fill);
        assert_eq!(input.height, SizeSpec::Hug);
        assert_eq!(input.min_height, None);
        // Chrome: $color.surface resolves in the hello_tabs theme
        // (#ffffff); $border.strong / $color.text / $radius.sm are absent
        // → silent literal fallbacks.
        assert_eq!(
            input.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        let border = input.paint.border.as_ref().expect("border");
        assert_eq!(border.color, rgb(0xb9c2cd));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Solid);
        assert_eq!(input.paint.color, Some(rgb(0x1d2733)));
        assert_eq!(input.paint.radius, Some(5.0));
        assert_eq!(input.paint.opacity, None);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        // The placeholder paints as the synthetic content child in the
        // built-in muted color, at the built-in 13.8px content size.
        assert_eq!(input.children.len(), 1);
        let NodePlan::Node(content) = &input.children[0] else {
            panic!("expected the content child");
        };
        assert_eq!(content.node_path, "root/email/content");
        assert_eq!(content.kind, RenderKind::Text);
        let text = content.text.as_ref().expect("content text");
        assert_eq!(text.content, "Email");
        assert_eq!(text.font_size, Some(13.8));
        assert_eq!(text.font_weight, None);
        assert_eq!(text.line_height, None);
        assert_eq!(content.paint.color, Some(rgb(0x5d6a78)));
    }

    #[test]
    fn text_input_value_binding_paints_the_initial_value() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        // constructed_frame() declares form.email = "ada@example.com".
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "email", "type": "text_input",
                     "props": { "text_input": { "placeholder": "Email" } },
                     "bindings": { "value": "@form.email" } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let input = find_render(&plan, "root/email").expect("text_input plans");
        // The bound initial value paints as the content in the resolved
        // content color (NOT the placeholder muted).
        assert_eq!(first_child_content(input), "ada@example.com");
        let NodePlan::Node(content) = &input.children[0] else {
            panic!();
        };
        assert_eq!(content.paint.color, Some(rgb(0x1d2733)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn text_input_empty_string_value_paints_the_placeholder() {
        // Recorded decision: an empty string value means no content, so
        // the placeholder paints (matching every native input).
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "name", "type": "text_input",
                     "props": { "text_input": { "placeholder": "e.g. Ada Lovelace" } },
                     "bindings": { "value": "@form.name" } }"#,
            )],
        );
        frame.state.insert(
            "form.name".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str(String::new()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let input = find_render(&plan, "root/name").expect("text_input plans");
        assert_eq!(first_child_content(input), "e.g. Ada Lovelace");
        let NodePlan::Node(content) = &input.children[0] else {
            panic!();
        };
        assert_eq!(content.paint.color, Some(rgb(0x5d6a78)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn password_input_masks_the_value_and_number_paints_the_raw_string() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[
                parse_node(
                    r#"{ "id": "pass", "type": "text_input",
                         "props": { "text_input": { "input_type": "password",
                                    "validator": "fn:validate_password" } },
                         "bindings": { "value": "@form.password" } }"#,
                ),
                parse_node(
                    r#"{ "id": "age", "type": "text_input",
                         "props": { "text_input": { "input_type": "number" } },
                         "bindings": { "value": "@form.age" } }"#,
                ),
            ],
        );
        frame.state.insert(
            "form.password".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str("hunter2".into()),
            },
        );
        frame.state.insert(
            "form.age".to_string(),
            crate::StateVar {
                kind: "number".into(),
                default: IrValue::Int(0),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        // Password: one bullet per character; the validator fn is NOT
        // executed and records no diagnostic.
        let pass = find_render(&plan, "root/pass").expect("password plans");
        assert_eq!(first_child_content(pass), "\u{2022}".repeat(7));
        // Number: the raw scalar string.
        let age = find_render(&plan, "root/age").expect("number plans");
        assert_eq!(first_child_content(age), "0");
        assert!(
            diags.items().iter().all(|d| d.node_path() != "root/pass"),
            "the validator presence records no diagnostic: {:?}",
            diags.items()
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn multiline_text_input_gets_the_textarea_defaults() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[
                parse_node(
                    r#"{ "id": "bio", "type": "text_input",
                         "props": { "text_input": { "multiline": true,
                                    "placeholder": "A short description…" } } }"#,
                ),
                // A declared min_height wins over the 96px default.
                parse_node(
                    r#"{ "id": "tall", "type": "text_input",
                         "props": { "text_input": { "multiline": true,
                                    "min_height": 120 } } }"#,
                ),
            ],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let bio = find_render(&plan, "root/bio").expect("multiline plans");
        let layout = bio.layout.as_ref().expect("box layout");
        // Top-aligned text stretched across the inner width.
        assert_eq!(layout.layout, Layout::Column);
        assert_eq!(layout.align, Align::Stretch);
        assert_eq!(layout.justify, Justify::Start);
        assert_eq!(layout.padding, [8.0, 11.0, 8.0, 11.0]);
        assert_eq!(bio.min_height, Some(96.0));
        let tall = find_render(&plan, "root/tall").expect("tall plans");
        assert_eq!(tall.min_height, Some(120.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn readonly_and_disabled_text_inputs_paint_the_alt_chrome() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[
                parse_node(
                    r#"{ "id": "site", "type": "text_input",
                         "props": { "text_input": { "readonly": true } },
                         "bindings": { "value": "@form.email" } }"#,
                ),
                parse_node(
                    r#"{ "id": "off", "type": "text_input",
                         "props": { "text_input": { "disabled": true,
                                    "placeholder": "Disabled" } } }"#,
                ),
            ],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        // readonly: alt background + muted content color, NO opacity;
        // the bound value paints in the muted cascade color.
        let site = find_render(&plan, "root/site").expect("readonly plans");
        assert_eq!(
            site.paint.background,
            Some(Background::Color(rgb(0xeef1f5)))
        );
        assert_eq!(site.paint.color, Some(rgb(0x5d6a78)));
        assert_eq!(site.paint.opacity, None);
        assert_eq!(first_child_content(site), "ada@example.com");
        let NodePlan::Node(site_content) = &site.children[0] else {
            panic!();
        };
        assert_eq!(site_content.paint.color, Some(rgb(0x5d6a78)));
        // disabled: the same alt chrome PLUS the 0.55 group opacity.
        let off = find_render(&plan, "root/off").expect("disabled plans");
        assert_eq!(off.paint.background, Some(Background::Color(rgb(0xeef1f5))));
        assert_eq!(off.paint.color, Some(rgb(0x5d6a78)));
        assert_eq!(off.paint.opacity, Some(0.55));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn text_input_width_defaults_to_fill_and_declared_sizing_wins() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[
                parse_node(r#"{ "id": "default", "type": "text_input" }"#),
                parse_node(
                    r#"{ "id": "fixed", "type": "text_input",
                         "props": { "text_input": { "width": { "mode": "fixed", "value": 200 },
                                    "height": { "mode": "fill" } } } }"#,
                ),
                parse_node(
                    r#"{ "id": "hug", "type": "text_input",
                         "props": { "text_input": { "width": { "mode": "hug" } } } }"#,
                ),
            ],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let default = find_render(&plan, "root/default").expect("default plans");
        assert_eq!(default.width, SizeSpec::Fill);
        assert_eq!(default.height, SizeSpec::Hug);
        let fixed = find_render(&plan, "root/fixed").expect("fixed plans");
        assert_eq!(fixed.width, SizeSpec::Fixed(200.0));
        assert_eq!(fixed.height, SizeSpec::Fill);
        let hug = find_render(&plan, "root/hug").expect("hug plans");
        assert_eq!(hug.width, SizeSpec::Hug);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn text_input_local_style_overrides_the_builtin_chrome_per_key() {
        // The built-in chrome is the BOTTOM cascade layer: a local style
        // key wins, the untouched keys keep their defaults.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r##"{ "id": "i", "type": "text_input",
                     "style": { "background": "#123456" } }"##,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let input = find_render(&plan, "root/i").expect("text_input plans");
        assert_eq!(
            input.paint.background,
            Some(Background::Color(rgb(0x123456)))
        );
        assert_eq!(
            input.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd)
        );
        assert_eq!(input.paint.radius, Some(5.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn text_input_composite_bound_value_diagnoses_and_paints_the_placeholder() {
        // Defense in depth for unvalidated IR: a value binding resolving
        // to a map/list is not paintable content.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "i", "type": "text_input",
                     "props": { "text_input": { "placeholder": "P" } },
                     "bindings": { "value": "@data.settings" } }"#,
            )],
        );
        frame.state.insert(
            "form.unused".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str(String::new()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let input = find_render(&plan, "root/i").expect("text_input plans");
        assert_eq!(first_child_content(input), "P");
        let mismatch = diags.of_kind(DiagnosticKind::TypeMismatch);
        assert_eq!(mismatch.len(), 1);
        assert_eq!(mismatch[0].node_path(), "root/i");
    }

    #[test]
    fn select_paints_the_matched_option_label_inline_items() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "country", "type": "select",
                     "props": { "select": { "placeholder": "Pick one" } },
                     "bindings": { "value": "@form.country" },
                     "options": { "items": [
                        { "value": "br", "label": "Brazil" },
                        { "value": "pt", "label": "Portugal" } ] } }"#,
            )],
        );
        frame.state.insert(
            "form.country".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str("pt".into()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let select = find_render(&plan, "root/country").expect("select plans");
        assert_eq!(select.kind, RenderKind::Select);
        // The matched option's label paints in the content color.
        assert_eq!(first_child_content(select), "Portugal");
        let NodePlan::Node(content) = &select.children[0] else {
            panic!();
        };
        assert_eq!(content.paint.color, Some(rgb(0x1d2733)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // No match → the placeholder paints muted (a legitimate empty
        // selection, no diagnostic).
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "country", "type": "select",
                     "props": { "select": { "placeholder": "Pick one" } },
                     "bindings": { "value": "@form.country" },
                     "options": { "items": [
                        { "value": "br", "label": "Brazil" } ] } }"#,
            )],
        );
        frame.state.insert(
            "form.country".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str("ar".into()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let select = find_render(&plan, "root/country").expect("select plans");
        assert_eq!(first_child_content(select), "Pick one");
        let NodePlan::Node(content) = &select.children[0] else {
            panic!();
        };
        assert_eq!(content.paint.color, Some(rgb(0x5d6a78)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn select_paints_the_matched_option_label_mapped_over_data() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "role", "type": "select",
                     "props": { "select": { "placeholder": "Select a role…" } },
                     "bindings": { "value": "@form.role" },
                     "options": { "over": "@data.roles", "as": "r",
                                  "value": "@r.value", "label": "@r.label" } }"#,
            )],
        );
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(r#"{ "roles": [
                    { "value": "", "label": "Select a role…" },
                    { "value": "designer", "label": "Designer" },
                    { "value": "engineer", "label": "Engineer" } ] }"#)),
            endpoint: None,
        });
        frame.state.insert(
            "form.role".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str("designer".into()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let select = find_render(&plan, "root/role").expect("select plans");
        assert_eq!(first_child_content(select), "Designer");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // Recorded decision: the empty string IS a matchable select value
        // (a key into the option list) — it matches the explicit prompt
        // option and paints its label as VALUE content, not the placeholder.
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "role", "type": "select",
                     "props": { "select": { "placeholder": "Pick one" } },
                     "bindings": { "value": "@form.role" },
                     "options": { "over": "@data.roles", "as": "r",
                                  "value": "@r.value", "label": "@r.label" } }"#,
            )],
        );
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(r#"{ "roles": [
                    { "value": "", "label": "Select a role…" },
                    { "value": "designer", "label": "Designer" } ] }"#)),
            endpoint: None,
        });
        frame.state.insert(
            "form.role".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str(String::new()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let select = find_render(&plan, "root/role").expect("select plans");
        assert_eq!(first_child_content(select), "Select a role…");
        let NodePlan::Node(content) = &select.children[0] else {
            panic!();
        };
        assert_eq!(
            content.paint.color,
            Some(rgb(0x1d2733)),
            "a matched label paints in the content color, not the placeholder muted"
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn select_unresolvable_options_ref_diagnoses_and_paints_the_placeholder() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "role", "type": "select",
                     "props": { "select": { "placeholder": "Pick one" } },
                     "options": { "over": "@data.nope", "as": "r",
                                  "value": "@r.value", "label": "@r.label" } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let select = find_render(&plan, "root/role").expect("select plans");
        assert_eq!(first_child_content(select), "Pick one");
        assert_eq!(
            diags.of_kind(DiagnosticKind::UnresolvedReference).len(),
            1,
            "diags: {:?}",
            diags.items()
        );
    }

    #[test]
    fn select_paints_the_matched_option_label_plain_ref_form() {
        // "options": "@data.plans" — items are {value, label} records.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "plan", "type": "select",
                     "props": { "select": { "placeholder": "Pick a plan" } },
                     "bindings": { "value": "@form.plan" },
                     "options": "@data.plans" }"#,
            )],
        );
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(r#"{ "plans": [
                    { "value": "free", "label": "Free" },
                    { "value": "pro", "label": "Pro" } ] }"#)),
            endpoint: None,
        });
        frame.state.insert(
            "form.plan".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str("pro".into()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let select = find_render(&plan, "root/plan").expect("select plans");
        assert_eq!(first_child_content(select), "Pro");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn select_option_shape_failures_are_diagnosed_and_skipped() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[
                // A mapped label resolving to a non-string skips the item.
                parse_node(
                    r#"{ "id": "bad-label", "type": "select",
                         "props": { "select": { "placeholder": "P" } },
                         "bindings": { "value": "@form.role" },
                         "options": { "over": "@data.roles", "as": "r",
                                      "value": "@r.value", "label": "@r.num" } }"#,
                ),
                // A plain ref resolving to a non-list yields no options.
                parse_node(
                    r#"{ "id": "bad-source", "type": "select",
                         "props": { "select": { "placeholder": "P" } },
                         "options": "@data.settings" }"#,
                ),
            ],
        );
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(r#"{ "roles": [ { "value": "designer", "num": 42 } ],
                    "settings": { "theme": "dark" } }"#)),
            endpoint: None,
        });
        frame.state.insert(
            "form.role".to_string(),
            crate::StateVar {
                kind: "string".into(),
                default: IrValue::Str("designer".into()),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        // The bad-label item is skipped, so the bound value matches
        // nothing and the placeholder paints.
        let bad_label = find_render(&plan, "root/bad-label").expect("select plans");
        assert_eq!(first_child_content(bad_label), "P");
        let bad_source = find_render(&plan, "root/bad-source").expect("select plans");
        assert_eq!(first_child_content(bad_source), "P");
        assert_eq!(
            diags.of_kind(DiagnosticKind::TypeMismatch).len(),
            2,
            "diags: {:?}",
            diags.items()
        );
    }

    #[test]
    fn select_disabled_paints_the_alt_chrome_with_opacity() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r#"{ "id": "s", "type": "select",
                     "props": { "select": { "disabled": true,
                                "placeholder": "Pick one" } },
                     "options": { "items": [ { "value": "a", "label": "A" } ] } }"#,
            )],
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let select = find_render(&plan, "root/s").expect("select plans");
        assert_eq!(
            select.paint.background,
            Some(Background::Color(rgb(0xeef1f5)))
        );
        assert_eq!(select.paint.color, Some(rgb(0x5d6a78)));
        assert_eq!(select.paint.opacity, Some(0.55));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    // -- Composite controls: checkbox / radio / switch / slider -----------

    /// Plan one control node (the root page's only child) against the
    /// hello_tabs theme and return its render plus the diagnostics.
    /// `state` inserts extra frame state vars (`(name, kind, default)`)
    /// for the binding tests.
    fn plan_single_control(
        node_json: &str,
        id: &str,
        state: &[(&str, &str, IrValue)],
    ) -> (NodeRender, RenderDiagnostics) {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(&[], &[], &[parse_node(node_json)]);
        for (name, kind, default) in state {
            frame.state.insert(
                name.to_string(),
                crate::StateVar {
                    kind: kind.to_string(),
                    default: default.clone(),
                },
            );
        }
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let render = find_render(&plan, &format!("root/{id}"))
            .unwrap_or_else(|| panic!("control {id} plans"))
            .clone();
        (render, diags)
    }

    #[test]
    fn checkbox_unchecked_plans_the_indicator_box_and_label() {
        let (cb, diags) = plan_single_control(
            r#"{ "id": "cb", "type": "checkbox",
                 "props": { "checkbox": { "label": "Email" } } }"#,
            "cb",
            &[],
        );
        assert_eq!(cb.kind, RenderKind::Checkbox);
        // Built-in layout defaults below the (absent) node props: row,
        // vertically centered, start-justified, zero padding, 8px gap.
        let layout = cb.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.justify, Justify::Start);
        assert_eq!(layout.padding, [0.0; 4]);
        assert_eq!(layout.gap, Some(8.0));
        // The cascade base carries the label color: $color.text is
        // absent from hello_tabs → the #1d2733 literal, silently.
        assert_eq!(cb.paint.color, Some(rgb(0x1d2733)));
        assert_eq!(cb.paint.opacity, None);
        // Children: the indicator box, then the convenience label.
        assert_eq!(cb.children.len(), 2);
        let NodePlan::Node(box_child) = &cb.children[0] else {
            panic!("expected the indicator box, got {:?}", cb.children[0]);
        };
        assert_eq!(box_child.node_path, "root/cb/box");
        assert_eq!(box_child.width, SizeSpec::Fixed(15.0));
        assert_eq!(box_child.height, SizeSpec::Fixed(15.0));
        // $color.surface resolves through hello_tabs (#ffffff);
        // $border.strong is absent → the #b9c2cd literal.
        assert_eq!(
            box_child.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        let border = box_child.paint.border.as_ref().expect("box border");
        assert_eq!(border.color, rgb(0xb9c2cd));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Solid);
        assert_eq!(box_child.paint.radius, Some(3.0));
        // Unchecked paints no glyph; the box still centers its content.
        assert!(box_child.children.is_empty());
        let box_layout = box_child.layout.as_ref().expect("box layout");
        assert_eq!(box_layout.align, Align::Center);
        assert_eq!(box_layout.justify, Justify::Center);
        let NodePlan::Node(label) = &cb.children[1] else {
            panic!("expected the label child, got {:?}", cb.children[1]);
        };
        assert_eq!(label.node_path, "root/cb/label");
        assert_eq!(label.kind, RenderKind::Text);
        let text = label.text.as_ref().expect("label text");
        assert_eq!(text.content, "Email");
        assert_eq!(text.font_size, Some(13.8));
        assert_eq!(label.paint.color, Some(rgb(0x1d2733)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn checkbox_checked_paints_the_primary_box_and_check_glyph() {
        // Bound to @ui.open (constructed_frame: bool, default true).
        let (cb, diags) = plan_single_control(
            r#"{ "id": "cb", "type": "checkbox",
                 "props": { "checkbox": { "label": "Email" } },
                 "bindings": { "checked": "@ui.open" } }"#,
            "cb",
            &[],
        );
        let NodePlan::Node(box_child) = &cb.children[0] else {
            panic!();
        };
        // $color.primary resolves through hello_tabs (#4f46e5 — NOT the
        // #2f6fed literal); $color.on-accent is absent → #ffffff literal.
        assert_eq!(
            box_child.paint.background,
            Some(Background::Color(rgb(0x4f46e5)))
        );
        assert_eq!(
            box_child.paint.border.as_ref().expect("box border").color,
            rgb(0x4f46e5)
        );
        assert_eq!(box_child.children.len(), 1);
        let NodePlan::Node(glyph) = &box_child.children[0] else {
            panic!();
        };
        assert_eq!(glyph.node_path, "root/cb/box/glyph");
        assert_eq!(glyph.kind, RenderKind::Text);
        let text = glyph.text.as_ref().expect("glyph text");
        assert_eq!(text.content, "\u{2713}");
        assert_eq!(text.font_size, Some(11.0));
        assert_eq!(text.line_height, Some(11.0));
        assert_eq!(glyph.paint.color, Some(rgb(0xffffff)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn checkbox_children_win_over_the_label_prop() {
        // The label prop holds a broken ref: with children declared it is
        // NOT evaluated, so it stays silent (the plan_button semantics).
        let (cb, diags) = plan_single_control(
            r#"{ "id": "cb", "type": "checkbox",
                 "props": { "checkbox": { "label": "@data.missing" } },
                 "children": [
                     { "id": "custom", "type": "text",
                       "props": { "text": { "content": "Custom" } } } ] }"#,
            "cb",
            &[],
        );
        // The indicator still paints (the control's chrome); the declared
        // child paints beside it; no synthetic label child.
        assert_eq!(cb.children.len(), 2);
        let NodePlan::Node(box_child) = &cb.children[0] else {
            panic!();
        };
        assert_eq!(box_child.node_path, "root/cb/box");
        let NodePlan::Node(custom) = &cb.children[1] else {
            panic!();
        };
        assert_eq!(custom.node_path, "root/cb/custom");
        assert!(
            diags.is_empty(),
            "the ignored label ref stays silent: {:?}",
            diags.items()
        );
    }

    #[test]
    fn checkbox_without_label_or_children_diagnoses_the_empty_content() {
        let (cb, diags) = plan_single_control(r#"{ "id": "cb", "type": "checkbox" }"#, "cb", &[]);
        // Only the indicator box paints.
        assert_eq!(cb.children.len(), 1);
        assert_eq!(
            diags.of_kind(DiagnosticKind::MissingPrimitiveContent).len(),
            1
        );
    }

    #[test]
    fn checkbox_disabled_paints_the_group_opacity() {
        let (cb, diags) = plan_single_control(
            r#"{ "id": "cb", "type": "checkbox",
                 "props": { "checkbox": { "label": "Email", "disabled": true } } }"#,
            "cb",
            &[],
        );
        assert_eq!(cb.paint.opacity, Some(0.55));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn radio_checked_when_the_bound_value_equals_the_props_value() {
        // constructed_frame state: form.email = "ada@example.com".
        let (radio, diags) = plan_single_control(
            r#"{ "id": "r", "type": "radio",
                 "props": { "radio": { "group": "g", "value": "ada@example.com" } },
                 "bindings": { "value": "@form.email" },
                 "children": [
                     { "id": "l", "type": "text",
                       "props": { "text": { "content": "Ada" } } } ] }"#,
            "r",
            &[],
        );
        assert_eq!(radio.kind, RenderKind::Radio);
        let layout = radio.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert_eq!(layout.gap, Some(8.0));
        assert_eq!(radio.children.len(), 2);
        let NodePlan::Node(circle) = &radio.children[0] else {
            panic!();
        };
        assert_eq!(circle.node_path, "root/r/circle");
        assert_eq!(circle.width, SizeSpec::Fixed(15.0));
        assert_eq!(circle.height, SizeSpec::Fixed(15.0));
        assert_eq!(
            circle.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(
            circle.paint.border.as_ref().expect("circle border").color,
            rgb(0xb9c2cd)
        );
        // $radius.full resolves through hello_tabs (9999px).
        assert_eq!(circle.paint.radius, Some(9999.0));
        // Checked: the inner dot paints, centered by the circle's layout.
        assert_eq!(circle.children.len(), 1);
        let NodePlan::Node(dot) = &circle.children[0] else {
            panic!();
        };
        assert_eq!(dot.node_path, "root/r/circle/dot");
        assert_eq!(dot.width, SizeSpec::Fixed(7.0));
        assert_eq!(dot.height, SizeSpec::Fixed(7.0));
        assert_eq!(dot.paint.background, Some(Background::Color(rgb(0x4f46e5))));
        assert_eq!(dot.paint.radius, Some(9999.0));
        // The declared label child takes the built-in control label size
        // (a radio has no `label` prop — children are the label channel).
        let NodePlan::Node(label) = &radio.children[1] else {
            panic!();
        };
        assert_eq!(label.node_path, "root/r/l");
        assert_eq!(
            label.text.as_ref().expect("label text").font_size,
            Some(13.8)
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn radio_unchecked_when_the_value_differs_is_absent_or_mistyped() {
        // A different bound value: no dot.
        let (radio, diags) = plan_single_control(
            r#"{ "id": "r", "type": "radio",
                 "props": { "radio": { "group": "g", "value": "other" } },
                 "bindings": { "value": "@form.email" } }"#,
            "r",
            &[],
        );
        let NodePlan::Node(circle) = &radio.children[0] else {
            panic!();
        };
        assert!(circle.children.is_empty(), "unchecked paints no dot");
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // Typed equality: the bound Int(3) never equals the string "3".
        let (typed, diags) = plan_single_control(
            r#"{ "id": "r", "type": "radio",
                 "props": { "radio": { "group": "g", "value": "3" } },
                 "bindings": { "value": "@ui.count" } }"#,
            "r",
            &[],
        );
        let NodePlan::Node(circle) = &typed.children[0] else {
            panic!();
        };
        assert!(circle.children.is_empty());
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // No binding at all: unchecked, silently.
        let (unbound, diags) = plan_single_control(
            r#"{ "id": "r", "type": "radio",
                 "props": { "radio": { "group": "g", "value": "ada@example.com" } } }"#,
            "r",
            &[],
        );
        let NodePlan::Node(circle) = &unbound.children[0] else {
            panic!();
        };
        assert!(circle.children.is_empty());
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn radio_a_broken_value_binding_degrades_to_unchecked_with_a_diagnostic() {
        let (radio, diags) = plan_single_control(
            r#"{ "id": "r", "type": "radio",
                 "props": { "radio": { "group": "g", "value": "x" } },
                 "bindings": { "value": "@data.missing" } }"#,
            "r",
            &[],
        );
        let NodePlan::Node(circle) = &radio.children[0] else {
            panic!();
        };
        assert!(circle.children.is_empty(), "unresolvable → unchecked");
        assert!(
            !diags.is_empty(),
            "the upstream binding read records the diagnostic"
        );
    }

    #[test]
    fn radio_label_children_keep_their_own_font_size() {
        // $text.md resolves through hello_tabs (15px): the child's own
        // size wins over the built-in label default.
        let (radio, diags) = plan_single_control(
            r#"{ "id": "r", "type": "radio",
                 "props": { "radio": { "group": "g", "value": "v" } },
                 "children": [
                     { "id": "l", "type": "text",
                       "props": { "text": { "content": "Sized", "size": "$text.md" } } } ] }"#,
            "r",
            &[],
        );
        let NodePlan::Node(label) = &radio.children[1] else {
            panic!();
        };
        assert_eq!(
            label.text.as_ref().expect("label text").font_size,
            Some(15.0)
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn radio_without_props_diagnoses_and_paints_an_unchecked_circle() {
        // The empty-map sentinel misses the required group/value props.
        let (radio, diags) = plan_single_control(r#"{ "id": "r", "type": "radio" }"#, "r", &[]);
        assert_eq!(radio.children.len(), 1);
        let NodePlan::Node(circle) = &radio.children[0] else {
            panic!();
        };
        assert_eq!(circle.node_path, "root/r/circle");
        assert!(circle.children.is_empty());
        assert_eq!(
            diags.of_kind(DiagnosticKind::MissingPrimitiveContent).len(),
            1
        );
    }

    #[test]
    fn switch_off_and_on_paint_the_track_and_the_offset_knob() {
        // Off: no binding.
        let (sw, diags) = plan_single_control(
            r#"{ "id": "sw", "type": "switch",
                 "props": { "switch": { "label": "Notifications" } } }"#,
            "sw",
            &[],
        );
        assert_eq!(sw.kind, RenderKind::Switch);
        let layout = sw.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert_eq!(layout.gap, Some(8.0));
        assert_eq!(sw.children.len(), 2);
        let NodePlan::Node(track) = &sw.children[0] else {
            panic!();
        };
        assert_eq!(track.node_path, "root/sw/track");
        assert_eq!(track.width, SizeSpec::Fixed(40.0));
        assert_eq!(track.height, SizeSpec::Fixed(22.0));
        // Off track: $border.strong's color — absent from hello_tabs →
        // the #b9c2cd literal, silently.
        assert_eq!(
            track.paint.background,
            Some(Background::Color(rgb(0xb9c2cd)))
        );
        assert_eq!(track.paint.radius, Some(9999.0));
        assert_eq!(
            track.layout.as_ref().expect("track layout").layout,
            Layout::Stack
        );
        let NodePlan::Node(knob) = &track.children[0] else {
            panic!();
        };
        assert_eq!(knob.node_path, "root/sw/track/knob");
        assert_eq!(knob.width, SizeSpec::Fixed(16.0));
        assert_eq!(knob.height, SizeSpec::Fixed(16.0));
        // $color.on-accent is absent → the #ffffff literal.
        assert_eq!(
            knob.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(knob.paint.radius, Some(9999.0));
        // The knob anchors at the track's top-left corner at the 3px inset.
        assert_eq!(
            knob.stack,
            Some(StackPlacement::Parent { offset: (3.0, 3.0) })
        );
        // The label paints beside the track.
        let NodePlan::Node(label) = &sw.children[1] else {
            panic!();
        };
        assert_eq!(label.node_path, "root/sw/label");
        let text = label.text.as_ref().expect("label text");
        assert_eq!(text.content, "Notifications");
        assert_eq!(text.font_size, Some(13.8));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // On: bound to @ui.open (true) — the track turns $color.primary
        // (hello_tabs #4f46e5) and the knob shifts +18px (3 + 18 = 21).
        let (sw_on, diags) = plan_single_control(
            r#"{ "id": "sw", "type": "switch",
                 "props": { "switch": { "label": "Notifications" } },
                 "bindings": { "checked": "@ui.open" } }"#,
            "sw",
            &[],
        );
        let NodePlan::Node(track) = &sw_on.children[0] else {
            panic!();
        };
        assert_eq!(
            track.paint.background,
            Some(Background::Color(rgb(0x4f46e5)))
        );
        let NodePlan::Node(knob) = &track.children[0] else {
            panic!();
        };
        assert_eq!(
            knob.stack,
            Some(StackPlacement::Parent {
                offset: (21.0, 3.0)
            }),
            "the on knob shifts +18px: 3 + 18 = 21 = 40 − 3 − 16"
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn switch_children_win_over_the_label_prop() {
        let (sw, diags) = plan_single_control(
            r#"{ "id": "sw", "type": "switch",
                 "props": { "switch": { "label": "@data.missing" } },
                 "children": [
                     { "id": "custom", "type": "text",
                       "props": { "text": { "content": "Custom" } } } ] }"#,
            "sw",
            &[],
        );
        assert_eq!(sw.children.len(), 2);
        let NodePlan::Node(track) = &sw.children[0] else {
            panic!();
        };
        assert_eq!(track.node_path, "root/sw/track");
        let NodePlan::Node(custom) = &sw.children[1] else {
            panic!();
        };
        assert_eq!(custom.node_path, "root/sw/custom");
        assert!(
            diags.is_empty(),
            "the ignored label ref stays silent: {:?}",
            diags.items()
        );
    }

    #[test]
    fn switch_and_slider_disabled_paint_the_group_opacity() {
        let (sw, diags) = plan_single_control(
            r#"{ "id": "sw", "type": "switch",
                 "props": { "switch": { "label": "N", "disabled": true } } }"#,
            "sw",
            &[],
        );
        assert_eq!(sw.paint.opacity, Some(0.55));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        let (sl, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "props": { "slider": { "disabled": true } } }"#,
            "sl",
            &[],
        );
        assert_eq!(sl.paint.opacity, Some(0.55));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn slider_paints_the_fill_proportion_thumb_and_remainder() {
        // constructed_frame state: ui.count = 3; min 0 max 6 → p = 0.5.
        let (sl, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "props": { "slider": { "min": 0, "max": 6 } },
                 "bindings": { "value": "@ui.count" } }"#,
            "sl",
            &[],
        );
        assert_eq!(sl.kind, RenderKind::Slider);
        // Leaf-control sizing: width defaults to fill, height hugs.
        assert_eq!(sl.width, SizeSpec::Fill);
        assert_eq!(sl.height, SizeSpec::Hug);
        let layout = sl.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert_eq!(layout.align, Align::Center);
        assert_eq!(sl.children.len(), 3);
        // The fill: grow factor p = 0.5, 4px tall, $color.primary
        // (hello_tabs #4f46e5).
        let NodePlan::Node(fill) = &sl.children[0] else {
            panic!();
        };
        assert_eq!(fill.node_path, "root/sl/fill");
        assert_eq!(fill.width, SizeSpec::FillProportion(0.5));
        assert_eq!(fill.height, SizeSpec::Fixed(4.0));
        assert_eq!(
            fill.paint.background,
            Some(Background::Color(rgb(0x4f46e5)))
        );
        assert_eq!(fill.paint.radius, Some(9999.0));
        // The thumb: 14px circle centered on the fill edge via symmetric
        // −7px margins; $color.surface background, 2px $color.primary
        // border.
        let NodePlan::Node(thumb) = &sl.children[1] else {
            panic!();
        };
        assert_eq!(thumb.node_path, "root/sl/thumb");
        assert_eq!(thumb.width, SizeSpec::Fixed(14.0));
        assert_eq!(thumb.height, SizeSpec::Fixed(14.0));
        assert_eq!(
            thumb.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        let thumb_border = thumb.paint.border.as_ref().expect("thumb border");
        assert_eq!(thumb_border.color, rgb(0x4f46e5));
        assert_eq!(thumb_border.widths, [2.0; 4]);
        assert_eq!(thumb.paint.radius, Some(9999.0));
        assert_eq!(
            thumb.layout.as_ref().expect("thumb layout").margin,
            [0.0, -7.0, 0.0, -7.0]
        );
        // The remainder: grow factor 1 − p, $border.subtle's color
        // (absent from hello_tabs → the #d8dee6 literal).
        let NodePlan::Node(remainder) = &sl.children[2] else {
            panic!();
        };
        assert_eq!(remainder.node_path, "root/sl/remainder");
        assert_eq!(remainder.width, SizeSpec::FillProportion(0.5));
        assert_eq!(remainder.height, SizeSpec::Fixed(4.0));
        assert_eq!(
            remainder.paint.background,
            Some(Background::Color(rgb(0xd8dee6)))
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn slider_proportion_clamps_to_the_range_edges() {
        // value 0 of 0..100 → p = 0.
        let (low, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "bindings": { "value": "@form.low" } }"#,
            "sl",
            &[("form.low", "number", IrValue::Int(0))],
        );
        let NodePlan::Node(fill) = &low.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.0));
        let NodePlan::Node(remainder) = &low.children[2] else {
            panic!();
        };
        assert_eq!(remainder.width, SizeSpec::FillProportion(1.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // value 150 of 0..100 → clamps to p = 1.
        let (high, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "bindings": { "value": "@form.high" } }"#,
            "sl",
            &[("form.high", "number", IrValue::Int(150))],
        );
        let NodePlan::Node(fill) = &high.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(1.0));
        let NodePlan::Node(remainder) = &high.children[2] else {
            panic!();
        };
        assert_eq!(remainder.width, SizeSpec::FillProportion(0.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // value −20 → clamps to p = 0.
        let (neg, _) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "bindings": { "value": "@form.neg" } }"#,
            "sl",
            &[("form.neg", "number", IrValue::Int(-20))],
        );
        let NodePlan::Node(fill) = &neg.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.0));
    }

    #[test]
    fn slider_defaults_and_degenerate_ranges_paint_without_panicking() {
        // No min/max props: the documented 0/100 defaults; bound 60 → 0.6.
        let (sl, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "bindings": { "value": "@form.vol" } }"#,
            "sl",
            &[("form.vol", "number", IrValue::Int(60))],
        );
        let NodePlan::Node(fill) = &sl.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.6));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // A degenerate range (max <= min) paints 0 — never a panic/NaN.
        let (degenerate, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "props": { "slider": { "min": 5, "max": 5 } },
                 "bindings": { "value": "@ui.count" } }"#,
            "sl",
            &[],
        );
        let NodePlan::Node(fill) = &degenerate.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // No binding at all: 0 position, silently.
        let (unbound, diags) =
            plan_single_control(r#"{ "id": "sl", "type": "slider" }"#, "sl", &[]);
        let NodePlan::Node(fill) = &unbound.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.0));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn slider_a_non_number_bound_value_diagnoses_and_paints_zero() {
        // @form.email is a string: not a numeric position.
        let (sl, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "bindings": { "value": "@form.email" } }"#,
            "sl",
            &[],
        );
        let NodePlan::Node(fill) = &sl.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.0));
        assert_eq!(diags.of_kind(DiagnosticKind::TypeMismatch).len(), 1);
    }

    #[test]
    fn slider_a_broken_value_binding_degrades_to_zero_with_a_diagnostic() {
        let (sl, diags) = plan_single_control(
            r#"{ "id": "sl", "type": "slider",
                 "bindings": { "value": "@data.missing" } }"#,
            "sl",
            &[],
        );
        let NodePlan::Node(fill) = &sl.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.0));
        assert!(
            !diags.is_empty(),
            "the upstream binding read records the diagnostic"
        );
    }

    #[test]
    fn catalog_fixture_text_inputs_and_selects_plan_with_expected_chrome() {
        // Proof over the real fixture: the sec-forms inputs/selects plan
        // as chrome boxes with their content children, and no
        // text_input/select stays an unsupported placeholder.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        let unsupported = diags.of_kind(DiagnosticKind::UnsupportedNodeType);
        assert!(
            unsupported.iter().all(|d| {
                !d.message().contains("`text_input`") && !d.message().contains("`select`")
            }),
            "text_input/select must plan: {:?}",
            unsupported.iter().map(|d| d.message()).collect::<Vec<_>>()
        );

        let forms = "root/main/content/sec-forms/d-form/d-form-body";
        let inline = "root/main/content/sec-forms/d-inline-form/d-inline-form-body";

        // The shared `.input` chrome holds on every control (the catalog
        // theme resolves every token to the design-reference literal).
        for path in [
            format!("{forms}/f-name/name"),
            format!("{forms}/row-ep/f-email/email"),
            format!("{forms}/row-pa/f-pass/pass"),
            format!("{forms}/f-role/role"),
            format!("{inline}/f-cat/cat"),
        ] {
            let control = find_render(&plan, &path).unwrap_or_else(|| panic!("{path} plans"));
            assert_eq!(
                control.paint.background,
                Some(Background::Color(rgb(0xffffff))),
                "{path}"
            );
            let border = control.paint.border.as_ref().expect("border");
            assert_eq!(border.color, rgb(0xb9c2cd), "{path}");
            assert_eq!(border.widths, [1.0; 4], "{path}");
            assert_eq!(control.paint.radius, Some(5.0), "{path}");
            let layout = control.layout.as_ref().expect("box layout");
            assert_eq!(layout.padding, [8.0, 11.0, 8.0, 11.0], "{path}");
        }

        // Unbound/empty-value inputs paint their placeholders muted.
        let name = find_render(&plan, &format!("{forms}/f-name/name")).expect("name");
        assert_eq!(name.kind, RenderKind::TextInput);
        assert_eq!(
            name.width,
            SizeSpec::Fill,
            "unspecified width defaults to fill"
        );
        assert_eq!(first_child_content(name), "e.g. Ada Lovelace");
        let NodePlan::Node(name_content) = &name.children[0] else {
            panic!();
        };
        assert_eq!(name_content.paint.color, Some(rgb(0x5d6a78)));
        assert_eq!(
            name_content.text.as_ref().expect("text").font_size,
            Some(13.8)
        );

        let start = find_render(&plan, &format!("{forms}/f-start/start")).expect("start");
        assert_eq!(first_child_content(start), "YYYY-MM-DD");

        // Password: the bound initial value masks to one bullet per
        // character; the validator fn records no diagnostic.
        let pass_path = format!("{forms}/row-pa/f-pass/pass");
        let pass = find_render(&plan, &pass_path).expect("pass");
        assert_eq!(first_child_content(pass), "\u{2022}".repeat(7));
        let NodePlan::Node(pass_content) = &pass.children[0] else {
            panic!();
        };
        assert_eq!(pass_content.paint.color, Some(rgb(0x1d2733)));
        assert!(
            diags.items().iter().all(|d| d.node_path() != pass_path),
            "the validator presence records no diagnostic: {:?}",
            diags.items()
        );

        // Number: the raw scalar string of the bound initial value.
        let age = find_render(&plan, &format!("{forms}/row-pa/f-age/age")).expect("age");
        assert_eq!(first_child_content(age), "0");

        // Multiline: the textarea defaults (96px min-height, top-aligned
        // column) and the placeholder for the empty bound value.
        let bio = find_render(&plan, &format!("{forms}/f-bio/bio")).expect("bio");
        assert_eq!(bio.min_height, Some(96.0));
        let bio_layout = bio.layout.as_ref().expect("box layout");
        assert_eq!(bio_layout.layout, Layout::Column);
        assert_eq!(bio_layout.justify, Justify::Start);
        assert_eq!(first_child_content(bio), "A short description…");

        // Readonly: alt chrome, the bound value painting muted.
        let site = find_render(&plan, &format!("{forms}/f-site/site")).expect("site");
        assert_eq!(
            site.paint.background,
            Some(Background::Color(rgb(0xeef1f5)))
        );
        assert_eq!(site.paint.opacity, None);
        assert_eq!(first_child_content(site), "https://example.dev");
        let NodePlan::Node(site_content) = &site.children[0] else {
            panic!();
        };
        assert_eq!(site_content.paint.color, Some(rgb(0x5d6a78)));

        // Select (mapped options): the bound "" matches the explicit
        // prompt option and paints its label as value content.
        let role = find_render(&plan, &format!("{forms}/f-role/role")).expect("role");
        assert_eq!(role.kind, RenderKind::Select);
        assert_eq!(role.width, SizeSpec::Fill);
        assert_eq!(first_child_content(role), "Select a role…");
        let NodePlan::Node(role_content) = &role.children[0] else {
            panic!();
        };
        assert_eq!(role_content.paint.color, Some(rgb(0x1d2733)));

        // Select (inline items): "" matches nothing → placeholder muted;
        // the declared fixed width wins over the fill default.
        let cat = find_render(&plan, &format!("{inline}/f-cat/cat")).expect("cat");
        assert_eq!(cat.kind, RenderKind::Select);
        assert_eq!(cat.width, SizeSpec::Fixed(160.0));
        assert_eq!(first_child_content(cat), "All");
        let NodePlan::Node(cat_content) = &cat.children[0] else {
            panic!();
        };
        assert_eq!(cat_content.paint.color, Some(rgb(0x5d6a78)));

        // The inline-form search input keeps its declared fixed width.
        let search = find_render(&plan, &format!("{inline}/f-q/f-q-q")).expect("search");
        assert_eq!(search.width, SizeSpec::Fixed(200.0));
        assert_eq!(first_child_content(search), "Search the catalog…");
    }

    #[test]
    fn catalog_fixture_toggles_and_slider_plan_with_expected_geometry() {
        // Proof over the real fixture: the sec-forms checkboxes/radios/
        // switch/slider and the tabs radio group plan with the expected
        // geometry, and none of the four stays an unsupported placeholder.
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);

        let unsupported = diags.of_kind(DiagnosticKind::UnsupportedNodeType);
        assert!(
            unsupported.iter().all(|d| {
                !d.message().contains("`checkbox`")
                    && !d.message().contains("`radio`")
                    && !d.message().contains("`switch`")
                    && !d.message().contains("`slider`")
            }),
            "the four composite controls must plan: {:?}",
            unsupported.iter().map(|d| d.message()).collect::<Vec<_>>()
        );

        let forms = "root/main/content/sec-forms/d-form/d-form-body";

        // -- Checkboxes --------------------------------------------------
        // pref-email: bound @form.pref_email = true → checked.
        let email =
            find_render(&plan, &format!("{forms}/fs-prefs/pref-email")).expect("pref-email plans");
        assert_eq!(email.kind, RenderKind::Checkbox);
        let layout = email.layout.as_ref().expect("box layout");
        assert_eq!(layout.layout, Layout::Row);
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.gap, Some(8.0));
        assert_eq!(email.children.len(), 2);
        let NodePlan::Node(box_child) = &email.children[0] else {
            panic!();
        };
        assert_eq!(box_child.width, SizeSpec::Fixed(15.0));
        assert_eq!(box_child.height, SizeSpec::Fixed(15.0));
        // The catalog theme resolves every token to the design-reference
        // literal: $color.primary #2f6fed, $color.on-accent #ffffff.
        assert_eq!(
            box_child.paint.background,
            Some(Background::Color(rgb(0x2f6fed)))
        );
        assert_eq!(
            box_child.paint.border.as_ref().expect("border").color,
            rgb(0x2f6fed)
        );
        assert_eq!(box_child.paint.radius, Some(3.0));
        assert_eq!(box_child.children.len(), 1, "checked paints the glyph");
        let NodePlan::Node(glyph) = &box_child.children[0] else {
            panic!();
        };
        assert_eq!(glyph.text.as_ref().expect("glyph").content, "\u{2713}");
        assert_eq!(glyph.paint.color, Some(rgb(0xffffff)));
        let NodePlan::Node(label) = &email.children[1] else {
            panic!();
        };
        let text = label.text.as_ref().expect("label");
        assert_eq!(text.content, "Email");
        assert_eq!(text.font_size, Some(13.8));
        assert_eq!(label.paint.color, Some(rgb(0x1d2733)));

        // pref-sms: bound false → unchecked (surface box, strong border,
        // no glyph).
        let sms =
            find_render(&plan, &format!("{forms}/fs-prefs/pref-sms")).expect("pref-sms plans");
        let NodePlan::Node(box_child) = &sms.children[0] else {
            panic!();
        };
        assert_eq!(
            box_child.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(
            box_child.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd)
        );
        assert!(box_child.children.is_empty());

        // terms: no binding → unchecked, silently. terms-disabled: the
        // disabled prop paints the group opacity on the whole control.
        let terms = find_render(&plan, &format!("{forms}/f-terms/terms")).expect("terms plans");
        let NodePlan::Node(box_child) = &terms.children[0] else {
            panic!();
        };
        assert!(box_child.children.is_empty());
        assert_eq!(terms.paint.opacity, None);
        let terms_disabled = find_render(&plan, &format!("{forms}/f-terms/terms-disabled"))
            .expect("terms-disabled plans");
        assert_eq!(terms_disabled.paint.opacity, Some(0.55));

        // -- Radios ------------------------------------------------------
        // plan-free: bound @form.plan = "free" equals the props value →
        // checked (inner dot); plan-pro/plan-team unchecked.
        let free =
            find_render(&plan, &format!("{forms}/fs-plan/plan-free")).expect("plan-free plans");
        assert_eq!(free.kind, RenderKind::Radio);
        assert_eq!(free.children.len(), 2);
        let NodePlan::Node(circle) = &free.children[0] else {
            panic!();
        };
        assert_eq!(circle.width, SizeSpec::Fixed(15.0));
        assert_eq!(circle.paint.radius, Some(9999.0));
        assert_eq!(
            circle.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(
            circle.paint.border.as_ref().expect("border").color,
            rgb(0xb9c2cd)
        );
        assert_eq!(circle.children.len(), 1, "checked paints the dot");
        let NodePlan::Node(dot) = &circle.children[0] else {
            panic!();
        };
        assert_eq!(dot.width, SizeSpec::Fixed(7.0));
        assert_eq!(dot.paint.background, Some(Background::Color(rgb(0x2f6fed))));
        // The label child paints beside the circle at the built-in size.
        let NodePlan::Node(label) = &free.children[1] else {
            panic!();
        };
        let text = label.text.as_ref().expect("label");
        assert_eq!(text.content, "Free");
        assert_eq!(text.font_size, Some(13.8));
        for id in ["plan-pro", "plan-team"] {
            let radio = find_render(&plan, &format!("{forms}/fs-plan/{id}")).expect("radio plans");
            let NodePlan::Node(circle) = &radio.children[0] else {
                panic!();
            };
            assert!(circle.children.is_empty(), "{id} unchecked paints no dot");
        }

        // -- Switches ----------------------------------------------------
        // sw-notif: bound @form.notifications = true → on.
        let notif =
            find_render(&plan, &format!("{forms}/f-switches/sw-notif")).expect("sw-notif plans");
        assert_eq!(notif.kind, RenderKind::Switch);
        let NodePlan::Node(track) = &notif.children[0] else {
            panic!();
        };
        assert_eq!(track.width, SizeSpec::Fixed(40.0));
        assert_eq!(track.height, SizeSpec::Fixed(22.0));
        assert_eq!(
            track.paint.background,
            Some(Background::Color(rgb(0x2f6fed)))
        );
        assert_eq!(track.paint.radius, Some(9999.0));
        let NodePlan::Node(knob) = &track.children[0] else {
            panic!();
        };
        assert_eq!(knob.width, SizeSpec::Fixed(16.0));
        assert_eq!(
            knob.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(
            knob.stack,
            Some(StackPlacement::Parent {
                offset: (21.0, 3.0)
            }),
            "the on knob shifts +18px"
        );
        let NodePlan::Node(label) = &notif.children[1] else {
            panic!();
        };
        let text = label.text.as_ref().expect("label");
        assert_eq!(text.content, "Enable notifications");
        assert_eq!(text.font_size, Some(13.8));

        // sw-dark: bound false → off (the $border.strong color track,
        // knob at the 3px inset).
        let dark =
            find_render(&plan, &format!("{forms}/f-switches/sw-dark")).expect("sw-dark plans");
        let NodePlan::Node(track) = &dark.children[0] else {
            panic!();
        };
        assert_eq!(
            track.paint.background,
            Some(Background::Color(rgb(0xb9c2cd)))
        );
        let NodePlan::Node(knob) = &track.children[0] else {
            panic!();
        };
        assert_eq!(
            knob.stack,
            Some(StackPlacement::Parent { offset: (3.0, 3.0) })
        );

        // -- Slider ------------------------------------------------------
        // volume: bound @form.volume = 60, min 0 max 100 → p = 0.6.
        let volume = find_render(&plan, &format!("{forms}/f-volume/volume")).expect("volume plans");
        assert_eq!(volume.kind, RenderKind::Slider);
        assert_eq!(volume.width, SizeSpec::Fill);
        assert_eq!(volume.height, SizeSpec::Hug);
        assert_eq!(volume.children.len(), 3);
        let NodePlan::Node(fill) = &volume.children[0] else {
            panic!();
        };
        assert_eq!(fill.width, SizeSpec::FillProportion(0.6));
        assert_eq!(fill.height, SizeSpec::Fixed(4.0));
        assert_eq!(
            fill.paint.background,
            Some(Background::Color(rgb(0x2f6fed)))
        );
        let NodePlan::Node(thumb) = &volume.children[1] else {
            panic!();
        };
        assert_eq!(thumb.width, SizeSpec::Fixed(14.0));
        assert_eq!(
            thumb.paint.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        let thumb_border = thumb.paint.border.as_ref().expect("thumb border");
        assert_eq!(thumb_border.color, rgb(0x2f6fed));
        assert_eq!(thumb_border.widths, [2.0; 4]);
        assert_eq!(
            thumb.layout.as_ref().expect("thumb layout").margin,
            [0.0, -7.0, 0.0, -7.0]
        );
        let NodePlan::Node(remainder) = &volume.children[2] else {
            panic!();
        };
        assert_eq!(
            remainder.width,
            SizeSpec::FillProportion(1.0 - 0.6),
            "the remainder takes the complementary grow factor"
        );
        assert_eq!(
            remainder.paint.background,
            Some(Background::Color(rgb(0xd8dee6)))
        );

        // -- The tabs radio group ----------------------------------------
        // tab1: bound @ui.tab = "specs" equals the props value → checked.
        let tabs = "root/main/content/sec-navigation/d-tabs/d-tabs-body/tabs/tab-bar";
        let tab1 = find_render(&plan, &format!("{tabs}/tab1")).expect("tab1 plans");
        assert_eq!(tab1.kind, RenderKind::Radio);
        let NodePlan::Node(circle) = &tab1.children[0] else {
            panic!();
        };
        assert_eq!(circle.children.len(), 1, "the active tab paints the dot");
        let NodePlan::Node(label) = &tab1.children[1] else {
            panic!();
        };
        let text = label.text.as_ref().expect("label");
        assert_eq!(text.content, "Specs");
        // The tab label text carries its own typography (no inheritance):
        // $type.13-5px-w600-lh1-55 — the CSS .tabs label 0.9rem = 13.5px.
        assert_eq!(text.font_size, Some(13.5));
        for id in ["tab2", "tab3"] {
            let tab = find_render(&plan, &format!("{tabs}/{id}")).expect("tab plans");
            let NodePlan::Node(circle) = &tab.children[0] else {
                panic!();
            };
            assert!(circle.children.is_empty(), "{id} unchecked paints no dot");
        }
    }

    // -- Item 5: canvas scroll metrics override (Wave A2 router) --

    /// Standalone registry entry for the tests below, constructed the
    /// same way `custom_canvas::patch_scroll_handles` constructs
    /// entries — the registry's only writer since migration phase 3
    /// deleted the native emitter together with its
    /// `retained_scroll_handle` helper and the
    /// `native_emission_clears_the_custom_override_unconditionally`
    /// test: with a single total engine there is no second writer and
    /// no fallback frame that skips registry writes, so the old
    /// override-clearing semantics no longer exist.
    fn item5_entry() -> FrameScrollEntry {
        FrameScrollEntry {
            handle: ScrollHandle::new(),
            mode: OverflowMode::ScrollY,
            board_path: "board.json".to_string(),
            placement_id: "main".to_string(),
            owner: std::rc::Rc::new(std::cell::RefCell::new(OwnerHitState::default())),
            custom_metrics: None,
        }
    }

    #[test]
    fn effective_max_offset_prefers_the_custom_override() {
        // Item 5: with a published override the router clamps against
        // the custom max (SCREEN px), not the handle's own max — no
        // native div prepaint runs anymore, so the handle max is stale.
        let mut entries = std::collections::HashMap::new();
        entries.insert(scroll_registry_key("node"), item5_entry());
        let handle = entries
            .get(&scroll_registry_key("node"))
            .unwrap()
            .handle
            .clone();
        let entry = entries.get_mut(&scroll_registry_key("node")).unwrap();
        // No override: the handle's own max is used (defensive arm).
        assert_eq!(entry.effective_max_offset(), handle.max_offset());
        // With the override: the published custom max wins.
        let metrics = super::super::CustomScrollMetrics::default();
        *metrics.max_offset.borrow_mut() = gpui_kit::point(gpui_kit::px(40.0), gpui_kit::px(25.0));
        entry.custom_metrics = Some(metrics);
        assert_eq!(
            entry.effective_max_offset(),
            gpui_kit::point(gpui_kit::px(40.0), gpui_kit::px(25.0))
        );
    }

    #[test]
    fn invalidate_placement_hitboxes_targets_only_the_culled_placement() {
        // Issue #59: culling RETAINS every scroll entry (handle, offset,
        // custom metrics, owner counter) and invalidates only the hitboxes
        // of entries matching board_path+placement_id.
        let entry = |board: &str, placement: &str| {
            let mut e = item5_entry();
            e.board_path = board.to_string();
            e.placement_id = placement.to_string();
            e
        };
        let mut entries = std::collections::HashMap::new();
        entries.insert("a-b1".to_string(), entry("b1", "a"));
        entries.insert("b-b1".to_string(), entry("b1", "b"));
        entries.insert("a-b2".to_string(), entry("b2", "a"));
        // The targeting predicate matches BOTH board and placement.
        assert!(entries["a-b1"].belongs_to("b1", "a"));
        assert!(!entries["b-b1"].belongs_to("b1", "a"), "other placement");
        assert!(!entries["a-b2"].belongs_to("b1", "a"), "other board");
        {
            let mut registry = ScrollRegistry {
                entries: &mut entries,
                board_path: "b1",
                owner_counter: std::rc::Rc::new(std::cell::Cell::new(0)),
            };
            registry.invalidate_placement_hitboxes("a");
            assert_eq!(registry.entries.len(), 3, "no entry is removed");
            // A missing placement id invalidates nothing.
            registry.invalidate_placement_hitboxes("nope");
            assert_eq!(registry.entries.len(), 3);
        }
        // Latch revalidation predicate: an entry is routable only for its
        // own board AND while it has a live hitbox. In a pure test no
        // hitbox is registered (prepaint needs a window), so the live case
        // is covered by the driver window tests; here the board-mismatch
        // arm short-circuits to false regardless of hitbox state.
        assert!(!entries["a-b1"].is_routable_for("b2"), "wrong board");
        assert!(entries["a-b1"].belongs_to("b1", "a"));
        assert!(!entries["a-b1"].is_routable_for("b1"), "no live hitbox");
    }

    #[test]
    fn router_clamps_against_the_effective_max_in_screen_px() {
        // Item 5: simulates the router's phase 2 for a canvas entry —
        // the wheel delta is SCREEN px and the clamp max is the
        // effective (published) max, so an inner scroller at its limit
        // stops exactly at -max and never drags the board.
        let mut entries = std::collections::HashMap::new();
        entries.insert(scroll_registry_key("node"), item5_entry());
        let metrics = super::super::CustomScrollMetrics::default();
        *metrics.max_offset.borrow_mut() = gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(40.0));
        entries
            .get_mut(&scroll_registry_key("node"))
            .unwrap()
            .custom_metrics = Some(metrics);
        let entry = entries.get(&scroll_registry_key("node")).unwrap();
        let handle = entry.handle.clone();
        let max = entry.effective_max_offset();
        // Offset -35, wheel delta -10 (screen px): clamps at -40.
        handle.set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(-35.0)));
        let offset = handle.offset();
        let (dx, dy) = super::super::scroll_router::native_axis_delta(entry.mode, 0.0, -10.0);
        let (nx, ny) = super::super::scroll_router::clamped_offset(
            (offset.x.as_f32(), offset.y.as_f32()),
            (dx, dy),
            (max.x.as_f32(), max.y.as_f32()),
        );
        assert_eq!((nx, ny), (0.0, -40.0));
        // A horizontal delta on a vertical-only scroller is redirected
        // to the scrollable axis by the axis-aware distribution (the
        // pre-existing router behavior).
        let (dx, dy) = super::super::scroll_router::native_axis_delta(entry.mode, -10.0, 0.0);
        assert_eq!((dx, dy), (0.0, -10.0));
    }

    // -- Overlay (the overlay step: static placement-level paint) --------

    /// Plan a constructed frame whose root page carries the given
    /// children (against the hello_tabs theme), hoist the overlays, and
    /// return the remaining plan, the hoisted overlay list and the
    /// diagnostics.
    fn plan_with_overlays(children: &[Node]) -> (NodePlan, Vec<NodePlan>, RenderDiagnostics) {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = component_frame(&[], &[], children);
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let (plan, overlays) = hoist_overlays(plan);
        (plan, overlays, diags)
    }

    #[test]
    fn overlay_plans_full_placement_from_inside_a_nested_small_parent() {
        let (plan, overlays, diags) = plan_with_overlays(&[parse_node(
            r##"{ "id": "small", "type": "container",
                 "props": { "container": {
                     "width": { "mode": "fixed", "value": 100 },
                     "height": { "mode": "fixed", "value": 80 } } },
                 "children": [
                   { "id": "ov", "type": "overlay",
                     "style": { "background": "#141b248c" },
                     "children": [
                       { "id": "box", "type": "container",
                         "props": { "container": {
                             "width": { "mode": "fixed", "value": 460 } } } }
                     ] }
                 ] }"##,
        )]);

        // The overlay plans as a full-fill box (placement-viewport
        // sizing default), NOT hugging its 100x80 parent.
        assert_eq!(overlays.len(), 1);
        let NodePlan::Node(overlay) = &overlays[0] else {
            panic!("expected the hoisted overlay, got {:?}", overlays[0]);
        };
        assert_eq!(overlay.kind, RenderKind::Overlay);
        assert_eq!(overlay.node_path, "root/small/ov");
        assert_eq!(overlay.width, SizeSpec::Fill);
        assert_eq!(overlay.height, SizeSpec::Fill);
        // The scrim is the resolved style.background (#RRGGBBAA literal).
        assert_eq!(
            overlay.paint.background,
            Some(Background::Color(rgba(0x141b248c)))
        );
        // Children paint inside the overlay box.
        assert_eq!(overlay.children.len(), 1);
        let NodePlan::Node(box_child) = &overlay.children[0] else {
            panic!("expected the overlay child, got {:?}", overlay.children[0]);
        };
        assert_eq!(box_child.node_path, "root/small/ov/box");
        assert_eq!(box_child.width, SizeSpec::Fixed(460.0));

        // Flow escape: the hoist removed the overlay from its parent's
        // children — the slot consumes no layout space.
        let small = find_render(&plan, "root/small").expect("small parent plans");
        assert!(
            small.children.is_empty(),
            "the overlay slot must consume no layout space: {:?}",
            small.children
        );
        assert!(find_render(&plan, "root/small/ov").is_none());
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn hoist_overlays_collects_in_tree_order_so_overlays_paint_last() {
        // Content sibling, then two overlays (one nested inside the
        // other): the hoisted list is in tree order — the conversion
        // appends it AFTER all non-overlay content (paint order is tree
        // order, so the overlays paint last), and a nested overlay
        // follows its parent overlay (it paints above it).
        let (plan, overlays, diags) = plan_with_overlays(&[
            parse_node(r#"{ "id": "content", "type": "container" }"#),
            parse_node(
                r#"{ "id": "ov-outer", "type": "overlay",
                     "children": [
                       { "id": "ov-inner", "type": "overlay" }
                     ] }"#,
            ),
            parse_node(r#"{ "id": "ov-last", "type": "overlay" }"#),
        ]);
        let paths: Vec<&str> = overlays
            .iter()
            .map(|plan| match plan {
                NodePlan::Node(render) => render.node_path.as_str(),
                other => panic!("expected overlay nodes, got {other:?}"),
            })
            .collect();
        assert_eq!(
            paths,
            ["root/ov-outer", "root/ov-outer/ov-inner", "root/ov-last"]
        );
        // The non-overlay content stays in the tree, overlays removed.
        let root = find_render(&plan, "root").expect("root plans");
        let kept: Vec<&str> = root
            .children
            .iter()
            .map(|child| match child {
                NodePlan::Node(render) => render.node_path.as_str(),
                other => panic!("unexpected child {other:?}"),
            })
            .collect();
        assert_eq!(kept, ["root/content"]);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn overlay_children_lay_out_per_align_justify_and_padding() {
        let (_plan, overlays, diags) = plan_with_overlays(&[parse_node(
            r#"{ "id": "ov", "type": "overlay",
                 "props": { "overlay": {
                     "align": "center", "justify": "center",
                     "padding": "$space.4",
                     "width": { "mode": "fill" }, "height": { "mode": "fill" } } },
                 "children": [
                   { "id": "box", "type": "container" }
                 ] }"#,
        )]);
        assert_eq!(overlays.len(), 1);
        let NodePlan::Node(overlay) = &overlays[0] else {
            panic!("expected the hoisted overlay, got {:?}", overlays[0]);
        };
        let layout = overlay.layout.as_ref().expect("overlay box layout");
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.justify, Justify::Center);
        // $space.4 = 16px in the hello_tabs brand theme.
        assert_eq!(layout.padding, [16.0; 4]);
        assert_eq!(overlay.width, SizeSpec::Fill);
        assert_eq!(overlay.height, SizeSpec::Fill);
        assert_eq!(overlay.children.len(), 1);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn overlay_visible_false_renders_nothing() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = component_frame(
            &[],
            &[],
            &[parse_node(
                r##"{ "id": "ov", "type": "overlay", "visible": "@ui.closed",
                     "style": { "background": "#141b248c" } }"##,
            )],
        );
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let (plan, overlays) = hoist_overlays(plan);
        // Strict boolean visibility: the hidden overlay renders nothing
        // and never reaches the hoist.
        assert!(overlays.is_empty(), "a hidden overlay never hoists");
        let root = find_render(&plan, "root").expect("root plans");
        assert!(root.children.is_empty());
        assert!(
            diags
                .of_kind(DiagnosticKind::UnsupportedNodeType)
                .is_empty(),
            "a hidden overlay is not an unsupported node: {:?}",
            diags.items()
        );
    }

    #[test]
    fn overlay_anchor_records_a_diagnostic_and_falls_back_to_covering() {
        let (_plan, overlays, diags) = plan_with_overlays(&[parse_node(
            r##"{ "id": "ov", "type": "overlay",
                 "props": { "overlay": { "anchor": "trigger" } },
                 "style": { "background": "#141b248c" } }"##,
        )]);
        // Fallback: the overlay still plans as a full-placement cover.
        assert_eq!(overlays.len(), 1);
        let NodePlan::Node(overlay) = &overlays[0] else {
            panic!("expected the hoisted overlay, got {:?}", overlays[0]);
        };
        assert_eq!(overlay.kind, RenderKind::Overlay);
        assert_eq!(overlay.width, SizeSpec::Fill);
        assert_eq!(overlay.height, SizeSpec::Fill);
        let anchor_diags = diags.of_kind(DiagnosticKind::UnsupportedOverlayAnchor);
        assert_eq!(anchor_diags.len(), 1, "diags: {:?}", diags.items());
        assert_eq!(anchor_diags[0].node_path(), "root/ov");
        assert_eq!(anchor_diags[0].reference(), Some("trigger"));
    }

    #[test]
    fn overlay_dismissible_and_on_dismiss_are_silent() {
        // Not executed, no paint effect, no diagnostic for their
        // presence — dismissible is not even evaluated (a broken ref
        // inside it stays silent, the button-label ignore policy).
        let (_plan, overlays, diags) = plan_with_overlays(&[parse_node(
            r#"{ "id": "ov", "type": "overlay",
                 "props": { "overlay": { "dismissible": "@data.missing" } },
                 "events": { "on_dismiss": "close_modal" } }"#,
        )]);
        assert_eq!(overlays.len(), 1);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn root_overlay_hoists_to_the_placement_level() {
        // A frame whose ROOT is an overlay: the root slot becomes
        // Hidden (the placement renders no in-flow content) and the
        // overlay itself moves into the hoisted list.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.root = parse_node(
            r##"{ "id": "root", "type": "overlay",
                 "style": { "background": "#141b248c" },
                 "children": [
                   { "id": "box", "type": "container" }
                 ] }"##,
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "p", &mut diags);
        let (plan, overlays) = hoist_overlays(plan);
        assert!(matches!(plan, NodePlan::Hidden));
        assert_eq!(overlays.len(), 1);
        let NodePlan::Node(overlay) = &overlays[0] else {
            panic!("expected the hoisted overlay, got {:?}", overlays[0]);
        };
        assert_eq!(overlay.node_path, "root");
        assert_eq!(overlay.kind, RenderKind::Overlay);
        assert_eq!(overlay.width, SizeSpec::Fill);
        assert_eq!(overlay.height, SizeSpec::Fill);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn catalog_modal_plans_full_placement_with_scrim_and_centered_box() {
        // Proof over the real fixture: the catalog modal overlay.
        let (workspace, themes) = example_project("component_catalog_proto");
        let mut frame = frame_of(&workspace, "catalog.frame.json").clone();
        let modal_path = "root/main/content/sec-misc/d-modal/d-modal-body/modal";

        // The catalog modal starts hidden (`ui.modal_open` default
        // false) — the CORRECT static behavior: strict boolean
        // visibility renders nothing, no unsupported placeholder.
        {
            let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", &frame, None);
            let mut diags = RenderDiagnostics::new();
            let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);
            let (_plan, overlays) = hoist_overlays(plan);
            assert!(overlays.is_empty(), "the catalog modal starts hidden");
            assert!(
                diags
                    .of_kind(DiagnosticKind::UnsupportedNodeType)
                    .iter()
                    .all(|d| !d.message().contains("`overlay`")),
                "no overlay placeholder: {:?}",
                diags.items()
            );
        }

        // Force the state open and re-plan: the overlay hoists to the
        // placement level with the $color.overlay scrim and the 460px
        // modal-box centered per the overlay's center/center props.
        frame
            .state
            .get_mut("ui.modal_open")
            .expect("ui.modal_open state var")
            .default = IrValue::Bool(true);
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", &frame, None);
        let mut diags = RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, "catalog", &mut diags);
        let (plan, overlays) = hoist_overlays(plan);
        assert_eq!(overlays.len(), 1, "exactly the catalog modal hoists");
        let NodePlan::Node(overlay) = &overlays[0] else {
            panic!("expected the hoisted overlay, got {:?}", overlays[0]);
        };
        assert_eq!(overlay.node_path, modal_path);
        assert_eq!(overlay.kind, RenderKind::Overlay);
        // Full placement: the declared fill/fill sizing.
        assert_eq!(overlay.width, SizeSpec::Fill);
        assert_eq!(overlay.height, SizeSpec::Fill);
        // The scrim: $color.overlay = #141b248c in the catalog theme.
        assert_eq!(
            overlay.paint.background,
            Some(Background::Color(rgba(0x141b248c)))
        );
        // Children laid out per the overlay props: center/center,
        // $space.20px = 20px padding in the catalog theme (CSS .modal
        // padding 20px).
        let layout = overlay.layout.as_ref().expect("overlay box layout");
        assert_eq!(layout.align, Align::Center);
        assert_eq!(layout.justify, Justify::Center);
        assert_eq!(layout.padding, [20.0; 4]);
        // The 460px modal-box child, centered by the overlay's layout.
        assert_eq!(overlay.children.len(), 1);
        let NodePlan::Node(modal_box) = &overlay.children[0] else {
            panic!(
                "expected the modal-box child, got {:?}",
                overlay.children[0]
            );
        };
        assert_eq!(modal_box.node_path, format!("{modal_path}/modal-box"));
        assert_eq!(modal_box.width, SizeSpec::Fixed(460.0));
        // The overlay left its declared position: no inline render.
        assert!(find_render(&plan, modal_path).is_none());
        assert!(
            diags
                .of_kind(DiagnosticKind::UnsupportedNodeType)
                .is_empty(),
            "diags: {:?}",
            diags.items()
        );
    }
}
