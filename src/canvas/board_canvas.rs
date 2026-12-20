//! Canvas MVP wave 3: the board canvas geometry. Wave 5 (see the module
//! root) makes the editor-owned chrome follow the system appearance through
//! GPUI Component semantic tokens while IR-derived content colors stay
//! controlled by the project IR theme/mode. Wave 6 adds the pure viewport
//! model (`super::viewport`) and the canvas renderer lives in
//! `super::CanvasView`, which owns the zoom scale, focus handle and scroll
//! handle.
//!
//! The pure core ([`placement_rects`], [`effective_theme_ref`],
//! [`placements_bbox`], [`virtual_content_bounds`], [`resolve_color`],
//! [`scale_rect`]) resolves placements
//! against the workspace without any display: a placement's effective
//! viewport is its own `viewport` override when present, else the referenced
//! frame's viewport; a dangling frame reference yields an unresolved rect
//! with a default size instead of a panic. [`scale_rect`] scales a rect's
//! position and size by the viewport zoom factor for rendering.
//!
//! Color ownership splits in two:
//!
//! - **Editor chrome colors** — the board canvas content background
//!   ([`board_background`]), the viewport surround, the grid lines, the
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
//!   content background and grid moved to semantic app chrome.
//!
//! Because IR fills are independent of the app theme, chrome drawn over them
//! is chosen **contrast-aware** ([`placement_chrome`], [`grid_color`]): the
//! label sits on an opaque semantic chip, borders and indicators pick the
//! semantic token with the highest contrast against the actual IR fill, and
//! the grid applies the named restrained [`GRID_ALPHA`] to a token that
//! contrasts with the actual (semantic) board background. Legibility does
//! not depend on the IR fill's lightness.
//!
//! Zoom scaling policy (wave 6): placement positions and sizes, content
//! bounds and grid cell spacing scale by the viewport scale. Label text and
//! chip padding keep the theme's font/rem size (constant screen size, legible
//! at 25%, 100% and 400%); 1px borders and grid lines stay 1px hairlines at
//! every zoom. The canvas renderer in `super::CanvasView` applies this.

use super::LoadedProject;
use super::frame_render;
use crate::{Board, IrValue, Placement, ThemeRef, ThemeSet, Workspace};
use gpui_kit::component::ColorTokens;
use gpui_kit::component::label::Label;
use gpui_kit::{
    AnyElement, Div, ElementId, Hsla, InteractiveElement, ParentElement, Rgba, Stateful, Styled,
    div, px, rgb, rgba,
};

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

/// Named restrained grid-line opacity (fraction of the semantic token's
/// alpha). Reference behavior: the wave-3 grid was 8% black
/// (`rgba(0x00000014)`); the grid stays that subtle in every app appearance
/// and over any board background.
pub const GRID_ALPHA: f32 = 0.08;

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

/// One rectangle per placement of `board`, in board order.
///
/// The frame is looked up by path equality in `workspace.frames`. A missing
/// frame yields an unresolved rect with a default size and an
/// `unresolved frame: {path}` label — never a panic.
pub fn placement_rects(workspace: &Workspace, board: &Board) -> Vec<PlacementRect> {
    board
        .frames
        .iter()
        .map(|placement| {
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
                    let frame_name = frame.title.clone().unwrap_or_else(|| frame.id.clone());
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
        })
        .collect()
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

/// Compute the [`VirtualBounds`] for `rects` given the visible viewport
/// size and the zoom `scale`.
pub fn virtual_content_bounds(
    rects: &[PlacementRect],
    viewport_w: f32,
    viewport_h: f32,
    scale: f32,
) -> VirtualBounds {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (min_x, min_y, max_x, max_y) = placements_bbox(rects);
    let margin_x = viewport_w.max(0.0) / scale;
    let margin_y = viewport_h.max(0.0) / scale;
    VirtualBounds {
        origin_x: min_x - margin_x,
        origin_y: min_y - margin_y,
        width: ((max_x - min_x) + 2.0 * margin_x).max(1.0),
        height: ((max_y - min_y) + 2.0 * margin_y).max(1.0),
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

/// The board canvas content background: editor-owned app chrome — the
/// semantic `background` token of the active app appearance (from
/// `cx.theme()`), so the canvas content follows the system appearance.
/// The IR no longer carries a board background; only placement and frame
/// fills remain IR-controlled.
pub(crate) fn board_background(colors: &ColorTokens) -> Hsla {
    colors.background
}

/// Screen positions of grid lines aligned to board-space multiples of
/// `cell`: lines sit at `offset + k * cell` for integer `k`, keeping only
/// positions in `(0, extent)` — a line exactly at 0 or at the far edge is
/// not drawn, which matches the historical behavior at offset 0.
/// `offset` is the screen position of board coordinate 0 inside the
/// content (the wave-B' virtual origin); `cell` and `extent` are in
/// screen pixels. Pure.
pub(crate) fn aligned_line_positions(offset: f32, cell: f32, extent: f32) -> Vec<f32> {
    if cell <= 0.0 || extent <= 0.0 {
        return Vec::new();
    }
    // First integer k with offset + k * cell > 0.
    let k_min = (-offset / cell).floor() as i64 + 1;
    let mut positions = Vec::new();
    let mut k = k_min;
    loop {
        let pos = offset + k as f32 * cell;
        if pos >= extent {
            break;
        }
        if pos > 0.0 {
            positions.push(pos);
        }
        k += 1;
    }
    positions
}

/// Grid line elements every `cell` px across a `width` x `height` content
/// area, aligned to board-space grid multiples: `offset_x`/`offset_y` are
/// the screen positions of board coordinate (0, 0) inside the content
/// (wave B' virtual origin). 1px hairlines at every zoom; `cell` is the
/// (already scaled) grid spacing in screen pixels.
pub(crate) fn grid_lines(
    cell: f32,
    width: f32,
    height: f32,
    color: Hsla,
    offset_x: f32,
    offset_y: f32,
) -> Vec<Div> {
    let mut lines = Vec::new();
    for x in aligned_line_positions(offset_x, cell, width) {
        lines.push(
            div()
                .absolute()
                .left(px(x))
                .top(px(0.0))
                .w(px(1.0))
                .h(px(height))
                .bg(color),
        );
    }
    for y in aligned_line_positions(offset_y, cell, height) {
        lines.push(
            div()
                .absolute()
                .left(px(0.0))
                .top(px(y))
                .w(px(width))
                .h(px(1.0))
                .bg(color),
        );
    }
    lines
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

/// The grid line color: the semantic token with the highest contrast against
/// the actual board background (the semantic `background` token of the
/// active app appearance), painted at the named restrained [`GRID_ALPHA`].
/// The grid stays subtle over light and dark app appearances.
pub fn grid_color(board_background: Rgba, colors: &ColorTokens) -> Hsla {
    Hsla {
        a: GRID_ALPHA,
        ..contrast_pick(board_background, colors)
    }
}

/// One placement rectangle: absolutely positioned at (x, y) with size
/// (w, h), a 1px contrast-aware chrome border, the resolved IR surface fill,
/// and the label at its top-left on an opaque semantic chip. Unresolved
/// rects get the destructive treatment when it contrasts with the fill.
///
/// The rect's position and size are expected to be already scaled by the
/// viewport zoom (see [`scale_rect`]); the label text and chip padding keep
/// the theme's font/rem size and the border stays a 1px hairline.
///
/// The rect carries a stable element id namespaced by `id_prefix`
/// (project generation + board path + placement id, see
/// [`frame_render::placement_id_prefix`]) so the label inside stays
/// uniquely identified across boards, placements of the same frame, and
/// project reopens.
pub(crate) fn placement_rect_element(
    rect: &PlacementRect,
    fill: Rgba,
    colors: &ColorTokens,
    id_prefix: &str,
) -> Stateful<Div> {
    let chrome = placement_chrome(rect, fill, colors);
    div()
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.w))
        .h(px(rect.h))
        .border_1()
        .border_color(chrome.border)
        .bg(fill)
        .child(
            div().bg(chrome.label_chip).p_1().child(
                Label::new(rect.label.clone())
                    .id(ElementId::Name(
                        frame_render::namespaced_element_id(id_prefix, "placement-label").into(),
                    ))
                    .text_color(chrome.label_text),
            ),
        )
        .id(ElementId::Name(
            frame_render::namespaced_element_id(id_prefix, "placement").into(),
        ))
}

/// One resolved placement: the editor chrome (contrast-aware 1px outline)
/// around real frame content rendered inside the rect (wave 9).
///
/// The content is clipped to the placement rect — a frame is a viewport.
/// The placement keeps its identity through a stable element id namespaced
/// by `id_prefix` (project generation + board path + placement id), so
/// node element ids inside the frame subtree stay unique across boards,
/// repeated placements and project reopens. Unresolved placements keep
/// [`placement_rect_element`] (rectangle, label chip, unresolved
/// indicator).
///
/// The rect's position and size are expected to be already scaled by the
/// viewport zoom (see [`scale_rect`]); the outline stays a 1px hairline at
/// every zoom.
pub(crate) fn placement_frame_element(
    rect: &PlacementRect,
    fill: Rgba,
    colors: &ColorTokens,
    content: Option<AnyElement>,
    id_prefix: &str,
) -> Stateful<Div> {
    let chrome = placement_chrome(rect, fill, colors);
    let mut el = div()
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.w))
        .h(px(rect.h))
        .border_1()
        .border_color(chrome.border)
        .bg(fill);
    if let Some(content) = content {
        el = el.child(
            div()
                .absolute()
                .size_full()
                .overflow_hidden()
                .child(content),
        );
    }
    el.id(ElementId::Name(
        frame_render::namespaced_element_id(id_prefix, "placement").into(),
    ))
}

/// Scale a placement rect's position and size by the viewport zoom factor.
/// Pure: returns a new rect; the label and `resolved` flag are unchanged.
/// The label text itself is not scaled (it keeps the theme font size), so
/// labels stay legible at every zoom level.
pub fn scale_rect(rect: &PlacementRect, scale: f32) -> PlacementRect {
    PlacementRect {
        id: rect.id.clone(),
        x: rect.x * scale,
        y: rect.y * scale,
        w: rect.w * scale,
        h: rect.h * scale,
        label: rect.label.clone(),
        resolved: rect.resolved,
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

    fn assert_rect(rect: &PlacementRect, id: &str, x: f32, y: f32, w: f32, h: f32) {
        assert_eq!(rect.id, id);
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (x, y, w, h));
        assert!(rect.resolved, "rect {id} should be resolved");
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
        assert_eq!(rects.len(), 1);
        assert_rect(&rects[0], "catalog-desktop", 0.0, 0.0, 1440.0, 900.0);
    }

    #[test]
    fn placement_rect_labels_follow_the_documented_format() {
        let project = example_project("hello_tabs_proto");
        let rects = placement_rects(&project.workspace, board_of(&project, "hello.board.json"));
        assert_eq!(rects[0].label, "hello-mobile · Hello · 390x844");
        assert_eq!(rects[1].label, "hello-watch · Hello · 396x484");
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
        // Scale 1: the margin is one viewport per side in board px.
        let vb = virtual_content_bounds(&rects, 800.0, 600.0, 1.0);
        assert_eq!(vb.origin_x, 450.0 - 800.0);
        assert_eq!(vb.origin_y, 0.0 - 600.0);
        assert_eq!(vb.width, 396.0 + 2.0 * 800.0);
        assert_eq!(vb.height, 484.0 + 2.0 * 600.0);
        // Scale 2: the margin halves in board px (constant on screen).
        let vb2 = virtual_content_bounds(&rects, 800.0, 600.0, 2.0);
        assert_eq!(vb2.width, 396.0 + 2.0 * 400.0);
        assert_eq!(vb2.height, 484.0 + 2.0 * 300.0);
        assert_eq!(vb2.origin_x, 450.0 - 400.0);
        // Empty board: still a scrollable surplus of two viewports.
        let empty = virtual_content_bounds(&[], 800.0, 600.0, 1.0);
        assert_eq!(empty.width, 1600.0);
        assert_eq!(empty.height, 1200.0);
        assert_eq!(empty.origin_x, -800.0);
        assert_eq!(empty.origin_y, -600.0);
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
    fn aligned_line_positions_match_the_historical_grid_at_zero_offset() {
        // Historical grid_lines: lines at cell, 2*cell, ... < extent.
        assert_eq!(
            aligned_line_positions(0.0, 10.0, 35.0),
            vec![10.0, 20.0, 30.0]
        );
        // A positive offset shifts board 0 right inside the content.
        assert_eq!(
            aligned_line_positions(5.0, 10.0, 35.0),
            vec![5.0, 15.0, 25.0]
        );
        // A negative offset (virtual origin right of board 0) skips the
        // lines that would fall at or before 0.
        assert_eq!(
            aligned_line_positions(-15.0, 10.0, 35.0),
            vec![5.0, 15.0, 25.0]
        );
        // Degenerate inputs yield no lines.
        assert!(aligned_line_positions(0.0, 0.0, 35.0).is_empty());
        assert!(aligned_line_positions(0.0, 10.0, 0.0).is_empty());
        assert!(aligned_line_positions(0.0, -1.0, 35.0).is_empty());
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
    fn scale_rect_scales_position_and_size_but_keeps_label() {
        let rect = PlacementRect {
            id: "p".into(),
            x: 100.0,
            y: 50.0,
            w: 200.0,
            h: 100.0,
            label: "p · Frame · 200x100".into(),
            resolved: true,
        };
        let scaled = scale_rect(&rect, 2.0);
        assert_eq!(
            (scaled.x, scaled.y, scaled.w, scaled.h),
            (200.0, 100.0, 400.0, 200.0)
        );
        assert_eq!(scaled.label, rect.label);
        assert_eq!(scaled.id, rect.id);
        assert!(scaled.resolved);

        let scaled = scale_rect(&rect, 0.25);
        assert_eq!(
            (scaled.x, scaled.y, scaled.w, scaled.h),
            (25.0, 12.5, 50.0, 25.0)
        );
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
    fn grid_color_is_restrained_over_the_semantic_board_backgrounds() {
        /// Alpha-composite `fg` over an opaque `bg` (the paint result GPUI
        /// produces for a translucent Hsla background).
        fn composite_over(fg: Rgba, bg: Rgba) -> Rgba {
            let a = fg.a;
            Rgba {
                r: fg.r * a + bg.r * (1.0 - a),
                g: fg.g * a + bg.g * (1.0 - a),
                b: fg.b * a + bg.b * (1.0 - a),
                a: 1.0,
            }
        }

        // The board canvas background is editor-owned app chrome: the
        // semantic `background` token of each app appearance.
        for colors in [ColorTokens::light(), ColorTokens::dark()] {
            let board_bg: Rgba = board_background(&colors).into();
            let grid = grid_color(board_bg, &colors);
            // Named restrained opacity, never full strength.
            assert_eq!(grid.a, GRID_ALPHA);
            // The underlying token is the semantic color that contrasts
            // with the actual (semantic) board background.
            let token = Hsla { a: 1.0, ..grid };
            let token_rgba: Rgba = token.into();
            assert!(
                contrast_ratio(token_rgba, board_bg) >= MIN_CHROME_CONTRAST,
                "grid token does not contrast with the board background"
            );
            // Painted at GRID_ALPHA the grid stays subtle: the composited
            // line contrasts only slightly with the board background
            // (the wave-3 8%-black reference lands near 1.2:1).
            let grid_rgba: Rgba = grid.into();
            let blended = composite_over(grid_rgba, board_bg);
            let subtle = contrast_ratio(blended, board_bg);
            assert!(
                subtle <= 1.5,
                "grid not restrained: composited contrast {subtle} over {board_bg:?}"
            );
        }
    }

    #[test]
    fn board_background_is_the_semantic_token_and_follows_the_appearance() {
        // Editor-owned app chrome: the board canvas content background is
        // the semantic `background` token, so it switches with the system
        // appearance (light: near-white, dark: near-black) and no longer
        // resolves from the IR theme.
        let light = ColorTokens::light();
        let dark = ColorTokens::dark();
        assert_eq!(board_background(&light), light.background);
        assert_eq!(board_background(&dark), dark.background);
        let light_bg: Rgba = board_background(&light).into();
        let dark_bg: Rgba = board_background(&dark).into();
        assert_ne!(light_bg, dark_bg, "appearances must differ");
        // Light appearance background is near-white, dark near-black.
        assert!(relative_luminance(light_bg) > 0.9);
        assert!(relative_luminance(dark_bg) < 0.1);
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
