//! Single-owner scroll routing for the proto-canvas (Wave A2).
//!
//! Independent of GPUI event dispatch: holds the pure owner-selection
//! policy and the pure replication of GPUI's native per-axis scroll delta
//! distribution, so both are unit-testable without a window. The canvas
//! view (`src/canvas/mod.rs`) resolves VISIBLE hit-testing through GPUI's
//! own hit test (the board scroll area registers a hitbox at prepaint
//! via `OwnerHitbox`; inner frame scrollers register through the canvas
//! engine's scroller prepaint via `OwnerHitState::register` — the same
//! helper, since the legacy Div emitter was deleted;
//! `Hitbox::is_hovered_at` respects content masks — ancestor clipping —
//! and paint order with BlockMouse occlusion), passes
//! the hover results into [`select_owner`], and applies the resulting
//! delta to the selected owner's `ScrollHandle`. Since issue #46 step 2
//! the fullscreen frame window (`src/canvas/fullscreen.rs`) runs the same
//! policy over its OWN scroll registry with `board_hovered = false` (no
//! board pan exists in that window): play-active inner scrollers capture
//! gestures there too, and everything else propagates untouched.
//!
//! Policy (maintainer-approved, Wave A2 + axis-aware routing): each
//! physical scroll gesture has exactly one owner, fixed by where the
//! gesture starts and by which axis the gesture moves:
//!
//! - `Ctrl`/`Cmd` + wheel keeps the existing board zoom precedence: the
//!   board owns the gesture when its visible region is under the pointer,
//!   never an inner frame scroller.
//! - Play gate (issue #42): an inner scroller whose owning placement's
//!   play (preview mode) is INACTIVE cannot capture — with play inactive,
//!   scroll gestures over a frame fall through to the board pan; with
//!   play active, the rules below apply unchanged. Play is a
//!   preview-mode toggle ([`super::player::FrameViewStore`]), not an
//!   animation transport; the same gate is reserved for animations later.
//! - Otherwise the topmost (latest painted) inner frame scroller whose
//!   visible region contains the pointer AND whose overflow axis can
//!   handle the gesture's primary axis wins. A single-axis scroller
//!   (vertical-only or horizontal-only) is skipped when the gesture's
//!   primary axis is orthogonal to its scroll axis — vertical-only
//!   scrollers do not capture horizontal board pans, and horizontal-only
//!   scrollers do not capture vertical board pans. The board owns the
//!   gesture in that case. Clipped-away content and lower z-order
//!   owners cannot capture the gesture.
//! - Zero-range rule: an owner whose effective max offset is ZERO on the
//!   gesture's primary axis cannot move at all, so it must NOT consume
//!   the event — selection falls through to the next candidate (an outer
//!   scrollable ancestor) or to the board pan. Without this rule a
//!   zero-range scroller (a hug-height scroller whose viewport equals its
//!   content height) would swallow every wheel gesture over it and block
//!   board panning. Owners with a real range keep the latch and
//!   topmost-wins semantics unchanged.
//! - Otherwise, when the board's visible region is under the pointer, the
//!   board owns the gesture — this covers board background and
//!   non-scrolling frame content.
//! - Where nothing visible is under the pointer (app chrome or an
//!   occluded region) there is no owner and the event propagates.
//!
//! Owner selection within this module is per-event position hit-testing;
//! the canvas view (`src/canvas/mod.rs`) adds a gesture-start latch on
//! top: the owner selected at the first event of a non-zoom scroll
//! gesture is kept fixed for the whole gesture, so content moving under
//! the pointer cannot change the owner mid-gesture. The latch expires
//! after a timeout of inactivity, on a zero-delta event, or on a zoom
//! modifier. This module stays pure (no time, no latch state) so owner
//! selection remains unit-testable without a window.
//!
//! [`native_axis_delta`] replicates GPUI's native per-axis distribution
//! exactly (gpui-0.3.0 `src/elements/div.rs:3478-3502`) under the
//! repository's current style defaults `restrict_scroll_to_axis = false`
//! and `allow_concurrent_scroll = false`: single-axis scrollers receive
//! the other axis's delta as a fallback, and when both axes would move
//! the smaller component is zeroed (a tie zeroes x). INNER scrollers must
//! match this so manual routing is behavior-identical to native scrolling
//! for inner content. The BOARD deliberately diverges: [`board_pan_delta`]
//! applies the full transversal trackpad vector — both axes concurrently —
//! because the board is a free two-axis canvas, not a native-style
//! scroller.

use super::frame_plan::OverflowMode;

/// The selected owner of one scroll gesture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollOwner {
    /// The outer board scroll area.
    Board,
    /// An inner frame scroller, by registry key.
    Inner(String),
}

/// One hovered inner scroller candidate. The sequence records paint
/// order (higher = later painted = topmost); the max offset is `(x, y)`
/// in px (>= 0 per axis), read from the registry entry's effective max
/// offset ([`super::frame_plan::FrameScrollEntry`]) at event time.
/// `play_active` is the owning placement's preview-mode state (issue
/// #42, [`super::player::FrameViewStore`]): with play INACTIVE the
/// candidate is skipped so the gesture falls through to the board pan;
/// with play ACTIVE the current routing rules apply unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct InnerCandidate {
    /// The scroller's registry key.
    pub key: String,
    /// Prepaint sequence (higher = later painted = topmost).
    pub sequence: u64,
    /// The scroller's overflow axis.
    pub mode: OverflowMode,
    /// Effective max offset `(x, y)` in px (>= 0 per axis).
    pub max_offset: (f32, f32),
    /// Whether the owning placement's play (preview mode) is active.
    pub play_active: bool,
}

/// Select the single owner of a scroll gesture.
///
/// `board_hovered` is whether the board scroll area's visible region
/// contains the event position (GPUI hit test). `hovered_inners` lists
/// the inner frame scrollers whose visible regions contain the position
/// (see [`InnerCandidate`]). `delta_x`/`delta_y` are the pixel deltas of
/// the gesture. Clipping and z-order are already resolved by GPUI's hit
/// test before this function runs, so this policy is pure:
///
/// - with `zoom_modifier` (Ctrl/Cmd + wheel) the board owns the gesture,
///   but only while its visible region is under the pointer;
/// - play gate (issue #42): a candidate whose owning placement's play
///   (preview mode) is INACTIVE is skipped — with play inactive, scroll
///   gestures over a frame fall through to the board pan; with play
///   ACTIVE the rules below apply unchanged. Like every skip rule,
///   selection falls through to the next candidate (an outer scrollable
///   ancestor, or a scroller of a different placement whose play is
///   active) or to the board;
/// - otherwise the topmost hovered inner scroller that CAN handle the
///   gesture's primary axis wins. A single-axis scroller (ScrollY or
///   ScrollX) cannot handle a primary-axis delta on the other axis:
///   vertical-only scrollers ignore horizontal pans and horizontal-only
///   scrollers ignore vertical pans. Such incompatible scrollers are
///   skipped, and the board owns the gesture instead;
/// - zero-range rule: a candidate whose effective max offset is zero on
///   the gesture's primary axis cannot move, so it is skipped like an
///   incompatible one — selection falls through to the next candidate
///   (an outer scrollable ancestor) or to the board. A scroller with a
///   real range on the primary axis keeps topmost-wins;
/// - otherwise the board owns the gesture while its visible region is
///   under the pointer;
/// - otherwise there is no owner (`None`) and the event propagates.
pub fn select_owner(
    zoom_modifier: bool,
    board_hovered: bool,
    hovered_inners: &[InnerCandidate],
    delta_x: f32,
    delta_y: f32,
) -> Option<ScrollOwner> {
    if zoom_modifier {
        return board_hovered.then_some(ScrollOwner::Board);
    }
    // The gesture's primary axis: the axis with the larger absolute
    // delta. A tie (or a zero delta on both axes) defaults to vertical,
    // matching `native_axis_delta`/GPUI: a tie zeroes x, so y survives.
    let primary_horizontal = delta_x.abs() > delta_y.abs();
    // Walk hovered inners from topmost (highest sequence) to bottommost,
    // picking the first one whose placement's play is ACTIVE, whose
    // overflow axis can handle the primary axis of the delta AND that
    // has a real scroll range on that axis. Play-inactive candidates are
    // skipped (issue #42: with play inactive the gesture falls through
    // to the board pan); single-axis scrollers are skipped when the
    // primary axis is orthogonal to their scroll axis; zero-range
    // scrollers are skipped because they cannot consume the gesture (the
    // event would be swallowed with no movement, blocking the board pan).
    let mut sorted: Vec<&InnerCandidate> = hovered_inners.iter().collect();
    sorted.sort_by_key(|candidate| std::cmp::Reverse(candidate.sequence));
    for candidate in sorted {
        // Issue #42 play gate: preview mode inactive → the frame's inner
        // scrollers do not capture; the gesture falls through.
        if !candidate.play_active {
            continue;
        }
        let can_handle = match candidate.mode {
            OverflowMode::ScrollBoth => true,
            OverflowMode::ScrollY => !primary_horizontal,
            OverflowMode::ScrollX => primary_horizontal,
            OverflowMode::ClipBoth => false,
        };
        if !can_handle {
            continue;
        }
        // The axis the owner would actually move: single-axis scrollers
        // passed the compatibility check above, and a both-axes scroller
        // moves only the primary axis (`native_axis_delta` zeroes the
        // smaller component), so the primary axis is the gesture axis.
        let range = if primary_horizontal {
            candidate.max_offset.0
        } else {
            candidate.max_offset.1
        };
        if range <= 0.0 {
            continue;
        }
        return Some(ScrollOwner::Inner(candidate.key.clone()));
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
///
/// Note: with the axis-aware [`select_owner`], routed events never deliver
/// an orthogonal-primary delta to a single-axis owner (the board owns
/// those instead). The cross-axis fallback above only matters for events
/// that propagate untouched to GPUI's native handlers.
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

/// Transversal board-pan policy: the board follows the FULL trackpad
/// vector — `delta_x` and `delta_y` concurrently, both returned unchanged.
///
/// This is the deliberate divergence from [`native_axis_delta`], which
/// inner scrollers keep using to stay behavior-identical to native GPUI
/// scrolling (diagonal smaller component zeroed, a tie zeroing x). The
/// board is a free two-axis canvas, so a diagonal trackpad scroll pans it
/// on BOTH axes at once instead of locking to the primary axis. Per-axis
/// clamping to `[-max_offset, 0]` still applies afterwards via
/// [`clamped_offset`], so one axis may sit at its limit while the other
/// keeps moving.
pub fn board_pan_delta(delta_x: f32, delta_y: f32) -> (f32, f32) {
    (delta_x, delta_y)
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

/// Whether applying `new` changes the EFFECTIVE (clamped) scroll offset
/// compared to `current`. Both offsets are clamped into GPUI's
/// `[-max, 0]` range per axis (the range `clamp_scroll_position`
/// enforces at prepaint) and compared with exact `f32` equality; the
/// offset effectively changed when either axis differs.
///
/// Issue #60 dedupe: `ScrollHandle::set_offset` is a bare write and
/// prepaint re-clamps the shared offset in place, so a scroll/pan delta
/// that leaves the clamped offset unchanged (e.g. wheeling further past
/// a limit already reached) needs no `cx.notify()` frame. Callers that
/// write UNCLAMPED values (the drag-pan path) must skip the `set_offset`
/// write as well when this returns false: prepaint's in-place clamp only
/// runs on frames that actually happen, so an unchanged-but-unclamped
/// write would let an out-of-range offset persist in the handle across
/// frames (render code reads the RAW stored offset).
pub fn offset_effectively_changed(current: (f32, f32), new: (f32, f32), max: (f32, f32)) -> bool {
    let clamp = |offset: (f32, f32)| clamped_offset(offset, (0.0, 0.0), max);
    clamp(current) != clamp(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inner(key: &str, sequence: u64, mode: OverflowMode) -> InnerCandidate {
        // A scroller with a real range on both axes (100px each) and
        // play ACTIVE (the pre-issue-#42 routing semantics: play active
        // leaves the current routing rules unchanged).
        inner_play(key, sequence, mode, true)
    }

    fn inner_with_max(
        key: &str,
        sequence: u64,
        mode: OverflowMode,
        max_offset: (f32, f32),
    ) -> InnerCandidate {
        InnerCandidate {
            key: key.to_string(),
            sequence,
            mode,
            max_offset,
            play_active: true,
        }
    }

    fn inner_play(
        key: &str,
        sequence: u64,
        mode: OverflowMode,
        play_active: bool,
    ) -> InnerCandidate {
        InnerCandidate {
            key: key.to_string(),
            sequence,
            mode,
            max_offset: (100.0, 100.0),
            play_active,
        }
    }

    // --- owner selection (visible hit-test results are the inputs) ---

    #[test]
    fn nothing_hovered_selects_none() {
        assert_eq!(select_owner(false, false, &[], 0.0, 0.0), None);
    }

    #[test]
    fn board_hovered_without_inner_selects_board() {
        assert_eq!(
            select_owner(false, true, &[], 0.0, -30.0),
            Some(ScrollOwner::Board),
            "board background and non-scrolling frame content"
        );
    }

    #[test]
    fn hovered_inner_selects_inner_over_board() {
        assert_eq!(
            select_owner(
                false,
                true,
                &[inner("a", 1, OverflowMode::ScrollBoth)],
                0.0,
                -30.0
            ),
            Some(ScrollOwner::Inner("a".to_string())),
            "an inner scroller under the pointer owns the gesture"
        );
    }

    #[test]
    fn topmost_hovered_inner_wins_by_sequence() {
        // Two overlapping scrollers: the later painted (higher sequence)
        // is on top and must win regardless of key order.
        let inners = [
            inner("z-bottom", 1, OverflowMode::ScrollBoth),
            inner("a-top", 2, OverflowMode::ScrollBoth),
        ];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Inner("a-top".to_string())),
            "paint order, not key order, decides z-order"
        );
        let inners = [
            inner("a-bottom", 5, OverflowMode::ScrollBoth),
            inner("z-top", 9, OverflowMode::ScrollBoth),
        ];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Inner("z-top".to_string())),
        );
    }

    #[test]
    fn inner_hovered_without_board_still_selects_inner() {
        // An overlay can occlude the board hitbox while a scroller painted
        // above it stays hovered: the visible topmost component owns.
        assert_eq!(
            select_owner(
                false,
                false,
                &[inner("a", 1, OverflowMode::ScrollBoth)],
                0.0,
                -30.0
            ),
            Some(ScrollOwner::Inner("a".to_string()))
        );
    }

    #[test]
    fn zoom_modifier_selects_board_only_while_board_hovered() {
        assert_eq!(
            select_owner(
                true,
                true,
                &[inner("a", 1, OverflowMode::ScrollBoth)],
                0.0,
                -30.0
            ),
            Some(ScrollOwner::Board),
            "Ctrl/Cmd + wheel keeps board zoom precedence over inners"
        );
        assert_eq!(
            select_owner(
                true,
                false,
                &[inner("a", 1, OverflowMode::ScrollBoth)],
                0.0,
                -30.0
            ),
            None,
            "zoom outside the board's visible region propagates"
        );
        assert_eq!(select_owner(true, false, &[], 0.0, -30.0), None);
    }

    // --- axis compatibility: single-axis scrollers skip orthogonal deltas ---

    #[test]
    fn vertical_only_scroller_ignores_horizontal_pan() {
        // A vertical-only scroller under the pointer must NOT capture a
        // horizontal board pan; the board owns the gesture instead.
        let inners = [inner("v", 1, OverflowMode::ScrollY)];
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Board),
            "horizontal delta over a ScrollY scroller goes to the board"
        );
    }

    #[test]
    fn vertical_only_scroller_handles_vertical_delta() {
        let inners = [inner("v", 1, OverflowMode::ScrollY)];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Inner("v".to_string())),
            "vertical delta over a ScrollY scroller stays with the scroller"
        );
    }

    #[test]
    fn horizontal_only_scroller_ignores_vertical_pan() {
        let inners = [inner("h", 1, OverflowMode::ScrollX)];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "vertical delta over a ScrollX scroller goes to the board"
        );
    }

    #[test]
    fn horizontal_only_scroller_handles_horizontal_delta() {
        let inners = [inner("h", 1, OverflowMode::ScrollX)];
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Inner("h".to_string())),
            "horizontal delta over a ScrollX scroller stays with the scroller"
        );
    }

    #[test]
    fn diagonal_delta_primary_axis_decides() {
        // |dx| > |dy|: primary axis is horizontal -> ScrollY is skipped.
        let inners = [inner("v", 1, OverflowMode::ScrollY)];
        assert_eq!(
            select_owner(false, true, &inners, 30.0, -10.0),
            Some(ScrollOwner::Board),
            "horizontal-primary diagonal over ScrollY goes to the board"
        );
        // |dy| > |dx|: primary axis is vertical -> ScrollY handles it.
        assert_eq!(
            select_owner(false, true, &inners, 10.0, -30.0),
            Some(ScrollOwner::Inner("v".to_string())),
            "vertical-primary diagonal over ScrollY stays with the scroller"
        );
    }

    #[test]
    fn tie_delta_primary_axis_is_vertical() {
        // |dx| == |dy|: the primary axis is VERTICAL, matching
        // `native_axis_delta`/GPUI (a tie zeroes x, so y survives).
        // A ScrollY scroller accepts the tie; a ScrollX scroller is
        // skipped and the board owns the gesture.
        let inners = [inner("v", 1, OverflowMode::ScrollY)];
        assert_eq!(
            select_owner(false, true, &inners, 20.0, -20.0),
            Some(ScrollOwner::Inner("v".to_string())),
            "tie is vertical-primary: ScrollY handles it"
        );
        let inners = [inner("h", 1, OverflowMode::ScrollX)];
        assert_eq!(
            select_owner(false, true, &inners, 20.0, -20.0),
            Some(ScrollOwner::Board),
            "tie is vertical-primary: ScrollX is skipped, the board owns"
        );
    }

    #[test]
    fn topmost_compatible_inner_wins_over_incompatible() {
        // The topmost scroller is ScrollY (incompatible with horizontal
        // delta); the one below is ScrollBoth (compatible). The compatible
        // one wins.
        let inners = [
            inner("both", 1, OverflowMode::ScrollBoth),
            inner("vertical", 2, OverflowMode::ScrollY),
        ];
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Inner("both".to_string())),
            "skip the incompatible topmost ScrollY, pick the compatible ScrollBoth below"
        );
    }

    #[test]
    fn all_inners_incompatible_falls_back_to_board() {
        let inners = [
            inner("v1", 1, OverflowMode::ScrollY),
            inner("v2", 2, OverflowMode::ScrollY),
        ];
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Board),
            "no compatible inner: the board owns the horizontal pan"
        );
    }

    #[test]
    fn clip_both_is_never_an_owner() {
        let inners = [inner("clip", 1, OverflowMode::ClipBoth)];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "ClipBoth scrollers never capture gestures"
        );
    }

    // --- zero-range rule: an owner that cannot move must not consume ---

    #[test]
    fn zero_range_inner_on_gesture_axis_falls_through_to_board() {
        // A vertical scroller whose content fits its viewport (max y = 0)
        // must not swallow the wheel: the board pans instead.
        let inners = [inner_with_max("flat", 1, OverflowMode::ScrollY, (0.0, 0.0))];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "zero-range scroller does not consume; the board owns the gesture"
        );
    }

    #[test]
    fn zero_range_inner_without_board_selects_none() {
        let inners = [inner_with_max("flat", 1, OverflowMode::ScrollY, (0.0, 0.0))];
        assert_eq!(
            select_owner(false, false, &inners, 0.0, -30.0),
            None,
            "no ranged owner and no board under the pointer: propagates"
        );
    }

    #[test]
    fn zero_range_topmost_falls_through_to_ranged_lower_inner() {
        // The topmost scroller is zero-range; the outer ancestor below it
        // has a real range and owns the gesture (scroll chaining through
        // owner selection, not event propagation).
        let inners = [
            inner_with_max("outer", 1, OverflowMode::ScrollY, (0.0, 50.0)),
            inner_with_max("flat-top", 2, OverflowMode::ScrollY, (0.0, 0.0)),
        ];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Inner("outer".to_string())),
            "skip the zero-range topmost, pick the ranged ancestor below"
        );
    }

    #[test]
    fn zero_range_on_orthogonal_axis_still_owns() {
        // A both-axes scroller with range only on y still owns a vertical
        // gesture; the same scroller cannot own a horizontal one.
        let inners = [inner_with_max(
            "y-only-range",
            1,
            OverflowMode::ScrollBoth,
            (0.0, 50.0),
        )];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Inner("y-only-range".to_string())),
            "vertical gesture over a scroller with vertical range"
        );
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Board),
            "horizontal gesture: the x range is zero, the board owns"
        );
        let inners = [inner_with_max(
            "x-only-range",
            1,
            OverflowMode::ScrollBoth,
            (50.0, 0.0),
        )];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "vertical gesture: the y range is zero, the board owns"
        );
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Inner("x-only-range".to_string())),
            "horizontal gesture over a scroller with horizontal range"
        );
    }

    #[test]
    fn zero_range_horizontal_scroller_skips_horizontal_gesture() {
        let inners = [inner_with_max(
            "flat-x",
            1,
            OverflowMode::ScrollX,
            (0.0, 0.0),
        )];
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Board),
            "zero x range: a horizontal wheel pan goes to the board"
        );
    }

    #[test]
    fn zoom_modifier_ignores_inner_range() {
        // The zoom path never consults inner candidates, ranged or not.
        let inners = [inner_with_max("flat", 1, OverflowMode::ScrollY, (0.0, 0.0))];
        assert_eq!(
            select_owner(true, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "Ctrl/Cmd + wheel keeps board zoom precedence"
        );
    }

    // --- issue #42 play gate: preview mode inactive falls through ---

    #[test]
    fn play_inactive_inner_falls_through_to_board() {
        // Issue #42: with play INACTIVE, scroll gestures over a frame
        // fall through to the board pan — the inner scroller is skipped
        // even though it could handle the gesture.
        let inners = [inner_play("a", 1, OverflowMode::ScrollBoth, false)];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "play inactive: the board owns the gesture over the frame"
        );
    }

    #[test]
    fn play_active_inner_owns_the_gesture() {
        // Issue #42: with play ACTIVE the current routing applies
        // unchanged — the topmost compatible ranged inner wins.
        let inners = [inner_play("a", 1, OverflowMode::ScrollBoth, true)];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Inner("a".to_string())),
            "play active: the inner scroller owns the gesture"
        );
    }

    #[test]
    fn play_inactive_inner_without_board_selects_none() {
        let inners = [inner_play("a", 1, OverflowMode::ScrollBoth, false)];
        assert_eq!(
            select_owner(false, false, &inners, 0.0, -30.0),
            None,
            "play inactive and no board under the pointer: propagates"
        );
    }

    #[test]
    fn play_inactive_topmost_falls_through_to_play_active_lower() {
        // The skip rule falls through to the NEXT candidate: the topmost
        // scroller's placement is inactive, the lower one's is active.
        let inners = [
            inner_play("active-lower", 1, OverflowMode::ScrollBoth, true),
            inner_play("inactive-top", 2, OverflowMode::ScrollBoth, false),
        ];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Inner("active-lower".to_string())),
            "skip the play-inactive topmost, pick the play-active below"
        );
    }

    #[test]
    fn play_gate_composes_with_axis_and_zero_range_rules() {
        // Play active does not rescue an incompatible or zero-range
        // scroller; play inactive skips before any other rule matters.
        let inners = [inner_play("v", 1, OverflowMode::ScrollY, true)];
        assert_eq!(
            select_owner(false, true, &inners, 30.0, 0.0),
            Some(ScrollOwner::Board),
            "play active ScrollY still ignores horizontal pans"
        );
        let inners = [InnerCandidate {
            key: "flat".to_string(),
            sequence: 1,
            mode: OverflowMode::ScrollY,
            max_offset: (0.0, 0.0),
            play_active: true,
        }];
        assert_eq!(
            select_owner(false, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "play active zero-range scroller still falls through"
        );
    }

    #[test]
    fn zoom_modifier_ignores_the_play_gate() {
        // The zoom path never consults inner candidates, whatever their
        // play state.
        let inners = [
            inner_play("a", 1, OverflowMode::ScrollBoth, false),
            inner_play("b", 2, OverflowMode::ScrollBoth, true),
        ];
        assert_eq!(
            select_owner(true, true, &inners, 0.0, -30.0),
            Some(ScrollOwner::Board),
            "Ctrl/Cmd + wheel keeps board zoom precedence"
        );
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
        // (gpui div.rs:3489-3493 fallback arm). Note: with the axis-aware
        // owner selection, horizontal deltas never reach a ScrollY owner;
        // this function still replicates GPUI's native distribution for
        // events that propagate untouched.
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

    // --- transversal board pan ---

    #[test]
    fn board_pan_delta_diagonal_keeps_both_components() {
        // Unlike `native_axis_delta(ScrollBoth, ..)`, which zeroes the
        // smaller component, the board follows the full vector.
        assert_eq!(board_pan_delta(10.0, -30.0), (10.0, -30.0));
        assert_eq!(board_pan_delta(30.0, -10.0), (30.0, -10.0));
    }

    #[test]
    fn board_pan_delta_tie_keeps_both_components() {
        // A tie zeroes x in `native_axis_delta`; the board keeps both.
        assert_eq!(board_pan_delta(20.0, -20.0), (20.0, -20.0));
    }

    #[test]
    fn board_pan_delta_single_axis_unchanged() {
        assert_eq!(board_pan_delta(0.0, -30.0), (0.0, -30.0));
        assert_eq!(board_pan_delta(25.0, 0.0), (25.0, 0.0));
    }

    #[test]
    fn board_pan_delta_zero_delta() {
        assert_eq!(board_pan_delta(0.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn board_pan_delta_negative_components_preserved() {
        assert_eq!(board_pan_delta(-12.5, -7.25), (-12.5, -7.25));
        assert_eq!(board_pan_delta(-12.5, 7.25), (-12.5, 7.25));
        assert_eq!(board_pan_delta(12.5, -7.25), (12.5, -7.25));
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

    // --- offset_effectively_changed (issue #60 notify dedupe) ---

    #[test]
    fn offset_unchanged_when_wheel_at_limit() {
        // (a) Wheel at the limit: the delta clamps away, current == new
        // after clamping, so no notify is needed.
        assert!(!offset_effectively_changed(
            (-100.0, -80.0),
            (-100.0, -80.0),
            (100.0, 80.0)
        ));
    }

    #[test]
    fn offset_changed_for_real_delta_within_range() {
        // (b) A real delta within range changes the clamped offset.
        assert!(offset_effectively_changed(
            (0.0, 0.0),
            (0.0, -30.0),
            (100.0, 80.0)
        ));
    }

    #[test]
    fn offset_changed_when_one_axis_at_limit_and_other_moves() {
        // (c) One axis sits at its limit while the other keeps moving.
        assert!(offset_effectively_changed(
            (-100.0, -50.0),
            (-100.0, -70.0),
            (100.0, 80.0)
        ));
    }

    #[test]
    fn offset_unchanged_when_current_out_of_range_clamps_to_same() {
        // (d) Current out-of-range (unclamped drag-pan write) but it
        // clamps to the same effective offset as new.
        assert!(!offset_effectively_changed(
            (-150.0, 10.0),
            (-120.0, 5.0),
            (100.0, 80.0)
        ));
    }

    #[test]
    fn offset_unchanged_when_new_beyond_limit_while_current_at_limit() {
        // (e) New out-of-range beyond the limit while current sits at
        // the limit: both clamp to the limit.
        assert!(!offset_effectively_changed(
            (-100.0, -80.0),
            (-140.0, -120.0),
            (100.0, 80.0)
        ));
    }
}
