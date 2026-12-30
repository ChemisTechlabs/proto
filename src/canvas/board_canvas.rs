//! Canvas MVP wave 3: the board canvas geometry. Wave 5 (see the module
//! root) makes the editor-owned chrome follow the system appearance through
//! GPUI Component semantic tokens while IR-derived content colors stay
//! controlled by the project IR theme/mode. Wave 6 adds the pure viewport
//! model (`super::viewport`) and the canvas renderer lives in
//! `super::CanvasView`, which owns the zoom scale, focus handle and scroll
//! handle.
//!
//! The pure core ([`placement_rects`], [`effective_theme_ref`],
//! [`placements_bbox`], [`virtual_content_bounds`], [`resolve_color`])
//! resolves placements
//! against the workspace without any display: a placement's effective
//! viewport is its own `viewport` override when present, else the referenced
//! frame's viewport; a dangling frame reference yields an unresolved rect
//! with a default size instead of a panic. (The wave-3 Div element helpers
//! and the `scale_rect`/`board_background` helpers were removed in
//! canvas-engine migration phase 3: the custom paint engine
//! (`custom_canvas`) owns all placement rendering and scaling now.)
//!
//! Color ownership splits in two:
//!
//! - **Editor chrome colors** — the board canvas content background (the
//!   semantic `background` token, applied by the scroll area in
//!   `super::CanvasView`), the viewport surround, the
//!   placement outlines and labels, and the unresolved indicators — read
//!   the semantic tokens passed in as `colors` (from `cx.theme()`), so they
//!   follow the system-following app appearance. The IR no longer carries a
//!   board background: the canvas content background is the semantic
//!   `background` token of the active app appearance.
//! - **IR content colors** — the placement surface fills and the rendered
//!   frame content — come from the project's IR theme/mode through
//!   [`resolve_color`] and never switch with the system appearance. When a
//!   token does not resolve, the editor-owned fallback
//!   [`SURFACE_FILL_FALLBACK`] applies; it is a fixed product value,
//!   deliberately independent of the app theme. Only the board canvas
//!   content background moved to semantic app chrome.
//!
//! Because IR fills are independent of the app theme, chrome drawn over them
//! is chosen **contrast-aware** ([`placement_chrome`]): the
//! label sits on an opaque semantic chip, borders and indicators pick the
//! semantic token with the highest contrast against the actual IR fill.
//! Legibility does not depend on the IR fill's lightness.
//!
//! Zoom scaling policy (wave 6): placement positions and sizes and content
//! bounds scale by the viewport scale. Label text and
//! chip padding keep the theme's font/rem size (constant screen size, legible
//! at 25%, 100% and 400%); 1px borders stay 1px hairlines at
//! every zoom. The canvas engine (`custom_canvas`) applies this at paint
//! time.

use super::LoadedProject;
use crate::live_update::CachedRect;
use crate::{Board, IrValue, Placement, ThemeRef, ThemeSet, Workspace};
use gpui_kit::component::ColorTokens;
use gpui_kit::{Hsla, Rgba, rgb, rgba};

/// Default rect size for a placement whose frame reference does not resolve.
pub const UNRESOLVED_DEFAULT_SIZE: (f32, f32) = (320.0, 240.0);

/// Editor-owned fallback placement surface fill, used when the placement's
/// `$color.surface` token does not resolve (previously an inline
/// `rgb(0xffffff)`).
///
/// This is an IR-content surface color and does not follow the system
/// appearance.
pub const SURFACE_FILL_FALLBACK: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

/// Minimum WCAG contrast ratio for editor chrome (borders, unresolved
/// indicators) drawn over arbitrary IR content.
pub const MIN_CHROME_CONTRAST: f32 = 3.0;

/// WCAG AA contrast target for label text against its immediate background.
pub const MIN_LABEL_CONTRAST: f32 = 4.5;

/// WCAG relative luminance of an sRGB color (0 = black, 1 = white).
pub fn relative_luminance(color: Rgba) -> f32 {
    fn linearize(channel: f32) -> f32 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linearize(color.r) + 0.7152 * linearize(color.g) + 0.0722 * linearize(color.b)
}

/// WCAG contrast ratio between two colors, in the range 1 (identical) to 21
/// (black vs white).
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The semantic token (`foreground` or `background`) with the highest
/// contrast against `against`. The two tokens are the near-black/near-white
/// pair of the active app palette, so one of them always reaches roughly
/// 4.3:1 or better against any fill.
fn contrast_pick(against: Rgba, colors: &ColorTokens) -> Hsla {
    let foreground: Rgba = colors.foreground.into();
    let background: Rgba = colors.background.into();
    if contrast_ratio(foreground, against) >= contrast_ratio(background, against) {
        colors.foreground
    } else {
        colors.background
    }
}

/// One placement rendered as a rectangle on the board canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacementRect {
    /// Placement id.
    pub id: String,
    /// Left offset on the board canvas (px).
    pub x: f32,
    /// Top offset on the board canvas (px).
    pub y: f32,
    /// Effective viewport width (px).
    pub w: f32,
    /// Effective viewport height (px).
    pub h: f32,
    /// Canvas label: `{placement.id} · {frame title or id} · {w}x{h}`, or
    /// `unresolved frame: {path}` when the frame reference dangles.
    pub label: String,
    /// Whether the placement's frame reference resolved to a loaded frame.
    pub resolved: bool,
}

/// The canvas rect of one placement (Phase 3b-2: the live-update render
/// cache recomputes single placements after invalidation;
/// [`placement_rects`] delegates here per placement).
///
/// The frame is looked up by path equality in `workspace.frames`. A missing
/// frame yields an unresolved rect with a default size and an
/// `unresolved frame: {path}` label — never a panic.
pub fn placement_rect(workspace: &Workspace, placement: &Placement) -> PlacementRect {
    let frame = workspace
        .frames
        .iter()
        .find(|(path, _)| path == &placement.frame)
        .map(|(_, frame)| frame);
    match frame {
        None => PlacementRect {
            id: placement.id.clone(),
            x: placement.position.x as f32,
            y: placement.position.y as f32,
            w: UNRESOLVED_DEFAULT_SIZE.0,
            h: UNRESOLVED_DEFAULT_SIZE.1,
            label: format!("unresolved frame: {}", placement.frame),
            resolved: false,
        },
        Some(frame) => {
            let (w, h) = effective_viewport(placement, frame).size();
            let frame_name = frame_title(frame);
            PlacementRect {
                id: placement.id.clone(),
                x: placement.position.x as f32,
                y: placement.position.y as f32,
                w: w as f32,
                h: h as f32,
                label: format!("{} · {} · {}x{}", placement.id, frame_name, w, h),
                resolved: true,
            }
        }
    }
}

/// The display title of a frame document (issue #41): the frame meta
/// `title` when present, otherwise the frame `id`. This is the same
/// title-or-id rule the placement canvas label has always used (see
/// [`placement_rect`]), so the placement label, the frame title overlay
/// and any other canvas chrome never disagree about a frame's name. An
/// absent title falls back to the id; a present-but-empty title is used
/// as-is, exactly like the placement label.
pub fn frame_title(frame: &crate::Frame) -> &str {
    frame.title.as_deref().unwrap_or(&frame.id)
}

/// One rectangle per placement of `board`, in board order.
pub fn placement_rects(workspace: &Workspace, board: &Board) -> Vec<PlacementRect> {
    board
        .frames
        .iter()
        .map(|placement| placement_rect(workspace, placement))
        .collect()
}

/// Phase 3b-2 render-cache conversions between the gui rect and the pure
/// cached form (`crate::live_update::CachedRect` stays free of GPUI types,
/// so the conversions live here, next to [`PlacementRect`]).
impl CachedRect {
    /// The cached form of a placement rect.
    pub fn from_rect(rect: &PlacementRect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            label: rect.label.clone(),
            resolved: rect.resolved,
        }
    }

    /// Back to the render-path rect; `id` is the placement id (the label
    /// already carries it, the id field itself is not cached).
    pub fn to_rect(&self, id: &str) -> PlacementRect {
        PlacementRect {
            id: id.to_string(),
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
            label: self.label.clone(),
            resolved: self.resolved,
        }
    }
}

/// The theme a placement renders with: the frame's theme name always, the
/// placement's mode override when present, else the frame's mode.
pub fn effective_theme_ref(placement: &Placement, frame: &crate::Frame) -> ThemeRef {
    ThemeRef {
        name: frame.theme.name.clone(),
        mode: placement
            .mode
            .clone()
            .unwrap_or_else(|| frame.theme.mode.clone()),
    }
}

/// The effective viewport of a placement: the placement's own `viewport`
/// override when present, else the referenced frame's viewport. Shared with
/// the wave-8 evaluation foundation (`super::eval`), which needs the same
/// rule to size the frame it evaluates.
pub fn effective_viewport(placement: &Placement, frame: &crate::Frame) -> crate::Viewport {
    placement
        .viewport
        .clone()
        .unwrap_or_else(|| frame.viewport.clone())
}

/// Placements bounding box `(min_x, min_y, max_x, max_y)` in board
/// coordinates. Empty input yields `(0, 0, 0, 0)`. Negative placement
/// coordinates are honored: the box can start left of or above the board
/// origin.
pub fn placements_bbox(rects: &[PlacementRect]) -> (f32, f32, f32, f32) {
    if rects.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for rect in rects {
        min_x = min_x.min(rect.x);
        min_y = min_y.min(rect.y);
        max_x = max_x.max(rect.x + rect.w);
        max_y = max_y.max(rect.y + rect.h);
    }
    (min_x, min_y, max_x, max_y)
}

/// Virtual scroll content of a board canvas (wave B'): the placements
/// bounding box expanded by a dynamic margin of one viewport per side, so
/// any placement can be scrolled completely out of view at any zoom.
///
/// All values are in unscaled board pixels. `viewport_w`/`viewport_h` are
/// the scroll container's visible size in screen pixels and `scale` is the
/// current zoom; the margin in board pixels is `viewport / scale`, so the
/// margin is constant in screen pixels and is recalculated on zoom and
/// resize. A non-positive `scale` is treated as 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualBounds {
    /// Board-space x of the virtual content's left edge.
    pub origin_x: f32,
    /// Board-space y of the virtual content's top edge.
    pub origin_y: f32,
    /// Virtual content width in board pixels.
    pub width: f32,
    /// Virtual content height in board pixels.
    pub height: f32,
}

/// Board-space coordinate of the virtual content's top-left corner in
/// the normal case. CONSTANT on purpose: the origin must not derive
/// from the placements bbox, or moving the extremal placement shifts
/// the whole world on screen (the dragged frame stays pinned while the
/// board slides — the reported drag-to-move defect). The magnitude
/// bounds the pannable empty space to ~100k board px per side —
/// effectively infinite for editing — while keeping f32 screen
/// coordinates exact (sub-pixel precision at 200k).
pub const VIRTUAL_ORIGIN: f32 = -100_000.0;

/// Compute the [`VirtualBounds`] for `rects` given the visible viewport
/// size and the zoom `scale`.
///
/// Stable-origin infinite canvas: the origin is the constant
/// [`VIRTUAL_ORIGIN`] unless a placement lies beyond it (then it grows
/// left/up just enough to keep one viewport of margin around the bbox),
/// and the extent always covers the bbox plus one viewport of margin —
/// at least the fixed 2·|VIRTUAL_ORIGIN| square. In the normal case
/// (placements within ±100k board px) both are constant, so placement
/// moves and drag/resize previews never shift the world on screen and
/// the pan range never shrinks (no clamp-induced jumps).
pub fn virtual_content_bounds(
    rects: &[PlacementRect],
    viewport_w: f32,
    viewport_h: f32,
    scale: f32,
) -> VirtualBounds {
    virtual_content_bounds_for_bbox(placements_bbox(rects), viewport_w, viewport_h, scale)
}

/// [`virtual_content_bounds`] for an already-computed placements bbox —
/// the form the OwnerHitbox prepaint uses, where only the bbox is
/// captured from render.
pub(crate) fn virtual_content_bounds_for_bbox(
    bbox: (f32, f32, f32, f32),
    viewport_w: f32,
    viewport_h: f32,
    scale: f32,
) -> VirtualBounds {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (min_x, min_y, max_x, max_y) = bbox;
    let margin_x = viewport_w.max(0.0) / scale;
    let margin_y = viewport_h.max(0.0) / scale;
    let origin_x = VIRTUAL_ORIGIN.min(min_x - margin_x);
    let origin_y = VIRTUAL_ORIGIN.min(min_y - margin_y);
    let min_extent = 2.0 * VIRTUAL_ORIGIN.abs();
    VirtualBounds {
        origin_x,
        origin_y,
        width: (max_x + margin_x - origin_x).max(min_extent).max(1.0),
        height: (max_y + margin_y - origin_y).max(min_extent).max(1.0),
    }
}

/// Scroll offset that puts the placements bbox top-left at the viewport
/// top-left under the stable-origin scheme — the "home" view: the
/// initial offset on board open, the ZoomFit offset, and the floating
/// reset-view button target. `bounds` must be the virtual bounds the
/// render computes for the same rects and scale.
pub fn home_offset(rects: &[PlacementRect], bounds: &VirtualBounds, scale: f32) -> (f32, f32) {
    home_offset_for_bbox(placements_bbox(rects), bounds, scale)
}

/// [`home_offset`] for an already-computed placements bbox.
pub(crate) fn home_offset_for_bbox(
    bbox: (f32, f32, f32, f32),
    bounds: &VirtualBounds,
    scale: f32,
) -> (f32, f32) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (min_x, min_y, _, _) = bbox;
    (
        -((min_x - bounds.origin_x) * scale),
        -((min_y - bounds.origin_y) * scale),
    )
}

/// Screen-px padding between the placements bbox's left edge and the
/// viewport's left edge in the home-view fallback (content too large to
/// fit even at [`super::viewport::MIN_SCALE`]). Real application-window
/// pixels, independent of the zoom scale.
pub const HOME_PADDING: f32 = 48.0;

/// Home view for a board: `(scale, offset_x, offset_y)` — the initial
/// view on first display and the floating reset-view button target.
///
/// The initial zoom always tries to show every placement: the fit scale
/// discounts [`HOME_PADDING`] on every side (the padding is achieved via
/// zoom, so the content never touches the canvas edges while zoom-out
/// range remains) and is used when achievable within the zoom limits,
/// capped at [`super::viewport::DEFAULT_SCALE`] (home never zooms in past
/// 100%). The bbox sits with its left edge at the padding and is
/// vertically centered whenever there is space. When the content is too
/// large to fit even at [`super::viewport::MIN_SCALE`], the scale clamps
/// to MIN_SCALE with the same left-padding and vertical centering, so the
/// user lands on readable content instead of empty canvas.
pub fn home_view(rects: &[PlacementRect], viewport_w: f32, viewport_h: f32) -> (f32, f32, f32) {
    home_view_for_bbox(placements_bbox(rects), viewport_w, viewport_h)
}

/// [`home_view`] for an already-computed placements bbox — the form the
/// OwnerHitbox prepaint uses, where only the bbox is captured from
/// render and the viewport size is the resolved bounds.
pub(crate) fn home_view_for_bbox(
    bbox: (f32, f32, f32, f32),
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32, f32) {
    let (min_x, min_y, max_x, max_y) = bbox;
    let bbox_w = (max_x - min_x).max(1.0);
    let bbox_h = (max_y - min_y).max(1.0);
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    // The padding is achieved via zoom: the fit discounts the padding on
    // every side, so the content never touches the canvas edges while
    // zoom-out range remains.
    let avail_w = (vw - 2.0 * HOME_PADDING).max(1.0);
    let avail_h = (vh - 2.0 * HOME_PADDING).max(1.0);
    let fit = (avail_w / bbox_w).min(avail_h / bbox_h);
    let scale = if fit >= super::viewport::MIN_SCALE {
        fit.min(super::viewport::DEFAULT_SCALE)
    } else {
        super::viewport::MIN_SCALE
    };
    let bounds = virtual_content_bounds_for_bbox(bbox, vw, vh, scale);
    // Left edge at the padding; vertically centered whenever there is
    // space — the centering degenerates to padded-top exactly when the
    // content fills the available height (scale <= fit guarantees the
    // content never overflows the available area in the fit case).
    let ox = HOME_PADDING - (min_x - bounds.origin_x) * scale;
    let oy = vh / 2.0 - ((min_y + max_y) / 2.0 - bounds.origin_y) * scale;
    (scale, ox, oy)
}

/// Visible board region used for placement culling.
///
/// Coordinates are shifted, unscaled logical board pixels: the same space
/// as the `shifted_rects` passed to the custom canvas. The scroll offset and
/// viewport size are screen pixels; `scale` converts both into logical
/// pixels. A non-positive `scale` is treated as 1, matching
/// [`virtual_content_bounds`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlacementViewport {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl PlacementViewport {
    /// Construct the visible region from a scroll offset and viewport size.
    pub(crate) fn from_scroll_offset(
        offset_x: f32,
        offset_y: f32,
        viewport_w: f32,
        viewport_h: f32,
        scale: f32,
    ) -> Self {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        Self {
            x: -offset_x / scale,
            y: -offset_y / scale,
            w: viewport_w.max(0.0) / scale,
            h: viewport_h.max(0.0) / scale,
        }
    }

    /// Return whether `rect` overlaps this viewport with positive area.
    /// Rectangles that only touch at an edge, and empty rectangles or
    /// viewports, do not intersect.
    pub(crate) fn intersects(&self, rect: &PlacementRect) -> bool {
        self.w > 0.0
            && self.h > 0.0
            && rect.w > 0.0
            && rect.h > 0.0
            && self.x < rect.x + rect.w
            && rect.x < self.x + self.w
            && self.y < rect.y + rect.h
            && rect.y < self.y + self.h
    }

    /// Return whether `rect` overlaps this viewport expanded by one SCREEN
    /// pixel of logical space on all sides (issue #59). The placement
    /// outline is a 1-screen-px hairline, so a resolved placement whose
    /// rect sits just outside the viewport still paints its outline at the
    /// viewport edge and must NOT be culled; only a rect more than one
    /// screen px outside is truly invisible. `scale` converts the 1 screen
    /// px into logical px (a non-positive scale is treated as 1, matching
    /// [`PlacementViewport::from_scroll_offset`]). This is a narrow
    /// hairline allowance, not a broad viewport margin.
    pub(crate) fn intersects_with_hairline(&self, rect: &PlacementRect, scale: f32) -> bool {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let margin = 1.0 / scale;
        let expanded = Self {
            x: self.x - margin,
            y: self.y - margin,
            w: self.w + 2.0 * margin,
            h: self.h + 2.0 * margin,
        };
        expanded.intersects(rect)
    }
}

/// Resolve a color token (`$group.name`) to a gpui color. The token must
/// resolve to a hex string `#RRGGBB` or `#RRGGBBAA`; any other value shape,
/// a parse failure, or a resolution error yields `None` — never a panic.
/// Callers fall back to fixed neutral colors.
pub fn resolve_color(themes: &ThemeSet, theme_ref: &ThemeRef, token: &str) -> Option<Rgba> {
    let value = themes.resolve_token(theme_ref, token).ok()?;
    let IrValue::Str(text) = value else {
        return None;
    };
    parse_hex_color(&text)
}

/// Parse `#RRGGBB` / `#RRGGBBAA` into a gpui color. Shared with the
/// wave-8 presentation foundation (`super::presentation`), which resolves
/// the same IR hex color values.
pub(crate) fn parse_hex_color(text: &str) -> Option<Rgba> {
    let hex = text.strip_prefix('#')?;
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok().map(rgb),
        8 => u32::from_str_radix(hex, 16).ok().map(rgba),
        _ => None,
    }
}

/// The resolved `$color.surface` fill of a placement, through its effective
/// theme ref; `None` when the frame is missing or the token does not
/// resolve to a hex color. The caller falls back to the editor-owned
/// [`SURFACE_FILL_FALLBACK`]. The resolution depends only on the IR theme
/// set — never on the system appearance.
pub(crate) fn surface_fill(project: &LoadedProject, placement: &Placement) -> Option<Rgba> {
    let frame = project
        .workspace
        .frames
        .iter()
        .find(|(path, _)| path == &placement.frame)
        .map(|(_, frame)| frame)?;
    resolve_color(
        &project.themes,
        &effective_theme_ref(placement, frame),
        "$color.surface",
    )
}

/// The editor chrome treatment of one placement rectangle.
///
/// Pure: everything derives from the app theme's semantic tokens (`colors`)
/// and the rectangle's actual IR surface `fill` — never from the system
/// appearance directly. The label is drawn on an opaque chip using the
/// `background`/`foreground` pair, so label text keeps at least
/// [`MIN_LABEL_CONTRAST`] against its immediate background over any IR fill.
/// The border picks the semantic token with the highest contrast against the
/// actual IR fill; an unresolved rectangle prefers the `destructive` token
/// when it reaches [`MIN_CHROME_CONTRAST`] against the fill, and its label
/// text uses `destructive` when that reaches [`MIN_LABEL_CONTRAST`] against
/// the chip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacementChrome {
    /// Rectangle border color.
    pub border: Hsla,
    /// Label text color (painted on the chip).
    pub label_text: Hsla,
    /// Opaque label chip background.
    pub label_chip: Hsla,
}

/// The chrome treatment of `rect` over its actual IR surface `fill` (the
/// resolved surface color, or [`SURFACE_FILL_FALLBACK`]).
pub fn placement_chrome(rect: &PlacementRect, fill: Rgba, colors: &ColorTokens) -> PlacementChrome {
    let destructive: Rgba = colors.destructive.into();
    let chip = colors.background;
    let chip_rgba: Rgba = chip.into();
    let border = if !rect.resolved && contrast_ratio(destructive, fill) >= MIN_CHROME_CONTRAST {
        colors.destructive
    } else {
        contrast_pick(fill, colors)
    };
    let label_text =
        if !rect.resolved && contrast_ratio(destructive, chip_rgba) >= MIN_LABEL_CONTRAST {
            colors.destructive
        } else {
            colors.foreground
        };
    PlacementChrome {
        border,
        label_text,
        label_chip: chip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoardMeta, ParentRef, Position, load_project};
    use std::path::Path;

    fn example_project(name: &str) -> LoadedProject {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name);
        let workspace = load_project(&dir).expect("load example project");
        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
        LoadedProject {
            workspace,
            themes,
            source_dir: Some(dir),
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

    fn assert_rect(rect: &PlacementRect, id: &str, x: f32, y: f32, w: f32, h: f32) {
        assert_eq!(rect.id, id);
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (x, y, w, h));
        assert!(rect.resolved, "rect {id} should be resolved");
    }

    fn geometry_rect(x: f32, y: f32, w: f32, h: f32) -> PlacementRect {
        PlacementRect {
            id: "geometry".into(),
            x,
            y,
            w,
            h,
            label: String::new(),
            resolved: true,
        }
    }

    #[test]
    fn hello_board_rects_match_the_fixtures() {
        let project = example_project("hello_tabs_proto");
        let rects = placement_rects(&project.workspace, board_of(&project, "hello.board.json"));
        assert_eq!(rects.len(), 2);
        assert_rect(&rects[0], "hello-mobile", 0.0, 0.0, 390.0, 844.0);
        assert_rect(&rects[1], "hello-watch", 450.0, 0.0, 396.0, 484.0);
    }

    #[test]
    fn list_board_rects_match_the_fixtures() {
        let project = example_project("hello_tabs_proto");
        let rects = placement_rects(&project.workspace, board_of(&project, "list.board.json"));
        assert_eq!(rects.len(), 2);
        assert_rect(&rects[0], "list-mobile", 0.0, 0.0, 390.0, 844.0);
        assert_rect(&rects[1], "list-watch", 450.0, 0.0, 396.0, 484.0);
    }

    #[test]
    fn catalog_board_rects_match_the_fixtures() {
        let project = example_project("component_catalog_proto");
        let rects = placement_rects(&project.workspace, board_of(&project, "catalog.board.json"));
        assert_eq!(rects.len(), 2);
        assert_rect(&rects[0], "catalog-desktop", 0.0, 0.0, 1440.0, 900.0);
        // The dark mode override re-renders the SAME frame (never a copy) at
        // 1440 + 64px to the right, snapped to the 8px grid (1504 = 188 * 8).
        assert_rect(&rects[1], "catalog-dark", 1504.0, 0.0, 1440.0, 900.0);
    }

    #[test]
    fn placement_rect_labels_follow_the_documented_format() {
        let project = example_project("hello_tabs_proto");
        let rects = placement_rects(&project.workspace, board_of(&project, "hello.board.json"));
        assert_eq!(rects[0].label, "hello-mobile · Hello · 390x844");
        assert_eq!(rects[1].label, "hello-watch · Hello · 396x484");
    }

    #[test]
    fn frame_title_uses_the_meta_title_and_falls_back_to_the_frame_id() {
        // Issue #41: the title overlay text is the frame meta title; an
        // absent title falls back to the frame id — the same rule the
        // placement label has always used.
        let project = example_project("hello_tabs_proto");
        let (_, frame) = project
            .workspace
            .frames
            .iter()
            .find(|(path, _)| path == "hello.frame.json")
            .unwrap();
        assert_eq!(frame_title(frame), "Hello");
        let mut untitled = frame.clone();
        untitled.title = None;
        assert_eq!(frame_title(&untitled), "hello");
    }

    #[test]
    fn placement_rect_recompute_after_a_live_rename_carries_the_new_title() {
        // Issue #41 live path, geometry level: a frame rename arrives via
        // live query, `live_update::apply_change` replaces the workspace
        // frame and invalidates the cached geometry (proven by
        // live_update's frame-event test); the next render recomputes the
        // rect against the updated workspace, so the label — and the
        // title overlay built from the same frame — carry the new title.
        let mut project = example_project("hello_tabs_proto");
        let board = board_of(&project, "hello.board.json").clone();
        let before = placement_rects(&project.workspace, &board);
        assert_eq!(before[0].label, "hello-mobile · Hello · 390x844");
        // Simulate the live-rename application: the workspace frame is
        // replaced (position and viewport unchanged, so the geometry
        // itself is stable across the rename).
        project
            .workspace
            .frames
            .iter_mut()
            .find(|(path, _)| path == "hello.frame.json")
            .map(|(_, frame)| frame)
            .unwrap()
            .title = Some("Hello v2".to_string());
        let after = placement_rects(&project.workspace, &board);
        assert_eq!(after[0].label, "hello-mobile · Hello v2 · 390x844");
        assert_eq!(after[1].label, "hello-watch · Hello v2 · 396x484");
        assert_eq!(
            (after[0].x, after[0].y, after[0].w, after[0].h),
            (before[0].x, before[0].y, before[0].w, before[0].h)
        );
    }

    #[test]
    fn effective_theme_ref_takes_mode_from_the_placement_override() {
        let project = example_project("hello_tabs_proto");
        let (_, frame) = project
            .workspace
            .frames
            .iter()
            .find(|(path, _)| path == "hello.frame.json")
            .unwrap();
        let placement = Placement {
            id: "p".into(),
            frame: "hello.frame.json".into(),
            position: Position { x: 0, y: 0 },
            viewport: None,
            mode: Some("dark".into()),
            state: None,
        };
        let theme_ref = effective_theme_ref(&placement, frame);
        assert_eq!(theme_ref.name, "brand");
        assert_eq!(theme_ref.mode, "dark");

        // Without an override the frame's mode applies; the name always
        // comes from the frame.
        let placement = Placement {
            mode: None,
            ..placement
        };
        let theme_ref = effective_theme_ref(&placement, frame);
        assert_eq!(theme_ref.name, "brand");
        assert_eq!(theme_ref.mode, "light");
    }

    #[test]
    fn resolve_color_parses_hex_tokens_and_degrades_gracefully() {
        let project = example_project("hello_tabs_proto");
        let theme_ref = ThemeRef {
            name: "brand".into(),
            mode: "light".into(),
        };
        assert_eq!(
            resolve_color(&project.themes, &theme_ref, "$color.canvas"),
            Some(rgb(0xf0f0f2))
        );
        assert_eq!(
            resolve_color(&project.themes, &theme_ref, "$color.surface"),
            Some(rgb(0xffffff))
        );
        // Unknown token: resolution error -> None, no panic.
        assert_eq!(
            resolve_color(&project.themes, &theme_ref, "$color.nonexistent"),
            None
        );
        // Non-hex string value ("8px") -> None.
        assert_eq!(resolve_color(&project.themes, &theme_ref, "$space.2"), None);
        // Unknown theme: resolution error -> None, no panic.
        let unknown = ThemeRef {
            name: "nope".into(),
            mode: "light".into(),
        };
        assert_eq!(
            resolve_color(&project.themes, &unknown, "$color.canvas"),
            None
        );
    }

    #[test]
    fn parse_hex_color_accepts_rgb_and_rgba_and_rejects_the_rest() {
        assert_eq!(parse_hex_color("#f0f0f2"), Some(rgb(0xf0f0f2)));
        assert_eq!(parse_hex_color("#11223344"), Some(rgba(0x11223344)));
        assert_eq!(parse_hex_color("f0f0f2"), None);
        assert_eq!(parse_hex_color("#12345"), None);
        assert_eq!(parse_hex_color("#gggggg"), None);
        assert_eq!(parse_hex_color("red"), None);
    }

    #[test]
    fn placements_bbox_honors_negative_coordinates_and_empty_input() {
        let rects = vec![
            PlacementRect {
                id: "a".into(),
                x: -100.0,
                y: 50.0,
                w: 200.0,
                h: 100.0,
                label: String::new(),
                resolved: true,
            },
            PlacementRect {
                id: "b".into(),
                x: 450.0,
                y: 0.0,
                w: 396.0,
                h: 484.0,
                label: String::new(),
                resolved: true,
            },
        ];
        assert_eq!(placements_bbox(&rects), (-100.0, 0.0, 846.0, 484.0));
        assert_eq!(placements_bbox(&[]), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn placement_viewport_converts_scroll_and_scale_into_shifted_logical_space() {
        let scaled = PlacementViewport::from_scroll_offset(-200.0, -100.0, 800.0, 600.0, 2.0);
        assert_eq!(
            scaled,
            PlacementViewport {
                x: 100.0,
                y: 50.0,
                w: 400.0,
                h: 300.0,
            }
        );

        let unit = PlacementViewport::from_scroll_offset(-200.0, -100.0, 800.0, 600.0, 1.0);
        assert_eq!(
            unit,
            PlacementViewport {
                x: 200.0,
                y: 100.0,
                w: 800.0,
                h: 600.0,
            }
        );
        // Match virtual_content_bounds: a non-positive scale means 1.
        assert_eq!(
            PlacementViewport::from_scroll_offset(-200.0, -100.0, 800.0, 600.0, 0.0),
            unit
        );
        assert_eq!(
            PlacementViewport::from_scroll_offset(-200.0, -100.0, 800.0, 600.0, -2.0),
            unit
        );
    }

    #[test]
    fn placement_viewport_intersection_honors_overlap_and_edges() {
        let viewport = PlacementViewport::from_scroll_offset(0.0, 0.0, 100.0, 80.0, 1.0);
        assert!(viewport.intersects(&geometry_rect(10.0, 10.0, 20.0, 20.0)));
        assert!(viewport.intersects(&geometry_rect(-10.0, -10.0, 20.0, 20.0)));
        assert!(viewport.intersects(&geometry_rect(90.0, 70.0, 20.0, 20.0)));
        assert!(!viewport.intersects(&geometry_rect(101.0, 0.0, 10.0, 10.0)));
        // Touching any edge has no positive-area intersection.
        assert!(!viewport.intersects(&geometry_rect(100.0, 0.0, 10.0, 10.0)));
        assert!(!viewport.intersects(&geometry_rect(-10.0, 0.0, 10.0, 10.0)));
        assert!(!viewport.intersects(&geometry_rect(0.0, 80.0, 10.0, 10.0)));
        assert!(!viewport.intersects(&geometry_rect(0.0, -10.0, 10.0, 10.0)));
    }

    #[test]
    fn placement_viewport_rejects_empty_and_zero_sized_geometry() {
        let viewport = PlacementViewport::from_scroll_offset(0.0, 0.0, 100.0, 100.0, 1.0);
        assert!(!viewport.intersects(&geometry_rect(0.0, 0.0, 0.0, 10.0)));
        assert!(!viewport.intersects(&geometry_rect(0.0, 0.0, 10.0, 0.0)));
        assert!(!viewport.intersects(&geometry_rect(0.0, 0.0, -10.0, 10.0)));
        assert!(!viewport.intersects(&geometry_rect(0.0, 0.0, 10.0, -10.0)));

        let zero = PlacementViewport::from_scroll_offset(0.0, 0.0, 0.0, 0.0, 1.0);
        assert!(!zero.intersects(&geometry_rect(0.0, 0.0, 10.0, 10.0)));
        let negative = PlacementViewport::from_scroll_offset(0.0, 0.0, -100.0, -100.0, 1.0);
        assert_eq!((negative.w, negative.h), (0.0, 0.0));
        assert!(!negative.intersects(&geometry_rect(0.0, 0.0, 10.0, 10.0)));
    }

    #[test]
    fn placement_viewport_hairline_keeps_a_rect_one_screen_px_outside() {
        // Scale 1: the hairline allowance is 1 logical px on every side.
        let viewport = PlacementViewport::from_scroll_offset(0.0, 0.0, 100.0, 100.0, 1.0);
        // Fully inside: both tests agree.
        assert!(viewport.intersects(&geometry_rect(10.0, 10.0, 20.0, 20.0)));
        assert!(viewport.intersects_with_hairline(&geometry_rect(10.0, 10.0, 20.0, 20.0), 1.0));
        // 0.5 logical px beyond the right edge: plain test culls it, the
        // hairline test keeps it (its 1px outline still shows at the edge).
        let just_outside = geometry_rect(100.5, 0.0, 10.0, 10.0);
        assert!(!viewport.intersects(&just_outside));
        assert!(viewport.intersects_with_hairline(&just_outside, 1.0));
        // Same on the left edge (rect right edge 0.5 px left of the viewport).
        let just_left = geometry_rect(-10.5, 0.0, 10.0, 10.0);
        assert!(!viewport.intersects(&just_left));
        assert!(viewport.intersects_with_hairline(&just_left, 1.0));
        // Exactly 1 logical px outside only touches the expanded edge (no
        // positive-area overlap), so it is culled; further out is culled too.
        assert!(!viewport.intersects_with_hairline(&geometry_rect(101.0, 0.0, 10.0, 10.0), 1.0));
        assert!(!viewport.intersects_with_hairline(&geometry_rect(101.5, 0.0, 10.0, 10.0), 1.0));
        assert!(!viewport.intersects_with_hairline(&geometry_rect(-11.0, 0.0, 10.0, 10.0), 1.0));
        assert!(!viewport.intersects_with_hairline(&geometry_rect(0.0, 101.5, 10.0, 10.0), 1.0));
    }

    #[test]
    fn placement_viewport_hairline_allowance_scales_with_zoom() {
        // Scale 2: a 100x100 SCREEN viewport is 50x50 logical px, and the
        // 1-screen-px hairline is 0.5 logical px (half the scale-1 allowance).
        let viewport = PlacementViewport::from_scroll_offset(0.0, 0.0, 100.0, 100.0, 2.0);
        assert_eq!((viewport.w, viewport.h), (50.0, 50.0));
        // 0.4 logical px beyond the right edge (< 0.5 allowance): kept.
        assert!(!viewport.intersects(&geometry_rect(50.4, 0.0, 10.0, 10.0)));
        assert!(viewport.intersects_with_hairline(&geometry_rect(50.4, 0.0, 10.0, 10.0), 2.0));
        // 0.6 logical px beyond (> 0.5 allowance): culled.
        assert!(!viewport.intersects_with_hairline(&geometry_rect(50.6, 0.0, 10.0, 10.0), 2.0));
        // A non-positive scale is treated as 1 for BOTH the viewport and the
        // hairline allowance, matching from_scroll_offset.
        let unit = PlacementViewport::from_scroll_offset(0.0, 0.0, 100.0, 100.0, 0.0);
        assert_eq!((unit.w, unit.h), (100.0, 100.0));
        assert!(unit.intersects_with_hairline(&geometry_rect(100.5, 0.0, 10.0, 10.0), 0.0));
        assert!(!unit.intersects_with_hairline(&geometry_rect(101.5, 0.0, 10.0, 10.0), 0.0));
    }

    #[test]
    fn virtual_content_bounds_expand_the_bbox_by_one_viewport_per_side() {
        let rects = vec![PlacementRect {
            id: "a".into(),
            x: 450.0,
            y: 0.0,
            w: 396.0,
            h: 484.0,
            label: String::new(),
            resolved: true,
        }];
        // Stable-origin infinite canvas: the origin is the constant
        // VIRTUAL_ORIGIN and the extent is the fixed 2*|origin| square
        // (the bbox sits deep inside it), independent of scale.
        let vb = virtual_content_bounds(&rects, 800.0, 600.0, 1.0);
        assert_eq!(vb.origin_x, VIRTUAL_ORIGIN);
        assert_eq!(vb.origin_y, VIRTUAL_ORIGIN);
        assert_eq!(vb.width, 2.0 * VIRTUAL_ORIGIN.abs());
        assert_eq!(vb.height, 2.0 * VIRTUAL_ORIGIN.abs());
        let vb2 = virtual_content_bounds(&rects, 800.0, 600.0, 2.0);
        assert_eq!(vb2.origin_x, VIRTUAL_ORIGIN);
        assert_eq!(vb2.width, 2.0 * VIRTUAL_ORIGIN.abs());
        assert_eq!(vb2.height, 2.0 * VIRTUAL_ORIGIN.abs());
        // The bbox keeps one viewport of margin inside the extent on
        // every side (the pan range never clips the placements).
        assert!(vb.origin_x <= 450.0 - 800.0);
        assert!(vb.origin_y <= 0.0 - 600.0);
        assert!(vb.origin_x + vb.width >= 450.0 + 396.0 + 800.0);
        assert!(vb.origin_y + vb.height >= 0.0 + 484.0 + 600.0);
        // Empty board: the same fixed infinite square.
        let empty = virtual_content_bounds(&[], 800.0, 600.0, 1.0);
        assert_eq!(empty.width, 2.0 * VIRTUAL_ORIGIN.abs());
        assert_eq!(empty.height, 2.0 * VIRTUAL_ORIGIN.abs());
        assert_eq!(empty.origin_x, VIRTUAL_ORIGIN);
        assert_eq!(empty.origin_y, VIRTUAL_ORIGIN);
        // A placement beyond the constant origin grows the origin
        // left/up just enough to keep one viewport of margin.
        let far = vec![PlacementRect {
            id: "far".into(),
            x: VIRTUAL_ORIGIN - 5000.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
            label: String::new(),
            resolved: true,
        }];
        let vb_far = virtual_content_bounds(&far, 800.0, 600.0, 1.0);
        assert_eq!(vb_far.origin_x, VIRTUAL_ORIGIN - 5000.0 - 800.0);
        assert_eq!(vb_far.origin_y, VIRTUAL_ORIGIN);
    }

    #[test]
    fn virtual_content_origin_is_stable_under_placement_moves() {
        // The drag-to-move defect: an origin derived from the bbox min
        // tracks the extremal placement, pinning the dragged frame on
        // screen while the board slides. The stable origin must not
        // move when placements move within the infinite square.
        let moved = |x: f32| {
            vec![PlacementRect {
                id: "a".into(),
                x,
                y: 0.0,
                w: 396.0,
                h: 484.0,
                label: String::new(),
                resolved: true,
            }]
        };
        let before = virtual_content_bounds(&moved(450.0), 800.0, 600.0, 1.0);
        let after = virtual_content_bounds(&moved(-5000.0), 800.0, 600.0, 1.0);
        assert_eq!(
            before.origin_x, after.origin_x,
            "origin must not track the bbox"
        );
        assert_eq!(before.origin_y, after.origin_y);
        assert_eq!(before.width, after.width, "extent must not shrink");
        assert_eq!(before.height, after.height);
    }

    #[test]
    fn home_offset_puts_the_bbox_top_left_at_the_viewport_top_left() {
        let rects = vec![
            PlacementRect {
                id: "a".into(),
                x: 450.0,
                y: 120.0,
                w: 396.0,
                h: 484.0,
                label: String::new(),
                resolved: true,
            },
            PlacementRect {
                id: "b".into(),
                x: 0.0,
                y: 0.0,
                w: 390.0,
                h: 844.0,
                label: String::new(),
                resolved: true,
            },
        ];
        let (vw, vh, scale) = (800.0, 600.0, 2.0);
        let vb = virtual_content_bounds(&rects, vw, vh, scale);
        let (ox, oy) = home_offset(&rects, &vb, scale);
        // Screen position of the bbox top-left under the home offset:
        // content * scale + offset == 0 on both axes.
        let (min_x, min_y, _, _) = placements_bbox(&rects);
        let content_x = (min_x - vb.origin_x) * scale;
        let content_y = (min_y - vb.origin_y) * scale;
        assert!(
            (content_x + ox).abs() < 0.01,
            "bbox left at screen 0: {content_x} + {ox}"
        );
        assert!(
            (content_y + oy).abs() < 0.01,
            "bbox top at screen 0: {content_y} + {oy}"
        );
        // The home offset stays inside GPUI's clamp range [-max, 0].
        assert!(ox <= 0.0 && oy <= 0.0);
        assert!(ox >= -(vb.width * scale - vw));
        assert!(oy >= -(vb.height * scale - vh));
    }

    fn home_test_rects() -> Vec<PlacementRect> {
        vec![
            PlacementRect {
                id: "a".into(),
                x: 450.0,
                y: 120.0,
                w: 396.0,
                h: 484.0,
                label: String::new(),
                resolved: true,
            },
            PlacementRect {
                id: "b".into(),
                x: 0.0,
                y: 0.0,
                w: 390.0,
                h: 844.0,
                label: String::new(),
                resolved: true,
            },
        ]
    }

    #[test]
    fn home_view_fits_oversized_content_and_caps_at_100_percent() {
        let rects = home_test_rects();
        // bbox 846x844. Viewport 500x400: the fit discounts the padding
        // on every side — fit = min((500-96)/846, (400-96)/844) = 0.360 —
        // achievable, so the home scale is the fit (below the 100% cap)
        // and every placement sits inside the padded area.
        let (vw, vh) = (500.0f32, 400.0f32);
        let (scale, ox, oy) = home_view(&rects, vw, vh);
        let expected_fit =
            ((vw - 2.0 * HOME_PADDING) / 846.0f32).min((vh - 2.0 * HOME_PADDING) / 844.0f32);
        assert!((scale - expected_fit).abs() < 0.001, "scale {scale}");
        let (min_x, min_y, max_x, max_y) = placements_bbox(&rects);
        let vb = virtual_content_bounds(&rects, vw, vh, scale);
        // Left edge at the padding, vertically centered (height-limited
        // here, so the centering degenerates to padded-top), and the bbox
        // max lands inside the padded area on both axes.
        let sx = |x: f32| (x - vb.origin_x) * scale + ox;
        let sy = |y: f32| (y - vb.origin_y) * scale + oy;
        assert!(
            (sx(min_x) - HOME_PADDING).abs() < 0.01,
            "bbox left at padding: {}",
            sx(min_x)
        );
        let center = (sy(min_y) + sy(max_y)) / 2.0;
        assert!(
            (center - vh / 2.0).abs() < 0.01,
            "bbox vertically centered: {center}"
        );
        assert!(sx(max_x) <= vw - HOME_PADDING + 0.01);
        assert!(sy(max_y) <= vh - HOME_PADDING + 0.01);
        // Viewport 2000x2000: fit > 1, capped at 100%.
        let (scale2, _, _) = home_view(&rects, 2000.0, 2000.0);
        assert_eq!(scale2, crate::canvas::viewport::DEFAULT_SCALE);

        // Viewport 500x2000: width-limited fit leaves vertical space, so
        // the bbox is vertically centered (not top-aligned).
        let (vw3, vh3) = (500.0f32, 2000.0f32);
        let (scale3, ox3, oy3) = home_view(&rects, vw3, vh3);
        let expected3 = ((vw3 - 2.0 * HOME_PADDING) / 846.0f32)
            .min((vh3 - 2.0 * HOME_PADDING) / 844.0f32)
            .min(1.0);
        assert!((scale3 - expected3).abs() < 0.001, "scale {scale3}");
        let vb3 = virtual_content_bounds(&rects, vw3, vh3, scale3);
        let sy3 = |y: f32| (y - vb3.origin_y) * scale3 + oy3;
        let center3 = (sy3(min_y) + sy3(max_y)) / 2.0;
        assert!(
            (center3 - vh3 / 2.0).abs() < 0.01,
            "bbox vertically centered when there is space: {center3}"
        );
        // Horizontal: left edge at the padding.
        let sx3 = |x: f32| (x - vb3.origin_x) * scale3 + ox3;
        assert!(
            (sx3(min_x) - HOME_PADDING).abs() < 0.01,
            "bbox left at padding: {}",
            sx3(min_x)
        );
    }

    #[test]
    fn home_view_falls_back_to_min_scale_left_padded_and_vertically_centered() {
        let rects = home_test_rects();
        // bbox 846x844 in a 60x40 viewport: the padded fit is far below
        // MIN_SCALE (0.1) — showing everything is impossible, so the
        // scale clamps to MIN_SCALE, the bbox's left edge sits at
        // HOME_PADDING from the viewport's left, and the bbox is
        // vertically centered.
        let (vw, vh) = (60.0f32, 40.0f32);
        let (scale, ox, oy) = home_view(&rects, vw, vh);
        assert_eq!(scale, crate::canvas::viewport::MIN_SCALE);
        let (min_x, min_y, max_x, max_y) = placements_bbox(&rects);
        let vb = virtual_content_bounds(&rects, vw, vh, scale);
        let sx = |x: f32| (x - vb.origin_x) * scale + ox;
        let sy = |y: f32| (y - vb.origin_y) * scale + oy;
        assert!(
            (sx(min_x) - HOME_PADDING).abs() < 0.01,
            "bbox left at padding: {}",
            sx(min_x)
        );
        let center_screen = (sy(min_y) + sy(max_y)) / 2.0;
        assert!(
            (center_screen - vh / 2.0).abs() < 0.01,
            "bbox vertically centered: {center_screen}"
        );
        // The fallback offset stays inside GPUI's clamp range [-max, 0].
        assert!(ox <= 0.0 && oy <= 0.0);
        assert!(ox >= -(vb.width * scale - vw));
        assert!(oy >= -(vb.height * scale - vh));
    }

    #[test]
    fn virtual_content_allows_scrolling_the_bbox_completely_out_of_view() {
        // D2: at the maximum scroll offset (GPUI clamps to
        // [-max_offset, 0]) the whole placements bbox is outside the
        // visible viewport, on both axes.
        let rects = vec![PlacementRect {
            id: "a".into(),
            x: 0.0,
            y: 0.0,
            w: 390.0,
            h: 844.0,
            label: String::new(),
            resolved: true,
        }];
        let (vw, vh, scale) = (800.0, 600.0, 1.0);
        let vb = virtual_content_bounds(&rects, vw, vh, scale);
        // Visible board-coordinate range at offset = -max_offset:
        // board = (screen - offset) / scale + origin.
        let max_offset_x = vb.width * scale - vw;
        let visible_min_x = max_offset_x / scale + vb.origin_x;
        assert!(
            visible_min_x >= 390.0,
            "bbox right edge 390 must be left of the visible range starting at {visible_min_x}"
        );
        let max_offset_y = vb.height * scale - vh;
        let visible_min_y = max_offset_y / scale + vb.origin_y;
        assert!(
            visible_min_y >= 844.0,
            "bbox bottom edge 844 must be above the visible range starting at {visible_min_y}"
        );
    }

    #[test]
    fn dangling_frame_reference_yields_an_unresolved_rect_without_panic() {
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
        let rects = placement_rects(&workspace, &workspace.boards[0].1);
        assert_eq!(rects.len(), 1);
        let rect = &rects[0];
        assert!(!rect.resolved);
        assert_eq!((rect.x, rect.y), (10.0, 20.0));
        assert_eq!((rect.w, rect.h), UNRESOLVED_DEFAULT_SIZE);
        assert_eq!(rect.label, "unresolved frame: frames/missing.frame.json");
    }

    #[test]
    fn editor_owned_surface_fill_fallback_matches_the_documented_value() {
        // Wave 5 pins the fallback as a named constant so the documented
        // editor-owned value cannot drift silently. The board canvas
        // background is app chrome (the semantic `background` token) and
        // has no fixed fallback anymore.
        assert_eq!(SURFACE_FILL_FALLBACK, rgb(0xffffff));
    }

    #[test]
    fn contrast_ratio_matches_wcag_reference_values() {
        // Black vs white is the WCAG maximum of 21:1.
        assert!((contrast_ratio(rgb(0x000000), rgb(0xffffff)) - 21.0).abs() < 0.01);
        // Identical colors contrast 1:1.
        assert!((contrast_ratio(rgb(0x808080), rgb(0x808080)) - 1.0).abs() < 0.01);
        // The well-known #767676-on-white pair is 4.54:1 (WCAG AA boundary).
        let ratio = contrast_ratio(rgb(0x767676), rgb(0xffffff));
        assert!((ratio - 4.54).abs() < 0.05, "expected ~4.54, got {ratio}");
    }

    #[test]
    fn label_chip_pair_meets_aa_in_both_app_palettes() {
        // The chip is the opaque `background`/`foreground` pair, so label
        // text contrast does not depend on the IR fill underneath.
        for colors in [ColorTokens::light(), ColorTokens::dark()] {
            let foreground: Rgba = colors.foreground.into();
            let background: Rgba = colors.background.into();
            let ratio = contrast_ratio(foreground, background);
            assert!(
                ratio >= MIN_LABEL_CONTRAST,
                "chip pair contrast {ratio} below {MIN_LABEL_CONTRAST}"
            );
        }
    }

    #[test]
    fn frame_title_muted_pair_meets_aa_in_both_app_palettes() {
        // Issue #41: the title overlay paints the semantic
        // `muted_foreground` token directly on the board canvas
        // background (the semantic `background` token) — both app-chrome
        // tokens, so the pairing is palette-controlled, never dependent
        // on the IR fill underneath. Pin that both default palettes keep
        // the small muted title text at WCAG AA contrast.
        for colors in [ColorTokens::light(), ColorTokens::dark()] {
            let muted: Rgba = colors.muted_foreground.into();
            let background: Rgba = colors.background.into();
            let ratio = contrast_ratio(muted, background);
            assert!(
                ratio >= MIN_LABEL_CONTRAST,
                "muted title contrast {ratio} below {MIN_LABEL_CONTRAST}"
            );
        }
    }

    #[test]
    fn placement_chrome_keeps_labels_and_borders_legible_over_ir_fills() {
        let resolved = PlacementRect {
            id: "p".into(),
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            label: String::new(),
            resolved: true,
        };
        let unresolved = PlacementRect {
            resolved: false,
            ..resolved.clone()
        };
        // Light, dark, mid-tone and the fixture canvas/surface fills.
        let fills = [
            rgb(0xffffff),
            rgb(0x000000),
            rgb(0x808080),
            rgb(0xf0f0f2),
            rgb(0x1a1a1a),
        ];
        for colors in [ColorTokens::light(), ColorTokens::dark()] {
            let destructive: Rgba = colors.destructive.into();
            let chip: Rgba = colors.background.into();
            for fill in fills {
                for rect in [&resolved, &unresolved] {
                    let chrome = placement_chrome(rect, fill, &colors);
                    let label_text: Rgba = chrome.label_text.into();
                    let border: Rgba = chrome.border.into();
                    // Label text keeps AA contrast against its opaque chip,
                    // whatever the IR fill underneath.
                    let label_ratio = contrast_ratio(label_text, chip);
                    assert!(
                        label_ratio >= MIN_LABEL_CONTRAST,
                        "label contrast {label_ratio} below {MIN_LABEL_CONTRAST} (fill {fill:?})"
                    );
                    // The border stays visible against the actual IR fill.
                    let border_ratio = contrast_ratio(border, fill);
                    assert!(
                        border_ratio >= MIN_CHROME_CONTRAST,
                        "border contrast {border_ratio} below {MIN_CHROME_CONTRAST} (fill {fill:?})"
                    );
                    if !rect.resolved {
                        // Unresolved prefers destructive exactly when it
                        // meets the contrast bar against the fill/chip.
                        let destructive_on_fill = contrast_ratio(destructive, fill);
                        if destructive_on_fill >= MIN_CHROME_CONTRAST {
                            assert_eq!(chrome.border, colors.destructive);
                        }
                        let destructive_on_chip = contrast_ratio(destructive, chip);
                        if destructive_on_chip >= MIN_LABEL_CONTRAST {
                            assert_eq!(chrome.label_text, colors.destructive);
                        } else {
                            assert_eq!(chrome.label_text, colors.foreground);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn ir_content_colors_depend_only_on_the_ir_theme_mode() {
        let project = example_project("hello_tabs_proto");
        // The brand theme declares light mode only. Resolving a content
        // token through the project default ref (light) yields the IR value;
        // resolving through a dark IR mode yields nothing — the IR mode, not
        // the app/system appearance, controls content colors.
        let light_ref = ThemeRef {
            name: "brand".into(),
            mode: "light".into(),
        };
        assert_eq!(
            resolve_color(&project.themes, &light_ref, "$color.canvas"),
            Some(rgb(0xf0f0f2))
        );
        let dark_ref = ThemeRef {
            name: "brand".into(),
            mode: "dark".into(),
        };
        assert_eq!(
            resolve_color(&project.themes, &dark_ref, "$color.canvas"),
            None
        );

        // A placement's surface fill resolves through the frame's theme ref.
        let hello = board_of(&project, "hello.board.json");
        let placement = &hello.frames[0];
        assert_eq!(surface_fill(&project, placement), Some(rgb(0xffffff)));
        // A dangling frame reference yields no fill (the caller uses the
        // documented editor-owned fallback).
        let dangling = Placement {
            frame: "frames/missing.frame.json".into(),
            ..placement.clone()
        };
        assert_eq!(surface_fill(&project, &dangling), None);
    }
}
