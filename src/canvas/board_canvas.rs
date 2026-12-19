//! Canvas MVP wave 3: the board canvas.
//!
//! Renders the active board's canvas — each placement as a positioned
//! rectangle with its effective viewport size and a label — replacing the
//! wave-2 placeholder. The canvas is read-only: no editing, no navigation.
//!
//! The pure core ([`placement_rects`], [`effective_theme_ref`],
//! [`content_bounds`], [`resolve_color`]) resolves placements against the
//! workspace without any display: a placement's effective viewport is its
//! own `viewport` override when present, else the referenced frame's
//! viewport; a dangling frame reference yields an unresolved rect with a
//! default size instead of a panic. [`render_board_canvas`] turns those
//! rects into gpui elements inside a scrollable container, with the board
//! background resolved through the project's default theme and an optional
//! snap-grid overlay.

use super::LoadedProject;
use crate::{Board, IrValue, Placement, ThemeRef, ThemeSet, Workspace};
use gpui_kit::component::label::Label;
use gpui_kit::{
    Div, InteractiveElement, ParentElement, Rgba, Stateful, StatefulInteractiveElement, Styled,
    div, px, rgb, rgba,
};

/// Default rect size for a placement whose frame reference does not resolve.
pub const UNRESOLVED_DEFAULT_SIZE: (f32, f32) = (320.0, 240.0);

/// Margin added around the content bounds of a board canvas (px).
pub const CONTENT_MARGIN: f32 = 64.0;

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
                    let (w, h) = match &placement.viewport {
                        Some(viewport) => viewport.size(),
                        None => frame.viewport.size(),
                    };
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

/// Content bounds `(width, height)` of a set of rects: the maximum `x + w`
/// and `y + h` plus a [`CONTENT_MARGIN`], each at least 1px.
pub fn content_bounds(rects: &[PlacementRect]) -> (f32, f32) {
    let max_x = rects
        .iter()
        .fold(0.0f32, |acc, rect| acc.max(rect.x + rect.w));
    let max_y = rects
        .iter()
        .fold(0.0f32, |acc, rect| acc.max(rect.y + rect.h));
    (
        (max_x + CONTENT_MARGIN).max(1.0),
        (max_y + CONTENT_MARGIN).max(1.0),
    )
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

/// Parse `#RRGGBB` / `#RRGGBBAA` into a gpui color.
fn parse_hex_color(text: &str) -> Option<Rgba> {
    let hex = text.strip_prefix('#')?;
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok().map(rgb),
        8 => u32::from_str_radix(hex, 16).ok().map(rgba),
        _ => None,
    }
}

/// The resolved `$color.surface` fill of a placement, through its effective
/// theme ref; `None` when the frame is missing or the token does not
/// resolve to a hex color.
fn surface_fill(project: &LoadedProject, placement: &Placement) -> Option<Rgba> {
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

/// The board background color: `board.background` resolved through the
/// project's default theme ref, else a fixed neutral gray.
fn board_background(project: &LoadedProject, board: &Board) -> Rgba {
    board
        .background
        .as_deref()
        .and_then(|token| {
            let defaults = &project.workspace.project.as_ref()?.defaults;
            let theme_ref = ThemeRef {
                name: defaults.theme.clone(),
                mode: defaults.mode.clone(),
            };
            resolve_color(&project.themes, &theme_ref, token)
        })
        .unwrap_or_else(|| rgb(0xeceef1))
}

/// Grid line elements every `cell` px across a `width` x `height` content
/// area: 1px vertical and horizontal lines.
fn grid_lines(cell: u32, width: f32, height: f32) -> Vec<Div> {
    let step = cell as f32;
    let mut lines = Vec::new();
    let mut x = step;
    while x < width {
        lines.push(
            div()
                .absolute()
                .left(px(x))
                .top(px(0.0))
                .w(px(1.0))
                .h(px(height))
                .bg(rgba(0x00000014)),
        );
        x += step;
    }
    let mut y = step;
    while y < height {
        lines.push(
            div()
                .absolute()
                .left(px(0.0))
                .top(px(y))
                .w(px(width))
                .h(px(1.0))
                .bg(rgba(0x00000014)),
        );
        y += step;
    }
    lines
}

/// One placement rectangle: absolutely positioned at (x, y) with size
/// (w, h), a 1px border, the resolved surface fill, and the label at its
/// top-left. Unresolved rects get a red border and label.
fn placement_rect_element(rect: &PlacementRect, fill: Rgba) -> Div {
    let (border, label_color) = if rect.resolved {
        (rgb(0x9ca3af), rgb(0x111827))
    } else {
        (rgb(0xdc2626), rgb(0xdc2626))
    };
    div()
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.w))
        .h(px(rect.h))
        .border_1()
        .border_color(border)
        .bg(fill)
        .p_1()
        .child(Label::new(rect.label.clone()).text_color(label_color))
}

/// Render the board canvas: a scrollable container filling the remaining
/// window space, holding an inner content div sized to [`content_bounds`]
/// with the board background, the optional visible grid, and one positioned
/// rectangle per placement. An empty board renders background and grid only.
///
/// The scroll container is a `Stateful<Div>`: gpui 0.3.0 exposes
/// `overflow_scroll` on the `StatefulInteractiveElement` trait, which
/// `Div` only implements after `.id(...)` assigns an element id.
pub fn render_board_canvas(project: &LoadedProject, board: &Board) -> Stateful<Div> {
    let rects = placement_rects(&project.workspace, board);
    let (content_w, content_h) = content_bounds(&rects);

    let mut content = div()
        .relative()
        .w(px(content_w))
        .h(px(content_h))
        .bg(board_background(project, board));

    if let Some(grid) = &board.grid {
        if grid.visible && grid.size > 0 {
            content = content.children(grid_lines(grid.size, content_w, content_h));
        }
    }

    content = content.children(
        board
            .frames
            .iter()
            .zip(rects.iter())
            .map(|(placement, rect)| {
                let fill = surface_fill(project, placement).unwrap_or_else(|| rgb(0xffffff));
                placement_rect_element(rect, fill)
            }),
    );

    div()
        .id("board-canvas-scroll")
        .flex_1()
        .overflow_scroll()
        .child(content)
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
    fn content_bounds_add_the_margin_and_keep_a_minimum() {
        let rects = vec![
            PlacementRect {
                id: "a".into(),
                x: 0.0,
                y: 0.0,
                w: 390.0,
                h: 844.0,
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
        assert_eq!(
            content_bounds(&rects),
            (450.0 + 396.0 + CONTENT_MARGIN, 844.0 + CONTENT_MARGIN)
        );
        // No rects: the margin alone, still at least 1px.
        assert_eq!(content_bounds(&[]), (CONTENT_MARGIN, CONTENT_MARGIN));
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
                    background: None,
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
}
