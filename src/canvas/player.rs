//! Pure frame-player model and geometry (issue #42): the per-placement
//! play view state, the hover hit-test that reveals the player chrome,
//! the player-chrome button strip layout, and the fullscreen letterbox
//! fit. No GPUI window is involved: every function here is pure and
//! unit-tested in this file; the canvas view ([`super::CanvasView`]) and
//! the paint engine ([`super::custom_canvas`]) wire them into the window.
//!
//! Locked product decisions (issue #42):
//!
//! - **Play is a preview-mode toggle**, not an animation transport (no
//!   animations exist yet — issue #18 is Backlog; the same gate is
//!   reserved for them later). With play INACTIVE (the default), scroll
//!   gestures over a frame fall through to the board pan; with play
//!   ACTIVE, the frame's inner scrollers own the gesture (the gate lives
//!   in [`super::scroll_router::select_owner`]).
//! - **Reset restores view state only**: the placement's inner scroll
//!   offsets and its [`FrameViewState`] (play active; component states
//!   join this state when interactivity lands — no component state can
//!   change yet, so there is nothing to restore today). It never reverts
//!   content edits. Board zoom/pan is BOARD-scoped shared state
//!   ([`super::viewport::ViewportStore`] is keyed by board path), not
//!   per-frame state, so a per-frame reset deliberately does not touch
//!   it.
//! - **Fullscreen** is a native fullscreen window showing only the
//!   frame, aspect ratio preserved via [`letterbox_fit`] (fit the
//!   largest side, letterbox the other), Esc exits.

use super::frame_plan::namespaced_element_id;

/// Injective view-state key of one frame placement on one board: the
/// stable board path plus the placement id (placement ids are only
/// unique within a board), combined with the same length-prefixed
/// injective scheme as every other emitted id
/// ([`namespaced_element_id`]), so separator characters inside either
/// component can never cause a collision.
pub fn placement_key(board_path: &str, placement_id: &str) -> String {
    namespaced_element_id(board_path, placement_id)
}

/// Per-placement player view state (issue #42).
///
/// View state only — never IR content. `Default` (play inactive) is the
/// state every placement starts in and the state reset restores.
/// Component interaction states (checkbox/switch/select initial values)
/// belong to this state when interactivity is implemented; no component
/// state can change yet, so the struct carries only the play flag today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameViewState {
    /// Whether preview mode (play) is active for this placement. Gates
    /// scroll capture ([`super::scroll_router`]) and selects the
    /// play/stop glyph of the player chrome.
    pub play_active: bool,
}

/// Per-project store of [`FrameViewState`], keyed by
/// [`placement_key`]. Preserved across board tab switches within the
/// project (like every other per-project view state); dropped with the
/// project state on close/reopen.
#[derive(Debug, Default)]
pub struct FrameViewStore {
    states: std::collections::HashMap<String, FrameViewState>,
}

impl FrameViewStore {
    /// Create an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether play is active for the placement key. Absent state reads
    /// as INACTIVE (the default every placement starts in) without
    /// creating an entry.
    pub fn is_play_active(&self, key: &str) -> bool {
        self.states
            .get(key)
            .map(|state| state.play_active)
            .unwrap_or(false)
    }

    /// Set the play flag for the placement key.
    pub fn set_play_active(&mut self, key: &str, active: bool) {
        self.states.entry(key.to_string()).or_default().play_active = active;
    }

    /// Reset the placement's view state to default (play inactive).
    /// Returns whether any state existed (i.e. whether anything
    /// changed). Scroll offsets are reset separately by the view (they
    /// live in the retained scroll handles, not here).
    pub fn reset(&mut self, key: &str) -> bool {
        self.states.remove(key).is_some()
    }

    /// Number of placements with non-default state.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether no placement has non-default state.
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }
}

/// The player chrome buttons (issue #42), in strip order (left to
/// right): play/stop toggle, reset, fullscreen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerButton {
    /// Play/stop preview-mode toggle. Its glyph follows the play state.
    Play,
    /// Restore the placement's view state (scroll offsets, play flag).
    Reset,
    /// Open the native fullscreen window for the frame.
    Fullscreen,
}

impl PlayerButton {
    /// Every button in strip order (left to right).
    pub const ALL: [PlayerButton; 3] = [
        PlayerButton::Play,
        PlayerButton::Reset,
        PlayerButton::Fullscreen,
    ];

    /// The button's glyph. Engine approximation, like
    /// `primitive_defaults::CHECKBOX_GLYPH`: the design reference relies
    /// on native control glyphs the prototype paint engine does not
    /// carry, so constant Unicode glyphs are painted instead. Play
    /// shows U+25B6 ▶ while inactive and U+25A0 ■ while active (the
    /// button stops the preview); reset shows U+21BA ↺; fullscreen
    /// shows U+26F6 ⛶.
    pub fn glyph(self, play_active: bool) -> &'static str {
        match self {
            PlayerButton::Play if play_active => STOP_GLYPH,
            PlayerButton::Play => PLAY_GLYPH,
            PlayerButton::Reset => RESET_GLYPH,
            PlayerButton::Fullscreen => FULLSCREEN_GLYPH,
        }
    }
}

/// Play glyph: U+25B6 BLACK RIGHT-POINTING TRIANGLE.
pub const PLAY_GLYPH: &str = "\u{25B6}";
/// Stop glyph (play while active): U+25A0 BLACK SQUARE.
pub const STOP_GLYPH: &str = "\u{25A0}";
/// Reset glyph: U+21BA ANTICLOCKWISE OPEN CIRCLE ARROW.
pub const RESET_GLYPH: &str = "\u{21BA}";
/// Fullscreen glyph: U+26F6 SQUARE FOUR CORNERS.
pub const FULLSCREEN_GLYPH: &str = "\u{26F6}";

/// Button edge length in SCREEN px (square buttons, constant at every
/// zoom — app chrome never scales).
pub const PLAYER_BUTTON_SIZE: f32 = 20.0;
/// Horizontal gap between buttons in SCREEN px.
pub const PLAYER_BUTTON_GAP: f32 = 4.0;
/// Inset of the strip from the frame's top and right edges in SCREEN px.
pub const PLAYER_BUTTON_INSET: f32 = 4.0;

/// The full strip width in SCREEN px (three buttons plus two gaps).
pub fn player_strip_width() -> f32 {
    PlayerButton::ALL.len() as f32 * PLAYER_BUTTON_SIZE
        + (PlayerButton::ALL.len() as f32 - 1.0) * PLAYER_BUTTON_GAP
}

/// One published player-button hit rect (issue #42): filled at prepaint
/// by the canvas engine, read by the view's capture-phase click router
/// at event time. All values are SCREEN px in window coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerButtonHit {
    /// Stable board path of the placement the button belongs to.
    pub board_path: String,
    /// Placement id within the board.
    pub placement_id: String,
    /// Which button was hit.
    pub button: PlayerButton,
    /// The button's screen rect `(x, y, w, h)`.
    pub rect: (f32, f32, f32, f32),
}

/// Whether `point` is inside `rect` (`(x, y, w, h)`, screen px). Edges:
/// left/top inclusive, right/bottom exclusive — the same convention GPUI
/// hit-testing uses, so adjacent buttons never both contain a point.
pub fn rect_contains(rect: (f32, f32, f32, f32), point: (f32, f32)) -> bool {
    point.0 >= rect.0 && point.0 < rect.0 + rect.2 && point.1 >= rect.1 && point.1 < rect.1 + rect.3
}

/// Compute the player button strip rects for a frame whose SCREEN rect
/// is `frame_screen` = `(x, y, w, h)`: three square constant-screen-size
/// buttons in a row ([`PlayerButton::ALL`] order, left to right),
/// anchored INSIDE the frame's top-right corner with
/// [`PLAYER_BUTTON_INSET`] on the top and right edges.
///
/// KNOWN RESIDUAL (documented like the other engine residuals): a frame
/// narrower than [`player_strip_width`] plus two insets lets the strip
/// overhang the frame's LEFT edge (the strip stays anchored top-right;
/// it is never clamped or wrapped). Frames that narrow are rare on the
/// board and the chrome is hover-revealed only.
pub fn player_button_rects(
    frame_screen: (f32, f32, f32, f32),
) -> [(PlayerButton, (f32, f32, f32, f32)); 3] {
    let (fx, fy, fw, _) = frame_screen;
    let strip_w = player_strip_width();
    let strip_left = fx + fw - PLAYER_BUTTON_INSET - strip_w;
    let y = fy + PLAYER_BUTTON_INSET;
    let mut out = Vec::with_capacity(3);
    for (index, button) in PlayerButton::ALL.iter().enumerate() {
        let x = strip_left + index as f32 * (PLAYER_BUTTON_SIZE + PLAYER_BUTTON_GAP);
        out.push((*button, (x, y, PLAYER_BUTTON_SIZE, PLAYER_BUTTON_SIZE)));
    }
    // PlayerButton::ALL has exactly three entries (pinned by test).
    [out[0], out[1], out[2]]
}

/// The screen rect of one placement on the board canvas (issue #42
/// hover math): the placement's shifted logical rect `(x, y, w, h)`
/// (already adjusted by the virtual-bounds origin, like the rects
/// `prototype_content` receives), mapped with the same logical→screen
/// mapping the paint engine uses (`screen = element_origin +
/// logical * scale`, [ `super::custom_canvas::map_point` ]), where the
/// canvas element's screen origin is the scroll viewport origin plus
/// the board scroll offset.
///
/// `viewport_origin` is the board scroll area's screen origin and
/// `scroll_offset` the board's current scroll offset (negative when
/// scrolled right/down), both in screen px.
pub fn placement_screen_rect(
    shifted_rect: (f32, f32, f32, f32),
    scale: f32,
    scroll_offset: (f32, f32),
    viewport_origin: (f32, f32),
) -> (f32, f32, f32, f32) {
    (
        viewport_origin.0 + scroll_offset.0 + shifted_rect.0 * scale,
        viewport_origin.1 + scroll_offset.1 + shifted_rect.1 * scale,
        shifted_rect.2 * scale,
        shifted_rect.3 * scale,
    )
}

/// The topmost hovered placement: the LAST index (paint order equals
/// board order — later siblings paint on top) whose screen rect contains
/// the mouse point. `None` when no rect contains it (board background,
/// app chrome).
pub fn hovered_placement(
    screen_rects: &[(f32, f32, f32, f32)],
    mouse: (f32, f32),
) -> Option<usize> {
    screen_rects
        .iter()
        .rposition(|rect| rect_contains(*rect, mouse))
}

/// The letterbox geometry of the fullscreen frame window (issue #42):
/// the frame keeps its aspect ratio and fills the window up to the
/// largest side — the limiting dimension fills the window, the other
/// axis is letterboxed (centered bars).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LetterboxGeometry {
    /// The uniform scale applied to the frame's logical size.
    pub scale: f32,
    /// The fitted frame's left offset inside the window (screen px).
    pub x: f32,
    /// The fitted frame's top offset inside the window (screen px).
    pub y: f32,
    /// The fitted frame's width (screen px).
    pub width: f32,
    /// The fitted frame's height (screen px).
    pub height: f32,
}

/// Compute the [`LetterboxGeometry`] of a frame of logical size
/// `(content_w, content_h)` shown in a window of size
/// `(window_w, window_h)`: `scale = min(window_w / content_w,
/// window_h / content_h)` (contain fit — the largest side fills, the
/// other letterboxes), then the fitted rect is centered on both axes.
///
/// Unlike board zoom ([`super::viewport`]), the fullscreen fit is NOT
/// clamped to the board's 25–400% zoom limits: a small frame in a large
/// fullscreen window upscales past 400% like a video player would.
/// Any non-positive input yields the degenerate identity geometry
/// (scale 1, origin 0, content size) — never a panic, never NaN.
pub fn letterbox_fit(
    content_w: f32,
    content_h: f32,
    window_w: f32,
    window_h: f32,
) -> LetterboxGeometry {
    if content_w <= 0.0 || content_h <= 0.0 || window_w <= 0.0 || window_h <= 0.0 {
        return LetterboxGeometry {
            scale: 1.0,
            x: 0.0,
            y: 0.0,
            width: content_w.max(0.0),
            height: content_h.max(0.0),
        };
    }
    let scale = (window_w / content_w).min(window_h / content_h);
    let width = content_w * scale;
    let height = content_h * scale;
    LetterboxGeometry {
        scale,
        x: (window_w - width) / 2.0,
        y: (window_h - height) / 2.0,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- placement keys -------------------------------------------------

    #[test]
    fn placement_key_is_injective_across_boards_and_placements() {
        // Same placement id on two boards never collides.
        assert_ne!(
            placement_key("a.board.json", "main"),
            placement_key("b.board.json", "main")
        );
        // Separator characters inside a component cannot collide
        // (length-prefixed components).
        assert_ne!(placement_key("a::b", "c"), placement_key("a", "b::c"));
        assert_eq!(
            placement_key("a.board.json", "main"),
            placement_key("a.board.json", "main")
        );
    }

    // --- frame view store -------------------------------------------------

    #[test]
    fn play_state_defaults_to_inactive_without_creating_state() {
        let mut store = FrameViewStore::new();
        assert!(!store.is_play_active("k"));
        assert!(store.is_empty(), "read must not create state");
        store.set_play_active("k", true);
        assert!(store.is_play_active("k"));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn play_state_is_per_placement() {
        let mut store = FrameViewStore::new();
        store.set_play_active(&placement_key("b", "p1"), true);
        assert!(store.is_play_active(&placement_key("b", "p1")));
        assert!(!store.is_play_active(&placement_key("b", "p2")));
        assert!(!store.is_play_active(&placement_key("other", "p1")));
    }

    #[test]
    fn reset_restores_the_default_state() {
        let mut store = FrameViewStore::new();
        let key = placement_key("b", "p1");
        // Resetting absent state changes nothing.
        assert!(!store.reset(&key));
        store.set_play_active(&key, true);
        assert!(store.reset(&key), "existing state reports a change");
        assert!(!store.is_play_active(&key));
        assert!(store.is_empty());
        // Resetting again is a no-op.
        assert!(!store.reset(&key));
    }

    // --- button glyphs and strip layout -----------------------------------

    #[test]
    fn play_glyph_follows_the_play_state() {
        assert_eq!(PlayerButton::Play.glyph(false), PLAY_GLYPH);
        assert_eq!(PlayerButton::Play.glyph(true), STOP_GLYPH);
        assert_eq!(PlayerButton::Reset.glyph(false), RESET_GLYPH);
        assert_eq!(PlayerButton::Reset.glyph(true), RESET_GLYPH);
        assert_eq!(PlayerButton::Fullscreen.glyph(false), FULLSCREEN_GLYPH);
    }

    #[test]
    fn strip_has_exactly_three_buttons() {
        assert_eq!(PlayerButton::ALL.len(), 3);
        assert_eq!(
            player_strip_width(),
            3.0 * PLAYER_BUTTON_SIZE + 2.0 * PLAYER_BUTTON_GAP
        );
    }

    #[test]
    fn button_strip_anchors_inside_the_frames_top_right() {
        // Frame at (100, 50) size 400x300 on screen.
        let rects = player_button_rects((100.0, 50.0, 400.0, 300.0));
        let strip_w = player_strip_width();
        let strip_left = 100.0 + 400.0 - PLAYER_BUTTON_INSET - strip_w;
        // Left-to-right order: Play, Reset, Fullscreen.
        assert_eq!(rects[0].0, PlayerButton::Play);
        assert_eq!(rects[1].0, PlayerButton::Reset);
        assert_eq!(rects[2].0, PlayerButton::Fullscreen);
        for (index, (_, rect)) in rects.iter().enumerate() {
            let expected_x = strip_left + index as f32 * (PLAYER_BUTTON_SIZE + PLAYER_BUTTON_GAP);
            assert_eq!(rect.0, expected_x, "button {index} x");
            assert_eq!(rect.1, 50.0 + PLAYER_BUTTON_INSET, "button {index} y");
            assert_eq!(rect.2, PLAYER_BUTTON_SIZE);
            assert_eq!(rect.3, PLAYER_BUTTON_SIZE);
        }
        // The last button's right edge sits one inset inside the frame's
        // right edge; the whole strip is inside the frame vertically.
        let last = rects[2].1;
        assert_eq!(last.0 + last.2, 100.0 + 400.0 - PLAYER_BUTTON_INSET);
        assert!(last.1 + last.3 <= 50.0 + 300.0);
    }

    #[test]
    fn button_strip_overhangs_left_on_very_narrow_frames() {
        // KNOWN RESIDUAL (documented on `player_button_rects`): a frame
        // narrower than the strip plus insets lets the strip overhang
        // the left edge; the strip stays anchored top-right.
        let frame_w = 40.0;
        let rects = player_button_rects((0.0, 0.0, frame_w, 100.0));
        let strip_w = player_strip_width();
        assert!(strip_w + 2.0 * PLAYER_BUTTON_INSET > frame_w);
        assert_eq!(rects[0].1.0, frame_w - PLAYER_BUTTON_INSET - strip_w);
        assert!(
            rects[0].1.0 < 0.0,
            "the strip overhangs the left edge on narrow frames"
        );
    }

    #[test]
    fn rect_contains_uses_left_top_inclusive_edges() {
        let rect = (10.0, 10.0, 20.0, 20.0);
        assert!(rect_contains(rect, (10.0, 10.0)));
        assert!(rect_contains(rect, (29.9, 29.9)));
        assert!(!rect_contains(rect, (30.0, 15.0)), "right edge exclusive");
        assert!(!rect_contains(rect, (15.0, 30.0)), "bottom edge exclusive");
        assert!(!rect_contains(rect, (9.9, 15.0)));
        assert!(!rect_contains(rect, (15.0, 9.9)));
    }

    // --- hover hit-testing -------------------------------------------------

    #[test]
    fn placement_screen_rect_maps_like_the_paint_engine() {
        // screen = viewport_origin + scroll_offset + logical * scale.
        let rect =
            placement_screen_rect((10.0, 20.0, 100.0, 50.0), 2.0, (-30.0, -40.0), (5.0, 7.0));
        assert_eq!(rect, (5.0 - 30.0 + 20.0, 7.0 - 40.0 + 40.0, 200.0, 100.0));
    }

    #[test]
    fn hovered_placement_picks_the_topmost_containing_rect() {
        // Two overlapping placements: the LATER one (board order = paint
        // order) wins where they overlap.
        let rects = [(0.0, 0.0, 100.0, 100.0), (50.0, 50.0, 100.0, 100.0)];
        assert_eq!(hovered_placement(&rects, (25.0, 25.0)), Some(0));
        assert_eq!(hovered_placement(&rects, (75.0, 75.0)), Some(1));
        assert_eq!(hovered_placement(&rects, (400.0, 400.0)), None);
        assert_eq!(hovered_placement(&[], (0.0, 0.0)), None);
    }

    // --- fullscreen letterbox fit -------------------------------------------

    #[test]
    fn letterbox_fit_fills_the_limiting_side_and_centers_the_other() {
        // 400x300 frame in a 1600x1200 window: same aspect, scale 4.
        let geo = letterbox_fit(400.0, 300.0, 1600.0, 1200.0);
        assert_eq!(geo.scale, 4.0);
        assert_eq!((geo.width, geo.height), (1600.0, 1200.0));
        assert_eq!((geo.x, geo.y), (0.0, 0.0));

        // 400x300 frame in a 1600x600 window: sx = 4, sy = 2 — height
        // limits (scale 2), width letterboxes with centered bars.
        let geo = letterbox_fit(400.0, 300.0, 1600.0, 600.0);
        assert_eq!(geo.scale, 2.0);
        assert_eq!((geo.width, geo.height), (800.0, 600.0));
        assert_eq!(geo.x, (1600.0 - 800.0) / 2.0);
        assert_eq!(geo.y, 0.0);

        // 400x300 frame in a 600x1200 window: sx = 1.5, sy = 4 — width
        // limits (scale 1.5), height letterboxes with centered bars.
        let geo = letterbox_fit(400.0, 300.0, 600.0, 1200.0);
        assert_eq!(geo.scale, 1.5);
        assert_eq!((geo.width, geo.height), (600.0, 450.0));
        assert_eq!(geo.x, 0.0);
        assert_eq!(geo.y, (1200.0 - 450.0) / 2.0);

        // 400x300 frame in a 1200x600 window: sx = 3, sy = 2 — height
        // limits (scale 2), width letterboxes with centered bars.
        let geo = letterbox_fit(400.0, 300.0, 1200.0, 600.0);
        assert_eq!(geo.scale, 2.0);
        assert_eq!((geo.width, geo.height), (800.0, 600.0));
        assert_eq!(geo.x, (1200.0 - 800.0) / 2.0);
        assert_eq!(geo.y, 0.0);
    }

    #[test]
    fn letterbox_fit_downscales_large_frames() {
        // 1440x900 frame in a 1280x720 window: sx = 0.888…, sy = 0.8 —
        // height limits, so scale 0.8 and the width letterboxes.
        let geo = letterbox_fit(1440.0, 900.0, 1280.0, 720.0);
        assert!((geo.scale - 0.8).abs() < 0.001, "scale {}", geo.scale);
        assert!((geo.width - 1152.0).abs() < 0.01);
        assert!((geo.height - 720.0).abs() < 0.01);
        assert!((geo.x - (1280.0 - 1152.0) / 2.0).abs() < 0.01);
        assert!((geo.y - 0.0).abs() < 0.01);
    }

    #[test]
    fn letterbox_fit_is_not_clamped_to_board_zoom_limits() {
        // A tiny frame in a huge window upscales past the board's 400%
        // zoom limit, like a video player would.
        let geo = letterbox_fit(10.0, 10.0, 10000.0, 10000.0);
        assert_eq!(geo.scale, 1000.0);
        assert_eq!((geo.width, geo.height), (10000.0, 10000.0));
    }

    #[test]
    fn letterbox_fit_degrades_on_non_positive_input() {
        for (cw, ch, ww, wh) in [
            (0.0, 100.0, 100.0, 100.0),
            (100.0, 0.0, 100.0, 100.0),
            (100.0, 100.0, 0.0, 100.0),
            (100.0, 100.0, 100.0, 0.0),
            (-1.0, 100.0, 100.0, 100.0),
        ] {
            let geo = letterbox_fit(cw, ch, ww, wh);
            assert_eq!(geo.scale, 1.0, "input {cw}x{ch} in {ww}x{wh}");
            assert_eq!((geo.x, geo.y), (0.0, 0.0));
            assert!(geo.width.is_finite() && geo.height.is_finite());
        }
    }

    #[test]
    fn letterbox_fit_preserves_aspect_ratio() {
        // The fitted rect always keeps the content aspect ratio.
        let geo = letterbox_fit(390.0, 844.0, 1440.0, 900.0);
        assert!((geo.width / geo.height - 390.0 / 844.0).abs() < 0.001);
        // And fits inside the window on both axes.
        assert!(geo.width <= 1440.0 + 0.001);
        assert!(geo.height <= 900.0 + 0.001);
    }
}
