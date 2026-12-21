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
//! Defaults are structured **per primitive type** so the remaining
//! primitives (`checkbox`, `radio`, `switch`, `slider`, `overlay`) plug
//! in in later steps with the same shape:
//!
//! - theme-**independent** measures (layout direction, alignment,
//!   padding, convenience-label typography) are plain constants —
//!   [`BUTTON_LAYOUT_DEFAULTS`], [`BUTTON_LABEL_TYPOGRAPHY`],
//!   [`TEXT_INPUT_LAYOUT_DEFAULTS`], [`SELECT_LAYOUT_DEFAULTS`];
//! - theme-**resolved** style keys (background, border, radius, label
//!   color, disabled opacity) go through
//!   [`resolve_button_style_defaults`],
//!   [`resolve_text_input_style_defaults`] and
//!   [`resolve_select_style_defaults`], which take a token-resolver
//!   closure so the module stays pure and unit-testable without a
//!   window. `presentation.rs` wires the closure to
//!   `ThemeSet::resolve_token` bound to the effective theme ref and uses
//!   the result as the **bottom cascade layer** (built-in defaults <
//!   frame classes in listed order < local `style` < `style.*` bindings);
//!   `frame_plan.rs` reads the constants as the planner's layout
//!   defaulting (below the node props).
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
//!   `text_input`, `select`).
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
            width: 1.0,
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
                width: 1.0,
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
                width: 1.0,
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
            width: 1.0,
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

// ------------------------------------------------------------------
// Shape parsing of resolved token values
// ------------------------------------------------------------------
// These mirror the per-key parsers of `super::presentation` (hex colors,
// `Npx`/number dimensions, the `{color, width, style}` border composite)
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
/// with every documented field (the same requiredness policy as
/// `super::presentation`).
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
    Some(ResolvedBorder {
        color,
        width,
        style,
    })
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
        assert_eq!(border.width, 1.0);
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
            ghost_border.width, 1.0,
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
        assert_eq!(border.width, 2.0);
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
        assert_eq!(border.width, 1.0);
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
        assert_eq!(border.width, 2.0);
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
}
