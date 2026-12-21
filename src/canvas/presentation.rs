//! Wave 8: token and style presentation for the canvas renderer.
//!
//! Pure companion of [`super::eval`] and [`super::eval_nodes`]: no GPUI
//! window, no element tree, no interaction. This is the presentation half
//! of the renderer-foundation seam Wave 9 consumes.
//!
//! # Token resolution
//!
//! Every `$group.name` reference resolves through
//! [`ThemeSet::resolve_token`] with the context's **effective IR
//! theme/mode** (frame theme + placement mode override), including its
//! existing `extends` mode cascade and DTCG alias behavior — one shared
//! implementation, no divergent rules. IR colors remain data, independent
//! of the app appearance. Hex color parsing is shared with
//! [`super::board_canvas::parse_hex_color`].
//!
//! # Values
//!
//! Style values are evaluated first ([`EvalContext::eval_ir_value`], so
//! `@...` refs in class/local values resolve) and then interpreted per
//! key. Evaluation and interpretation are separate steps: each `resolve_*`
//! entry point evaluates, each `parse_*` function interprets an
//! already-evaluated value — the `style.*` binding layer
//! ([`EvalContext::apply_style_bindings`]) resolves its ref and reuses the
//! `parse_*` half, guaranteeing identical interpretation. Documented
//! shapes only, no unit algebra:
//!
//! - **colors**: `#RRGGBB` / `#RRGGBBAA` hex literals or `$color.*` tokens;
//! - **dimensions**: finite `Npx` strings or finite numbers (`radius`,
//!   `line-height`, composite fields); `Npx` is parsed, any other unit or
//!   shape is rejected with a diagnostic;
//! - **numbers**: finite ints/floats (`opacity`, `line-height`,
//!   `fontWeight`, gradient `angle`/`position`);
//! - **composites** (field names exactly as in the fixtures/docs):
//!   `border` `{color, width, style, sides?}` (`sides` an optional map of
//!   `top`/`right`/`bottom`/`left` to a `{width}` per-side width override),
//!   `shadow` `{offsetX, offsetY, blur,
//!   spread, color}`, `typography` `{fontFamily, fontSize, fontWeight,
//!   lineHeight}`, `gradient` `{type: "linear", angle, stops: [{color,
//!   position}]}`, `scrollbar` `{thumb, track, width, radius, visibility}`.
//!
//! # Cascade and fallbacks
//!
//! [`EvalContext::resolve_style`] implements the documented cascade
//! (docs/ir-styles.md §2): **primitive built-in defaults**
//! ([`super::primitive_defaults`] — the base layer, `button`,
//! `text_input` and `select` today; empty for every other node type) <
//! frame classes **in the node's listed order** < local `style` < the
//! node's `style.<key>` data-driven paint bindings (docs/ir-data-events.md §1), merging optional fields per key.
//! The binding layer sits on top because a binding drives the key at
//! runtime — the same rule the control bindings follow ("bindings win
//! over prop literals", [`super::eval_nodes`]); the spec fixes only the
//! static cascade, so the position is a recorded decision documented at
//! [`EvalContext::resolve_style`]. Each binding ref evaluates in the
//! node's scope and the resolved value is interpreted through the same
//! per-key `parse_*` functions the class/local layers use, so data records
//! holding token-ref strings or hex literals paint exactly like the
//! equivalent literal style value. A layer value that fails to resolve
//! records a diagnostic and **leaves the previous cascade value in
//! place**. Unknown classes, unknown tokens, unknown `style.<key>` binding
//! names and invalid composites produce diagnostics, never panics.
//!
//! Composite requiredness policy (documented, since the docs fix field
//! names but not requiredness): `border`/`shadow`/`typography`/`gradient`
//! require every documented all-sides field — a partial composite is
//! meaningless; the border's optional `sides` map overrides the all-sides
//! `width` per listed side (unlisted sides keep it), and a malformed
//! `sides` map fails the whole composite like a broken required field;
//! `scrollbar` fields are individually optional (a style may set only the
//! thumb) with `visibility` defaulting to [`ScrollbarVisibility::Auto`],
//! the documented default appearance. Gradient `type` other than `linear`
//! is an identified unsupported diagnostic.
//!
//! Runtime hover/pressed/focus layers and two-way interaction are out of
//! scope. Component instance expansion (Wave 11) lives in
//! [`super::eval_components`] and feeds this cascade the merged root node;
//! frame states/breakpoints remain Wave 11 work; `image` remains
//! unpainted (Wave 13) and `overlay` paints since the overlay step (no
//! built-in cascade base — the scrim is the resolved `style.background`)
//! — `button` paints through the built-in
//! defaults of [`super::primitive_defaults`], `text_input`/`select` since
//! the leaf-controls step (static initial values only), and
//! `checkbox`/`radio`/`switch`/`slider` since the composite-controls step
//! (their cascade bases carry the label color and the disabled group
//! opacity; the indicator shapes resolve in the planner).

use super::board_canvas::parse_hex_color;
use super::diagnostics::{DiagnosticKind, RenderDiagnostic, RenderDiagnostics};
use super::eval::EvalContext;
use super::eval_nodes::{InitialControlState, Visibility};
use super::primitive_defaults;
use crate::primitives::{Align, Justify, PrimitiveProps, Props};
use crate::style::Style;
use crate::{IrValue, Node, NodeType};
use gpui_kit::Rgba;
use std::collections::BTreeMap;

/// Fixed neutral fallback text color (maintainer-approved rule,
/// docs/ir-styles.md §2): a `text` node without `style.color` renders in
/// the theme's `color.on-surface` token when it resolves, otherwise this
/// fixed mid-gray (#6b7280). It is a named constant independent of the
/// system appearance (light/dark) — uncolored text never falls through to
/// the GPUI / system Label default, so IR content colors are always
/// IR-controlled.
pub const FALLBACK_TEXT_COLOR: Rgba = Rgba {
    r: 107.0 / 255.0,
    g: 114.0 / 255.0,
    b: 128.0 / 255.0,
    a: 1.0,
};

/// Border line style of a resolved `border` composite (`style` field:
/// `solid` | `dashed` | `dotted`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderLineStyle {
    Solid,
    Dashed,
    Dotted,
}

/// Resolved `border` composite. Record-like: crate-visible fields.
///
/// `widths` holds the EFFECTIVE per-side widths `[top, right, bottom,
/// left]`: the all-sides `width` field with each `sides` entry's override
/// applied (unlisted sides keep the all-sides width). A composite without
/// `sides` resolves to a uniform `[width; 4]`, so every consumer reads
/// per-side values without re-deriving the override math.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedBorder {
    pub(crate) color: Rgba,
    pub(crate) widths: [f32; 4],
    pub(crate) style: BorderLineStyle,
}

/// Resolved `shadow` composite. Record-like: crate-visible fields.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedShadow {
    pub(crate) offset_x: f32,
    pub(crate) offset_y: f32,
    pub(crate) blur: f32,
    pub(crate) spread: f32,
    pub(crate) color: Rgba,
}

/// Resolved `typography` composite. Record-like: crate-visible fields.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTypography {
    pub(crate) font_family: String,
    pub(crate) font_size: f32,
    pub(crate) font_weight: f32,
    pub(crate) line_height: f32,
}

/// One gradient stop: `color` + `position` (0..=1 in the fixtures).
#[derive(Debug, Clone, PartialEq)]
pub struct GradientStop {
    pub(crate) color: Rgba,
    pub(crate) position: f32,
}

/// Resolved `linear` gradient composite. Record-like: crate-visible fields.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedGradient {
    pub(crate) angle: f32,
    pub(crate) stops: Vec<GradientStop>,
}

/// Resolved `background`: a flat color or a gradient.
#[derive(Debug, Clone, PartialEq)]
pub enum Background {
    Color(Rgba),
    Gradient(ResolvedGradient),
}

/// Scrollbar visibility policy (`auto` | `always` | `none`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollbarVisibility {
    Auto,
    Always,
    None,
}

/// Resolved `scrollbar` composite. Every field is optional; `visibility`
/// defaults to [`ScrollbarVisibility::Auto`]. Record-like fields.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedScrollbar {
    pub(crate) thumb: Option<Rgba>,
    pub(crate) track: Option<Rgba>,
    pub(crate) width: Option<f32>,
    pub(crate) radius: Option<f32>,
    pub(crate) visibility: ScrollbarVisibility,
}

/// The resolved presentation of one node's `style` after the full
/// base/class/local cascade. Record-like: crate-visible fields; Wave 9
/// reads them to build GPUI elements. `None` means the cascade did not
/// produce a value for that key.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedStyle {
    pub(crate) align: Option<Align>,
    pub(crate) background: Option<Background>,
    pub(crate) border: Option<ResolvedBorder>,
    pub(crate) border_color: Option<Rgba>,
    pub(crate) color: Option<Rgba>,
    pub(crate) justify: Option<Justify>,
    pub(crate) line_height: Option<f32>,
    pub(crate) opacity: Option<f32>,
    pub(crate) radius: Option<f32>,
    pub(crate) scrollbar: Option<ResolvedScrollbar>,
    pub(crate) shadow: Option<ResolvedShadow>,
    pub(crate) typography: Option<ResolvedTypography>,
}

/// The presentation seam of one node for Wave 9: visibility, resolved
/// style and initial control inputs, plus the diagnostics of the pass
/// (carried by the caller's collector).
#[derive(Debug, Clone, PartialEq)]
pub struct NodePresentation {
    visibility: Visibility,
    style: ResolvedStyle,
    control: InitialControlState,
}

impl NodePresentation {
    /// Evaluated visibility (visible / hidden / fn placeholder).
    pub fn visibility(&self) -> &Visibility {
        &self.visibility
    }

    /// Resolved style after the cascade.
    pub fn style(&self) -> &ResolvedStyle {
        &self.style
    }

    /// Initial control presentation inputs (read-only).
    pub fn control(&self) -> &InitialControlState {
        &self.control
    }
}

impl<'a> EvalContext<'a> {
    /// The presentation seam of one node: [`Visibility`], [`ResolvedStyle`]
    /// and [`InitialControlState`] in one pass. Wave 9 calls this per node
    /// and renders the result (or an identified placeholder) without ever
    /// hitting a panic on malformed or unresolved IR.
    ///
    /// The initial control state is computed FIRST and feeds the style
    /// cascade: the primitive built-in defaults base layer reads it (the
    /// disabled button opacity), so no binding is evaluated twice.
    pub fn present_node(
        &self,
        node: &Node,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> NodePresentation {
        let visibility = self.eval_visibility(node, scope, node_path, diags);
        let control = self.initial_control_state(node, scope, node_path, diags);
        let style = self.resolve_style_with_control(node, scope, node_path, &control, diags);
        NodePresentation {
            visibility,
            style,
            control,
        }
    }

    /// Resolve `node.style` through the documented cascade: the primitive
    /// built-in defaults base layer ([`super::primitive_defaults`], empty
    /// for non-interactive nodes), then frame classes in the node's listed
    /// order, then the local style, then the node's `style.<key>`
    /// data-driven paint bindings, merging optional fields per key. A
    /// layer value that fails to resolve records a diagnostic and leaves
    /// the previous cascade value in place. Unknown class names record
    /// [`DiagnosticKind::UnknownClass`] and are skipped.
    ///
    /// This entry point resolves the initial control state itself (the
    /// defaults base reads it); [`present_node`](Self::present_node) uses
    /// [`resolve_style_with_control`](Self::resolve_style_with_control)
    /// directly so the control state is evaluated exactly once per node.
    ///
    /// Cascade position of the `style.*` bindings (recorded decision):
    /// docs/ir-styles.md §2 fixes the static cascade "theme defaults <
    /// class styles (in listed order) < local `style`" and is silent on
    /// bindings; docs/ir-data-events.md §1 defines a `style.<key>` binding
    /// as the data-driven paint channel ("a `style.<key>` entry
    /// (data-driven paint from a `repeat` alias)") without pinning its
    /// cascade position either. The bindings therefore sit at the TOP of
    /// the cascade, above classes and above the local style: a binding
    /// drives the key at runtime, the same rule the control bindings
    /// already follow ("bindings win over prop literals",
    /// [`super::eval_nodes::EvalContext::initial_control_state`]). The
    /// catalog fixture confirms the reading — the `avatar` class sets
    /// `background: $color.primary` while each repeated avatar binds
    /// `style.background: @a.tone` to a per-record tone, which only
    /// shows when the binding beats the class.
    pub fn resolve_style(
        &self,
        node: &Node,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> ResolvedStyle {
        let control = self.initial_control_state(node, scope, node_path, diags);
        self.resolve_style_with_control(node, scope, node_path, &control, diags)
    }

    /// The cascade with an already-resolved [`InitialControlState`] (see
    /// [`resolve_style`](Self::resolve_style)). The first layer is the
    /// primitive built-in defaults base.
    pub(crate) fn resolve_style_with_control(
        &self,
        node: &Node,
        scope: &super::eval::EvalScope,
        node_path: &str,
        control: &InitialControlState,
        diags: &mut RenderDiagnostics,
    ) -> ResolvedStyle {
        let mut out = self.primitive_defaults_base(node, scope, node_path, control, diags);
        for class_name in &node.class {
            match self.frame.classes.get(class_name) {
                Some(class) => {
                    self.apply_style_layer(&mut out, &class.style, scope, node_path, diags)
                }
                None => diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(class_name.clone()),
                    DiagnosticKind::UnknownClass,
                    format!("class `{class_name}` is not declared in the frame classes"),
                )),
            }
        }
        self.apply_style_layer(&mut out, &node.style, scope, node_path, diags);
        self.apply_style_bindings(&mut out, node, scope, node_path, diags);
        out
    }

    /// The bottom cascade layer: the built-in defaults of the node's
    /// primitive ([`super::primitive_defaults`]). `button`, `text_input`,
    /// `select`, `checkbox`, `radio`, `switch` and `slider` are the
    /// interactive primitives with built-in defaults; every other node
    /// type gets an empty base (the pre-existing behavior). Each base
    /// reads the resolved props it needs (the button `variant`, the
    /// text_input `readonly`) and the initial control state (disabled →
    /// group opacity; readonly or disabled → the alt input chrome); its
    /// token refs resolve through the effective theme with literal
    /// fallbacks — absent optional default tokens stay silent, genuinely
    /// broken refs record a diagnostic (see
    /// [`primitive_defaults::resolve_button_style_defaults`] and
    /// [`primitive_defaults::resolve_text_input_style_defaults`]). The
    /// toggle controls (`checkbox`/`radio`/`switch`) carry the
    /// convenience-label color and the disabled opacity; the slider only
    /// the disabled opacity (their indicator shapes are synthetic
    /// children whose built-in paint the planner resolves directly). A
    /// node whose props do not match its typed shape gets no base —
    /// the planner identifies that node separately.
    fn primitive_defaults_base(
        &self,
        node: &Node,
        scope: &super::eval::EvalScope,
        node_path: &str,
        control: &InitialControlState,
        diags: &mut RenderDiagnostics,
    ) -> ResolvedStyle {
        let resolve_token = |token: &str| self.themes.resolve_token(&self.theme_ref, token);
        match NodeType::try_from(node.kind.as_str()) {
            Ok(NodeType::Button) => {
                let variant = match &node.props {
                    Props::Primitive(PrimitiveProps::Button(props)) => props
                        .variant
                        .as_ref()
                        .and_then(|prop| self.eval_prop(scope, prop, node_path, diags)),
                    // Absent props parse as the empty-map sentinel
                    // (docs/ir.md §3): a button with no props key is
                    // all-defaults.
                    Props::Component(map) if map.is_empty() => None,
                    _ => return ResolvedStyle::default(),
                };
                let disabled = control.disabled().unwrap_or(false);
                primitive_defaults::resolve_button_style_defaults(
                    variant,
                    disabled,
                    &resolve_token,
                    node_path,
                    diags,
                )
            }
            Ok(NodeType::TextInput) => {
                let readonly = match &node.props {
                    Props::Primitive(PrimitiveProps::TextInput(props)) => props
                        .readonly
                        .as_ref()
                        .and_then(|prop| self.eval_prop(scope, prop, node_path, diags))
                        .unwrap_or(false),
                    Props::Component(map) if map.is_empty() => false,
                    _ => return ResolvedStyle::default(),
                };
                let disabled = control.disabled().unwrap_or(false);
                primitive_defaults::resolve_text_input_style_defaults(
                    readonly,
                    disabled,
                    &resolve_token,
                    node_path,
                    diags,
                )
            }
            Ok(NodeType::Select) => {
                // No prop feeds the select base (disabled arrives via
                // the control state), but a mismatched props shape gets
                // no base either.
                match &node.props {
                    Props::Primitive(PrimitiveProps::Select(_)) => {}
                    Props::Component(map) if map.is_empty() => {}
                    _ => return ResolvedStyle::default(),
                }
                let disabled = control.disabled().unwrap_or(false);
                primitive_defaults::resolve_select_style_defaults(
                    disabled,
                    &resolve_token,
                    node_path,
                    diags,
                )
            }
            Ok(node_type @ (NodeType::Checkbox | NodeType::Radio | NodeType::Switch)) => {
                // The toggle controls paint no chrome of their own (the
                // indicator shapes are synthetic children planned in
                // `frame_plan`); the base carries the convenience-label
                // color and the disabled group opacity. A mismatched
                // props shape gets no base — the planner identifies that
                // node separately.
                let shape_ok = match &node.props {
                    Props::Primitive(p) => p.kind() == node_type,
                    Props::Component(map) => map.is_empty(),
                };
                if !shape_ok {
                    return ResolvedStyle::default();
                }
                let disabled = control.disabled().unwrap_or(false);
                primitive_defaults::resolve_toggle_style_defaults(
                    disabled,
                    &resolve_token,
                    node_path,
                    diags,
                )
            }
            Ok(NodeType::Slider) => {
                // No prop feeds the slider base (disabled arrives via
                // the control state), but a mismatched props shape gets
                // no base either.
                match &node.props {
                    Props::Primitive(PrimitiveProps::Slider(_)) => {}
                    Props::Component(map) if map.is_empty() => {}
                    _ => return ResolvedStyle::default(),
                }
                let disabled = control.disabled().unwrap_or(false);
                primitive_defaults::resolve_slider_style_defaults(
                    disabled,
                    &resolve_token,
                    node_path,
                    diags,
                )
            }
            _ => ResolvedStyle::default(),
        }
    }

    /// Apply the node's `style.<key>` data-driven paint bindings
    /// (docs/ir-data-events.md §1) as the topmost cascade layer, per key.
    ///
    /// Each binding value is a pure `@...` reference (the load-time
    /// validator rejects any other shape in binding position) evaluated in
    /// the NODE's scope — repeat aliases, frame state, inline data, the
    /// same resolution [`super::eval::EvalContext::eval_reference`] uses
    /// for the control bindings. The resolved [`IrValue`] is then
    /// interpreted exactly like the equivalent literal style value for
    /// that key, through the same per-key parsers the class/local layers
    /// use, so a data record holding a token-ref string (`"$color.success-soft"`)
    /// or a hex literal (`"#e5f6ec"`) paints identically to the literal
    /// style value.
    ///
    /// Failures never panic and never silently skip: an unresolvable ref
    /// records the reference diagnostic from `eval_reference`, an unknown
    /// `style.<key>` name records [`DiagnosticKind::UnknownStyleKey`], and
    /// a value that fails interpretation records the per-key diagnostic —
    /// in every case the previous cascade value stays in place.
    fn apply_style_bindings(
        &self,
        out: &mut ResolvedStyle,
        node: &Node,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) {
        for (name, reference) in &node.bindings {
            let Some(key) = name.strip_prefix("style.") else {
                continue;
            };
            // One arm per key of the closed style vocabulary (src/style.rs).
            // The reference resolves only inside a known-key arm, so an
            // unknown key is always identified as `UnknownStyleKey` and
            // never produces a secondary ref diagnostic.
            macro_rules! binding {
                ($field:ident, $parse:ident) => {
                    if let Some(value) = self.eval_reference(scope, reference, node_path, diags)
                        && let Some(resolved) = self.$parse(value, node_path, diags)
                    {
                        out.$field = Some(resolved);
                    }
                };
            }
            match key {
                "align" => binding!(align, parse_align),
                "background" => binding!(background, parse_background),
                "border" => binding!(border, parse_border),
                "border-color" => binding!(border_color, parse_color),
                "color" => binding!(color, parse_color),
                "justify" => binding!(justify, parse_justify),
                "line-height" => binding!(line_height, parse_number),
                "opacity" => binding!(opacity, parse_opacity),
                "radius" => binding!(radius, parse_dimension),
                "scrollbar" => binding!(scrollbar, parse_scrollbar),
                "shadow" => binding!(shadow, parse_shadow),
                "typography" => binding!(typography, parse_typography),
                _ => diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(name.clone()),
                    DiagnosticKind::UnknownStyleKey,
                    format!(
                        "`{name}` is not a style key of the closed vocabulary \
                         (align, background, border, border-color, color, justify, line-height, \
                         opacity, radius, scrollbar, shadow, typography); keeping the previous \
                         cascade value"
                    ),
                )),
            }
        }
    }

    /// Apply one style layer (a class bundle or the local style) onto the
    /// cascade, per key. Failures keep the previous value.
    fn apply_style_layer(
        &self,
        out: &mut ResolvedStyle,
        style: &Style,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) {
        macro_rules! layer {
            ($field:ident, $value:expr, $resolve:ident) => {
                if let Some(value) = $value {
                    if let Some(resolved) = self.$resolve(value, scope, node_path, diags) {
                        out.$field = Some(resolved);
                    }
                }
            };
        }
        layer!(align, &style.align, resolve_align);
        layer!(background, &style.background, resolve_background);
        layer!(border, &style.border, resolve_border);
        layer!(border_color, &style.border_color, resolve_color);
        layer!(color, &style.color, resolve_color);
        layer!(justify, &style.justify, resolve_justify);
        layer!(line_height, &style.line_height, resolve_number);
        layer!(opacity, &style.opacity, resolve_opacity);
        layer!(radius, &style.radius, resolve_dimension);
        layer!(scrollbar, &style.scrollbar, resolve_scrollbar);
        layer!(shadow, &style.shadow, resolve_shadow);
        layer!(typography, &style.typography, resolve_typography);
    }

    // ------------------------------------------------------------------
    // Value interpretation
    // ------------------------------------------------------------------

    /// Evaluate a style value (refs resolved, `$` passed through) and
    /// dereference one level of `$group.name` token ref through the
    /// effective theme. Composite maps pass through with their fields
    /// intact for the per-field parsers.
    fn eval_style_value(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<IrValue> {
        let value = self.eval_ir_value(scope, value, node_path, diags)?;
        self.dereference_token(value, node_path, diags)
    }

    /// Resolve a `$group.name` string through the theme set (one level;
    /// DTCG aliases inside token values are already followed by
    /// `ThemeSet::resolve_token`). Any other value passes through.
    fn dereference_token(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<IrValue> {
        if let IrValue::Str(text) = &value
            && text.starts_with('$')
        {
            return self.token_value(text, node_path, diags);
        }
        Some(value)
    }

    /// Resolve one token ref through the effective theme/mode.
    fn token_value(
        &self,
        reference: &str,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<IrValue> {
        match self.themes.resolve_token(&self.theme_ref, reference) {
            Ok(value) => Some(value),
            Err(err) => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(reference.to_string()),
                    DiagnosticKind::UnknownToken,
                    format!("token `{reference}` does not resolve: {err}"),
                ));
                None
            }
        }
    }

    /// Resolve a `$group.name` token ref to a finite px dimension (layout
    /// props: `gap`, `padding`, `margin`, fixed sizes, min/max, grid tracks).
    /// Shared with the Wave 9 planner (`super::frame_plan`), which reads
    /// layout props as token refs and needs the same parsing rules as style
    /// dimensions. Failures record a diagnostic and yield `None`.
    pub(crate) fn resolve_token_dimension(
        &self,
        token: &str,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<f32> {
        let value = self.token_value(token, node_path, diags)?;
        self.parse_dimension(value, node_path, diags)
    }

    /// The default text color for a text node that declares no
    /// `style.color` (docs/ir-styles.md §2, maintainer-approved rule): the
    /// theme's `color.on-surface` token when it resolves, otherwise the
    /// fixed neutral [`FALLBACK_TEXT_COLOR`]. IR content colors never
    /// follow the system appearance and never fall through to the GPUI /
    /// system Label default. Quiet on purpose: an unresolvable default is
    /// a fallback, not a finding.
    pub(crate) fn default_text_color(&self) -> Rgba {
        match self
            .themes
            .resolve_token(&self.theme_ref, "$color.on-surface")
        {
            Ok(IrValue::Str(text)) => parse_hex_color(&text).unwrap_or(FALLBACK_TEXT_COLOR),
            _ => FALLBACK_TEXT_COLOR,
        }
    }

    /// `color` / `border-color`: a hex literal or a color token.
    fn resolve_color(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Rgba> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_color(value, node_path, diags)
    }

    /// Parse a color value: `#RRGGBB`/`#RRGGBBAA` hex (shared parser) or a
    /// token ref resolving to one.
    fn parse_color(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Rgba> {
        let value = self.dereference_token(value, node_path, diags)?;
        match value {
            IrValue::Str(text) => match parse_hex_color(&text) {
                Some(color) => Some(color),
                None => {
                    diags.push(RenderDiagnostic::new(
                        node_path,
                        Some(text),
                        DiagnosticKind::InvalidColor,
                        "expected a `#RRGGBB`/`#RRGGBBAA` hex color",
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
                        "expected a hex color string, found {}",
                        super::eval::shape(&other)
                    ),
                ));
                None
            }
        }
    }

    /// `radius` and dimension composite fields: a finite `Npx` string, a
    /// finite number, or a token ref resolving to one. No unit algebra.
    fn resolve_dimension(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<f32> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_dimension(value, node_path, diags)
    }

    /// Parse a dimension value (after token dereference).
    fn parse_dimension(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<f32> {
        let value = self.dereference_token(value, node_path, diags)?;
        match value {
            IrValue::Str(text) => match text.strip_suffix("px") {
                Some(number) => match number.parse::<f32>() {
                    Ok(parsed) if parsed.is_finite() => Some(parsed),
                    _ => {
                        diags.push(RenderDiagnostic::new(
                            node_path,
                            Some(text.clone()),
                            DiagnosticKind::InvalidDimension,
                            format!("`{number}` is not a finite px dimension"),
                        ));
                        None
                    }
                },
                None => {
                    diags.push(RenderDiagnostic::new(
                        node_path,
                        Some(text),
                        DiagnosticKind::InvalidDimension,
                        "expected an `Npx` dimension string (no unit algebra)",
                    ));
                    None
                }
            },
            IrValue::Int(i) => Some(i as f32),
            IrValue::Float(f) if f.is_finite() => Some(f as f32),
            other => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    None,
                    DiagnosticKind::InvalidDimension,
                    format!(
                        "expected a px dimension or number, found {}",
                        super::eval::shape(&other)
                    ),
                ));
                None
            }
        }
    }

    /// `opacity` / `line-height` and numeric composite fields: a finite
    /// number, an `Npx` string (line-height), or a token ref resolving to
    /// one.
    fn resolve_number(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<f32> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_number(value, node_path, diags)
    }

    /// Parse a numeric value (after token dereference).
    fn parse_number(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<f32> {
        let value = self.dereference_token(value, node_path, diags)?;
        match value {
            IrValue::Int(i) => Some(i as f32),
            IrValue::Float(f) if f.is_finite() => Some(f as f32),
            IrValue::Str(text) => match text.strip_suffix("px") {
                Some(number) => match number.parse::<f32>() {
                    Ok(parsed) if parsed.is_finite() => Some(parsed),
                    _ => {
                        diags.push(RenderDiagnostic::new(
                            node_path,
                            Some(text.clone()),
                            DiagnosticKind::InvalidNumber,
                            format!("`{number}` is not a finite number"),
                        ));
                        None
                    }
                },
                None => {
                    diags.push(RenderDiagnostic::new(
                        node_path,
                        Some(text),
                        DiagnosticKind::InvalidNumber,
                        "expected a finite number",
                    ));
                    None
                }
            },
            other => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    None,
                    DiagnosticKind::InvalidNumber,
                    format!(
                        "expected a finite number, found {}",
                        super::eval::shape(&other)
                    ),
                ));
                None
            }
        }
    }

    /// `opacity`: a finite number in the documented `0.0..=1.0` range, or a
    /// `$number.*` token resolving to one (docs/ir-styles.md §3 maps
    /// `number` -> `opacity`; src/style.rs documents "literal 0-1").
    /// `Npx` strings, numeric strings and out-of-range or non-finite values
    /// are rejected with [`DiagnosticKind::InvalidNumber`].
    ///
    /// Line-height deliberately keeps the general [`EvalContext::resolve_number`]
    /// shape (`$number.*` token, finite number or `Npx` string): the normative
    /// docs do not restrict it further, and composite `lineHeight` fields
    /// carry `Npx` strings in every fixture.
    fn resolve_opacity(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<f32> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_opacity(value, node_path, diags)
    }

    /// Interpret an evaluated `opacity` value (shared by the class/local
    /// layers and the `style.opacity` binding layer): a finite number in
    /// the documented `0.0..=1.0` range.
    fn parse_opacity(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<f32> {
        let value = self.dereference_token(value, node_path, diags)?;
        let number = match value {
            IrValue::Int(i) => i as f64,
            IrValue::Float(f) if f.is_finite() => f,
            IrValue::Float(_) => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    None,
                    DiagnosticKind::InvalidNumber,
                    "opacity must be a finite number in 0..=1",
                ));
                return None;
            }
            IrValue::Str(text) => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(text),
                    DiagnosticKind::InvalidNumber,
                    "opacity accepts a finite number or a `$number.*` token, not a string",
                ));
                return None;
            }
            other => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    None,
                    DiagnosticKind::InvalidNumber,
                    format!(
                        "opacity expects a finite number, found {}",
                        super::eval::shape(&other)
                    ),
                ));
                return None;
            }
        };
        if !(0.0..=1.0).contains(&number) {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidNumber,
                format!("opacity {number} is outside the documented 0.0..=1.0 range"),
            ));
            return None;
        }
        Some(number as f32)
    }

    /// `align`: a literal enum name or a token ref resolving to one.
    fn resolve_align(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Align> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_align(value, node_path, diags)
    }

    /// Interpret an evaluated `align` value (shared by the class/local
    /// layers and the `style.align` binding layer).
    fn parse_align(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Align> {
        let value = self.dereference_token(value, node_path, diags)?;
        let IrValue::Str(text) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidEnumValue,
                "expected an align literal string",
            ));
            return None;
        };
        match text.as_str() {
            "start" => Some(Align::Start),
            "center" => Some(Align::Center),
            "end" => Some(Align::End),
            "stretch" => Some(Align::Stretch),
            _ => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(text),
                    DiagnosticKind::InvalidEnumValue,
                    "unknown align value (expected start|center|end|stretch)",
                ));
                None
            }
        }
    }

    /// `justify`: a literal enum name or a token ref resolving to one.
    fn resolve_justify(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Justify> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_justify(value, node_path, diags)
    }

    /// Interpret an evaluated `justify` value (shared by the class/local
    /// layers and the `style.justify` binding layer).
    fn parse_justify(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Justify> {
        let value = self.dereference_token(value, node_path, diags)?;
        let IrValue::Str(text) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidEnumValue,
                "expected a justify literal string",
            ));
            return None;
        };
        match text.as_str() {
            "start" => Some(Justify::Start),
            "center" => Some(Justify::Center),
            "end" => Some(Justify::End),
            "between" => Some(Justify::Between),
            "around" => Some(Justify::Around),
            _ => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(text),
                    DiagnosticKind::InvalidEnumValue,
                    "unknown justify value (expected start|center|end|between|around)",
                ));
                None
            }
        }
    }

    /// `background`: a color or a `linear` gradient composite.
    fn resolve_background(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Background> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_background(value, node_path, diags)
    }

    /// Interpret an evaluated `background` value (shared by the
    /// class/local layers and the `style.background` binding layer): a
    /// composite map is a gradient, anything else a color.
    fn parse_background(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Background> {
        let value = self.dereference_token(value, node_path, diags)?;
        match value {
            IrValue::Map(map) => self
                .parse_gradient(map, node_path, diags)
                .map(Background::Gradient),
            other => self
                .parse_color(other, node_path, diags)
                .map(Background::Color),
        }
    }

    // ------------------------------------------------------------------
    // Composites (field names exactly as in the fixtures/docs)
    // ------------------------------------------------------------------

    /// `border`: `{color, width, style}` plus an optional `sides` map of
    /// per-side width overrides — every documented all-sides field
    /// required, `sides` optional.
    fn resolve_border(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedBorder> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_border(value, node_path, diags)
    }

    /// Interpret an evaluated `border` value (shared by the class/local
    /// layers and the `style.border` binding layer): a composite map with
    /// every documented all-sides field plus the optional `sides` per-side
    /// width overrides.
    fn parse_border(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedBorder> {
        let value = self.dereference_token(value, node_path, diags)?;
        let IrValue::Map(map) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "expected a border composite map {color, width, style, sides?}",
            ));
            return None;
        };
        let color = self
            .required_field(&map, "color", node_path, diags)
            .and_then(|v| self.parse_color(v, node_path, diags))?;
        let width = self
            .required_field(&map, "width", node_path, diags)
            .and_then(|v| self.parse_dimension(v, node_path, diags))?;
        let style = self
            .required_field(&map, "style", node_path, diags)
            .and_then(|v| self.parse_border_style(v, node_path, diags))?;
        let widths = self.parse_border_sides(&map, width, node_path, diags)?;
        Some(ResolvedBorder {
            color,
            widths,
            style,
        })
    }

    /// The optional `sides` map of a `border` composite: per-side width
    /// overrides keyed by `top`/`right`/`bottom`/`left`, each entry a
    /// `{width}` map (a dimension, token refs allowed). A listed side
    /// overrides the all-sides `width`; unlisted sides keep it, so a
    /// bottom-only rule reads `{..., "width": "0px", "sides": {"bottom":
    /// {"width": "1px"}}}` and a kbd-style rule (1px all around, 2px
    /// bottom) reads `{..., "width": "1px", "sides": {"bottom": {"width":
    /// "2px"}}}`.
    ///
    /// Per-side COLOR and STYLE are deliberately not supported: GPUI
    /// paints one border color and one line style per quad
    /// (`gpui::quad` takes a single `border_color`/`border_style`), so
    /// per-side colors would need one quad per side with corner-radius
    /// double-paint artifacts. An entry carrying `color`/`style` (or any
    /// unknown field), an unknown side name, or a malformed entry is an
    /// invalid composite: diagnostic + the whole border fails to resolve,
    /// the same policy as a broken required field.
    fn parse_border_sides(
        &self,
        map: &BTreeMap<String, IrValue>,
        base_width: f32,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<[f32; 4]> {
        let Some(sides) = map.get("sides") else {
            return Some([base_width; 4]);
        };
        let sides = self.dereference_token(sides.clone(), node_path, diags)?;
        let IrValue::Map(sides) = sides else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "expected the border `sides` map {top?, right?, bottom?, left?}",
            ));
            return None;
        };
        const SIDE_NAMES: [(&str, usize); 4] =
            [("top", 0), ("right", 1), ("bottom", 2), ("left", 3)];
        let mut widths = [base_width; 4];
        for (name, value) in &sides {
            let Some(&(_, index)) = SIDE_NAMES.iter().find(|(side, _)| side == name) else {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(name.clone()),
                    DiagnosticKind::InvalidComposite,
                    "unknown border side (expected top|right|bottom|left)",
                ));
                return None;
            };
            let IrValue::Map(entry) = value else {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(name.clone()),
                    DiagnosticKind::InvalidComposite,
                    "expected a border side entry map {width}",
                ));
                return None;
            };
            for field in entry.keys() {
                if field != "width" {
                    let message = if field == "color" || field == "style" {
                        "per-side border color/style are not supported (GPUI paints one border color and style per quad); only `width` is allowed in a side entry"
                    } else {
                        "unknown border side entry field (expected `width`)"
                    };
                    diags.push(RenderDiagnostic::new(
                        node_path,
                        Some(format!("{name}.{field}")),
                        DiagnosticKind::InvalidComposite,
                        message,
                    ));
                    return None;
                }
            }
            let width = self
                .required_field(entry, "width", node_path, diags)
                .and_then(|v| self.parse_dimension(v, node_path, diags))?;
            widths[index] = width;
        }
        Some(widths)
    }

    fn parse_border_style(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<BorderLineStyle> {
        let value = self.dereference_token(value, node_path, diags)?;
        let IrValue::Str(text) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "expected a border style string",
            ));
            return None;
        };
        match text.as_str() {
            "solid" => Some(BorderLineStyle::Solid),
            "dashed" => Some(BorderLineStyle::Dashed),
            "dotted" => Some(BorderLineStyle::Dotted),
            _ => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(text),
                    DiagnosticKind::InvalidComposite,
                    "unknown border style (expected solid|dashed|dotted)",
                ));
                None
            }
        }
    }

    /// `shadow`: `{offsetX, offsetY, blur, spread, color}` — all required.
    fn resolve_shadow(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedShadow> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_shadow(value, node_path, diags)
    }

    /// Interpret an evaluated `shadow` value (shared by the class/local
    /// layers and the `style.shadow` binding layer): a composite map with
    /// every documented field.
    fn parse_shadow(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedShadow> {
        let value = self.dereference_token(value, node_path, diags)?;
        let IrValue::Map(map) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "expected a shadow composite map {offsetX, offsetY, blur, spread, color}",
            ));
            return None;
        };
        let offset_x = self
            .required_field(&map, "offsetX", node_path, diags)
            .and_then(|v| self.parse_dimension(v, node_path, diags))?;
        let offset_y = self
            .required_field(&map, "offsetY", node_path, diags)
            .and_then(|v| self.parse_dimension(v, node_path, diags))?;
        let blur = self
            .required_field(&map, "blur", node_path, diags)
            .and_then(|v| self.parse_dimension(v, node_path, diags))?;
        let spread = self
            .required_field(&map, "spread", node_path, diags)
            .and_then(|v| self.parse_dimension(v, node_path, diags))?;
        let color = self
            .required_field(&map, "color", node_path, diags)
            .and_then(|v| self.parse_color(v, node_path, diags))?;
        Some(ResolvedShadow {
            offset_x,
            offset_y,
            blur,
            spread,
            color,
        })
    }

    /// `typography`: `{fontFamily, fontSize, fontWeight, lineHeight}` —
    /// all required.
    fn resolve_typography(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedTypography> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_typography(value, node_path, diags)
    }

    /// Interpret an evaluated `typography` value (shared by the
    /// class/local layers and the `style.typography` binding layer): a
    /// composite map with every documented field.
    fn parse_typography(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedTypography> {
        let value = self.dereference_token(value, node_path, diags)?;
        let IrValue::Map(map) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "expected a typography composite map {fontFamily, fontSize, fontWeight, lineHeight}",
            ));
            return None;
        };
        let font_family = self
            .required_field(&map, "fontFamily", node_path, diags)
            .and_then(|v| self.parse_font_family(v, node_path, diags))?;
        let font_size = self
            .required_field(&map, "fontSize", node_path, diags)
            .and_then(|v| self.parse_dimension(v, node_path, diags))?;
        let font_weight = self
            .required_field(&map, "fontWeight", node_path, diags)
            .and_then(|v| self.parse_number(v, node_path, diags))?;
        let line_height = self
            .required_field(&map, "lineHeight", node_path, diags)
            .and_then(|v| self.parse_dimension(v, node_path, diags))?;
        Some(ResolvedTypography {
            font_family,
            font_size,
            font_weight,
            line_height,
        })
    }

    fn parse_font_family(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<String> {
        let value = self.dereference_token(value, node_path, diags)?;
        match value {
            IrValue::Str(text) if !text.is_empty() => Some(text),
            other => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    None,
                    DiagnosticKind::InvalidComposite,
                    format!(
                        "expected a non-empty font family string, found {}",
                        super::eval::shape(&other)
                    ),
                ));
                None
            }
        }
    }

    /// `scrollbar`: `{thumb, track, width, radius, visibility}` — fields
    /// individually optional, `visibility` defaulting to `auto`.
    fn resolve_scrollbar(
        &self,
        value: &IrValue,
        scope: &super::eval::EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedScrollbar> {
        let value = self.eval_style_value(value, scope, node_path, diags)?;
        self.parse_scrollbar(value, node_path, diags)
    }

    /// Interpret an evaluated `scrollbar` value (shared by the class/local
    /// layers and the `style.scrollbar` binding layer): a composite map
    /// whose fields are individually optional.
    fn parse_scrollbar(
        &self,
        value: IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedScrollbar> {
        let value = self.dereference_token(value, node_path, diags)?;
        let IrValue::Map(map) = value else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                "expected a scrollbar composite map {thumb, track, width, radius, visibility}",
            ));
            return None;
        };
        // Fields are individually optional; an invalid present field is
        // dropped with a diagnostic.
        let thumb = map
            .get("thumb")
            .cloned()
            .and_then(|v| self.parse_color(v, node_path, diags));
        let track = map
            .get("track")
            .cloned()
            .and_then(|v| self.parse_color(v, node_path, diags));
        let width = map
            .get("width")
            .cloned()
            .and_then(|v| self.parse_dimension(v, node_path, diags));
        let radius = map
            .get("radius")
            .cloned()
            .and_then(|v| self.parse_dimension(v, node_path, diags));
        let visibility = match map.get("visibility") {
            None => ScrollbarVisibility::Auto,
            Some(IrValue::Str(text)) => match text.as_str() {
                "auto" => ScrollbarVisibility::Auto,
                "always" => ScrollbarVisibility::Always,
                "none" => ScrollbarVisibility::None,
                _ => {
                    diags.push(RenderDiagnostic::new(
                        node_path,
                        Some(text.clone()),
                        DiagnosticKind::InvalidEnumValue,
                        "unknown scrollbar visibility (expected auto|always|none); defaulting to auto",
                    ));
                    ScrollbarVisibility::Auto
                }
            },
            Some(_) => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    None,
                    DiagnosticKind::InvalidEnumValue,
                    "scrollbar visibility must be a string; defaulting to auto",
                ));
                ScrollbarVisibility::Auto
            }
        };
        Some(ResolvedScrollbar {
            thumb,
            track,
            width,
            radius,
            visibility,
        })
    }

    fn parse_gradient(
        &self,
        map: BTreeMap<String, IrValue>,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<ResolvedGradient> {
        let kind = self.required_field(&map, "type", node_path, diags)?;
        let IrValue::Str(kind) = kind else {
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::UnsupportedGradientType,
                "gradient type must be a string",
            ));
            return None;
        };
        if kind != "linear" {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(kind),
                DiagnosticKind::UnsupportedGradientType,
                "only `linear` gradients are supported",
            ));
            return None;
        }
        let angle = self
            .required_field(&map, "angle", node_path, diags)
            .and_then(|v| self.parse_number(v, node_path, diags))?;
        let stops = self.required_field(&map, "stops", node_path, diags)?;
        let IrValue::List(stops) = stops else {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some("stops".to_string()),
                DiagnosticKind::InvalidComposite,
                "gradient stops must be a list of {color, position} maps",
            ));
            return None;
        };
        let mut parsed = Vec::with_capacity(stops.len());
        for stop in stops {
            let IrValue::Map(stop) = stop else {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some("stops".to_string()),
                    DiagnosticKind::InvalidComposite,
                    "gradient stop must be a {color, position} map",
                ));
                return None;
            };
            let color = self
                .required_field(&stop, "color", node_path, diags)
                .and_then(|v| self.parse_color(v, node_path, diags))?;
            let position = self
                .required_field(&stop, "position", node_path, diags)
                .and_then(|v| self.parse_number(v, node_path, diags))?;
            parsed.push(GradientStop { color, position });
        }
        Some(ResolvedGradient {
            angle,
            stops: parsed,
        })
    }

    /// Fetch a required composite field, recording a diagnostic when
    /// absent.
    fn required_field(
        &self,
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
                    format!("composite is missing the required `{field}` field"),
                ));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::loader::load_project;
    use crate::values::Position;
    use crate::{Frame, Placement, Theme, ThemeSet, Workspace};
    use gpui_kit::{rgb, rgba};
    use std::path::Path;

    /// A constructed theme set covering every composite group the example
    /// themes lack (`number`, `scrollbar`), plus a `dark` override mode
    /// that extends the base to prove the mode cascade is reused.
    fn constructed_themes() -> ThemeSet {
        let base: Theme = serde_json::from_str(
            r##"{
                "name": "test", "mode": "light",
                "groups": {
                    "color": { "$type": "color", "tokens": {
                        "surface": { "$value": "#ffffff" },
                        "primary": { "$value": "#4f46e5" },
                        "text": { "$value": "#1a1a1a" }
                    } },
                    "radius": { "$type": "dimension", "tokens": {
                        "md": { "$value": "8px" }
                    } },
                    "number": { "$type": "number", "tokens": {
                        "half": { "$value": 0.5 },
                        "lh": { "$value": 20 }
                    } },
                    "border": { "$type": "border", "tokens": {
                        "subtle": { "$value": { "color": "#e4e4e7", "width": "1px", "style": "solid" } }
                    } },
                    "shadow": { "$type": "shadow", "tokens": {
                        "menu": { "$value": { "offsetX": "0px", "offsetY": "8px", "blur": "24px", "spread": "0px", "color": "#00000033" } }
                    } },
                    "type": { "$type": "typography", "tokens": {
                        "body": { "$value": { "fontFamily": "Inter", "fontSize": "14px", "fontWeight": 400, "lineHeight": "20px" } }
                    } },
                    "gradient": { "$type": "gradient", "tokens": {
                        "fade": { "$value": { "type": "linear", "angle": 90, "stops": [
                            { "color": "#000000", "position": 0 },
                            { "color": "#ffffff", "position": 1 }
                        ] } }
                    } },
                    "scrollbar": { "$type": "scrollbar", "tokens": {
                        "default": { "$value": { "thumb": "#888888", "track": "#eeeeee", "width": 8, "radius": 4, "visibility": "auto" } }
                    } }
                }
            }"##,
        )
        .unwrap();
        let dark: Theme = serde_json::from_str(
            r##"{
                "name": "test", "mode": "dark", "extends": "test",
                "groups": {
                    "color": { "$type": "color", "tokens": {
                        "surface": { "$value": "#000000" }
                    } }
                }
            }"##,
        )
        .unwrap();
        ThemeSet::new(&[base, dark]).unwrap()
    }

    /// A constructed frame using the `test` theme, with two classes.
    fn constructed_frame() -> Frame {
        let doc: Document = serde_json::from_str(
            r#"{
                "Frame": {
                    "id": "presented",
                    "theme": { "name": "test", "mode": "light" },
                    "viewport": { "width": 800, "height": 600 },
                    "classes": {
                        "a": { "style": { "background": "$color.surface" } },
                        "b": { "style": { "background": "$color.primary", "color": "$color.text" } }
                    },
                    "root": { "id": "root", "type": "page" }
                }
            }"#,
        )
        .unwrap();
        let Document::Frame(frame) = doc else {
            panic!("expected Frame");
        };
        *frame
    }

    fn ctx<'a>(
        workspace: &'a Workspace,
        themes: &'a ThemeSet,
        frame: &'a Frame,
    ) -> EvalContext<'a> {
        EvalContext::new(workspace, themes, "presented.frame.json", frame, None)
    }

    fn parse_node(json: &str) -> Node {
        serde_json::from_str(json).unwrap()
    }

    fn workspace() -> Workspace {
        Workspace::default()
    }

    // -- token resolution -------------------------------------------------

    #[test]
    fn tokens_resolve_through_the_effective_mode_and_extends_cascade() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Base mode: the mode document's own value.
        assert_eq!(
            ctx.token_value("$color.surface", "root", &mut diags),
            Some(IrValue::Str("#ffffff".into()))
        );
        // A token the mode does not carry falls back through `extends`.
        assert_eq!(
            ctx.token_value("$color.primary", "root", &mut diags),
            Some(IrValue::Str("#4f46e5".into()))
        );

        // A placement mode override selects the override document.
        let placement = Placement {
            id: "p".into(),
            frame: "presented.frame.json".into(),
            position: Position { x: 0, y: 0 },
            viewport: None,
            mode: Some("dark".into()),
            state: None,
        };
        let ctx = EvalContext::new(
            &workspace,
            &themes,
            "presented.frame.json",
            &frame,
            Some(&placement),
        );
        assert_eq!(ctx.theme_ref().mode, "dark");
        assert_eq!(
            ctx.token_value("$color.surface", "root", &mut diags),
            Some(IrValue::Str("#000000".into()))
        );
        assert!(diags.is_empty());

        // Unknown token: structured diagnostic, no panic.
        assert!(
            ctx.token_value("$color.nope", "root/n", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnknownToken
        );
    }

    #[test]
    fn tokens_resolve_against_the_real_example_themes() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("hello_tabs_proto");
        let workspace = load_project(&dir).expect("load example project");
        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
        let frame = &workspace
            .frames
            .iter()
            .find(|(p, _)| p == "hello.frame.json")
            .unwrap()
            .1;
        let ctx = EvalContext::new(&workspace, &themes, "hello.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        // brand light: surface = #ffffff, canvas = #f0f0f2 (the fixtures).
        assert_eq!(
            ctx.token_value("$color.surface", "root", &mut diags),
            Some(IrValue::Str("#ffffff".into()))
        );
        assert_eq!(
            ctx.token_value("$color.canvas", "root", &mut diags),
            Some(IrValue::Str("#f0f0f2".into()))
        );
        assert!(diags.is_empty());
    }

    // -- every Style key ---------------------------------------------------

    #[test]
    fn every_style_key_resolves_to_its_documented_shape() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "style": {
                     "align": "center",
                     "justify": "between",
                     "background": "$color.surface",
                     "color": "$color.text",
                     "border-color": "$color.primary",
                     "border": "$border.subtle",
                     "shadow": "$shadow.menu",
                     "typography": "$type.body",
                     "radius": "$radius.md",
                     "opacity": "$number.half",
                     "line-height": "$number.lh",
                     "scrollbar": "$scrollbar.default"
                 } }"#,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());

        assert_eq!(style.align, Some(Align::Center));
        assert_eq!(style.justify, Some(Justify::Between));
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));
        assert_eq!(style.border_color, Some(rgb(0x4f46e5)));
        assert_eq!(style.radius, Some(8.0));
        assert_eq!(style.opacity, Some(0.5));
        assert_eq!(style.line_height, Some(20.0));

        let border = style.border.expect("border resolved");
        assert_eq!(border.color, rgb(0xe4e4e7));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(border.style, BorderLineStyle::Solid);

        let shadow = style.shadow.expect("shadow resolved");
        assert_eq!((shadow.offset_x, shadow.offset_y), (0.0, 8.0));
        assert_eq!((shadow.blur, shadow.spread), (24.0, 0.0));
        assert_eq!(shadow.color, rgba(0x00000033));

        let typo = style.typography.expect("typography resolved");
        assert_eq!(typo.font_family, "Inter");
        assert_eq!(
            (typo.font_size, typo.font_weight, typo.line_height),
            (14.0, 400.0, 20.0)
        );

        let scrollbar = style.scrollbar.expect("scrollbar resolved");
        assert_eq!(scrollbar.thumb, Some(rgb(0x888888)));
        assert_eq!(scrollbar.track, Some(rgb(0xeeeeee)));
        assert_eq!((scrollbar.width, scrollbar.radius), (Some(8.0), Some(4.0)));
        assert_eq!(scrollbar.visibility, ScrollbarVisibility::Auto);
    }

    #[test]
    fn background_accepts_gradient_tokens_and_literal_composites() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        let node = parse_node(
            r#"{ "id": "n", "type": "container", "style": { "background": "$gradient.fade" } }"#,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        let Some(Background::Gradient(gradient)) = style.background else {
            panic!("expected a gradient background");
        };
        assert_eq!(gradient.angle, 90.0);
        assert_eq!(gradient.stops.len(), 2);
        assert_eq!(gradient.stops[0].color, rgb(0x000000));
        assert_eq!(gradient.stops[0].position, 0.0);
        assert_eq!(gradient.stops[1].color, rgb(0xffffff));
        assert_eq!(gradient.stops[1].position, 1.0);

        // A literal gradient composite works too.
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "background": { "type": "linear", "angle": 45,
                             "stops": [ { "color": "#112233", "position": 0.5 } ] } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        let Some(Background::Gradient(gradient)) = style.background else {
            panic!("expected a gradient background");
        };
        assert_eq!(gradient.angle, 45.0);
        assert_eq!(gradient.stops[0].color, rgb(0x112233));
        assert_eq!(gradient.stops[0].position, 0.5);
        assert!(diags.is_empty());
    }

    // -- cascade ------------------------------------------------------------

    #[test]
    fn classes_apply_in_listed_order_then_local_style_wins() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Class a sets background surface; class b sets primary + color.
        // Listed order: b wins the background; color comes from b.
        let node = parse_node(r#"{ "id": "n", "type": "container", "class": ["a", "b"] }"#);
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0x4f46e5))));
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));

        // Reversed order: a wins the background.
        let node = parse_node(r#"{ "id": "n", "type": "container", "class": ["b", "a"] }"#);
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));

        // Local style overrides the classes.
        let node = parse_node(
            r##"{ "id": "n", "type": "container", "class": ["a", "b"],
                 "style": { "background": "#123456" } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0x123456))));
        assert!(diags.is_empty());
    }

    #[test]
    fn unknown_classes_are_diagnosed_and_skipped() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let node = parse_node(r#"{ "id": "n", "type": "container", "class": ["nope", "a"] }"#);
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        // The unknown class is skipped; the known one still applies.
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(diags.len(), 1);
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::UnknownClass);
        assert_eq!(diags.items()[0].reference(), Some("nope"));
    }

    #[test]
    fn class_and_local_values_may_contain_resolvable_refs() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        // Data-driven paint: the alias record carries a token ref string.
        let mut scope = super::super::eval::EvalScope::new();
        scope.push_alias(
            "row",
            serde_json::from_str(r#"{ "bg": "$color.primary" }"#).unwrap(),
        );
        let node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "style": { "background": "@row.bg", "color": "@row.bg" } }"#,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0x4f46e5))));
        assert_eq!(style.color, Some(rgb(0x4f46e5)));
        assert!(diags.is_empty());
    }

    // -- style.* data-driven paint bindings (docs/ir-data-events.md §1) -----

    /// A scope with one repeat alias bound to the given record JSON.
    fn alias_scope(alias: &str, record_json: &str) -> super::super::eval::EvalScope {
        let mut scope = super::super::eval::EvalScope::new();
        scope.push_alias(alias, serde_json::from_str(record_json).unwrap());
        scope
    }

    #[test]
    fn style_binding_background_resolves_token_ref_and_hex_strings_from_a_repeat_alias() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "bindings": { "style.background": "@row.bg" } }"#,
        );

        // The record carries a token-ref string: interpreted exactly like
        // the equivalent literal style value `"$color.primary"`.
        let scope = alias_scope("row", r#"{ "bg": "$color.primary" }"#);
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0x4f46e5))));

        // The record carries a hex literal string: same interpretation as
        // the equivalent literal style value `"#123456"`.
        let scope = alias_scope("row", r##"{ "bg": "#123456" }"##);
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0x123456))));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn style_binding_color_and_border_color_resolve_from_a_repeat_alias() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Token-ref string in the record, kebab-case key included.
        let scope = alias_scope("row", r#"{ "fg": "$color.text" }"#);
        let node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "bindings": { "style.color": "@row.fg", "style.border-color": "@row.fg" } }"#,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));
        assert_eq!(style.border_color, Some(rgb(0x1a1a1a)));

        // Hex literal string in the record.
        let scope = alias_scope("row", r##"{ "fg": "#a1b2c3" }"##);
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        assert_eq!(style.color, Some(rgb(0xa1b2c3)));
        assert_eq!(style.border_color, Some(rgb(0xa1b2c3)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn style_bindings_sit_on_top_of_the_cascade_per_key() {
        // Recorded decision (documented at `resolve_style`): the style.*
        // binding layer is the topmost cascade layer — a binding drives
        // its key at runtime, like the control bindings that win over prop
        // literals. It beats classes and the local style for the keys it
        // binds; every other key keeps the lower-layer value.
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = alias_scope("row", r#"{ "bg": "$color.surface" }"#);

        // Classes a+b (b wins background $color.primary, sets color
        // $color.text), local style overrides both, binding overrides the
        // background only.
        let node = parse_node(
            r##"{ "id": "n", "type": "container", "class": ["a", "b"],
                 "style": { "background": "#123456", "color": "#654321" },
                 "bindings": { "style.background": "@row.bg" } }"##,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        // The binding beats the local style and the classes.
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        // The key the binding does not touch keeps the local style value.
        assert_eq!(style.color, Some(rgb(0x654321)));

        // Without a local style the binding still beats the classes; the
        // class value survives on the unbound key.
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "class": ["a", "b"],
                 "bindings": { "style.background": "@row.bg" } }"#,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn unresolvable_style_binding_ref_diagnoses_and_keeps_the_cascade_value() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // The alias record does not carry the referenced field.
        let scope = alias_scope("row", r#"{ "label": "Overview" }"#);
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "class": ["a"],
                 "bindings": { "style.background": "@row.bg" } }"#,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        // The class value stays in place; the failure is diagnosed, never
        // silent and never a panic.
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(diags.len(), 1);
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::UnresolvedReference);
        assert_eq!(diags.items()[0].reference(), Some("@row.bg"));
        assert_eq!(diags.items()[0].node_path(), "root/n");
    }

    #[test]
    fn unknown_style_binding_key_diagnoses_and_keeps_the_cascade_value() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        let scope = alias_scope("row", r#"{ "bg": "$color.primary", "fg": "$color.text" }"#);
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "class": ["a"],
                 "bindings": { "style.nope": "@row.bg", "style.color": "@row.fg" } }"#,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        // The unknown key is identified; the class background stays; the
        // valid sibling binding still applies (per-key independence).
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));
        assert_eq!(diags.len(), 1);
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::UnknownStyleKey);
        assert_eq!(diags.items()[0].reference(), Some("style.nope"));
    }

    #[test]
    fn style_binding_value_that_fails_interpretation_keeps_the_cascade_value() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // The ref resolves, but the record's string is not a color.
        let scope = alias_scope("row", r#"{ "bg": "not-a-color" }"#);
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "class": ["a"],
                 "bindings": { "style.background": "@row.bg" } }"#,
        );
        let style = ctx.resolve_style(&node, &scope, "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(diags.len(), 1);
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::InvalidColor);
        assert_eq!(diags.items()[0].reference(), Some("not-a-color"));
    }

    // -- composites ----------------------------------------------------------

    #[test]
    fn scrollbar_literal_composites_resolve_with_visibility_policy() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Full literal composite, visibility none.
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "scrollbar": { "thumb": "$color.text", "track": "#eeeeee",
                             "width": 8, "radius": 4, "visibility": "none" } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        let scrollbar = style.scrollbar.expect("scrollbar resolved");
        assert_eq!(scrollbar.thumb, Some(rgb(0x1a1a1a)));
        assert_eq!(scrollbar.visibility, ScrollbarVisibility::None);

        // Partial composite: only the thumb; visibility defaults to auto.
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "scrollbar": { "thumb": "#888888" } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        let scrollbar = style.scrollbar.expect("scrollbar resolved");
        assert_eq!(scrollbar.thumb, Some(rgb(0x888888)));
        assert_eq!(scrollbar.track, None);
        assert_eq!(scrollbar.width, None);
        assert_eq!(scrollbar.visibility, ScrollbarVisibility::Auto);
        assert!(diags.is_empty());
    }

    // -- invalid shapes and fallbacks ----------------------------------------

    #[test]
    fn invalid_values_produce_diagnostics_and_keep_the_cascade_value() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // A class sets a valid background; the local layer's invalid color
        // is diagnosed and the class value stays.
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "class": ["a"],
                 "style": { "background": "red", "radius": "8rem", "align": "diagonal" } }"#,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff)))); // kept
        assert_eq!(style.radius, None);
        assert_eq!(style.align, None);
        let kinds: Vec<DiagnosticKind> = diags.items().iter().map(|d| d.kind()).collect();
        assert!(kinds.contains(&DiagnosticKind::InvalidColor));
        assert!(kinds.contains(&DiagnosticKind::InvalidDimension));
        assert!(kinds.contains(&DiagnosticKind::InvalidEnumValue));
    }

    #[test]
    fn invalid_composites_are_diagnosed_field_by_field() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Border missing the required `width` field.
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "style": "solid" } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.border, None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidComposite
        );
        assert_eq!(diags.items().last().unwrap().reference(), Some("width"));

        // Gradient type other than linear: identified unsupported diagnostic.
        let node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "style": { "background": { "type": "radial", "angle": 0, "stops": [] } } }"#,
        );
        let before = diags.len();
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.background, None);
        assert_eq!(diags.len(), before + 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnsupportedGradientType
        );

        // Unknown token in a style key.
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "style": { "color": "$color.nope" } }"#,
        );
        let before = diags.len();
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.color, None);
        assert_eq!(diags.len(), before + 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnknownToken
        );

        // Unresolved @ref in a style value: the reference diagnostic.
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "style": { "color": "@state.nope" } }"#,
        );
        let before = diags.len();
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(style.color, None);
        assert_eq!(diags.len(), before + 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnresolvedReference
        );
    }

    #[test]
    fn border_sides_resolve_per_side_width_overrides() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Bottom-only rule: the all-sides width is 0, the bottom side
        // overrides it (CSS `border-bottom: 1px`).
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "width": "0px", "style": "solid",
                                        "sides": { "bottom": { "width": "1px" } } } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        let border = style.border.expect("border resolved");
        assert_eq!(border.widths, [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(border.color, rgb(0xe4e4e7));

        // kbd-style rule: 1px all around with a 2px bottom — unlisted
        // sides keep the all-sides width (CSS `border: 1px` +
        // `border-bottom-width: 2px`).
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "width": "1px", "style": "solid",
                                        "sides": { "bottom": { "width": "2px" } } } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(
            style.border.expect("border resolved").widths,
            [1.0, 1.0, 2.0, 1.0]
        );

        // Left-only 4px (CSS `border-left: 4px`), with a dimension
        // token-ref side width and every side listed.
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "width": "0px", "style": "solid",
                                        "sides": { "top": { "width": "0px" },
                                                   "right": { "width": "0px" },
                                                   "bottom": { "width": "0px" },
                                                   "left": { "width": "$radius.md" } } } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(
            style.border.expect("border resolved").widths,
            [0.0, 0.0, 0.0, 8.0]
        );

        // Backward compat: a composite without `sides` stays uniform.
        let node = parse_node(
            r##"{ "id": "n", "type": "container",
                 "style": { "border": { "color": "#e4e4e7", "width": "1px", "style": "solid" } } }"##,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(style.border.expect("border resolved").widths, [1.0; 4]);
    }

    #[test]
    fn invalid_border_sides_are_diagnosed_and_fail_the_composite() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);

        // Resolve one literal border composite; returns the resolved
        // border (None when the composite fails) and the diagnostics.
        let resolve = |border: &str| {
            let mut diags = RenderDiagnostics::new();
            let node = parse_node(&format!(
                r##"{{ "id": "n", "type": "container", "style": {{ "border": {border} }} }}"##
            ));
            let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
            (style.border, diags)
        };
        let base = r##""color": "#e4e4e7", "width": "0px", "style": "solid""##;

        // Unknown side name.
        let (border, diags) = resolve(&format!(
            "{{ {base}, \"sides\": {{ \"middle\": {{ \"width\": \"1px\" }} }} }}"
        ));
        assert_eq!(border, None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidComposite
        );
        assert_eq!(diags.items().last().unwrap().reference(), Some("middle"));

        // Side entry that is not a map.
        let (border, diags) = resolve(&format!(
            "{{ {base}, \"sides\": {{ \"bottom\": \"1px\" }} }}"
        ));
        assert_eq!(border, None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidComposite
        );

        // Side entry missing the required `width`.
        let (border, diags) = resolve(&format!("{{ {base}, \"sides\": {{ \"bottom\": {{ }} }} }}"));
        assert_eq!(border, None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidComposite
        );
        assert_eq!(diags.items().last().unwrap().reference(), Some("width"));

        // Per-side color/style are not supported (GPUI paints one border
        // color and style per quad).
        for (field, value) in [("color", r##""#e4e4e7""##), ("style", r##""solid""##)] {
            let (border, diags) = resolve(&format!(
                "{{ {base}, \"sides\": {{ \"bottom\": {{ \"width\": \"1px\", \"{field}\": {value} }} }} }}"
            ));
            assert_eq!(border, None, "side entry with `{field}` must fail");
            assert_eq!(
                diags.items().last().unwrap().kind(),
                DiagnosticKind::InvalidComposite
            );
            assert_eq!(
                diags.items().last().unwrap().reference(),
                Some(format!("bottom.{field}").as_str())
            );
        }

        // Unknown side entry field.
        let (border, diags) = resolve(&format!(
            "{{ {base}, \"sides\": {{ \"bottom\": {{ \"width\": \"1px\", \"bogus\": 1 }} }} }}"
        ));
        assert_eq!(border, None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidComposite
        );

        // `sides` that is not a map.
        let (border, diags) = resolve(&format!("{{ {base}, \"sides\": \"bottom\" }}"));
        assert_eq!(border, None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidComposite
        );

        // Invalid side width dimension.
        let (border, diags) = resolve(&format!(
            "{{ {base}, \"sides\": {{ \"bottom\": {{ \"width\": \"1em\" }} }} }}"
        ));
        assert_eq!(border, None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidDimension
        );
    }

    #[test]
    fn dimension_and_number_parsing_rejects_invalid_shapes() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        assert_eq!(
            ctx.parse_dimension(IrValue::Str("8px".into()), "root", &mut diags),
            Some(8.0)
        );
        assert_eq!(
            ctx.parse_dimension(IrValue::Str("9999px".into()), "root", &mut diags),
            Some(9999.0)
        );
        assert_eq!(
            ctx.parse_dimension(IrValue::Int(8), "root", &mut diags),
            Some(8.0)
        );
        assert_eq!(
            ctx.parse_dimension(IrValue::Float(2.5), "root", &mut diags),
            Some(2.5)
        );
        // No unit algebra: other units and unitless strings are rejected.
        assert!(
            ctx.parse_dimension(IrValue::Str("8rem".into()), "root", &mut diags)
                .is_none()
        );
        assert!(
            ctx.parse_dimension(IrValue::Str("8".into()), "root", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidDimension
        );

        // Non-finite floats are rejected (they cannot arrive from JSON but
        // can be constructed in code).
        assert!(
            ctx.parse_number(IrValue::Float(f64::NAN), "root", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidNumber
        );
        assert!(
            ctx.parse_number(IrValue::Float(f64::INFINITY), "root", &mut diags)
                .is_none()
        );
        assert_eq!(
            ctx.parse_number(IrValue::Str("20px".into()), "root", &mut diags),
            Some(20.0)
        );
    }

    // -- opacity: the documented 0..=1 numeric contract ---------------------

    #[test]
    fn opacity_accepts_only_finite_numbers_in_0_to_1() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = Default::default();

        // Valid boundary and interior values, literals and token refs.
        for (value, expected) in [
            (IrValue::Int(0), 0.0),
            (IrValue::Int(1), 1.0),
            (IrValue::Float(0.5), 0.5),
            (IrValue::Float(0.0), 0.0),
            (IrValue::Float(1.0), 1.0),
            (IrValue::Str("$number.half".into()), 0.5), // token -> 0.5
        ] {
            assert_eq!(
                ctx.resolve_opacity(&value, &scope, "root/n", &mut diags),
                Some(expected),
                "value {value:?}"
            );
        }
        assert!(diags.is_empty());

        // Negative and greater than 1: out of the documented range.
        for value in [
            IrValue::Float(-0.5),
            IrValue::Int(-1),
            IrValue::Float(1.5),
            IrValue::Int(2),
            IrValue::Str("$number.lh".into()), // token -> 20, out of range
        ] {
            assert!(
                ctx.resolve_opacity(&value, &scope, "root/n", &mut diags)
                    .is_none(),
                "value {value:?} must be rejected"
            );
            assert_eq!(
                diags.items().last().unwrap().kind(),
                DiagnosticKind::InvalidNumber
            );
        }

        // `Npx` strings and numeric strings are not the documented shape.
        for value in [
            IrValue::Str("0.5".into()),
            IrValue::Str("8px".into()),
            IrValue::Str("1px".into()),
        ] {
            assert!(
                ctx.resolve_opacity(&value, &scope, "root/n", &mut diags)
                    .is_none()
            );
            assert_eq!(
                diags.items().last().unwrap().kind(),
                DiagnosticKind::InvalidNumber
            );
        }

        // Non-finite values (constructed in code; JSON cannot carry them).
        for value in [IrValue::Float(f64::NAN), IrValue::Float(f64::INFINITY)] {
            assert!(
                ctx.resolve_opacity(&value, &scope, "root/n", &mut diags)
                    .is_none()
            );
            assert_eq!(
                diags.items().last().unwrap().kind(),
                DiagnosticKind::InvalidNumber
            );
        }

        // Wrong shapes.
        assert!(
            ctx.resolve_opacity(&IrValue::Bool(true), &scope, "root/n", &mut diags)
                .is_none()
        );
        assert!(
            ctx.resolve_opacity(&IrValue::List(vec![]), &scope, "root/n", &mut diags)
                .is_none()
        );
    }

    #[test]
    fn invalid_opacity_keeps_the_previous_cascade_value() {
        let themes = constructed_themes();
        let workspace = workspace();
        let mut frame = constructed_frame();
        // A class carrying a valid opacity; the local layer overrides with
        // an out-of-range value and must not clobber the class value.
        frame.classes.insert(
            "faded".to_string(),
            crate::ClassDef {
                style: crate::Style {
                    opacity: Some(IrValue::Float(0.5)),
                    ..Default::default()
                },
                states: Default::default(),
            },
        );
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let node = parse_node(
            r#"{ "id": "n", "type": "container", "class": ["faded"],
                 "style": { "opacity": 2 } }"#,
        );
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(
            style.opacity,
            Some(0.5),
            "class value kept on local failure"
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::InvalidNumber);
    }

    // -- the Wave 9 seam -------------------------------------------------------

    #[test]
    fn present_node_combines_visibility_style_and_control_state() {
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let node = parse_node(
            r#"{ "id": "n", "type": "button",
                 "visible": "fn:is_enabled",
                 "props": { "button": { "label": "Save" } },
                 "style": { "color": "$color.text" } }"#,
        );
        let presentation = ctx.present_node(&node, &Default::default(), "root/n", &mut diags);
        assert_eq!(
            presentation.visibility(),
            &Visibility::FnPlaceholder {
                function: "is_enabled".to_string()
            }
        );
        assert_eq!(presentation.style().color, Some(rgb(0x1a1a1a)));
        assert_eq!(presentation.control().disabled(), None);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::FnVisibilityPlaceholder
        );
    }

    #[test]
    fn primitive_defaults_base_covers_the_interactive_primitives() {
        // The cascade base of `text_input`/`select` is the shared `.input`
        // chrome; the toggle controls carry the label color + disabled
        // opacity, the slider only the disabled opacity; every other node
        // type keeps an empty base.
        let themes = constructed_themes();
        let workspace = workspace();
        let frame = constructed_frame();
        let ctx = ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // text_input: $color.surface and $color.text resolve through the
        // test theme (#ffffff / #1a1a1a — NOT the literal fallbacks);
        // $border.strong and $radius.sm are absent → silent literals.
        let input = parse_node(r#"{ "id": "i", "type": "text_input" }"#);
        let style = ctx.resolve_style(&input, &Default::default(), "root/i", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        assert_eq!(style.border.expect("border").color, rgb(0xb9c2cd));
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));
        assert_eq!(style.radius, Some(5.0));
        assert_eq!(style.opacity, None);

        // readonly paints the alt chrome: $color.surface-alt and
        // $color.muted are absent from the test theme → silent literals.
        let readonly = parse_node(
            r#"{ "id": "r", "type": "text_input",
                 "props": { "text_input": { "readonly": true } } }"#,
        );
        let style = ctx.resolve_style(&readonly, &Default::default(), "root/r", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xeef1f5))));
        assert_eq!(style.color, Some(rgb(0x5d6a78)));
        assert_eq!(style.opacity, None);

        // select with a disabled prop: alt chrome + group opacity.
        let select = parse_node(
            r#"{ "id": "s", "type": "select",
                 "props": { "select": { "disabled": true } } }"#,
        );
        let style = ctx.resolve_style(&select, &Default::default(), "root/s", &mut diags);
        assert_eq!(style.background, Some(Background::Color(rgb(0xeef1f5))));
        assert_eq!(style.color, Some(rgb(0x5d6a78)));
        assert_eq!(style.opacity, Some(0.55));

        // checkbox: the toggle base carries the convenience-label color
        // ($color.text resolves through the test theme → #1a1a1a — NOT
        // the #1d2733 literal) and no chrome of its own.
        let checkbox = parse_node(r#"{ "id": "cb", "type": "checkbox" }"#);
        let style = ctx.resolve_style(&checkbox, &Default::default(), "root/cb", &mut diags);
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));
        assert_eq!(style.background, None);
        assert_eq!(style.border, None);
        assert_eq!(style.opacity, None);

        // A disabled switch paints the group opacity on the whole control.
        let switch = parse_node(
            r#"{ "id": "sw", "type": "switch",
                 "props": { "switch": { "disabled": true } } }"#,
        );
        let style = ctx.resolve_style(&switch, &Default::default(), "root/sw", &mut diags);
        assert_eq!(style.color, Some(rgb(0x1a1a1a)));
        assert_eq!(style.opacity, Some(0.55));

        // A mismatched props shape gets no base (the planner identifies
        // the node separately). Constructed programmatically — the
        // type-directed props parser rejects a mismatched tag at load.
        let mut mismatched = parse_node(r#"{ "id": "mm", "type": "checkbox" }"#);
        mismatched.props = Props::Primitive(PrimitiveProps::Button(
            serde_json::from_str("{}").expect("all button props are optional"),
        ));
        let style = ctx.resolve_style(&mismatched, &Default::default(), "root/mm", &mut diags);
        assert_eq!(style.color, None);
        assert_eq!(style.opacity, None);

        // The slider base carries only the disabled opacity.
        let slider = parse_node(r#"{ "id": "sl", "type": "slider" }"#);
        let style = ctx.resolve_style(&slider, &Default::default(), "root/sl", &mut diags);
        assert_eq!(style.color, None);
        assert_eq!(style.opacity, None);
        let slider_disabled = parse_node(
            r#"{ "id": "sld", "type": "slider",
                 "props": { "slider": { "disabled": true } } }"#,
        );
        let style = ctx.resolve_style(
            &slider_disabled,
            &Default::default(),
            "root/sld",
            &mut diags,
        );
        assert_eq!(style.opacity, Some(0.55));

        // A container keeps an empty base (no built-in defaults leak).
        let container = parse_node(r#"{ "id": "c", "type": "container" }"#);
        let style = ctx.resolve_style(&container, &Default::default(), "root/c", &mut diags);
        assert_eq!(style.background, None);
        assert_eq!(style.border, None);
        assert_eq!(style.color, None);
        assert_eq!(style.radius, None);

        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn real_catalog_frame_styles_resolve_against_its_theme() {
        // Proof over the real fixture: the catalog frame's classes use
        // border/shadow/typography/gradient tokens from its own theme.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("component_catalog_proto");
        let workspace = load_project(&dir).expect("load example project");
        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
        let frame = &workspace
            .frames
            .iter()
            .find(|(p, _)| p == "catalog.frame.json")
            .unwrap()
            .1;
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();

        // The `accordion` class: background surface + border subtle + radius md.
        let node = parse_node(r#"{ "id": "n", "type": "container", "class": ["accordion"] }"#);
        let style = ctx.resolve_style(&node, &Default::default(), "root/n", &mut diags);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
        assert_eq!(style.background, Some(Background::Color(rgb(0xffffff))));
        let border = style.border.expect("border resolved from $border.subtle");
        assert_eq!(border.color, rgb(0xd8dee6));
        assert_eq!(border.widths, [1.0; 4]);
        assert_eq!(style.radius, Some(8.0));
    }
}
