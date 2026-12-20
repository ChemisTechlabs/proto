//! Single-owner scroll routing for the proto-canvas (Wave A2).
//!
//! Independent of GPUI event dispatch: holds the pure owner-selection
//! policy and the pure replication of GPUI's native per-axis scroll delta
//! distribution, so both are unit-testable without a window. The canvas
//! view (`src/canvas/mod.rs`) resolves VISIBLE hit-testing through GPUI's
//! own hit test (each scrollable container registers a hitbox at prepaint
//! via `OwnerHitbox`; `Hitbox::is_hovered_at` respects content masks —
//! ancestor clipping — and paint order with BlockMouse occlusion), passes
//! the hover results into [`select_owner`], and applies the resulting
//! delta to the selected owner's `ScrollHandle`.
//!
//! Policy (maintainer-approved, Wave A2): each physical scroll gesture has
//! exactly one owner, fixed by where the gesture starts:
//!
//! - `Ctrl`/`Cmd` + wheel keeps the existing board zoom precedence: the
//!   board owns the gesture when its visible region is under the pointer,
//!   never an inner frame scroller.
//! - Otherwise the topmost (latest painted) inner frame scroller whose
//!   visible region contains the pointer wins. Clipped-away content and
//!   lower z-order owners cannot capture the gesture.
//! - Otherwise, when the board's visible region is under the pointer, the
//!   board owns the gesture — this covers board background and
//!   non-scrolling frame content.
//! - Where nothing visible is under the pointer (app chrome or an
//!   occluded region) there is no owner and the event propagates.
//!
//! Owner selection is per-event position hit-testing. For touch pans GPUI
//! pins `ScrollEvent.position` to the pan start, so the whole gesture stays
//! with the container it began on; for pointer wheel/trackpad input the
//! pointer does not move during a gesture in practice. No gesture-start
//! latch is kept: GPUI exposes no reliable gesture-boundary signal for
//! pointer scrolls, and a latch could not be ended correctly either.
//!
//! [`native_axis_delta`] replicates GPUI's native per-axis distribution
//! exactly (gpui-0.3.0 `src/elements/div.rs:3478-3502`) under the
//! repository's current style defaults `restrict_scroll_to_axis = false`
//! and `allow_concurrent_scroll = false`: single-axis scrollers receive
//! the other axis's delta as a fallback, and when both axes would move
//! the smaller component is zeroed (a tie zeroes x). The router must
//! match this so manual routing is behavior-identical to native scrolling.

use super::frame_render::OverflowMode;

/// The selected owner of one scroll gesture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollOwner {
    /// The outer board scroll area.
    Board,
    /// An inner frame scroller, by registry key.
    Inner(String),
}

/// Select the single owner of a scroll gesture.
///
/// `board_hovered` is whether the board scroll area's visible region
/// contains the event position (GPUI hit test). `hovered_inners` lists
/// the inner frame scrollers whose visible regions contain the position,
/// as `(registry key, prepaint sequence)` pairs; the sequence records
/// paint order (higher = later painted = topmost). Clipping and z-order
/// are already resolved by GPUI's hit test before this function runs, so
/// this policy is pure:
///
/// - with `zoom_modifier` (Ctrl/Cmd + wheel) the board owns the gesture,
///   but only while its visible region is under the pointer;
/// - otherwise the topmost hovered inner scroller wins;
/// - otherwise the board owns the gesture while its visible region is
///   under the pointer;
/// - otherwise there is no owner (`None`) and the event propagates.
pub fn select_owner(
    zoom_modifier: bool,
    board_hovered: bool,
    hovered_inners: &[(String, u64)],
) -> Option<ScrollOwner> {
    if zoom_modifier {
        return board_hovered.then_some(ScrollOwner::Board);
    }
    if let Some((key, _)) = hovered_inners.iter().max_by_key(|(_, sequence)| *sequence) {
        return Some(ScrollOwner::Inner(key.clone()));
    }
    board_hovered.then_some(ScrollOwner::Board)
}

/// Replicate GPUI's native per-axis delta distribution exactly
/// (gpui-0.3.0 `src/elements/div.rs:3478-3502`) with the current style
/// defaults `restrict_scroll_to_axis = false` and
/// `allow_concurrent_scroll = false`:
///
/// - an axis that does not scroll receives zero;
/// - a single-axis scroller receives the OTHER axis's delta as a fallback
///   (a horizontal wheel scrolls a vertical-only container vertically);
/// - when both axes would move (both-axes scroller, diagonal delta), the
///   smaller component is zeroed and a tie zeroes x.
///
/// `delta_x`/`delta_y` are pixel deltas (`ScrollDelta::pixel_delta`).
pub fn native_axis_delta(mode: OverflowMode, delta_x: f32, delta_y: f32) -> (f32, f32) {
    let scroll_x = matches!(mode, OverflowMode::ScrollX | OverflowMode::ScrollBoth);
    let scroll_y = matches!(mode, OverflowMode::ScrollY | OverflowMode::ScrollBoth);
    let mut dx = if scroll_x && delta_x != 0.0 {
        delta_x
    } else if scroll_x && !scroll_y {
        delta_y
    } else {
        0.0
    };
    let mut dy = if scroll_y && delta_y != 0.0 {
        delta_y
    } else if scroll_y && !scroll_x {
        delta_x
    } else {
        0.0
    };
    if dx != 0.0 && dy != 0.0 {
        if dx.abs() > dy.abs() {
            dy = 0.0;
        } else {
            dx = 0.0;
        }
    }
    (dx, dy)
}

/// Compute the new offset: `offset + delta` clamped into GPUI's
/// `[-max_offset, 0]` range, the range `clamp_scroll_position` enforces at
/// prepaint (gpui-0.3.0 `src/elements/div.rs:2595-2599`). `max` components
/// are `ScrollHandle::max_offset()` (non-negative).
pub fn clamped_offset(offset: (f32, f32), delta: (f32, f32), max: (f32, f32)) -> (f32, f32) {
    (
        (offset.0 + delta.0).clamp(-max.0, 0.0),
        (offset.1 + delta.1).clamp(-max.1, 0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inner(key: &str, sequence: u64) -> (String, u64) {
        (key.to_string(), sequence)
    }

    // --- owner selection (visible hit-test results are the inputs) ---

    #[test]
    fn nothing_hovered_selects_none() {
        assert_eq!(select_owner(false, false, &[]), None);
    }

    #[test]
    fn board_hovered_without_inner_selects_board() {
        assert_eq!(
            select_owner(false, true, &[]),
            Some(ScrollOwner::Board),
            "board background and non-scrolling frame content"
        );
    }

    #[test]
    fn hovered_inner_selects_inner_over_board() {
        assert_eq!(
            select_owner(false, true, &[inner("a", 1)]),
            Some(ScrollOwner::Inner("a".to_string())),
            "an inner scroller under the pointer owns the gesture"
        );
    }

    #[test]
    fn topmost_hovered_inner_wins_by_sequence() {
        // Two overlapping scrollers: the later painted (higher sequence)
        // is on top and must win regardless of key order.
        let inners = [inner("z-bottom", 1), inner("a-top", 2)];
        assert_eq!(
            select_owner(false, true, &inners),
            Some(ScrollOwner::Inner("a-top".to_string())),
            "paint order, not key order, decides z-order"
        );
        let inners = [inner("a-bottom", 5), inner("z-top", 9)];
        assert_eq!(
            select_owner(false, true, &inners),
            Some(ScrollOwner::Inner("z-top".to_string())),
        );
    }

    #[test]
    fn inner_hovered_without_board_still_selects_inner() {
        // An overlay can occlude the board hitbox while a scroller painted
        // above it stays hovered: the visible topmost component owns.
        assert_eq!(
            select_owner(false, false, &[inner("a", 1)]),
            Some(ScrollOwner::Inner("a".to_string()))
        );
    }

    #[test]
    fn zoom_modifier_selects_board_only_while_board_hovered() {
        assert_eq!(
            select_owner(true, true, &[inner("a", 1)]),
            Some(ScrollOwner::Board),
            "Ctrl/Cmd + wheel keeps board zoom precedence over inners"
        );
        assert_eq!(
            select_owner(true, false, &[inner("a", 1)]),
            None,
            "zoom outside the board's visible region propagates"
        );
        assert_eq!(select_owner(true, false, &[]), None);
    }

    // --- native axis replication ---

    #[test]
    fn both_axes_pure_axis_delta_passes_through() {
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollBoth, 0.0, -30.0),
            (0.0, -30.0)
        );
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollBoth, 25.0, 0.0),
            (25.0, 0.0)
        );
    }

    #[test]
    fn both_axes_diagonal_zeroes_smaller_component() {
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollBoth, 10.0, -30.0),
            (0.0, -30.0),
            "|dy| > |dx|: x is zeroed"
        );
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollBoth, 30.0, -10.0),
            (30.0, 0.0),
            "|dx| > |dy|: y is zeroed"
        );
    }

    #[test]
    fn both_axes_tie_zeroes_x() {
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollBoth, 20.0, -20.0),
            (0.0, -20.0),
            "tie zeroes x (gpui div.rs:3496-3502)"
        );
    }

    #[test]
    fn single_axis_receives_cross_axis_fallback() {
        // Vertical-only scroller: horizontal wheel delta lands on y
        // (gpui div.rs:3489-3493 fallback arm).
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollY, 25.0, 0.0),
            (0.0, 25.0)
        );
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollY, 0.0, -30.0),
            (0.0, -30.0)
        );
        // Horizontal-only scroller: vertical wheel delta lands on x.
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollX, 0.0, -30.0),
            (-30.0, 0.0)
        );
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollX, 25.0, 0.0),
            (25.0, 0.0)
        );
    }

    #[test]
    fn single_axis_ignores_own_axis_zero_delta_other_axis() {
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollY, 0.0, 0.0),
            (0.0, 0.0)
        );
        // ScrollBoth with delta.x == 0: x stays 0 (no fallback while the
        // other axis also scrolls — gpui div.rs:3480-3485 guard).
        assert_eq!(
            native_axis_delta(OverflowMode::ScrollBoth, 0.0, -30.0),
            (0.0, -30.0)
        );
    }

    // --- clamping ---

    #[test]
    fn clamped_offset_clamps_to_negative_max_and_zero() {
        assert_eq!(
            clamped_offset((0.0, 0.0), (0.0, -30.0), (100.0, 80.0)),
            (0.0, -30.0)
        );
        assert_eq!(
            clamped_offset((0.0, -70.0), (0.0, -30.0), (100.0, 80.0)),
            (0.0, -80.0),
            "clamped at -max_offset (inner limit)"
        );
        assert_eq!(
            clamped_offset((0.0, -10.0), (0.0, 30.0), (100.0, 80.0)),
            (0.0, 0.0),
            "clamped at 0 (top)"
        );
        assert_eq!(
            clamped_offset((-50.0, -10.0), (-30.0, 0.0), (100.0, 80.0)),
            (-80.0, -10.0)
        );
    }
}
