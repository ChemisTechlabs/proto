//! Built-in base measures of interactive primitives — the cascade base layer.
//!
//! Pure companion of [`super::presentation`] and [`super::frame_plan`]:
//! no GPUI window, no element tree, no interaction. This module holds the
//! engine's **built-in defaults** for interactive primitives — the base
//! measures a primitive paints with when the node, its classes and its
//! local style declare nothing for a key. The IR fixture carries no base
//! button measures (classes add typography/colors only), so the engine
//! defaults are the source of the primitive base measures (maintainer
//! decision; design reference: the `.btn` rules of
//! `examples/component_catalog_html/styles.css`).
//!
//! # Structure
//!
//! Defaults are structured **per primitive type** so every primitive
//! plugs in with the same shape (`overlay` remains for a later step):
//!
//! - theme-**independent** measures (layout direction, alignment,
//!   padding, gap, convenience-label typography, indicator sizes) are
//!   plain constants — [`BUTTON_LAYOUT_DEFAULTS`],
//!   [`BUTTON_LABEL_TYPOGRAPHY`], [`TEXT_INPUT_LAYOUT_DEFAULTS`],
//!   [`SELECT_LAYOUT_DEFAULTS`], [`TOGGLE_LAYOUT_DEFAULTS`],
//!   [`SLIDER_LAYOUT_DEFAULTS`] and the indicator-size constants of the
//!   composite controls;
//! - theme-**resolved** style keys (background, border, radius, label
//!   color, disabled opacity) go through
//!   [`resolve_button_style_defaults`],
//!   [`resolve_text_input_style_defaults`],
//!   [`resolve_select_style_defaults`],
//!   [`resolve_toggle_style_defaults`] and
//!   [`resolve_slider_style_defaults`], which take a token-resolver
//!   closure so the module stays pure and unit-testable without a
//!   window. `presentation.rs` wires the closure to
//!   `ThemeSet::resolve_token` bound to the effective theme ref and uses
//!   the result as the **bottom cascade layer** (built-in defaults <
//!   frame classes in listed order < local `style` < `style.*` bindings);
//!   `frame_plan.rs` reads the constants as the planner's layout
//!   defaulting (below the node props). The composite controls
//!   (`checkbox`, `radio`, `switch`, `slider`) additionally resolve their
//!   **indicator shapes'** built-in paint through
//!   [`resolve_checkbox_shape_defaults`], [`resolve_radio_shape_defaults`],
//!   [`resolve_switch_shape_defaults`], [`resolve_slider_shape_defaults`]
//!   and [`resolve_full_radius`] — read directly by the planner (the same
//!   policy as [`resolve_placeholder_color`]): the shapes are synthetic
//!   children with no cascade of their own, so classes/local style never
//!   repaint them; the control node's own cascade base carries the label
//!   color and the disabled group opacity.
//!
//! # Token refs with literal fallbacks
//!
//! Every resolvable default is a **token ref tried first, with a literal
//! px/hex fallback**: the ref resolves through the frame theme when
//! present, and the literal applies when the token is absent — other
//! projects may not define these tokens. An **absent** optional default
//! token (`UnknownToken`/`UnknownGroup`, or no loaded theme/mode at all)
//! falls back **silently**; a **genuinely broken** ref (an alias cycle, a
//! malformed ref, or a resolved value of the wrong shape) records a
//! diagnostic and still falls back — defaults never panic and never
//! leave a key unset.
//!
//! # Recorded decisions
//!
//! - **Label typography is literal.** The design reference asks for
//!   13.5px / weight 600 / line-height 1.4. No `$type.*` token is
//!   designated for the button label, and the engine never approximates
//!   with a near-miss token: the literals apply unless a class/local
//!   style overrides the `typography`/`line-height` keys (the catalog's
//!   `btn-sm`/`btn-lg` classes do exactly that). The CSS unitless
//!   line-height 1.4 is carried as px — the IR never does unit algebra
//!   (docs/ir-styles.md §3) — so the default is 13.5 × 1.4 = 18.9px.
//! - **Disabled opacity sits in the cascade base** (the `opacity` key,
//!   [`CONTROL_DISABLED_OPACITY`]), driven by the resolved
//!   `InitialControlState` (a `disabled` binding wins over the prop
//!   literal, [`super::eval_nodes`]). Classes/local style/bindings sit
//!   above it per key, like every other default. The constant is shared
//!   by every primitive that paints a disabled state (`button`,
//!   `text_input`, `select`, `checkbox`, `radio`, `switch`, `slider`).
//! - **Border defaults come in three shapes** (see [`DefaultBorder`]):
//!   the primary variant's border color follows the `$color.primary`
//!   color token with a literal 1px solid width/style; the
//!   secondary/no-variant border follows the `$border.strong` composite
//!   token whole; the ghost border is literal transparent 1px solid.
//! - **`text_input`/`select` share one chrome** (the design reference's
//!   single `.input, select.input, textarea.input` rule): background
//!   `$color.surface`, border `$border.strong` whole, radius `$radius.sm`,
//!   content color `$color.text`, padding 8px vertical / 11px horizontal.
//!   `readonly` or `disabled` paint the alt chrome (background
//!   `$color.surface-alt`, content `$color.muted` — the `.input[readonly]`
//!   / `.input:disabled` rules); `disabled` additionally paints the group
//!   opacity. The **placeholder color is not a cascade key** (the style
//!   vocabulary has no placeholder key): it is the fixed built-in
//!   `$color.muted` default, resolved directly by the planner through
//!   [`resolve_placeholder_color`], so classes/local style never repaint
//!   it.
//! - **Composite-control indicator shapes are planner-resolved, not
//!   cascade keys** (the same policy as the placeholder color): the
//!   `checkbox` box, `radio` circle/dot, `switch` track/knob and
//!   `slider` track/fill/thumb are synthetic children planned in
//!   `frame_plan.rs`, and their built-in paint resolves directly through
//!   the shape resolvers below — classes/local style/`style.*` bindings
//!   never repaint them. The control node's own cascade base carries
//!   only the convenience-label color (`$color.text`) and the disabled
//!   group opacity, which the paint engine accumulates down to every
//!   child.
//! - **Border-palette surfaces extract the composite's color.** The
//!   design reference paints the switch's off track with
//!   `var(--border-strong)` and the slider track with
//!   `var(--border-subtle)` — CSS variables the IR theme carries as
//!   `$border.*` COMPOSITE tokens. A composite cannot paint a background
//!   whole, so [`DefaultBorderColor`] resolves the token and extracts its
//!   `color` field (same requiredness policy as every border token).
//! - **Pill radii follow `$radius.full`** ([`RADIUS_FULL_DEFAULT`]) with
//!   a literal 9999px fallback — the CSS `border-radius: 999px`
//!   convention; the paint clamps oversized radii to half the quad size,
//!   so any large value paints a pill. The checkbox box radius is a
//!   plain literal 3px ([`CHECKBOX_BOX_RADIUS`]): no `$radius.*` token is
//!   designated for it and the engine never approximates with a
//!   near-miss token.
//! - **The slider look is an engine approximation.** The design
//!   reference's only slider CSS is `accent-color` + `width: 100%` — the
//!   IR carried no measures for the track/fill/thumb, so the 4px track,
//!   14px thumb and 2px thumb border are engine-chosen literals
//!   ([`SLIDER_TRACK_HEIGHT`], [`SLIDER_THUMB_SIZE`],
//!   [`SLIDER_THUMB_BORDER_WIDTH`]), documented in `frame_plan::plan_slider`
//!   and CHANGELOG.md. The checkbox check glyph (U+2713 CHECK MARK at a
//!   built-in 11px, [`CHECKBOX_GLYPH`]/[`CHECKBOX_GLYPH_FONT_SIZE`]) is
//!   an engine choice for the same reason: the design reference relies
//!   on the native control's checkmark.

use super::board_canvas::parse_hex_color;
use super::diagnostics::{DiagnosticKind, RenderDiagnostic, RenderDiagnostics};
use super::presentation::{Background, BorderLineStyle, ResolvedBorder, ResolvedStyle};
use crate::primitives::{Align, ButtonVariant, Justify, Layout};
use crate::{IrValue, TokenError};
use gpui_kit::{Rgba, rgb, rgba};
use std::collections::BTreeMap;

// ------------------------------------------------------------------
// Theme-independent measures (plain constants)
// ------------------------------------------------------------------

/// The theme-independent built-in layout defaults of one primitive: the
/// planner applies them below the node's own props (a declared prop
/// always wins; `style.align`/`style.justify` still sit above the props,
/// as on every box).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimitiveLayoutDefaults {
    /// Main axis when the node declares no `layout` prop.
    pub layout: Layout,
    /// Cross-axis alignment when neither style nor prop declares one.
    pub align: Align,
    /// Main-axis distribution when neither style nor prop declares one.
    pub justify: Justify,
    /// Padding edges `[top, right, bottom, left]` (logical px) when the
    /// node declares no `padding` prop.
    pub padding: [f32; 4],
    /// Spacing between children (logical px) when the node declares no
    /// `gap` prop; `None` = no built-in gap (a declared-but-unresolvable
    /// gap ref keeps its diagnostic and no default, like every box
    /// default).
    pub gap: Option<f32>,
}

/// Convenience-label typography fallbacks of one primitive (logical px).
///
/// Applied to the synthetic label child only when the resolved cascade
/// produced no `typography` composite / `line-height` key — a class or
/// local style typography always wins per key. No font family is
/// defaulted: the label keeps the system font unless the cascade sets
/// one (the `typography` composite requires a family, so the defaults do
/// not fabricate one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelTypographyDefaults {
    /// Font size, px.
    pub font_size: f32,
    /// Font weight (not a px metric; never scaled).
    pub font_weight: f32,
    /// Line height, px.
    pub line_height: f32,
}

/// The built-in button layout defaults: a row box, align center,
/// justify center, padding 8px vertical / 16px horizontal (the `.btn`
/// rule of the design reference). Width/height default to hug through
/// the planner's ordinary sizing rules — the node sizing props (e.g.
/// `width: fill` for a block button) still apply.
pub const BUTTON_LAYOUT_DEFAULTS: PrimitiveLayoutDefaults = PrimitiveLayoutDefaults {
    layout: Layout::Row,
    align: Align::Center,
    justify: Justify::Center,
    padding: [8.0, 16.0, 8.0, 16.0],
    gap: None,
};

/// The built-in button label typography: 13.5px, weight 600, line-height
/// 18.9px (the CSS unitless 1.4 × 13.5px; see the module docs).
pub const BUTTON_LABEL_TYPOGRAPHY: LabelTypographyDefaults = LabelTypographyDefaults {
    font_size: 13.5,
    font_weight: 600.0,
    line_height: 18.9,
};

/// The group opacity of a disabled control (the `.btn:disabled` rule of
/// the design reference, applied to every primitive that paints a
/// disabled state): the whole control — background, border and
/// content — paints at 0.55.
pub const CONTROL_DISABLED_OPACITY: f32 = 0.55;

/// The built-in layout defaults of a single-line `text_input` (the
/// `.input` rule of the design reference): a row box, content
/// vertically centered (align center) and left-aligned (justify start),
/// padding 8px vertical / 11px horizontal. Width defaults to FILL
/// through the planner (the rule's `display: block; width: 100%` — see
/// `frame_plan::plan_leaf_control`); height hugs.
pub const TEXT_INPUT_LAYOUT_DEFAULTS: PrimitiveLayoutDefaults = PrimitiveLayoutDefaults {
    layout: Layout::Row,
    align: Align::Center,
    justify: Justify::Start,
    padding: [8.0, 11.0, 8.0, 11.0],
    gap: None,
};

/// The built-in layout defaults of a multiline `text_input` (the
/// `textarea.input` rule of the design reference): a column box, content
/// stretched across the inner width (align stretch) and top-aligned
/// (justify start), same 8px/11px padding.
pub const TEXT_INPUT_MULTILINE_LAYOUT_DEFAULTS: PrimitiveLayoutDefaults = PrimitiveLayoutDefaults {
    layout: Layout::Column,
    align: Align::Stretch,
    justify: Justify::Start,
    padding: [8.0, 11.0, 8.0, 11.0],
    gap: None,
};

/// The built-in layout defaults of a `select`: the closed control paints
/// the same `.input` chrome as a single-line `text_input`.
pub const SELECT_LAYOUT_DEFAULTS: PrimitiveLayoutDefaults = TEXT_INPUT_LAYOUT_DEFAULTS;

/// The built-in min-height of a multiline `text_input` (the
/// `textarea.input` rule's `min-height: 96px`), applied by the planner
/// when the node declares no `min_height` prop.
pub const TEXT_INPUT_MULTILINE_MIN_HEIGHT: f32 = 96.0;

/// The built-in content font size of a `text_input`/`select`: 13.8px
/// (the `.input` rule's `font-size: 0.92rem` at the 15px root em). No
/// font weight or line-height is defaulted — the rule sets neither, so
/// the text system defaults apply unless the cascade sets them (the
/// engine never approximates a near-miss value; see the module docs).
pub const INPUT_CONTENT_FONT_SIZE: f32 = 13.8;

// ------------------------------------------------------------------
// Composite controls: checkbox / radio / switch / slider
// ------------------------------------------------------------------

/// The built-in layout defaults of the toggle controls (`checkbox`,
/// `radio`, `switch`): a row box painting the indicator shape first and
/// the label beside it — content vertically centered (align center),
/// start-justified, zero padding, 8px gap between the indicator and the
/// label (the `.choice` rule of the design reference: `display: flex;
/// align-items: center; gap: 8px`). Width/height default to hug through
/// the planner's ordinary sizing rules — the node sizing props still
/// apply.
pub const TOGGLE_LAYOUT_DEFAULTS: PrimitiveLayoutDefaults = PrimitiveLayoutDefaults {
    layout: Layout::Row,
    align: Align::Center,
    justify: Justify::Start,
    padding: [0.0; 4],
    gap: Some(8.0),
};

/// The built-in layout defaults of a `slider` (a leaf primitive): a row
/// box whose synthetic children (fill, thumb, remainder) tile the full
/// width — content vertically centered (align center), start-justified,
/// zero padding and no built-in gap. Width defaults to FILL through the
/// planner (the design reference's `input[type="range"] { width: 100% }`
/// and the leaf-control fill policy); height hugs to the thumb.
pub const SLIDER_LAYOUT_DEFAULTS: PrimitiveLayoutDefaults = PrimitiveLayoutDefaults {
    layout: Layout::Row,
    align: Align::Center,
    justify: Justify::Start,
    padding: [0.0; 4],
    gap: None,
};

/// The built-in convenience-label font size of the toggle controls:
/// 13.8px (the `.choice` rule's `font-size: 0.92rem` at the 15px root
/// em — numerically equal to [`INPUT_CONTENT_FONT_SIZE`], kept as its
/// own constant because a different design rule designates it). No font
/// weight or line-height is defaulted — the `.choice` rule sets neither.
pub const CONTROL_LABEL_FONT_SIZE: f32 = 13.8;

/// The built-in indicator box size of a `checkbox` (15x15px — the
/// `.choice input` rule's `width: 15px; height: 15px`).
pub const CHECKBOX_BOX_SIZE: f32 = 15.0;

/// The built-in corner radius of the checkbox indicator box: a literal
/// 3px ("small corner radius" per the design reference). No `$radius.*`
/// token is designated for it, and the engine never approximates with a
/// near-miss token — see the module docs.
pub const CHECKBOX_BOX_RADIUS: f32 = 3.0;

/// The check glyph of a checked checkbox: U+2713 CHECK MARK, painted as
/// a text child (recorded decision — the design reference relies on the
/// native control's checkmark, which the IR carried no measure for; a
/// text glyph needs no new paint shape and scales with the zoom like
/// every other metric).
pub const CHECKBOX_GLYPH: &str = "\u{2713}";

/// The built-in font size of the check glyph: 11px, with the line height
/// equal to the font size so the glyph leaf hugs inside the box's 13px
/// inner edge (engine-chosen — the IR carried no measure for it).
pub const CHECKBOX_GLYPH_FONT_SIZE: f32 = 11.0;

/// The built-in circle size of a `radio` indicator (15x15px, radius
/// full — the `.choice input` rule's 15px box).
pub const RADIO_CIRCLE_SIZE: f32 = 15.0;

/// The built-in inner dot size of a checked `radio` (~7px circle in
/// `$color.primary`, centered — engine-chosen proportion of the 15px
/// circle; the design reference relies on the native control).
pub const RADIO_DOT_SIZE: f32 = 7.0;

/// The built-in track width of a `switch` (40px — the pure-CSS `.switch`
/// rule of the design reference).
pub const SWITCH_TRACK_WIDTH: f32 = 40.0;

/// The built-in track height of a `switch` (22px — the `.switch` rule).
pub const SWITCH_TRACK_HEIGHT: f32 = 22.0;

/// The built-in knob size of a `switch` (16x16px circle — the
/// `.switch .slider::before` rule's `width: 16px; height: 16px`).
pub const SWITCH_KNOB_SIZE: f32 = 16.0;

/// The built-in knob inset inside the track (3px left/top — the
/// `.switch .slider::before` rule's `left: 3px; top: 3px`).
pub const SWITCH_KNOB_INSET: f32 = 3.0;

/// The built-in horizontal knob shift when the switch is on (+18px — the
/// `.switch input:checked + .slider::before` rule's
/// `transform: translateX(18px)`; 3 + 18 = 21 = 40 − 3 − 16, the
/// mirrored right inset).
pub const SWITCH_KNOB_ON_SHIFT: f32 = 18.0;

/// The built-in track height of a `slider` (~4px pill). ENGINE-CHOSEN:
/// the design reference's only slider CSS is `accent-color` +
/// `width: 100%` — the IR carried no measures for the native range; see
/// the module docs and `frame_plan::plan_slider`.
pub const SLIDER_TRACK_HEIGHT: f32 = 4.0;

/// The built-in thumb size of a `slider` (~14px circle). ENGINE-CHOSEN
/// (see [`SLIDER_TRACK_HEIGHT`]).
pub const SLIDER_THUMB_SIZE: f32 = 14.0;

/// The built-in thumb border width of a `slider` (2px solid
/// `$color.primary`). ENGINE-CHOSEN (see [`SLIDER_TRACK_HEIGHT`]).
pub const SLIDER_THUMB_BORDER_WIDTH: f32 = 2.0;

// ------------------------------------------------------------------
// Default value descriptors: a token ref plus a literal fallback
// ------------------------------------------------------------------

/// A default color: the token ref tried first (`None` = fully literal),
/// the literal fallback when the token is absent or broken.
#[derive(Debug, Clone, Copy)]
struct DefaultColor {
    token: Option<&'static str>,
    fallback: Rgba,
}

/// A default dimension (px): the token ref tried first, the literal
/// fallback when the token is absent or broken.
#[derive(Debug, Clone, Copy)]
struct DefaultDimension {
    token: Option<&'static str>,
    fallback: f32,
}

/// A default border. Three shapes, matching how the design reference
/// names the tokens:
///
/// - [`DefaultBorder::Color`]: the border COLOR follows a color token
///   (the primary variant's `$color.primary`); width and style are the
///   literal 1px solid of the general button default.
/// - [`DefaultBorder::Composite`]: the whole border follows a `$border.*`
///   composite token (the secondary/no-variant `$border.strong`), with a
///   literal composite fallback.
/// - [`DefaultBorder::Literal`]: fully literal (the ghost variant's
///   transparent 1px solid).
#[derive(Debug, Clone)]
enum DefaultBorder {
    Color(DefaultColor),
    Composite {
        token: &'static str,
        fallback: ResolvedBorder,
    },
    Literal(ResolvedBorder),
}

/// A default color read from the `color` field of a `$border.*`
/// COMPOSITE token: the design reference paints some control surfaces
/// with the border palette — the switch's off track is
/// `var(--border-strong)`, the slider track `var(--border-subtle)` —
/// CSS variables the IR theme carries as composite border tokens, whose
/// `color` field paints the shape. The composite parses with the same
/// requiredness policy as every border token; a resolved value of the
/// wrong shape is broken (diagnostic + literal fallback).
#[derive(Debug, Clone, Copy)]
struct DefaultBorderColor {
    token: &'static str,
    fallback: Rgba,
}

/// The per-variant built-in button colors (design reference `.btn*`).
#[derive(Debug, Clone)]
struct ButtonVariantDefaults {
    background: DefaultColor,
    border: DefaultBorder,
    label_color: DefaultColor,
}

/// The built-in color defaults of one button variant (`None` = the CSS
/// `.btn` default look). Fallbacks are the design-reference literals.
fn button_variant_defaults(variant: Option<ButtonVariant>) -> ButtonVariantDefaults {
    let strong_border = || DefaultBorder::Composite {
        token: "$border.strong",
        fallback: ResolvedBorder {
            color: rgb(0xb9c2cd),
            widths: [1.0; 4],
            style: BorderLineStyle::Solid,
        },
    };
    match variant {
        Some(ButtonVariant::Primary) => ButtonVariantDefaults {
            background: DefaultColor {
                token: Some("$color.primary"),
                fallback: rgb(0x2f6fed),
            },
            border: DefaultBorder::Color(DefaultColor {
                token: Some("$color.primary"),
                fallback: rgb(0x2f6fed),
            }),
            label_color: DefaultColor {
                token: Some("$color.on-accent"),
                fallback: rgb(0xffffff),
            },
        },
        Some(ButtonVariant::Secondary) => ButtonVariantDefaults {
            background: DefaultColor {
                token: Some("$color.surface"),
                fallback: rgb(0xffffff),
            },
            border: strong_border(),
            label_color: DefaultColor {
                token: Some("$color.text"),
                fallback: rgb(0x1d2733),
            },
        },
        Some(ButtonVariant::Ghost) => ButtonVariantDefaults {
            background: DefaultColor {
                token: None,
                fallback: rgba(0x00000000),
            },
            border: DefaultBorder::Literal(ResolvedBorder {
                color: rgba(0x00000000),
                widths: [1.0; 4],
                style: BorderLineStyle::Solid,
            }),
            label_color: DefaultColor {
                token: Some("$color.primary"),
                fallback: rgb(0x2f6fed),
            },
        },
        None => ButtonVariantDefaults {
            background: DefaultColor {
                token: Some("$color.surface-alt"),
                fallback: rgb(0xeef1f5),
            },
            border: strong_border(),
            label_color: DefaultColor {
                token: Some("$color.text"),
                fallback: rgb(0x1d2733),
            },
        },
    }
}

/// The built-in corner radius default of the primitives that paint the
/// design reference's small-radius chrome (`button`, `text_input`,
/// `select`): `$radius.sm` when it resolves, else the literal 5px.
const RADIUS_SM_DEFAULT: DefaultDimension = DefaultDimension {
    token: Some("$radius.sm"),
    fallback: 5.0,
};

/// The built-in corner radius default of the pill/circle shapes (the
/// `radio` circle and dot, the `switch` track and knob, the `slider`
/// track, fill and thumb): `$radius.full` when it resolves, else the
/// literal 9999px — the CSS `border-radius: 999px` pill convention. The
/// paint clamps oversized radii to half the quad size
/// (`custom_canvas::scaled_corner_radii`), so any large value paints a
/// pill.
const RADIUS_FULL_DEFAULT: DefaultDimension = DefaultDimension {
    token: Some("$radius.full"),
    fallback: 9999.0,
};

/// The per-state built-in chrome colors of the shared `.input` rule
/// (`.input, select.input, textarea.input` in the design reference):
/// the normal chrome and the readonly/disabled alt chrome.
#[derive(Debug, Clone)]
struct InputChromeDefaults {
    /// Normal background: `$color.surface`.
    background: DefaultColor,
    /// Readonly/disabled background: `$color.surface-alt`.
    background_alt: DefaultColor,
    /// Border: the `$border.strong` composite whole.
    border: DefaultBorder,
    /// Normal content color: `$color.text`.
    color: DefaultColor,
    /// Placeholder color and readonly/disabled content color:
    /// `$color.muted`.
    color_muted: DefaultColor,
}

/// The built-in chrome color defaults of the shared `.input` rule.
/// Fallbacks are the design-reference literals.
fn input_chrome_defaults() -> InputChromeDefaults {
    InputChromeDefaults {
        background: DefaultColor {
            token: Some("$color.surface"),
            fallback: rgb(0xffffff),
        },
        background_alt: DefaultColor {
            token: Some("$color.surface-alt"),
            fallback: rgb(0xeef1f5),
        },
        border: DefaultBorder::Composite {
            token: "$border.strong",
            fallback: ResolvedBorder {
                color: rgb(0xb9c2cd),
                widths: [1.0; 4],
                style: BorderLineStyle::Solid,
            },
        },
        color: DefaultColor {
            token: Some("$color.text"),
            fallback: rgb(0x1d2733),
        },
        color_muted: DefaultColor {
            token: Some("$color.muted"),
            fallback: rgb(0x5d6a78),
        },
    }
}

// -- Shared descriptors of the composite controls ------------------------

/// `$color.surface` with the design-reference literal.
fn surface_default() -> DefaultColor {
    DefaultColor {
        token: Some("$color.surface"),
        fallback: rgb(0xffffff),
    }
}

/// `$color.primary` with the design-reference literal.
fn primary_default() -> DefaultColor {
    DefaultColor {
        token: Some("$color.primary"),
        fallback: rgb(0x2f6fed),
    }
}

/// `$color.on-accent` with the design-reference literal.
fn on_accent_default() -> DefaultColor {
    DefaultColor {
        token: Some("$color.on-accent"),
        fallback: rgb(0xffffff),
    }
}

/// `$color.text` with the design-reference literal.
fn text_default() -> DefaultColor {
    DefaultColor {
        token: Some("$color.text"),
        fallback: rgb(0x1d2733),
    }
}

/// The `$border.strong` composite whole, with the design-reference
/// literal fallback.
fn strong_border_default() -> DefaultBorder {
    DefaultBorder::Composite {
        token: "$border.strong",
        fallback: ResolvedBorder {
            color: rgb(0xb9c2cd),
            widths: [1.0; 4],
            style: BorderLineStyle::Solid,
        },
    }
}

// ------------------------------------------------------------------
// Resolution (pure: the token resolver arrives as a closure)
// ------------------------------------------------------------------

/// The frame-theme token resolver of one evaluation pass:
/// `ThemeSet::resolve_token` bound to the effective theme ref. The
/// defaults module classifies the error into *absent* (silent literal
/// fallback) vs *genuinely broken* (diagnostic + literal fallback).
pub type TokenResolver<'a> = dyn Fn(&str) -> Result<IrValue, TokenError> + 'a;

/// Resolve the built-in button style defaults — the **bottom cascade
/// layer** for a button node — against the frame theme.
///
/// `variant` is the node's resolved `variant` prop (`None` = the `.btn`
/// default look); `disabled` is the resolved initial control state (a
/// `disabled` binding wins over the prop literal upstream, in
/// [`super::eval_nodes`]). Every key the defaults set can be overridden
/// per key by the layers above (classes, local style, `style.*`
/// bindings). Absent optional default tokens fall back silently;
/// genuinely broken refs record a diagnostic and fall back.
pub fn resolve_button_style_defaults(
    variant: Option<ButtonVariant>,
    disabled: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> ResolvedStyle {
    let defaults = button_variant_defaults(variant);
    let mut out = ResolvedStyle {
        background: Some(Background::Color(resolve_color_default(
            resolve_token,
            &defaults.background,
            node_path,
            diags,
        ))),
        border: Some(resolve_border_default(
            resolve_token,
            &defaults.border,
            node_path,
            diags,
        )),
        color: Some(resolve_color_default(
            resolve_token,
            &defaults.label_color,
            node_path,
            diags,
        )),
        radius: Some(resolve_dimension_default(
            resolve_token,
            &RADIUS_SM_DEFAULT,
            node_path,
            diags,
        )),
        ..Default::default()
    };
    if disabled {
        out.opacity = Some(CONTROL_DISABLED_OPACITY);
    }
    out
}

/// Resolve the built-in style defaults of the shared `.input` chrome —
/// the **bottom cascade layer** for `text_input` and `select` nodes.
///
/// `muted` selects the readonly/disabled alt chrome (alt background +
/// muted content color — the `.input[readonly]`/`.input:disabled` rules
/// of the design reference); `disabled` additionally sets the group
/// opacity ([`CONTROL_DISABLED_OPACITY`]). Every key the defaults set
/// can be overridden per key by the layers above (classes, local style,
/// `style.*` bindings). Absent optional default tokens fall back
/// silently; genuinely broken refs record a diagnostic and fall back.
fn resolve_input_chrome_style_defaults(
    muted: bool,
    disabled: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> ResolvedStyle {
    let defaults = input_chrome_defaults();
    let mut out = ResolvedStyle {
        background: Some(Background::Color(resolve_color_default(
            resolve_token,
            if muted {
                &defaults.background_alt
            } else {
                &defaults.background
            },
            node_path,
            diags,
        ))),
        border: Some(resolve_border_default(
            resolve_token,
            &defaults.border,
            node_path,
            diags,
        )),
        color: Some(resolve_color_default(
            resolve_token,
            if muted {
                &defaults.color_muted
            } else {
                &defaults.color
            },
            node_path,
            diags,
        )),
        radius: Some(resolve_dimension_default(
            resolve_token,
            &RADIUS_SM_DEFAULT,
            node_path,
            diags,
        )),
        ..Default::default()
    };
    if disabled {
        out.opacity = Some(CONTROL_DISABLED_OPACITY);
    }
    out
}

/// Resolve the built-in `text_input` style defaults — the **bottom
/// cascade layer** for a text_input node.
///
/// `readonly` is the node's resolved `readonly` prop; `disabled` is the
/// resolved initial control state (a `disabled` binding wins over the
/// prop literal upstream, in [`super::eval_nodes`]). Either paints the
/// alt chrome; disabled additionally paints the group opacity.
pub fn resolve_text_input_style_defaults(
    readonly: bool,
    disabled: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> ResolvedStyle {
    resolve_input_chrome_style_defaults(
        readonly || disabled,
        disabled,
        resolve_token,
        node_path,
        diags,
    )
}

/// Resolve the built-in `select` style defaults — the **bottom cascade
/// layer** for a select node (the same `.input` chrome; a select has no
/// readonly state). `disabled` is the resolved initial control state.
pub fn resolve_select_style_defaults(
    disabled: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> ResolvedStyle {
    resolve_input_chrome_style_defaults(disabled, disabled, resolve_token, node_path, diags)
}

/// Resolve the built-in placeholder color of a leaf control:
/// `$color.muted` when it resolves, else the literal #5d6a78.
///
/// The placeholder color is **not a cascade key** (the style vocabulary
/// has no placeholder key): it is a fixed built-in default the planner
/// reads directly, so classes/local style/`style.*` bindings never
/// repaint it. Absent optional tokens fall back silently; genuinely
/// broken refs record a diagnostic and fall back.
pub fn resolve_placeholder_color(
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Rgba {
    resolve_color_default(
        resolve_token,
        &input_chrome_defaults().color_muted,
        node_path,
        diags,
    )
}

// ------------------------------------------------------------------
// Composite controls: cascade bases + indicator shape defaults
// ------------------------------------------------------------------

/// Resolve the built-in style defaults of a toggle control (`checkbox`,
/// `radio`, `switch`) — the **bottom cascade layer** for the control
/// node.
///
/// The node itself paints no chrome (the indicator shapes are synthetic
/// children whose built-in paint the planner resolves directly, see
/// [`resolve_checkbox_shape_defaults`]); the base carries the
/// convenience-label color (`$color.text`, so a class/local style
/// repaints the label per key, like on a button) and the disabled group
/// opacity ([`CONTROL_DISABLED_OPACITY`], which the paint engine
/// accumulates down to every child). `disabled` is the resolved initial
/// control state (a `disabled` binding wins over the prop literal
/// upstream, in [`super::eval_nodes`]).
pub fn resolve_toggle_style_defaults(
    disabled: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> ResolvedStyle {
    let mut out = ResolvedStyle {
        color: Some(resolve_color_default(
            resolve_token,
            &text_default(),
            node_path,
            diags,
        )),
        ..Default::default()
    };
    if disabled {
        out.opacity = Some(CONTROL_DISABLED_OPACITY);
    }
    out
}

/// Resolve the built-in `slider` style defaults — the **bottom cascade
/// layer** for a slider node: no chrome and no label of its own (the
/// track/fill/thumb are synthetic children planned in `frame_plan`),
/// only the disabled group opacity. The signature matches the other
/// base resolvers; no key carries a token ref yet.
pub fn resolve_slider_style_defaults(
    disabled: bool,
    _resolve_token: &TokenResolver,
    _node_path: &str,
    _diags: &mut RenderDiagnostics,
) -> ResolvedStyle {
    let mut out = ResolvedStyle::default();
    if disabled {
        out.opacity = Some(CONTROL_DISABLED_OPACITY);
    }
    out
}

/// Resolve the built-in pill radius shared by the circle/pill shapes of
/// the composite controls (see [`RADIUS_FULL_DEFAULT`]). Absent optional
/// tokens fall back silently; genuinely broken refs record a diagnostic
/// and fall back.
pub fn resolve_full_radius(
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> f32 {
    resolve_dimension_default(resolve_token, &RADIUS_FULL_DEFAULT, node_path, diags)
}

/// The resolved built-in paint of a `checkbox` indicator, per checked
/// state. Read directly by the planner (not cascade keys — the same
/// policy as the placeholder color): classes/local style never repaint
/// the indicator shapes; the control node's own cascade carries the
/// label color and the disabled group opacity.
#[derive(Debug, Clone)]
pub struct CheckboxShapeDefaults {
    /// Indicator box background (`$color.surface` unchecked,
    /// `$color.primary` checked).
    pub box_background: Rgba,
    /// Indicator box border (1px `$border.strong` unchecked, 1px
    /// `$color.primary` checked).
    pub box_border: ResolvedBorder,
    /// Check glyph color (`$color.on-accent`) — `Some` only when
    /// checked (nothing is resolved for it otherwise).
    pub glyph_color: Option<Rgba>,
}

/// Resolve the built-in checkbox indicator defaults — see
/// [`CheckboxShapeDefaults`]. `checked` is the resolved initial control
/// state ([`super::eval_nodes::InitialControlState`]). Fallbacks are the
/// design-reference literals; absent optional tokens fall back
/// silently, genuinely broken refs record a diagnostic and fall back.
pub fn resolve_checkbox_shape_defaults(
    checked: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> CheckboxShapeDefaults {
    if checked {
        CheckboxShapeDefaults {
            box_background: resolve_color_default(
                resolve_token,
                &primary_default(),
                node_path,
                diags,
            ),
            box_border: resolve_border_default(
                resolve_token,
                &DefaultBorder::Color(primary_default()),
                node_path,
                diags,
            ),
            glyph_color: Some(resolve_color_default(
                resolve_token,
                &on_accent_default(),
                node_path,
                diags,
            )),
        }
    } else {
        CheckboxShapeDefaults {
            box_background: resolve_color_default(
                resolve_token,
                &surface_default(),
                node_path,
                diags,
            ),
            box_border: resolve_border_default(
                resolve_token,
                &strong_border_default(),
                node_path,
                diags,
            ),
            glyph_color: None,
        }
    }
}

/// The resolved built-in paint of a `radio` indicator. Read directly by
/// the planner (not cascade keys — see [`CheckboxShapeDefaults`]).
#[derive(Debug, Clone)]
pub struct RadioShapeDefaults {
    /// Circle background (`$color.surface`).
    pub circle_background: Rgba,
    /// Circle border (1px `$border.strong`).
    pub circle_border: ResolvedBorder,
    /// Inner dot background (`$color.primary`) — `Some` only when
    /// checked (nothing is resolved for it otherwise).
    pub dot_background: Option<Rgba>,
}

/// Resolve the built-in radio indicator defaults — see
/// [`RadioShapeDefaults`]. `checked` is the resolved initial state (the
/// bound initial value equals the props `value`, decided upstream in
/// `frame_plan::plan_radio`).
pub fn resolve_radio_shape_defaults(
    checked: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> RadioShapeDefaults {
    RadioShapeDefaults {
        circle_background: resolve_color_default(
            resolve_token,
            &surface_default(),
            node_path,
            diags,
        ),
        circle_border: resolve_border_default(
            resolve_token,
            &strong_border_default(),
            node_path,
            diags,
        ),
        dot_background: checked
            .then(|| resolve_color_default(resolve_token, &primary_default(), node_path, diags)),
    }
}

/// The resolved built-in paint of a `switch`. Read directly by the
/// planner (not cascade keys — see [`CheckboxShapeDefaults`]).
#[derive(Debug, Clone)]
pub struct SwitchShapeDefaults {
    /// Track background (`$border.strong`'s color off, `$color.primary`
    /// on).
    pub track_background: Rgba,
    /// Knob background (`$color.on-accent`).
    pub knob_background: Rgba,
}

/// Resolve the built-in switch defaults — see [`SwitchShapeDefaults`].
/// `on` is the resolved initial checked state. The off track reads the
/// `color` field of the `$border.strong` composite token (see
/// [`DefaultBorderColor`]).
pub fn resolve_switch_shape_defaults(
    on: bool,
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> SwitchShapeDefaults {
    let track_background = if on {
        resolve_color_default(resolve_token, &primary_default(), node_path, diags)
    } else {
        resolve_border_color_default(
            resolve_token,
            &DefaultBorderColor {
                token: "$border.strong",
                fallback: rgb(0xb9c2cd),
            },
            node_path,
            diags,
        )
    };
    SwitchShapeDefaults {
        track_background,
        knob_background: resolve_color_default(
            resolve_token,
            &on_accent_default(),
            node_path,
            diags,
        ),
    }
}

/// The resolved built-in paint of a `slider`. Read directly by the
/// planner (not cascade keys — see [`CheckboxShapeDefaults`]). The
/// measures are engine-chosen approximations (see [`SLIDER_TRACK_HEIGHT`]).
#[derive(Debug, Clone)]
pub struct SliderShapeDefaults {
    /// Track (remainder) background — the `color` field of the
    /// `$border.subtle` composite token.
    pub track_background: Rgba,
    /// Filled portion background (`$color.primary`).
    pub fill_background: Rgba,
    /// Thumb background (`$color.surface`).
    pub thumb_background: Rgba,
    /// Thumb border (2px solid `$color.primary`).
    pub thumb_border: ResolvedBorder,
}

/// Resolve the built-in slider defaults — see [`SliderShapeDefaults`].
pub fn resolve_slider_shape_defaults(
    resolve_token: &TokenResolver,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> SliderShapeDefaults {
    SliderShapeDefaults {
        track_background: resolve_border_color_default(
            resolve_token,
            &DefaultBorderColor {
                token: "$border.subtle",
                fallback: rgb(0xd8dee6),
            },
            node_path,
            diags,
        ),
        fill_background: resolve_color_default(resolve_token, &primary_default(), node_path, diags),
        thumb_background: resolve_color_default(
            resolve_token,
            &surface_default(),
            node_path,
            diags,
        ),
        thumb_border: ResolvedBorder {
            color: resolve_color_default(resolve_token, &primary_default(), node_path, diags),
            widths: [SLIDER_THUMB_BORDER_WIDTH; 4],
            style: BorderLineStyle::Solid,
        },
    }
}

/// Whether a token-resolution error means the optional default token is
/// **absent** (silent literal fallback) rather than **broken**
/// (diagnostic). An unknown token/group — or no loaded theme/mode at
/// all — means the project simply does not define the optional default
/// token; the load-time validator already reports a missing
/// theme/mode itself. Alias cycles and malformed refs are genuinely
/// broken.
fn is_absent_token_error(err: &TokenError) -> bool {
    matches!(
        err,
        TokenError::UnknownToken { .. }
            | TokenError::UnknownGroup { .. }
            | TokenError::UnknownTheme(_)
            | TokenError::UnknownMode { .. }
    )
}

/// Resolve one default token ref. `Ok` value → `Some`; absent token →
/// `None` silently; broken ref → `None` with a diagnostic.
fn resolve_default_token(
    resolve_token: &TokenResolver,
    token: &str,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<IrValue> {
    match resolve_token(token) {
        Ok(value) => Some(value),
        Err(err) if is_absent_token_error(&err) => None,
        Err(err) => {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(token.to_string()),
                DiagnosticKind::UnknownToken,
                format!(
                    "built-in default token `{token}` is broken: {err}; using the literal fallback"
                ),
            ));
            None
        }
    }
}

/// Resolve a [`DefaultColor`]: token first, literal fallback when absent
/// or broken (a resolved value of the wrong shape is broken: diagnostic
/// + fallback).
fn resolve_color_default(
    resolve_token: &TokenResolver,
    default: &DefaultColor,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Rgba {
    let Some(token) = default.token else {
        return default.fallback;
    };
    match resolve_default_token(resolve_token, token, node_path, diags) {
        Some(value) => parse_default_color(value, node_path, diags).unwrap_or(default.fallback),
        None => default.fallback,
    }
}

/// Resolve a [`DefaultDimension`]: token first, literal fallback.
fn resolve_dimension_default(
    resolve_token: &TokenResolver,
    default: &DefaultDimension,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> f32 {
    let Some(token) = default.token else {
        return default.fallback;
    };
    match resolve_default_token(resolve_token, token, node_path, diags) {
        Some(value) => parse_default_dimension(value, node_path, diags).unwrap_or(default.fallback),
        None => default.fallback,
    }
}

/// Resolve a [`DefaultBorder`].
fn resolve_border_default(
    resolve_token: &TokenResolver,
    default: &DefaultBorder,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> ResolvedBorder {
    match default {
        DefaultBorder::Literal(border) => border.clone(),
        DefaultBorder::Color(color) => ResolvedBorder {
            color: resolve_color_default(resolve_token, color, node_path, diags),
            widths: [1.0; 4],
            style: BorderLineStyle::Solid,
        },
        DefaultBorder::Composite { token, fallback } => {
            match resolve_default_token(resolve_token, token, node_path, diags) {
                Some(value) => parse_default_border(value, node_path, diags)
                    .unwrap_or_else(|| fallback.clone()),
                None => fallback.clone(),
            }
        }
    }
}

/// Resolve a [`DefaultBorderColor`]: the composite token's `color`
/// field, with the literal fallback when the token is absent or broken.
fn resolve_border_color_default(
    resolve_token: &TokenResolver,
    default: &DefaultBorderColor,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Rgba {
    match resolve_default_token(resolve_token, default.token, node_path, diags) {
        Some(value) => parse_default_border(value, node_path, diags)
            .map(|border| border.color)
            .unwrap_or(default.fallback),
        None => default.fallback,
    }
}

// ------------------------------------------------------------------
// Shape parsing of resolved token values
// ------------------------------------------------------------------
// These mirror the per-key parsers of `super::presentation` (hex colors,
// `Npx`/number dimensions, the `{color, width, style, sides?}` border
// composite)
// operating on an already-resolved token value: the theme resolution has
// already followed DTCG aliases, so no further dereference happens here.

/// Parse a resolved default color value: a `#RRGGBB`/`#RRGGBBAA` hex
/// string (the shared parser). Anything else is broken.
fn parse_default_color(
    value: IrValue,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<Rgba> {
    match value {
        IrValue::Str(text) => match parse_hex_color(&text) {
            Some(color) => Some(color),
            None => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(text),
                    DiagnosticKind::InvalidColor,
                    "built-in default token resolved to a non-hex color; using the literal fallback",
                ));
                None
            }
        },
        other => {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidColor,
                format!(
                    "built-in default token resolved to a non-color value ({}); using the literal fallback",
                    super::eval::shape(&other)
                ),
            ));
            None
        }
    }
}

/// Parse a resolved default dimension value: a finite `Npx` string or a
/// finite number. Anything else is broken.
fn parse_default_dimension(
    value: IrValue,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<f32> {
    let parsed = match value {
        IrValue::Str(text) => text
            .strip_suffix("px")
            .and_then(|number| number.parse::<f32>().ok()),
        IrValue::Int(i) => Some(i as f32),
        IrValue::Float(f) if f.is_finite() => Some(f as f32),
        _ => None,
    };
    match parsed {
        Some(v) if v.is_finite() => Some(v),
        _ => {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidDimension,
                "built-in default token resolved to a non-px dimension; using the literal fallback",
            ));
            None
        }
    }
}

/// Parse a resolved default border composite: `{color, width, style}`
/// with every documented all-sides field plus the optional `sides`
/// per-side width overrides (the same requiredness policy as
/// `super::presentation`). Unlike the presentation parser, the value is
/// already token-resolved, so a side `width` must be a literal px
/// dimension — a ref string inside a default composite is broken (the
/// literal fallback), exactly like the all-sides `width` field today.
fn parse_default_border(
    value: IrValue,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<ResolvedBorder> {
    let IrValue::Map(map) = value else {
        diags.push(RenderDiagnostic::new(
            node_path,
            None,
            DiagnosticKind::InvalidComposite,
            "built-in default border token resolved to a non-composite value; using the literal fallback",
        ));
        return None;
    };
    let color = required_default_field(&map, "color", node_path, diags)
        .and_then(|v| parse_default_color(v, node_path, diags))?;
    let width = required_default_field(&map, "width", node_path, diags)
        .and_then(|v| parse_default_dimension(v, node_path, diags))?;
    let style = required_default_field(&map, "style", node_path, diags).and_then(|v| match v {
        IrValue::Str(text) => match text.as_str() {
            "solid" => Some(BorderLineStyle::Solid),
            "dashed" => Some(BorderLineStyle::Dashed),
            "dotted" => Some(BorderLineStyle::Dotted),
            _ => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(text),
                    DiagnosticKind::InvalidComposite,
                    "built-in default border token has an unknown style; using the literal fallback",
                ));
                None
            }
        },
        _ => {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "built-in default border token has a non-string style; using the literal fallback",
            ));
            None
        }
    })?;
    let widths = parse_default_border_sides(&map, width, node_path, diags)?;
    Some(ResolvedBorder {
        color,
        widths,
        style,
    })
}

/// The optional `sides` per-side width overrides of a resolved default
/// border composite — the mirror of
/// `super::presentation::EvalContext::parse_border_sides` operating on an
/// already-resolved value (no token dereference; see
/// [`parse_default_border`]). A malformed `sides` map fails the whole
/// composite like a broken required field.
fn parse_default_border_sides(
    map: &BTreeMap<String, IrValue>,
    base_width: f32,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<[f32; 4]> {
    let sides = match map.get("sides") {
        None => return Some([base_width; 4]),
        Some(IrValue::Map(sides)) => sides,
        Some(_) => {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "built-in default border token has a non-map `sides` value; using the literal fallback",
            ));
            return None;
        }
    };
    const SIDE_NAMES: [(&str, usize); 4] = [("top", 0), ("right", 1), ("bottom", 2), ("left", 3)];
    let mut widths = [base_width; 4];
    for (name, value) in sides {
        let Some(&(_, index)) = SIDE_NAMES.iter().find(|(side, _)| side == name) else {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(name.clone()),
                DiagnosticKind::InvalidComposite,
                "built-in default border token has an unknown side (expected top|right|bottom|left); using the literal fallback",
            ));
            return None;
        };
        let IrValue::Map(entry) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(name.clone()),
                DiagnosticKind::InvalidComposite,
                "built-in default border token has a non-map side entry (expected {width}); using the literal fallback",
            ));
            return None;
        };
        for field in entry.keys() {
            if field != "width" {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(format!("{name}.{field}")),
                    DiagnosticKind::InvalidComposite,
                    "built-in default border token side entries support `width` only (per-side color/style are not supported); using the literal fallback",
                ));
                return None;
            }
        }
        let width = required_default_field(entry, "width", node_path, diags)
            .and_then(|v| parse_default_dimension(v, node_path, diags))?;
        widths[index] = width;
    }
    Some(widths)
}

/// One required field of a default composite; a missing field is broken
/// (diagnostic + the caller's literal fallback).
fn required_default_field(
    map: &BTreeMap<String, IrValue>,
    field: &str,
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Option<IrValue> {
    match map.get(field) {
        Some(value) => Some(value.clone()),
        None => {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(field.to_string()),
                DiagnosticKind::InvalidComposite,
                format!(
                    "built-in default border token is missing the required `{field}` field; using the literal fallback"
                ),
            ));
            None
        }
    }
}

// ------------------------------------------------------------------
// Tests
// ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::TokenError;

    /// A resolver over a fixed token table; unknown refs answer
    /// `UnknownToken` (the absent case). The closure owns its table
    /// (`use<>` keeps the input slice's lifetime out of the capture).
    fn resolver_with(
        tokens: &[(&str, IrValue)],
    ) -> impl Fn(&str) -> Result<IrValue, TokenError> + use<> {
        let table: BTreeMap<String, IrValue> = tokens
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        move |token: &str| {
            table
                .get(token)
                .cloned()
                .ok_or_else(|| TokenError::UnknownToken {
                    theme: "test".into(),
                    mode: "light".into(),
                    group: token
                        .trim_start_matches('$')
                        .split('.')
                        .next()
                        .unwrap_or("")
                        .into(),
                    token: token
                        .trim_start_matches('$')
                        .split('.')
                        .nth(1)
                        .unwrap_or("")
                        .into(),
                })
        }
    }

    fn absent_resolver() -> impl Fn(&str) -> Result<IrValue, TokenError> + use<> {
        resolver_with(&[])
    }

    fn str_value(text: &str) -> IrValue {
        IrValue::Str(text.to_string())
    }

    #[test]
    fn absent_tokens_fall_back_silently_to_the_literals() {
        // No theme tokens at all: every default takes its literal
        // fallback and NOT ONE diagnostic is recorded (absent optional
        // default tokens are not findings).
        let mut diags = RenderDiagnostics::new();
        let style =
            resolve_button_style_defaults(None, false, &absent_resolver(), "root/b", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(style.background, Some(Background::Color(rgb(0xeef1f5))));
        let border = style.border.expect("border default");
        assert_eq!(border.color, rgb(0xb9c2cd));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Solid);
        assert_eq!(style.color, Some(rgb(0x1d2733)));
        assert_eq!(style.radius, Some(5.0));
        assert_eq!(style.opacity, None);
    }

    #[test]
    fn matching_tokens_resolve_through_the_theme() {
        // The token refs win over the literals when the theme defines
        // them.
        let resolver = resolver_with(&[
            ("$color.primary", str_value("#ff0000")),
            ("$color.on-accent", str_value("#00ff00")),
            ("$radius.sm", str_value("7px")),
        ]);
        let mut diags = RenderDiagnostics::new();
        let style = resolve_button_style_defaults(
            Some(ButtonVariant::Primary),
            false,
            &resolver,
            "root/b",
            &mut diags,
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(style.background, Some(Background::Color(rgb(0xff0000))));
        assert_eq!(style.border.expect("border").color, rgb(0xff0000));
        assert_eq!(style.color, Some(rgb(0x00ff00)));
        assert_eq!(style.radius, Some(7.0));
    }

    #[test]
    fn a_broken_ref_records_a_diagnostic_and_falls_back() {
        // An alias cycle is genuinely broken (not absent): diagnostic +
        // literal fallback.
        let broken = |token: &str| -> Result<IrValue, TokenError> {
            let _ = token;
            Err(TokenError::AliasCycle("color.primary".into()))
        };
        let mut diags = RenderDiagnostics::new();
        let style = resolve_button_style_defaults(
            Some(ButtonVariant::Primary),
            false,
            &broken,
            "root/b",
            &mut diags,
        );
        assert_eq!(style.background, Some(Background::Color(rgb(0x2f6fed))));
        assert_eq!(
            diags.of_kind(DiagnosticKind::UnknownToken).len(),
            4,
            "background, border color, label color and radius all reference broken tokens: {:?}",
            diags.items()
        );

        // A resolved value of the wrong shape is broken too. The primary
        // variant references `$color.primary` twice (background + border
        // color), so the shape failure is diagnosed twice.
        let wrong_shape = resolver_with(&[("$color.primary", IrValue::Int(42))]);
        let mut diags = RenderDiagnostics::new();
        let style = resolve_button_style_defaults(
            Some(ButtonVariant::Primary),
            false,
            &wrong_shape,
            "root/b",
            &mut diags,
        );
        assert_eq!(style.background, Some(Background::Color(rgb(0x2f6fed))));
        assert_eq!(diags.of_kind(DiagnosticKind::InvalidColor).len(), 2);
    }

    #[test]
    fn each_variant_maps_its_own_colors() {
        // Against an absent-token theme, so the literals show.
        let mut diags = RenderDiagnostics::new();

        let primary = resolve_button_style_defaults(
            Some(ButtonVariant::Primary),
            false,
            &absent_resolver(),
            "root/b",
            &mut diags,
        );
        assert_eq!(primary.background, Some(Background::Color(rgb(0x2f6fed))));
        assert_eq!(primary.border.expect("border").color, rgb(0x2f6fed));
        assert_eq!(primary.color, Some(rgb(0xffffff)));

        let secondary = resolve_button_style_defaults(
            Some(ButtonVariant::Secondary),
            false,
            &absent_resolver(),
            "root/b",
            &mut diags,
        );
        assert_eq!(secondary.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(secondary.border.expect("border").color, rgb(0xb9c2cd));
        assert_eq!(secondary.color, Some(rgb(0x1d2733)));

        let ghost = resolve_button_style_defaults(
            Some(ButtonVariant::Ghost),
            false,
            &absent_resolver(),
            "root/b",
            &mut diags,
        );
        assert_eq!(ghost.background, Some(Background::Color(rgba(0x00000000))));
        let ghost_border = ghost.border.expect("border");
        assert_eq!(ghost_border.color, rgba(0x00000000));
        assert_eq!(
            ghost_border.widths, [1.0; 4],
            "a transparent border still takes its 1px of layout"
        );
        assert_eq!(ghost.color, Some(rgb(0x2f6fed)));

        let none =
            resolve_button_style_defaults(None, false, &absent_resolver(), "root/b", &mut diags);
        assert_eq!(none.background, Some(Background::Color(rgb(0xeef1f5))));
        assert_eq!(none.border.expect("border").color, rgb(0xb9c2cd));
        assert_eq!(none.color, Some(rgb(0x1d2733)));

        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn the_secondary_border_follows_the_composite_token_whole() {
        let resolver = resolver_with(&[(
            "$border.strong",
            IrValue::Map(BTreeMap::from([
                ("color".into(), str_value("#112233")),
                ("width".into(), str_value("2px")),
                ("style".into(), str_value("dashed")),
            ])),
        )]);
        let mut diags = RenderDiagnostics::new();
        let style = resolve_button_style_defaults(
            Some(ButtonVariant::Secondary),
            false,
            &resolver,
            "root/b",
            &mut diags,
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        let border = style.border.expect("border");
        assert_eq!(border.color, rgb(0x112233));
        assert_eq!(border.widths, [2.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Dashed);
    }

    #[test]
    fn the_ghost_variant_is_literal_transparent_even_with_tokens_present() {
        // Ghost carries no token refs: a theme cannot accidentally
        // repaint it.
        let resolver = resolver_with(&[
            ("$color.primary", str_value("#ff0000")),
            ("$color.surface", str_value("#123456")),
            ("$border.strong", str_value("#123456")),
        ]);
        let mut diags = RenderDiagnostics::new();
        let style = resolve_button_style_defaults(
            Some(ButtonVariant::Ghost),
            false,
            &resolver,
            "root/b",
            &mut diags,
        );
        assert_eq!(style.background, Some(Background::Color(rgba(0x00000000))));
        assert_eq!(style.border.expect("border").color, rgba(0x00000000));
        // ... but the ghost LABEL color still follows $color.primary.
        assert_eq!(style.color, Some(rgb(0xff0000)));
    }

    #[test]
    fn disabled_sets_the_group_opacity() {
        let mut diags = RenderDiagnostics::new();
        let enabled =
            resolve_button_style_defaults(None, false, &absent_resolver(), "root/b", &mut diags);
        assert_eq!(enabled.opacity, None);
        let disabled =
            resolve_button_style_defaults(None, true, &absent_resolver(), "root/b", &mut diags);
        assert_eq!(disabled.opacity, Some(0.55));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn layout_and_label_constants_match_the_design_reference() {
        assert_eq!(BUTTON_LAYOUT_DEFAULTS.layout, Layout::Row);
        assert_eq!(BUTTON_LAYOUT_DEFAULTS.align, Align::Center);
        assert_eq!(BUTTON_LAYOUT_DEFAULTS.justify, Justify::Center);
        assert_eq!(BUTTON_LAYOUT_DEFAULTS.padding, [8.0, 16.0, 8.0, 16.0]);
        assert_eq!(BUTTON_LABEL_TYPOGRAPHY.font_size, 13.5);
        assert_eq!(BUTTON_LABEL_TYPOGRAPHY.font_weight, 600.0);
        assert_eq!(BUTTON_LABEL_TYPOGRAPHY.line_height, 18.9);
        assert_eq!(CONTROL_DISABLED_OPACITY, 0.55);
        // The shared `.input` chrome (design reference styles.css).
        assert_eq!(TEXT_INPUT_LAYOUT_DEFAULTS.layout, Layout::Row);
        assert_eq!(TEXT_INPUT_LAYOUT_DEFAULTS.align, Align::Center);
        assert_eq!(TEXT_INPUT_LAYOUT_DEFAULTS.justify, Justify::Start);
        assert_eq!(TEXT_INPUT_LAYOUT_DEFAULTS.padding, [8.0, 11.0, 8.0, 11.0]);
        assert_eq!(TEXT_INPUT_MULTILINE_LAYOUT_DEFAULTS.layout, Layout::Column);
        assert_eq!(TEXT_INPUT_MULTILINE_LAYOUT_DEFAULTS.align, Align::Stretch);
        assert_eq!(TEXT_INPUT_MULTILINE_LAYOUT_DEFAULTS.justify, Justify::Start);
        assert_eq!(
            TEXT_INPUT_MULTILINE_LAYOUT_DEFAULTS.padding,
            [8.0, 11.0, 8.0, 11.0]
        );
        assert_eq!(SELECT_LAYOUT_DEFAULTS, TEXT_INPUT_LAYOUT_DEFAULTS);
        assert_eq!(TEXT_INPUT_MULTILINE_MIN_HEIGHT, 96.0);
        assert_eq!(INPUT_CONTENT_FONT_SIZE, 13.8);
        // The composite controls (design reference styles.css).
        assert_eq!(TOGGLE_LAYOUT_DEFAULTS.layout, Layout::Row);
        assert_eq!(TOGGLE_LAYOUT_DEFAULTS.align, Align::Center);
        assert_eq!(TOGGLE_LAYOUT_DEFAULTS.justify, Justify::Start);
        assert_eq!(TOGGLE_LAYOUT_DEFAULTS.padding, [0.0; 4]);
        assert_eq!(TOGGLE_LAYOUT_DEFAULTS.gap, Some(8.0));
        assert_eq!(SLIDER_LAYOUT_DEFAULTS.layout, Layout::Row);
        assert_eq!(SLIDER_LAYOUT_DEFAULTS.align, Align::Center);
        assert_eq!(SLIDER_LAYOUT_DEFAULTS.padding, [0.0; 4]);
        assert_eq!(SLIDER_LAYOUT_DEFAULTS.gap, None);
        assert_eq!(CONTROL_LABEL_FONT_SIZE, 13.8);
        assert_eq!(CHECKBOX_BOX_SIZE, 15.0);
        assert_eq!(CHECKBOX_BOX_RADIUS, 3.0);
        assert_eq!(CHECKBOX_GLYPH, "\u{2713}");
        assert_eq!(CHECKBOX_GLYPH_FONT_SIZE, 11.0);
        assert_eq!(RADIO_CIRCLE_SIZE, 15.0);
        assert_eq!(RADIO_DOT_SIZE, 7.0);
        assert_eq!(SWITCH_TRACK_WIDTH, 40.0);
        assert_eq!(SWITCH_TRACK_HEIGHT, 22.0);
        assert_eq!(SWITCH_KNOB_SIZE, 16.0);
        assert_eq!(SWITCH_KNOB_INSET, 3.0);
        assert_eq!(SWITCH_KNOB_ON_SHIFT, 18.0);
        assert_eq!(
            SWITCH_KNOB_INSET + SWITCH_KNOB_ON_SHIFT,
            SWITCH_TRACK_WIDTH - SWITCH_KNOB_INSET - SWITCH_KNOB_SIZE,
            "the on shift lands the knob at the mirrored right inset"
        );
        assert_eq!(SLIDER_TRACK_HEIGHT, 4.0);
        assert_eq!(SLIDER_THUMB_SIZE, 14.0);
        assert_eq!(SLIDER_THUMB_BORDER_WIDTH, 2.0);
        // The pre-existing defaults carry no built-in gap.
        assert_eq!(BUTTON_LAYOUT_DEFAULTS.gap, None);
        assert_eq!(TEXT_INPUT_LAYOUT_DEFAULTS.gap, None);
        assert_eq!(TEXT_INPUT_MULTILINE_LAYOUT_DEFAULTS.gap, None);
    }

    // -- text_input / select: the shared `.input` chrome --------------------

    #[test]
    fn input_chrome_falls_back_silently_without_tokens() {
        // No theme tokens at all: every default takes its literal
        // fallback and NOT ONE diagnostic is recorded.
        let mut diags = RenderDiagnostics::new();
        let input = resolve_text_input_style_defaults(
            false,
            false,
            &absent_resolver(),
            "root/i",
            &mut diags,
        );
        assert_eq!(input.background, Some(Background::Color(rgb(0xffffff))));
        let border = input.border.expect("border default");
        assert_eq!(border.color, rgb(0xb9c2cd));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Solid);
        assert_eq!(input.color, Some(rgb(0x1d2733)));
        assert_eq!(input.radius, Some(5.0));
        assert_eq!(input.opacity, None);

        let select = resolve_select_style_defaults(false, &absent_resolver(), "root/s", &mut diags);
        assert_eq!(select.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(select.color, Some(rgb(0x1d2733)));
        assert_eq!(select.radius, Some(5.0));
        assert_eq!(select.opacity, None);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn input_chrome_resolves_through_the_theme() {
        // The token refs win over the literals when the theme defines
        // them.
        let resolver = resolver_with(&[
            ("$color.surface", str_value("#ff0000")),
            ("$color.text", str_value("#00ff00")),
            ("$color.muted", str_value("#0000ff")),
            ("$radius.sm", str_value("7px")),
            (
                "$border.strong",
                IrValue::Map(BTreeMap::from([
                    ("color".into(), str_value("#112233")),
                    ("width".into(), str_value("2px")),
                    ("style".into(), str_value("dashed")),
                ])),
            ),
        ]);
        let mut diags = RenderDiagnostics::new();
        let style =
            resolve_text_input_style_defaults(false, false, &resolver, "root/i", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(style.background, Some(Background::Color(rgb(0xff0000))));
        let border = style.border.expect("border");
        assert_eq!(border.color, rgb(0x112233));
        assert_eq!(border.widths, [2.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Dashed);
        assert_eq!(style.color, Some(rgb(0x00ff00)));
        assert_eq!(style.radius, Some(7.0));
        // The placeholder color follows $color.muted too.
        assert_eq!(
            resolve_placeholder_color(&resolver, "root/i", &mut diags),
            rgb(0x0000ff)
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn readonly_and_disabled_paint_the_alt_chrome() {
        // Against an absent-token theme, so the literals show.
        let mut diags = RenderDiagnostics::new();

        // readonly: alt background + muted content, NO group opacity.
        let readonly = resolve_text_input_style_defaults(
            true,
            false,
            &absent_resolver(),
            "root/i",
            &mut diags,
        );
        assert_eq!(readonly.background, Some(Background::Color(rgb(0xeef1f5))));
        assert_eq!(readonly.color, Some(rgb(0x5d6a78)));
        assert_eq!(readonly.opacity, None);
        // The border and radius are unchanged by the alt chrome.
        assert_eq!(readonly.border.expect("border").color, rgb(0xb9c2cd));
        assert_eq!(readonly.radius, Some(5.0));

        // disabled: the same alt chrome PLUS the group opacity.
        let disabled = resolve_text_input_style_defaults(
            false,
            true,
            &absent_resolver(),
            "root/i",
            &mut diags,
        );
        assert_eq!(disabled.background, Some(Background::Color(rgb(0xeef1f5))));
        assert_eq!(disabled.color, Some(rgb(0x5d6a78)));
        assert_eq!(disabled.opacity, Some(CONTROL_DISABLED_OPACITY));

        // A select has no readonly state: only disabled paints alt.
        let select_enabled =
            resolve_select_style_defaults(false, &absent_resolver(), "root/s", &mut diags);
        assert_eq!(
            select_enabled.background,
            Some(Background::Color(rgb(0xffffff)))
        );
        assert_eq!(select_enabled.opacity, None);
        let select_disabled =
            resolve_select_style_defaults(true, &absent_resolver(), "root/s", &mut diags);
        assert_eq!(
            select_disabled.background,
            Some(Background::Color(rgb(0xeef1f5)))
        );
        assert_eq!(select_disabled.color, Some(rgb(0x5d6a78)));
        assert_eq!(select_disabled.opacity, Some(CONTROL_DISABLED_OPACITY));

        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn placeholder_color_falls_back_to_the_muted_literal() {
        let mut diags = RenderDiagnostics::new();
        assert_eq!(
            resolve_placeholder_color(&absent_resolver(), "root/i", &mut diags),
            rgb(0x5d6a78)
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn input_chrome_broken_ref_diagnoses_and_falls_back() {
        // An alias cycle is genuinely broken (not absent): diagnostic +
        // literal fallback, for the chrome resolvers and the placeholder
        // color alike.
        let broken = |token: &str| -> Result<IrValue, TokenError> {
            let _ = token;
            Err(TokenError::AliasCycle("color.surface".into()))
        };
        let mut diags = RenderDiagnostics::new();
        let style = resolve_text_input_style_defaults(false, false, &broken, "root/i", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(style.color, Some(rgb(0x1d2733)));
        assert_eq!(style.radius, Some(5.0));
        assert_eq!(
            resolve_placeholder_color(&broken, "root/i", &mut diags),
            rgb(0x5d6a78)
        );
        // background, border composite, color, radius, placeholder.
        assert_eq!(
            diags.of_kind(DiagnosticKind::UnknownToken).len(),
            5,
            "diags: {:?}",
            diags.items()
        );
    }

    // -- composite controls: checkbox / radio / switch / slider -----------

    #[test]
    fn toggle_and_slider_bases_carry_the_label_color_and_disabled_opacity() {
        // Against an absent-token theme, so the literals show.
        let mut diags = RenderDiagnostics::new();
        let toggle = resolve_toggle_style_defaults(false, &absent_resolver(), "root/c", &mut diags);
        assert_eq!(toggle.color, Some(rgb(0x1d2733)));
        assert_eq!(toggle.opacity, None);
        assert_eq!(toggle.background, None);
        assert_eq!(toggle.border, None);
        let disabled =
            resolve_toggle_style_defaults(true, &absent_resolver(), "root/c", &mut diags);
        assert_eq!(disabled.opacity, Some(CONTROL_DISABLED_OPACITY));

        let slider = resolve_slider_style_defaults(false, &absent_resolver(), "root/s", &mut diags);
        assert_eq!(slider.color, None);
        assert_eq!(slider.opacity, None);
        let slider_disabled =
            resolve_slider_style_defaults(true, &absent_resolver(), "root/s", &mut diags);
        assert_eq!(slider_disabled.opacity, Some(CONTROL_DISABLED_OPACITY));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn toggle_base_label_color_resolves_through_the_theme() {
        let resolver = resolver_with(&[("$color.text", str_value("#112233"))]);
        let mut diags = RenderDiagnostics::new();
        let toggle = resolve_toggle_style_defaults(false, &resolver, "root/c", &mut diags);
        assert_eq!(toggle.color, Some(rgb(0x112233)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn checkbox_shape_defaults_follow_the_checked_state() {
        // Absent tokens: the design-reference literals, silently.
        let mut diags = RenderDiagnostics::new();
        let unchecked =
            resolve_checkbox_shape_defaults(false, &absent_resolver(), "root/c", &mut diags);
        assert_eq!(unchecked.box_background, rgb(0xffffff));
        assert_eq!(unchecked.box_border.color, rgb(0xb9c2cd));
        assert_eq!(unchecked.box_border.widths, [1.0; 4]);
        assert_eq!(unchecked.box_border.style, BorderLineStyle::Solid);
        assert_eq!(unchecked.glyph_color, None);

        let checked =
            resolve_checkbox_shape_defaults(true, &absent_resolver(), "root/c", &mut diags);
        assert_eq!(checked.box_background, rgb(0x2f6fed));
        assert_eq!(checked.box_border.color, rgb(0x2f6fed));
        assert_eq!(checked.box_border.widths, [1.0; 4]);
        assert_eq!(checked.glyph_color, Some(rgb(0xffffff)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // Tokens present: the theme wins over the literals.
        let resolver = resolver_with(&[
            ("$color.primary", str_value("#ff0000")),
            ("$color.on-accent", str_value("#00ff00")),
            ("$color.surface", str_value("#0000ff")),
        ]);
        let mut diags = RenderDiagnostics::new();
        let checked = resolve_checkbox_shape_defaults(true, &resolver, "root/c", &mut diags);
        assert_eq!(checked.box_background, rgb(0xff0000));
        assert_eq!(checked.box_border.color, rgb(0xff0000));
        assert_eq!(checked.glyph_color, Some(rgb(0x00ff00)));
        let unchecked = resolve_checkbox_shape_defaults(false, &resolver, "root/c", &mut diags);
        assert_eq!(unchecked.box_background, rgb(0x0000ff));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn radio_and_switch_shape_defaults_resolve_and_fall_back() {
        let mut diags = RenderDiagnostics::new();
        // Radio: the dot resolves only when checked.
        let unchecked =
            resolve_radio_shape_defaults(false, &absent_resolver(), "root/r", &mut diags);
        assert_eq!(unchecked.circle_background, rgb(0xffffff));
        assert_eq!(unchecked.circle_border.color, rgb(0xb9c2cd));
        assert_eq!(unchecked.dot_background, None);
        let checked = resolve_radio_shape_defaults(true, &absent_resolver(), "root/r", &mut diags);
        assert_eq!(checked.dot_background, Some(rgb(0x2f6fed)));

        // Switch: the off track extracts $border.strong's color; absent
        // → the literal, silently. The knob is $color.on-accent.
        let off = resolve_switch_shape_defaults(false, &absent_resolver(), "root/s", &mut diags);
        assert_eq!(off.track_background, rgb(0xb9c2cd));
        assert_eq!(off.knob_background, rgb(0xffffff));
        let on = resolve_switch_shape_defaults(true, &absent_resolver(), "root/s", &mut diags);
        assert_eq!(on.track_background, rgb(0x2f6fed));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // Tokens present: a composite $border.strong paints its color
        // field on the off track.
        let resolver = resolver_with(&[
            (
                "$border.strong",
                IrValue::Map(BTreeMap::from([
                    ("color".into(), str_value("#112233")),
                    ("width".into(), str_value("2px")),
                    ("style".into(), str_value("dashed")),
                ])),
            ),
            ("$color.primary", str_value("#ff0000")),
        ]);
        let mut diags = RenderDiagnostics::new();
        let off = resolve_switch_shape_defaults(false, &resolver, "root/s", &mut diags);
        assert_eq!(off.track_background, rgb(0x112233));
        let on = resolve_switch_shape_defaults(true, &resolver, "root/s", &mut diags);
        assert_eq!(on.track_background, rgb(0xff0000));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn slider_shape_defaults_extract_the_border_subtle_color() {
        let mut diags = RenderDiagnostics::new();
        // Absent tokens: the literals, silently.
        let shapes = resolve_slider_shape_defaults(&absent_resolver(), "root/sl", &mut diags);
        assert_eq!(shapes.track_background, rgb(0xd8dee6));
        assert_eq!(shapes.fill_background, rgb(0x2f6fed));
        assert_eq!(shapes.thumb_background, rgb(0xffffff));
        assert_eq!(shapes.thumb_border.color, rgb(0x2f6fed));
        assert_eq!(shapes.thumb_border.widths, [2.0; 4]);
        assert_eq!(shapes.thumb_border.style, BorderLineStyle::Solid);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        // Tokens present: the composite's color field paints the track.
        let resolver = resolver_with(&[(
            "$border.subtle",
            IrValue::Map(BTreeMap::from([
                ("color".into(), str_value("#445566")),
                ("width".into(), str_value("1px")),
                ("style".into(), str_value("solid")),
            ])),
        )]);
        let mut diags = RenderDiagnostics::new();
        let shapes = resolve_slider_shape_defaults(&resolver, "root/sl", &mut diags);
        assert_eq!(shapes.track_background, rgb(0x445566));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn a_border_composite_of_the_wrong_shape_diagnoses_and_falls_back() {
        // A plain string where the border composite is expected is
        // genuinely broken (not absent): diagnostic + literal fallback.
        let wrong_shape = resolver_with(&[("$border.strong", str_value("#112233"))]);
        let mut diags = RenderDiagnostics::new();
        let off = resolve_switch_shape_defaults(false, &wrong_shape, "root/s", &mut diags);
        assert_eq!(off.track_background, rgb(0xb9c2cd));
        assert_eq!(diags.of_kind(DiagnosticKind::InvalidComposite).len(), 1);
    }

    #[test]
    fn a_default_border_composite_with_sides_resolves_per_side_widths() {
        // The mirror parser honors the composite's optional `sides`
        // per-side width overrides, exactly like the presentation parser.
        let sides_border = |sides: &str| {
            resolver_with(&[(
                "$border.strong",
                serde_json::from_str(&format!(
                    r##"{{ "color": "#b9c2cd", "width": "0px", "style": "solid", "sides": {sides} }}"##
                ))
                .unwrap(),
            )])
        };
        // The UNCHECKED box border is the `$border.strong` composite
        // (the checked one is a plain primary color, not a composite).
        let mut diags = RenderDiagnostics::new();
        let resolver = sides_border(r##"{ "bottom": { "width": "2px" } }"##);
        let unchecked = resolve_checkbox_shape_defaults(false, &resolver, "root/c", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(unchecked.box_border.widths, [0.0, 0.0, 2.0, 0.0]);
        assert_eq!(unchecked.box_border.color, rgb(0xb9c2cd));

        // A malformed `sides` map is broken like a wrong-shaped composite:
        // diagnostic + the literal fallback (uniform 1px).
        let mut diags = RenderDiagnostics::new();
        let resolver = sides_border(r##"{ "middle": { "width": "2px" } }"##);
        let unchecked = resolve_checkbox_shape_defaults(false, &resolver, "root/c", &mut diags);
        assert_eq!(unchecked.box_border.widths, [1.0; 4]);
        assert_eq!(diags.of_kind(DiagnosticKind::InvalidComposite).len(), 1);

        // Per-side color is not supported: diagnostic + fallback.
        let mut diags = RenderDiagnostics::new();
        let resolver = sides_border(r##"{ "bottom": { "width": "2px", "color": "#ff0000" } }"##);
        let unchecked = resolve_checkbox_shape_defaults(false, &resolver, "root/c", &mut diags);
        assert_eq!(unchecked.box_border.widths, [1.0; 4]);
        assert_eq!(diags.of_kind(DiagnosticKind::InvalidComposite).len(), 1);
    }

    #[test]
    fn full_radius_resolves_through_the_theme_with_a_silent_fallback() {
        let mut diags = RenderDiagnostics::new();
        assert_eq!(
            resolve_full_radius(&absent_resolver(), "root/r", &mut diags),
            9999.0
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        let resolver = resolver_with(&[("$radius.full", str_value("7px"))]);
        assert_eq!(resolve_full_radius(&resolver, "root/r", &mut diags), 7.0);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        let broken = |token: &str| -> Result<IrValue, TokenError> {
            let _ = token;
            Err(TokenError::AliasCycle("radius.full".into()))
        };
        assert_eq!(resolve_full_radius(&broken, "root/r", &mut diags), 9999.0);
        assert_eq!(diags.of_kind(DiagnosticKind::UnknownToken).len(), 1);
    }

    #[test]
    fn composite_shape_broken_refs_diagnose_and_fall_back() {
        // An alias cycle is genuinely broken for every shape resolver.
        let broken = |token: &str| -> Result<IrValue, TokenError> {
            let _ = token;
            Err(TokenError::AliasCycle("color.primary".into()))
        };
        let mut diags = RenderDiagnostics::new();
        let checked = resolve_checkbox_shape_defaults(true, &broken, "root/c", &mut diags);
        assert_eq!(checked.box_background, rgb(0x2f6fed));
        assert_eq!(checked.box_border.color, rgb(0x2f6fed));
        assert_eq!(checked.glyph_color, Some(rgb(0xffffff)));
        let shapes = resolve_slider_shape_defaults(&broken, "root/sl", &mut diags);
        assert_eq!(shapes.track_background, rgb(0xd8dee6));
        assert_eq!(shapes.fill_background, rgb(0x2f6fed));
        assert_eq!(shapes.thumb_border.color, rgb(0x2f6fed));
        assert!(
            !diags.is_empty(),
            "broken refs record diagnostics: {:?}",
            diags.items()
        );
    }
}
