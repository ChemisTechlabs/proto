//! Pure viewport model for canvas zoom and pan (waves 6-7).
//!
//! Independent of GPUI. Holds the zoom scale for one board and provides
//! the math for zoom transitions, coordinate conversion, anchor-preserving
//! zoom (viewport center and arbitrary anchors), wheel/pinch delta-to-scale
//! policy, and pan offset computation. The actual scroll offset lives in
//! the GPUI `ScrollHandle`; this model computes what the offset should
//! become so the canvas view can apply it.
//!
//! Scale limits are 25% to 400% (`MIN_SCALE`..=`MAX_SCALE`). Keyboard
//! zoom uses the named stop list [`ZOOM_STOPS`]: zoom in picks the next
//! stop strictly above the current scale, zoom out picks the previous
//! stop strictly below it. Both clamp to the limits.
//!
//! Anchor preservation: when the scale changes from `old` to `new`, the
//! scroll offset is recomputed so the content point under a screen anchor
//! stays under that anchor. [`Viewport::anchor_preserving_offset`] uses the
//! viewport center (keyboard zoom); [`Viewport::anchor_preserving_offset_at`]
//! uses an arbitrary viewport-local anchor (wheel/pinch zoom at the cursor).
//! Where geometry does not permit (the content no longer overflows the
//! viewport, so GPUI clamps the offset to zero), the offset simply clamps —
//! the anchor is preserved "where geometry permits", as documented.
//!
//! Wheel zoom policy (wave 7): Ctrl/Cmd + wheel zooms at the cursor.
//! `ScrollDelta::Lines` deltas are converted to wheel notches via
//! [`WHEEL_LINES_PER_NOTCH`]; `ScrollDelta::Pixels` deltas via
//! [`WHEEL_PIXELS_PER_NOTCH`]. Scrolling up (negative delta.y, toward the
//! user) zooms in; scrolling down zooms out. Each notch applies a
//! [`WHEEL_ZOOM_STEP_PER_NOTCH`] fractional scale change. The result is
//! clamped to [`MIN_SCALE`]..=[`MAX_SCALE`].
//!
//! Pinch zoom policy (wave 7): `PinchEvent.delta` is already a fractional
//! zoom change (0.1 = +10%, per the GPUI API doc). Positive delta zooms in,
//! negative zooms out: `new_scale = old_scale * (1 + delta)`, clamped.
//!
//! Pan policy (wave 7): dragging the mouse by `(dx, dy)` in window
//! coordinates moves the content by the same delta, so the scroll offset
//! becomes `old_offset + (dx, dy)` (offsets are negative when scrolled
//! right/down; dragging right/down makes them less negative).
//!
//! Label metrics and 1px hairlines are a presentation concern of the
//! canvas renderer, not this model: labels keep the theme's font size
//! (constant screen size, legible at every zoom) and borders/grid lines
//! stay 1px. Grid cell spacing and all placement geometry scale by the
//! viewport scale.

/// Minimum zoom scale (25%).
pub const MIN_SCALE: f32 = 0.25;

/// Maximum zoom scale (400%).
pub const MAX_SCALE: f32 = 4.0;

/// Default zoom scale (100%).
pub const DEFAULT_SCALE: f32 = 1.0;

/// Keyboard zoom step stops as scale factors, in ascending order.
///
/// Zoom in picks the next stop strictly above the current scale; zoom
/// out picks the previous stop strictly below it. Both clamp to
/// [`MIN_SCALE`]..=[`MAX_SCALE`]. The list is the named, documented
/// keyboard step policy for wave 6 and is pinned by tests.
pub const ZOOM_STOPS: &[f32] = &[0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// Wheel zoom sensitivity: fractional scale change per wheel notch
/// (wave 7). A notch is [`WHEEL_LINES_PER_NOTCH`] lines of a
/// `ScrollDelta::Lines` event, or [`WHEEL_PIXELS_PER_NOTCH`] pixels of a
/// `ScrollDelta::Pixels` event. Scrolling up (negative delta.y) zooms in.
pub const WHEEL_ZOOM_STEP_PER_NOTCH: f32 = 0.1;

/// Lines per standard mouse wheel notch. Matches the GPUI platform
/// convention (`SCROLL_LINES = 3.0` in `gpui/src/window.rs`).
pub const WHEEL_LINES_PER_NOTCH: f32 = 3.0;

/// Pixels per wheel notch for `ScrollDelta::Pixels` conversion. Matches
/// GPUI's `SCROLL_PIXELS_PER_LAYER = 36.0` (36 px per 3-line notch).
pub const WHEEL_PIXELS_PER_NOTCH: f32 = 36.0;

/// Pure per-board viewport state: the zoom scale.
///
/// Independent of GPUI. The canvas view maps stable board paths to these
/// and applies the computed scroll offset to the GPUI `ScrollHandle`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    scale: f32,
}

impl Viewport {
    /// Create a viewport at 100% scale.
    pub fn new() -> Self {
        Self {
            scale: DEFAULT_SCALE,
        }
    }

    /// Current zoom scale.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Set the scale, clamped to [`MIN_SCALE`]..=[`MAX_SCALE`].
    /// Returns the clamped scale.
    pub fn set_scale(&mut self, scale: f32) -> f32 {
        self.scale = scale.clamp(MIN_SCALE, MAX_SCALE);
        self.scale
    }

    /// Zoom in to the next stop strictly above the current scale.
    /// Returns the new scale.
    pub fn zoom_in(&mut self) -> f32 {
        let next = ZOOM_STOPS
            .iter()
            .find(|&&s| s > self.scale)
            .copied()
            .unwrap_or(MAX_SCALE);
        self.set_scale(next)
    }

    /// Zoom out to the previous stop strictly below the current scale.
    /// Returns the new scale.
    pub fn zoom_out(&mut self) -> f32 {
        let prev = ZOOM_STOPS
            .iter()
            .rev()
            .find(|&&s| s < self.scale)
            .copied()
            .unwrap_or(MIN_SCALE);
        self.set_scale(prev)
    }

    /// Reset to 100% scale. Returns the new scale.
    pub fn reset(&mut self) -> f32 {
        self.set_scale(DEFAULT_SCALE)
    }

    /// Compute the fit scale for content bounds in a viewport, clamped
    /// to [`MIN_SCALE`]..=[`MAX_SCALE`]. Pure: does not modify `self`.
    ///
    /// `content_w`/`content_h` are the unscaled content bounds (including
    /// margin); `viewport_w`/`viewport_h` are the scroll container's
    /// visible size. Any non-positive input yields [`DEFAULT_SCALE`].
    pub fn fit_scale(content_w: f32, content_h: f32, viewport_w: f32, viewport_h: f32) -> f32 {
        if content_w <= 0.0 || content_h <= 0.0 || viewport_w <= 0.0 || viewport_h <= 0.0 {
            return DEFAULT_SCALE;
        }
        let sx = viewport_w / content_w;
        let sy = viewport_h / content_h;
        sx.min(sy).clamp(MIN_SCALE, MAX_SCALE)
    }

    /// Apply fit: set the scale so the content bounds fit the viewport,
    /// clamped to the limits. Returns the new scale.
    pub fn fit(&mut self, content_w: f32, content_h: f32, viewport_w: f32, viewport_h: f32) -> f32 {
        let s = Self::fit_scale(content_w, content_h, viewport_w, viewport_h);
        self.set_scale(s)
    }

    /// Compute the scroll offset that preserves the viewport center when
    /// changing from `old_scale` to `new_scale`.
    ///
    /// `viewport_w`/`viewport_h` are the scroll container's visible size
    /// in screen pixels. `old_offset_x`/`old_offset_y` are the current
    /// `ScrollHandle` offsets (negative when scrolled right/down).
    /// Returns the new `(offset_x, offset_y)`.
    ///
    /// This is the keyboard-zoom anchor: the viewport center in content
    /// coordinates is preserved. Equivalent to calling
    /// [`Viewport::anchor_preserving_offset_at`] with the center anchor.
    /// GPUI clamps the applied offset to `[-max_offset, 0]`, so where the
    /// content no longer overflows the center is preserved only where
    /// geometry permits.
    pub fn anchor_preserving_offset(
        old_scale: f32,
        new_scale: f32,
        viewport_w: f32,
        viewport_h: f32,
        old_offset_x: f32,
        old_offset_y: f32,
    ) -> (f32, f32) {
        Self::anchor_preserving_offset_at(
            old_scale,
            new_scale,
            viewport_w / 2.0,
            viewport_h / 2.0,
            old_offset_x,
            old_offset_y,
        )
    }

    /// Compute the scroll offset that preserves the content point under an
    /// arbitrary viewport-local screen anchor when changing from `old_scale`
    /// to `new_scale`.
    ///
    /// `anchor_x`/`anchor_y` are the anchor's position in viewport-local
    /// screen coordinates (origin at the scroll container's top-left).
    /// `old_offset_x`/`old_offset_y` are the current `ScrollHandle` offsets
    /// (negative when scrolled right/down). Returns the new `(offset_x,
    /// offset_y)`.
    ///
    /// The content point under the anchor is preserved:
    /// `anchor_content = (anchor_screen - old_offset) / old_scale`, then
    /// `new_offset = anchor_screen - anchor_content * new_scale`.
    /// GPUI clamps the applied offset to `[-max_offset, 0]`, so where the
    /// content no longer overflows the anchor is preserved only where
    /// geometry permits.
    pub fn anchor_preserving_offset_at(
        old_scale: f32,
        new_scale: f32,
        anchor_x: f32,
        anchor_y: f32,
        old_offset_x: f32,
        old_offset_y: f32,
    ) -> (f32, f32) {
        if old_scale <= 0.0 {
            return (old_offset_x, old_offset_y);
        }
        let anchor_content_x = (anchor_x - old_offset_x) / old_scale;
        let anchor_content_y = (anchor_y - old_offset_y) / old_scale;
        let new_offset_x = anchor_x - anchor_content_x * new_scale;
        let new_offset_y = anchor_y - anchor_content_y * new_scale;
        (new_offset_x, new_offset_y)
    }

    /// Compute the new scale for a wheel zoom event (wave 7).
    ///
    /// `delta_y` is the vertical scroll delta. For `ScrollDelta::Lines`,
    /// pass the raw line count; for `ScrollDelta::Pixels`, pass the raw
    /// pixel count. The caller picks the right converter via
    /// [`wheel_zoom_scale_lines`] or [`wheel_zoom_scale_pixels`].
    /// Scrolling up (negative delta) zooms in.
    pub fn wheel_zoom_scale_lines(old_scale: f32, delta_y_lines: f32) -> f32 {
        let notches = -delta_y_lines / WHEEL_LINES_PER_NOTCH;
        let factor = 1.0 + WHEEL_ZOOM_STEP_PER_NOTCH * notches;
        (old_scale * factor).clamp(MIN_SCALE, MAX_SCALE)
    }

    /// Compute the new scale for a wheel zoom event with pixel deltas
    /// (wave 7). Scrolling up (negative delta) zooms in.
    pub fn wheel_zoom_scale_pixels(old_scale: f32, delta_y_pixels: f32) -> f32 {
        let notches = -delta_y_pixels / WHEEL_PIXELS_PER_NOTCH;
        let factor = 1.0 + WHEEL_ZOOM_STEP_PER_NOTCH * notches;
        (old_scale * factor).clamp(MIN_SCALE, MAX_SCALE)
    }

    /// Compute the new scale for a pinch zoom event (wave 7).
    ///
    /// `delta` is the `PinchEvent.delta`: a fractional zoom change where
    /// positive zooms in (0.1 = +10%) and negative zooms out. The result
    /// is `old_scale * (1 + delta)`, clamped to [`MIN_SCALE`]..=[`MAX_SCALE`].
    pub fn pinch_zoom_scale(old_scale: f32, delta: f32) -> f32 {
        (old_scale * (1.0 + delta)).clamp(MIN_SCALE, MAX_SCALE)
    }

    /// Compute the new scroll offset for a pan drag (wave 7).
    ///
    /// `dx`/`dy` are the mouse movement deltas in window coordinates
    /// (positive = moved right/down). Dragging right/down moves the
    /// content right/down, so the offset becomes `old_offset + (dx, dy)`
    /// (offsets are negative when scrolled right/down; dragging makes
    /// them less negative). GPUI clamps the applied offset.
    pub fn pan_offset(old_offset_x: f32, old_offset_y: f32, dx: f32, dy: f32) -> (f32, f32) {
        (old_offset_x + dx, old_offset_y + dy)
    }

    /// Correction added to an anchor-preserving zoom offset when the
    /// wave-B' dynamic canvas margin (one viewport per side) is
    /// recalculated on zoom. The virtual content origin shifts by
    /// `viewport_axis * (1/old_scale - 1/new_scale)` in board pixels, so
    /// the offset that keeps the anchor fixed gains
    /// `viewport_axis * (new_scale / old_scale - 1)` on that axis.
    /// A non-positive `old_scale` yields 0.
    pub fn margin_zoom_correction(viewport_axis: f32, old_scale: f32, new_scale: f32) -> f32 {
        if old_scale <= 0.0 {
            return 0.0;
        }
        viewport_axis * (new_scale / old_scale - 1.0)
    }

    /// Convert a content coordinate to a screen coordinate:
    /// `screen = content * scale + offset`.
    pub fn content_to_screen(
        &self,
        content_x: f32,
        content_y: f32,
        offset_x: f32,
        offset_y: f32,
    ) -> (f32, f32) {
        (
            content_x * self.scale + offset_x,
            content_y * self.scale + offset_y,
        )
    }

    /// Convert a screen coordinate to a content coordinate:
    /// `content = (screen - offset) / scale`. Returns `(0, 0)` for a
    /// non-positive scale.
    pub fn screen_to_content(
        &self,
        screen_x: f32,
        screen_y: f32,
        offset_x: f32,
        offset_y: f32,
    ) -> (f32, f32) {
        if self.scale <= 0.0 {
            return (0.0, 0.0);
        }
        (
            (screen_x - offset_x) / self.scale,
            (screen_y - offset_y) / self.scale,
        )
    }
}

/// Snap a painted (zoom-scaled) font size to whole device pixels
/// (issue #62; engine decision recorded in docs/ir-primitives.md,
/// `text` primitive section).
///
/// The canvas paints glyphs at `font_size * zoom_scale`. Left
/// continuous, every zoom step yields a distinct rasterization size and
/// GPUI's glyph cache misses on every step (the cache key
/// `RenderGlyphParams` hashes the exact font size and scale factor,
/// gpui-0.3.0 text_system.rs). Snapping quantizes the painted size to
/// the device-pixel grid:
/// `round(painted * window_scale_factor) / window_scale_factor`, so zoom
/// steps that land on the same device pixel share one cache entry.
///
/// Rounding mirrors GPUI's own `Window::pixel_snap`: nearest integer
/// with 0.5 ties TOWARD ZERO (gpui-0.3.0 util.rs
/// `round_half_toward_zero`), so the painted size agrees with every
/// other pixel-snapped metric in the engine.
///
/// Guards: a non-finite or non-positive `painted_font_size`, or a
/// non-finite or non-positive `window_scale_factor`, returns the input
/// unchanged — the snap is undefined there and this function never
/// silently rewrites an invalid size.
pub fn snap_painted_font_size_to_device_px(
    painted_font_size: f32,
    window_scale_factor: f32,
) -> f32 {
    if !painted_font_size.is_finite()
        || painted_font_size <= 0.0
        || !window_scale_factor.is_finite()
        || window_scale_factor <= 0.0
    {
        return painted_font_size;
    }
    let device = painted_font_size * window_scale_factor;
    // Nearest integer, 0.5 ties toward zero — the same semantics as
    // gpui-0.3.0 `round_half_toward_zero` / `Window::pixel_snap`.
    let rounded = (device.abs() - 0.5).ceil().copysign(device);
    rounded / window_scale_factor
}

impl Default for Viewport {
    fn default() -> Self {
        Self::new()
    }
}

/// Per-board viewport state store, keyed by stable board path (never tab
/// index). Viewports are preserved when switching tabs and reset when a
/// new project is opened; failed project opens leave the store untouched.
#[derive(Debug, Default)]
pub struct ViewportStore {
    states: std::collections::HashMap<String, Viewport>,
}

impl ViewportStore {
    /// Create an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Get the viewport for a board path, creating it at 100% if absent.
    pub fn get_or_create(&mut self, board_path: &str) -> &mut Viewport {
        self.states
            .entry(board_path.to_string())
            .or_insert_with(Viewport::new)
    }

    /// Get a copy of the viewport for a board path, or a default (100%)
    /// viewport when the board has no stored state yet. Read-only: does
    /// not create state.
    pub fn get_or_default(&self, board_path: &str) -> Viewport {
        self.states.get(board_path).copied().unwrap_or_default()
    }

    /// Reset all viewports (called when a new project is opened
    /// successfully). Failed opens never reach this.
    pub fn reset(&mut self) {
        self.states.clear();
    }

    /// Number of tracked boards.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_viewport_is_100_percent() {
        let v = Viewport::new();
        assert_eq!(v.scale(), DEFAULT_SCALE);
        assert_eq!(v.scale(), 1.0);
    }

    #[test]
    fn set_scale_clamps_to_limits() {
        let mut v = Viewport::new();
        assert_eq!(v.set_scale(0.1), MIN_SCALE);
        assert_eq!(v.scale(), 0.25);
        assert_eq!(v.set_scale(10.0), MAX_SCALE);
        assert_eq!(v.scale(), 4.0);
        assert_eq!(v.set_scale(2.0), 2.0);
        assert_eq!(v.scale(), 2.0);
    }

    #[test]
    fn zoom_in_walks_the_stops_and_clamps_at_max() {
        let mut v = Viewport::new(); // 1.0
        assert_eq!(v.zoom_in(), 1.25);
        assert_eq!(v.zoom_in(), 1.5);
        assert_eq!(v.zoom_in(), 2.0);
        assert_eq!(v.zoom_in(), 3.0);
        assert_eq!(v.zoom_in(), 4.0);
        // Already at max: stays at max.
        assert_eq!(v.zoom_in(), 4.0);
        assert_eq!(v.scale(), MAX_SCALE);
    }

    #[test]
    fn zoom_out_walks_the_stops_and_clamps_at_min() {
        let mut v = Viewport::new(); // 1.0
        assert_eq!(v.zoom_out(), 0.75);
        assert_eq!(v.zoom_out(), 0.5);
        assert_eq!(v.zoom_out(), 0.25);
        // Already at min: stays at min.
        assert_eq!(v.zoom_out(), 0.25);
        assert_eq!(v.scale(), MIN_SCALE);
    }

    #[test]
    fn zoom_in_from_a_non_stop_scale_picks_the_next_stop() {
        let mut v = Viewport::new();
        v.set_scale(1.1); // between 1.0 and 1.25
        assert_eq!(v.zoom_in(), 1.25);
        v.set_scale(1.3); // between 1.25 and 1.5
        assert_eq!(v.zoom_in(), 1.5);
        v.set_scale(0.3); // between 0.25 and 0.5
        assert_eq!(v.zoom_in(), 0.5);
    }

    #[test]
    fn zoom_out_from_a_non_stop_scale_picks_the_previous_stop() {
        let mut v = Viewport::new();
        v.set_scale(1.1); // between 1.0 and 1.25
        assert_eq!(v.zoom_out(), 1.0);
        v.set_scale(1.3); // between 1.25 and 1.5
        assert_eq!(v.zoom_out(), 1.25);
        v.set_scale(0.3); // between 0.25 and 0.5
        assert_eq!(v.zoom_out(), 0.25);
    }

    #[test]
    fn reset_returns_to_100_percent() {
        let mut v = Viewport::new();
        v.set_scale(3.0);
        assert_eq!(v.reset(), 1.0);
        assert_eq!(v.scale(), DEFAULT_SCALE);
    }

    #[test]
    fn zoom_stops_are_sorted_and_within_limits() {
        assert!(ZOOM_STOPS.len() >= 2);
        for w in ZOOM_STOPS.windows(2) {
            assert!(w[0] < w[1], "stops must be strictly ascending");
        }
        for &s in ZOOM_STOPS {
            assert!(s >= MIN_SCALE && s <= MAX_SCALE);
        }
        // The policy includes the default and both limits.
        assert!(ZOOM_STOPS.contains(&DEFAULT_SCALE));
        assert!(ZOOM_STOPS.contains(&MIN_SCALE));
        assert!(ZOOM_STOPS.contains(&MAX_SCALE));
    }

    #[test]
    fn fit_scale_fits_content_in_viewport() {
        // Content 800x600 in an 800x600 viewport: scale 1.0.
        assert_eq!(Viewport::fit_scale(800.0, 600.0, 800.0, 600.0), 1.0);
        // Content 1600x1200 in an 800x600 viewport: scale 0.5.
        assert_eq!(Viewport::fit_scale(1600.0, 1200.0, 800.0, 600.0), 0.5);
        // Content 400x300 in an 800x600 viewport: scale would be 2.0.
        assert_eq!(Viewport::fit_scale(400.0, 300.0, 800.0, 600.0), 2.0);
        // Aspect mismatch: the limiting dimension wins.
        assert_eq!(Viewport::fit_scale(1600.0, 300.0, 800.0, 600.0), 0.5);
        assert_eq!(Viewport::fit_scale(400.0, 1200.0, 800.0, 600.0), 0.5);
    }

    #[test]
    fn fit_scale_clamps_to_limits() {
        // Tiny content in a huge viewport: would exceed 400%, clamps.
        assert_eq!(Viewport::fit_scale(10.0, 10.0, 10000.0, 10000.0), MAX_SCALE);
        // Huge content in a tiny viewport: would go below 25%, clamps.
        assert_eq!(Viewport::fit_scale(10000.0, 10000.0, 10.0, 10.0), MIN_SCALE);
    }

    #[test]
    fn fit_scale_degrades_to_default_on_non_positive_input() {
        assert_eq!(Viewport::fit_scale(0.0, 100.0, 100.0, 100.0), DEFAULT_SCALE);
        assert_eq!(Viewport::fit_scale(100.0, 0.0, 100.0, 100.0), DEFAULT_SCALE);
        assert_eq!(Viewport::fit_scale(100.0, 100.0, 0.0, 100.0), DEFAULT_SCALE);
        assert_eq!(Viewport::fit_scale(100.0, 100.0, 100.0, 0.0), DEFAULT_SCALE);
        assert_eq!(
            Viewport::fit_scale(-1.0, 100.0, 100.0, 100.0),
            DEFAULT_SCALE
        );
    }

    #[test]
    fn margin_zoom_correction_scales_with_the_viewport_axis() {
        // Zooming in from 1x to 2x adds one viewport axis; zooming out
        // from 2x to 1x subtracts half of it; no scale change adds nothing.
        assert_eq!(Viewport::margin_zoom_correction(800.0, 1.0, 2.0), 800.0);
        assert_eq!(Viewport::margin_zoom_correction(800.0, 2.0, 1.0), -400.0);
        assert_eq!(Viewport::margin_zoom_correction(1000.0, 2.0, 1.0), -500.0);
        assert_eq!(Viewport::margin_zoom_correction(600.0, 1.0, 1.0), 0.0);
        assert_eq!(Viewport::margin_zoom_correction(800.0, 0.0, 2.0), 0.0);
        assert_eq!(Viewport::margin_zoom_correction(800.0, -1.0, 2.0), 0.0);
    }

    #[test]
    fn fit_applies_and_clamps() {
        let mut v = Viewport::new();
        assert_eq!(v.fit(1600.0, 1200.0, 800.0, 600.0), 0.5);
        assert_eq!(v.scale(), 0.5);
    }

    #[test]
    fn anchor_preserving_offset_keeps_center_when_geometry_permits() {
        // Viewport 800x600, scrolled to offset (-100, -50) at scale 1.0.
        // The center content point is (400-(-100))/1 = 500, (300-(-50))/1 = 350.
        // At scale 2.0, to keep (500, 350) at the center:
        // new_offset_x = 400 - 500*2 = -600, new_offset_y = 300 - 350*2 = -400.
        let (ox, oy) = Viewport::anchor_preserving_offset(1.0, 2.0, 800.0, 600.0, -100.0, -50.0);
        assert!((ox - (-600.0)).abs() < 0.001, "offset_x {ox}");
        assert!((oy - (-400.0)).abs() < 0.001, "offset_y {oy}");
    }

    #[test]
    fn anchor_preserving_offset_at_default_offset() {
        // No scroll (offset 0,0) at scale 1.0, viewport 800x600.
        // Center content is (400, 300). At scale 2.0:
        // new_offset = (400 - 400*2, 300 - 300*2) = (-400, -300).
        let (ox, oy) = Viewport::anchor_preserving_offset(1.0, 2.0, 800.0, 600.0, 0.0, 0.0);
        assert!((ox - (-400.0)).abs() < 0.001);
        assert!((oy - (-300.0)).abs() < 0.001);
    }

    #[test]
    fn anchor_preserving_offset_zoom_out() {
        // At scale 2.0, offset (-400, -300), viewport 800x600.
        // Center content is (400-(-400))/2 = 400, (300-(-300))/2 = 300.
        // At scale 1.0: new_offset = (400 - 400*1, 300 - 300*1) = (0, 0).
        let (ox, oy) = Viewport::anchor_preserving_offset(2.0, 1.0, 800.0, 600.0, -400.0, -300.0);
        assert!(ox.abs() < 0.001, "offset_x {ox}");
        assert!(oy.abs() < 0.001, "offset_y {oy}");
    }

    #[test]
    fn anchor_preserving_offset_handles_zero_old_scale() {
        let (ox, oy) = Viewport::anchor_preserving_offset(0.0, 2.0, 800.0, 600.0, -10.0, -20.0);
        assert_eq!((ox, oy), (-10.0, -20.0));
    }

    #[test]
    fn content_to_screen_and_back_are_inverses() {
        let mut v = Viewport::new();
        v.set_scale(2.0);
        let (sx, sy) = v.content_to_screen(100.0, 50.0, -30.0, -10.0);
        assert!((sx - 170.0).abs() < 0.001);
        assert!((sy - 90.0).abs() < 0.001);
        let (cx, cy) = v.screen_to_content(sx, sy, -30.0, -10.0);
        assert!((cx - 100.0).abs() < 0.001);
        assert!((cy - 50.0).abs() < 0.001);
    }

    #[test]
    fn screen_to_content_handles_zero_scale() {
        let mut v = Viewport::new();
        v.set_scale(0.0); // clamps to MIN_SCALE, but test the guard directly
        // Force an invalid scale through the struct (same module).
        v.scale = 0.0;
        let (cx, cy) = v.screen_to_content(100.0, 100.0, 0.0, 0.0);
        assert_eq!((cx, cy), (0.0, 0.0));
    }

    #[test]
    fn store_keys_state_by_board_path() {
        let mut store = ViewportStore::new();
        assert!(store.is_empty());
        assert_eq!(store.len(), 0);

        store.get_or_create("hello.board.json").set_scale(2.0);
        store.get_or_create("list.board.json").set_scale(0.5);
        assert_eq!(store.len(), 2);

        // Switching "tabs" (reading a different board) preserves both.
        assert_eq!(store.get_or_default("hello.board.json").scale(), 2.0);
        assert_eq!(store.get_or_default("list.board.json").scale(), 0.5);

        // A board with no stored state reads as default without creating it.
        assert_eq!(store.get_or_default("other.board.json").scale(), 1.0);
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn store_reset_clears_all_state() {
        let mut store = ViewportStore::new();
        store.get_or_create("a.board.json").set_scale(3.0);
        store.get_or_create("b.board.json").set_scale(0.25);
        assert_eq!(store.len(), 2);
        store.reset();
        assert!(store.is_empty());
        assert_eq!(store.len(), 0);
        // After reset, boards read as default again.
        assert_eq!(store.get_or_default("a.board.json").scale(), 1.0);
    }

    #[test]
    fn store_get_or_create_returns_the_same_viewport() {
        let mut store = ViewportStore::new();
        store.get_or_create("a.board.json").set_scale(2.0);
        let v = store.get_or_create("a.board.json");
        assert_eq!(v.scale(), 2.0);
        assert_eq!(store.len(), 1);
    }

    // Wave 7: arbitrary-anchor zoom, wheel/pinch delta policy, pan offset.

    #[test]
    fn anchor_preserving_offset_at_preserves_arbitrary_anchor() {
        // Viewport 800x600, offset (-100, -50) at scale 1.0.
        // Anchor at (200, 150) in viewport-local coords.
        // Anchor content = (200-(-100))/1 = 300, (150-(-50))/1 = 200.
        // At scale 2.0: new_offset = (200 - 300*2, 150 - 200*2) = (-400, -250).
        let (ox, oy) = Viewport::anchor_preserving_offset_at(1.0, 2.0, 200.0, 150.0, -100.0, -50.0);
        assert!((ox - (-400.0)).abs() < 0.001, "offset_x {ox}");
        assert!((oy - (-250.0)).abs() < 0.001, "offset_y {oy}");
    }

    #[test]
    fn anchor_preserving_offset_at_center_matches_center_wrapper() {
        // The center wrapper must equal anchor_at with center coords.
        let (ox1, oy1) = Viewport::anchor_preserving_offset(1.0, 2.0, 800.0, 600.0, -100.0, -50.0);
        let (ox2, oy2) =
            Viewport::anchor_preserving_offset_at(1.0, 2.0, 400.0, 300.0, -100.0, -50.0);
        assert!((ox1 - ox2).abs() < 0.001);
        assert!((oy1 - oy2).abs() < 0.001);
    }

    #[test]
    fn anchor_preserving_offset_at_handles_zero_old_scale() {
        let (ox, oy) = Viewport::anchor_preserving_offset_at(0.0, 2.0, 200.0, 150.0, -10.0, -20.0);
        assert_eq!((ox, oy), (-10.0, -20.0));
    }

    #[test]
    fn wheel_zoom_lines_scroll_up_zooms_in() {
        // Scroll up: negative delta.y (toward user) → zoom in.
        // -3 lines = -1 notch → factor 1 + 0.1 * 1 = 1.1.
        let s = Viewport::wheel_zoom_scale_lines(1.0, -3.0);
        assert!((s - 1.1).abs() < 0.001, "scale {s}");
        // Scroll down: positive delta.y → zoom out.
        // +3 lines = +1 notch → factor 1 + 0.1 * (-1) = 0.9.
        let s = Viewport::wheel_zoom_scale_lines(1.0, 3.0);
        assert!((s - 0.9).abs() < 0.001, "scale {s}");
    }

    #[test]
    fn wheel_zoom_lines_multiple_notches() {
        // -6 lines = -2 notches → factor 1 + 0.1 * 2 = 1.2.
        let s = Viewport::wheel_zoom_scale_lines(1.0, -6.0);
        assert!((s - 1.2).abs() < 0.001, "scale {s}");
        // +9 lines = +3 notches → factor 1 + 0.1 * (-3) = 0.7.
        let s = Viewport::wheel_zoom_scale_lines(1.0, 9.0);
        assert!((s - 0.7).abs() < 0.001, "scale {s}");
    }

    #[test]
    fn wheel_zoom_pixels_matches_lines_equivalent() {
        // 36 px = 1 notch, same as 3 lines.
        let s_px = Viewport::wheel_zoom_scale_pixels(1.0, -36.0);
        let s_lines = Viewport::wheel_zoom_scale_lines(1.0, -3.0);
        assert!(
            (s_px - s_lines).abs() < 0.001,
            "px {s_px} vs lines {s_lines}"
        );
        assert!((s_px - 1.1).abs() < 0.001, "scale {s_px}");
    }

    #[test]
    fn wheel_zoom_clamps_to_limits() {
        // Huge scroll up from max scale: clamps at MAX_SCALE.
        let s = Viewport::wheel_zoom_scale_lines(4.0, -300.0);
        assert_eq!(s, MAX_SCALE);
        // Huge scroll down from min scale: clamps at MIN_SCALE.
        let s = Viewport::wheel_zoom_scale_lines(0.25, 300.0);
        assert_eq!(s, MIN_SCALE);
    }

    #[test]
    fn pinch_zoom_positive_delta_zooms_in() {
        // delta 0.1 = +10%.
        let s = Viewport::pinch_zoom_scale(1.0, 0.1);
        assert!((s - 1.1).abs() < 0.001, "scale {s}");
        // delta -0.1 = -10%.
        let s = Viewport::pinch_zoom_scale(1.0, -0.1);
        assert!((s - 0.9).abs() < 0.001, "scale {s}");
    }

    #[test]
    fn pinch_zoom_clamps_to_limits() {
        let s = Viewport::pinch_zoom_scale(4.0, 1.0); // would be 8.0
        assert_eq!(s, MAX_SCALE);
        let s = Viewport::pinch_zoom_scale(0.25, -0.5); // would be 0.125
        assert_eq!(s, MIN_SCALE);
    }

    #[test]
    fn pinch_zoom_zero_delta_keeps_scale() {
        let s = Viewport::pinch_zoom_scale(1.5, 0.0);
        assert!((s - 1.5).abs() < 0.001, "scale {s}");
    }

    #[test]
    fn pan_offset_drag_right_makes_offset_less_negative() {
        // Offset (-100, -50), drag right by 30, down by 20.
        // Content moves right/down → offset becomes (-70, -30).
        let (ox, oy) = Viewport::pan_offset(-100.0, -50.0, 30.0, 20.0);
        assert!((ox - (-70.0)).abs() < 0.001, "offset_x {ox}");
        assert!((oy - (-30.0)).abs() < 0.001, "offset_y {oy}");
    }

    #[test]
    fn pan_offset_drag_left_makes_offset_more_negative() {
        // Offset (-100, -50), drag left by 30, up by 20.
        // Content moves left/up → offset becomes (-130, -70).
        let (ox, oy) = Viewport::pan_offset(-100.0, -50.0, -30.0, -20.0);
        assert!((ox - (-130.0)).abs() < 0.001, "offset_x {ox}");
        assert!((oy - (-70.0)).abs() < 0.001, "offset_y {oy}");
    }

    #[test]
    fn wheel_zoom_constants_are_consistent() {
        // 3 lines per notch, 36 px per notch → 12 px per line.
        assert_eq!(WHEEL_PIXELS_PER_NOTCH, WHEEL_LINES_PER_NOTCH * 12.0);
        // Step is a reasonable fraction.
        assert!(WHEEL_ZOOM_STEP_PER_NOTCH > 0.0 && WHEEL_ZOOM_STEP_PER_NOTCH < 0.5);
    }

    #[test]
    fn snap_painted_font_size_passes_whole_device_pixels_through() {
        // Exact device-pixel sizes are unchanged at 1x and 2x.
        assert_eq!(snap_painted_font_size_to_device_px(16.0, 1.0), 16.0);
        assert_eq!(snap_painted_font_size_to_device_px(16.0, 2.0), 16.0);
        // 13.5 logical px is exactly 27 device px at 2x.
        assert_eq!(snap_painted_font_size_to_device_px(13.5, 2.0), 13.5);
    }

    #[test]
    fn snap_painted_font_size_rounds_to_nearest_device_pixel() {
        // 1x window: the grid is whole logical px.
        assert_eq!(snap_painted_font_size_to_device_px(16.4, 1.0), 16.0);
        assert_eq!(snap_painted_font_size_to_device_px(16.6, 1.0), 17.0);
        // 2x window: the grid is half-logical-px (32.48 -> 32, 32.52 -> 33).
        assert_eq!(snap_painted_font_size_to_device_px(16.24, 2.0), 16.0);
        assert_eq!(snap_painted_font_size_to_device_px(16.26, 2.0), 16.5);
    }

    #[test]
    fn snap_painted_font_size_half_ties_round_toward_zero() {
        // Mirrors gpui-0.3.0 `round_half_toward_zero` (`Window::pixel_snap`):
        // exact .5 device-pixel ties round toward zero, never away.
        assert_eq!(snap_painted_font_size_to_device_px(20.25, 2.0), 20.0); // 40.5 -> 40
        assert_eq!(snap_painted_font_size_to_device_px(20.75, 2.0), 20.5); // 41.5 -> 41
        assert_eq!(snap_painted_font_size_to_device_px(16.5, 1.0), 16.0); // 16.5 -> 16
        assert_eq!(snap_painted_font_size_to_device_px(17.5, 1.0), 17.0); // 17.5 -> 17
    }

    #[test]
    fn snap_painted_font_size_guards_invalid_input() {
        // Zero/negative sizes, non-finite sizes and invalid scale factors
        // pass through unchanged.
        assert_eq!(snap_painted_font_size_to_device_px(0.0, 2.0), 0.0);
        assert_eq!(snap_painted_font_size_to_device_px(-3.2, 2.0), -3.2);
        assert_eq!(snap_painted_font_size_to_device_px(16.0, 0.0), 16.0);
        assert_eq!(snap_painted_font_size_to_device_px(16.0, -2.0), 16.0);
        assert!(snap_painted_font_size_to_device_px(f32::NAN, 2.0).is_nan());
        assert_eq!(snap_painted_font_size_to_device_px(16.0, f32::NAN), 16.0);
        assert_eq!(
            snap_painted_font_size_to_device_px(f32::INFINITY, 2.0),
            f32::INFINITY
        );
    }

    #[test]
    fn snap_painted_font_size_quantizes_a_zoom_sweep() {
        // Issue #62 acceptance proxy: across a continuous zoom sweep the
        // painted size takes only whole-device-pixel values, so the
        // distinct rasterization sizes (glyph-cache keys) are bounded by
        // the device-pixel range instead of one per zoom step.
        let mut distinct = std::collections::BTreeSet::new();
        for step in 0..=100 {
            let zoom = 1.0 + step as f32 * 0.01;
            let painted = snap_painted_font_size_to_device_px(16.0 * zoom, 2.0);
            let device = painted * 2.0;
            assert_eq!(
                device,
                device.round(),
                "zoom {zoom}: painted size {painted} is not on the device-pixel grid"
            );
            distinct.insert(device as i64);
        }
        // 16px at zoom 1.00..=2.00 on a 2x window spans device px 32..=64:
        // 33 distinct sizes instead of 101 continuous ones.
        assert_eq!(distinct.len(), 33, "distinct sizes: {distinct:?}");
    }
}
