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
//!   values (no Div, no gpui-component/gpui-base components), then reads
//!   the logical bounds back with `Window::layout_bounds` during
//!   prepaint. Text measurement uses `request_keyed_measured_layout`
//!   with a key that excludes the zoom scale: between a zoom-only change
//!   the keyed MEASURE CLOSURE is not re-run and the logical bounds stay
//!   identical. This does NOT mean zero layout work: `compute_layout`
//!   and `shape_line` still run every frame/prepaint, and glyphs are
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
//!   `paint_glyph` for text, with glyphs shaped once at the logical
//!   font size and re-emitted at the scaled origin and scaled font size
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
//! Prototype scope (deliberately small): ONE resolved placement with
//! rectangular containers/boxes (row/column layout, fixed/fill/hug
//! sizing, padding, margin, gap, align/justify, per-box border-inset
//! overflow clipping) and single-line text leaves only. No inner
//! scrolling, images, SVG, shadows, interactive primitives, grid/stack
//! layouts, or component instances. Unsupported plan nodes are skipped
//! intentionally, never a panic: gradients, non-1 opacity, scrollbars,
//! wrapped layouts (cross-axis gap unsupported), multiline text
//! (`shape_line` panics on newlines, gpui text_system.rs:789-792), text
//! with box paint, and text with `font_weight`/`font_family` (glyph
//! re-emission would need font matching). Repeat expansion happens in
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
//! WHEN ENABLED, the hook replaces the WHOLE board content div: the
//! board grid, the other placements and the placement label/chip are
//! NOT rendered — only the first placement with a supported root is
//! drawn (boxes + text). The placement OUTLINE is drawn as a 1px
//! screen-space hairline (1 GPUI logical px) at any zoom; IR box
//! borders scale with the zoom. Preserving the grid, the other
//! placements and the label/chip inside the existing content div was
//! NOT implemented (out of the authorized
//! scope). WHEN DISABLED the path is unchanged. This is NOT completed
//! virtual zoom and NOT a custom-canvas migration; it proves the
//! mechanism on the smallest valid content.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::ColorTokens;
use gpui_kit::{
    AlignContent, AlignItems, App, AvailableSpace, Background, Bounds, Corners, DefiniteLength,
    Display, Edges, Element, ElementId, FlexDirection, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, InspectorElementId, LayoutId, Length, Pixels, Point, Position, Rgba, SharedString, Size,
    Style, TextRun, Window, point, px, size, transparent_black,
};

use super::LoadedProject;
use super::board_canvas::PlacementRect;
use super::eval::EvalContext;
use super::frame_render::{
    NodePlan, NodeRender, SizeSpec, TextRender, namespaced_element_id, placement_id_prefix,
    plan_frame,
};
use super::presentation::FALLBACK_TEXT_COLOR;
use crate::primitives::{Align, Justify, Layout, Scroll};
use crate::{Board, ThemeSet, Workspace};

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
pub fn map_point(
    logical: Point<Pixels>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
) -> Point<Pixels> {
    point(
        px(element_origin.x.as_f32() + (logical.x.as_f32() - root_origin.x.as_f32()) * scale),
        px(element_origin.y.as_f32() + (logical.y.as_f32() - root_origin.y.as_f32()) * scale),
    )
}

/// Map one logical bounds rect to screen coordinates: origin via
/// [`map_point`], size multiplied by `scale`.
pub fn map_rect(
    logical: Bounds<Pixels>,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
) -> Bounds<Pixels> {
    Bounds {
        origin: map_point(logical.origin, root_origin, element_origin, scale),
        size: size(
            px(logical.size.width.as_f32() * scale),
            px(logical.size.height.as_f32() * scale),
        ),
    }
}

// ------------------------------------------------------------------
// Prototype content model (pure data, scale-free)
// ------------------------------------------------------------------

/// One prototype node: a box (container) or a single-line text leaf.
#[derive(Debug, Clone)]
pub enum ProtoNode {
    Box(ProtoBox),
    Text(ProtoText),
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
    /// Solid background color, if any (gradients are unsupported).
    pub background: Option<Hsla>,
    /// Border, if any. `Logical` borders are also written into
    /// `style.border_widths` so layout insets children by them.
    pub border: Option<ProtoBorder>,
    /// Corner radius in logical px.
    pub radius: f32,
    pub children: Vec<ProtoNode>,
}

/// A single-line text leaf, shaped once at the logical font size and
/// re-emitted glyph-by-glyph at the scaled origin/font size.
#[derive(Debug, Clone)]
pub struct ProtoText {
    pub path: String,
    /// Logical layout style (scale-free; the node hugs its measured size).
    pub style: Style,
    pub content: SharedString,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub color: Hsla,
}

/// Convert one production render plan node into prototype content.
///
/// Returns `None` for anything outside the prototype scope (hidden or
/// placeholder nodes, grid/stack layouts, scrolling boxes, stack
/// placement, shadows, scrollbars, non-solid backgrounds) — the caller
/// skips the subtree. Never panics.
/// `parent_main_horizontal` is the PARENT box's main-axis direction; IR
/// `fill` sizing resolves against the parent's main axis (matching the
/// production emitter's `ParentCtx::Flex`), not the node's own layout.
fn plan_to_proto_in(
    plan: &NodePlan,
    parent_main_horizontal: bool,
    parent_is_viewport: bool,
) -> Option<ProtoNode> {
    match plan {
        NodePlan::Hidden | NodePlan::Placeholder { .. } => None,
        NodePlan::Node(render) => node_to_proto(render, parent_main_horizontal, parent_is_viewport),
    }
}

fn node_to_proto(
    render: &NodeRender,
    parent_main_horizontal: bool,
    parent_is_viewport: bool,
) -> Option<ProtoNode> {
    // Unsupported paint guard: reject the node (subtree skip or root
    // fallback) instead of silently dropping unsupported paint.
    // Supported: solid color background, border (production line-style
    // mapping), radius; text color/typography. NOT supported:
    // gradients, opacity, shadows, scrollbars, and any box paint on a
    // text leaf.
    if render.paint.shadow.is_some() || render.paint.scrollbar.is_some() {
        return None;
    }
    if render.paint.opacity.is_some_and(|o| o != 1.0) {
        return None;
    }
    if !matches!(
        render.paint.background,
        None | Some(super::presentation::Background::Color(_))
    ) {
        return None; // gradients are outside the envelope
    }
    if let Some(text) = &render.text {
        // A text leaf carries no box paint in the prototype envelope.
        if render.paint.background.is_some()
            || render.paint.border.is_some()
            || render.paint.radius.is_some_and(|r| r != 0.0)
        {
            return None;
        }
        return text_to_proto(render, text, parent_main_horizontal, parent_is_viewport);
    }
    // A container without a `layout` prop renders its children in plain
    // flow in production; the prototype keeps them in a plain block box.
    let layout = render.layout.clone();
    if let Some(l) = &layout {
        if !matches!(l.layout, Layout::Row | Layout::Column) {
            return None; // grid/stack layouts are outside the prototype
        }
        if l.wrap {
            return None; // wrapped layouts are outside the envelope
        }
        if l.scroll != Scroll::None || render.stack.is_some() {
            return None; // scrolling and stack placement are outside the prototype
        }
    }
    let mut style = base_style();
    // Production `emit_box` maps scroll:none to `overflow_hidden`
    // (frame_render.rs:1623-1625); taffy then gives the box an
    // automatic minimum size of 0 as a flex item (taffy-0.16.1
    // flexbox.rs:1220-1258), so fill siblings split the free space
    // evenly instead of respecting min-content. The manual per-box
    // masks below are kept; this Style overflow reproduces the
    // layout-side behavior. Layout-less boxes and text keep
    // `overflow: Visible`, matching production's other emit arms
    // (frame_render.rs:1308-1328) — their automatic minimum is
    // min-content.
    if layout.is_some() {
        style.overflow = gpui_kit::Point {
            x: gpui_kit::Overflow::Hidden,
            y: gpui_kit::Overflow::Hidden,
        };
    }
    match &layout {
        Some(l) => {
            style.display = Display::Flex;
            style.flex_direction = match l.layout {
                Layout::Row => FlexDirection::Row,
                _ => FlexDirection::Column,
            };
        }
        None => {
            // Plain flow: block layout, like a GPUI Div without `.flex()`.
            style.display = Display::Block;
        }
    }
    apply_size(
        &mut style,
        &render.width,
        true,
        parent_main_horizontal,
        parent_is_viewport,
    );
    apply_size(
        &mut style,
        &render.height,
        false,
        parent_main_horizontal,
        parent_is_viewport,
    );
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
        if let Some(gap) = l.gap {
            match l.layout {
                Layout::Row => style.gap.width = DefiniteLength::from(px(gap)),
                _ => style.gap.height = DefiniteLength::from(px(gap)),
            }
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
    }
    let background = match &render.paint.background {
        Some(super::presentation::Background::Color(color)) => Some(Hsla::from(*color)),
        // Gradients are outside the prototype scope: no background.
        _ => None,
    };
    // IR box borders are content geometry: they scale with the zoom at
    // paint time AND are written into the logical layout so children are
    // inset by the border and can never paint over it (production puts
    // the border in the gpui style layout the same way). The width is a
    // constant logical value, so the layout stays zoom-independent.
    let border = render.paint.border.as_ref().map(|b| {
        style.border_widths = Edges::all(gpui_kit::AbsoluteLength::from(px(b.width)));
        ProtoBorder {
            color: Hsla::from(b.color),
            logical_width: b.width,
            // Same mapping as production: dotted renders as dashed.
            style: super::frame_render::border_paint(b.style).0,
            space: BorderSpace::Logical,
        }
    });
    let radius = render.paint.radius.unwrap_or(0.0);
    // Children resolve their `fill` sizing against THIS box's main axis
    // (a layout-less block box stacks children vertically).
    let child_main_horizontal = layout
        .as_ref()
        .map(|l| l.layout == Layout::Row)
        .unwrap_or(false);
    let children = render
        .children
        .iter()
        .filter_map(|child| plan_to_proto_in(child, child_main_horizontal, false))
        .collect();
    Some(ProtoNode::Box(ProtoBox {
        path: render.node_path.clone(),
        style,
        background,
        border,
        radius,
        children,
    }))
}

/// Apply one IR sizing spec to a logical style. `Fill` on the main axis
/// of a flex parent becomes production's `flex_1()` semantics (grow 1 +
/// zero flex basis, shrink disabled by `base_style`); `Fill` under the
/// viewport (frame root) becomes `w_full`/`h_full` (100% of the parent,
/// frame_render `apply_sizing` `ParentCtx::Viewport`); `Fill` on the
/// cross axis becomes `align_self: stretch`; `Hug` stays auto.
fn apply_size(
    style: &mut Style,
    spec: &SizeSpec,
    horizontal: bool,
    parent_main_horizontal: bool,
    parent_is_viewport: bool,
) {
    let is_main = horizontal == parent_main_horizontal;
    match spec {
        SizeSpec::Fixed(v) => {
            if horizontal {
                style.size.width = Length::from(px(*v));
            } else {
                style.size.height = Length::from(px(*v));
            }
        }
        SizeSpec::Fill => {
            if parent_is_viewport {
                if horizontal {
                    style.size.width = Length::Definite(DefiniteLength::Fraction(1.0));
                } else {
                    style.size.height = Length::Definite(DefiniteLength::Fraction(1.0));
                }
            } else if is_main {
                style.flex_grow = 1.0;
                style.flex_basis = Length::Definite(DefiniteLength::Fraction(0.0));
            } else {
                style.align_self = Some(AlignItems::Stretch);
            }
        }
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

/// Convert one production text render plan into a single-line prototype
/// text leaf. Returns `None` (intentional skip of the subtree) when the
/// plan carries `font_weight` or `font_family`: glyph re-emission would
/// need font matching for weight/family, which is outside the
/// single-line envelope. Text sizing props (fixed/fill/hug, min/max)
/// are applied like production's `apply_sizing`; alignment follows the
/// parent like production's plain `div()` (no forced `align_self`).
fn text_to_proto(
    render: &NodeRender,
    text: &TextRender,
    parent_main_horizontal: bool,
    parent_is_viewport: bool,
) -> Option<ProtoNode> {
    // Single-line envelope: `shape_line` panics on newlines (gpui
    // text_system.rs:789-792 debug assertion), so multiline content is
    // rejected here — including at root selection, where the caller
    // falls back to the next candidate or the production renderer.
    if text.content.contains('\n') || text.content.contains('\r') {
        return None;
    }
    if text.font_weight.is_some() || text.font_family.is_some() {
        return None; // typography weight/family are outside the envelope
    }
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
        .unwrap_or_else(|| Hsla::from(FALLBACK_TEXT_COLOR));
    let mut style = base_style();
    apply_size(
        &mut style,
        &render.width,
        true,
        parent_main_horizontal,
        parent_is_viewport,
    );
    apply_size(
        &mut style,
        &render.height,
        false,
        parent_main_horizontal,
        parent_is_viewport,
    );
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
        }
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
}

/// A logical layout node with its paint data and children in TREE
/// ORDER (parents before children, siblings forward) — the order GPUI
/// paints and hit-tests. Built post-order only to obtain child
/// `LayoutId`s; the stored structure is pre-order.
struct LogicalNode {
    path: String,
    layout_id: LayoutId,
    paint: NodePaint,
    children: Vec<LogicalNode>,
}

#[derive(Clone)]
enum NodePaint {
    Box {
        background: Option<Hsla>,
        border: Option<ProtoBorder>,
        radius: f32,
    },
    Text(TextSpec),
}

#[derive(Clone)]
struct TextSpec {
    content: SharedString,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
}

/// State carried from request_layout to prepaint.
pub struct RequestState {
    /// Root of the scale-free logical tree (layout computed in prepaint).
    logical_root: LayoutId,
    tree: LogicalNode,
}

/// A paint-ready node in tree order: screen rect, paint data and (for
/// text) the shaped line at the logical font size plus screen origin.
struct PaintNode {
    path: String,
    screen: Bounds<Pixels>,
    paint: NodePaint,
    shaped: Option<(gpui_kit::ShapedLine, Point<Pixels>)>,
    children: Vec<PaintNode>,
}

/// State carried from prepaint to paint.
pub struct PrepaintState {
    tree: PaintNode,
}

/// Key for text measurement. Deliberately EXCLUDES the zoom scale: while
/// the key is unchanged, `request_keyed_measured_layout` reuses the
/// previously measured size without calling the measure closure again.
#[derive(Debug, Clone, PartialEq)]
struct TextKey {
    path: String,
    content: String,
    font_size: f32,
    line_height: f32,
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
        let own = window.request_layout(own_style, [], cx);

        let (logical_root, tree) = build_logical_tree(&self.root, window, cx, self.probe.clone());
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
        let tree = window.with_content_mask(Some(mask), |window| {
            prepaint_tree(
                &request_layout.tree,
                window,
                root_origin,
                element_origin,
                scale,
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
        _cx: &mut App,
    ) {
        let scale = self.scale;
        let probe = self.probe.clone();
        // Per-frame probe reset: paint vectors describe THIS frame only.
        if let Some(probe) = &probe {
            probe.paint_order.borrow_mut().clear();
            probe.paint_clips.borrow_mut().clear();
            probe.painted_borders.borrow_mut().clear();
        }
        // Clip all emitted primitives to this element's (scaled) bounds;
        // per-box masks nest inside (with_content_mask intersects).
        let mask = gpui_kit::ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            paint_tree(window, &prepaint.tree, scale, &probe);
        });
    }
}

/// Recursively request the logical (scale-free) layout tree, post-order:
/// children first so parents can reference their `LayoutId`s. Text nodes
/// use `request_keyed_measured_layout` with a scale-excluding key.
fn build_logical_tree(
    node: &ProtoNode,
    window: &mut Window,
    cx: &mut App,
    probe: Option<Rc<Probe>>,
) -> (LayoutId, LogicalNode) {
    match node {
        ProtoNode::Box(b) => {
            let mut child_ids = Vec::with_capacity(b.children.len());
            let mut children = Vec::with_capacity(b.children.len());
            for child in &b.children {
                let (id, child_node) = build_logical_tree(child, window, cx, probe.clone());
                child_ids.push(id);
                children.push(child_node);
            }
            let layout_id = window.request_layout(b.style.clone(), child_ids, cx);
            (
                layout_id,
                LogicalNode {
                    path: b.path.clone(),
                    layout_id,
                    paint: NodePaint::Box {
                        background: b.background,
                        border: b.border.clone(),
                        radius: b.radius,
                    },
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
            };
            let measure_probe = probe.clone();
            let content = t.content.clone();
            let font_size = t.font_size;
            let line_height = t.line_height;
            let color = t.color;
            let layout_id = window.request_keyed_measured_layout(
                t.style.clone(),
                key,
                move |_known, _available, window, _cx| {
                    if let Some(probe) = &measure_probe {
                        probe.measure_count.set(probe.measure_count.get() + 1);
                    }
                    let run = TextRun {
                        len: content.len(),
                        font: gpui_kit::Font::default(),
                        color,
                        ..Default::default()
                    };
                    let shaped =
                        window
                            .text_system()
                            .shape_line(content.clone(), font_size, &[run], None);
                    size(shaped.width, line_height)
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
                    }),
                    children: Vec::new(),
                },
            )
        }
    }
}

/// Prepaint one logical node in TREE ORDER: read its logical bounds,
/// map to screen, insert its hitbox inside the CURRENT ancestor mask
/// (hit-testing intersects the captured content mask, gpui window.rs:
/// 1188-1189/6287-6294, so ancestor overflow clips apply to pointer
/// hit-testing; tree-order insertion gives later siblings priority under
/// reverse hit-test), shape text at the logical font size, then recurse
/// into children inside this box's screen-bounds mask — the same mask
/// structure the paint pass replays, giving overflow clipping for both
/// hit-testing and paint.
#[allow(clippy::too_many_arguments)]
fn prepaint_tree(
    node: &LogicalNode,
    window: &mut Window,
    root_origin: Point<Pixels>,
    element_origin: Point<Pixels>,
    scale: f32,
    hitboxes: &mut Vec<Hitbox>,
    logical_rects: &mut Vec<(String, Bounds<Pixels>)>,
    screen_rects: &mut Vec<(String, Bounds<Pixels>)>,
) -> PaintNode {
    let logical = window.layout_bounds(node.layout_id);
    let screen = map_rect(logical, root_origin, element_origin, scale);
    // Scaled hitbox for pointer hit-testing (prepaint phase), inserted
    // inside the ancestor masks only (this node's own clip applies to
    // its children, matching div overflow semantics).
    let hitbox = window.insert_hitbox(screen, HitboxBehavior::Normal);
    hitboxes.push(hitbox);
    logical_rects.push((node.path.clone(), logical));
    screen_rects.push((node.path.clone(), screen));
    let shaped = match &node.paint {
        NodePaint::Text(spec) => {
            // Shape once at the LOGICAL font size; glyphs are re-emitted
            // at the scaled origin/font size in paint.
            let run = TextRun {
                len: spec.content.len(),
                font: gpui_kit::Font::default(),
                color: spec.color,
                ..Default::default()
            };
            let shaped =
                window
                    .text_system()
                    .shape_line(spec.content.clone(), spec.font_size, &[run], None);
            let screen_origin = map_point(logical.origin, root_origin, element_origin, scale);
            Some((shaped, screen_origin))
        }
        NodePaint::Box { .. } => None,
    };
    let children = match &node.paint {
        NodePaint::Box { border, .. } => {
            // Children are clipped to the border-inset (padding) box,
            // matching gpui's border-inset overflow mask (style.rs:
            // 648-660), so overflowing or negatively-positioned
            // children cannot paint over or hold hit area over the
            // border.
            let inset = border
                .as_ref()
                .map(|b| painted_border_width(b.space, b.logical_width, scale))
                .unwrap_or(0.0);
            let mask = gpui_kit::ContentMask {
                bounds: inset_bounds(screen, inset),
            };
            window.with_content_mask(Some(mask), |window| {
                node.children
                    .iter()
                    .map(|child| {
                        prepaint_tree(
                            child,
                            window,
                            root_origin,
                            element_origin,
                            scale,
                            hitboxes,
                            logical_rects,
                            screen_rects,
                        )
                    })
                    .collect()
            })
        }
        NodePaint::Text(_) => Vec::new(),
    };
    PaintNode {
        path: node.path.clone(),
        screen,
        paint: node.paint.clone(),
        shaped,
        children,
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
fn paint_tree(window: &mut Window, node: &PaintNode, scale: f32, probe: &Option<Rc<Probe>>) {
    match &node.paint {
        NodePaint::Box {
            background,
            border,
            radius,
        } => {
            let corner_radii = scaled_corner_radii(*radius, scale, node.screen);
            let mask = gpui_kit::ContentMask {
                bounds: node.screen,
            };
            window.with_content_mask(Some(mask), |window| {
                let background: Background = match background {
                    Some(color) => (*color).into(),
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
                // Children clipped to the border-inset (padding) box.
                let inset = border
                    .as_ref()
                    .map(|b| painted_border_width(b.space, b.logical_width, scale))
                    .unwrap_or(0.0);
                let child_mask = gpui_kit::ContentMask {
                    bounds: inset_bounds(node.screen, inset),
                };
                window.with_content_mask(Some(child_mask), |window| {
                    for child in &node.children {
                        paint_tree(window, child, scale, probe);
                    }
                });
                // IR (logical) border painted AFTER the children, on
                // top (gpui style.rs:742-755).
                if let Some(b) = border
                    && b.space == BorderSpace::Logical
                {
                    let painted = painted_border_width(b.space, b.logical_width, scale);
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
                }
            });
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
            if let Some((shaped, screen_origin)) = &node.shaped {
                // Replicate GPUI's baseline math (text_system/line.rs
                // `paint_line`) at the scaled size: padding_top centers
                // the line box, the baseline sits at padding_top +
                // ascent, and each glyph adds its logical position
                // scaled.
                let padding_top = (spec.line_height - shaped.ascent - shaped.descent) / 2.0;
                let baseline = padding_top + shaped.ascent;
                for run in &shaped.runs {
                    for glyph in &run.glyphs {
                        let gx = screen_origin.x.as_f32() + glyph.position.x.as_f32() * scale;
                        let gy = screen_origin.y.as_f32()
                            + (baseline.as_f32() + glyph.position.y.as_f32()) * scale;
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
}

// ------------------------------------------------------------------
// Production hook: build the prototype content for one board
// ------------------------------------------------------------------

/// Pick the first plan (in order) whose root converts to supported
/// prototype content. Returns the plan's index and the converted root;
/// `None` when no plan qualifies — the caller then keeps the production
/// renderer. An unsupported root skips to the next placement instead of
/// producing an empty canvas.
fn select_supported_root<'a>(
    plans: impl IntoIterator<Item = (usize, &'a NodePlan)>,
) -> Option<(usize, ProtoNode)> {
    plans.into_iter().find_map(|(index, plan)| {
        // The plan root's parent is the viewport (production maps root
        // Fill to w_full/h_full); the placement box wraps it below.
        plan_to_proto_in(plan, false, true).map(|root| (index, root))
    })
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
        background: Some(Hsla::from(fill)),
        border: Some(ProtoBorder {
            color: placement_border(rect, fill, colors),
            logical_width: 1.0,
            style: gpui_kit::BorderStyle::Solid,
            space: BorderSpace::Screen,
        }),
        radius: 0.0,
        children: vec![frame_root],
    }
}

/// Build the prototype [`CustomCanvas`] for the first resolved placement
/// with a supported frame root (boxes + single-line text). The frame is
/// planned at scale 1.0 (logical metrics) through the production
/// evaluation/planning pipeline and converted with [`plan_to_proto`].
/// Placements with an unresolved/dangling frame or an unsupported root
/// are skipped; `None` is returned when no placement qualifies so the
/// caller keeps the production renderer. NOTE (scope): when the
/// prototype is active it replaces the WHOLE board content div — the
/// board grid, the other placements and the placement label/chip are
/// NOT rendered. The placement OUTLINE is drawn as a 1px screen-space
/// hairline (1 GPUI logical px) at any zoom; IR box borders scale with
/// the zoom. When the gate is off the path is unchanged.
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
) -> Option<CustomCanvas> {
    #[cfg(test)]
    PROTOTYPE_CONTENT_CALLS.with(|c| c.set(c.get() + 1));
    let workspace: &Workspace = &project.workspace;
    let themes: &ThemeSet = &project.themes;
    // Plan every resolved placement with a loaded frame, in board order.
    let mut candidates = Vec::new();
    for (placement, rect) in board.frames.iter().zip(rects.iter()) {
        if !rect.resolved {
            continue;
        }
        let Some((_, frame)) = workspace
            .frames
            .iter()
            .find(|(path, _)| path == &placement.frame)
        else {
            continue;
        };
        let id_prefix = placement_id_prefix(generation, board_path, &placement.id);
        let ctx = EvalContext::new(workspace, themes, &placement.frame, frame, Some(placement));
        let mut diags = super::diagnostics::RenderDiagnostics::new();
        let plan = plan_frame(&ctx, 1.0, &id_prefix, &mut diags);
        candidates.push((placement, rect, id_prefix, plan));
    }
    let Some((index, frame_root)) = select_supported_root(
        candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| (index, &candidate.3)),
    ) else {
        return None;
    };
    let (placement, rect, id_prefix, _) = &candidates[index];

    // Logical content root at (0,0) with the unscaled content size;
    // the placement box is absolutely positioned inside it at the
    // placement's logical offset.
    let mut content_style = base_style();
    content_style.display = Display::Flex;
    content_style.flex_direction = FlexDirection::Column;
    content_style.size = size(Length::from(px(content_w)), Length::from(px(content_h)));

    let fill = super::board_canvas::surface_fill(project, placement)
        .unwrap_or(super::board_canvas::SURFACE_FILL_FALLBACK);
    let placement_box = placement_proto_box(id_prefix, rect, fill, colors, frame_root);

    let root = ProtoNode::Box(ProtoBox {
        path: format!("{id_prefix}/content"),
        style: content_style,
        background: None,
        border: None,
        radius: 0.0,
        children: vec![ProtoNode::Box(placement_box)],
    });

    #[cfg(test)]
    PROTOTYPE_CANVAS_BUILT.with(|c| c.set(c.get() + 1));
    Some(CustomCanvas::new(
        custom_canvas_element_id(generation, board_path, &placement.id),
        scale,
        size(px(content_w), px(content_h)),
        root,
    ))
}

/// Injective, collision-free element id of the prototype canvas
/// element. The placement id prefix is length-prefixed per component
/// (generation + board path + placement id), so separator characters
/// (`:`/`::`) inside a component can never collide. Shared by the
/// production hook and the injectivity regression test so the test
/// exercises the same construction path.
fn custom_canvas_element_id(generation: u64, board_path: &str, placement_id: &str) -> ElementId {
    let id_prefix = placement_id_prefix(generation, board_path, placement_id);
    ElementId::Name(namespaced_element_id(&id_prefix, "custom-canvas").into())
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
    fn plan_to_proto_skips_hidden_and_placeholder() {
        assert!(plan_to_proto_in(&NodePlan::Hidden, false, false).is_none());
        assert!(
            plan_to_proto_in(
                &NodePlan::Placeholder {
                    element_id: "x".into(),
                    label: "y".into()
                },
                false,
                false
            )
            .is_none()
        );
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
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(leaf), false, false) else {
            panic!("expected a box");
        };
        assert_eq!(b.path, "root/card");
        assert_eq!(b.background, Some(Hsla::from(gpui_kit::rgb(0xffffff))));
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
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(text), false, false) else {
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
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(card), false, false) else {
            panic!("layout-less container must convert to a box, not be skipped");
        };
        assert_eq!(b.style.display, Display::Block);
        assert_eq!(b.style.size.width, Length::from(px(140.0)));
        assert_eq!(b.background, Some(Hsla::from(gpui_kit::rgb(0x4f46e5))));
    }

    #[test]
    fn plan_to_proto_skips_unsupported_layouts() {
        use super::super::frame_render::{BoxRender, NodeRender, PaintPlan, RenderKind, SizeSpec};
        use crate::primitives::{Align, Justify, Scroll};

        let grid = NodeRender {
            node_path: "root/grid".into(),
            element_id: "grid".into(),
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
        };
        assert!(plan_to_proto_in(&NodePlan::Node(grid), false, false).is_none());
    }

    #[test]
    fn custom_canvas_element_id_is_injective_for_separator_paths() {
        // Regression test for the raw `format!("...:{board_path}:{id}")`
        // construction: tuples that would collide under raw `:` joining
        // must produce distinct ids. Calls the SAME
        // `custom_canvas_element_id` helper that `prototype_content`
        // uses, so the test cannot drift from production.
        // `a:b`/`c` vs `a`/`b:c` collide under raw colon joining.
        assert_ne!(
            custom_canvas_element_id(1, "a:b", "c"),
            custom_canvas_element_id(1, "a", "b:c")
        );
        // `a::b`/`c` vs `a`/`b::c` collide under raw `::` joining.
        assert_ne!(
            custom_canvas_element_id(1, "a::b", "c"),
            custom_canvas_element_id(1, "a", "b::c")
        );
        // Same tuple is stable; a different generation differs.
        assert_eq!(
            custom_canvas_element_id(1, "a:b", "c"),
            custom_canvas_element_id(1, "a:b", "c")
        );
        assert_ne!(
            custom_canvas_element_id(1, "a:b", "c"),
            custom_canvas_element_id(2, "a:b", "c")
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
            children: vec![ProtoNode::Box(ProtoBox {
                path: "root/chrome/ir".into(),
                style: ir_style,
                background: Some(Hsla::from(gpui_kit::rgb(0xdddddd))),
                border: Some(ProtoBorder {
                    color: Hsla::from(gpui_kit::rgb(0x000000)),
                    logical_width: 2.0,
                    style: gpui_kit::BorderStyle::Solid,
                    space: BorderSpace::Logical,
                }),
                radius: 0.0,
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
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&plan(BorderLineStyle::Solid), false, false)
        else {
            panic!("expected box")
        };
        assert_eq!(b.border.unwrap().style, gpui_kit::BorderStyle::Solid);
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&plan(BorderLineStyle::Dashed), false, false)
        else {
            panic!("expected box")
        };
        assert_eq!(b.border.unwrap().style, gpui_kit::BorderStyle::Dashed);
        let Some(ProtoNode::Box(b)) =
            plan_to_proto_in(&plan(BorderLineStyle::Dotted), false, false)
        else {
            panic!("expected box")
        };
        assert_eq!(b.border.unwrap().style, gpui_kit::BorderStyle::Dashed);
    }

    #[test]
    fn text_typography_weight_or_family_is_skipped() {
        // F6: font weight/family need font matching for glyph
        // re-emission, outside the single-line envelope: the node is
        // skipped intentionally (subtree fallback), never silently
        // restyled.
        let plan = text_plan("root", "bold", Some(16.0), Some(700.0), None, SizeSpec::Hug);
        assert!(plan_to_proto_in(&NodePlan::Node(plan), false, false).is_none());
        let plan = text_plan(
            "root",
            "family",
            Some(16.0),
            None,
            Some("serif"),
            SizeSpec::Hug,
        );
        assert!(plan_to_proto_in(&NodePlan::Node(plan), false, false).is_none());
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
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), false, false) else {
            panic!("expected text")
        };
        assert_eq!(t.style.size.width, Length::from(px(300.0)));
        assert_eq!(t.style.align_self, None);
        assert_eq!(t.font_size, px(20.0));
        let plan = text_plan("root", "plain", None, None, None, SizeSpec::Hug);
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(plan), false, false) else {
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
        let Some(tree) = plan_to_proto_in(&parent, false, false) else {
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
        let Some(tree) = plan_to_proto_in(&parent, false, false) else {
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
            background: Some(Hsla::from(gpui_kit::rgb(0xffffff))),
            border: None,
            radius: 0.0,
            children: vec![ProtoNode::Box(ProtoBox {
                path: "root/child".into(),
                style: child_style,
                background: Some(Hsla::from(gpui_kit::rgb(0xff0000))),
                border: None,
                radius: 0.0,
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
            children: vec![ProtoNode::Box(ProtoBox {
                path: "root/mid".into(),
                style: mid_style,
                background: None,
                border: None,
                radius: 0.0,
                children: vec![ProtoNode::Box(ProtoBox {
                    path: "root/mid/child".into(),
                    style: child_style,
                    background: Some(Hsla::from(gpui_kit::rgb(0x00ff00))),
                    border: None,
                    radius: 0.0,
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
                background: Some(Hsla::from(gpui_kit::rgb(color))),
                border: None,
                radius: 0.0,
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
    fn multiline_text_is_rejected_and_root_falls_back() {
        // Item 1: `shape_line` panics on newlines (gpui text_system.rs:
        // 789-792 debug assertion); multiline content is rejected at
        // conversion, including root selection, which falls back to the
        // next candidate or the production renderer — never a panic.
        let multi = text_plan(
            "root",
            "line1\nline2",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        );
        assert!(plan_to_proto_in(&NodePlan::Node(multi), false, false).is_none());
        let cr = text_plan(
            "root",
            "line1\rline2",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        );
        assert!(plan_to_proto_in(&NodePlan::Node(cr), false, false).is_none());
        let bad_root = NodePlan::Node(text_plan(
            "root",
            "a\nb",
            Some(16.0),
            None,
            None,
            SizeSpec::Hug,
        ));
        let good_root = NodePlan::Node(box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]));
        let (index, _) =
            select_supported_root(vec![(0, &bad_root), (1, &good_root)]).expect("next candidate");
        assert_eq!(index, 1, "multiline root must skip to the next candidate");
        assert!(select_supported_root(vec![(0, &bad_root)]).is_none());
    }

    #[test]
    fn root_viewport_fill_is_full_size() {
        // Item 2: a frame root with Fill sizing under the viewport maps
        // to w_full/h_full (100% of the parent), not flex grow
        // (frame_render apply_sizing ParentCtx::Viewport).
        let mut root = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        root.width = SizeSpec::Fill;
        root.height = SizeSpec::Fill;
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&NodePlan::Node(root), false, true) else {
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
        let Some(tree) = plan_to_proto_in(&parent, false, false) else {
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
        let Some(tree) = plan_to_proto_in(&parent, false, false) else {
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
            children: vec![],
        });
        let b = placement_proto_box("pre:", &rect, fill, &colors, root);
        assert_eq!(b.background, Some(Hsla::from(fill)));
        let border = b.border.expect("outline");
        assert_eq!(border.space, BorderSpace::Screen);
        assert_eq!(
            b.style.border_widths,
            Edges::all(gpui_kit::AbsoluteLength::from(px(1.0)))
        );
    }

    #[test]
    fn unsupported_paint_is_rejected_not_dropped() {
        // Item 5: gradients, opacity and box paint on text are rejected
        // (node skipped / root fallback), never silently dropped.
        use super::super::presentation::{Background, ResolvedGradient};
        let gradient = || {
            Background::Gradient(ResolvedGradient {
                angle: 0.0,
                stops: vec![],
            })
        };
        let mut p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        p.paint.background = Some(gradient());
        assert!(plan_to_proto_in(&NodePlan::Node(p), false, false).is_none());
        let mut p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        p.paint.opacity = Some(0.5);
        assert!(plan_to_proto_in(&NodePlan::Node(p), false, false).is_none());
        let mut p = box_plan("root", 100.0, 50.0, Layout::Column, None, vec![]);
        p.paint.opacity = Some(1.0);
        assert!(plan_to_proto_in(&NodePlan::Node(p), false, false).is_some());
        let mut t = text_plan("root", "hi", Some(16.0), None, None, SizeSpec::Hug);
        t.paint.border = Some(BorderPaint {
            color: gpui_kit::rgb(0x000000),
            width: 1.0,
            style: BorderLineStyle::Solid,
        });
        assert!(plan_to_proto_in(&NodePlan::Node(t), false, false).is_none());
        let mut t = text_plan("root", "hi", Some(16.0), None, None, SizeSpec::Hug);
        t.paint.background = Some(Background::Color(gpui_kit::rgb(0xffffff)));
        assert!(plan_to_proto_in(&NodePlan::Node(t), false, false).is_none());
        let mut bad_child = box_plan("root/bad", 10.0, 10.0, Layout::Column, None, vec![]);
        bad_child.paint.background = Some(gradient());
        let parent = NodePlan::Node(box_plan(
            "root",
            100.0,
            50.0,
            Layout::Column,
            None,
            vec![NodePlan::Node(bad_child)],
        ));
        let Some(ProtoNode::Box(b)) = plan_to_proto_in(&parent, false, false) else {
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
            background: Some(Hsla::from(gpui_kit::rgb(0xff0000))),
            border: None,
            radius: 1000.0,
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
    fn wrapped_layouts_are_rejected() {
        // Item 8: wrapped layouts are outside the envelope (cross-axis
        // gap unsupported) — rejected, not silently mis-rendered.
        let mut p = box_plan("root", 100.0, 50.0, Layout::Row, None, vec![]);
        p.layout.as_mut().unwrap().wrap = true;
        assert!(plan_to_proto_in(&NodePlan::Node(p), false, false).is_none());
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
        let Some(ProtoNode::Text(t)) = plan_to_proto_in(&NodePlan::Node(text), false, false) else {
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

    #[test]
    fn select_supported_root_skips_unsupported_and_picks_next() {
        // First placement's root unsupported (grid), second supported
        // (column): the selection must pick the second, not produce an
        // empty canvas from the first.
        let unsupported = grid_root_plan();
        let supported = column_root_plan();
        let plans = [&unsupported, &supported];
        let chosen = select_supported_root(plans.iter().enumerate().map(|(i, p)| (i, *p)));
        assert_eq!(chosen.map(|(index, _)| index), Some(1));
    }

    #[test]
    fn select_supported_root_none_when_no_supported_root() {
        // No supported root at all: the caller must keep the production
        // renderer (None), never an empty custom canvas.
        let unsupported = grid_root_plan();
        let plans = [&unsupported];
        assert!(select_supported_root(plans.iter().enumerate().map(|(i, p)| (i, *p))).is_none());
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
            background: Some(Hsla::from(gpui_kit::rgb(0xdddddd))),
            border: Some(ProtoBorder {
                color: Hsla::from(gpui_kit::rgb(0x000000)),
                logical_width: 2.0,
                style: gpui_kit::BorderStyle::Solid,
                space: BorderSpace::Logical,
            }),
            radius: 6.0,
            children: vec![ProtoNode::Text(ProtoText {
                path: "root/box/text".into(),
                style: text_style,
                content: SharedString::from("Hello"),
                font_size: px(16.0),
                line_height: px(24.0),
                color: Hsla::from(gpui_kit::rgb(0x111111)),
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
        cx.update(gpui_kit::init);
        let canvas = make_canvas_tree(scale, probe, tree);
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

    /// Zoom-only change: logical bounds identical, keyed measure closure
    /// not re-run. Does NOT claim zero relayout/shaping — `compute_layout`
    /// and `shape_line` still run per frame/prepaint and glyphs are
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
            // layout/shaping work: `compute_layout` and `shape_line` still
            // run every frame/prepaint, and glyphs are re-rasterized at
            // the scaled font size at each zoom.
            assert_eq!(
                measures_at_1, measures_at_2,
                "zoom-only change re-ran the keyed measure closure (count {measures_at_1} -> {measures_at_2})"
            );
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

    /// Write a minimal temp project whose ONLY frame root is an
    /// unsupported prototype root (a scrolling container), so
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
          "id": "label",
          "type": "text",
          "props": {
            "text": { "content": "unsupported root", "size": "$text.md" }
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
        // placement root is unsupported (scrolling container): the hook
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
}
